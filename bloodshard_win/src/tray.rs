//! Zero-injection Windows 11 System Tray resurrection (`Shell_TrayWnd` `WM_COPYDATA` proxy +
//! `HKCU\Control Panel\NotifyIconSettings` live running-process companion + native Win32 click routing).
//!
//! Safety invariants:
//! - ZERO DLL injection, ZERO `ReadProcessMemory`, ZERO admin elevation (100% anti-cheat safe).
//! - Always forwards every incoming `WM_COPYDATA` tray packet directly to Explorer's real
//!   `Shell_TrayWnd` so Windows itself remains 100% synchronized.
//! - Prunes stale/exited tray icons automatically via `IsWindow` / process snapshot checks.
//! - Supports per-icon user customization (`Pinned` inline on the Tray Pill, `Overflow` inside
//!   the frosted-glass `^` popup, or `Hidden`), initialized from Windows' own `IsPromoted` setting
//!   and persisted in `%LOCALAPPDATA%\BloodShard\tray_prefs.json`.

#![allow(dead_code)]

use crate::apps::{extract_path_icon_pixels, hicon_to_pbgra, IconPixels};
use crate::config::app_data_dir;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::{GUID, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    REG_DWORD, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{
    NIN_SELECT, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW,
    DestroyWindow, EnumWindows, FindWindowExW, GetClassNameW, GetCursorPos, GetWindowLongPtrW,
    GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
    PostMessageW, RegisterClassW, RegisterWindowMessageW, SendMessageTimeoutW, SendNotifyMessageW,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE, GWL_STYLE,
    GWL_USERDATA, HICON, HWND_BROADCAST, HWND_TOPMOST, MSGFLT_ALLOW, SMTO_ABORTIFHUNG,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_RESTORE, SW_SHOW, WM_CONTEXTMENU, WM_COPYDATA,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP, WNDCLASSW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const SH_TRAY_DATA_SIGNATURE: u32 = 0x3475_3423;
const ASFW_ANY: u32 = u32::MAX;
const NIF_MESSAGE: u32 = 0x0000_0001;
const NIF_ICON: u32 = 0x0000_0002;
const NIF_TIP: u32 = 0x0000_0004;
const NIF_STATE: u32 = 0x0000_0008;
const NIF_GUID: u32 = 0x0000_0020;
const NIS_HIDDEN: u32 = 0x0000_0001;
const NOTIFYICON_VERSION_4: u32 = 4;

/// 32-bit wire layout used by `shell32.dll` for `WM_COPYDATA` (`dwData == 1`) even on x64 Windows.
#[repr(C, packed)]
#[derive(Clone, Copy)]
struct NotifyIconDataWire {
    cb_size: u32,
    hwnd: u32,
    uid: u32,
    u_flags: u32,
    u_callback_message: u32,
    h_icon: u32,
    sz_tip: [u16; 128],
    dw_state: u32,
    dw_state_mask: u32,
    sz_info: [u16; 256],
    u_version: u32,
    sz_info_title: [u16; 64],
    dw_info_flags: u32,
    guid_item: GUID,
    h_balloon_icon: u32,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct ShellTrayDataWire {
    dw_signature: u32,
    dw_message: u32,
    nid: NotifyIconDataWire,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrayPlacement {
    Pinned,
    Overflow,
    Hidden,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrayPrefs {
    /// Keyed by stable lowercase icon key (exe filename or guid/uid) -> placement.
    pub placements: HashMap<String, TrayPlacement>,
}

impl TrayPrefs {
    pub fn path() -> PathBuf {
        app_data_dir().join("tray_prefs.json")
    }

    pub fn load() -> Self {
        fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let p = Self::path();
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(p, json);
        }
    }
}

/// A single live or registry-companion system tray icon rendered on the Tray Pill or Overflow Popup.
#[derive(Debug, Clone)]
pub struct TrayIconEntry {
    /// Stable preference key (e.g. `"steam.exe"`, `"discord.exe"`, or `"hwnd:..."`).
    pub pref_key: String,
    /// Unique runtime identity (`hwnd:uid` or `reg:exe`).
    pub runtime_id: String,
    pub label: String,
    pub exe_path: String,
    pub target_hwnd: isize,
    pub uid: u32,
    pub callback_msg: u32,
    pub version: u32,
    pub is_live_callback: bool,
    pub default_promoted: bool,
    pub placement: TrayPlacement,
    /// Cached 32x32 premultiplied BGRA pixels captured directly from live `HICON` or exe icon.
    pub icon_pixels: Option<IconPixels>,
    /// Incremented whenever `icon_pixels` updates so the Direct2D texture cache invalidates cleanly.
    pub icon_rev: u32,
}

#[derive(Debug, Clone)]
struct LiveTrayRecord {
    pref_key: String,
    runtime_id: String,
    target_hwnd: isize,
    uid: u32,
    callback_msg: u32,
    version: u32,
    tooltip: String,
    exe_path: String,
    hidden_by_app: bool,
    icon_pixels: Option<IconPixels>,
    icon_rev: u32,
}

#[derive(Debug, Clone)]
struct RegNotifyApp {
    exe_lower: String,
    exe_path: String,
    tooltip: String,
    is_promoted: bool,
}

struct ProxyWndState {
    real_explorer_tray: HWND,
    host_hwnd: HWND,
    notify_msg: u32,
    tb_created_msg: u32,
    last_broadcast_at: Option<Instant>,
    re_nudged_hwnds: HashSet<isize>,
    live_items: HashMap<String, LiveTrayRecord>,
    dirty: bool,
}

pub struct SystemTrayManager {
    proxy_hwnd: HWND,
    state: Box<ProxyWndState>,
    prefs: TrayPrefs,
    reg_promoted_map: HashMap<String, RegNotifyApp>,
    entries: Vec<TrayIconEntry>,
    last_reg_scan_tick: u32,
}

impl SystemTrayManager {
    /// Creates the zero-injection `Shell_TrayWnd` message proxy (forwarding all packets to Explorer's
    /// real taskbar), broadcasts `TaskbarCreated` once so running apps populate live icons, and loads
    /// companion entries from `HKCU\Control Panel\NotifyIconSettings` for apps that ignore `TaskbarCreated`.
    pub fn start(host_hwnd: HWND, notify_msg: u32) -> Self {
        let real_explorer_tray = find_explorer_shell_tray_hwnd();
        let prefs = TrayPrefs::load();
        let reg_promoted_map = scan_notify_icon_settings_registry();

        let tb_created_msg = unsafe {
            let msg_name = HSTRING::from("TaskbarCreated");
            RegisterWindowMessageW(PCWSTR(msg_name.as_ptr()))
        };
        let mut state = Box::new(ProxyWndState {
            real_explorer_tray,
            host_hwnd,
            notify_msg,
            tb_created_msg,
            last_broadcast_at: None,
            re_nudged_hwnds: HashSet::new(),
            live_items: HashMap::new(),
            dirty: false,
        });

        let proxy_hwnd = create_tray_proxy_window(&mut state);

        let mut mgr = Self {
            proxy_hwnd,
            state,
            prefs,
            reg_promoted_map,
            entries: Vec::new(),
            last_reg_scan_tick: 0,
        };
        mgr.rebuild_entries();
        mgr
    }

    /// True if any running registry-known tray app has not yet delivered its live `WM_COPYDATA` registration.
    pub fn has_unregistered_companions(&self) -> bool {
        self.entries.iter().any(|e| !e.is_live_callback)
    }

    /// Re-asserts our `Shell_TrayWnd` proxy at top of Z-order and broadcasts `TaskbarCreated`
    /// asynchronously so Steam, Discord, Telegram, iFi, Stream Deck, etc. deliver live tray
    /// callbacks (enabling their real native right-click context menus!).
    pub fn broadcast_taskbar_created(&mut self) {
        if !self.proxy_hwnd.0.is_null() {
            self.state.last_broadcast_at = Some(Instant::now());
            self.state.re_nudged_hwnds.clear();
            unsafe {
                let _ = SetWindowPos(
                    self.proxy_hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
                if self.state.tb_created_msg != 0 {
                    // Use SendNotifyMessageW (non-blocking, Explorer's exact broadcast API) so
                    // both 32-bit & 64-bit tray apps (Steam, Discord, Telegram, etc.) re-register!
                    let _ = SendNotifyMessageW(
                        HWND_BROADCAST,
                        self.state.tb_created_msg,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        }
    }

    pub fn live_count(&self) -> usize {
        self.state.live_items.len()
    }

    pub fn debug_dump_live(&self) {
        for rec in self.state.live_items.values() {
            println!(
                "  LIVE_RAW id={} hidden={} ver={} cb=0x{:x} uid={} hwnd=0x{:x} exe={} tip={:?}",
                rec.runtime_id,
                rec.hidden_by_app,
                rec.version,
                rec.callback_msg,
                rec.uid,
                rec.target_hwnd,
                rec.exe_path,
                rec.tooltip
            );
        }
    }

    pub fn entries(&self) -> &[TrayIconEntry] {
        &self.entries
    }

    pub fn pinned_entries(&self) -> Vec<&TrayIconEntry> {
        self.entries
            .iter()
            .filter(|e| e.placement == TrayPlacement::Pinned)
            .collect()
    }

    pub fn overflow_entries(&self) -> Vec<&TrayIconEntry> {
        self.entries
            .iter()
            .filter(|e| e.placement == TrayPlacement::Overflow)
            .collect()
    }

    /// Computes desired logical DIP width for the System Tray glass pill based on pinned count.
    pub fn desired_pill_width_dip(&self) -> f32 {
        let pinned = self
            .entries
            .iter()
            .filter(|e| e.placement == TrayPlacement::Pinned)
            .count()
            .min(8);
        // Chevron button (26px) + each pinned icon slot (26px) + horizontal padding (18px)
        let w = 18.0 + 26.0 + (pinned as f32) * 26.0;
        w.clamp(46.0, 256.0)
    }

    /// Refreshes entries if live `WM_COPYDATA` updates arrived or on periodic prune/companion sync.
    pub fn poll_and_prune(&mut self, force_full_sync: bool) -> bool {
        self.last_reg_scan_tick = self.last_reg_scan_tick.wrapping_add(1);
        let mut changed = self.state.dirty;
        self.state.dirty = false;

        // Prune dead live HWNDs
        let before = self.state.live_items.len();
        self.state.live_items.retain(|_, rec| unsafe {
            rec.target_hwnd != 0 && IsWindow(HWND(rec.target_hwnd as *mut c_void)).as_bool()
        });
        if self.state.live_items.len() != before {
            changed = true;
        }

        // Refresh registry companion list every ~10 seconds (or when forced)
        if force_full_sync || self.last_reg_scan_tick % 10 == 0 {
            self.reg_promoted_map = scan_notify_icon_settings_registry();
            changed = true;
        }

        if changed {
            self.rebuild_entries();
        }
        changed
    }

    pub fn set_placement(&mut self, pref_key: &str, placement: TrayPlacement) {
        self.prefs
            .placements
            .insert(pref_key.to_ascii_lowercase(), placement);
        self.prefs.save();
        self.rebuild_entries();
    }

    pub fn cycle_unhide_all(&mut self) {
        for v in self.prefs.placements.values_mut() {
            if *v == TrayPlacement::Hidden {
                *v = TrayPlacement::Overflow;
            }
        }
        self.prefs.save();
        self.rebuild_entries();
    }

    pub fn hidden_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.placement == TrayPlacement::Hidden)
            .count()
    }

    /// Dispatches a native left-click, double-click, or right-click to the owning tray app
    /// using Windows Explorer's exact `SendNotifyMessageW` + `AllowSetForegroundWindow` protocol.
    pub fn activate_icon(&self, runtime_id: &str, right_click: bool, double_click: bool) {
        let Some(entry) = self.entries.iter().find(|e| e.runtime_id == runtime_id) else {
            return;
        };

        if entry.is_live_callback && entry.target_hwnd != 0 && entry.callback_msg != 0 {
            let target = HWND(entry.target_hwnd as *mut c_void);
            unsafe {
                let mut pid: u32 = 0;
                GetWindowThreadProcessId(target, Some(&mut pid));
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                if pid != 0 {
                    let _ = AllowSetForegroundWindow(pid);
                }
                let _ = SetForegroundWindow(target);

                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let packed_pt = (((pt.y as i16) as u16 as usize) << 16)
                    | ((pt.x as i16) as u16 as usize);

                // Qt (0x8065: Telegram/Stream Deck), WinUI (0x500: G HUB), and explicit v4 apps
                // expect NOTIFYICON_VERSION_4 (wParam = screen coords, lParam = uid<<16 | msg + WM_CONTEXTMENU).
                let use_v4 = entry.version >= NOTIFYICON_VERSION_4
                    || entry.callback_msg == 0x8065
                    || entry.callback_msg == 0x0500
                    || entry.callback_msg == 0x8000;

                if use_v4 {
                    let uid_hi = ((entry.uid as u16) as usize) << 16;
                    if right_click {
                        let _ = SendNotifyMessageW(
                            target,
                            entry.callback_msg,
                            WPARAM(packed_pt),
                            LPARAM((uid_hi | (WM_RBUTTONDOWN as usize)) as isize),
                        );
                        let _ = SendNotifyMessageW(
                            target,
                            entry.callback_msg,
                            WPARAM(packed_pt),
                            LPARAM((uid_hi | (WM_RBUTTONUP as usize)) as isize),
                        );
                        let _ = SendNotifyMessageW(
                            target,
                            entry.callback_msg,
                            WPARAM(packed_pt),
                            LPARAM((uid_hi | (WM_CONTEXTMENU as usize)) as isize),
                        );
                    } else if double_click {
                        let _ = SendNotifyMessageW(
                            target,
                            entry.callback_msg,
                            WPARAM(packed_pt),
                            LPARAM((uid_hi | (WM_LBUTTONDBLCLK as usize)) as isize),
                        );
                    } else {
                        let _ = SendNotifyMessageW(
                            target,
                            entry.callback_msg,
                            WPARAM(packed_pt),
                            LPARAM((uid_hi | (WM_LBUTTONDOWN as usize)) as isize),
                        );
                        let _ = SendNotifyMessageW(
                            target,
                            entry.callback_msg,
                            WPARAM(packed_pt),
                            LPARAM((uid_hi | (WM_LBUTTONUP as usize)) as isize),
                        );
                        let _ = SendNotifyMessageW(
                            target,
                            entry.callback_msg,
                            WPARAM(packed_pt),
                            LPARAM((uid_hi | (NIN_SELECT as usize)) as isize),
                        );
                    }
                } else {
                    let wp = WPARAM(entry.uid as usize);
                    if right_click {
                        let _ = SendNotifyMessageW(
                            target,
                            entry.callback_msg,
                            wp,
                            LPARAM(WM_RBUTTONDOWN as isize),
                        );
                        let _ = SendNotifyMessageW(
                            target,
                            entry.callback_msg,
                            wp,
                            LPARAM(WM_RBUTTONUP as isize),
                        );
                    } else if double_click {
                        let _ = SendNotifyMessageW(
                            target,
                            entry.callback_msg,
                            wp,
                            LPARAM(WM_LBUTTONDBLCLK as isize),
                        );
                    } else {
                        let _ = SendNotifyMessageW(
                            target,
                            entry.callback_msg,
                            wp,
                            LPARAM(WM_LBUTTONDOWN as isize),
                        );
                        let _ = SendNotifyMessageW(
                            target,
                            entry.callback_msg,
                            wp,
                            LPARAM(WM_LBUTTONUP as isize),
                        );
                    }
                }
            }
            return;
        }

        // Registry-companion item: if right-clicking Steam specifically while Steam hasn't yet
        // sent its periodic NIM_ADD, dispatch cleanly to Steam's vguiPopupWindow tray owner (cb 0x401, uid 1)!
        if right_click && entry.pref_key == "steam.exe" {
            if let Some(steam_tray_hwnd) = find_steam_tray_owner_hwnd() {
                unsafe {
                    let mut pid: u32 = 0;
                    GetWindowThreadProcessId(steam_tray_hwnd, Some(&mut pid));
                    let _ = AllowSetForegroundWindow(ASFW_ANY);
                    if pid != 0 {
                        let _ = AllowSetForegroundWindow(pid);
                    }
                    let _ = SetForegroundWindow(steam_tray_hwnd);
                    let _ = SendNotifyMessageW(
                        steam_tray_hwnd,
                        0x0401,
                        WPARAM(1),
                        LPARAM(WM_RBUTTONDOWN as isize),
                    );
                    let _ = SendNotifyMessageW(
                        steam_tray_hwnd,
                        0x0401,
                        WPARAM(1),
                        LPARAM(WM_RBUTTONUP as isize),
                    );
                }
                return;
            }
        }

        // Registry-companion item (e.g. NVIDIA App or UWP helper that ignored TaskbarCreated):
        // focus any existing window for that executable, or launch it cleanly.
        if !entry.exe_path.is_empty() {
            if !focus_existing_window_for_exe(&entry.exe_path) && Path::new(&entry.exe_path).exists()
            {
                let _ = std::process::Command::new(&entry.exe_path).spawn();
            }
        }
    }

    fn rebuild_entries(&mut self) {
        let mut out: Vec<TrayIconEntry> = Vec::new();
        let mut seen_exes: HashSet<String> = HashSet::new();

        // 1. Live WM_COPYDATA tray icons (highest fidelity: live HICON, tooltip, native menus!)
        for rec in self.state.live_items.values() {
            if rec.hidden_by_app {
                continue;
            }
            let exe_lower = exe_file_lower(&rec.exe_path);
            if is_ignored_companion_exe(&exe_lower) {
                continue;
            }
            if !exe_lower.is_empty() {
                seen_exes.insert(exe_lower.clone());
            }
            let reg_info = self.reg_promoted_map.get(&exe_lower);
            let default_promoted = reg_info.map(|r| r.is_promoted).unwrap_or(false);
            let placement = self
                .prefs
                .placements
                .get(&rec.pref_key)
                .copied()
                .unwrap_or(if default_promoted {
                    TrayPlacement::Pinned
                } else {
                    TrayPlacement::Overflow
                });
            let raw_label = if !rec.tooltip.trim().is_empty() {
                rec.tooltip.trim().to_string()
            } else if let Some(r) = reg_info {
                if !r.tooltip.is_empty() {
                    r.tooltip.clone()
                } else {
                    pretty_exe_label(&exe_lower)
                }
            } else {
                pretty_exe_label(&exe_lower)
            };
            let label = sanitize_tray_label(&raw_label);
            let icon_pixels = rec
                .icon_pixels
                .clone()
                .or_else(|| extract_path_icon_pixels(&rec.exe_path));

            out.push(TrayIconEntry {
                pref_key: rec.pref_key.clone(),
                runtime_id: rec.runtime_id.clone(),
                label,
                exe_path: rec.exe_path.clone(),
                target_hwnd: rec.target_hwnd,
                uid: rec.uid,
                callback_msg: rec.callback_msg,
                version: rec.version,
                is_live_callback: true,
                default_promoted,
                placement,
                icon_pixels,
                icon_rev: rec.icon_rev,
            });
        }

        // 2. Companion running-process check against `HKCU\Control Panel\NotifyIconSettings`
        //    so apps that ignore `TaskbarCreated` (like NVIDIA App, SecurityHealthSystray, etc.)
        //    still appear automatically while running (deduplicated by label so multi-helper suites
        //    like NVIDIA Container + Overlay don't show duplicate icons).
        let running_exes = snapshot_running_exe_names();
        let mut seen_labels: HashSet<String> = out
            .iter()
            .map(|e| e.label.to_ascii_lowercase())
            .collect();
        for (exe_lower, reg) in &self.reg_promoted_map {
            if seen_exes.contains(exe_lower) || !running_exes.contains(exe_lower) {
                continue;
            }
            if is_ignored_companion_exe(exe_lower) {
                continue;
            }
            let pref_key = exe_lower.clone();
            let placement = self
                .prefs
                .placements
                .get(&pref_key)
                .copied()
                .unwrap_or(if reg.is_promoted {
                    TrayPlacement::Pinned
                } else {
                    TrayPlacement::Overflow
                });
            let raw_label = if !reg.tooltip.trim().is_empty() {
                reg.tooltip.trim().to_string()
            } else {
                pretty_exe_label(exe_lower)
            };
            let label = sanitize_tray_label(&raw_label);
            let lbl_key = label.to_ascii_lowercase();
            if !seen_labels.insert(lbl_key) {
                continue;
            }
            let icon_pixels = extract_path_icon_pixels(&reg.exe_path);
            out.push(TrayIconEntry {
                pref_key,
                runtime_id: format!("reg:{exe_lower}"),
                label,
                exe_path: reg.exe_path.clone(),
                target_hwnd: 0,
                uid: 0,
                callback_msg: 0,
                version: 0,
                is_live_callback: false,
                default_promoted: reg.is_promoted,
                placement,
                icon_pixels,
                icon_rev: 1,
            });
        }

        // Deterministic sort: live callback items first, then alphabetical by label
        out.sort_by(|a, b| {
            b.is_live_callback
                .cmp(&a.is_live_callback)
                .then_with(|| a.label.to_ascii_lowercase().cmp(&b.label.to_ascii_lowercase()))
        });
        self.entries = out;
    }
}

impl Drop for SystemTrayManager {
    fn drop(&mut self) {
        if !self.proxy_hwnd.0.is_null() {
            unsafe {
                SetWindowLongPtrW(self.proxy_hwnd, GWL_USERDATA, 0);
                let _ = DestroyWindow(self.proxy_hwnd);
            }
            self.proxy_hwnd = HWND::default();
        }
    }
}

fn sanitize_tray_label(s: &str) -> String {
    s.replace(['\r', '\n', '\u{202a}', '\u{202c}'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn find_explorer_shell_tray_hwnd() -> HWND {
    let my_pid = std::process::id();
    unsafe {
        let cls = HSTRING::from("Shell_TrayWnd");
        let mut prev = HWND::default();
        loop {
            match FindWindowExW(
                HWND::default(),
                prev,
                PCWSTR::from_raw(cls.as_ptr()),
                PCWSTR::null(),
            ) {
                Ok(h) if !h.0.is_null() => {
                    let mut pid: u32 = 0;
                    GetWindowThreadProcessId(h, Some(&mut pid));
                    if pid != my_pid {
                        return h;
                    }
                    prev = h;
                }
                _ => break,
            }
        }
    }
    HWND::default()
}

fn create_tray_proxy_window(state: &mut Box<ProxyWndState>) -> HWND {
    unsafe {
        let Ok(hinstance) = GetModuleHandleW(None) else {
            return HWND::default();
        };
        let cls = HSTRING::from("Shell_TrayWnd");
        let _ = RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(tray_proxy_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(cls.as_ptr()),
            ..Default::default()
        });
        // CRITICAL: `FindWindowW("Shell_TrayWnd", NULL)` walks top-level windows in Z-order
        // (topmost windows first). Explorer's real `Shell_TrayWnd` has `WS_EX_TOPMOST`, so our
        // proxy MUST also be `WS_EX_TOPMOST` and placed at `HWND_TOPMOST` so `shell32.dll` routes
        // `Shell_NotifyIconW` `WM_COPYDATA` packets to our proxy first (which immediately forwards
        // every packet to `real_explorer_tray` to keep Windows 100% synced!).
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(cls.as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            HWND::default(),
            None,
            hinstance,
            None,
        ) else {
            return HWND::default();
        };
        let ptr = (&mut **state as *mut ProxyWndState) as isize;
        SetWindowLongPtrW(hwnd, GWL_USERDATA, ptr);
        // Allow elevated & cross-IL tray apps to deliver WM_COPYDATA packets to our proxy!
        let _ = ChangeWindowMessageFilterEx(hwnd, WM_COPYDATA, MSGFLT_ALLOW, None);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        hwnd
    }
}

unsafe extern "system" fn tray_proxy_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWL_USERDATA) as *mut ProxyWndState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;

    if msg == WM_COPYDATA && lparam.0 != 0 {
        let cds = &*(lparam.0 as *const COPYDATASTRUCT);
        let mut suppress_forward = false;
        if cds.dwData == 1 && !cds.lpData.is_null() && (cds.cbData as usize) >= 8 {
            suppress_forward =
                handle_shell_tray_copydata(st, cds.lpData as *const u8, cds.cbData as usize);
        }

        // Always forward to Explorer's real Shell_TrayWnd so Windows stays 100% synced
        // (except synthetic probe-burst NIM_DELETE packets so Explorer never loses icons!).
        let mut forwarded_res: usize = 1;
        if !suppress_forward
            && !st.real_explorer_tray.0.is_null()
            && IsWindow(st.real_explorer_tray).as_bool()
        {
            let _ = SendMessageTimeoutW(
                st.real_explorer_tray,
                WM_COPYDATA,
                wparam,
                lparam,
                SMTO_ABORTIFHUNG,
                50,
                Some(&mut forwarded_res),
            );
        }
        // CRITICAL: Re-keep our proxy FIRST in Z-order after forwarding to Explorer so the
        // immediately following NIM_ADD / NIM_SETVERSION packet also routes through us!
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        return LRESULT(forwarded_res as isize);
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn handle_shell_tray_copydata(st: &mut ProxyWndState, bytes: *const u8, len: usize) -> bool {
    let min_header = std::mem::size_of::<u32>() * 8; // sig + msg + cbSize..hIcon
    if len < min_header {
        return false;
    }

    let sig = (bytes as *const u32).read_unaligned();
    if sig != SH_TRAY_DATA_SIGNATURE {
        return false;
    }
    let dw_message = (bytes.add(4) as *const u32).read_unaligned();

    // Safely read fields regardless of exact trailing struct size
    let nid_base = bytes.add(8);
    let nid_len = len - 8;
    if nid_len < 24 {
        return false;
    }

    let raw_hwnd = (nid_base.add(4) as *const u32).read_unaligned() as i32 as isize;
    let uid = (nid_base.add(8) as *const u32).read_unaligned();
    let u_flags = (nid_base.add(12) as *const u32).read_unaligned();
    let u_callback = (nid_base.add(16) as *const u32).read_unaligned();
    let raw_hicon = (nid_base.add(20) as *const u32).read_unaligned() as i32 as isize;

    if raw_hwnd == 0 {
        return false;
    }

    let runtime_id = format!("live:{raw_hwnd}:{uid}");
    let in_broadcast_burst = st
        .last_broadcast_at
        .map(|t| t.elapsed() < Duration::from_millis(1200))
        .unwrap_or(false);
    let mut suppress_forward = false;

    if dw_message == NIM_DELETE.0 {
        let target = HWND(raw_hwnd as *mut c_void);
        if in_broadcast_burst && IsWindow(target).as_bool() {
            // During our synthetic TaskbarCreated discovery burst, apps like Steam send NIM_DELETE
            // first (carrying their real hwnd, uid, callback_msg=0x401, hicon, and tooltip!) before
            // re-adding later. Keep Explorer untouched (suppress_forward = true) and record the
            // live callback metadata immediately instead of discarding it!
            suppress_forward = true;
            if u_callback == 0 {
                return true;
            }
            // Fall through to record live hwnd + uid + callback_msg + icon!
        } else {
            if st.live_items.remove(&runtime_id).is_some() {
                st.dirty = true;
                let _ = PostMessageW(st.host_hwnd, st.notify_msg, WPARAM(0), LPARAM(0));
            }
            return false;
        }
    }

    if dw_message != NIM_ADD.0
        && dw_message != NIM_MODIFY.0
        && dw_message != NIM_SETVERSION.0
        && dw_message != NIM_DELETE.0
    {
        return false;
    }

    // Read optional tip, state, version, guid if within cbData bounds
    let tip_offset = 24usize;
    let tip_text = if (u_flags & NIF_TIP) != 0 && nid_len >= tip_offset + 256 {
        read_utf16_z(nid_base.add(tip_offset) as *const u16, 128)
    } else if (u_flags & NIF_TIP) != 0 && nid_len >= tip_offset + 128 {
        read_utf16_z(nid_base.add(tip_offset) as *const u16, 64)
    } else {
        String::new()
    };

    let state_offset = tip_offset + 256; // after szTip[128]
    let (dw_state, dw_state_mask) = if nid_len >= state_offset + 8 {
        (
            (nid_base.add(state_offset) as *const u32).read_unaligned(),
            (nid_base.add(state_offset + 4) as *const u32).read_unaligned(),
        )
    } else {
        (0, 0)
    };

    let version_offset = state_offset + 8 + 512; // after szInfo[256]
    let u_version = if dw_message == NIM_SETVERSION.0 && nid_len >= version_offset + 4 {
        Some((nid_base.add(version_offset) as *const u32).read_unaligned())
    } else {
        None
    };

    let guid_offset = version_offset + 4 + 128 + 4; // after szInfoTitle[64] + dwInfoFlags
    let guid_key = if (u_flags & NIF_GUID) != 0 && nid_len >= guid_offset + 16 {
        let g = (nid_base.add(guid_offset) as *const GUID).read_unaligned();
        if g != GUID::zeroed() {
            Some(format!("{:08x}-{:04x}-{:04x}", g.data1, g.data2, g.data3))
        } else {
            None
        }
    } else {
        None
    };

    let exe_path = get_hwnd_exe_path(HWND(raw_hwnd as *mut c_void)).unwrap_or_default();
    let exe_lower = exe_file_lower(&exe_path);
    let pref_key = if !exe_lower.is_empty() {
        exe_lower
    } else if let Some(gk) = guid_key {
        format!("guid:{gk}")
    } else {
        format!("uid:{uid}")
    };

    let icon_pixels = if (u_flags & NIF_ICON) != 0 && raw_hicon != 0 {
        hicon_to_pbgra(HICON(raw_hicon as *mut c_void), 32, 32).filter(|px| {
            // Some Electron/tray apps pass an empty/all-transparent live HICON — fall back to exe icon!
            px.pbgra.chunks_exact(4).any(|bgra| bgra[3] > 8)
        })
    } else {
        None
    };

    let entry = st
        .live_items
        .entry(runtime_id.clone())
        .or_insert_with(|| LiveTrayRecord {
            pref_key: pref_key.clone(),
            runtime_id,
            target_hwnd: raw_hwnd,
            uid,
            callback_msg: u_callback,
            version: 0,
            tooltip: String::new(),
            exe_path: exe_path.clone(),
            hidden_by_app: false,
            icon_pixels: None,
            icon_rev: 0,
        });

    if !exe_path.is_empty() && entry.exe_path.is_empty() {
        entry.exe_path = exe_path;
        entry.pref_key = pref_key;
    }
    if (u_flags & NIF_MESSAGE) != 0 && u_callback != 0 {
        entry.callback_msg = u_callback;
    }
    if !tip_text.is_empty() {
        entry.tooltip = tip_text;
    }
    if (u_flags & NIF_STATE) != 0 && (dw_state_mask & NIS_HIDDEN) != 0 {
        entry.hidden_by_app = (dw_state & NIS_HIDDEN) != 0;
    }
    if let Some(v) = u_version {
        entry.version = v;
    }
    if let Some(px) = icon_pixels {
        entry.icon_pixels = Some(px);
        entry.icon_rev = entry.icon_rev.wrapping_add(1);
    }

    st.dirty = true;
    let _ = PostMessageW(st.host_hwnd, st.notify_msg, WPARAM(0), LPARAM(0));
    suppress_forward
}

unsafe fn read_utf16_z(ptr: *const u16, max_units: usize) -> String {
    let mut buf = Vec::with_capacity(max_units.min(128));
    for i in 0..max_units {
        let ch = ptr.add(i).read_unaligned();
        if ch == 0 {
            break;
        }
        buf.push(ch);
    }
    String::from_utf16_lossy(&buf)
}

fn get_hwnd_exe_path(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok && size > 0 {
            Some(String::from_utf16_lossy(&buf[..size as usize]))
        } else {
            None
        }
    }
}

fn scan_notify_icon_settings_registry() -> HashMap<String, RegNotifyApp> {
    let mut map = HashMap::new();
    unsafe {
        let subkey = HSTRING::from(r"Control Panel\NotifyIconSettings");
        let mut root = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut root,
        )
        .is_err()
        {
            return map;
        }

        let mut idx = 0u32;
        let mut name_buf = [0u16; 256];
        loop {
            let mut name_len = name_buf.len() as u32;
            let res = RegEnumKeyExW(
                root,
                idx,
                PWSTR(name_buf.as_mut_ptr()),
                &mut name_len,
                None,
                PWSTR::null(),
                None,
                None,
            );
            if res.is_err() {
                break;
            }
            idx += 1;
            let sub_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let sub_w = HSTRING::from(sub_name);
            let mut child = HKEY::default();
            if RegOpenKeyExW(root, PCWSTR(sub_w.as_ptr()), 0, KEY_READ, &mut child).is_ok() {
                if let Some(raw_exe) = read_reg_sz(child, "ExecutablePath") {
                    let exe_path = resolve_known_folder_guid_path(&raw_exe);
                    let exe_lower = exe_file_lower(&exe_path);
                    if !exe_lower.is_empty() {
                        let tooltip = read_reg_sz(child, "InitialTooltip").unwrap_or_default();
                        let is_promoted = read_reg_dword(child, "IsPromoted").unwrap_or(0) != 0;
                        let entry = map.entry(exe_lower.clone()).or_insert(RegNotifyApp {
                            exe_lower,
                            exe_path: exe_path.clone(),
                            tooltip: tooltip.clone(),
                            is_promoted,
                        });
                        if is_promoted {
                            entry.is_promoted = true;
                        }
                        if entry.tooltip.is_empty() && !tooltip.is_empty() {
                            entry.tooltip = tooltip;
                        }
                        if !Path::new(&entry.exe_path).exists() && Path::new(&exe_path).exists() {
                            entry.exe_path = exe_path;
                        }
                    }
                }
                let _ = RegCloseKey(child);
            }
        }
        let _ = RegCloseKey(root);
    }
    map
}

unsafe fn read_reg_sz(hkey: HKEY, name: &str) -> Option<String> {
    let wname = HSTRING::from(name);
    let mut ty = REG_VALUE_TYPE::default();
    let mut byte_len = 0u32;
    if RegQueryValueExW(
        hkey,
        PCWSTR(wname.as_ptr()),
        None,
        Some(&mut ty),
        None,
        Some(&mut byte_len),
    )
    .is_err()
        || ty != REG_SZ
        || byte_len < 2
    {
        return None;
    }
    let mut buf = vec![0u8; byte_len as usize];
    if RegQueryValueExW(
        hkey,
        PCWSTR(wname.as_ptr()),
        None,
        Some(&mut ty),
        Some(buf.as_mut_ptr()),
        Some(&mut byte_len),
    )
    .is_err()
    {
        return None;
    }
    let u16s: Vec<u16> = buf
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&v| v != 0)
        .collect();
    Some(String::from_utf16_lossy(&u16s))
}

unsafe fn read_reg_dword(hkey: HKEY, name: &str) -> Option<u32> {
    let wname = HSTRING::from(name);
    let mut ty = REG_VALUE_TYPE::default();
    let mut val = 0u32;
    let mut byte_len = std::mem::size_of::<u32>() as u32;
    if RegQueryValueExW(
        hkey,
        PCWSTR(wname.as_ptr()),
        None,
        Some(&mut ty),
        Some(&mut val as *mut u32 as *mut u8),
        Some(&mut byte_len),
    )
    .is_ok()
        && ty == REG_DWORD
    {
        Some(val)
    } else {
        None
    }
}

/// Resolves Windows Known Folder GUID prefixes stored in `NotifyIconSettings` (e.g.
/// `{6D809377-6AF0-444B-8957-A3773F02200E}\...` -> `C:\Program Files\...`).
fn resolve_known_folder_guid_path(raw: &str) -> String {
    let s = raw.trim();
    if let Some(rest) = s.strip_prefix("{6D809377-6AF0-444B-8957-A3773F02200E}") {
        return format!(r"C:\Program Files{rest}");
    }
    if let Some(rest) = s.strip_prefix("{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}") {
        return format!(r"C:\Program Files (x86){rest}");
    }
    if let Some(rest) = s.strip_prefix("{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}") {
        return format!(r"C:\Windows\System32{rest}");
    }
    if let Some(rest) = s.strip_prefix("{F38BF404-1D43-42F2-9305-67DE0B28FC23}") {
        return format!(r"C:\Windows{rest}");
    }
    s.to_string()
}

fn snapshot_running_exe_names() -> HashSet<String> {
    let mut set = HashSet::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return set;
        };
        let mut pe = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                let len = pe
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(pe.szExeFile.len());
                if len > 0 {
                    let name = String::from_utf16_lossy(&pe.szExeFile[..len]).to_ascii_lowercase();
                    set.insert(name);
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    set
}

fn focus_existing_window_for_exe(exe_path: &str) -> bool {
    let target_lower = exe_file_lower(exe_path);
    if target_lower.is_empty() {
        return false;
    }
    struct FindCtx {
        target_lower: String,
        found: HWND,
    }
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> windows::Win32::Foundation::BOOL {
        let ctx = &mut *(lparam.0 as *mut FindCtx);
        if IsWindowVisible(hwnd).as_bool() {
            if let Some(p) = get_hwnd_exe_path(hwnd) {
                if exe_file_lower(&p) == ctx.target_lower {
                    ctx.found = hwnd;
                    return windows::Win32::Foundation::BOOL(0);
                }
            }
        }
        windows::Win32::Foundation::BOOL(1)
    }
    let mut ctx = FindCtx {
        target_lower,
        found: HWND::default(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM((&mut ctx as *mut FindCtx) as isize));
        if !ctx.found.0.is_null() {
            if IsIconic(ctx.found).as_bool() {
                let _ = ShowWindow(ctx.found, SW_RESTORE);
            } else {
                let _ = ShowWindow(ctx.found, SW_SHOW);
            }
            let _ = SetForegroundWindow(ctx.found);
            return true;
        }
    }
    false
}

fn exe_file_lower(path: &str) -> String {
    let norm = path.replace('/', "\\");
    norm.rsplit('\\')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

fn pretty_exe_label(exe_lower: &str) -> String {
    let stem = exe_lower.strip_suffix(".exe").unwrap_or(exe_lower);
    match stem {
        "steam" => "Steam".to_string(),
        "discord" => "Discord".to_string(),
        "telegram" => "Telegram".to_string(),
        "googledrivefs" => "Google Drive".to_string(),
        "securityhealthsystray" => "Windows Security".to_string(),
        "ifiusbaudiocpl" => "iFi Audio".to_string(),
        "streamdeck" => "Stream Deck".to_string(),
        "lghub" | "lghub_system_tray" => "Logitech G HUB".to_string(),
        "nvcontainer" | "nvidia overlay" | "nvidia share" => "NVIDIA".to_string(),
        "geminiapplauncher" => "Gemini".to_string(),
        "spotify" => "Spotify".to_string(),
        _ => {
            let mut ch = stem.chars();
            match ch.next() {
                Some(first) => first.to_uppercase().collect::<String>() + ch.as_str(),
                None => "App".to_string(),
            }
        }
    }
}

fn is_ignored_companion_exe(exe_lower: &str) -> bool {
    matches!(
        exe_lower,
        "explorer.exe"
            | "firefox.exe"
            | "chrome.exe"
            | "msedge.exe"
            | "code.exe"
            | "bloodshard.exe"
            | "svchost.exe"
            | "sihost.exe"
            | "shellexperiencehost.exe"
            | "searchhost.exe"
            | "runtimebroker.exe"
            | "taskhostw.exe"
            | "dwm.exe"
            | "monotificationux.exe"
            | "efsui.exe"
            | "ctfmon.exe"
            | "conhost.exe"
    )
}

/// Zero-injection fallback locator for Steam's hidden `vguiPopupWindow` tray-icon owner window
/// (used only if Steam hasn't yet sent its periodic `NIM_ADD` after BloodShard starts).
fn find_steam_tray_owner_hwnd() -> Option<HWND> {
    struct SteamFindCtx {
        found: HWND,
    }
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> windows::Win32::Foundation::BOOL {
        let ctx = &mut *(lparam.0 as *mut SteamFindCtx);
        if IsWindowVisible(hwnd).as_bool() {
            return windows::Win32::Foundation::BOOL(1);
        }
        let mut cls = [0u16; 48];
        let clen = GetClassNameW(hwnd, &mut cls) as usize;
        if clen == 0 || String::from_utf16_lossy(&cls[..clen]) != "vguiPopupWindow" {
            return windows::Win32::Foundation::BOOL(1);
        }
        if GetWindowTextLengthW(hwnd) != 0 {
            return windows::Win32::Foundation::BOOL(1);
        }
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        // Steam's tray owner window has WS_CAPTION/WS_SYSMENU (0x00ca0000) and WS_EX_WINDOWEDGE (0x100)
        if (style & 0x00CA_0000) == 0x00CA_0000 && (ex & 0x0100) != 0 {
            if let Some(exe) = get_hwnd_exe_path(hwnd) {
                if exe_file_lower(&exe) == "steam.exe" {
                    ctx.found = hwnd;
                    return windows::Win32::Foundation::BOOL(0);
                }
            }
        }
        windows::Win32::Foundation::BOOL(1)
    }

    let mut ctx = SteamFindCtx {
        found: HWND::default(),
    };
    unsafe {
        let _ = EnumWindows(
            Some(enum_proc),
            LPARAM(&mut ctx as *mut SteamFindCtx as isize),
        );
    }
    (!ctx.found.0.is_null()).then_some(ctx.found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_known_folder_guids_and_labels() {
        assert_eq!(
            resolve_known_folder_guid_path(
                "{6D809377-6AF0-444B-8957-A3773F02200E}\\NVIDIA\\app.exe"
            ),
            r"C:\Program Files\NVIDIA\app.exe"
        );
        assert_eq!(
            resolve_known_folder_guid_path(
                "{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}\\Steam\\steam.exe"
            ),
            r"C:\Program Files (x86)\Steam\steam.exe"
        );
        assert_eq!(pretty_exe_label("ifiusbaudiocpl.exe"), "iFi Audio");
        assert_eq!(pretty_exe_label("googledrivefs.exe"), "Google Drive");
    }

    #[test]
    fn tray_prefs_json_roundtrip() {
        let mut p = TrayPrefs::default();
        p.placements
            .insert("steam.exe".to_string(), TrayPlacement::Pinned);
        p.placements
            .insert("discord.exe".to_string(), TrayPlacement::Overflow);
        p.placements
            .insert("lghub.exe".to_string(), TrayPlacement::Hidden);
        let j = serde_json::to_string(&p).expect("serialize");
        let parsed: TrayPrefs = serde_json::from_str(&j).expect("deserialize");
        assert_eq!(parsed.placements.get("steam.exe"), Some(&TrayPlacement::Pinned));
        assert_eq!(parsed.placements.get("discord.exe"), Some(&TrayPlacement::Overflow));
        assert_eq!(parsed.placements.get("lghub.exe"), Some(&TrayPlacement::Hidden));
    }
}
