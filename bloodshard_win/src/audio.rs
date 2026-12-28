//! Native Windows WASAPI Gamer Sound Suite for BloodShard v0.03.
//!
//! 100% zero-DLL-injection, lazy-initialized (zero startup latency), and
//! crash-proof if audio endpoints are absent, disconnected, or switched.
//!
//! Features:
//! - Playback device enumeration (`IMMDeviceEnumerator::EnumAudioEndpoints`)
//! - 1-click default audio device switcher via `CPolicyConfigClient` COM vtable
//!   (`SetDefaultEndpoint` for `eConsole`, `eMultimedia`, `eCommunications`)
//! - Per-app volume mixer (`IAudioSessionManager2` + `IAudioSessionControl2` + `ISimpleAudioVolume`)
//! - Live Mic-Mute status & toggle (`eCapture` + `IAudioEndpointVolume`)
//! - 1-click "Solo Comms / Focus" (mutes non-foreground, non-comms sessions and cleanly restores)
//! - Lightweight audio-reactive peak meter (`IAudioMeterInformation::GetPeakValue`, ~0% CPU)

#![allow(dead_code)]

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;
use windows::core::{GUID, HRESULT, HSTRING, Interface, IUnknown, PCWSTR, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, eRender, AudioSessionStateActive,
    AudioSessionStateExpired, ERole, IAudioSessionControl2, IAudioSessionManager2, IMMDevice,
    IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// Standard Windows PolicyConfigClient CLSID `{870af99c-171d-4f9e-af0d-e63df40c2bc9}`.
const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
/// `IPolicyConfig` (Win7 / Win10 / Win11) — `SetDefaultEndpoint` at vtable slot 13.
const IID_POLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
/// `IPolicyConfigVista` fallback — `SetDefaultEndpoint` at vtable slot 12.
const IID_POLICY_CONFIG_VISTA: GUID = GUID::from_u128(0x568b9108_44bf_40b4_9006_86afe5b5a620);

/// Known communications / voice / streaming executable stems (lowercased).
const COMMS_APP_KEYWORDS: &[&str] = &[
    "discord",
    "teamspeak",
    "ts3client",
    "ts5client",
    "teams",
    "ms-teams",
    "zoom",
    "obs",
    "obs64",
    "obs32",
    "mumble",
    "skype",
    "slack",
    "guilded",
    "ventrilo",
    "voicemeeter",
    "wavelink",
    "nvidiabroadcast",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AudioSession {
    pub pid: u32,
    pub name: String,
    pub volume: f32,
    pub muted: bool,
    pub is_comms: bool,
}

#[derive(Debug, Clone, Default)]
pub struct AudioSnapshot {
    pub devices: Vec<AudioDevice>,
    pub sessions: Vec<AudioSession>,
    pub master_vol: f32,
    pub master_muted: bool,
    pub mic_muted: bool,
    pub has_mic: bool,
    pub solo_comms_active: bool,
    pub peak: f32,
}

pub struct AudioSuite {
    snapshot: AudioSnapshot,
    solo_muted_pids: Vec<u32>,
    grouped_pids: HashMap<u32, Vec<u32>>,
    cached_meter: Option<IAudioMeterInformation>,
    meter_device_id: String,
}

impl Default for AudioSuite {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioSuite {
    /// Fast, lazy constructor — performs zero COM/WASAPI calls on startup.
    pub fn new() -> Self {
        Self {
            snapshot: AudioSnapshot {
                master_vol: 1.0,
                ..Default::default()
            },
            solo_muted_pids: Vec::new(),
            grouped_pids: HashMap::new(),
            cached_meter: None,
            meter_device_id: String::new(),
        }
    }

    pub fn snapshot(&self) -> &AudioSnapshot {
        &self.snapshot
    }

    /// Full WASAPI refresh: enumerates active render devices, per-app sessions,
    /// master volume, and default capture mic mute state.
    pub fn refresh_full(&mut self) -> &AudioSnapshot {
        let Some(enumerator) = create_device_enumerator() else {
            return &self.snapshot;
        };

        let default_render = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok() };
        let default_id = default_render
            .as_ref()
            .and_then(get_device_id)
            .unwrap_or_default();

        // If default render device changed externally, drop cached peak meter so it rebinds cleanly.
        if !default_id.is_empty() && default_id != self.meter_device_id {
            self.cached_meter = None;
            self.meter_device_id = default_id.clone();
        }

        // 1. Enumerate active playback devices
        self.snapshot.devices = enumerate_render_devices(&enumerator, &default_id);

        // 2. Master volume + per-app audio sessions on default render device
        if let Some(ref render_dev) = default_render {
            if let Ok(ep_vol) =
                unsafe { render_dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) }
            {
                if let Ok(vol) = unsafe { ep_vol.GetMasterVolumeLevelScalar() } {
                    self.snapshot.master_vol = vol.clamp(0.0, 1.0);
                }
                if let Ok(muted) = unsafe { ep_vol.GetMute() } {
                    self.snapshot.master_muted = muted.as_bool();
                }
            }
            let (sessions, groups) = enumerate_sessions(render_dev);
            self.snapshot.sessions = sessions;
            self.grouped_pids = groups;
        } else {
            self.snapshot.sessions.clear();
            self.grouped_pids.clear();
        }

        // 3. Default capture mic mute status
        let (mic_muted, has_mic) = read_mic_mute_state(&enumerator);
        self.snapshot.mic_muted = mic_muted;
        self.snapshot.has_mic = has_mic;

        &self.snapshot
    }

    /// Lightweight ~0% CPU audio peak meter (`0.0..=1.0`) for the audio-reactive pill.
    /// Gracefully returns `0.0` if no audio device is present or silent.
    pub fn sample_peak(&mut self) -> f32 {
        if self.cached_meter.is_none() {
            if let Some(enumerator) = create_device_enumerator() {
                if let Ok(dev) =
                    unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
                {
                    if let Some(id) = get_device_id(&dev) {
                        self.meter_device_id = id;
                    }
                    if let Ok(meter) =
                        unsafe { dev.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) }
                    {
                        self.cached_meter = Some(meter);
                    }
                }
            }
        }

        let peak = if let Some(ref meter) = self.cached_meter {
            match unsafe { meter.GetPeakValue() } {
                Ok(v) if v.is_finite() => v.clamp(0.0, 1.0),
                _ => {
                    // Device likely invalidated/disconnected — drop cache and return 0.0
                    self.cached_meter = None;
                    0.0
                }
            }
        } else {
            0.0
        };

        self.snapshot.peak = peak;
        peak
    }

    /// Switches Windows' default playback endpoint immediately across all 3 roles
    /// (`eConsole`, `eMultimedia`, `eCommunications`) via `CPolicyConfigClient`.
    pub fn set_default_device(&mut self, device_id: &str) -> bool {
        if device_id.is_empty() {
            return false;
        }
        let ok = set_default_endpoint_policy_config(device_id);
        if ok {
            // Invalidate peak meter so next sample reads from the newly selected output.
            self.cached_meter = None;
            self.meter_device_id = device_id.to_string();
            for dev in &mut self.snapshot.devices {
                dev.is_default = dev.id == device_id;
            }
        }
        ok
    }

    /// Switches default playback endpoint by case-insensitive device name substring
    /// (e.g., `"headset"`, `"speakers"`, `"monitor"`). Returns matched friendly name on success.
    pub fn switch_device_by_name(&mut self, query: &str) -> Option<String> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return None;
        }
        if self.snapshot.devices.is_empty() {
            self.refresh_full();
        }
        let matched = self
            .snapshot
            .devices
            .iter()
            .find(|d| d.name.to_ascii_lowercase().contains(&q))
            .cloned()?;
        if self.set_default_device(&matched.id) {
            Some(matched.name)
        } else {
            None
        }
    }

    /// Sets master playback volume (`0.0..=1.0`).
    pub fn set_master_volume(&mut self, vol: f32) -> bool {
        let clamped = vol.clamp(0.0, 1.0);
        let Some(enumerator) = create_device_enumerator() else {
            return false;
        };
        let Ok(dev) = (unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }) else {
            return false;
        };
        let Ok(ep_vol) = (unsafe { dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) }) else {
            return false;
        };
        let ok = unsafe { ep_vol.SetMasterVolumeLevelScalar(clamped, std::ptr::null()) }.is_ok();
        if ok {
            self.snapshot.master_vol = clamped;
        }
        ok
    }

    /// Sets per-app session volume (`0.0..=1.0`) for all sessions matching `pid`
    /// (including sibling helper PIDs grouped under the same app row, e.g. Discord/Chrome).
    pub fn set_session_volume(&mut self, pid: u32, vol: f32) -> bool {
        let clamped = vol.clamp(0.0, 1.0);
        let pids: Vec<u32> = self
            .grouped_pids
            .get(&pid)
            .cloned()
            .unwrap_or_else(|| vec![pid]);
        let applied = apply_to_pids_sessions(&pids, |simple_vol| unsafe {
            simple_vol
                .SetMasterVolume(clamped, std::ptr::null())
                .is_ok()
        });
        if applied {
            for s in &mut self.snapshot.sessions {
                if s.pid == pid {
                    s.volume = clamped;
                }
            }
        }
        applied
    }

    /// Sets per-app session mute state for all sessions matching `pid`
    /// (including sibling helper PIDs grouped under the same app row).
    pub fn set_session_mute(&mut self, pid: u32, muted: bool) -> bool {
        let pids: Vec<u32> = self
            .grouped_pids
            .get(&pid)
            .cloned()
            .unwrap_or_else(|| vec![pid]);
        let applied = apply_to_pids_sessions(&pids, |simple_vol| unsafe {
            simple_vol.SetMute(muted, std::ptr::null()).is_ok()
        });
        if applied {
            for s in &mut self.snapshot.sessions {
                if s.pid == pid {
                    s.muted = muted;
                }
            }
        }
        applied
    }

    /// Toggles default microphone mute (`eCapture`, `eCommunications` with `eConsole` fallback).
    /// Returns the new mute state.
    pub fn toggle_mic_mute(&mut self) -> bool {
        let Some(enumerator) = create_device_enumerator() else {
            return self.snapshot.mic_muted;
        };
        let Some(dev) = get_default_capture_device(&enumerator) else {
            self.snapshot.has_mic = false;
            return false;
        };
        let Ok(ep_vol) = (unsafe { dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) }) else {
            return self.snapshot.mic_muted;
        };
        let currently_muted = unsafe { ep_vol.GetMute() }
            .map(|b| b.as_bool())
            .unwrap_or(self.snapshot.mic_muted);
        let next = !currently_muted;
        if unsafe { ep_vol.SetMute(next, std::ptr::null()) }.is_ok() {
            self.snapshot.mic_muted = next;
            self.snapshot.has_mic = true;
            return next;
        }
        self.snapshot.mic_muted
    }

    /// 1-click "Solo Comms / Focus" toggle:
    /// - First call: mutes every unmuted active audio session EXCEPT `foreground_pid`
    ///   and communications apps (`is_comms`), remembering the exact PIDs it muted.
    /// - Second call: cleanly unmutes those exact remembered PIDs.
    /// Returns the new `solo_comms_active` state.
    pub fn toggle_solo_comms(&mut self, foreground_pid: u32) -> bool {
        if self.snapshot.solo_comms_active {
            // Restore previously muted PIDs
            let to_restore = std::mem::take(&mut self.solo_muted_pids);
            for pid in to_restore {
                let _ = self.set_session_mute(pid, false);
            }
            self.snapshot.solo_comms_active = false;
            return false;
        }

        // Refresh sessions so we act on live state
        if let Some(enumerator) = create_device_enumerator() {
            if let Ok(render_dev) =
                unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
            {
                let (sessions, groups) = enumerate_sessions(&render_dev);
                self.snapshot.sessions = sessions;
                self.grouped_pids = groups;
            }
        }

        let pids_to_mute = select_solo_comms_mute_targets(&self.snapshot.sessions, foreground_pid);
        self.solo_muted_pids.clear();
        for pid in pids_to_mute {
            if self.set_session_mute(pid, true) {
                self.solo_muted_pids.push(pid);
            }
        }
        self.snapshot.solo_comms_active = true;
        true
    }
}

/// Pure helper selecting which PIDs Solo Comms should mute (unit-tested).
pub fn select_solo_comms_mute_targets(sessions: &[AudioSession], foreground_pid: u32) -> Vec<u32> {
    sessions
        .iter()
        .filter(|s| s.pid != 0 && s.pid != foreground_pid && !s.is_comms && !s.muted)
        .map(|s| s.pid)
        .collect()
}

/// Pure helper identifying communications / voice / streaming applications.
pub fn is_comms_app(name_or_exe: &str) -> bool {
    let lower = name_or_exe.to_ascii_lowercase();
    COMMS_APP_KEYWORDS.iter().any(|kw| lower.contains(kw))
}

fn create_device_enumerator() -> Option<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() }
}

fn get_default_capture_device(enumerator: &IMMDeviceEnumerator) -> Option<IMMDevice> {
    unsafe {
        enumerator
            .GetDefaultAudioEndpoint(eCapture, eCommunications)
            .or_else(|_| enumerator.GetDefaultAudioEndpoint(eCapture, eConsole))
            .ok()
    }
}

fn read_mic_mute_state(enumerator: &IMMDeviceEnumerator) -> (bool, bool) {
    let Some(dev) = get_default_capture_device(enumerator) else {
        return (false, false);
    };
    let Ok(ep_vol) = (unsafe { dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) }) else {
        return (false, true);
    };
    let muted = unsafe { ep_vol.GetMute() }
        .map(|b| b.as_bool())
        .unwrap_or(false);
    (muted, true)
}

fn get_device_id(device: &IMMDevice) -> Option<String> {
    unsafe {
        let raw: PWSTR = device.GetId().ok()?;
        let s = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0 as *const c_void));
        s
    }
}

fn get_device_friendly_name(device: &IMMDevice) -> String {
    unsafe {
        let Ok(store) = device.OpenPropertyStore(STGM_READ) else {
            return "Audio Device".to_string();
        };
        let Ok(prop) = store.GetValue(&PKEY_Device_FriendlyName) else {
            return "Audio Device".to_string();
        };
        let s = prop.to_string();
        if s.trim().is_empty() {
            "Audio Device".to_string()
        } else {
            s
        }
    }
}

fn enumerate_render_devices(
    enumerator: &IMMDeviceEnumerator,
    default_id: &str,
) -> Vec<AudioDevice> {
    let mut out = Vec::new();
    let Ok(collection) =
        (unsafe { enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) })
    else {
        return out;
    };
    let count = unsafe { collection.GetCount().unwrap_or(0) };
    for i in 0..count {
        let Ok(dev) = (unsafe { collection.Item(i) }) else {
            continue;
        };
        let Some(id) = get_device_id(&dev) else {
            continue;
        };
        let name = get_device_friendly_name(&dev);
        let is_default = !default_id.is_empty() && id == default_id;
        out.push(AudioDevice {
            id,
            name,
            is_default,
        });
    }
    // Sort default first, then alphabetically for clean stable chips
    out.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    out
}

fn enumerate_sessions(render_dev: &IMMDevice) -> (Vec<AudioSession>, HashMap<u32, Vec<u32>>) {
    let mut sessions: Vec<AudioSession> = Vec::new();
    let mut name_to_idx: HashMap<String, usize> = HashMap::new();
    let mut grouped_pids: HashMap<u32, Vec<u32>> = HashMap::new();

    let Ok(mgr) = (unsafe { render_dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) })
    else {
        return (sessions, grouped_pids);
    };
    let Ok(enumerator) = (unsafe { mgr.GetSessionEnumerator() }) else {
        return (sessions, grouped_pids);
    };
    let count = unsafe { enumerator.GetCount().unwrap_or(0) };

    for i in 0..count {
        let Ok(ctrl) = (unsafe { enumerator.GetSession(i) }) else {
            continue;
        };
        let state = unsafe { ctrl.GetState() };
        if matches!(state, Ok(s) if s == AudioSessionStateExpired) {
            continue;
        }
        let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
            continue;
        };
        // Skip Windows System Sounds pseudo-session
        if unsafe { ctrl2.IsSystemSoundsSession() } == HRESULT(0) {
            continue;
        }
        let pid = unsafe { ctrl2.GetProcessId().unwrap_or(0) };
        if pid == 0 {
            continue;
        }

        let Ok(simple_vol) = ctrl.cast::<ISimpleAudioVolume>() else {
            continue;
        };
        let volume = unsafe { simple_vol.GetMasterVolume().unwrap_or(1.0) }.clamp(0.0, 1.0);
        let muted = unsafe { simple_vol.GetMute() }
            .map(|b| b.as_bool())
            .unwrap_or(false);
        let is_active = matches!(state, Ok(s) if s == AudioSessionStateActive);

        let display_name = unsafe {
            ctrl.GetDisplayName()
                .ok()
                .and_then(|pw| {
                    let s = pw.to_string().ok();
                    CoTaskMemFree(Some(pw.0 as *const c_void));
                    s
                })
                .filter(|s| !s.trim().is_empty() && !s.starts_with('@'))
        };
        let proc_stem = process_stem_for_pid(pid).unwrap_or_default();
        let name = display_name.unwrap_or_else(|| prettify_app_name(&proc_stem, pid));
        let comms = is_comms_app(&name) || is_comms_app(&proc_stem);
        let group_key = name.to_ascii_lowercase();

        // Merge multi-process apps (e.g. Discord/Chrome helper PIDs) into one clean mixer row
        if let Some(&idx) = name_to_idx.get(&group_key) {
            let primary_pid = sessions[idx].pid;
            let pids = grouped_pids.entry(primary_pid).or_default();
            if !pids.contains(&pid) {
                pids.push(pid);
            }
            if is_active {
                sessions[idx].volume = volume;
                sessions[idx].muted = muted;
            }
            sessions[idx].is_comms |= comms;
            continue;
        }

        let idx = sessions.len();
        name_to_idx.insert(group_key, idx);
        grouped_pids.insert(pid, vec![pid]);
        sessions.push(AudioSession {
            pid,
            name,
            volume,
            muted,
            is_comms: comms,
        });
    }

    // Put comms apps first, then alphabetical
    sessions.sort_by(|a, b| {
        b.is_comms
            .cmp(&a.is_comms)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    (sessions, grouped_pids)
}

fn apply_to_pids_sessions<F>(target_pids: &[u32], mut f: F) -> bool
where
    F: FnMut(&ISimpleAudioVolume) -> bool,
{
    let Some(enumerator) = create_device_enumerator() else {
        return false;
    };
    let Ok(render_dev) = (unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }) else {
        return false;
    };
    let Ok(mgr) = (unsafe { render_dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) })
    else {
        return false;
    };
    let Ok(session_enum) = (unsafe { mgr.GetSessionEnumerator() }) else {
        return false;
    };
    let count = unsafe { session_enum.GetCount().unwrap_or(0) };
    let mut applied_any = false;
    for i in 0..count {
        let Ok(ctrl) = (unsafe { session_enum.GetSession(i) }) else {
            continue;
        };
        let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
            continue;
        };
        let pid = unsafe { ctrl2.GetProcessId().unwrap_or(0) };
        if !target_pids.contains(&pid) {
            continue;
        }
        if let Ok(simple_vol) = ctrl.cast::<ISimpleAudioVolume>() {
            if f(&simple_vol) {
                applied_any = true;
            }
        }
    }
    applied_any
}

fn process_stem_for_pid(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if !ok || len == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        Path::new(&full)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())
    }
}

fn prettify_app_name(stem: &str, pid: u32) -> String {
    match stem.to_ascii_lowercase().as_str() {
        "" => format!("App #{pid}"),
        "msedge" => "Microsoft Edge".to_string(),
        "chrome" => "Chrome".to_string(),
        "firefox" => "Firefox".to_string(),
        "brave" => "Brave".to_string(),
        "opera" => "Opera".to_string(),
        "discord" | "discordptb" | "discordcanary" => "Discord".to_string(),
        "spotify" => "Spotify".to_string(),
        "obs64" | "obs32" => "OBS Studio".to_string(),
        "ms-teams" | "teams" => "Teams".to_string(),
        "ts3client_win64" | "ts3client_win32" | "ts5client" => "TeamSpeak".to_string(),
        "zoom" => "Zoom".to_string(),
        "steam" | "steamwebhelper" => "Steam".to_string(),
        "vlc" => "VLC".to_string(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => format!("App #{pid}"),
            }
        }
    }
}

/// Invokes Windows' `CPolicyConfigClient` (`IPolicyConfig` vtable slot 13, fallback
/// `IPolicyConfigVista` vtable slot 12) to switch default endpoint for all 3 roles.
fn set_default_endpoint_policy_config(device_id: &str) -> bool {
    type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
    type SetDefaultEndpointFn = unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT;

    unsafe {
        let Ok(unk) =
            CoCreateInstance::<_, IUnknown>(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)
        else {
            return false;
        };

        let mut raw_ptr: *mut c_void = std::ptr::null_mut();
        let mut slot: usize = 13;

        if unk.query(&IID_POLICY_CONFIG, &mut raw_ptr).is_err() || raw_ptr.is_null() {
            raw_ptr = std::ptr::null_mut();
            slot = 12;
            if unk.query(&IID_POLICY_CONFIG_VISTA, &mut raw_ptr).is_err() || raw_ptr.is_null() {
                return false;
            }
        }

        let vtable = *(raw_ptr as *const *const usize);
        let set_default_fn: SetDefaultEndpointFn = std::mem::transmute(*vtable.add(slot));
        let release_fn: ReleaseFn = std::mem::transmute(*vtable.add(2));

        let wide_id = HSTRING::from(device_id);
        let pcw = PCWSTR::from_raw(wide_id.as_ptr());

        let r1 = set_default_fn(raw_ptr, pcw, eConsole).is_ok();
        let r2 = set_default_fn(raw_ptr, pcw, eMultimedia).is_ok();
        let r3 = set_default_fn(raw_ptr, pcw, eCommunications).is_ok();

        let _ = release_fn(raw_ptr);
        r1 || r2 || r3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comms_detection_matches_voice_and_streaming_apps() {
        assert!(is_comms_app("Discord"));
        assert!(is_comms_app("ts3client_win64"));
        assert!(is_comms_app("OBS Studio"));
        assert!(is_comms_app("ms-teams"));
        assert!(is_comms_app("Zoom"));
        assert!(!is_comms_app("eldenring"));
        assert!(!is_comms_app("Spotify"));
    }

    #[test]
    fn solo_comms_selects_only_unmuted_non_foreground_non_comms_sessions() {
        let sessions = vec![
            AudioSession {
                pid: 100,
                name: "Discord".to_string(),
                volume: 0.9,
                muted: false,
                is_comms: true,
            },
            AudioSession {
                pid: 200,
                name: "Game".to_string(),
                volume: 0.8,
                muted: false,
                is_comms: false,
            },
            AudioSession {
                pid: 300,
                name: "Spotify".to_string(),
                volume: 0.5,
                muted: false,
                is_comms: false,
            },
            AudioSession {
                pid: 400,
                name: "Chrome".to_string(),
                volume: 0.6,
                muted: true, // already muted by user — should not be touched
                is_comms: false,
            },
        ];

        let targets = select_solo_comms_mute_targets(&sessions, 200);
        assert_eq!(targets, vec![300]);
    }
}
