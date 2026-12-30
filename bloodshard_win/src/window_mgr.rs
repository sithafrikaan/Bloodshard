//! Zero-Idle-CPU Magnetic Window Snapping, Virtual Split Zones, Window Position Profiles,
//! and Auto-Placement Triggers — powered by pure-Blood `display_engine.blood` + Win32 `SetWinEventHook`.

use crate::config::{BarPosition, HostConfig};
use crate::core_abi::{BloodCore, BsPixelRect};
use crate::display_config::{
    DisplaySuiteConfig, SavedWindowEntry, TriggerAction, WindowPositionProfile,
};
use crate::monitors::MonitorInfo;
use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use windows::core::PWSTR;
use windows::Win32::Foundation::{BOOL, CloseHandle, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, IsZoomed,
    PostMessageW, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MOVESIZEEND, GWL_EXSTYLE, GWL_STYLE,
    HWND_NOTOPMOST, HWND_TOPMOST, LWA_ALPHA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SW_MAXIMIZE, SW_RESTORE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WS_CAPTION,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

static HOOK_TARGET_HWND: AtomicIsize = AtomicIsize::new(0);
static HOOK_MSG_SNAP: AtomicU32 = AtomicU32::new(0);
static HOOK_MSG_SHOW: AtomicU32 = AtomicU32::new(0);
static HOOK_MSG_FG: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if id_object != 0 || hwnd.0.is_null() {
        return;
    }
    let target = HOOK_TARGET_HWND.load(Ordering::Relaxed);
    if target == 0 {
        return;
    }
    let msg = if event == EVENT_SYSTEM_MOVESIZEEND {
        HOOK_MSG_SNAP.load(Ordering::Relaxed)
    } else if event == EVENT_OBJECT_SHOW {
        HOOK_MSG_SHOW.load(Ordering::Relaxed)
    } else if event == EVENT_SYSTEM_FOREGROUND {
        HOOK_MSG_FG.load(Ordering::Relaxed)
    } else {
        0
    };
    if msg != 0 {
        let _ = PostMessageW(
            HWND(target as *mut c_void),
            msg,
            WPARAM(hwnd.0 as usize),
            LPARAM(0),
        );
    }
}

/// Manages zero-idle-CPU WinEvent hooks for magnetic window snapping, app auto-placement triggers,
/// and instant topmost Z-order protection when desktop windows focus/maximize on any monitor.
pub struct WindowManager {
    move_hook: HWINEVENTHOOK,
    show_hook: HWINEVENTHOOK,
    fg_hook: HWINEVENTHOOK,
    triggered_hwnds: HashSet<isize>,
}

impl WindowManager {
    pub fn start(controller_hwnd: HWND, msg_snap: u32, msg_show: u32, msg_fg: u32) -> Self {
        HOOK_TARGET_HWND.store(controller_hwnd.0 as isize, Ordering::Relaxed);
        HOOK_MSG_SNAP.store(msg_snap, Ordering::Relaxed);
        HOOK_MSG_SHOW.store(msg_show, Ordering::Relaxed);
        HOOK_MSG_FG.store(msg_fg, Ordering::Relaxed);

        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let move_hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_MOVESIZEEND,
                EVENT_SYSTEM_MOVESIZEEND,
                None,
                Some(win_event_proc),
                0,
                0,
                flags,
            )
        };
        let show_hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_SHOW,
                EVENT_OBJECT_SHOW,
                None,
                Some(win_event_proc),
                0,
                0,
                flags,
            )
        };
        let fg_hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(win_event_proc),
                0,
                0,
                flags,
            )
        };

        Self {
            move_hook,
            show_hook,
            fg_hook,
            triggered_hwnds: HashSet::new(),
        }
    }

    /// Applies bar-aware magnetic window snapping after the user releases a dragged window.
    pub fn on_window_move_end(
        &self,
        hwnd: HWND,
        core: &BloodCore,
        monitors: &[MonitorInfo],
        cfg: &HostConfig,
        suite: &DisplaySuiteConfig,
    ) {
        if !suite.window_snap.enabled || !is_manageable_window(hwnd) {
            return;
        }
        if suite.window_snap.hold_shift_bypass {
            let shift_down = unsafe { (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 };
            if shift_down {
                return;
            }
        }
        let Some((outer, visible)) = query_window_rects(hwnd) else {
            return;
        };
        let cx = (visible.left + visible.right) / 2;
        let cy = (visible.top + visible.bottom) / 2;
        let Some(mon) = find_monitor_for_point(monitors, cx, cy) else {
            return;
        };

        let (bar_edge, bar_inset_px) = bar_clearance_for_monitor(mon, cfg);
        let split = suite.split_for_monitor(mon.index);
        let work = rect_to_bs(mon.rc_work);
        let vis_bs = rect_to_bs(visible);

        let snapped = core.display_solve_snap(
            vis_bs,
            work,
            bar_edge,
            bar_inset_px,
            split.preset,
            split.padding_px,
            suite.window_snap.snap_dist_px,
            suite.window_snap.snap_monitor_edges,
            suite.window_snap.snap_virtual_splits,
        );
        if snapped.snapped_x == 0 && snapped.snapped_y == 0 {
            return;
        }
        apply_visible_bounds_to_hwnd(hwnd, outer, visible, snapped.rect);
    }

    /// Evaluates auto-placement trigger rules when a new desktop window appears.
    pub fn on_window_show(
        &mut self,
        hwnd: HWND,
        core: &BloodCore,
        monitors: &[MonitorInfo],
        cfg: &HostConfig,
        suite: &DisplaySuiteConfig,
    ) {
        if suite.triggers.is_empty() || !is_manageable_window(hwnd) {
            return;
        }
        let raw = hwnd.0 as isize;
        if self.triggered_hwnds.contains(&raw) {
            return;
        }
        if self.triggered_hwnds.len() > 256 {
            self.triggered_hwnds.retain(|&h| unsafe { IsWindow(HWND(h as *mut c_void)).as_bool() });
        }

        let proc_name = get_hwnd_process_name(hwnd);
        let title = get_hwnd_title(hwnd);
        if proc_name.is_empty() && title.is_empty() {
            return;
        }

        for rule in suite.triggers.iter().filter(|r| r.enabled) {
            if !core.trigger_matches(&rule.process_filter, &rule.title_filter, &proc_name, &title) {
                continue;
            }
            self.triggered_hwnds.insert(raw);
            let mon = monitors
                .iter()
                .find(|m| m.index == rule.target_monitor_index)
                .or_else(|| monitors.first());
            let Some(mon) = mon else {
                return;
            };
            match rule.action {
                TriggerAction::MoveToZone => {
                    let (bar_edge, bar_inset) = bar_clearance_for_monitor(mon, cfg);
                    let split = suite.split_for_monitor(mon.index);
                    let zones = core.display_get_zones(
                        rect_to_bs(mon.rc_work),
                        bar_edge,
                        bar_inset,
                        split.preset,
                        split.padding_px,
                    );
                    if let Some(&z) = zones
                        .get(rule.target_zone_index as usize)
                        .or_else(|| zones.first())
                    {
                        place_hwnd_in_visible_rect(hwnd, z);
                    }
                }
                TriggerAction::MoveToMonitor => {
                    let (bar_edge, bar_inset) = bar_clearance_for_monitor(mon, cfg);
                    let zones = core.display_get_zones(rect_to_bs(mon.rc_work), bar_edge, bar_inset, 0, 12);
                    if let Some(&z) = zones.first() {
                        place_hwnd_in_visible_rect(hwnd, z);
                    }
                }
                TriggerAction::MaximizeOnMonitor => {
                    let (bar_edge, bar_inset) = bar_clearance_for_monitor(mon, cfg);
                    let zones = core.display_get_zones(rect_to_bs(mon.rc_work), bar_edge, bar_inset, 0, 0);
                    if let Some(&z) = zones.first() {
                        place_hwnd_in_visible_rect(hwnd, z);
                    }
                }
                TriggerAction::CenterOnMonitor => {
                    center_hwnd_on_monitor(hwnd, mon);
                }
                TriggerAction::AlwaysOnTop => {
                    toggle_hwnd_always_on_top(hwnd, Some(true));
                }
                TriggerAction::Transparency85 => {
                    toggle_hwnd_transparency(hwnd, Some(true));
                }
            }
            break;
        }
    }
}

impl Drop for WindowManager {
    fn drop(&mut self) {
        unsafe {
            if !self.move_hook.0.is_null() {
                let _ = UnhookWinEvent(self.move_hook);
            }
            if !self.show_hook.0.is_null() {
                let _ = UnhookWinEvent(self.show_hook);
            }
            if !self.fg_hook.0.is_null() {
                let _ = UnhookWinEvent(self.fg_hook);
            }
        }
    }
}

/// Snaps the active window to the previous (`dir < 0`) or next (`dir >= 0`) bar-safe virtual zone.
pub fn snap_foreground_to_zone(
    core: &BloodCore,
    monitors: &[MonitorInfo],
    cfg: &HostConfig,
    suite: &DisplaySuiteConfig,
    direction: i32,
) -> bool {
    let hwnd = unsafe { GetForegroundWindow() };
    if !is_manageable_window(hwnd) {
        return false;
    }
    let Some((_, visible)) = query_window_rects(hwnd) else {
        return false;
    };
    let cx = (visible.left + visible.right) / 2;
    let cy = (visible.top + visible.bottom) / 2;
    let Some(mon) = find_monitor_for_point(monitors, cx, cy) else {
        return false;
    };
    let (bar_edge, bar_inset) = bar_clearance_for_monitor(mon, cfg);
    let split = suite.split_for_monitor(mon.index);
    let target = core.display_cycle_zone(
        rect_to_bs(visible),
        rect_to_bs(mon.rc_work),
        bar_edge,
        bar_inset,
        split.preset,
        split.padding_px,
        direction,
    );
    place_hwnd_in_visible_rect(hwnd, target)
}

/// Moves the foreground window to the next (`delta > 0`) or previous (`delta < 0`) monitor.
pub fn move_foreground_to_monitor(
    monitors: &[MonitorInfo],
    delta: i32,
    maximize: bool,
) -> bool {
    if monitors.len() < 2 {
        return false;
    }
    let hwnd = unsafe { GetForegroundWindow() };
    if !is_manageable_window(hwnd) {
        return false;
    }
    let Some((_, visible)) = query_window_rects(hwnd) else {
        return false;
    };
    let cx = (visible.left + visible.right) / 2;
    let cy = (visible.top + visible.bottom) / 2;
    let cur_idx = monitors
        .iter()
        .position(|m| {
            cx >= m.rc_monitor.left
                && cx < m.rc_monitor.right
                && cy >= m.rc_monitor.top
                && cy < m.rc_monitor.bottom
        })
        .unwrap_or(0);
    let n = monitors.len() as isize;
    let next_idx = ((cur_idx as isize + delta as isize).rem_euclid(n)) as usize;
    let dst = &monitors[next_idx];
    let w = (visible.right - visible.left).min(dst.rc_work.right - dst.rc_work.left - 24);
    let h = (visible.bottom - visible.top).min(dst.rc_work.bottom - dst.rc_work.top - 24);
    let nx = dst.rc_work.left + ((dst.rc_work.right - dst.rc_work.left) - w) / 2;
    let ny = dst.rc_work.top + ((dst.rc_work.bottom - dst.rc_work.top) - h) / 2;
    let ok = place_hwnd_in_visible_rect(
        hwnd,
        BsPixelRect {
            left: nx,
            top: ny,
            right: nx + w,
            bottom: ny + h,
        },
    );
    if ok && maximize {
        unsafe {
            let _ = ShowWindow(hwnd, SW_MAXIMIZE);
        }
    }
    ok
}

pub fn center_foreground_window(monitors: &[MonitorInfo]) -> bool {
    let hwnd = unsafe { GetForegroundWindow() };
    if !is_manageable_window(hwnd) {
        return false;
    }
    let Some((_, visible)) = query_window_rects(hwnd) else {
        return false;
    };
    let cx = (visible.left + visible.right) / 2;
    let cy = (visible.top + visible.bottom) / 2;
    let Some(mon) = find_monitor_for_point(monitors, cx, cy) else {
        return false;
    };
    center_hwnd_on_monitor(hwnd, mon)
}

pub fn toggle_foreground_always_on_top() -> bool {
    let hwnd = unsafe { GetForegroundWindow() };
    if !is_manageable_window(hwnd) {
        return false;
    }
    toggle_hwnd_always_on_top(hwnd, None)
}

pub fn toggle_foreground_transparency() -> bool {
    let hwnd = unsafe { GetForegroundWindow() };
    if !is_manageable_window(hwnd) {
        return false;
    }
    toggle_hwnd_transparency(hwnd, None)
}

/// Captures all visible desktop windows into a named `WindowPositionProfile`.
pub fn capture_window_position_profile(name: &str) -> WindowPositionProfile {
    let mut entries: Vec<SavedWindowEntry> = Vec::new();
    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let out = &mut *(lparam.0 as *mut Vec<SavedWindowEntry>);
        if !is_manageable_window(hwnd) {
            return BOOL(1);
        }
        let proc_name = get_hwnd_process_name(hwnd);
        if proc_name.is_empty() || proc_name.eq_ignore_ascii_case("bloodshard.exe") {
            return BOOL(1);
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_ok() {
            out.push(SavedWindowEntry {
                process_name: proc_name,
                title_hint: get_hwnd_title(hwnd),
                x: r.left,
                y: r.top,
                width: (r.right - r.left).max(100),
                height: (r.bottom - r.top).max(100),
                is_maximized: IsZoomed(hwnd).as_bool(),
            });
        }
        BOOL(1)
    }
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut entries as *mut _ as isize));
    }
    WindowPositionProfile {
        name: name.to_string(),
        windows: entries,
    }
}

/// Restores open windows matching a saved `WindowPositionProfile`.
pub fn restore_window_position_profile(profile: &WindowPositionProfile) -> usize {
    let mut live: Vec<(HWND, String, String)> = Vec::new();
    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let out = &mut *(lparam.0 as *mut Vec<(HWND, String, String)>);
        if is_manageable_window(hwnd) {
            out.push((hwnd, get_hwnd_process_name(hwnd), get_hwnd_title(hwnd)));
        }
        BOOL(1)
    }
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut live as *mut _ as isize));
    }

    let mut used = HashSet::new();
    let mut restored = 0usize;
    for saved in &profile.windows {
        let matched = live
            .iter()
            .find(|(h, p, t)| {
                !used.contains(&(h.0 as isize))
                    && p.eq_ignore_ascii_case(&saved.process_name)
                    && (saved.title_hint.is_empty()
                        || t.to_ascii_lowercase()
                            .contains(&saved.title_hint.to_ascii_lowercase()))
            })
            .or_else(|| {
                live.iter().find(|(h, p, _)| {
                    !used.contains(&(h.0 as isize)) && p.eq_ignore_ascii_case(&saved.process_name)
                })
            });
        if let Some((hwnd, _, _)) = matched {
            used.insert(hwnd.0 as isize);
            unsafe {
                if IsIconic(*hwnd).as_bool() || IsZoomed(*hwnd).as_bool() {
                    let _ = ShowWindow(*hwnd, SW_RESTORE);
                }
                let _ = SetWindowPos(
                    *hwnd,
                    None,
                    saved.x,
                    saved.y,
                    saved.width,
                    saved.height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                if saved.is_maximized {
                    let _ = ShowWindow(*hwnd, SW_MAXIMIZE);
                }
            }
            restored += 1;
        }
    }
    restored
}

fn bar_clearance_for_monitor(mon: &MonitorInfo, cfg: &HostConfig) -> (u32, i32) {
    let pos = cfg.effective_position_for_monitor(mon.index);
    let edge = match pos {
        BarPosition::Bottom => 0u32,
        BarPosition::Top => 1u32,
        BarPosition::Left => 2u32,
        BarPosition::Right => 3u32,
    };
    let scale = mon.dpi_scale();
    let thickness_dip = if pos.is_vertical() {
        (54.0 * cfg.bar_scale) + cfg.edge_margin + 10.0
    } else {
        (52.0 * cfg.bar_scale) + cfg.edge_margin + 10.0
    };
    (edge, (thickness_dip * scale).round() as i32)
}

fn rect_to_bs(r: RECT) -> BsPixelRect {
    BsPixelRect {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

fn find_monitor_for_point(monitors: &[MonitorInfo], x: i32, y: i32) -> Option<&MonitorInfo> {
    monitors
        .iter()
        .find(|m| {
            x >= m.rc_monitor.left
                && x < m.rc_monitor.right
                && y >= m.rc_monitor.top
                && y < m.rc_monitor.bottom
        })
        .or_else(|| monitors.first())
}

fn is_manageable_window(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return false;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if (ex & WS_EX_TOOLWINDOW.0) != 0 || (style & WS_CAPTION.0) == 0 {
            return false;
        }
        let mut cls_buf = [0u16; 96];
        let len = GetClassNameW(hwnd, &mut cls_buf) as usize;
        let cls = String::from_utf16_lossy(&cls_buf[..len]);
        !matches!(
            cls.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "BloodShardGlassHost"
                | "BloodShardGlassBar"
                | "BloodShardLauncher"
                | "BloodShardStudio"
                | "BloodShardFader"
        )
    }
}

fn query_window_rects(hwnd: HWND) -> Option<(RECT, RECT)> {
    unsafe {
        let mut outer = RECT::default();
        GetWindowRect(hwnd, &mut outer).ok()?;
        let mut visible = outer;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut visible as *mut RECT as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        );
        Some((outer, visible))
    }
}

fn apply_visible_bounds_to_hwnd(
    hwnd: HWND,
    outer: RECT,
    visible: RECT,
    target_visible: BsPixelRect,
) -> bool {
    // Compensate for invisible Windows 11 DWM drop-shadow borders so windows sit flush!
    let pad_l = visible.left - outer.left;
    let pad_t = visible.top - outer.top;
    let pad_r = outer.right - visible.right;
    let pad_b = outer.bottom - visible.bottom;

    let nx = target_visible.left - pad_l;
    let ny = target_visible.top - pad_t;
    let nw = (target_visible.right - target_visible.left + pad_l + pad_r).max(120);
    let nh = (target_visible.bottom - target_visible.top + pad_t + pad_b).max(100);
    unsafe {
        SetWindowPos(hwnd, None, nx, ny, nw, nh, SWP_NOZORDER | SWP_NOACTIVATE).is_ok()
    }
}

fn place_hwnd_in_visible_rect(hwnd: HWND, target_visible: BsPixelRect) -> bool {
    unsafe {
        if IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
    }
    let Some((outer, visible)) = query_window_rects(hwnd) else {
        return false;
    };
    apply_visible_bounds_to_hwnd(hwnd, outer, visible, target_visible)
}

fn center_hwnd_on_monitor(hwnd: HWND, mon: &MonitorInfo) -> bool {
    let Some((outer, visible)) = query_window_rects(hwnd) else {
        return false;
    };
    let w = visible.right - visible.left;
    let h = visible.bottom - visible.top;
    let nx = mon.rc_work.left + ((mon.rc_work.right - mon.rc_work.left) - w) / 2;
    let ny = mon.rc_work.top + ((mon.rc_work.bottom - mon.rc_work.top) - h) / 2;
    apply_visible_bounds_to_hwnd(
        hwnd,
        outer,
        visible,
        BsPixelRect {
            left: nx,
            top: ny,
            right: nx + w,
            bottom: ny + h,
        },
    )
}

fn toggle_hwnd_always_on_top(hwnd: HWND, force: Option<bool>) -> bool {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let is_top = (ex & WS_EX_TOPMOST.0) != 0;
        let next = force.unwrap_or(!is_top);
        SetWindowPos(
            hwnd,
            if next { HWND_TOPMOST } else { HWND_NOTOPMOST },
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
        .is_ok()
    }
}

fn toggle_hwnd_transparency(hwnd: HWND, force: Option<bool>) -> bool {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let is_layered = (ex & WS_EX_LAYERED.0) != 0;
        let enable = force.unwrap_or(!is_layered);
        if enable {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex | WS_EX_LAYERED.0) as isize);
            SetLayeredWindowAttributes(hwnd, windows::Win32::Foundation::COLORREF(0), 217, LWA_ALPHA)
                .is_ok()
        } else {
            let _ = SetLayeredWindowAttributes(
                hwnd,
                windows::Win32::Foundation::COLORREF(0),
                255,
                LWA_ALPHA,
            );
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex & !WS_EX_LAYERED.0) as isize);
            true
        }
    }
}

fn get_hwnd_title(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) as usize };
    String::from_utf16_lossy(&buf[..len]).trim().to_string()
}

fn get_hwnd_process_name(hwnd: HWND) -> String {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return String::new();
        }
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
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
        if !ok || size == 0 {
            return String::new();
        }
        let full = String::from_utf16_lossy(&buf[..size as usize]);
        full.rsplit('\\').next().unwrap_or(&full).to_string()
    }
}
