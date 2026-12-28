//! Zero-injection solo Windows-key (`Win` tap) interceptor for BloodShard v0.07.
//!
//! Uses an in-process low-level keyboard hook (`SetWindowsHookExW(WH_KEYBOARD_LL)`) —
//! ZERO DLL injection into games or Explorer, ZERO admin rights:
//! - Solo `Win` tap (press + release with no other key pressed): injects a harmless synthetic
//!   unassigned `0xE8` mask pulse (standard PowerToys / AutoHotkey Start-Menu mask key — NEVER
//!   uses `VK_F24`, which OEM / macro / Windows 11 screenshot tools can bind!) right before `Win`
//!   key-up so Windows Start Menu stays suppressed, and posts `notify_msg` to BloodShard so
//!   **BloodShard Search Anything** morphs open instead!
//! - All `Win+<key>` shortcuts (`Win+Shift+S`, `Win+D`, `Win+E`, `Win+L`, `Win+Tab`, `Win+V`,
//!   `Win+Arrow`, `Win+R`, etc.) pass through 100% untouched!
//! - Cleanly unhooks on `Drop` or when disabled in Studio.

#![allow(dead_code)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_LWIN,
    VK_RWIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, PostMessageW, SetWindowsHookExW, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT,
    LLKHF_INJECTED, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

const BLOODSHARD_SYNTH_EXTRA: usize = 0x4253_574B; // "BSWK" tag so our hook ignores our own synthetic pulse
/// Unassigned Windows Virtual-Key code (`0xE8`) used by Microsoft PowerToys & AutoHotkey to mask
/// the Windows Start Menu without triggering PrintScreen, Snipping Tool, or OEM/macro `F24` binds.
const WIN_START_MASK_VK: u16 = 0xE8;

static HOOK_ENABLED: AtomicBool = AtomicBool::new(false);
static WIN_DOWN: AtomicBool = AtomicBool::new(false);
static OTHER_KEY_SEEN: AtomicBool = AtomicBool::new(false);
static TARGET_HWND: AtomicIsize = AtomicIsize::new(0);
static NOTIFY_MSG: AtomicU32 = AtomicU32::new(0);

pub struct WinKeyInterceptor {
    hook: HHOOK,
}

impl WinKeyInterceptor {
    pub fn new(host_hwnd: HWND, notify_msg: u32, enabled: bool) -> Self {
        TARGET_HWND.store(host_hwnd.0 as isize, Ordering::SeqCst);
        NOTIFY_MSG.store(notify_msg, Ordering::SeqCst);
        HOOK_ENABLED.store(enabled, Ordering::SeqCst);
        WIN_DOWN.store(false, Ordering::SeqCst);
        OTHER_KEY_SEEN.store(false, Ordering::SeqCst);

        let mut inst = Self {
            hook: HHOOK::default(),
        };
        if enabled {
            inst.install();
        }
        inst
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        HOOK_ENABLED.store(enabled, Ordering::SeqCst);
        WIN_DOWN.store(false, Ordering::SeqCst);
        OTHER_KEY_SEEN.store(false, Ordering::SeqCst);
        if enabled {
            if self.hook.is_invalid() {
                self.install();
            }
        } else {
            self.uninstall();
        }
    }

    fn install(&mut self) {
        if !self.hook.is_invalid() {
            return;
        }
        unsafe {
            if let Ok(h) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), None, 0) {
                self.hook = h;
            }
        }
    }

    fn uninstall(&mut self) {
        if !self.hook.is_invalid() {
            unsafe {
                let _ = UnhookWindowsHookEx(self.hook);
            }
            self.hook = HHOOK::default();
        }
    }
}

impl Drop for WinKeyInterceptor {
    fn drop(&mut self) {
        HOOK_ENABLED.store(false, Ordering::SeqCst);
        self.uninstall();
    }
}

fn is_win_vk(vk: u32) -> bool {
    vk == VK_LWIN.0 as u32 || vk == VK_RWIN.0 as u32
}

unsafe fn send_start_suppress_pulse() {
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(WIN_START_MASK_VK),
                    wScan: 0,
                    dwFlags: Default::default(),
                    time: 0,
                    dwExtraInfo: BLOODSHARD_SYNTH_EXTRA,
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(WIN_START_MASK_VK),
                    wScan: 0,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: BLOODSHARD_SYNTH_EXTRA,
                },
            },
        },
    ];
    let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
}

unsafe extern "system" fn ll_keyboard_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 && HOOK_ENABLED.load(Ordering::Relaxed) && lparam.0 != 0 {
        let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        // Never react to our own synthetic pulse or injected keystrokes
        let is_injected = (kb.flags.0 & LLKHF_INJECTED.0) != 0
            || kb.dwExtraInfo == BLOODSHARD_SYNTH_EXTRA;
        if !is_injected {
            let msg = wparam.0 as u32;
            let vk = kb.vkCode;
            match msg {
                WM_KEYDOWN | WM_SYSKEYDOWN => {
                    if is_win_vk(vk) {
                        if !WIN_DOWN.swap(true, Ordering::SeqCst) {
                            OTHER_KEY_SEEN.store(false, Ordering::SeqCst);
                        }
                    } else if WIN_DOWN.load(Ordering::Relaxed) {
                        OTHER_KEY_SEEN.store(true, Ordering::SeqCst);
                    }
                }
                WM_KEYUP | WM_SYSKEYUP => {
                    if is_win_vk(vk) {
                        let was_down = WIN_DOWN.swap(false, Ordering::SeqCst);
                        let combo = OTHER_KEY_SEEN.swap(false, Ordering::SeqCst);
                        if was_down && !combo {
                            // Suppress Windows Start Menu cleanly without leaving Win key stuck!
                            send_start_suppress_pulse();
                            let raw_hwnd = TARGET_HWND.load(Ordering::Relaxed);
                            let notify = NOTIFY_MSG.load(Ordering::Relaxed);
                            if raw_hwnd != 0 && notify != 0 {
                                let _ = PostMessageW(
                                    HWND(raw_hwnd as *mut c_void),
                                    notify,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    CallNextHookEx(HHOOK::default(), code, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_left_and_right_win_keys() {
        assert!(is_win_vk(VK_LWIN.0 as u32));
        assert!(is_win_vk(VK_RWIN.0 as u32));
        assert!(!is_win_vk(0x41)); // 'A'
    }

    #[test]
    fn mask_vk_avoids_f24_and_printscreen() {
        assert_eq!(WIN_START_MASK_VK, 0xE8);
        assert_ne!(WIN_START_MASK_VK, 0x87); // VK_F24
        assert_ne!(WIN_START_MASK_VK, 0x2C); // VK_SNAPSHOT (PrintScreen)
    }
}
