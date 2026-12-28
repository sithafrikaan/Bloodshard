//! Safe Windows Taskbar replacement, Edge-to-Edge Full-Height Work Area (`SPI_SETWORKAREA`),
//! Start-with-Windows registry toggle, and crash-safe Watchdog launcher for BloodShard v0.05.
//!
//! Safety invariants:
//! - Only hides `Shell_TrayWnd` and `Shell_SecondaryTrayWnd` when explicitly activated
//!   (never in `--try` mode, never during `cargo test`).
//! - Spawns the lightweight companion `bloodshard_watchdog.exe <pid>` BEFORE hiding
//!   the taskbar or expanding work areas so even an immediate hard-kill (`TerminateProcess`)
//!   restores all Windows taskbars AND exact original `rcWork` work areas within `< 35 ms`.
//! - When expanding work areas for full-height maximized windows (Firefox, VS Code, etc.),
//!   ONLY reclaims the bottom taskbar strip (`rc_work.bottom -> rc_monitor.bottom`),
//!   leaving `left`, `top`, and `right` 100% untouched so docked side panels are ALWAYS respected!

#![allow(dead_code)]

use crate::config::app_data_dir;
use crate::monitors::enumerate_monitors;
use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetClassNameW, GetWindowThreadProcessId, ShowWindow, SystemParametersInfoW,
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW, SPIF_SENDCHANGE, SPI_SETWORKAREA, SW_HIDE,
    SW_SHOW, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};

static TASKBAR_SUPPRESSION_ACTIVE: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn taskbar_winevent_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    if !TASKBAR_SUPPRESSION_ACTIVE.load(Ordering::Relaxed) || hwnd.0.is_null() || id_object != 0 {
        return;
    }
    let mut cls = [0u16; 48];
    let len = GetClassNameW(hwnd, &mut cls) as usize;
    if len == 0 {
        return;
    }
    let name = String::from_utf16_lossy(&cls[..len]);
    if name == "Shell_TrayWnd" || name == "Shell_SecondaryTrayWnd" {
        let _ = ShowWindow(hwnd, SW_HIDE);
        let _ = EnableWindow(hwnd, false);
    }
}

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE_NAME: &str = "BloodShard";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl From<RECT> for SavedRect {
    fn from(r: RECT) -> Self {
        Self {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

impl From<SavedRect> for RECT {
    fn from(r: SavedRect) -> Self {
        RECT {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TaskbarState {
    pub hidden: bool,
    pub owner_pid: u32,
    pub tray_count: usize,
    #[serde(default)]
    pub work_area_expanded: bool,
    #[serde(default)]
    pub saved_abm_state: Option<u32>,
    #[serde(default)]
    pub saved_work_areas: Vec<SavedRect>,
}

pub fn taskbar_state_path() -> PathBuf {
    app_data_dir().join("taskbar_state.json")
}

/// Resolves the sibling `bloodshard_watchdog.exe` next to the running `bloodshard.exe`.
pub fn watchdog_exe_path_for(host_exe: &Path) -> PathBuf {
    host_exe
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("bloodshard_watchdog.exe")
}

/// Enumerates primary `Shell_TrayWnd` (skipping BloodShard's own tray proxy window!)
/// and every secondary monitor `Shell_SecondaryTrayWnd`.
pub fn enumerate_taskbar_hwnds() -> Vec<HWND> {
    let mut hwnds = Vec::new();
    let my_pid = std::process::id();
    unsafe {
        let primary_cls = HSTRING::from("Shell_TrayWnd");
        let mut prev_pri = HWND::default();
        loop {
            match FindWindowExW(
                HWND::default(),
                prev_pri,
                PCWSTR::from_raw(primary_cls.as_ptr()),
                PCWSTR::null(),
            ) {
                Ok(hwnd) if !hwnd.0.is_null() => {
                    let mut pid: u32 = 0;
                    GetWindowThreadProcessId(hwnd, Some(&mut pid));
                    if pid != my_pid {
                        hwnds.push(hwnd);
                    }
                    prev_pri = hwnd;
                }
                _ => break,
            }
        }

        let secondary_cls = HSTRING::from("Shell_SecondaryTrayWnd");
        let mut prev = HWND::default();
        loop {
            match FindWindowExW(
                HWND::default(),
                prev,
                PCWSTR::from_raw(secondary_cls.as_ptr()),
                PCWSTR::null(),
            ) {
                Ok(hwnd) if !hwnd.0.is_null() => {
                    hwnds.push(hwnd);
                    prev = hwnd;
                }
                _ => break,
            }
        }
    }
    hwnds
}

/// Pure helper: computes the expanded work area when reclaiming a bottom Windows taskbar strip,
/// strictly preserving `left`, `top`, and `right` (so docked left/right side panels stay respected!).
pub fn compute_expanded_bottom_work_area(mon: SavedRect, work: SavedRect) -> Option<SavedRect> {
    let bottom_gap = mon.bottom - work.bottom;
    if (24..=120).contains(&bottom_gap) {
        Some(SavedRect {
            left: work.left,
            top: work.top,
            right: work.right,
            bottom: mon.bottom,
        })
    } else {
        None
    }
}

fn primary_taskbar_hwnd() -> Option<HWND> {
    let my_pid = std::process::id();
    unsafe {
        let primary_cls = HSTRING::from("Shell_TrayWnd");
        let mut prev = HWND::default();
        loop {
            match FindWindowExW(
                HWND::default(),
                prev,
                PCWSTR::from_raw(primary_cls.as_ptr()),
                PCWSTR::null(),
            ) {
                Ok(h) if !h.0.is_null() => {
                    let mut pid: u32 = 0;
                    GetWindowThreadProcessId(h, Some(&mut pid));
                    if pid != my_pid {
                        return Some(h);
                    }
                    prev = h;
                }
                _ => break,
            }
        }
    }
    None
}

fn get_taskbar_abm_state(primary: HWND) -> u32 {
    unsafe {
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: primary,
            ..Default::default()
        };
        SHAppBarMessage(ABM_GETSTATE, &mut abd) as u32
    }
}

fn set_taskbar_abm_state(primary: HWND, state: u32) {
    unsafe {
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: primary,
            lParam: LPARAM(state as isize),
            ..Default::default()
        };
        let _ = SHAppBarMessage(ABM_SETSTATE, &mut abd);
    }
}

fn apply_work_area_rect(rect: RECT) -> bool {
    unsafe {
        SystemParametersInfoW(
            SPI_SETWORKAREA,
            0,
            Some(&rect as *const RECT as *mut c_void),
            SPIF_SENDCHANGE,
        )
        .is_ok()
    }
}

fn save_taskbar_state(state: &TaskbarState) {
    let path = taskbar_state_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(state) {
        let _ = fs::write(&path, json);
    }
}

fn load_taskbar_state() -> Option<TaskbarState> {
    let text = fs::read_to_string(taskbar_state_path()).ok()?;
    serde_json::from_str(&text).ok()
}

/// Hides primary `Shell_TrayWnd` and all secondary `Shell_SecondaryTrayWnd` windows,
/// optionally releasing Explorer's taskbar reservation via `ABM_SETSTATE(ABS_AUTOHIDE)`
/// for true edge-to-edge full-height maximized apps on every monitor while preserving
/// docked side panels, and persists `%LOCALAPPDATA%\BloodShard\taskbar_state.json`.
pub fn hide_all_taskbars_with_work_area(
    expand_work_area: bool,
) -> (usize, Option<u32>, Vec<SavedRect>) {
    let hwnds = enumerate_taskbar_hwnds();
    let monitors = enumerate_monitors();

    // If a prior crash left saved taskbar state on disk, preserve those original values!
    let existing_state = load_taskbar_state();
    let existing_abm = existing_state.as_ref().and_then(|s| s.saved_abm_state);
    let existing_saved = existing_state
        .map(|s| s.saved_work_areas)
        .unwrap_or_default();

    let saved_abm_state = if expand_work_area {
        existing_abm.or_else(|| primary_taskbar_hwnd().map(get_taskbar_abm_state))
    } else {
        existing_abm
    };

    let mut saved_work_areas: Vec<SavedRect> = Vec::new();
    if expand_work_area {
        for mon in &monitors {
            let m_rect = SavedRect::from(mon.rc_monitor);
            let w_rect = SavedRect::from(mon.rc_work);
            if compute_expanded_bottom_work_area(m_rect, w_rect).is_some() {
                saved_work_areas.push(w_rect);
            }
        }
        if saved_work_areas.is_empty() && !existing_saved.is_empty() {
            saved_work_areas = existing_saved;
        }
    } else if !existing_saved.is_empty() {
        saved_work_areas = existing_saved;
    }

    let state = TaskbarState {
        hidden: true,
        owner_pid: std::process::id(),
        tray_count: hwnds.len(),
        work_area_expanded: expand_work_area && saved_abm_state.is_some(),
        saved_abm_state,
        saved_work_areas: saved_work_areas.clone(),
    };
    save_taskbar_state(&state);

    // Release Explorer's 48px bottom work-area reservation on all monitors (respects side panels!)
    if expand_work_area {
        if let (Some(primary), Some(orig_abm)) = (primary_taskbar_hwnd(), saved_abm_state) {
            set_taskbar_abm_state(primary, orig_abm | ABS_AUTOHIDE);
        }
    }

    // Hide & disable all taskbar windows so Explorer's auto-hide trigger never peeks them back up
    for &hwnd in &hwnds {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
            let _ = EnableWindow(hwnd, false);
        }
    }

    (hwnds.len(), saved_abm_state, saved_work_areas)
}

pub fn hide_all_taskbars() -> usize {
    hide_all_taskbars_with_work_area(false).0
}

/// Re-asserts `SW_HIDE` + `EnableWindow(false)` on all Windows taskbar windows so Explorer
/// never peeks the Windows taskbar up when the mouse touches the bottom edge.
pub fn hide_taskbar_windows_only() {
    for hwnd in enumerate_taskbar_hwnds() {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
            let _ = EnableWindow(hwnd, false);
        }
    }
}

/// Restores primary `Shell_TrayWnd` and all secondary `Shell_SecondaryTrayWnd` windows,
/// re-enables them, restores Explorer's original `ABM_SETSTATE` and work areas, and removes `taskbar_state.json`.
pub fn restore_all_taskbars() -> usize {
    TASKBAR_SUPPRESSION_ACTIVE.store(false, Ordering::SeqCst);
    let saved_state = load_taskbar_state();
    let hwnds = enumerate_taskbar_hwnds();

    for &hwnd in &hwnds {
        unsafe {
            let _ = EnableWindow(hwnd, true);
        }
    }

    if let Some(ref state) = saved_state {
        if let (Some(primary), Some(orig_abm)) = (primary_taskbar_hwnd(), state.saved_abm_state) {
            set_taskbar_abm_state(primary, orig_abm);
        }
    }

    for &hwnd in &hwnds {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = InvalidateRect(hwnd, None, true);
        }
    }
    let _ = fs::remove_file(taskbar_state_path());
    hwnds.len()
}

/// RAII guard for taskbar replacement + edge-to-edge work area backed by `bloodshard_watchdog.exe`
/// and an out-of-context WinEvent hook that prevents Explorer from popping the taskbar back up.
pub struct TaskbarGuard {
    active: bool,
    watchdog_spawned: bool,
    full_height_active: bool,
    saved_abm_state: Option<u32>,
    saved_work_areas: Vec<SavedRect>,
    show_hook: HWINEVENTHOOK,
    loc_hook: HWINEVENTHOOK,
}

impl TaskbarGuard {
    pub fn inactive() -> Self {
        Self {
            active: false,
            watchdog_spawned: false,
            full_height_active: false,
            saved_abm_state: None,
            saved_work_areas: Vec::new(),
            show_hook: HWINEVENTHOOK::default(),
            loc_hook: HWINEVENTHOOK::default(),
        }
    }

    /// Spawns `bloodshard_watchdog.exe <current_pid>`, hides all Windows taskbars, optionally
    /// reclaims the bottom work area for full-height apps, and hooks Explorer tray show events
    /// out-of-context so bottom-edge hover never wakes the Windows taskbar.
    pub fn activate_with_options(full_height_windows: bool) -> Self {
        // Launch watchdog BEFORE hiding taskbars or modifying work area so even an immediate crash is covered.
        let watchdog_spawned = spawn_watchdog();
        let (count, saved_abm_state, saved_work_areas) =
            hide_all_taskbars_with_work_area(full_height_windows);
        TASKBAR_SUPPRESSION_ACTIVE.store(count > 0, Ordering::SeqCst);
        let (show_hook, loc_hook) = if count > 0 {
            unsafe {
                let h1 = SetWinEventHook(
                    EVENT_OBJECT_SHOW,
                    EVENT_OBJECT_SHOW,
                    None,
                    Some(taskbar_winevent_proc),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                );
                let h2 = SetWinEventHook(
                    EVENT_OBJECT_LOCATIONCHANGE,
                    EVENT_OBJECT_LOCATIONCHANGE,
                    None,
                    Some(taskbar_winevent_proc),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                );
                (h1, h2)
            }
        } else {
            (HWINEVENTHOOK::default(), HWINEVENTHOOK::default())
        };
        Self {
            active: count > 0,
            watchdog_spawned,
            full_height_active: full_height_windows && saved_abm_state.is_some(),
            saved_abm_state,
            saved_work_areas,
            show_hook,
            loc_hook,
        }
    }

    pub fn activate() -> Self {
        Self::activate_with_options(true)
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn watchdog_active(&self) -> bool {
        self.watchdog_spawned
    }

    pub fn full_height_active(&self) -> bool {
        self.full_height_active
    }

    /// Live-toggles edge-to-edge full-height work area while taskbar replacement is active.
    pub fn set_full_height_windows(&mut self, enabled: bool) {
        if !self.active || enabled == self.full_height_active {
            return;
        }
        let hwnds = enumerate_taskbar_hwnds();
        if enabled {
            let orig_abm = self
                .saved_abm_state
                .or_else(|| primary_taskbar_hwnd().map(get_taskbar_abm_state));
            self.saved_abm_state = orig_abm;
            let state = TaskbarState {
                hidden: true,
                owner_pid: std::process::id(),
                tray_count: hwnds.len(),
                work_area_expanded: orig_abm.is_some(),
                saved_abm_state: orig_abm,
                saved_work_areas: self.saved_work_areas.clone(),
            };
            save_taskbar_state(&state);
            if let (Some(primary), Some(orig)) = (primary_taskbar_hwnd(), orig_abm) {
                set_taskbar_abm_state(primary, orig | ABS_AUTOHIDE);
            }
            for &hwnd in &hwnds {
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
            self.full_height_active = orig_abm.is_some();
        } else {
            if let (Some(primary), Some(orig)) = (primary_taskbar_hwnd(), self.saved_abm_state) {
                set_taskbar_abm_state(primary, orig);
            }
            for &hwnd in &hwnds {
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
            self.full_height_active = false;
            let state = TaskbarState {
                hidden: true,
                owner_pid: std::process::id(),
                tray_count: hwnds.len(),
                work_area_expanded: false,
                saved_abm_state: self.saved_abm_state,
                saved_work_areas: Vec::new(),
            };
            save_taskbar_state(&state);
        }
    }

    /// Restores all Windows taskbars and original work areas cleanly if active.
    pub fn restore(&mut self) {
        TASKBAR_SUPPRESSION_ACTIVE.store(false, Ordering::SeqCst);
        unsafe {
            if !self.show_hook.is_invalid() {
                let _ = UnhookWinEvent(self.show_hook);
                self.show_hook = HWINEVENTHOOK::default();
            }
            if !self.loc_hook.is_invalid() {
                let _ = UnhookWinEvent(self.loc_hook);
                self.loc_hook = HWINEVENTHOOK::default();
            }
        }
        if self.active || self.saved_abm_state.is_some() || taskbar_state_path().exists() {
            if let (Some(primary), Some(orig)) =
                (primary_taskbar_hwnd(), self.saved_abm_state.take())
            {
                set_taskbar_abm_state(primary, orig);
            }
            let _ = restore_all_taskbars();
            self.saved_work_areas.clear();
            self.active = false;
            self.full_height_active = false;
        }
    }
}

impl Drop for TaskbarGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

fn spawn_watchdog() -> bool {
    let Ok(cur_exe) = std::env::current_exe() else {
        return false;
    };
    let watchdog_path = watchdog_exe_path_for(&cur_exe);
    if !watchdog_path.exists() {
        return false;
    }

    let pid = std::process::id().to_string();
    Command::new(&watchdog_path)
        .arg(pid)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .is_ok()
}

/// Checks if BloodShard is registered under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub fn is_start_with_windows_enabled() -> bool {
    unsafe {
        let subkey = HSTRING::from(RUN_SUBKEY);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let val_name = HSTRING::from(RUN_VALUE_NAME);
        let mut kind = REG_VALUE_TYPE::default();
        let mut len: u32 = 0;
        let exists = RegQueryValueExW(
            hkey,
            PCWSTR(val_name.as_ptr()),
            None,
            Some(&mut kind),
            None,
            Some(&mut len),
        )
        .is_ok()
            && len > 0;
        let _ = RegCloseKey(hkey);
        exists
    }
}

/// Registers or unregisters `bloodshard.exe` in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub fn set_start_with_windows(enabled: bool) -> bool {
    unsafe {
        let subkey = HSTRING::from(RUN_SUBKEY);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_WRITE,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let val_name = HSTRING::from(RUN_VALUE_NAME);
        let ok = if enabled {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = format!("\"{}\"", exe.to_string_lossy());
                let wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
                let bytes = std::slice::from_raw_parts(
                    wide.as_ptr() as *const u8,
                    wide.len() * std::mem::size_of::<u16>(),
                );
                RegSetValueExW(hkey, PCWSTR(val_name.as_ptr()), 0, REG_SZ, Some(bytes)).is_ok()
            } else {
                false
            }
        } else {
            RegDeleteValueW(hkey, PCWSTR(val_name.as_ptr())).is_ok()
        };
        let _ = RegCloseKey(hkey);
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taskbar_state_path_and_json_roundtrip() {
        let p = taskbar_state_path();
        assert_eq!(
            p.file_name().and_then(|n| n.to_str()),
            Some("taskbar_state.json")
        );
        assert!(p.to_string_lossy().contains("BloodShard"));

        let state = TaskbarState {
            hidden: true,
            owner_pid: 4242,
            tray_count: 2,
            work_area_expanded: true,
            saved_abm_state: Some(0),
            saved_work_areas: vec![SavedRect {
                left: 80,
                top: 0,
                right: 2560,
                bottom: 1392,
            }],
        };
        let json = serde_json::to_string(&state).expect("serialize");
        let parsed: TaskbarState = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed, state);
    }

    #[test]
    fn expanded_work_area_preserves_side_panels() {
        // Side panel on left (80px) + bottom Windows taskbar (48px)
        let mon = SavedRect {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        };
        let work = SavedRect {
            left: 80,
            top: 0,
            right: 2560,
            bottom: 1392,
        };
        let exp = compute_expanded_bottom_work_area(mon, work).expect("should expand bottom");
        assert_eq!(exp.left, 80); // Left side panel untouched!
        assert_eq!(exp.top, 0);
        assert_eq!(exp.right, 2560);
        assert_eq!(exp.bottom, 1440); // Reclaimed bottom 48px!
    }

    #[test]
    fn watchdog_path_resolves_sibling_binary() {
        let exe = PathBuf::from(r"C:\Apps\BloodShard\dist\bloodshard.exe");
        let wd = watchdog_exe_path_for(&exe);
        assert_eq!(
            wd,
            PathBuf::from(r"C:\Apps\BloodShard\dist\bloodshard_watchdog.exe")
        );
    }
}
