use crate::profiles::PinnedDockItem;
use std::collections::HashSet;
use std::ffi::c_void;
use std::path::Path;
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{
    SHGetFileInfoW, ShellExecuteW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, EnumWindows, GetClassLongPtrW, GetClassNameW, GetForegroundWindow, GetWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, IsZoomed, PostMessageW,
    SendMessageTimeoutW, SetForegroundWindow, SetWindowPos, ShowWindow, GCLP_HICON, GCLP_HICONSM,
    GWL_EXSTYLE, GW_OWNER, HICON, ICON_BIG, ICON_SMALL, ICON_SMALL2, SMTO_ABORTIFHUNG,
    SWP_NOACTIVATE, SWP_NOZORDER, SW_RESTORE, SW_SHOWNORMAL, WM_CLOSE, WM_GETICON,
    WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

pub const MAX_DOCK_APPS: usize = 12;

#[derive(Debug, Clone)]
pub struct AppWindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub is_active: bool,
    pub is_minimized: bool,
}

#[derive(Debug, Clone)]
pub struct AppEntry {
    pub id: u32,
    pub hwnd: isize, // Primary/active HWND (0 if pinned launcher only, not currently running)
    pub title: String,
    pub short_name: String,
    pub exe_path: String,
    pub launch_target: String,
    pub icon_key: String,
    pub is_running: bool,
    pub is_active: bool,
    pub is_pinned: bool,
    pub pin_index: Option<usize>, // Index inside ProfileStore::pinned_dock()
    /// All live top-level windows belonging to this app (supports multi-window hover picker!).
    pub windows: Vec<AppWindowInfo>,
}

#[derive(Debug, Clone)]
pub struct IconPixels {
    pub width: u32,
    pub height: u32,
    pub pbgra: Vec<u8>, // Premultiplied 32bpp BGRA
}

struct EnumCtx {
    self_hwnd: isize,
    fg_hwnd: isize,
    found: Vec<AppEntry>,
}

fn exe_matches_pin(exe_path: &str, pin: &PinnedDockItem) -> bool {
    let exe_file = Path::new(exe_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if exe_file.is_empty() {
        return false;
    }
    let pin_target_file = Path::new(&pin.target)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&pin.target)
        .to_ascii_lowercase();
    let pin_icon_file = Path::new(&pin.icon_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if exe_file == pin_target_file || (!pin_icon_file.is_empty() && exe_file == pin_icon_file) {
        return true;
    }
    // Special alias: wt.exe launches WindowsTerminal.exe
    if pin_target_file == "wt.exe" && exe_file == "windowsterminal.exe" {
        return true;
    }
    false
}

/// Enumerates live visible top-level windows and merges them with the user's ordered
/// Windows-style pinned dock items from `ProfileStore`, keeping unpinned apps in a stable
/// first-seen order (`stable_order`) so switching focus never swaps icons around!
pub fn enumerate_apps(
    self_hwnd: HWND,
    pinned_dock: &[PinnedDockItem],
    stable_order: &mut Vec<String>,
) -> Vec<AppEntry> {
    let fg = unsafe { GetForegroundWindow() };
    let mut ctx = EnumCtx {
        self_hwnd: self_hwnd.0 as isize,
        fg_hwnd: fg.0 as isize,
        found: Vec::new(),
    };

    unsafe {
        let _ = EnumWindows(
            Some(enum_window_proc),
            LPARAM(&mut ctx as *mut EnumCtx as isize),
        );
    }

    let mut result: Vec<AppEntry> = Vec::with_capacity(MAX_DOCK_APPS);
    let mut seen_exes: HashSet<String> = HashSet::new();

    // 1. Place all user-pinned dock items in their exact saved order (linking ALL matching running windows!)
    for (pin_idx, pin) in pinned_dock.iter().enumerate() {
        if result.len() >= MAX_DOCK_APPS {
            break;
        }
        let mut matched: Vec<AppEntry> = Vec::new();
        let mut remaining: Vec<AppEntry> = Vec::with_capacity(ctx.found.len());
        for w in ctx.found.drain(..) {
            if exe_matches_pin(&w.exe_path, pin) {
                matched.push(w);
            } else {
                remaining.push(w);
            }
        }
        ctx.found = remaining;

        if !matched.is_empty() {
            let mut running = matched.remove(0);
            for extra in matched {
                if extra.is_active {
                    running.is_active = true;
                    running.hwnd = extra.hwnd;
                    running.title = extra.title.clone();
                }
                running.windows.extend(extra.windows);
            }
            running.is_pinned = true;
            running.pin_index = Some(pin_idx);
            running.launch_target = pin.target.clone();
            running.id = (result.len() as u32) + 1;
            seen_exes.insert(running.exe_path.to_ascii_lowercase());
            result.push(running);
        } else {
            let icon_probe = if !pin.icon_path.is_empty() {
                pin.icon_path.clone()
            } else {
                pin.target.clone()
            };
            result.push(AppEntry {
                id: (result.len() as u32) + 1,
                hwnd: 0,
                title: pin.title.clone(),
                short_name: pin.title.clone(),
                exe_path: icon_probe,
                launch_target: pin.target.clone(),
                icon_key: format!("pin:{}", pin.target.to_ascii_lowercase()),
                is_running: false,
                is_active: false,
                is_pinned: true,
                pin_index: Some(pin_idx),
                windows: Vec::new(),
            });
        }
    }

    // 2. Group remaining live running windows by exe_key, then order them stably by `stable_order`
    //    so clicking/switching apps NEVER shuffles their icon positions in the App Dock!
    let mut unpinned: Vec<(String, AppEntry)> = Vec::new();
    for win in ctx.found {
        let exe_key = if win.exe_path.is_empty() {
            win.title.to_ascii_lowercase()
        } else {
            win.exe_path.to_ascii_lowercase()
        };
        if seen_exes.contains(&exe_key) {
            if let Some(existing) = result.iter_mut().find(|r| {
                if !win.exe_path.is_empty() {
                    r.exe_path.eq_ignore_ascii_case(&win.exe_path)
                } else {
                    r.title.eq_ignore_ascii_case(&win.title)
                }
            }) {
                if win.is_active {
                    existing.is_active = true;
                    existing.hwnd = win.hwnd;
                    existing.title = win.title.clone();
                }
                existing.windows.extend(win.windows);
            }
            continue;
        }
        if let Some((_, existing)) = unpinned.iter_mut().find(|(k, _)| k == &exe_key) {
            if win.is_active {
                existing.is_active = true;
                existing.hwnd = win.hwnd;
                existing.title = win.title.clone();
            }
            existing.windows.extend(win.windows);
        } else {
            unpinned.push((exe_key, win));
        }
    }

    // Prune exited apps from `stable_order` and append newly launched apps at the end
    let active_keys: HashSet<String> = unpinned.iter().map(|(k, _)| k.clone()).collect();
    stable_order.retain(|k| active_keys.contains(k));
    for (k, _) in &unpinned {
        if !stable_order.iter().any(|s| s == k) {
            stable_order.push(k.clone());
        }
    }

    unpinned.sort_by_key(|(k, _)| {
        stable_order
            .iter()
            .position(|s| s == k)
            .unwrap_or(usize::MAX)
    });

    let mut next_id = (result.len() as u32) + 1;
    for (_, mut win) in unpinned {
        if result.len() >= MAX_DOCK_APPS {
            break;
        }
        win.id = next_id;
        win.pin_index = None;
        next_id += 1;
        result.push(win);
    }

    result
}

unsafe extern "system" fn enum_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut EnumCtx);
    if hwnd.0 as isize == ctx.self_hwnd {
        return BOOL(1);
    }
    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }

    let mut cloaked: u32 = 0;
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut u32 as *mut c_void,
        std::mem::size_of::<u32>() as u32,
    )
    .is_ok()
        && cloaked != 0
    {
        return BOOL(1);
    }

    let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    if (ex_style & WS_EX_TOOLWINDOW.0) != 0 && (ex_style & WS_EX_APPWINDOW.0) == 0 {
        return BOOL(1);
    }
    if (ex_style & WS_EX_NOACTIVATE.0) != 0 {
        return BOOL(1);
    }

    if let Ok(owner) = GetWindow(hwnd, GW_OWNER) {
        if !owner.0.is_null() && (ex_style & WS_EX_APPWINDOW.0) == 0 {
            return BOOL(1);
        }
    }

    let title_len = GetWindowTextLengthW(hwnd);
    if title_len <= 0 {
        return BOOL(1);
    }

    let mut rect = RECT::default();
    if GetWindowRect(hwnd, &mut rect).is_err() {
        return BOOL(1);
    }
    if (rect.right - rect.left) < 40 || (rect.bottom - rect.top) < 40 {
        if !IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }
    }

    let mut cls_buf = [0u16; 128];
    let cls_len = GetClassNameW(hwnd, &mut cls_buf) as usize;
    let class_name = String::from_utf16_lossy(&cls_buf[..cls_len]);
    if matches!(
        class_name.as_str(),
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Windows.UI.Core.CoreWindow"
            | "BloodShardGlassHost"
            | "BloodShardGlassBar"
            | "BloodShardLauncher"
            | "BloodShardStudio"
            | "BloodShardPreview"
            | "BloodShardContextMenu"
    ) {
        return BOOL(1);
    }

    let mut title_buf = vec![0u16; (title_len as usize) + 1];
    let got = GetWindowTextW(hwnd, &mut title_buf) as usize;
    let title = String::from_utf16_lossy(&title_buf[..got]).trim().to_string();
    if title.is_empty()
        || title == "Program Manager"
        || (title == "Settings" && class_name == "Windows.UI.Core.CoreWindow")
    {
        return BOOL(1);
    }

    let exe_path = get_hwnd_exe_path(hwnd).unwrap_or_default();
    let short_name = derive_short_name(&title, &exe_path);
    let icon_key = if !exe_path.is_empty() {
        format!("exe:{}", exe_path.to_ascii_lowercase())
    } else {
        format!("hwnd:{}", hwnd.0 as isize)
    };

    let is_active = hwnd.0 as isize == ctx.fg_hwnd;
    let is_minimized = IsIconic(hwnd).as_bool();
    ctx.found.push(AppEntry {
        id: 0,
        hwnd: hwnd.0 as isize,
        title: title.clone(),
        short_name,
        exe_path,
        launch_target: String::new(),
        icon_key,
        is_running: true,
        is_active,
        is_pinned: false,
        pin_index: None,
        windows: vec![AppWindowInfo {
            hwnd: hwnd.0 as isize,
            title,
            is_active,
            is_minimized,
        }],
    });

    BOOL(1)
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
        let _ = windows::Win32::Foundation::CloseHandle(handle);
        if ok && size > 0 {
            Some(String::from_utf16_lossy(&buf[..size as usize]))
        } else {
            None
        }
    }
}

pub fn get_foreground_pid() -> u32 {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return 0;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        pid
    }
}

pub fn derive_short_name(title: &str, exe_path: &str) -> String {
    if let Some(stem) = Path::new(exe_path).file_stem().and_then(|s| s.to_str()) {
        let lower = stem.to_ascii_lowercase();
        let friendly = match lower.as_str() {
            "explorer" => "Files",
            "msedge" => "Edge",
            "chrome" => "Chrome",
            "firefox" => "Firefox",
            "code" => "VS Code",
            "windowsterminal" | "wt" => "Terminal",
            "powershell" | "pwsh" => "PowerShell",
            "cmd" => "CMD",
            "discord" => "Discord",
            "steam" => "Steam",
            "spotify" => "Spotify",
            "notepad" => "Notepad",
            "antigravity" => "Antigravity",
            _ => "",
        };
        if !friendly.is_empty() {
            return friendly.to_string();
        }
    }
    let trimmed = title.rsplit(" - ").next().unwrap_or(title).trim();
    if trimmed.chars().count() > 14 {
        trimmed.chars().take(13).collect::<String>() + "…"
    } else {
        trimmed.to_string()
    }
}

pub fn activate_or_launch(app: &AppEntry) {
    if app.hwnd != 0 {
        focus_window_hwnd(app.hwnd);
        return;
    }
    launch_new_instance(app);
}

pub fn launch_new_instance(app: &AppEntry) {
    let target = if !app.launch_target.is_empty() {
        app.launch_target.as_str()
    } else if !app.exe_path.is_empty() {
        app.exe_path.as_str()
    } else {
        return;
    };
    unsafe {
        let verb = HSTRING::from("open");
        let file = HSTRING::from(target);
        let _ = ShellExecuteW(
            HWND::default(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn close_app_window(app: &AppEntry) {
    if app.hwnd != 0 {
        close_window_hwnd(app.hwnd);
    }
}

pub fn close_all_app_windows(app: &AppEntry) {
    if app.windows.is_empty() {
        close_app_window(app);
    } else {
        for w in &app.windows {
            close_window_hwnd(w.hwnd);
        }
    }
}

pub fn focus_window_hwnd(raw_hwnd: isize) {
    if raw_hwnd == 0 {
        return;
    }
    unsafe {
        let hwnd = HWND(raw_hwnd as *mut c_void);
        // Only call SW_RESTORE if minimized — NEVER call SW_SHOWNORMAL on a maximized window
        // (SW_SHOWNORMAL un-maximizes maximized windows!).
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

pub fn close_window_hwnd(raw_hwnd: isize) {
    if raw_hwnd == 0 {
        return;
    }
    unsafe {
        let hwnd = HWND(raw_hwnd as *mut c_void);
        let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

/// Pure helper: computes the bar-safe rectangle on a monitor given the bar's edge & thickness.
pub fn compute_bar_safe_rect(
    work: RECT,
    bar_pos: crate::config::BarPosition,
    bar_inset_px: i32,
) -> RECT {
    let inset = bar_inset_px.max(0);
    match bar_pos {
        crate::config::BarPosition::Bottom => RECT {
            left: work.left,
            top: work.top,
            right: work.right,
            bottom: (work.bottom - inset).max(work.top + 120),
        },
        crate::config::BarPosition::Top => RECT {
            left: work.left,
            top: (work.top + inset).min(work.bottom - 120),
            right: work.right,
            bottom: work.bottom,
        },
        crate::config::BarPosition::Left => RECT {
            left: (work.left + inset).min(work.right - 200),
            top: work.top,
            right: work.right,
            bottom: work.bottom,
        },
        crate::config::BarPosition::Right => RECT {
            left: work.left,
            top: work.top,
            right: (work.right - inset).max(work.left + 200),
            bottom: work.bottom,
        },
    }
}

/// Fits/bumps a window cleanly clear of BloodShard's bar on its monitor:
/// - If maximized (`IsZoomed`): restores and snaps cleanly to the full bar-safe work rect.
/// - If tiled/half-screen (e.g. Discord on the bottom half of a side monitor): preserves its
///   non-overlapping edges and smoothly trims/bumps ONLY the edge covered by BloodShard!
pub fn fit_window_clear_of_bar(
    raw_hwnd: isize,
    mon: &crate::monitors::MonitorInfo,
    bar_pos: crate::config::BarPosition,
    bar_inset_px: i32,
) -> bool {
    if raw_hwnd == 0 {
        return false;
    }
    let hwnd = HWND(raw_hwnd as *mut c_void);
    unsafe {
        if !IsWindow(hwnd).as_bool() {
            return false;
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let base_work = RECT {
            left: mon.rc_work.left,
            top: mon.rc_work.top,
            right: mon.rc_work.right,
            bottom: mon.rc_monitor.bottom.max(mon.rc_work.bottom),
        };
        let safe = compute_bar_safe_rect(base_work, bar_pos, bar_inset_px);

        let target = if IsZoomed(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            safe
        } else {
            let mut wr = RECT::default();
            if GetWindowRect(hwnd, &mut wr).is_err() {
                safe
            } else {
                let mut r = wr;
                match bar_pos {
                    crate::config::BarPosition::Bottom => {
                        if r.bottom > safe.bottom {
                            r.bottom = safe.bottom;
                            if r.bottom - r.top < 240 {
                                r.top = (r.bottom - 240).max(safe.top);
                            }
                        } else {
                            // Already clear -> snap cleanly to the full bar-safe area!
                            r = safe;
                        }
                    }
                    crate::config::BarPosition::Top => {
                        if r.top < safe.top {
                            r.top = safe.top;
                            if r.bottom - r.top < 240 {
                                r.bottom = (r.top + 240).min(safe.bottom);
                            }
                        } else {
                            r = safe;
                        }
                    }
                    crate::config::BarPosition::Left => {
                        if r.left < safe.left {
                            r.left = safe.left;
                            if r.right - r.left < 320 {
                                r.right = (r.left + 320).min(safe.right);
                            }
                        } else {
                            r = safe;
                        }
                    }
                    crate::config::BarPosition::Right => {
                        if r.right > safe.right {
                            r.right = safe.right;
                            if r.right - r.left < 320 {
                                r.left = (r.right - 320).max(safe.left);
                            }
                        } else {
                            r = safe;
                        }
                    }
                }
                r
            }
        };

        let w = (target.right - target.left).max(200);
        let h = (target.bottom - target.top).max(160);
        let ok = SetWindowPos(
            hwnd,
            HWND::default(),
            target.left,
            target.top,
            w,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .is_ok();
        let _ = SetForegroundWindow(hwnd);
        ok
    }
}

pub fn open_path_in_shell(path: &Path) {
    unsafe {
        let verb = HSTRING::from("open");
        let file = HSTRING::from(path.as_os_str());
        let _ = ShellExecuteW(
            HWND::default(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Extracts an app icon into a 32x32 premultiplied BGRA bitmap via WIC.
pub fn extract_app_icon_pixels(app: &AppEntry) -> Option<IconPixels> {
    unsafe {
        let mut owned_icon = false;
        let mut hicon = HICON::default();

        if app.hwnd != 0 {
            let hwnd = HWND(app.hwnd as *mut c_void);
            let mut result: usize = 0;
            for kind in [ICON_BIG as usize, ICON_SMALL2 as usize, ICON_SMALL as usize] {
                if SendMessageTimeoutW(
                    hwnd,
                    WM_GETICON,
                    WPARAM(kind),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG,
                    60,
                    Some(&mut result),
                )
                .0 != 0
                    && result != 0
                {
                    hicon = HICON(result as *mut c_void);
                    break;
                }
            }

            if hicon.0.is_null() {
                let cls_icon = GetClassLongPtrW(hwnd, GCLP_HICON);
                if cls_icon != 0 {
                    hicon = HICON(cls_icon as *mut c_void);
                } else {
                    let cls_sm = GetClassLongPtrW(hwnd, GCLP_HICONSM);
                    if cls_sm != 0 {
                        hicon = HICON(cls_sm as *mut c_void);
                    }
                }
            }
        }

        let probe_path = if !app.exe_path.is_empty() && Path::new(&app.exe_path).exists() {
            Some(app.exe_path.as_str())
        } else if !app.launch_target.is_empty() && Path::new(&app.launch_target).exists() {
            Some(app.launch_target.as_str())
        } else {
            None
        };

        if hicon.0.is_null() {
            if let Some(p) = probe_path {
                let mut shfi = SHFILEINFOW::default();
                let wide = HSTRING::from(p);
                let res = SHGetFileInfoW(
                    PCWSTR(wide.as_ptr()),
                    windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
                    Some(&mut shfi),
                    std::mem::size_of::<SHFILEINFOW>() as u32,
                    SHGFI_ICON | SHGFI_LARGEICON,
                );
                if res != 0 && !shfi.hIcon.0.is_null() {
                    hicon = shfi.hIcon;
                    owned_icon = true;
                }
            }
        }

        if hicon.0.is_null() {
            return None;
        }

        let pixels = hicon_to_pbgra(hicon, 32, 32);

        if owned_icon {
            let _ = DestroyIcon(hicon);
        }

        pixels
    }
}

/// Extracts a crisp 32x32 premultiplied BGRA Windows icon for any file path, `.lnk`, `.exe`,
/// folder, `hwnd:<val>`, or well-known system command/URI (used by Search Pinned/Recent/All Apps).
pub fn extract_path_icon_pixels(target: &str) -> Option<IconPixels> {
    let trimmed = target.trim();
    if trimmed.is_empty() || trimmed.starts_with("cmd:") {
        return None;
    }

    // Live window handle target (`hwnd:12345`)
    if let Some(rest) = trimmed.strip_prefix("hwnd:") {
        if let Ok(raw_hwnd) = rest.trim().parse::<isize>() {
            if raw_hwnd != 0 {
                let dummy = AppEntry {
                    id: 0,
                    hwnd: raw_hwnd,
                    title: String::new(),
                    short_name: String::new(),
                    exe_path: String::new(),
                    launch_target: String::new(),
                    icon_key: String::new(),
                    is_running: true,
                    is_active: false,
                    is_pinned: false,
                    pin_index: None,
                    windows: Vec::new(),
                };
                if let Some(px) = extract_app_icon_pixels(&dummy) {
                    return Some(px);
                }
            }
        }
    }

    let lower = trimmed.to_ascii_lowercase();
    let resolved: String = if lower == "explorer.exe" || lower == "explorer" {
        r"C:\Windows\explorer.exe".to_string()
    } else if lower == "wt.exe" || lower.contains("windowsterminal") {
        let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
        let wt = Path::new(&local)
            .join("Microsoft")
            .join("WindowsApps")
            .join("wt.exe");
        if wt.exists() {
            wt.to_string_lossy().into_owned()
        } else {
            r"C:\Windows\System32\cmd.exe".to_string()
        }
    } else if lower.starts_with("ms-settings:") {
        let sys_settings = r"C:\Windows\ImmersiveControlPanel\SystemSettings.exe";
        if Path::new(sys_settings).exists() {
            sys_settings.to_string()
        } else {
            r"C:\Windows\System32\control.exe".to_string()
        }
    } else if lower == "cmd.exe" || lower == "cmd" {
        r"C:\Windows\System32\cmd.exe".to_string()
    } else if lower == "notepad.exe" || lower == "notepad" {
        r"C:\Windows\System32\notepad.exe".to_string()
    } else if lower.starts_with("steam://") {
        let steam_default = r"C:\Program Files (x86)\Steam\steam.exe";
        if Path::new(steam_default).exists() {
            steam_default.to_string()
        } else {
            return None;
        }
    } else if let Some((prog, _args)) = trimmed.split_once('|') {
        prog.trim().to_string()
    } else {
        trimmed.to_string()
    };

    unsafe {
        let mut shfi = SHFILEINFOW::default();
        let wide = HSTRING::from(resolved.as_str());
        let exists = Path::new(&resolved).exists();
        let flags = if exists {
            SHGFI_ICON | SHGFI_LARGEICON
        } else {
            // Extension-based shell icon lookup for virtual paths or unexpanded filenames
            SHGFI_ICON
                | SHGFI_LARGEICON
                | windows::Win32::UI::Shell::SHGFI_USEFILEATTRIBUTES
        };
        let attrs = if exists {
            windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0)
        } else {
            windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL
        };
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            attrs,
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags,
        );
        if res == 0 || shfi.hIcon.0.is_null() {
            return None;
        }
        let pixels = hicon_to_pbgra(shfi.hIcon, 32, 32);
        let _ = DestroyIcon(shfi.hIcon);
        pixels
    }
}

pub unsafe fn hicon_to_pbgra(hicon: HICON, target_w: u32, target_h: u32) -> Option<IconPixels> {
    let factory: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
    let wic_bmp = factory.CreateBitmapFromHICON(hicon).ok()?;

    let scaler = factory.CreateBitmapScaler().ok()?;
    scaler
        .Initialize(&wic_bmp, target_w, target_h, WICBitmapInterpolationModeFant)
        .ok()?;

    let converter = factory.CreateFormatConverter().ok()?;
    converter
        .Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .ok()?;

    let stride = target_w * 4;
    let mut pbgra = vec![0u8; (stride * target_h) as usize];
    converter
        .CopyPixels(std::ptr::null(), stride, &mut pbgra)
        .ok()?;

    Some(IconPixels {
        width: target_w,
        height: target_h,
        pbgra,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::BarPosition;

    #[test]
    fn bar_safe_rect_handles_all_four_edges() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        assert_eq!(
            compute_bar_safe_rect(work, BarPosition::Bottom, 64).bottom,
            1016
        );
        assert_eq!(compute_bar_safe_rect(work, BarPosition::Top, 64).top, 64);
        assert_eq!(compute_bar_safe_rect(work, BarPosition::Left, 70).left, 70);
        assert_eq!(
            compute_bar_safe_rect(work, BarPosition::Right, 70).right,
            1850
        );
    }
}
