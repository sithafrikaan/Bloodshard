//! Crash-safe `< 1 MB` companion watchdog for BloodShard v0.05.
//!
//! Usage: `bloodshard_watchdog.exe <parent_pid>`
//!
//! Blocks in the OS kernel on `WaitForSingleObject(parent, INFINITE)` at 0.00% CPU.
//! The instant `bloodshard.exe` exits, crashes, or is hard-killed (`TerminateProcess`),
//! this watchdog immediately restores Explorer's original `ABM_SETSTATE` taskbar mode,
//! restores `Shell_TrayWnd` and every `Shell_SecondaryTrayWnd`, removes
//! `%LOCALAPPDATA%\BloodShard\taskbar_state.json`, and exits `0`.

#![windows_subsystem = "windows"]

use serde::Deserialize;
use std::fs;
use std::path::PathBuf;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::Threading::{
    OpenProcess, WaitForSingleObject, INFINITE, PROCESS_SYNCHRONIZE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_SETSTATE, APPBARDATA};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW, ShowWindow, SW_SHOW};

#[derive(Deserialize)]
struct WatchdogTaskbarState {
    #[serde(default)]
    saved_abm_state: Option<u32>,
}

fn main() {
    let Some(pid) = std::env::args().nth(1).and_then(|s| s.parse::<u32>().ok()) else {
        return;
    };
    if pid == 0 {
        return;
    }

    unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            if !handle.is_invalid() {
                let _ = WaitForSingleObject(handle, INFINITE);
                let _ = CloseHandle(handle);
            }
        }
    }

    restore_all_taskbars_and_work_areas();
}

fn restore_all_taskbars_and_work_areas() {
    let state_path = std::env::var("LOCALAPPDATA").ok().map(|local| {
        PathBuf::from(local)
            .join("BloodShard")
            .join("taskbar_state.json")
    });

    let saved_abm: Option<u32> = state_path
        .as_ref()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|txt| serde_json::from_str::<WatchdogTaskbarState>(&txt).ok())
        .and_then(|s| s.saved_abm_state);

    unsafe {
        let primary_cls = HSTRING::from("Shell_TrayWnd");
        if let Ok(primary) = FindWindowW(PCWSTR::from_raw(primary_cls.as_ptr()), PCWSTR::null()) {
            if !primary.0.is_null() {
                let _ = EnableWindow(primary, true);
                if let Some(orig_abm) = saved_abm {
                    let mut abd = APPBARDATA {
                        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                        hWnd: primary,
                        lParam: LPARAM(orig_abm as isize),
                        ..Default::default()
                    };
                    let _ = SHAppBarMessage(ABM_SETSTATE, &mut abd);
                }
                let _ = ShowWindow(primary, SW_SHOW);
                let _ = InvalidateRect(primary, None, true);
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
                    let _ = EnableWindow(hwnd, true);
                    let _ = ShowWindow(hwnd, SW_SHOW);
                    let _ = InvalidateRect(hwnd, None, true);
                    prev = hwnd;
                }
                _ => break,
            }
        }
    }

    if let Some(p) = state_path {
        let _ = fs::remove_file(p);
    }
}
