//! Zero-injection game & fullscreen focus detection.
//!
//! Ensures the BloodShard Search hotkey never activates while a game is focused
//! and supports clean fullscreen auto-hide without ever injecting DLLs or hooking
//! graphics APIs (100% anti-cheat safe).

use std::ffi::c_void;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible, IsZoomed, GWL_STYLE, WS_CAPTION, WS_SYSMENU,
};

/// Result of querying whether a game or fullscreen application currently holds focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GameFocusState {
    /// True when the foreground process/window is detected as an active game.
    pub is_game_focused: bool,
    /// True when the foreground app is exclusive D3D fullscreen, QUNS_BUSY, or borderless fullscreen.
    pub is_fullscreen: bool,
    /// Monitor rectangle hosting the active fullscreen game (when identifiable), so BloodShard
    /// can auto-hide ONLY on the gaming display while staying visible on side-panel monitors.
    pub fullscreen_monitor_rect: Option<RECT>,
    /// Short diagnostic tag explaining why detection triggered (or `"none"`).
    pub reason: &'static str,
}

impl GameFocusState {
    pub const fn none(reason: &'static str) -> Self {
        Self {
            is_game_focused: false,
            is_fullscreen: false,
            fullscreen_monitor_rect: None,
            reason,
        }
    }

    /// Convenience predicate matching Blood core's suppression condition.
    #[allow(dead_code)]
    pub const fn should_suppress_search(&self) -> bool {
        self.is_game_focused || self.is_fullscreen
    }
}

/// Decides whether a specific monitor's BloodShard bar should auto-hide for the current game state.
/// When `hide_only_game_monitor` is true (default), only the monitor hosting the fullscreen game
/// hides its bar — secondary / portrait side-panel displays keep BloodShard visible!
pub fn should_hide_bar_for_game(
    bar_rc_monitor: RECT,
    bar_is_primary: bool,
    gs: &GameFocusState,
    auto_hide_in_game: bool,
    hide_only_game_monitor: bool,
) -> bool {
    if !auto_hide_in_game || !gs.is_fullscreen {
        return false;
    }
    if !hide_only_game_monitor {
        return true;
    }
    match gs.fullscreen_monitor_rect {
        Some(game_rc) => rects_equal(bar_rc_monitor, game_rc),
        None => bar_is_primary,
    }
}

#[inline]
fn rects_equal(a: RECT, b: RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

/// Inspects Windows notification state, foreground window bounds, window class,
/// and foreground process path using read-only Win32 APIs (zero injection).
pub fn detect_game_focus(own_hwnds: &[HWND]) -> GameFocusState {
    let fg = unsafe { GetForegroundWindow() };
    let fg_is_valid_external = !fg.0.is_null()
        && !own_hwnds.iter().any(|h| !h.0.is_null() && h.0 == fg.0)
        && unsafe { IsWindowVisible(fg).as_bool() && !IsIconic(fg).as_bool() };
    let fg_mon_rect = if fg_is_valid_external {
        get_window_monitor_rect(fg)
    } else {
        None
    };

    // Never treat browsers or normal desktop apps as fullscreen games even if hardware video
    // playback briefly reports QUNS_RUNNING_D3D_FULL_SCREEN or QUNS_BUSY!
    let fg_exe_path = if fg_is_valid_external {
        get_hwnd_exe_path(fg)
    } else {
        None
    };
    if let Some(ref p) = fg_exe_path {
        let norm = p.replace('/', "\\").to_ascii_lowercase();
        let file_name = norm.rsplit('\\').next().unwrap_or(norm.as_str());
        if is_excluded_non_game_exe(file_name) {
            return GameFocusState::none("desktop_browser_or_app");
        }
    }

    // 1. Check OS user notification state (exclusive Direct3D fullscreen / presentation busy)
    let quns = unsafe { SHQueryUserNotificationState().ok() };
    if matches!(quns, Some(QUNS_RUNNING_D3D_FULL_SCREEN)) {
        return GameFocusState {
            is_game_focused: true,
            is_fullscreen: true,
            fullscreen_monitor_rect: fg_mon_rect,
            reason: "quns_d3d_fullscreen",
        };
    }
    let quns_busy = matches!(quns, Some(QUNS_BUSY));

    // 2. Inspect foreground window
    if fg.0.is_null() {
        return if quns_busy {
            GameFocusState {
                is_game_focused: false,
                is_fullscreen: true,
                fullscreen_monitor_rect: None,
                reason: "quns_busy",
            }
        } else {
            GameFocusState::none("no_foreground")
        };
    }

    // Never treat BloodShard's own windows (bar, launcher, studio) as a game
    if own_hwnds.iter().any(|h| !h.0.is_null() && h.0 == fg.0) {
        return GameFocusState::none("own_window");
    }

    unsafe {
        if !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() {
            return if quns_busy {
                GameFocusState {
                    is_game_focused: false,
                    is_fullscreen: true,
                    fullscreen_monitor_rect: None,
                    reason: "quns_busy",
                }
            } else {
                GameFocusState::none("not_visible")
            };
        }
    }

    let class_name = get_window_class_name(fg);
    if is_shell_or_desktop_class(&class_name) {
        return GameFocusState::none("shell_or_desktop");
    }

    let exe_path = fg_exe_path;

    let borderless_fs = is_window_covering_monitor(fg);
    let game_path = exe_path
        .as_deref()
        .map(is_known_game_path)
        .unwrap_or(false);
    let game_class = is_known_game_window_class(&class_name);

    let mut state = classify_foreground(quns_busy, borderless_fs, game_path, game_class);
    if state.is_fullscreen {
        state.fullscreen_monitor_rect = fg_mon_rect;
    }
    state
}

/// Pure classification matrix combining OS notification state, borderless fullscreen geometry,
/// process path heuristics, and game-engine window classes.
pub fn classify_foreground(
    quns_busy: bool,
    borderless_fullscreen: bool,
    is_game_path: bool,
    is_game_class: bool,
) -> GameFocusState {
    if is_game_path && (borderless_fullscreen || quns_busy) {
        return GameFocusState {
            is_game_focused: true,
            is_fullscreen: true,
            fullscreen_monitor_rect: None,
            reason: "game_fullscreen",
        };
    }
    if is_game_path {
        return GameFocusState {
            is_game_focused: true,
            is_fullscreen: false,
            fullscreen_monitor_rect: None,
            reason: "game_process_path",
        };
    }
    if is_game_class && (borderless_fullscreen || quns_busy) {
        return GameFocusState {
            is_game_focused: true,
            is_fullscreen: true,
            fullscreen_monitor_rect: None,
            reason: "game_class_fullscreen",
        };
    }
    if is_game_class {
        return GameFocusState {
            is_game_focused: true,
            is_fullscreen: false,
            fullscreen_monitor_rect: None,
            reason: "game_window_class",
        };
    }
    if quns_busy && borderless_fullscreen {
        return GameFocusState {
            is_game_focused: true,
            is_fullscreen: true,
            fullscreen_monitor_rect: None,
            reason: "quns_busy_fullscreen",
        };
    }
    if quns_busy {
        return GameFocusState {
            is_game_focused: false,
            is_fullscreen: true,
            fullscreen_monitor_rect: None,
            reason: "quns_busy",
        };
    }
    if borderless_fullscreen {
        return GameFocusState {
            is_game_focused: false,
            is_fullscreen: true,
            fullscreen_monitor_rect: None,
            reason: "borderless_fullscreen",
        };
    }
    GameFocusState::none("desktop_app")
}

/// Returns true if `win_rc` covers at least 99% of `mon_rc` (both area and dimensions),
/// reliably detecting borderless fullscreen windows while excluding normal maximized
/// windows that respect a taskbar or docked side panel.
pub fn is_rect_fullscreen(win_rc: RECT, mon_rc: RECT) -> bool {
    let mon_w = (mon_rc.right - mon_rc.left) as i64;
    let mon_h = (mon_rc.bottom - mon_rc.top) as i64;
    if mon_w <= 0 || mon_h <= 0 {
        return false;
    }

    // Clamp window rect to this monitor's bounds so multi-monitor spanning doesn't inflate area
    let inter_l = win_rc.left.max(mon_rc.left);
    let inter_t = win_rc.top.max(mon_rc.top);
    let inter_r = win_rc.right.min(mon_rc.right);
    let inter_b = win_rc.bottom.min(mon_rc.bottom);

    let inter_w = (inter_r - inter_l).max(0) as i64;
    let inter_h = (inter_b - inter_t).max(0) as i64;
    if inter_w == 0 || inter_h == 0 {
        return false;
    }

    let mon_area = (mon_w as f64) * (mon_h as f64);
    let inter_area = (inter_w as f64) * (inter_h as f64);
    let area_ratio = inter_area / mon_area;
    let w_ratio = (inter_w as f64) / (mon_w as f64);
    let h_ratio = (inter_h as f64) / (mon_h as f64);

    area_ratio >= 0.99 && w_ratio >= 0.99 && h_ratio >= 0.99
}

/// Excludes Windows desktop/shell host classes and BloodShard's own overlay classes.
pub fn is_shell_or_desktop_class(class_name: &str) -> bool {
    matches!(
        class_name,
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "Windows.UI.Core.CoreWindow"
            | "BloodShardGlassHost"
            | "BloodShardLauncher"
            | "BloodShardStudio"
    )
}

/// Known game-engine top-level window classes (Unreal, Unity, SDL, Source, Riot, RAGE, etc.).
pub fn is_known_game_window_class(class_name: &str) -> bool {
    matches!(
        class_name,
        "UnrealWindow"
            | "UnityWndClass"
            | "SDL_app"
            | "Valve001"
            | "RiotWindowClass"
            | "CryENGINE"
            | "GLFW30"
            | "grcWindow"
            | "TankWindowClass"
            | "GxWindowClass"
            | "Respawn001"
            | "Frostbite"
            | "REEngine"
    )
}

/// Path & executable heuristics for detecting active games across Steam, Epic, Xbox,
/// GOG, Riot, Battle.net, Ubisoft, EA, Rockstar, and common game binaries while
/// excluding store launchers and normal productivity apps.
pub fn is_known_game_path(exe_path: &str) -> bool {
    if exe_path.is_empty() {
        return false;
    }
    let norm = exe_path.replace('/', "\\").to_ascii_lowercase();
    let file_name = norm.rsplit('\\').next().unwrap_or(norm.as_str());

    // Never treat launchers, store clients, browsers, or BloodShard itself as a game
    if is_excluded_non_game_exe(file_name) {
        return false;
    }

    // Storefront launcher sub-trees (not actual games)
    if norm.contains("\\epic games\\launcher\\")
        || norm.contains("\\riot games\\riot client\\")
        || norm.contains("\\rockstar games\\launcher\\")
        || norm.contains("\\rockstar games\\social club\\")
        || norm.contains("\\ubisoft game launcher\\cache\\")
        || norm.contains("\\battle.net\\battle.net.")
    {
        return false;
    }

    // Known game installation directories
    const GAME_DIR_MARKERS: &[&str] = &[
        "\\steamapps\\common\\",
        "\\epic games\\",
        "\\xboxgames\\",
        "\\gog galaxy\\games\\",
        "\\gog games\\",
        "\\riot games\\",
        "\\ubisoft game launcher\\games\\",
        "\\ea games\\",
        "\\origin games\\",
        "\\rockstar games\\",
        "\\battle.net\\",
        "\\blizzard\\",
    ];
    if GAME_DIR_MARKERS.iter().any(|m| norm.contains(m)) {
        return true;
    }

    // Unreal Engine shipping binaries
    if file_name.ends_with("-win64-shipping.exe")
        || file_name.ends_with("-win32-shipping.exe")
        || file_name.ends_with("-win64-test.exe")
    {
        return true;
    }

    // Well-known standalone game executables (even if installed in custom folders)
    matches!(
        file_name,
        "cs2.exe"
            | "dota2.exe"
            | "valorant.exe"
            | "league of legends.exe"
            | "overwatch.exe"
            | "r5apex.exe"
            | "eldenring.exe"
            | "cyberpunk2077.exe"
            | "starfield.exe"
            | "baldursgate3.exe"
            | "bg3.exe"
            | "bg3_dx11.exe"
            | "helldivers2.exe"
            | "destiny2.exe"
            | "warframe.x64.exe"
            | "ffxiv_dx11.exe"
            | "wow.exe"
            | "wowclassic.exe"
            | "diablo iv.exe"
            | "cod.exe"
            | "gta5.exe"
            | "gta6.exe"
            | "rdr2.exe"
            | "minecraft.windows.exe"
            | "rocketleague.exe"
            | "escapefromtarkov.exe"
            | "deadlock.exe"
            | "pathofexile.exe"
            | "pathofexile_x64.exe"
            | "pathofexilesteam.exe"
            | "genshinimpact.exe"
            | "starrail.exe"
    )
}

fn is_excluded_non_game_exe(file_name: &str) -> bool {
    matches!(
        file_name,
        "steam.exe"
            | "steamwebhelper.exe"
            | "steamservice.exe"
            | "epicgameslauncher.exe"
            | "epicwebhelper.exe"
            | "battle.net.exe"
            | "agent.exe"
            | "galaxyclient.exe"
            | "galaxyclientservice.exe"
            | "riotclientservices.exe"
            | "riotclientux.exe"
            | "riotclientuxrender.exe"
            | "upc.exe"
            | "ubisoftconnect.exe"
            | "eadesktop.exe"
            | "eabackgroundservice.exe"
            | "origin.exe"
            | "xboxapp.exe"
            | "gamingservices.exe"
            | "explorer.exe"
            | "code.exe"
            | "msedge.exe"
            | "chrome.exe"
            | "firefox.exe"
            | "brave.exe"
            | "opera.exe"
            | "vivaldi.exe"
            | "arc.exe"
            | "zen.exe"
            | "waterfox.exe"
            | "librewolf.exe"
            | "discord.exe"
            | "spotify.exe"
            | "antigravity.exe"
            | "slack.exe"
            | "ms-teams.exe"
            | "teams.exe"
            | "telegram.exe"
            | "devenv.exe"
            | "obs64.exe"
            | "windowsterminal.exe"
            | "powershell.exe"
            | "pwsh.exe"
            | "cmd.exe"
            | "notepad.exe"
            | "bloodshard.exe"
    )
}

fn get_window_monitor_rect(hwnd: HWND) -> Option<RECT> {
    unsafe {
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            Some(info.rcMonitor)
        } else {
            None
        }
    }
}

fn get_window_class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) as usize };
    String::from_utf16_lossy(&buf[..len])
}

fn is_window_covering_monitor(hwnd: HWND) -> bool {
    unsafe {
        // When BloodShard expands the work area edge-to-edge (full-height apps), regular maximized
        // desktop windows cover 100% of `rcMonitor` too — NEVER misclassify a maximized captioned
        // desktop window as a borderless fullscreen game!
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        if IsZoomed(hwnd).as_bool() && ((style & WS_CAPTION.0) != 0 || (style & WS_SYSMENU.0) != 0)
        {
            return false;
        }

        let mut win_rc = RECT::default();
        let dwm_ok = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut win_rc as *mut RECT as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok();
        if !dwm_ok && GetWindowRect(hwnd, &mut win_rc).is_err() {
            return false;
        }

        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut info).as_bool() {
            return false;
        }
        is_rect_fullscreen(win_rc, info.rcMonitor)
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
        RECT {
            left: l,
            top: t,
            right: r,
            bottom: b,
        }
    }

    #[test]
    fn borderless_fullscreen_rect_threshold() {
        let mon = rect(0, 0, 1920, 1080);
        // Exact full monitor
        assert!(is_rect_fullscreen(rect(0, 0, 1920, 1080), mon));
        // Slight 2px borderless inset (>99.6% coverage)
        assert!(is_rect_fullscreen(rect(1, 1, 1919, 1079), mon));
        // Normal maximized window leaving 48px taskbar (95.5% height) -> NOT fullscreen
        assert!(!is_rect_fullscreen(rect(0, 0, 1920, 1032), mon));
        // Maximized window with docked side panel (160px on left) -> NOT fullscreen
        assert!(!is_rect_fullscreen(rect(160, 0, 1920, 1080), mon));
        // Secondary monitor offset coordinates
        let mon2 = rect(1920, 0, 4480, 1440);
        assert!(is_rect_fullscreen(rect(1920, 0, 4480, 1440), mon2));
        assert!(!is_rect_fullscreen(rect(1920, 0, 4480, 1392), mon2));
    }

    #[test]
    fn game_path_heuristics_detect_games_and_exclude_launchers() {
        // Games in known library paths
        assert!(is_known_game_path(
            r"D:\SteamLibrary\steamapps\common\Counter-Strike Global Offensive\game\bin\win64\cs2.exe"
        ));
        assert!(is_known_game_path(
            r"C:\Program Files\Epic Games\Fortnite\FortniteGame\Binaries\Win64\FortniteClient-Win64-Shipping.exe"
        ));
        assert!(is_known_game_path(
            r"C:\XboxGames\Halo Infinite\Content\game\HaloInfinite.exe"
        ));
        assert!(is_known_game_path(
            r"C:\Program Files (x86)\GOG Galaxy\Games\Cyberpunk 2077\bin\x64\Cyberpunk2077.exe"
        ));
        assert!(is_known_game_path(
            r"C:\Riot Games\VALORANT\live\ShooterGame\Binaries\Win64\VALORANT-Win64-Shipping.exe"
        ));
        assert!(is_known_game_path(
            r"D:\CustomGames\MyUnrealGame\Binaries\Win64\MyGame-Win64-Shipping.exe"
        ));

        // Store launchers & normal desktop apps must NOT trigger game detection
        assert!(!is_known_game_path(r"C:\Program Files (x86)\Steam\steam.exe"));
        assert!(!is_known_game_path(
            r"C:\Program Files (x86)\Epic Games\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe"
        ));
        assert!(!is_known_game_path(
            r"C:\Riot Games\Riot Client\RiotClientServices.exe"
        ));
        assert!(!is_known_game_path(r"C:\Program Files (x86)\Battle.net\Battle.net.exe"));
        assert!(!is_known_game_path(r"C:\Windows\explorer.exe"));
        assert!(!is_known_game_path(
            r"C:\Users\gamer\AppData\Local\Programs\Microsoft VS Code\Code.exe"
        ));
        assert!(!is_known_game_path(r"C:\Apps\BloodShard\dist\bloodshard.exe"));
    }

    #[test]
    fn shell_and_bloodshard_classes_excluded() {
        assert!(is_shell_or_desktop_class("Progman"));
        assert!(is_shell_or_desktop_class("WorkerW"));
        assert!(is_shell_or_desktop_class("Shell_TrayWnd"));
        assert!(is_shell_or_desktop_class("BloodShardGlassHost"));
        assert!(is_shell_or_desktop_class("BloodShardLauncher"));
        assert!(is_shell_or_desktop_class("BloodShardStudio"));
        assert!(!is_shell_or_desktop_class("UnrealWindow"));
        assert!(!is_shell_or_desktop_class("Chrome_WidgetWin_1"));
    }

    #[test]
    fn classification_matrix_suppresses_windowed_and_fullscreen_games() {
        let windowed_game = classify_foreground(false, false, true, false);
        assert!(windowed_game.is_game_focused);
        assert!(!windowed_game.is_fullscreen);
        assert!(windowed_game.should_suppress_search());

        let borderless_game = classify_foreground(false, true, true, true);
        assert!(borderless_game.is_game_focused);
        assert!(borderless_game.is_fullscreen);
        assert!(borderless_game.should_suppress_search());

        let normal_app = classify_foreground(false, false, false, false);
        assert!(!normal_app.is_game_focused);
        assert!(!normal_app.is_fullscreen);
        assert!(!normal_app.should_suppress_search());
    }

    #[test]
    fn per_monitor_game_hide_keeps_side_panel_visible() {
        let primary = rect(0, 0, 2560, 1440);
        let side_panel = rect(2560, 0, 4000, 2560);

        let game_on_primary = GameFocusState {
            is_game_focused: true,
            is_fullscreen: true,
            fullscreen_monitor_rect: Some(primary),
            reason: "game_fullscreen",
        };
        // Default: hide_only_game_monitor = true -> primary hides, side panel stays visible!
        assert!(should_hide_bar_for_game(primary, true, &game_on_primary, true, true));
        assert!(!should_hide_bar_for_game(side_panel, false, &game_on_primary, true, true));

        // Game on side panel -> side panel hides, primary stays visible
        let game_on_side = GameFocusState {
            fullscreen_monitor_rect: Some(side_panel),
            ..game_on_primary
        };
        assert!(!should_hide_bar_for_game(primary, true, &game_on_side, true, true));
        assert!(should_hide_bar_for_game(side_panel, false, &game_on_side, true, true));

        // Unknown monitor rect (e.g. D3D exclusive with null fg) -> primary hides, side panel stays visible
        let game_unknown_mon = GameFocusState {
            fullscreen_monitor_rect: None,
            ..game_on_primary
        };
        assert!(should_hide_bar_for_game(primary, true, &game_unknown_mon, true, true));
        assert!(!should_hide_bar_for_game(side_panel, false, &game_unknown_mon, true, true));

        // Opt-out (hide_only_game_monitor = false) -> hides both monitors
        assert!(should_hide_bar_for_game(primary, true, &game_on_primary, true, false));
        assert!(should_hide_bar_for_game(side_panel, false, &game_on_primary, true, false));

        // Auto-hide off -> hides neither
        assert!(!should_hide_bar_for_game(primary, true, &game_on_primary, false, true));
        assert!(!should_hide_bar_for_game(side_panel, false, &game_on_primary, false, true));
    }
}
