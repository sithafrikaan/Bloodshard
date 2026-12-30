//! Native Windows 11 Quick Settings / Control Center backend for BloodShard v1.1.
//!
//! 100% zero DLL injection, zero admin rights, zero idle CPU:
//! - Live Network state (Ethernet / Wi-Fi adapter name & link speed via `GetAdaptersAddresses`)
//! - 1-Click Windows Power Plan switcher (`Balanced` / `High Performance` / `Power Saver` / `Ultimate`)
//!   via `powrprof.dll` (`PowerGetActiveScheme` / `PowerSetActiveScheme`)
//! - Bluetooth radio availability check (`bthprops.cpl`) + instant Windows Settings jump
//! - Optional Hardware Monitor Brightness (DDC/CI via `dxva2.dll`) with graceful fallback
//! - Instant Eyedropper screen color sampler, Night Light, Display Cast (`Win+P`), Lock, and Sleep

#![allow(dead_code)]

use libloading::Library;
use std::ffi::c_void;
use std::process::Command;
use windows::core::{GUID, HSTRING, PCWSTR};
use windows::Win32::Foundation::{BOOL, HWND, POINT};
use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, MonitorFromPoint, ReleaseDC, HMONITOR, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
    IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::AF_UNSPEC;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SW_SHOWNORMAL};

/// Well-known Windows Power Plan GUIDs.
pub const GUID_POWER_SAVER: GUID = GUID::from_u128(0xa1841308_3541_4fab_bc81_f71556f20b4a);
pub const GUID_BALANCED: GUID = GUID::from_u128(0x381b4222_f694_41f0_9685_ff5bb260df2e);
pub const GUID_HIGH_PERF: GUID = GUID::from_u128(0x8c5e7fda_e8bf_4a96_9a85_a6e23a8c635c);
pub const GUID_ULTIMATE_PERF: GUID = GUID::from_u128(0xe9a42b02_d5df_448d_aa00_03f14749eb61);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerPlanKind {
    Balanced,
    HighPerformance,
    PowerSaver,
    UltimatePerformance,
    Custom,
}

impl PowerPlanKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Balanced => "Balanced",
            Self::HighPerformance => "High Perf",
            Self::PowerSaver => "Power Saver",
            Self::UltimatePerformance => "Ultimate",
            Self::Custom => "Custom Plan",
        }
    }

    pub fn from_guid(g: GUID) -> Self {
        if g == GUID_BALANCED {
            Self::Balanced
        } else if g == GUID_HIGH_PERF {
            Self::HighPerformance
        } else if g == GUID_POWER_SAVER {
            Self::PowerSaver
        } else if g == GUID_ULTIMATE_PERF {
            Self::UltimatePerformance
        } else {
            Self::Custom
        }
    }

    pub fn next_guid(self) -> GUID {
        match self {
            Self::Balanced => GUID_HIGH_PERF,
            Self::HighPerformance => GUID_POWER_SAVER,
            Self::PowerSaver => GUID_BALANCED,
            Self::UltimatePerformance => GUID_BALANCED,
            Self::Custom => GUID_HIGH_PERF,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetConnKind {
    Offline,
    Ethernet,
    Wifi,
}

#[derive(Debug, Clone)]
pub struct QuickSettingsSnapshot {
    pub net_kind: NetConnKind,
    pub net_label: String,
    pub net_detail: String,
    pub bt_available: bool,
    pub power_plan: PowerPlanKind,
    pub brightness_pct: Option<u32>,
    pub ddc_supported: bool,
}

impl Default for QuickSettingsSnapshot {
    fn default() -> Self {
        Self {
            net_kind: NetConnKind::Ethernet,
            net_label: "Network".to_string(),
            net_detail: "Connected".to_string(),
            bt_available: false,
            power_plan: PowerPlanKind::Balanced,
            brightness_pct: None,
            ddc_supported: false,
        }
    }
}

pub struct QuickSettingsController {
    snapshot: QuickSettingsSnapshot,
    bt_checked: bool,
}

impl Default for QuickSettingsController {
    fn default() -> Self {
        Self::new()
    }
}

impl QuickSettingsController {
    pub fn new() -> Self {
        Self {
            snapshot: QuickSettingsSnapshot::default(),
            bt_checked: false,
        }
    }

    pub fn snapshot(&self) -> &QuickSettingsSnapshot {
        &self.snapshot
    }

    /// Lightweight refresh called when opening Controls flyout or passively on slow tick.
    pub fn refresh(&mut self, query_ddc_brightness: bool) {
        let (kind, label, detail) = query_active_network();
        self.snapshot.net_kind = kind;
        self.snapshot.net_label = label;
        self.snapshot.net_detail = detail;
        self.snapshot.power_plan = query_active_power_plan();

        if !self.bt_checked {
            self.snapshot.bt_available = probe_bluetooth_radio();
            self.bt_checked = true;
        }

        if query_ddc_brightness {
            if let Some(pct) = query_primary_monitor_brightness() {
                self.snapshot.brightness_pct = Some(pct);
                self.snapshot.ddc_supported = true;
            } else {
                self.snapshot.ddc_supported = false;
            }
        }
    }

    /// Cycles the active Windows Power Plan (`Balanced -> High Perf -> Power Saver -> Balanced`).
    pub fn cycle_power_plan(&mut self) -> PowerPlanKind {
        let cur = query_active_power_plan();
        let candidates = match cur {
            PowerPlanKind::Balanced => [GUID_HIGH_PERF, GUID_ULTIMATE_PERF, GUID_POWER_SAVER],
            PowerPlanKind::HighPerformance => [GUID_POWER_SAVER, GUID_BALANCED, GUID_ULTIMATE_PERF],
            PowerPlanKind::UltimatePerformance => [GUID_BALANCED, GUID_HIGH_PERF, GUID_POWER_SAVER],
            PowerPlanKind::PowerSaver => [GUID_BALANCED, GUID_HIGH_PERF, GUID_ULTIMATE_PERF],
            PowerPlanKind::Custom => [GUID_HIGH_PERF, GUID_BALANCED, GUID_POWER_SAVER],
        };
        for g in candidates {
            if set_active_power_plan(g) {
                break;
            }
        }
        let updated = query_active_power_plan();
        self.snapshot.power_plan = updated;
        updated
    }

    /// Sets hardware monitor brightness via DDC/CI (`0..=100`).
    pub fn set_brightness(&mut self, pct: u32) -> bool {
        let clamped = pct.min(100);
        if set_primary_monitor_brightness(clamped) {
            self.snapshot.brightness_pct = Some(clamped);
            self.snapshot.ddc_supported = true;
            true
        } else {
            false
        }
    }

    pub fn open_network_settings(&self) {
        let uri = match self.snapshot.net_kind {
            NetConnKind::Wifi => "ms-settings:network-wifi",
            NetConnKind::Ethernet => "ms-settings:network-ethernet",
            NetConnKind::Offline => "ms-settings:network-status",
        };
        open_uri(uri);
    }

    pub fn open_bluetooth_settings(&self) {
        open_uri("ms-settings:bluetooth");
    }

    pub fn open_night_light_settings(&self) {
        open_uri("ms-settings:nightlight");
    }

    pub fn open_display_cast(&self) {
        let _ = Command::new("DisplaySwitch.exe").spawn();
    }

    pub fn lock_workstation(&self) {
        unsafe {
            let _ = windows::Win32::System::Shutdown::LockWorkStation();
        }
    }

    pub fn sleep_pc(&self) {
        unsafe {
            if let Ok(lib) = Library::new("powrprof.dll") {
                if let Ok(func) =
                    lib.get::<unsafe extern "system" fn(u8, u8, u8) -> u8>(b"SetSuspendState\0")
                {
                    let _ = func(0, 0, 0);
                }
            }
        }
    }

    pub fn sign_out(&self) {
        let _ = Command::new("shutdown.exe").args(["/l"]).spawn();
    }

    pub fn restart_pc(&self) {
        let _ = Command::new("shutdown.exe").args(["/r", "/t", "0"]).spawn();
    }

    pub fn shutdown_pc(&self) {
        let _ = Command::new("shutdown.exe").args(["/s", "/t", "0"]).spawn();
    }

    /// Samples the live RGB pixel currently under the cursor and returns `(r, g, b, "#RRGGBB")`.
    pub fn sample_cursor_color() -> Option<(u8, u8, u8, String)> {
        unsafe {
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt).is_err() {
                return None;
            }
            let hdc = GetDC(HWND::default());
            if hdc.is_invalid() {
                return None;
            }
            let cr = GetPixel(hdc, pt.x, pt.y);
            let _ = ReleaseDC(HWND::default(), hdc);
            let raw = cr.0;
            if raw == 0xFFFF_FFFF {
                return None;
            }
            let r = (raw & 0xFF) as u8;
            let g = ((raw >> 8) & 0xFF) as u8;
            let b = ((raw >> 16) & 0xFF) as u8;
            Some((r, g, b, format!("#{:02X}{:02X}{:02X}", r, g, b)))
        }
    }
}

pub fn open_uri(uri: &str) {
    let verb = HSTRING::from("open");
    let target = HSTRING::from(uri);
    unsafe {
        let _ = ShellExecuteW(
            HWND::default(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn format_link_speed(bits_per_sec: u64) -> String {
    if bits_per_sec >= 1_000_000_000 {
        let gbps = (bits_per_sec as f64) / 1_000_000_000.0;
        if (gbps - gbps.round()).abs() < 0.05 {
            format!("{:.0} Gbps", gbps)
        } else {
            format!("{:.1} Gbps", gbps)
        }
    } else if bits_per_sec >= 1_000_000 {
        format!("{:.0} Mbps", (bits_per_sec as f64) / 1_000_000.0)
    } else if bits_per_sec > 0 {
        format!("{} Kbps", bits_per_sec / 1000)
    } else {
        "Connected".to_string()
    }
}

fn query_active_network() -> (NetConnKind, String, String) {
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size: u32 = 16 * 1024;
    let mut buf = vec![0u8; size as usize];

    let rc = unsafe {
        GetAdaptersAddresses(
            AF_UNSPEC.0 as u32,
            flags,
            None,
            Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
            &mut size,
        )
    };
    if rc == 111 {
        // ERROR_BUFFER_OVERFLOW
        buf.resize(size as usize, 0);
        let rc2 = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC.0 as u32,
                flags,
                None,
                Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
                &mut size,
            )
        };
        if rc2 != 0 {
            return (NetConnKind::Offline, "Offline".to_string(), "No network".to_string());
        }
    } else if rc != 0 {
        return (NetConnKind::Offline, "Offline".to_string(), "No network".to_string());
    }

    let mut best_eth: Option<(String, u64)> = None;
    let mut best_wifi: Option<(String, u64)> = None;

    unsafe {
        let mut ptr = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !ptr.is_null() {
            let ad = &*ptr;
            if ad.OperStatus == IfOperStatusUp {
                let friendly = ad
                    .FriendlyName
                    .to_string()
                    .unwrap_or_else(|_| "Network".to_string());
                let lower = friendly.to_ascii_lowercase();
                let is_virtual = lower.contains("vethernet")
                    || lower.contains("wsl")
                    || lower.contains("hyper-v")
                    || lower.contains("virtual")
                    || lower.contains("loopback")
                    || lower.contains("nordlynx")
                    || lower.contains("tailscale")
                    || lower.contains("zerotier");

                if !is_virtual {
                    let spd = ad.TransmitLinkSpeed.max(ad.ReceiveLinkSpeed);
                    if ad.IfType == IF_TYPE_IEEE80211 {
                        if best_wifi.as_ref().map(|(_, s)| spd > *s).unwrap_or(true) {
                            best_wifi = Some((friendly, spd));
                        }
                    } else if ad.IfType == IF_TYPE_ETHERNET_CSMACD
                        && best_eth.as_ref().map(|(_, s)| spd > *s).unwrap_or(true)
                    {
                        best_eth = Some((friendly, spd));
                    }
                }
            }
            ptr = ad.Next;
        }
    }

    if let Some((name, spd)) = best_eth {
        return (NetConnKind::Ethernet, name, format_link_speed(spd));
    }
    if let Some((name, spd)) = best_wifi {
        return (NetConnKind::Wifi, name, format_link_speed(spd));
    }
    (NetConnKind::Offline, "Offline".to_string(), "Disconnected".to_string())
}

fn query_active_power_plan() -> PowerPlanKind {
    unsafe {
        let Ok(lib) = Library::new("powrprof.dll") else {
            return PowerPlanKind::Balanced;
        };
        let Ok(get_active) = lib.get::<unsafe extern "system" fn(*const c_void, *mut *mut GUID) -> u32>(
            b"PowerGetActiveScheme\0",
        ) else {
            return PowerPlanKind::Balanced;
        };
        let mut guid_ptr: *mut GUID = std::ptr::null_mut();
        let rc = get_active(std::ptr::null(), &mut guid_ptr);
        if rc != 0 || guid_ptr.is_null() {
            return PowerPlanKind::Balanced;
        }
        let g = *guid_ptr;
        // Free via kernel32 LocalFree
        if let Ok(k32) = Library::new("kernel32.dll") {
            if let Ok(local_free) =
                k32.get::<unsafe extern "system" fn(*mut c_void) -> *mut c_void>(b"LocalFree\0")
            {
                let _ = local_free(guid_ptr as *mut c_void);
            }
        }
        PowerPlanKind::from_guid(g)
    }
}

fn set_active_power_plan(guid: GUID) -> bool {
    unsafe {
        let Ok(lib) = Library::new("powrprof.dll") else {
            return false;
        };
        let Ok(set_active) = lib.get::<unsafe extern "system" fn(*const c_void, *const GUID) -> u32>(
            b"PowerSetActiveScheme\0",
        ) else {
            return false;
        };
        set_active(std::ptr::null(), &guid) == 0
    }
}

fn probe_bluetooth_radio() -> bool {
    #[repr(C)]
    struct BtFindParams {
        dw_size: u32,
    }
    unsafe {
        let Ok(lib) = Library::new("bthprops.cpl") else {
            return false;
        };
        let Ok(find_first) = lib.get::<unsafe extern "system" fn(*const BtFindParams, *mut *mut c_void) -> *mut c_void>(
            b"BluetoothFindFirstRadio\0",
        ) else {
            return false;
        };
        let Ok(find_close) = lib.get::<unsafe extern "system" fn(*mut c_void) -> BOOL>(
            b"BluetoothFindRadioClose\0",
        ) else {
            return false;
        };
        let params = BtFindParams {
            dw_size: std::mem::size_of::<BtFindParams>() as u32,
        };
        let mut h_radio: *mut c_void = std::ptr::null_mut();
        let h_find = find_first(&params, &mut h_radio);
        if !h_find.is_null() {
            let _ = find_close(h_find);
            if !h_radio.is_null() {
                let _ = windows::Win32::Foundation::CloseHandle(
                    windows::Win32::Foundation::HANDLE(h_radio),
                );
            }
            true
        } else {
            false
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PhysicalMonitor {
    h_physical: *mut c_void,
    sz_desc: [u16; 128],
}

fn query_primary_monitor_brightness() -> Option<u32> {
    unsafe {
        let lib = Library::new("dxva2.dll").ok()?;
        let get_count = lib
            .get::<unsafe extern "system" fn(HMONITOR, *mut u32) -> BOOL>(
                b"GetNumberOfPhysicalMonitorsFromHMONITOR\0",
            )
            .ok()?;
        let get_mons = lib
            .get::<unsafe extern "system" fn(HMONITOR, u32, *mut PhysicalMonitor) -> BOOL>(
                b"GetPhysicalMonitorsFromHMONITOR\0",
            )
            .ok()?;
        let get_br = lib
            .get::<unsafe extern "system" fn(*mut c_void, *mut u32, *mut u32, *mut u32) -> BOOL>(
                b"GetMonitorBrightness\0",
            )
            .ok()?;
        let destroy = lib
            .get::<unsafe extern "system" fn(u32, *mut PhysicalMonitor) -> BOOL>(
                b"DestroyPhysicalMonitors\0",
            )
            .ok()?;

        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut count = 0u32;
        if !get_count(hmon, &mut count).as_bool() || count == 0 {
            return None;
        }
        let mut mons = vec![
            PhysicalMonitor {
                h_physical: std::ptr::null_mut(),
                sz_desc: [0u16; 128],
            };
            count as usize
        ];
        if !get_mons(hmon, count, mons.as_mut_ptr()).as_bool() {
            return None;
        }
        let (mut min_b, mut cur_b, mut max_b) = (0u32, 0u32, 100u32);
        let ok = get_br(mons[0].h_physical, &mut min_b, &mut cur_b, &mut max_b).as_bool();
        let _ = destroy(count, mons.as_mut_ptr());
        if ok && max_b > min_b {
            Some(((cur_b.saturating_sub(min_b)) * 100 / (max_b - min_b)).min(100))
        } else {
            None
        }
    }
}

fn set_primary_monitor_brightness(pct: u32) -> bool {
    unsafe {
        let Ok(lib) = Library::new("dxva2.dll") else {
            return false;
        };
        let Ok(get_count) = lib.get::<unsafe extern "system" fn(HMONITOR, *mut u32) -> BOOL>(
            b"GetNumberOfPhysicalMonitorsFromHMONITOR\0",
        ) else {
            return false;
        };
        let Ok(get_mons) = lib
            .get::<unsafe extern "system" fn(HMONITOR, u32, *mut PhysicalMonitor) -> BOOL>(
                b"GetPhysicalMonitorsFromHMONITOR\0",
            )
        else {
            return false;
        };
        let Ok(get_br) = lib
            .get::<unsafe extern "system" fn(*mut c_void, *mut u32, *mut u32, *mut u32) -> BOOL>(
                b"GetMonitorBrightness\0",
            )
        else {
            return false;
        };
        let Ok(set_br) = lib
            .get::<unsafe extern "system" fn(*mut c_void, u32) -> BOOL>(b"SetMonitorBrightness\0")
        else {
            return false;
        };
        let Ok(destroy) = lib
            .get::<unsafe extern "system" fn(u32, *mut PhysicalMonitor) -> BOOL>(
                b"DestroyPhysicalMonitors\0",
            )
        else {
            return false;
        };

        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut count = 0u32;
        if !get_count(hmon, &mut count).as_bool() || count == 0 {
            return false;
        }
        let mut mons = vec![
            PhysicalMonitor {
                h_physical: std::ptr::null_mut(),
                sz_desc: [0u16; 128],
            };
            count as usize
        ];
        if !get_mons(hmon, count, mons.as_mut_ptr()).as_bool() {
            return false;
        }
        let (mut min_b, mut cur_b, mut max_b) = (0u32, 50u32, 100u32);
        let got = get_br(mons[0].h_physical, &mut min_b, &mut cur_b, &mut max_b).as_bool();
        let target = if got && max_b > min_b {
            min_b + ((max_b - min_b) * pct.min(100)) / 100
        } else {
            pct.min(100)
        };
        let ok = set_br(mons[0].h_physical, target).as_bool();
        let _ = destroy(count, mons.as_mut_ptr());
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_plan_guid_roundtrip_and_link_speed_formatting() {
        assert_eq!(PowerPlanKind::from_guid(GUID_BALANCED), PowerPlanKind::Balanced);
        assert_eq!(PowerPlanKind::from_guid(GUID_HIGH_PERF), PowerPlanKind::HighPerformance);
        assert_eq!(PowerPlanKind::from_guid(GUID_POWER_SAVER), PowerPlanKind::PowerSaver);
        assert_eq!(
            PowerPlanKind::from_guid(GUID_ULTIMATE_PERF),
            PowerPlanKind::UltimatePerformance
        );
        assert_eq!(format_link_speed(2_500_000_000), "2.5 Gbps");
        assert_eq!(format_link_speed(1_000_000_000), "1 Gbps");
        assert_eq!(format_link_speed(866_000_000), "866 Mbps");
    }
}
