//! Click-Through OLED Inactive Monitor Dimmer (Fader).
//!
//! Renders ultra-lightweight hardware-layered black dimming overlays (`WS_EX_TRANSPARENT`)
//! over inactive / non-primary monitors for dark-room OLED comfort — NEVER dims a monitor
//! hosting an active fullscreen game, and cleans up 100% automatically on Drop!

use crate::display_config::{FadeMode, MonitorFadeConfig};
use crate::game_detect::GameFocusState;
use crate::monitors::MonitorInfo;
use std::collections::HashMap;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetStockObject, BLACK_BRUSH, HBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, RegisterClassW,
    SetLayeredWindowAttributes, SetWindowPos, ShowWindow, HWND_TOPMOST, LWA_ALPHA, SWP_NOACTIVATE,
    SW_HIDE, SW_SHOWNOACTIVATE, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const FADER_CLASS: &str = "BloodShardFader";

unsafe extern "system" fn fader_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub struct MonitorFader {
    class_registered: bool,
    overlays: HashMap<String, HWND>,
}

impl Default for MonitorFader {
    fn default() -> Self {
        Self::new()
    }
}

impl MonitorFader {
    pub fn new() -> Self {
        Self {
            class_registered: false,
            overlays: HashMap::new(),
        }
    }

    fn ensure_class(&mut self) {
        if self.class_registered {
            return;
        }
        unsafe {
            if let Ok(hinst) = GetModuleHandleW(None) {
                let cls = HSTRING::from(FADER_CLASS);
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(fader_wnd_proc),
                    hInstance: hinst.into(),
                    hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                    lpszClassName: PCWSTR(cls.as_ptr()),
                    ..Default::default()
                };
                RegisterClassW(&wc);
                self.class_registered = true;
            }
        }
    }

    /// Synchronizes click-through dimming overlays across connected monitors.
    pub fn sync(
        &mut self,
        monitors: &[MonitorInfo],
        cfg: &MonitorFadeConfig,
        game: &GameFocusState,
    ) {
        if !cfg.enabled || monitors.len() < 2 {
            self.hide_all();
            return;
        }
        self.ensure_class();

        let mut cur_pt = POINT::default();
        let has_cursor = unsafe { GetCursorPos(&mut cur_pt).is_ok() };
        let alpha = ((cfg.opacity_pct.clamp(10, 88) as f32 / 100.0) * 255.0).round() as u8;

        for mon in monitors {
            let r = mon.rc_monitor;
            // NEVER dim the monitor currently hosting a fullscreen game!
            let is_game_mon = game.is_fullscreen
                && game
                    .fullscreen_monitor_rect
                    .map(|gr| {
                        gr.left == r.left
                            && gr.top == r.top
                            && gr.right == r.right
                            && gr.bottom == r.bottom
                    })
                    .unwrap_or(mon.is_primary);

            let should_dim = if is_game_mon {
                false
            } else {
                match cfg.mode {
                    FadeMode::NonPrimary => !mon.is_primary,
                    FadeMode::FollowCursor => {
                        if has_cursor {
                            !(cur_pt.x >= r.left
                                && cur_pt.x < r.right
                                && cur_pt.y >= r.top
                                && cur_pt.y < r.bottom)
                        } else {
                            !mon.is_primary
                        }
                    }
                    FadeMode::Selected => cfg
                        .dimmed_devices
                        .iter()
                        .any(|d| d.eq_ignore_ascii_case(&mon.device_name)),
                }
            };

            if should_dim {
                let hwnd = self.get_or_create_overlay(&mon.device_name);
                if !hwnd.0.is_null() {
                    unsafe {
                        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
                        let _ = SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            r.left,
                            r.top,
                            (r.right - r.left).max(1),
                            (r.bottom - r.top).max(1),
                            SWP_NOACTIVATE,
                        );
                        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    }
                }
            } else if let Some(&hwnd) = self.overlays.get(&mon.device_name) {
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
        }
    }

    pub fn hide_all(&mut self) {
        for &hwnd in self.overlays.values() {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    fn get_or_create_overlay(&mut self, device_name: &str) -> HWND {
        if let Some(&h) = self.overlays.get(device_name) {
            return h;
        }
        unsafe {
            let Ok(hinst) = GetModuleHandleW(None) else {
                return HWND::default();
            };
            let cls = HSTRING::from(FADER_CLASS);
            let ex = WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE
                | WS_EX_TOPMOST;
            if let Ok(hwnd) = CreateWindowExW(
                ex,
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                -3000,
                -3000,
                100,
                100,
                HWND::default(),
                None,
                hinst,
                None,
            ) {
                self.overlays.insert(device_name.to_string(), hwnd);
                return hwnd;
            }
        }
        HWND::default()
    }
}

impl Drop for MonitorFader {
    fn drop(&mut self) {
        for (_, hwnd) in self.overlays.drain() {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}
