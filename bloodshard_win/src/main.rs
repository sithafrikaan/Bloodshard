#![windows_subsystem = "windows"]

mod ai_limits;
mod apps;
mod audio;
mod compositor;
mod config;
mod context_menu;
mod core_abi;
mod game_detect;
mod indexer;
mod launcher_ui;
mod media;
mod monitors;
mod network;
mod preview_ui;
mod profiles;
mod renderer;
mod stash_bridge;
mod studio_ui;
mod taskbar;
mod telemetry;
mod tray;
mod wallpaper;
mod win_key;

use crate::ai_limits::AiLimitsMonitor;
use crate::apps::{
    activate_or_launch, close_all_app_windows, close_window_hwnd, derive_short_name,
    enumerate_apps, fit_window_clear_of_bar, focus_window_hwnd, get_foreground_pid,
    launch_new_instance, open_path_in_shell, AppEntry,
};
use crate::audio::AudioSuite;
use crate::compositor::{GraphicsCore, WindowSurface};
use crate::config::{
    app_data_dir, BarPosition, CliOptions, ConfigStore, HostConfig, ThemeMode, APP_VERSION,
};
use crate::context_menu::{ContextMenuAction, GlassContextMenu, MenuEntry};
use crate::core_abi::*;
use crate::game_detect::{detect_game_focus, should_hide_bar_for_game, GameFocusState};
use crate::indexer::{build_static_items_bg, kill_process, HostCommand, SearchIndex, SearchItem};
use crate::launcher_ui::LauncherWindow;
use crate::media::MediaController;
use crate::monitors::{active_monitor, enumerate_monitors, MonitorInfo};
use crate::network::NetworkMonitor;
use crate::preview_ui::{PreviewEvent, WindowPreviewPopup};
use crate::profiles::{PinnedDockItem, PinnedSearchItem, ProfileStore, ShardLayoutOverride};
use crate::renderer::{
    rect_contains, render_frame, AiPopoverAction, BarHitMap, EditToolbarAction, FrameContext,
    HomeHitAction, HomePanelTab, PerfHitAction, PerfTab, TrayPopoverAction,
    TRAY_CUSTOMIZE_VISIBLE_ROWS,
};
use crate::stash_bridge::{
    clear_stash_files, copy_alert_screenshot, copy_stash_file_to_clipboard, focus_window_by_title,
    list_recent_stash, open_alert_screenshot, open_stash_file, open_stash_folder,
    pick_folder_dialog, set_custom_stash_dir, stash_dir, start_file_drag, PillAlert, PillAlertKind,
    StashBridge, StashEntry,
};
use crate::studio_ui::{StudioEvent, StudioWindow};
use crate::taskbar::{restore_all_taskbars, set_start_with_windows, TaskbarGuard};
use crate::telemetry::{TelemetryMonitor, TopResourceApp};
use crate::tray::{SystemTrayManager, TrayPlacement};
use crate::wallpaper::WallpaperSampler;
use crate::win_key::WinKeyInterceptor;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, ScreenToClient, SetWindowRgn, HRGN,
    RGN_OR,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, RegisterHotKey, SetFocus, TrackMouseEvent, UnregisterHotKey,
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_WIN, TME_LEAVE, TRACKMOUSEEVENT,
    VK_DOWN, VK_ESCAPE, VK_LBUTTON, VK_LEFT, VK_MENU, VK_RBUTTON, VK_RIGHT, VK_SHIFT, VK_SNAPSHOT,
    VK_SPACE, VK_UP,
};
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, GetCursorPos,
    GetMessageW, GetWindowLongPtrW, GetWindowRect, KillTimer, PeekMessageW, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, SystemParametersInfoW, TranslateMessage,
    CW_USEDEFAULT, GWL_EXSTYLE, GWL_USERDATA, HTCLIENT, HTTRANSPARENT, HWND_TOPMOST, MSG,
    PM_REMOVE, SPI_GETCLIENTAREAANIMATION, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_SHOWNOACTIVATE,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_APP, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_DROPFILES, WM_ENDSESSION, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST,
    WM_QUERYENDSESSION, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW,
    WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const CONTROLLER_CLASS: &str = "BloodShardGlassHost";
const BAR_CLASS: &str = "BloodShardGlassBar";
const WINDOW_TITLE: &str = "BloodShard";
const QUIT_MSG_NAME: &str = "BloodShard_Quit_Signal_v1";
const WM_MOUSELEAVE: u32 = 0x02A3;
pub const WM_APP_OVERLAY_EVENT: u32 = WM_APP + 10;
const WM_APP_TRAY_EVENT: u32 = WM_APP + 11;
const WM_APP_WIN_KEY_SEARCH: u32 = WM_APP + 12;

const TIMER_ANIM_ID: usize = 1;
const TIMER_SLOW_ID: usize = 2;
const TIMER_WARMUP_ID: usize = 3;
const TIMER_EDGE_ID: usize = 4;
const TIMER_PREVIEW_ID: usize = 5;
const TIMER_POPOVER_OUTSIDE_ID: usize = 6;
const HOTKEY_SEARCH_ID: i32 = 1;
const HOTKEY_PRTSC_ID: i32 = 2;
const ANIM_INTERVAL_MS: u32 = 8; // ~120 fps silky animation ONLY while animating (0% CPU at rest)
const SLOW_INTERVAL_MS: u32 = 1000; // 1 Hz clock & telemetry at rest
const EDGE_INTERVAL_MS: u32 = 60; // Lightweight edge-peek poll ONLY when auto_hide_bar is enabled
const PREVIEW_INTERVAL_MS: u32 = 45; // Lightweight hover-preview poll ONLY while hovering dock / preview
const POPOVER_OUTSIDE_INTERVAL_MS: u32 = 30; // Lightweight click-outside/Esc dismiss ONLY while a bar popover is open (0% CPU when closed)

struct BarInstance {
    hwnd: HWND,
    monitor: MonitorInfo,
    bar_pos: BarPosition,
    core: BloodCore,
    surface: WindowSurface,
    surface_w_dip: f32,
    surface_h_dip: f32,
    tracking_mouse: bool,
    hover_dip: Option<(f32, f32)>,
    dragging_slider: Option<(BsRect, Option<u32>)>,
    pending_snip_drag: Option<(f32, f32)>,
    pending_stash_drag: Option<(f32, f32, PathBuf)>,
    hit_map: BarHitMap,
    last_region_sig: Vec<(i32, i32, i32, i32)>,
    is_hidden: bool,
}

struct AppState {
    controller_hwnd: HWND,
    quit_msg: u32,
    replacing_taskbar: bool,
    taskbar_guard: Option<TaskbarGuard>,
    gfx: GraphicsCore,
    master_core: BloodCore,
    bars: Vec<BarInstance>,
    monitors: Vec<MonitorInfo>,
    cfg_store: ConfigStore,
    profile_store: ProfileStore,
    telemetry: TelemetryMonitor,
    media: MediaController,
    audio: AudioSuite,
    network: NetworkMonitor,
    stash: StashBridge,
    ai_monitor: AiLimitsMonitor,
    tray_mgr: SystemTrayManager,
    win_key: WinKeyInterceptor,
    wallpaper: WallpaperSampler,
    apps: Vec<AppEntry>,
    app_dock_order: Vec<String>,
    tray_rebroadcast_done: bool,
    search_index: SearchIndex,
    bg_index_rx: Option<mpsc::Receiver<Vec<SearchItem>>>,
    launcher: Option<LauncherWindow>,
    studio: Option<StudioWindow>,
    preview_popup: Option<WindowPreviewPopup>,
    context_menu: Option<GlassContextMenu>,
    active_alert: Option<PillAlert>,
    alert_copied_until: Option<Instant>,
    ai_popover_open: bool,
    perf_popover_open: bool,
    perf_tab: PerfTab,
    top_apps: Vec<TopResourceApp>,
    tray_popover_bar_idx: Option<usize>,
    tray_customize_mode: bool,
    tray_customize_scroll: usize,
    hover_dock_target: Option<(usize, u32, Instant)>,
    preview_leave_since: Option<Instant>,
    preview_timer_active: bool,
    win_key_peek_active: bool,
    home_tab: HomePanelTab,
    stash_items: Vec<StashEntry>,
    edit_mode_active: bool,
    registered_hotkey: u32,
    prtsc_registered: bool,
    in_fullscreen_game: bool,
    last_game_focus: GameFocusState,
    bar_edge_revealed: bool,
    edge_leave_since: Option<Instant>,
    edge_timer_active: bool,
    popover_outside_timer_active: bool,
    prev_outside_mouse_down: bool,
    prev_outside_esc_down: bool,
    start_time: Instant,
    last_tick: Instant,
    last_apps_refresh: Instant,
    last_audio_refresh: Instant,
    config_dirty_since: Option<Instant>,
    anim_timer_active: bool,
}

fn attach_parent_console() {
    unsafe {
        let h = windows::Win32::System::Console::GetStdHandle(
            windows::Win32::System::Console::STD_OUTPUT_HANDLE,
        );
        let redirected = h
            .map(|handle| !handle.is_invalid() && !handle.0.is_null())
            .unwrap_or(false);
        if !redirected {
            let _ = windows::Win32::System::Console::AttachConsole(
                windows::Win32::System::Console::ATTACH_PARENT_PROCESS,
            );
        }
    }
}

fn main() {
    let cli = CliOptions::parse_from_env();

    if cli.show_version {
        attach_parent_console();
        println!(
            "BloodShard v{APP_VERSION} (Windows 11 native host + Blood core ABI v{BS_ABI_VERSION})"
        );
        return;
    }

    if cli.show_help {
        attach_parent_console();
        println!(
            "BloodShard v{APP_VERSION} — Gamer-first floating glass desktop shell for Windows 11\n\
             Usage: bloodshard.exe [OPTIONS]\n\n\
             Options:\n\
               (default)         Replace Windows taskbar cleanly at bottom edge (backed by bloodshard_watchdog.exe)\n\
               --try             Safe side-by-side preview mode (leaves Windows taskbar visible)\n\
               --restore         Immediately restore all Windows taskbars and exit\n\
               --quit            Signal any running BloodShard instance to restore taskbar and exit cleanly\n\
               --version         Print version and exit\n\
               --bottom / --top  Place floating glass bar at bottom or top edge\n\
               --dark / --light  Use Dark or Light frosted glass theme\n\
               --snappy/--smooth/--calm  Select spring motion preset\n\
               --all-monitors    Show floating glass bar on every connected monitor\n\
               --monitor <N>     Show bar on specific monitor index (0-based)\n\
               --demo-ai         Show demo AI plan limits ring data\n\
               --no-ai           Hide AI limits shard\n\
               --expand-pill     Start with the Central Pill Gamer Sound Suite expanded\n\
               --open-ai-popover Start with the in-app AI Limits popover open\n\
               --open-launcher   Start with the Search Anything glass overlay open\n\
               --query <TEXT>    Open Search Anything with initial query (e.g. \">top\" or \"#E11D48\")\n\
               --open-studio     Start with the Customization Studio glass window open\n\
               --studio-tab <N>  Open Customization Studio directly to tab 0..5\n\
               --open-edit-mode  Start in interactive Shard Edit Mode\n\
               --test-pill-event Push a live demo Agent Pill Bridge notice on startup\n\
               --no-auto-hide    Disable fullscreen game auto-hide for preview/testing\n\
               --no-hotkey       Disable global Search hotkey registration\n\
               --help            Show this help message"
        );
        return;
    }

    if cli.restore_taskbar {
        let count = restore_all_taskbars();
        attach_parent_console();
        println!("Restored Windows taskbar ({count} tray window(s)).");
        return;
    }

    if cli.diag_tray {
        attach_parent_console();
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let mut mgr = SystemTrayManager::start(HWND::default(), WM_APP_TRAY_EVENT);
        mgr.broadcast_taskbar_created();
        let start = Instant::now();
        let mut msg = MSG::default();
        while start.elapsed() < Duration::from_millis(900) {
            unsafe {
                while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        mgr.poll_and_prune(true);
        println!(
            "BloodShard Tray Diag: total={} live={}",
            mgr.entries().len(),
            mgr.live_count()
        );
        mgr.debug_dump_live();
        for e in mgr.entries() {
            println!(
                "  [{}] live={} ver={} cb=0x{:x} uid={} hwnd=0x{:x} key={} ({:?})",
                e.label,
                e.is_live_callback,
                e.version,
                e.callback_msg,
                e.uid,
                e.target_hwnd,
                e.pref_key,
                e.placement
            );
        }
        drop(mgr);
        unsafe {
            CoUninitialize();
        }
        return;
    }

    let quit_msg = unsafe {
        let name = HSTRING::from(QUIT_MSG_NAME);
        RegisterWindowMessageW(PCWSTR(name.as_ptr()))
    };

    if cli.quit_running {
        signal_existing_instance(quit_msg);
        return;
    }

    if find_existing_window().is_some() {
        signal_existing_instance(quit_msg);
        std::thread::sleep(std::time::Duration::from_millis(160));
    }

    // Panic failsafe: always restore Windows taskbar if BloodShard ever panics unexpectedly
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = restore_all_taskbars();
        prev_hook(info);
    }));

    if let Err(err) = run_host(cli, quit_msg) {
        let _ = restore_all_taskbars();
        attach_parent_console();
        eprintln!("BloodShard startup error: {err}");
        std::process::exit(1);
    }
}

fn find_existing_window() -> Option<HWND> {
    unsafe {
        let cls = HSTRING::from(CONTROLLER_CLASS);
        let hwnd = FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null()).ok()?;
        if !hwnd.0.is_null() {
            Some(hwnd)
        } else {
            None
        }
    }
}

fn signal_existing_instance(quit_msg: u32) {
    if let Some(hwnd) = find_existing_window() {
        unsafe {
            let _ = PostMessageW(hwnd, quit_msg, WPARAM(0), LPARAM(0));
            let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

fn query_os_reduced_motion() -> bool {
    let mut anim_enabled: i32 = 1;
    unsafe {
        let ok = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut anim_enabled as *mut i32 as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok();
        ok && anim_enabled == 0
    }
}

fn select_target_monitors(monitors: &[MonitorInfo], cfg: &HostConfig) -> Vec<MonitorInfo> {
    if monitors.is_empty() {
        return Vec::new();
    }
    match cfg.monitor_mode {
        BS_MONITOR_ALL => monitors.to_vec(),
        BS_MONITOR_SPECIFIC => {
            let idx = (cfg.target_monitor as usize).min(monitors.len() - 1);
            vec![monitors[idx].clone()]
        }
        _ => {
            let pri = monitors
                .iter()
                .find(|m| m.is_primary)
                .cloned()
                .unwrap_or_else(|| monitors[0].clone());
            vec![pri]
        }
    }
}

fn register_search_hotkey(hwnd: HWND, hotkey: u32) {
    unsafe {
        let _ = UnregisterHotKey(hwnd, HOTKEY_SEARCH_ID);
        let mods = match hotkey {
            BS_HOTKEY_ALT_SPACE => MOD_ALT | MOD_NOREPEAT,
            BS_HOTKEY_CTRL_SPACE => MOD_CONTROL | MOD_NOREPEAT,
            BS_HOTKEY_WIN_SPACE => MOD_WIN | MOD_NOREPEAT,
            _ => return,
        };
        let _ = RegisterHotKey(
            hwnd,
            HOTKEY_SEARCH_ID,
            HOT_KEY_MODIFIERS(mods.0),
            VK_SPACE.0 as u32,
        );
    }
}

fn sync_prtsc_hotkey(hwnd: HWND, enabled: bool, currently_reg: &mut bool) {
    if enabled && !*currently_reg {
        unsafe {
            let ok = RegisterHotKey(
                hwnd,
                HOTKEY_PRTSC_ID,
                HOT_KEY_MODIFIERS(MOD_NOREPEAT.0),
                VK_SNAPSHOT.0 as u32,
            )
            .is_ok();
            *currently_reg = ok;
        }
    } else if !enabled && *currently_reg {
        unsafe {
            let _ = UnregisterHotKey(hwnd, HOTKEY_PRTSC_ID);
        }
        *currently_reg = false;
    }
}

/// Positions a floating glass bar overlay cleanly inside the monitor on any edge (`Bottom`, `Top`, `Left`, `Right`):
/// - Horizontal bars respect `rc_work.left .. rc_work.right` (never overlap docked side panels!).
/// - Vertical Left/Right bars float cleanly along `rc_work.left` or `rc_work.right` centered vertically.
/// - When replacing the Windows taskbar (default mode), bottom bars sit right at `rc_monitor.bottom`.
fn position_bar_window(
    hwnd: HWND,
    mon: &MonitorInfo,
    w_px: i32,
    h_px: i32,
    pos: BarPosition,
    replacing_taskbar: bool,
) {
    let rc_w = mon.rc_work;
    let work_w = rc_w.right - rc_w.left;
    let work_h = rc_w.bottom - rc_w.top;
    let bottom_edge = if replacing_taskbar {
        mon.rc_monitor.bottom
    } else {
        rc_w.bottom
    };
    let (x, y) = match pos {
        BarPosition::Bottom => (rc_w.left + ((work_w - w_px) / 2), bottom_edge - h_px),
        BarPosition::Top => (rc_w.left + ((work_w - w_px) / 2), rc_w.top),
        BarPosition::Left => (rc_w.left, rc_w.top + ((work_h - h_px) / 2)),
        BarPosition::Right => (rc_w.right - w_px, rc_w.top + ((work_h - h_px) / 2)),
    };
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x,
            y,
            w_px,
            h_px,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

fn desired_bar_surface_dip(core: &BloodCore, mon: &MonitorInfo, pos: BarPosition) -> (f32, f32) {
    if pos.is_vertical() {
        let w = 540.0f32.min((mon.work_width_dip() - 8.0).max(380.0));
        let h = mon.work_height_dip().clamp(360.0, 2200.0);
        (w, h)
    } else {
        let bounds = core.get_surface_bounds();
        (
            bounds.surface_width.max(480.0),
            bounds.surface_height.max(80.0),
        )
    }
}

fn make_metrics(mon: &MonitorInfo, fullscreen_active: bool) -> BsScreenMetrics {
    BsScreenMetrics {
        work_width: mon.work_width_dip(),
        work_height: mon.work_height_dip(),
        dpi_scale: mon.dpi_scale(),
        taskbar_inset: 0.0,
        fullscreen_active: u8::from(fullscreen_active),
        _pad0: 0,
        _pad1: 0,
        _pad2: 0,
    }
}

fn apply_profile_overrides_to_core(core: &BloodCore, overrides: &[ShardLayoutOverride]) {
    core.edit_reset_layout();
    for ov in overrides {
        core.edit_set_shard_override(&BsShardLayoutOverride {
            shard_id: ov.shard_id,
            monitor_index: ov.monitor_index,
            x: ov.x,
            y: ov.y,
            fused_group: ov.fused_group,
            has_custom_pos: u8::from(ov.has_custom_pos),
            _pad: [0; 3],
        });
    }
}

fn collect_overrides_from_core(core: &BloodCore) -> Vec<ShardLayoutOverride> {
    let mut out = Vec::new();
    for sid in [
        BS_SHARD_SEARCH,
        BS_SHARD_APPS,
        BS_SHARD_PILL,
        BS_SHARD_TELEMETRY,
        BS_SHARD_TRAY,
        BS_SHARD_AI,
    ] {
        if let Some(ov) = core.edit_get_shard_override(sid) {
            if ov.has_custom_pos != 0 || ov.fused_group >= 0 {
                out.push(ShardLayoutOverride {
                    shard_id: ov.shard_id,
                    monitor_index: ov.monitor_index,
                    x: ov.x,
                    y: ov.y,
                    fused_group: ov.fused_group,
                    has_custom_pos: ov.has_custom_pos != 0,
                });
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn create_bar_instance(
    hinstance: windows::Win32::Foundation::HINSTANCE,
    gfx: &GraphicsCore,
    master_core: &BloodCore,
    mon: MonitorInfo,
    cfg: &HostConfig,
    tray_width_dip: f32,
    overrides: &[ShardLayoutOverride],
    reduced_motion: bool,
    replacing_taskbar: bool,
    wp_col: crate::wallpaper::WallpaperColor,
    apps: &[AppEntry],
    telem: &crate::telemetry::RigTelemetry,
    media: &crate::media::MediaState,
    ai: &crate::ai_limits::AiLimitsData,
    expand_pill: bool,
) -> Result<BarInstance, String> {
    let core = master_core.spawn_sibling()?;
    core.set_config_v3(&cfg.to_bs_config_v3_for_monitor(reduced_motion, mon.index));
    let mask = cfg.effective_shards_for_monitor(mon.index);
    core.set_tray_state(mask.tray, tray_width_dip);
    core.set_wallpaper_rgb(wp_col.r, wp_col.g, wp_col.b);
    core.set_screen_metrics(&make_metrics(&mon, false));
    apply_profile_overrides_to_core(&core, overrides);
    push_clock(&core);
    push_apps(&core, apps);
    push_telemetry(&core, telem);
    push_media(&core, media, false);
    push_ai(&core, ai);

    if expand_pill {
        core.toggle_pill();
        for _ in 0..35 {
            core.tick(1.0 / 60.0);
        }
    } else {
        core.tick(0.016);
    }

    let bar_pos = cfg.effective_position_for_monitor(mon.index);
    let (surf_w_dip, surf_h_dip) = desired_bar_surface_dip(&core, &mon, bar_pos);
    let scale = mon.dpi_scale();
    let surf_w_px = (surf_w_dip * scale).round() as i32;
    let surf_h_px = (surf_h_dip * scale).round() as i32;

    let class_name = HSTRING::from(BAR_CLASS);
    let title_name = HSTRING::from(WINDOW_TITLE);
    let ex_style = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE;

    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title_name.as_ptr()),
            WS_POPUP,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            surf_w_px.max(1),
            surf_h_px.max(1),
            HWND::default(),
            None,
            hinstance,
            None,
        )
        .map_err(|e| format!("CreateWindowExW (bar) failed: {e}"))?
    };

    unsafe {
        DragAcceptFiles(hwnd, true);
    }

    position_bar_window(
        hwnd,
        &mon,
        surf_w_px,
        surf_h_px,
        bar_pos,
        replacing_taskbar,
    );

    let surface = gfx
        .create_surface(hwnd, surf_w_px.max(1) as u32, surf_h_px.max(1) as u32, mon.dpi)
        .map_err(|e| format!("WindowSurface init failed: {e}"))?;

    Ok(BarInstance {
        hwnd,
        monitor: mon,
        bar_pos,
        core,
        surface,
        surface_w_dip: surf_w_dip,
        surface_h_dip: surf_h_dip,
        tracking_mouse: false,
        hover_dip: None,
        dragging_slider: None,
        pending_snip_drag: None,
        pending_stash_drag: None,
        hit_map: BarHitMap::default(),
        last_region_sig: Vec::new(),
        is_hidden: false,
    })
}

fn run_host(cli: CliOptions, quit_msg: u32) -> Result<(), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let master_core = BloodCore::load()?;
    let cfg_store = ConfigStore::load_or_create(cli.clone());
    set_custom_stash_dir(&cfg_store.config.stash_dir);
    let profile_store = ProfileStore::load_or_create();
    let replacing_taskbar = !cli.try_mode && cfg_store.config.replace_taskbar;
    let taskbar_guard = if replacing_taskbar {
        Some(TaskbarGuard::activate_with_options(
            cfg_store.config.full_height_windows,
        ))
    } else {
        None
    };
    let reduced_motion = query_os_reduced_motion();
    let bs_cfg = cfg_store.config.to_bs_config_v3(reduced_motion);
    master_core.set_config_v3(&bs_cfg);

    let wallpaper = WallpaperSampler::new();
    let wp_col = wallpaper.current_color();
    master_core.set_wallpaper_rgb(wp_col.r, wp_col.g, wp_col.b);

    let hinstance = unsafe { GetModuleHandleW(None).map_err(|e| e.to_string())? };
    let ctrl_class = HSTRING::from(CONTROLLER_CLASS);
    let bar_class = HSTRING::from(BAR_CLASS);
    let title_name = HSTRING::from(WINDOW_TITLE);

    unsafe {
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(controller_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(ctrl_class.as_ptr()),
            ..Default::default()
        });
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(bar_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(bar_class.as_ptr()),
            ..Default::default()
        });
    }

    let controller_hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(ctrl_class.as_ptr()),
            PCWSTR(title_name.as_ptr()),
            WS_POPUP,
            0,
            0,
            0,
            0,
            HWND::default(),
            None,
            hinstance,
            None,
        )
        .map_err(|e| format!("CreateWindowExW (controller) failed: {e}"))?
    };

    let mut gfx = GraphicsCore::new().map_err(|e| format!("GraphicsCore init failed: {e}"))?;
    gfx.set_font_family(&cfg_store.config.ui_font_family);
    let monitors = enumerate_monitors();
    let primary_mon = monitors
        .iter()
        .find(|m| m.is_primary)
        .unwrap_or(&monitors[0]);
    master_core.set_screen_metrics(&make_metrics(primary_mon, false));

    let mut telemetry = TelemetryMonitor::new();
    let telem_snap = telemetry.sample();
    let media = MediaController::start();
    let media_snap = media.snapshot();
    let audio = AudioSuite::new();
    let network = NetworkMonitor::new();
    let stash = StashBridge::new();
    let ai_monitor = AiLimitsMonitor::new(
        cfg_store.config.ai_limits_source.clone(),
        cfg_store.config.ai_limits_label.clone(),
        cfg_store.config.ai_poll_interval_secs,
        cli.demo_ai,
    );
    let ai_snap = ai_monitor.snapshot();
    let tray_mgr = SystemTrayManager::start(controller_hwnd, WM_APP_TRAY_EVENT);
    let tray_w_dip = tray_mgr.desired_pill_width_dip();
    let win_key = WinKeyInterceptor::new(
        controller_hwnd,
        WM_APP_WIN_KEY_SEARCH,
        cfg_store.config.replace_win_key && !cli.no_hotkey,
    );
    // Defer EnumWindows + HICON WIC decode to 16ms post-show warmup for fast startup
    let apps: Vec<AppEntry> = Vec::new();

    push_clock(&master_core);
    push_telemetry(&master_core, &telem_snap);
    push_media(&master_core, &media_snap, false);
    push_ai(&master_core, &ai_snap);
    master_core.set_tray_state(cfg_store.config.show_tray_shard, tray_w_dip);
    master_core.tick(0.016);

    let active_overrides = profile_store
        .active()
        .map(|p| p.shard_layouts.clone())
        .unwrap_or_default();

    let target_mons = select_target_monitors(&monitors, &cfg_store.config);
    let mut bars = Vec::with_capacity(target_mons.len());
    for (idx, mon) in target_mons.into_iter().enumerate() {
        let bar = create_bar_instance(
            hinstance.into(),
            &gfx,
            &master_core,
            mon,
            &cfg_store.config,
            tray_w_dip,
            &active_overrides,
            reduced_motion,
            replacing_taskbar,
            wp_col,
            &apps,
            &telem_snap,
            &media_snap,
            &ai_snap,
            cli.expand_pill && idx == 0,
        )?;
        bars.push(bar);
    }

    let search_index = SearchIndex::new();
    register_search_hotkey(controller_hwnd, cfg_store.config.launcher_hotkey);
    let reg_hk = cfg_store.config.launcher_hotkey;
    let mut prtsc_reg = false;
    sync_prtsc_hotkey(
        controller_hwnd,
        cfg_store.config.single_monitor_prtsc,
        &mut prtsc_reg,
    );

    let init_home_tab = match cli.pill_tab {
        Some(1) => HomePanelTab::Stash,
        Some(2) => HomePanelTab::Calendar,
        _ => HomePanelTab::SoundSuite,
    };
    let init_perf_tab = match cli.perf_tab {
        Some(1) => PerfTab::Ram,
        Some(2) => PerfTab::Gpu,
        Some(3) => PerfTab::Net,
        _ => PerfTab::Cpu,
    };
    let init_stash = list_recent_stash(8);
    let init_top_apps = if cli.open_perf_popover {
        telemetry.sample_top_resource_apps(init_perf_tab == PerfTab::Cpu, 3)
    } else {
        Vec::new()
    };

    let mut state = Box::new(AppState {
        controller_hwnd,
        quit_msg,
        replacing_taskbar,
        taskbar_guard,
        gfx,
        master_core,
        bars,
        monitors,
        cfg_store,
        profile_store,
        telemetry,
        media,
        audio,
        network,
        stash,
        ai_monitor,
        tray_mgr,
        win_key,
        wallpaper,
        apps,
        app_dock_order: Vec::new(),
        tray_rebroadcast_done: false,
        search_index,
        bg_index_rx: None,
        launcher: None,
        studio: None,
        preview_popup: None,
        context_menu: None,
        active_alert: None,
        alert_copied_until: None,
        ai_popover_open: cli.open_ai_popover,
        perf_popover_open: cli.open_perf_popover,
        perf_tab: init_perf_tab,
        top_apps: init_top_apps,
        tray_popover_bar_idx: if cli.open_tray_popover { Some(0) } else { None },
        tray_customize_mode: cli.open_tray_customize,
        tray_customize_scroll: 0,
        hover_dock_target: None,
        preview_leave_since: None,
        preview_timer_active: false,
        win_key_peek_active: false,
        home_tab: init_home_tab,
        stash_items: init_stash,
        edit_mode_active: false,
        registered_hotkey: reg_hk,
        prtsc_registered: prtsc_reg,
        in_fullscreen_game: false,
        last_game_focus: GameFocusState::default(),
        bar_edge_revealed: true,
        edge_leave_since: None,
        edge_timer_active: false,
        popover_outside_timer_active: false,
        prev_outside_mouse_down: false,
        prev_outside_esc_down: false,
        start_time: Instant::now(),
        last_tick: Instant::now(),
        last_apps_refresh: Instant::now(),
        last_audio_refresh: Instant::now(),
        config_dirty_since: None,
        anim_timer_active: false,
    });

    let state_ptr = (&mut *state as *mut AppState) as isize;
    unsafe {
        SetWindowLongPtrW(controller_hwnd, GWL_USERDATA, state_ptr);
        for bar in &state.bars {
            SetWindowLongPtrW(bar.hwnd, GWL_USERDATA, state_ptr);
        }
    }

    state.render_all_bars();

    unsafe {
        for bar in &state.bars {
            let _ = ShowWindow(bar.hwnd, SW_SHOWNOACTIVATE);
        }
        SetTimer(controller_hwnd, TIMER_WARMUP_ID, 16, None);
        SetTimer(controller_hwnd, TIMER_SLOW_ID, SLOW_INTERVAL_MS, None);
    }

    if cli.expand_pill {
        state.audio.refresh_full();
        state.render_all_bars();
    }
    if cli.open_launcher {
        // Populate dock apps & lay out shards first so Search morphs from the exact final Search pill rect
        state.apps = enumerate_apps(
            state.controller_hwnd,
            state.profile_store.pinned_dock(),
            &mut state.app_dock_order,
        );
        for bar in &mut state.bars {
            push_apps(&bar.core, &state.apps);
            bar.core.tick(0.008);
        }
        state.render_all_bars();
        let frames = cli.launcher_morph_frames.unwrap_or(60);
        state.open_launcher_ui(Some(0), cli.initial_query.as_deref(), Some(frames));
    }
    if cli.open_studio {
        state.open_studio_ui(cli.studio_tab);
    }
    if cli.open_edit_mode {
        state.set_edit_mode(true);
    }
    if cli.open_preview {
        state.apps = enumerate_apps(
            state.controller_hwnd,
            state.profile_store.pinned_dock(),
            &mut state.app_dock_order,
        );
        for bar in &mut state.bars {
            push_apps(&bar.core, &state.apps);
            bar.core.tick(0.016);
        }
        state.render_all_bars();
        // Prefer an app with multiple windows, else first running app
        let demo_app = state
            .apps
            .iter()
            .find(|a| a.windows.len() > 1)
            .or_else(|| state.apps.iter().find(|a| a.is_running && !a.windows.is_empty()))
            .cloned();
        if let Some(app) = demo_app {
            state.open_preview_for_app(0, app);
        }
    }
    if cli.open_context_menu {
        state.apps = enumerate_apps(
            state.controller_hwnd,
            state.profile_store.pinned_dock(),
            &mut state.app_dock_order,
        );
        for bar in &mut state.bars {
            push_apps(&bar.core, &state.apps);
            bar.core.tick(0.016);
        }
        state.render_all_bars();
        if let Some(bar) = state.bars.first() {
            let first_item = bar.core.get_app_item(0);
            let (cx, cy) = first_item
                .map(|it| (it.rect.x + it.rect.w * 0.5, it.rect.y + it.rect.h * 0.5))
                .unwrap_or((bar.surface_w_dip * 0.5, bar.surface_h_dip - 24.0));
            let hwnd = bar.hwnd;
            state.show_bar_context_menu(hwnd, 0, cx, cy);
        }
    }
    if cli.test_pill_event {
        let demo = PillAlert {
            kind: PillAlertKind::AgentNotice,
            title: "Build Succeeded".to_string(),
            subtitle: "BloodShard v0.05 ready — click to jump".to_string(),
            status: "success".to_string(),
            focus_window: String::new(),
            file_path: None,
            ttl_secs: 10.0,
            thumb_w: 0,
            thumb_h: 0,
            thumb_pbgra: Vec::new(),
        };
        state.push_pill_alert(demo);
    }
    state.sync_anim_timer();
    state.sync_edge_timer();

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if state.config_dirty_since.is_some() {
            state.cfg_store.save();
        }

        // Explicitly restore Windows taskbar cleanly before tearing down windows
        if let Some(ref mut guard) = state.taskbar_guard {
            guard.restore();
        }

        let _ = UnregisterHotKey(controller_hwnd, HOTKEY_SEARCH_ID);
        if state.prtsc_registered {
            let _ = UnregisterHotKey(controller_hwnd, HOTKEY_PRTSC_ID);
        }
        let _ = KillTimer(controller_hwnd, TIMER_ANIM_ID);
        let _ = KillTimer(controller_hwnd, TIMER_SLOW_ID);
        let _ = KillTimer(controller_hwnd, TIMER_WARMUP_ID);
        let _ = KillTimer(controller_hwnd, TIMER_EDGE_ID);
        let _ = KillTimer(controller_hwnd, TIMER_PREVIEW_ID);
        SetWindowLongPtrW(controller_hwnd, GWL_USERDATA, 0);
        for bar in &state.bars {
            SetWindowLongPtrW(bar.hwnd, GWL_USERDATA, 0);
            let _ = DestroyWindow(bar.hwnd);
        }
    }

    drop(state);
    unsafe {
        CoUninitialize();
    }
    Ok(())
}

fn push_clock(core: &BloodCore) {
    let st = unsafe { GetLocalTime() };
    core.set_clock(
        st.wHour as u32,
        st.wMinute as u32,
        st.wSecond as u32,
        st.wDayOfWeek as u32,
        st.wDay as u32,
        st.wMonth as u32,
    );
}

fn push_apps(core: &BloodCore, apps: &[AppEntry]) {
    let items: Vec<BsAppItemIn> = apps
        .iter()
        .map(|a| BsAppItemIn {
            app_id: a.id as u64,
            is_running: u8::from(a.is_running),
            is_focused: u8::from(a.is_active),
            is_pinned: u8::from(a.is_pinned),
            has_alert: 0,
            _pad0: 0,
        })
        .collect();
    core.set_apps(&items);
}

fn push_telemetry(core: &BloodCore, t: &crate::telemetry::RigTelemetry) {
    core.set_telemetry(&BsTelemetryIn {
        cpu_pct: t.cpu_percent,
        ram_pct: t.ram_percent,
        gpu_pct: if t.has_gpu { t.gpu_percent } else { -1.0 },
        cpu_temp_c: -1.0,
        gpu_temp_c: if t.has_gpu && t.gpu_temp_c > 0.0 {
            t.gpu_temp_c
        } else {
            -1.0
        },
        net_down_mbps: 0.0,
        net_up_mbps: 0.0,
        gpu_available: u8::from(t.has_gpu),
        temp_available: u8::from(t.has_gpu && t.gpu_temp_c > 0.0),
        _pad0: 0,
        _pad1: 0,
    });
}

fn push_media(core: &BloodCore, m: &crate::media::MediaState, mic_muted: bool) {
    core.set_media(&BsMediaIn {
        has_session: u8::from(m.has_session),
        is_playing: u8::from(m.is_playing),
        mic_muted: u8::from(mic_muted),
        volume_pct: 100,
        progress: 0.0,
    });
}

fn push_audio(core: &BloodCore, a: &crate::audio::AudioSnapshot, peak: f32) {
    core.set_audio_state(&BsAudioInput {
        master_vol: a.master_vol,
        audio_peak: peak,
        mic_muted: u8::from(a.mic_muted),
        solo_comms_active: u8::from(a.solo_comms_active),
        device_count: a.devices.len().min(255) as u8,
        session_count: a.sessions.len().min(255) as u8,
    });
}

fn push_ai(core: &BloodCore, ai: &crate::ai_limits::AiLimitsData) {
    core.set_ai_limits(&BsAiLimitsIn {
        available: u8::from(ai.active),
        _pad0: 0,
        _pad1: 0,
        _pad2: 0,
        used_ratio: ai.used_fraction,
        remaining_mins: 0,
    });
}

impl BarInstance {
    fn dpi_scale(&self) -> f32 {
        self.monitor.dpi_scale()
    }

    fn ensure_surface_matches_bounds(&mut self, pos: BarPosition, replacing_taskbar: bool) {
        let (new_w, new_h) = desired_bar_surface_dip(&self.core, &self.monitor, pos);
        let pos_changed = self.bar_pos != pos;
        if pos_changed
            || (new_w - self.surface_w_dip).abs() > 1.0
            || (new_h - self.surface_h_dip).abs() > 1.0
        {
            self.bar_pos = pos;
            self.surface_w_dip = new_w;
            self.surface_h_dip = new_h;
            let scale = self.dpi_scale();
            let w_px = (new_w * scale).round() as i32;
            let h_px = (new_h * scale).round() as i32;
            position_bar_window(
                self.hwnd,
                &self.monitor,
                w_px,
                h_px,
                pos,
                replacing_taskbar,
            );
            let _ = self
                .surface
                .resize(w_px.max(1) as u32, h_px.max(1) as u32, self.monitor.dpi);
            self.last_region_sig.clear();
        }
    }

    fn update_click_through_region(&mut self, edit_mode: bool) {
        let scale = self.dpi_scale();
        if edit_mode && !self.bar_pos.is_vertical() {
            let w_px = (self.surface_w_dip * scale).round() as i32;
            let h_px = (self.surface_h_dip * scale).round() as i32;
            let sig = vec![(0, 0, w_px, h_px)];
            if sig != self.last_region_sig {
                self.last_region_sig = sig;
                unsafe {
                    let _ = SetWindowRgn(self.hwnd, HRGN::default(), true);
                }
            }
            return;
        }

        let bounds = self.core.get_surface_bounds();
        let mut rects_px: Vec<(i32, i32, i32, i32, i32)> = Vec::with_capacity(9);

        if bounds.visible_opacity > 0.02 {
            for &(_, r) in &self.hit_map.shard_rects {
                if r.w <= 1.0 || r.h <= 1.0 {
                    continue;
                }
                let pad_x = (4.0 * scale).round() as i32;
                let pad_top = (6.0 * scale).round() as i32;
                let pad_bot = (10.0 * scale).round() as i32;
                let left = ((r.x * scale).floor() as i32 - pad_x).max(0);
                let top = ((r.y * scale).floor() as i32 - pad_top).max(0);
                let right = ((r.x + r.w) * scale).ceil() as i32 + pad_x;
                let bottom = ((r.y + r.h) * scale).ceil() as i32 + pad_bot;
                let rad = ((r.radius + 4.0) * scale * 2.0).round() as i32;
                rects_px.push((left, top, right, bottom, rad));
            }

            // Include expanded Sound Suite, System Tray Overflow, Performance Popover, AI Limits Popover, OR Living Pill Banner
            for extra in [
                self.hit_map.home_panel_rect,
                self.hit_map.tray_popover_rect,
                self.hit_map.perf_popover_rect,
                self.hit_map.ai_popover_rect,
                self.hit_map.alert_banner_rect,
            ]
            .into_iter()
            .flatten()
            {
                let pad = (8.0 * scale).round() as i32;
                let left = ((extra.x * scale).floor() as i32 - pad).max(0);
                let top = ((extra.y * scale).floor() as i32 - pad).max(0);
                let right = ((extra.x + extra.w) * scale).ceil() as i32 + pad;
                let bottom = ((extra.y + extra.h) * scale).ceil() as i32 + pad;
                let rad = ((extra.radius + 4.0) * scale * 2.0).round() as i32;
                rects_px.push((left, top, right, bottom, rad));
            }
        }

        let sig: Vec<(i32, i32, i32, i32)> = rects_px
            .iter()
            .map(|&(l, t, r, b, _)| (l, t, r, b))
            .collect();
        if sig == self.last_region_sig {
            return;
        }
        self.last_region_sig = sig;

        unsafe {
            let combined: HRGN = CreateRectRgn(0, 0, 0, 0);
            for (l, t, r, b, rad) in rects_px {
                let piece = CreateRoundRectRgn(l, t, r, b, rad, rad);
                let _ = CombineRgn(combined, combined, piece, RGN_OR);
                let _ = DeleteObject(piece);
            }
            let _ = SetWindowRgn(self.hwnd, combined, true);
        }
    }

    fn search_shard_screen_rect_dip(&self) -> Option<BsRect> {
        let r = self
            .hit_map
            .shard_rects
            .iter()
            .find(|(sid, _)| *sid == BS_SHARD_SEARCH)
            .map(|(_, r)| *r)
            .or_else(|| {
                let sh = self.core.get_shard(BS_SHARD_SEARCH);
                (sh.visible != 0 && sh.rect.w > 1.0).then_some(sh.rect)
            })?;
        let mut wr = RECT::default();
        unsafe {
            if GetWindowRect(self.hwnd, &mut wr).is_err() {
                return None;
            }
        }
        let scale = self.dpi_scale();
        Some(BsRect {
            x: (wr.left as f32 / scale) + r.x,
            y: (wr.top as f32 / scale) + r.y,
            w: r.w,
            h: r.h,
            radius: r.radius,
        })
    }
}

impl AppState {
    fn own_hwnds(&self) -> Vec<HWND> {
        let mut v = Vec::with_capacity(self.bars.len() + 3);
        v.push(self.controller_hwnd);
        for bar in &self.bars {
            v.push(bar.hwnd);
        }
        if let Some(h) = self.launcher.as_ref().and_then(|l| l.hwnd()) {
            v.push(h);
        }
        if let Some(h) = self.studio.as_ref().and_then(|s| s.hwnd()) {
            v.push(h);
        }
        if let Some(h) = self.preview_popup.as_ref().and_then(|p| p.hwnd()) {
            v.push(h);
        }
        if let Some(h) = self.context_menu.as_ref().and_then(|m| m.hwnd()) {
            v.push(h);
        }
        v
    }

    fn any_animating(&self) -> bool {
        if self.master_core.is_animating() {
            return true;
        }
        if self
            .launcher
            .as_ref()
            .map(|l| l.is_animating(&self.master_core))
            .unwrap_or(false)
        {
            return true;
        }
        if self.edit_mode_active {
            return false;
        }
        if self.cfg_store.config.audio_reactive_pill && self.audio.snapshot().peak > 0.015 {
            return true;
        }
        self.bars.iter().any(|b| b.core.is_animating())
    }

    fn sync_anim_timer(&mut self) {
        self.sync_popover_outside_timer();
        let want = self.any_animating();
        if want && !self.anim_timer_active {
            self.last_tick = Instant::now();
            unsafe {
                SetTimer(self.controller_hwnd, TIMER_ANIM_ID, ANIM_INTERVAL_MS, None);
            }
            self.anim_timer_active = true;
        } else if !want && self.anim_timer_active {
            unsafe {
                let _ = KillTimer(self.controller_hwnd, TIMER_ANIM_ID);
            }
            self.anim_timer_active = false;
            self.gfx.trim_memory();
        }
    }

    fn render_bar_index(&mut self, idx: usize) {
        let media_snap = self.media.snapshot();
        let ai_snap = self.ai_monitor.snapshot();
        let time_secs = self.start_time.elapsed().as_secs_f32();
        let cfg = &self.cfg_store.config;
        let profile_names = self.profile_store.profile_names();
        let active_profile = self.profile_store.active_profile().to_string();
        let copied_flash = self
            .alert_copied_until
            .map(|until| Instant::now() < until)
            .unwrap_or(false);

        let local_st = unsafe { GetLocalTime() };
        let local_date = (local_st.wYear, local_st.wMonth, local_st.wDay, local_st.wDayOfWeek);

        if let Some(bar) = self.bars.get_mut(idx) {
            let mon_pos = cfg.effective_position_for_monitor(bar.monitor.index);
            bar.ensure_surface_matches_bounds(mon_pos, self.replacing_taskbar);
            let audio_render = bar.core.get_audio_render();
            let net_render = bar.core.get_network_render();
            let pill_event = bar.core.pill_get_event_state();
            let edit_state = bar.core.edit_get_state();
            let mut guides = Vec::new();
            for gi in 0..edit_state.guide_count.min(BS_MAX_SNAP_GUIDES) {
                if let Some(g) = bar.core.edit_get_guide(gi) {
                    guides.push(g);
                }
            }
            let mut overrides = Vec::new();
            for sid in [
                BS_SHARD_SEARCH,
                BS_SHARD_APPS,
                BS_SHARD_PILL,
                BS_SHARD_TELEMETRY,
                BS_SHARD_TRAY,
                BS_SHARD_AI,
            ] {
                if let Some(ov) = bar.core.edit_get_shard_override(sid) {
                    overrides.push(ov);
                }
            }

            let fctx = FrameContext {
                apps: &self.apps,
                media: &media_snap,
                telemetry_raw: &self.telemetry.latest,
                perf_history: &self.telemetry.history,
                top_apps: &self.top_apps,
                perf_popover_open: self.perf_popover_open && idx == 0,
                perf_tab: self.perf_tab,
                tray_entries: self.tray_mgr.entries(),
                tray_popover_open: self.tray_popover_bar_idx == Some(idx),
                tray_customize_mode: self.tray_customize_mode,
                tray_customize_scroll: self.tray_customize_scroll,
                ai_data: &ai_snap,
                cfg,
                bar_position: mon_pos,
                surf_size_dip: (bar.surface_w_dip, bar.surface_h_dip),
                audio: self.audio.snapshot(),
                audio_render,
                net_render,
                pill_event,
                active_alert: self.active_alert.as_ref(),
                alert_copied_flash: copied_flash,
                ai_popover_open: self.ai_popover_open && idx == 0,
                home_tab: self.home_tab,
                stash_items: &self.stash_items,
                local_date,
                edit_state,
                edit_guides: &guides,
                shard_overrides: &overrides,
                profile_names: &profile_names,
                active_profile: &active_profile,
                hover_dip: bar.hover_dip,
                time_secs,
            };
            if let Ok(hm) = render_frame(&self.gfx, &mut bar.surface, &bar.core, &fctx) {
                bar.hit_map = hm;
            }
            bar.update_click_through_region(self.edit_mode_active);
        }
    }

    fn render_all_bars(&mut self) {
        for idx in 0..self.bars.len() {
            self.render_bar_index(idx);
        }
    }

    fn push_pill_alert(&mut self, alert: PillAlert) {
        let kind = match alert.kind {
            PillAlertKind::AgentNotice => BS_PILL_EVENT_AGENT_NOTICE,
            PillAlertKind::ScreenshotFlyIn => BS_PILL_EVENT_SCREENSHOT_FLYIN,
            PillAlertKind::AudioToast => BS_PILL_EVENT_AUDIO_TOAST,
        };
        let (r, g, b) = alert.accent_rgb();
        let ttl = alert.ttl_secs.clamp(2.0, 30.0);
        self.active_alert = Some(alert);
        self.alert_copied_until = None;
        self.ai_popover_open = false;
        self.master_core.pill_push_event(kind, ttl, r, g, b);
        for bar in &mut self.bars {
            bar.core.pill_push_event(kind, ttl, r, g, b);
            for _ in 0..10 {
                bar.core.tick(1.0 / 60.0);
            }
        }
        self.render_all_bars();
        self.sync_anim_timer();
    }

    fn close_context_menu(&mut self) {
        if let Some(ref mut menu) = self.context_menu {
            if menu.is_open() {
                menu.close();
            }
        }
    }

    fn any_bar_popover_open(&self) -> bool {
        self.perf_popover_open
            || self.ai_popover_open
            || self.tray_popover_bar_idx.is_some()
            || self.bars.iter().any(|b| b.core.get_pill().is_open != 0)
    }

    fn bring_bar_to_top(&self, bar_idx: usize) {
        if let Some(bar) = self.bars.get(bar_idx) {
            if bar.is_hidden {
                return;
            }
            unsafe {
                let _ = SetWindowPos(
                    bar.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
    }

    fn sync_popover_outside_timer(&mut self) {
        let want = self.any_bar_popover_open()
            && !self.cfg_store.cli.expand_pill
            && !self.cfg_store.cli.open_perf_popover
            && !self.cfg_store.cli.open_tray_popover
            && !self.cfg_store.cli.open_ai_popover;
        if want && !self.popover_outside_timer_active {
            unsafe {
                let l_down = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;
                let r_down = (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0;
                let e_down = (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0;
                self.prev_outside_mouse_down = l_down || r_down;
                self.prev_outside_esc_down = e_down;
                SetTimer(
                    self.controller_hwnd,
                    TIMER_POPOVER_OUTSIDE_ID,
                    POPOVER_OUTSIDE_INTERVAL_MS,
                    None,
                );
            }
            self.popover_outside_timer_active = true;
        } else if !want && self.popover_outside_timer_active {
            unsafe {
                let _ = KillTimer(self.controller_hwnd, TIMER_POPOVER_OUTSIDE_ID);
            }
            self.popover_outside_timer_active = false;
            self.prev_outside_mouse_down = false;
            self.prev_outside_esc_down = false;
        }
    }

    fn close_all_bar_popovers(&mut self) {
        let mut changed = false;
        if self.perf_popover_open {
            self.perf_popover_open = false;
            changed = true;
        }
        if self.ai_popover_open {
            self.ai_popover_open = false;
            changed = true;
        }
        if self.tray_popover_bar_idx.is_some() {
            self.tray_popover_bar_idx = None;
            self.tray_customize_mode = false;
            self.tray_customize_scroll = 0;
            changed = true;
        }
        for bar in &mut self.bars {
            if bar.core.get_pill().is_open != 0 {
                bar.core.toggle_pill();
                changed = true;
            }
        }
        if changed {
            self.render_all_bars();
            self.sync_anim_timer();
        }
    }

    fn point_inside_any_bar_or_overlay(&self, pt: POINT) -> bool {
        // Check open auxiliary overlays (Studio, Launcher, Context Menu, Preview Strip)
        for ov_hwnd in [
            self.context_menu.as_ref().filter(|m| m.is_open()).and_then(|m| m.hwnd()),
            self.preview_popup.as_ref().filter(|p| p.is_open()).and_then(|p| p.hwnd()),
            self.launcher.as_ref().filter(|l| l.is_open()).and_then(|l| l.hwnd()),
            self.studio.as_ref().filter(|s| s.is_open()).and_then(|s| s.hwnd()),
        ]
        .into_iter()
        .flatten()
        {
            let mut wr = RECT::default();
            if unsafe { GetWindowRect(ov_hwnd, &mut wr) }.is_ok()
                && pt.x >= wr.left
                && pt.x <= wr.right
                && pt.y >= wr.top
                && pt.y <= wr.bottom
            {
                return true;
            }
        }

        // Check every bar's visible shards and open popover rects
        for bar in &self.bars {
            if bar.is_hidden {
                continue;
            }
            let mut wr = RECT::default();
            if unsafe { GetWindowRect(bar.hwnd, &mut wr) }.is_err() {
                continue;
            }
            if pt.x < wr.left || pt.x > wr.right || pt.y < wr.top || pt.y > wr.bottom {
                continue;
            }
            let scale = bar.dpi_scale();
            let lx = (pt.x - wr.left) as f32 / scale;
            let ly = (pt.y - wr.top) as f32 / scale;
            let hm = &bar.hit_map;
            if hm.home_panel_rect.map(|r| rect_contains(r, lx, ly)).unwrap_or(false)
                || hm.tray_popover_rect.map(|r| rect_contains(r, lx, ly)).unwrap_or(false)
                || hm.perf_popover_rect.map(|r| rect_contains(r, lx, ly)).unwrap_or(false)
                || hm.ai_popover_rect.map(|r| rect_contains(r, lx, ly)).unwrap_or(false)
                || hm.alert_banner_rect.map(|r| rect_contains(r, lx, ly)).unwrap_or(false)
                || hm.shard_rects.iter().any(|(_, r)| rect_contains(*r, lx, ly))
            {
                return true;
            }
        }
        false
    }

    fn on_popover_outside_tick(&mut self) {
        if !self.any_bar_popover_open() {
            self.sync_popover_outside_timer();
            return;
        }
        let (l_down, r_down, esc_down) = unsafe {
            (
                (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0,
                (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0,
                (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0,
            )
        };
        let mouse_down = l_down || r_down;
        let mouse_pressed = mouse_down && !self.prev_outside_mouse_down;
        let esc_pressed = esc_down && !self.prev_outside_esc_down;
        self.prev_outside_mouse_down = mouse_down;
        self.prev_outside_esc_down = esc_down;

        let modal_open = self.launcher.as_ref().map(|l| l.is_open()).unwrap_or(false)
            || self.studio.as_ref().map(|s| s.is_open()).unwrap_or(false);
        if esc_pressed && !modal_open {
            self.close_all_bar_popovers();
            return;
        }

        if mouse_pressed {
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt) }.is_ok()
                && !self.point_inside_any_bar_or_overlay(pt)
            {
                self.close_all_bar_popovers();
            }
        }
    }

    fn toggle_launcher_from_bar(&mut self, bar_idx: usize) {
        if let Some(ref mut l) = self.launcher {
            if l.is_open_target() {
                l.close(&self.master_core);
                let _ = l.sync_and_render(&self.gfx, &self.master_core, &mut self.search_index);
                self.last_tick = Instant::now();
                self.sync_anim_timer();
                return;
            }
            // If clicking the Search shard JUST dismissed Search via WM_ACTIVATE(WA_INACTIVE)
            // milliseconds ago, do NOT immediately re-open it!
            if l.was_just_closed(Duration::from_millis(400)) || l.is_open() {
                self.last_tick = Instant::now();
                self.sync_anim_timer();
                return;
            }
        }
        self.open_launcher_ui(Some(bar_idx), None, None);
    }

    fn toggle_ai_popover(&mut self) {
        self.close_context_menu();
        self.close_preview_popup();
        self.ai_popover_open = !self.ai_popover_open;
        if self.ai_popover_open {
            self.perf_popover_open = false;
            self.tray_popover_bar_idx = None;
            // Close expanded Home Panel if open so popovers don't overlap
            for bar in &mut self.bars {
                if bar.core.get_pill().is_open != 0 {
                    bar.core.toggle_pill();
                }
            }
            self.bring_bar_to_top(0);
        }
        self.render_all_bars();
        self.sync_anim_timer();
    }

    fn toggle_perf_popover(&mut self, tab: PerfTab) {
        self.close_context_menu();
        self.close_preview_popup();
        if self.perf_popover_open && self.perf_tab == tab {
            self.perf_popover_open = false;
        } else {
            self.perf_tab = tab;
            self.perf_popover_open = true;
            self.ai_popover_open = false;
            self.tray_popover_bar_idx = None;
            // Close expanded Home Panel so popovers never overlap
            for bar in &mut self.bars {
                if bar.core.get_pill().is_open != 0 {
                    bar.core.toggle_pill();
                }
            }
            self.top_apps = self
                .telemetry
                .sample_top_resource_apps(self.perf_tab == PerfTab::Cpu, 3);
            self.bring_bar_to_top(0);
        }
        self.render_all_bars();
        self.sync_anim_timer();
    }

    fn toggle_tray_popover(&mut self, bar_idx: usize) {
        self.close_context_menu();
        self.close_preview_popup();
        if self.tray_popover_bar_idx == Some(bar_idx) {
            self.tray_popover_bar_idx = None;
            self.tray_customize_mode = false;
            self.tray_customize_scroll = 0;
        } else {
            self.tray_popover_bar_idx = Some(bar_idx);
            self.tray_customize_mode = false;
            self.tray_customize_scroll = 0;
            self.perf_popover_open = false;
            self.ai_popover_open = false;
            for bar in &mut self.bars {
                if bar.core.get_pill().is_open != 0 {
                    bar.core.toggle_pill();
                }
            }
            self.tray_mgr.poll_and_prune(false);
            self.sync_tray_to_bars();
            self.bring_bar_to_top(bar_idx);
        }
        self.render_all_bars();
        self.sync_anim_timer();
    }

    fn close_preview_popup(&mut self) {
        self.hover_dock_target = None;
        self.preview_leave_since = None;
        if let Some(ref mut prev) = self.preview_popup {
            prev.close();
        }
        self.sync_preview_timer();
    }

    fn sync_preview_timer(&mut self) {
        let want = self.hover_dock_target.is_some()
            || self.preview_leave_since.is_some()
            || self
                .preview_popup
                .as_ref()
                .map(|p| p.is_open())
                .unwrap_or(false);
        if want && !self.preview_timer_active {
            unsafe {
                SetTimer(
                    self.controller_hwnd,
                    TIMER_PREVIEW_ID,
                    PREVIEW_INTERVAL_MS,
                    None,
                );
            }
            self.preview_timer_active = true;
        } else if !want && self.preview_timer_active {
            unsafe {
                let _ = KillTimer(self.controller_hwnd, TIMER_PREVIEW_ID);
            }
            self.preview_timer_active = false;
        }
    }

    fn dock_icon_anchor_px(&self, bar_idx: usize, app_id: u32) -> Option<(i32, i32)> {
        let bar = self.bars.get(bar_idx)?;
        let mut wr = RECT::default();
        unsafe {
            if GetWindowRect(bar.hwnd, &mut wr).is_err() {
                return None;
            }
        }
        let scale = bar.dpi_scale();
        let apps_r = bar
            .hit_map
            .shard_rects
            .iter()
            .find(|(sid, _)| *sid == BS_SHARD_APPS)
            .map(|(_, r)| *r)
            .unwrap_or_else(|| bar.core.get_shard(BS_SHARD_APPS).rect);
        let item_r = bar
            .hit_map
            .dock_app_hits
            .iter()
            .find(|(_, id)| *id == app_id)
            .map(|(r, _)| *r)?;
        match bar.bar_pos {
            BarPosition::Bottom => {
                let cx = wr.left + ((item_r.x + item_r.w * 0.5) * scale).round() as i32;
                let edge = wr.top + (apps_r.y * scale).round() as i32;
                Some((cx, edge))
            }
            BarPosition::Top => {
                let cx = wr.left + ((item_r.x + item_r.w * 0.5) * scale).round() as i32;
                let edge = wr.top + ((apps_r.y + apps_r.h) * scale).round() as i32;
                Some((cx, edge))
            }
            BarPosition::Left => {
                let cy = wr.top + ((item_r.y + item_r.h * 0.5) * scale).round() as i32;
                let edge = wr.left + ((apps_r.x + apps_r.w) * scale).round() as i32;
                Some((cy, edge))
            }
            BarPosition::Right => {
                let cy = wr.top + ((item_r.y + item_r.h * 0.5) * scale).round() as i32;
                let edge = wr.left + (apps_r.x * scale).round() as i32;
                Some((cy, edge))
            }
        }
    }

    fn open_preview_for_app(&mut self, bar_idx: usize, app: AppEntry) {
        if !app.is_running || app.windows.is_empty() {
            return;
        }
        if self.edit_mode_active
            || self.context_menu.as_ref().map(|m| m.is_open()).unwrap_or(false)
            || self.launcher.as_ref().map(|l| l.is_open()).unwrap_or(false)
        {
            return;
        }
        let Some((anchor_primary, anchor_edge)) = self.dock_icon_anchor_px(bar_idx, app.id) else {
            return;
        };
        let Some((mon, bar_pos)) = self
            .bars
            .get(bar_idx)
            .map(|b| (b.monitor.clone(), b.bar_pos))
        else {
            return;
        };
        if self.preview_popup.is_none() {
            if let Ok(p) =
                WindowPreviewPopup::new(&self.gfx, self.controller_hwnd, WM_APP_OVERLAY_EVENT)
            {
                self.preview_popup = Some(p);
            }
        }
        if let Some(ref mut prev) = self.preview_popup {
            prev.show_for_app(
                &self.gfx,
                &self.master_core,
                &self.cfg_store.config,
                &mon,
                bar_pos,
                bar_idx,
                anchor_primary,
                anchor_edge,
                app,
            );
        }
        self.preview_leave_since = None;
        self.sync_preview_timer();
    }

    fn on_preview_tick(&mut self) {
        if self.cfg_store.cli.open_preview {
            return;
        }
        if self.edit_mode_active
            || self.context_menu.as_ref().map(|m| m.is_open()).unwrap_or(false)
            || self.launcher.as_ref().map(|l| l.is_open()).unwrap_or(false)
        {
            self.close_preview_popup();
            return;
        }

        let prev_open = self
            .preview_popup
            .as_ref()
            .map(|p| p.is_open())
            .unwrap_or(false);
        let prev_inside = self
            .preview_popup
            .as_ref()
            .map(|p| p.is_mouse_inside())
            .unwrap_or(false);

        if let Some((bar_idx, app_id, since)) = self.hover_dock_target {
            let delay_ms = if prev_open { 40 } else { 220 };
            if since.elapsed().as_millis() >= delay_ms {
                let already_showing = self
                    .preview_popup
                    .as_ref()
                    .and_then(|p| p.current_app_id())
                    == Some(app_id);
                if !already_showing {
                    if let Some(app) = self.apps.iter().find(|a| a.id == app_id).cloned() {
                        if app.is_running && !app.windows.is_empty() {
                            self.open_preview_for_app(bar_idx, app);
                        }
                    }
                }
            }
            self.preview_leave_since = None;
        } else if prev_open && !prev_inside {
            let leave_at = *self.preview_leave_since.get_or_insert_with(Instant::now);
            if leave_at.elapsed().as_millis() >= 220 {
                self.close_preview_popup();
            }
        } else if prev_inside {
            self.preview_leave_since = None;
        }

        self.sync_preview_timer();
    }

    fn sync_tray_to_bars(&mut self) {
        let tray_w = self.tray_mgr.desired_pill_width_dip();
        self.master_core
            .set_tray_state(self.cfg_store.config.show_tray_shard, tray_w);
        for bar in &mut self.bars {
            let mask = self
                .cfg_store
                .config
                .effective_shards_for_monitor(bar.monitor.index);
            bar.core.set_tray_state(mask.tray, tray_w);
        }
    }

    fn on_win_key_search(&mut self) {
        if self.launcher.as_ref().map(|l| l.is_open()).unwrap_or(false) {
            if let Some(ref mut l) = self.launcher {
                l.close(&self.master_core);
            }
            self.win_key_peek_active = false;
            self.push_effective_visibility();
            self.last_tick = Instant::now();
            self.sync_anim_timer();
            return;
        }

        // Deliberate solo Win tap: even inside a fullscreen game (e.g. PoE 2) or Auto-Hide Edge Peek,
        // bring BloodShard's floating glass bar + Search Anything smoothly into view right over the screen!
        self.win_key_peek_active = true;
        self.push_effective_visibility();
        for bar in &mut self.bars {
            for _ in 0..8 {
                bar.core.tick(1.0 / 60.0);
            }
        }
        self.render_all_bars();
        self.open_launcher_ui(None, None, None);
    }

    fn sync_edge_timer(&mut self) {
        let want = self.cfg_store.config.auto_hide_bar;
        if want && !self.edge_timer_active {
            unsafe {
                SetTimer(self.controller_hwnd, TIMER_EDGE_ID, EDGE_INTERVAL_MS, None);
            }
            self.edge_timer_active = true;
        } else if !want && self.edge_timer_active {
            unsafe {
                let _ = KillTimer(self.controller_hwnd, TIMER_EDGE_ID);
            }
            self.edge_timer_active = false;
            if !self.bar_edge_revealed {
                self.bar_edge_revealed = true;
                self.push_effective_visibility();
            }
        }
    }

    fn push_effective_visibility(&mut self) {
        let launcher_open = self
            .launcher
            .as_ref()
            .map(|l| l.is_open())
            .unwrap_or(false);
        let peek_override = self.win_key_peek_active || launcher_open;
        let any_overlay = self
            .context_menu
            .as_ref()
            .map(|m| m.is_open())
            .unwrap_or(false)
            || self
                .preview_popup
                .as_ref()
                .map(|p| p.is_open())
                .unwrap_or(false)
            || launcher_open
            || self.studio.as_ref().map(|s| s.is_open()).unwrap_or(false);
        let gs = self.last_game_focus;
        let auto_hide_game = self.cfg_store.config.auto_hide_in_fullscreen_game;
        let only_game_mon = self.cfg_store.config.hide_only_game_monitor;
        let edge_hidden = self.cfg_store.config.auto_hide_bar && !self.bar_edge_revealed;
        let mut any_bar_hidden = false;

        for bar in &mut self.bars {
            let game_hides_bar = should_hide_bar_for_game(
                bar.monitor.rc_monitor,
                bar.monitor.is_primary,
                &gs,
                auto_hide_game,
                only_game_mon,
            );
            let bar_hidden = !peek_override && (game_hides_bar || edge_hidden);
            let was_hidden = bar.is_hidden;
            bar.is_hidden = bar_hidden;
            if bar_hidden {
                any_bar_hidden = true;
            }
            bar.core
                .set_screen_metrics(&make_metrics(&bar.monitor, bar_hidden));
            bar.core
                .set_game_state(gs.is_game_focused && !peek_override, bar_hidden);
            if was_hidden && !bar_hidden && !any_overlay {
                unsafe {
                    let _ = SetWindowPos(
                        bar.hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
        }
        self.master_core
            .set_game_state(gs.is_game_focused && !peek_override, any_bar_hidden);
        self.sync_anim_timer();
    }

    fn on_edge_tick(&mut self) {
        if !self.cfg_store.config.auto_hide_bar {
            return;
        }
        let gs = self.last_game_focus;
        let auto_hide_game = self.cfg_store.config.auto_hide_in_fullscreen_game;
        let only_game_mon = self.cfg_store.config.hide_only_game_monitor;
        if self.in_fullscreen_game && !only_game_mon {
            return;
        }
        let any_overlay_open = self.edit_mode_active
            || self.perf_popover_open
            || self.ai_popover_open
            || self.active_alert.is_some()
            || self.bars.iter().any(|b| b.core.get_pill().is_open != 0)
            || self
                .launcher
                .as_ref()
                .map(|l| l.is_open())
                .unwrap_or(false);

        let mut pt = POINT::default();
        let got_pt = unsafe { GetCursorPos(&mut pt).is_ok() };

        let mut at_trigger = false;
        let mut near_bar = any_overlay_open;
        if got_pt {
            for bar in &self.bars {
                if should_hide_bar_for_game(
                    bar.monitor.rc_monitor,
                    bar.monitor.is_primary,
                    &gs,
                    auto_hide_game,
                    only_game_mon,
                ) {
                    continue;
                }
                let r = bar.monitor.rc_monitor;
                if pt.x >= r.left && pt.x <= r.right && pt.y >= r.top && pt.y <= r.bottom {
                    match bar.bar_pos {
                        BarPosition::Bottom => {
                            if pt.y >= r.bottom - 6 { at_trigger = true; }
                            if pt.y >= r.bottom - 110 { near_bar = true; }
                        }
                        BarPosition::Top => {
                            if pt.y <= r.top + 6 { at_trigger = true; }
                            if pt.y <= r.top + 110 { near_bar = true; }
                        }
                        BarPosition::Left => {
                            if pt.x <= r.left + 8 { at_trigger = true; }
                            if pt.x <= r.left + 110 { near_bar = true; }
                        }
                        BarPosition::Right => {
                            if pt.x >= r.right - 8 { at_trigger = true; }
                            if pt.x >= r.right - 110 { near_bar = true; }
                        }
                    }
                }
            }
        }

        if at_trigger || near_bar {
            self.edge_leave_since = None;
            if !self.bar_edge_revealed && (at_trigger || any_overlay_open) {
                self.bar_edge_revealed = true;
                self.push_effective_visibility();
            }
        } else if self.bar_edge_revealed {
            let since = *self.edge_leave_since.get_or_insert_with(Instant::now);
            if since.elapsed().as_millis() >= 450 {
                self.bar_edge_revealed = false;
                self.edge_leave_since = None;
                self.push_effective_visibility();
            }
        }
    }

    fn set_edit_mode(&mut self, active: bool) {
        self.edit_mode_active = active;
        if active {
            self.ai_popover_open = false;
            self.perf_popover_open = false;
            self.tray_popover_bar_idx = None;
        }
        self.master_core.edit_set_active(active);
        for bar in &mut self.bars {
            bar.core.edit_set_active(active);
            bar.core.tick(0.016);
            bar.last_region_sig.clear();
            unsafe {
                let mut ex = GetWindowLongPtrW(bar.hwnd, GWL_EXSTYLE) as u32;
                if active {
                    ex &= !WS_EX_NOACTIVATE.0;
                } else {
                    ex |= WS_EX_NOACTIVATE.0;
                }
                SetWindowLongPtrW(bar.hwnd, GWL_EXSTYLE, ex as isize);
                let _ = SetWindowPos(
                    bar.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE,
                );
            }
        }
        if active {
            if let Some(bar) = self.bars.first() {
                unsafe {
                    let _ = SetForegroundWindow(bar.hwnd);
                    let _ = SetFocus(bar.hwnd);
                }
            }
        }
        self.render_all_bars();
        self.sync_anim_timer();
    }

    fn save_edit_layout_to_profile(&mut self) {
        if let Some(bar) = self.bars.first() {
            let overrides = collect_overrides_from_core(&bar.core);
            self.profile_store
                .update_active(self.cfg_store.config.clone(), overrides);
            let _ = self.profile_store.save();
        }
    }

    fn switch_profile_by_name(&mut self, name: &str) {
        if let Some(prof) = self.profile_store.switch_profile(name).cloned() {
            let _ = self.profile_store.save();
            for bar in &mut self.bars {
                apply_profile_overrides_to_core(&bar.core, &prof.shard_layouts);
            }
            self.apply_config_live(prof.config, true);
            if let Some(ref mut studio) = self.studio {
                let names = self.profile_store.profile_names();
                studio.sync_profiles(self.profile_store.active_profile(), &names);
            }
        }
    }

    fn apply_config_live(&mut self, new_cfg: HostConfig, save_immediately: bool) {
        let old_mode = self.cfg_store.config.monitor_mode;
        let old_target = self.cfg_store.config.target_monitor;
        let old_pos = self.cfg_store.config.position;
        let old_mon_pos = self.cfg_store.config.monitor_positions.clone();
        let old_hk = self.registered_hotkey;
        let old_replace_tb = self.cfg_store.config.replace_taskbar;
        let old_full_height = self.cfg_store.config.full_height_windows;
        let old_idx = (
            self.cfg_store.config.index_games,
            self.cfg_store.config.index_apps,
            self.cfg_store.config.index_windows,
            self.cfg_store.config.index_commands,
        );

        self.cfg_store.config = new_cfg;
        set_custom_stash_dir(&self.cfg_store.config.stash_dir);
        self.gfx.set_font_family(&self.cfg_store.config.ui_font_family);
        let reduced = query_os_reduced_motion();
        let bs_cfg = self.cfg_store.config.to_bs_config_v3(reduced);

        // Live Taskbar Replacement & Full-Height Maximized Windows toggle from Studio!
        if self.cfg_store.config.replace_taskbar != old_replace_tb {
            if self.cfg_store.config.replace_taskbar {
                let guard = TaskbarGuard::activate_with_options(
                    self.cfg_store.config.full_height_windows,
                );
                self.replacing_taskbar = guard.is_active();
                self.taskbar_guard = Some(guard);
            } else {
                if let Some(ref mut guard) = self.taskbar_guard {
                    guard.restore();
                }
                self.taskbar_guard = None;
                self.replacing_taskbar = false;
            }
            if let Some(ref mut studio) = self.studio {
                let wd = self
                    .taskbar_guard
                    .as_ref()
                    .map(|g| g.watchdog_active())
                    .unwrap_or(false);
                studio.set_taskbar_status(self.replacing_taskbar, wd);
            }
            let repl = self.replacing_taskbar;
            for bar in &mut self.bars {
                let mon_pos = self
                    .cfg_store
                    .config
                    .effective_position_for_monitor(bar.monitor.index);
                bar.ensure_surface_matches_bounds(mon_pos, repl);
                let scale = bar.dpi_scale();
                let w_px = (bar.surface_w_dip * scale).round() as i32;
                let h_px = (bar.surface_h_dip * scale).round() as i32;
                position_bar_window(bar.hwnd, &bar.monitor, w_px, h_px, mon_pos, repl);
                bar.last_region_sig.clear();
            }
        } else if self.cfg_store.config.full_height_windows != old_full_height {
            if let Some(ref mut guard) = self.taskbar_guard {
                guard.set_full_height_windows(self.cfg_store.config.full_height_windows);
            }
        }

        self.master_core.set_config_v3(&bs_cfg);
        let tray_w = self.tray_mgr.desired_pill_width_dip();
        self.master_core
            .set_tray_state(self.cfg_store.config.show_tray_shard, tray_w);
        for bar in &mut self.bars {
            let mon_bs = self
                .cfg_store
                .config
                .to_bs_config_v3_for_monitor(reduced, bar.monitor.index);
            bar.core.set_config_v3(&mon_bs);
            let mask = self
                .cfg_store
                .config
                .effective_shards_for_monitor(bar.monitor.index);
            bar.core.set_tray_state(mask.tray, tray_w);
        }

        self.win_key.set_enabled(
            self.cfg_store.config.replace_win_key && !self.cfg_store.cli.no_hotkey,
        );

        self.ai_monitor.update_settings(
            self.cfg_store.config.ai_limits_source.clone(),
            self.cfg_store.config.ai_limits_label.clone(),
            self.cfg_store.config.ai_poll_interval_secs,
        );

        if self.cfg_store.config.launcher_hotkey != old_hk {
            register_search_hotkey(self.controller_hwnd, self.cfg_store.config.launcher_hotkey);
            self.registered_hotkey = self.cfg_store.config.launcher_hotkey;
        }
        sync_prtsc_hotkey(
            self.controller_hwnd,
            self.cfg_store.config.single_monitor_prtsc,
            &mut self.prtsc_registered,
        );

        if self.cfg_store.config.monitor_mode != old_mode
            || self.cfg_store.config.target_monitor != old_target
        {
            self.rebuild_bars();
        } else if self.cfg_store.config.position != old_pos
            || self.cfg_store.config.monitor_positions != old_mon_pos
        {
            let repl = self.replacing_taskbar;
            for bar in &mut self.bars {
                let mon_pos = self
                    .cfg_store
                    .config
                    .effective_position_for_monitor(bar.monitor.index);
                bar.ensure_surface_matches_bounds(mon_pos, repl);
                let scale = bar.dpi_scale();
                let w_px = (bar.surface_w_dip * scale).round() as i32;
                let h_px = (bar.surface_h_dip * scale).round() as i32;
                position_bar_window(bar.hwnd, &bar.monitor, w_px, h_px, mon_pos, repl);
                bar.last_region_sig.clear();
            }
        }

        let new_idx = (
            self.cfg_store.config.index_games,
            self.cfg_store.config.index_apps,
            self.cfg_store.config.index_windows,
            self.cfg_store.config.index_commands,
        );
        if new_idx != old_idx {
            self.spawn_bg_index_refresh();
        }

        if save_immediately {
            self.cfg_store.save();
            self.config_dirty_since = None;
        } else {
            self.config_dirty_since = Some(Instant::now());
        }

        self.master_core.tick(0.008);
        for bar in &mut self.bars {
            bar.core.tick(0.008);
        }
        self.render_all_bars();
        if let Some(ref mut studio) = self.studio {
            if studio.is_open() {
                studio.sync_config(&self.cfg_store.config, &self.monitors);
                let _ = studio.render(&self.gfx, &self.master_core);
            }
        }
        if let Some(ref mut launcher) = self.launcher {
            launcher.set_appearance(
                &self.cfg_store.config.user_greeting_name,
                self.cfg_store.config.backdrop_blur,
            );
            if launcher.is_open() {
                let _ =
                    launcher.sync_and_render(&self.gfx, &self.master_core, &mut self.search_index);
            }
        }
        if self.cfg_store.config.auto_hide_bar {
            self.edge_leave_since = None;
        }
        self.push_effective_visibility();
        self.sync_edge_timer();
        self.sync_anim_timer();
    }

    fn rebuild_bars(&mut self) {
        let state_ptr = (self as *mut AppState) as isize;
        unsafe {
            for bar in self.bars.drain(..) {
                SetWindowLongPtrW(bar.hwnd, GWL_USERDATA, 0);
                let _ = DestroyWindow(bar.hwnd);
            }
        }

        self.monitors = enumerate_monitors();
        let target_mons = select_target_monitors(&self.monitors, &self.cfg_store.config);
        let hinstance = match unsafe { GetModuleHandleW(None) } {
            Ok(h) => h,
            Err(_) => return,
        };
        let reduced = query_os_reduced_motion();
        let wp_col = self.wallpaper.current_color();
        let media_snap = self.media.snapshot();
        let ai_snap = self.ai_monitor.snapshot();
        let active_overrides = self
            .profile_store
            .active()
            .map(|p| p.shard_layouts.clone())
            .unwrap_or_default();

        let tray_w = self.tray_mgr.desired_pill_width_dip();
        for mon in target_mons {
            if let Ok(bar) = create_bar_instance(
                hinstance.into(),
                &self.gfx,
                &self.master_core,
                mon,
                &self.cfg_store.config,
                tray_w,
                &active_overrides,
                reduced,
                self.replacing_taskbar,
                wp_col,
                &self.apps,
                &self.telemetry.latest,
                &media_snap,
                &ai_snap,
                false,
            ) {
                unsafe {
                    SetWindowLongPtrW(bar.hwnd, GWL_USERDATA, state_ptr);
                    let _ = ShowWindow(bar.hwnd, SW_SHOWNOACTIVATE);
                }
                self.bars.push(bar);
            }
        }
        self.render_all_bars();
    }

    fn spawn_bg_index_refresh(&mut self) {
        let idx_games = self.cfg_store.config.index_games;
        let idx_apps = self.cfg_store.config.index_apps;
        let (tx, rx) = mpsc::channel();
        self.bg_index_rx = Some(rx);
        std::thread::spawn(move || {
            let items = build_static_items_bg(idx_games, idx_apps);
            let _ = tx.send(items);
        });
    }

    fn poll_bg_index_result(&mut self) {
        if let Some(ref rx) = self.bg_index_rx {
            if let Ok(items) = rx.try_recv() {
                self.search_index
                    .apply_bg_static_items(items, self.cfg_store.config.index_commands);
                self.search_index
                    .refresh_windows(&self.apps, self.cfg_store.config.index_windows);
                self.search_index.sync_to_core(&self.master_core);
                self.bg_index_rx = None;
                if let Some(ref mut l) = self.launcher {
                    if l.is_open() {
                        let _ = l.sync_and_render(
                            &self.gfx,
                            &self.master_core,
                            &mut self.search_index,
                        );
                    }
                }
            }
        }
    }

    /// Opens the Search Anything launcher anchored directly above the exact clicked bar's Search pill
    /// (or cursor monitor on hotkey) with ZERO blocking disk scan and true frame-0 -> 120fps morph!
    fn open_launcher_ui(
        &mut self,
        clicked_bar_idx: Option<usize>,
        initial_query: Option<&str>,
        cli_morph_frames: Option<u32>,
    ) {
        self.close_context_menu();
        self.close_preview_popup();
        // Consume any ready background index result first (non-blocking)
        self.poll_bg_index_result();

        // Only block for initial static load on CLI screenshot/test runs; interactive opens stay < 2 ms!
        if !self.search_index.is_static_loaded() {
            if cli_morph_frames.is_some() || initial_query.is_some() {
                self.search_index.refresh_static(&self.cfg_store.config);
            } else if self.bg_index_rx.is_none() {
                self.spawn_bg_index_refresh();
            }
        }
        self.search_index
            .refresh_windows(&self.apps, self.cfg_store.config.index_windows);

        if self.launcher.is_none() {
            if let Ok(l) =
                LauncherWindow::new(&self.gfx, self.controller_hwnd, WM_APP_OVERLAY_EVENT)
            {
                self.launcher = Some(l);
            }
        }
        let Some(ref mut launcher) = self.launcher else {
            return;
        };

        // Pick the exact bar that was clicked, or the bar under the mouse cursor for hotkey opens!
        let chosen_bar_idx = clicked_bar_idx.or_else(|| {
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                self.bars.iter().position(|b| {
                    let r = b.monitor.rc_monitor;
                    pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom
                })
            } else {
                None
            }
        });

        let (mon, origin_rect) = if let Some(b) = chosen_bar_idx.and_then(|i| self.bars.get(i)) {
            (b.monitor.clone(), b.search_shard_screen_rect_dip())
        } else {
            let fallback_mon = active_monitor(&self.monitors).clone();
            let orig = self
                .bars
                .iter()
                .find(|b| b.monitor.device_name == fallback_mon.device_name)
                .or_else(|| self.bars.first())
                .and_then(|b| b.search_shard_screen_rect_dip());
            (fallback_mon, orig)
        };

        // Guarantee clean spring start from 0.0 (never stale half-open state)
        if self.master_core.launcher_get_state().open == 0 {
            for _ in 0..80 {
                if self.master_core.launcher_get_state().open_progress <= 0.001 {
                    break;
                }
                self.master_core.tick(0.05);
            }
        }

        launcher.set_pinned_items(self.profile_store.pinned_search());
        launcher.set_appearance(
            &self.cfg_store.config.user_greeting_name,
            self.cfg_store.config.backdrop_blur,
        );
        launcher.open(&mon, origin_rect, &self.master_core, &mut self.search_index);
        if let Some(q) = initial_query {
            launcher.set_query(q, &self.master_core);
        }

        if let Some(frames) = cli_morph_frames {
            // CLI `--open-launcher` / `--launcher-morph-frames N`: advance exact N frames @ 120fps
            for _ in 0..frames.max(1) {
                self.master_core.tick(1.0 / 120.0);
            }
        } else {
            // Frame 0 right out of the Search glass pill!
            self.master_core.tick(1.0 / 120.0);
        }

        // Draw frame 0 BEFORE revealing the HWND so there is ZERO stale pop-in!
        let _ = launcher.sync_and_render(&self.gfx, &self.master_core, &mut self.search_index);
        launcher.reveal();

        // ALWAYS reset last_tick so frame 1 gets a genuine 8ms (~120fps) step!
        self.last_tick = Instant::now();
        self.sync_anim_timer();
    }

    fn open_studio_ui(&mut self, tab: Option<u32>) {
        if self.studio.is_none() {
            if let Ok(s) = StudioWindow::new(&self.gfx, self.controller_hwnd, WM_APP_OVERLAY_EVENT)
            {
                self.studio = Some(s);
            }
        }
        let Some(ref mut studio) = self.studio else {
            return;
        };

        self.monitors = enumerate_monitors();
        let mon = active_monitor(&self.monitors).clone();
        let names = self.profile_store.profile_names();
        studio.sync_profiles(self.profile_store.active_profile(), &names);
        let wd_active = self
            .taskbar_guard
            .as_ref()
            .map(|g| g.watchdog_active())
            .unwrap_or(false);
        studio.set_taskbar_status(self.replacing_taskbar, wd_active);
        studio.open(
            &mon,
            &self.cfg_store.config,
            &self.monitors,
            &self.master_core,
        );
        if let Some(t) = tab {
            studio.set_tab(t, &self.master_core);
        }
        for _ in 0..24 {
            self.master_core.tick(1.0 / 60.0);
        }
        let _ = studio.render(&self.gfx, &self.master_core);
        self.sync_anim_timer();
    }

    fn handle_host_command(&mut self, cmd: HostCommand) {
        match cmd {
            HostCommand::OpenStudio => self.open_studio_ui(None),
            HostCommand::ThemeDark => {
                let mut cfg = self.cfg_store.config.clone();
                cfg.theme = ThemeMode::Dark;
                self.apply_config_live(cfg, true);
            }
            HostCommand::ThemeLight => {
                let mut cfg = self.cfg_store.config.clone();
                cfg.theme = ThemeMode::Light;
                self.apply_config_live(cfg, true);
            }
            HostCommand::ReloadConfig => {
                if let Ok(parsed) = crate::config::read_config_toml(self.cfg_store.path()) {
                    self.apply_config_live(parsed, false);
                }
            }
            HostCommand::OpenConfigFolder => {
                open_path_in_shell(&app_data_dir());
            }
            HostCommand::Quit => unsafe {
                let _ = DestroyWindow(self.controller_hwnd);
            },
            HostCommand::ToggleEditMode => {
                self.set_edit_mode(!self.edit_mode_active);
            }
            HostCommand::ToggleMicMute => {
                let muted = self.audio.toggle_mic_mute();
                self.sync_audio_to_cores();
                self.push_pill_alert(PillAlert {
                    kind: PillAlertKind::AudioToast,
                    title: if muted {
                        "Microphone Muted".to_string()
                    } else {
                        "Microphone Live".to_string()
                    },
                    subtitle: "Audio input state updated".to_string(),
                    status: if muted { "warn" } else { "success" }.to_string(),
                    focus_window: String::new(),
                    file_path: None,
                    ttl_secs: 3.5,
                    thumb_w: 0,
                    thumb_h: 0,
                    thumb_pbgra: Vec::new(),
                });
            }
            HostCommand::SetVolume(pct) => {
                self.audio
                    .set_master_volume((pct.min(100) as f32) / 100.0);
                self.sync_audio_to_cores();
                self.render_all_bars();
            }
            HostCommand::SwitchAudioDevice(query) => {
                if let Some(dev_name) = self.audio.switch_device_by_name(&query) {
                    self.sync_audio_to_cores();
                    self.push_pill_alert(PillAlert {
                        kind: PillAlertKind::AudioToast,
                        title: format!("Audio → {dev_name}"),
                        subtitle: "Default playback output switched".to_string(),
                        status: "info".to_string(),
                        focus_window: String::new(),
                        file_path: None,
                        ttl_secs: 4.0,
                        thumb_w: 0,
                        thumb_h: 0,
                        thumb_pbgra: Vec::new(),
                    });
                }
            }
            HostCommand::SwitchProfile(name) => {
                self.switch_profile_by_name(&name);
            }
            HostCommand::ApplyAccent(r, g, b) => {
                let mut cfg = self.cfg_store.config.clone();
                cfg.accent_r = r;
                cfg.accent_g = g;
                cfg.accent_b = b;
                cfg.use_wallpaper_accent = false;
                self.apply_config_live(cfg, true);
            }
            HostCommand::PinSearchItem {
                title,
                target,
                category,
                subtitle,
            } => {
                let id = format!("pin:{}", target.to_ascii_lowercase());
                self.profile_store.pin_search(PinnedSearchItem {
                    id,
                    title,
                    target,
                    category,
                    subtitle,
                });
                let _ = self.profile_store.save();
                if let Some(ref mut l) = self.launcher {
                    l.set_pinned_items(self.profile_store.pinned_search());
                }
            }
            HostCommand::UnpinSearchItem(target) => {
                self.profile_store.unpin_search(&target);
                let _ = self.profile_store.save();
                if let Some(ref mut l) = self.launcher {
                    l.set_pinned_items(self.profile_store.pinned_search());
                }
            }
            HostCommand::LockWorkstation => {
                let _ = std::process::Command::new("rundll32.exe")
                    .args(["user32.dll,LockWorkStation"])
                    .spawn();
            }
        }
    }

    fn process_overlay_events(&mut self) {
        // 1. Live Window Preview Strip events
        let preview_events = if let Some(ref mut prev) = self.preview_popup {
            let evs = prev.drain_events();
            if prev.is_open() {
                let _ = prev.render(&self.gfx, &self.master_core, &self.cfg_store.config);
            }
            evs
        } else {
            Vec::new()
        };
        for pev in preview_events {
            match pev {
                PreviewEvent::FocusWindow(raw_hwnd) => {
                    focus_window_hwnd(raw_hwnd);
                    self.close_preview_popup();
                }
                PreviewEvent::CloseWindow(raw_hwnd) => {
                    close_window_hwnd(raw_hwnd);
                    self.close_preview_popup();
                    self.refresh_dock_apps();
                }
                PreviewEvent::MouseLeft => {
                    if self.hover_dock_target.is_none() {
                        self.preview_leave_since = Some(Instant::now());
                        self.sync_preview_timer();
                    }
                }
            }
        }

        // 2. Skinned Frosted-Glass Context Menu actions
        let menu_actions = if let Some(ref mut menu) = self.context_menu {
            let acts = menu.drain_actions();
            if menu.is_open() {
                let _ = menu.render(&self.gfx, &self.master_core, &self.cfg_store.config);
            }
            acts
        } else {
            Vec::new()
        };
        for act in menu_actions {
            match act {
                ContextMenuAction::DockPinToggle(app) => {
                    let target = if !app.launch_target.is_empty() {
                        app.launch_target.clone()
                    } else {
                        app.exe_path.clone()
                    };
                    if app.is_pinned {
                        self.profile_store.unpin_dock(&target);
                    } else if !target.is_empty() {
                        self.profile_store.pin_dock(PinnedDockItem {
                            id: format!("dock:{}", target.to_ascii_lowercase()),
                            title: app.short_name.clone(),
                            target: target.clone(),
                            icon_path: app.exe_path.clone(),
                        });
                    }
                    let _ = self.profile_store.save();
                    self.refresh_dock_apps();
                }
                ContextMenuAction::DockMoveLeft(pidx) => {
                    if pidx > 0 {
                        self.profile_store.move_dock_pin(pidx, pidx - 1);
                        let _ = self.profile_store.save();
                        self.refresh_dock_apps();
                    }
                }
                ContextMenuAction::DockMoveRight(pidx) => {
                    if pidx + 1 < self.profile_store.pinned_dock().len() {
                        self.profile_store.move_dock_pin(pidx, pidx + 1);
                        let _ = self.profile_store.save();
                        self.refresh_dock_apps();
                    }
                }
                ContextMenuAction::DockNewInstance(app) => {
                    launch_new_instance(&app);
                }
                ContextMenuAction::DockFitClearOfBar(app) => {
                    let target_hwnd = if app.hwnd != 0 {
                        app.hwnd
                    } else {
                        app.windows.first().map(|w| w.hwnd).unwrap_or(0)
                    };
                    self.fit_hwnd_clear_of_bar(target_hwnd);
                }
                ContextMenuAction::DockCloseAll(app) => {
                    close_all_app_windows(&app);
                }
                ContextMenuAction::OpenSearch(bidx) => {
                    self.open_launcher_ui(Some(bidx), None, None);
                }
                ContextMenuAction::OpenStudio => self.open_studio_ui(None),
                ContextMenuAction::ToggleEditMode => {
                    self.set_edit_mode(!self.edit_mode_active);
                }
                ContextMenuAction::ToggleTheme => {
                    let mut cfg = self.cfg_store.config.clone();
                    cfg.theme = match cfg.theme {
                        ThemeMode::Dark => ThemeMode::Light,
                        ThemeMode::Light => ThemeMode::Dark,
                    };
                    self.apply_config_live(cfg, true);
                }
                ContextMenuAction::OpenConfig => open_path_in_shell(self.cfg_store.path()),
                ContextMenuAction::Quit => unsafe {
                    let _ = DestroyWindow(self.controller_hwnd);
                },
            }
        }

        let pending_cmd = if let Some(ref mut launcher) = self.launcher {
            launcher.sync_and_render(&self.gfx, &self.master_core, &mut self.search_index)
        } else {
            None
        };
        if let Some(cmd) = pending_cmd {
            self.handle_host_command(cmd);
        }

        let studio_events = if let Some(ref mut studio) = self.studio {
            studio.drain_events()
        } else {
            Vec::new()
        };
        for ev in studio_events {
            match ev {
                StudioEvent::ConfigChanged(new_cfg) => {
                    self.apply_config_live(new_cfg, false);
                }
                StudioEvent::ResetDefaults => {
                    self.master_core.reset_config();
                    let mut def = HostConfig::default();
                    if let Some(bs) = self.master_core.get_config_v3() {
                        def.apply_bs_config_v3(&bs);
                    }
                    self.apply_config_live(def, true);
                }
                StudioEvent::EnterEditMode => {
                    if let Some(ref mut studio) = self.studio {
                        studio.close(&self.master_core);
                    }
                    self.set_edit_mode(true);
                }
                StudioEvent::SwitchProfile(name) => {
                    self.switch_profile_by_name(&name);
                }
                StudioEvent::CreateProfile => {
                    let count = self.profile_store.profile_names().len() + 1;
                    let new_name = format!("Custom {count}");
                    let overrides = self
                        .bars
                        .first()
                        .map(|b| collect_overrides_from_core(&b.core))
                        .unwrap_or_default();
                    self.profile_store.save_current_as(
                        &new_name,
                        self.cfg_store.config.clone(),
                        overrides,
                    );
                    let _ = self.profile_store.save();
                    if let Some(ref mut studio) = self.studio {
                        let names = self.profile_store.profile_names();
                        studio.sync_profiles(self.profile_store.active_profile(), &names);
                    }
                }
                StudioEvent::DeleteProfile(name) => {
                    if self.profile_store.delete_profile(&name) {
                        let _ = self.profile_store.save();
                        if let Some(ref mut studio) = self.studio {
                            let names = self.profile_store.profile_names();
                            studio.sync_profiles(self.profile_store.active_profile(), &names);
                        }
                    }
                }
                StudioEvent::ToggleStartWithWindows(enabled) => {
                    let _ = set_start_with_windows(enabled);
                }
                StudioEvent::PickStashFolder => {
                    let owner = self
                        .studio
                        .as_ref()
                        .and_then(|s| s.hwnd())
                        .unwrap_or(self.controller_hwnd);
                    let cur_dir = stash_dir();
                    if let Some(chosen) = pick_folder_dialog(owner, Some(&cur_dir)) {
                        let mut cfg = self.cfg_store.config.clone();
                        cfg.stash_dir = chosen.to_string_lossy().into_owned();
                        self.apply_config_live(cfg, true);
                        self.stash_items = list_recent_stash(8);
                    }
                }
                StudioEvent::OpenStashFolder => {
                    open_stash_folder();
                }
                StudioEvent::Closed => {
                    if let Some(ref mut studio) = self.studio {
                        studio.close(&self.master_core);
                    }
                    if self.config_dirty_since.is_some() {
                        self.cfg_store.save();
                        self.config_dirty_since = None;
                    }
                }
            }
        }
        if let Some(ref mut studio) = self.studio {
            if studio.is_open() {
                let _ = studio.render(&self.gfx, &self.master_core);
            }
        }
        self.sync_anim_timer();
    }

    fn handle_home_button_action(&mut self, action: HomeHitAction) {
        match action {
            HomeHitAction::SelectTab(tab) => {
                self.home_tab = tab;
                if tab == HomePanelTab::Stash {
                    self.stash_items = list_recent_stash(8);
                }
                self.render_all_bars();
            }
            HomeHitAction::CopyStashItem(path) => {
                let _ = copy_stash_file_to_clipboard(&path);
            }
            HomeHitAction::OpenStashItem(path) => {
                let _ = open_stash_file(&path);
            }
            HomeHitAction::ClearStash => {
                clear_stash_files();
                self.stash_items.clear();
                self.render_all_bars();
            }
            HomeHitAction::OpenStashFolder => {
                open_stash_folder();
            }
            HomeHitAction::MediaPrev => self.media.previous(),
            HomeHitAction::MediaPlayPause => self.media.toggle_play_pause(),
            HomeHitAction::MediaNext => self.media.next(),
            HomeHitAction::ToggleTheme => {
                let mut cfg = self.cfg_store.config.clone();
                cfg.theme = match cfg.theme {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::Dark,
                };
                self.apply_config_live(cfg, true);
            }
            HomeHitAction::OpenStudio => self.open_studio_ui(None),
            HomeHitAction::ToggleEditMode => {
                for bar in &mut self.bars {
                    if bar.core.get_pill().is_open != 0 {
                        bar.core.toggle_pill();
                    }
                }
                self.set_edit_mode(!self.edit_mode_active);
            }
            HomeHitAction::FitActiveWindowClear => {
                // Close pill panel cleanly and bump the active/most recent desktop window clear of BloodShard's bar!
                for bar in &mut self.bars {
                    if bar.core.get_pill().is_open != 0 {
                        bar.core.toggle_pill();
                    }
                }
                let target_hwnd = self
                    .apps
                    .iter()
                    .find(|a| a.is_active && a.hwnd != 0)
                    .or_else(|| self.apps.iter().find(|a| a.is_running && a.hwnd != 0))
                    .map(|a| a.hwnd)
                    .unwrap_or(0);
                self.fit_hwnd_clear_of_bar(target_hwnd);
                self.render_all_bars();
            }
            HomeHitAction::Quit => unsafe {
                let _ = DestroyWindow(self.controller_hwnd);
            },
            HomeHitAction::ToggleMicMute => {
                self.audio.toggle_mic_mute();
                self.sync_audio_to_cores();
                self.render_all_bars();
            }
            HomeHitAction::ToggleSoloComms => {
                let fg_pid = get_foreground_pid();
                self.audio.toggle_solo_comms(fg_pid);
                self.sync_audio_to_cores();
                self.render_all_bars();
            }
            HomeHitAction::SwitchAudioDevice(dev_id) => {
                let dev_name = self
                    .audio
                    .snapshot()
                    .devices
                    .iter()
                    .find(|d| d.id == dev_id)
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| "Output".to_string());
                if self.audio.set_default_device(&dev_id) {
                    self.audio.refresh_full();
                    self.sync_audio_to_cores();
                    self.render_all_bars();
                    self.push_pill_alert(PillAlert {
                        kind: PillAlertKind::AudioToast,
                        title: format!("Audio → {dev_name}"),
                        subtitle: "Switched default Windows output".to_string(),
                        status: "info".to_string(),
                        focus_window: String::new(),
                        file_path: None,
                        ttl_secs: 3.5,
                        thumb_w: 0,
                        thumb_h: 0,
                        thumb_pbgra: Vec::new(),
                    });
                }
            }
            HomeHitAction::ToggleSessionMute(pid_opt) => {
                match pid_opt {
                    None => {
                        let cur_muted = self.audio.snapshot().master_muted;
                        self.audio
                            .set_master_volume(if cur_muted { 0.65 } else { 0.0 });
                    }
                    Some(pid) => {
                        let cur = self
                            .audio
                            .snapshot()
                            .sessions
                            .iter()
                            .find(|s| s.pid == pid)
                            .map(|s| s.muted)
                            .unwrap_or(false);
                        self.audio.set_session_mute(pid, !cur);
                    }
                }
                self.audio.refresh_full();
                self.sync_audio_to_cores();
                self.render_all_bars();
            }
            HomeHitAction::SwitchProfile(name) => {
                self.switch_profile_by_name(&name);
            }
        }
    }

    fn apply_slider_drag(&mut self, sl_rect: BsRect, pid_opt: Option<u32>, x_dip: f32) {
        let frac = ((x_dip - sl_rect.x) / sl_rect.w.max(1.0)).clamp(0.0, 1.0);
        match pid_opt {
            None => {
                self.audio.set_master_volume(frac);
            }
            Some(pid) => {
                self.audio.set_session_volume(pid, frac);
            }
        }
        self.sync_audio_to_cores();
        self.render_all_bars();
    }

    fn sync_audio_to_cores(&mut self) {
        let peak = self.audio.sample_peak();
        let snap = self.audio.snapshot().clone();
        push_audio(&self.master_core, &snap, peak);
        for bar in &mut self.bars {
            push_audio(&bar.core, &snap, peak);
        }
    }

    fn drain_actions_for_bar(&mut self, bar_idx: usize) {
        let mut actions = Vec::new();
        if let Some(bar) = self.bars.get(bar_idx) {
            while let Some(act) = bar.core.poll_action() {
                actions.push(act);
            }
        }

        for action in actions {
            match action.kind {
                BS_ACTION_FOCUS_APP | BS_ACTION_LAUNCH_APP => {
                    if let Some(app) = self.apps.iter().find(|a| a.id as u64 == action.payload_u64) {
                        activate_or_launch(app);
                    }
                }
                BS_ACTION_MEDIA_PLAY_PAUSE => self.media.toggle_play_pause(),
                BS_ACTION_MEDIA_PREV => self.media.previous(),
                BS_ACTION_MEDIA_NEXT => self.media.next(),
                // NEVER shell out to VS Code from AI shard click! Always open in-app AI popover or Studio.
                BS_ACTION_OPEN_CONFIG => {
                    if action.payload_u64 == BS_SHARD_AI as u64 {
                        self.toggle_ai_popover();
                    } else {
                        self.open_studio_ui(Some(BS_STUDIO_TAB_SHARDS));
                    }
                }
                BS_ACTION_OPEN_LAUNCHER => {
                    self.toggle_launcher_from_bar(bar_idx);
                }
                BS_ACTION_OPEN_STUDIO => {
                    if action.payload_u64 == BS_SHARD_AI as u64 {
                        self.toggle_ai_popover();
                    } else {
                        self.open_studio_ui(None);
                    }
                }
                BS_ACTION_TOGGLE_MIC => {
                    self.audio.toggle_mic_mute();
                    self.sync_audio_to_cores();
                }
                BS_ACTION_TOGGLE_EDIT_MODE => {
                    self.set_edit_mode(!self.edit_mode_active);
                }
                BS_ACTION_APPLY_ACCENT => {
                    let r = ((action.payload_u64 >> 16) & 0xFF) as u8;
                    let g = ((action.payload_u64 >> 8) & 0xFF) as u8;
                    let b = (action.payload_u64 & 0xFF) as u8;
                    self.handle_host_command(HostCommand::ApplyAccent(r, g, b));
                }
                BS_ACTION_PIN_TOGGLE => {
                    self.search_index.toggle_pin(action.payload_u64);
                    self.search_index.sync_to_core(&self.master_core);
                }
                BS_ACTION_SAVE_CONFIG => {
                    if let Some(bar) = self.bars.get(bar_idx) {
                        if let Some(bs) = bar.core.get_config_v3() {
                            let mut cfg = self.cfg_store.config.clone();
                            cfg.apply_bs_config_v3(&bs);
                            self.apply_config_live(cfg, true);
                        }
                    }
                }
                BS_ACTION_QUIT => unsafe {
                    let _ = DestroyWindow(self.controller_hwnd);
                },
                _ => {}
            }
        }
    }

    fn refresh_dock_apps(&mut self) {
        self.apps = enumerate_apps(
            self.controller_hwnd,
            self.profile_store.pinned_dock(),
            &mut self.app_dock_order,
        );
        for bar in &mut self.bars {
            push_apps(&bar.core, &self.apps);
        }
        self.render_all_bars();
    }

    fn fit_hwnd_clear_of_bar(&mut self, raw_hwnd: isize) {
        if raw_hwnd == 0 {
            return;
        }
        let mut wr = RECT::default();
        let got_rect = unsafe { GetWindowRect(HWND(raw_hwnd as *mut c_void), &mut wr).is_ok() };
        let cx = if got_rect { (wr.left + wr.right) / 2 } else { 0 };
        let cy = if got_rect { (wr.top + wr.bottom) / 2 } else { 0 };

        // Match the monitor containing the target window (or fallback to bar 0's monitor)
        let (mon, bar_pos) = self
            .bars
            .iter()
            .find(|b| {
                let r = b.monitor.rc_monitor;
                got_rect && cx >= r.left && cx < r.right && cy >= r.top && cy < r.bottom
            })
            .map(|b| (b.monitor.clone(), b.bar_pos))
            .or_else(|| {
                self.monitors
                    .iter()
                    .find(|m| {
                        let r = m.rc_monitor;
                        got_rect && cx >= r.left && cx < r.right && cy >= r.top && cy < r.bottom
                    })
                    .map(|m| {
                        (
                            m.clone(),
                            self.cfg_store.config.effective_position_for_monitor(m.index),
                        )
                    })
            })
            .or_else(|| self.bars.first().map(|b| (b.monitor.clone(), b.bar_pos)))
            .unwrap_or_else(|| (self.monitors[0].clone(), self.cfg_store.config.position));

        let scale = mon.dpi_scale();
        let thickness_dip = if bar_pos.is_vertical() {
            (54.0 * self.cfg_store.config.bar_scale) + self.cfg_store.config.edge_margin + 12.0
        } else {
            (52.0 * self.cfg_store.config.bar_scale) + self.cfg_store.config.edge_margin + 10.0
        };
        let inset_px = (thickness_dip * scale).round() as i32;
        let _ = fit_window_clear_of_bar(raw_hwnd, &mon, bar_pos, inset_px);
    }

    fn find_dock_app_at(&self, bar_idx: usize, x: f32, y: f32) -> Option<AppEntry> {
        let bar = self.bars.get(bar_idx)?;
        for &(r, app_id) in &bar.hit_map.dock_app_hits {
            if rect_contains(r, x, y) {
                return self.apps.iter().find(|a| a.id == app_id).cloned();
            }
        }
        None
    }

    fn show_bar_context_menu(&mut self, _hwnd: HWND, bar_idx: usize, x_dip: f32, y_dip: f32) {
        self.close_preview_popup();
        // Close any open bar popovers (Sound Suite / Tray / Perf / AI) so the context menu is never obstructed!
        self.perf_popover_open = false;
        self.ai_popover_open = false;
        self.tray_popover_bar_idx = None;
        self.tray_customize_mode = false;
        for bar in &mut self.bars {
            if bar.core.get_pill().is_open != 0 {
                bar.core.toggle_pill();
            }
        }
        self.render_all_bars();

        let dock_app = self.find_dock_app_at(bar_idx, x_dip, y_dip);
        let Some((mon, bar_pos, anchor_edge_px, fallback_pt)) = self.bars.get(bar_idx).map(|bar| {
            let mut wr = RECT::default();
            unsafe {
                let _ = GetWindowRect(bar.hwnd, &mut wr);
            }
            let s = bar.dpi_scale();
            let ref_r = bar
                .hit_map
                .shard_rects
                .iter()
                .find(|(sid, _)| *sid == BS_SHARD_APPS)
                .or_else(|| bar.hit_map.shard_rects.first())
                .map(|(_, r)| *r)
                .unwrap_or_else(|| bar.core.get_shard(BS_SHARD_PILL).rect);
            let edge_px = match bar.bar_pos {
                BarPosition::Bottom => wr.top + (ref_r.y * s).round() as i32,
                BarPosition::Top => wr.top + ((ref_r.y + ref_r.h) * s).round() as i32,
                BarPosition::Left => wr.left + ((ref_r.x + ref_r.w) * s).round() as i32,
                BarPosition::Right => wr.left + (ref_r.x * s).round() as i32,
            };
            let pt = POINT {
                x: wr.left + (x_dip * s).round() as i32,
                y: wr.top + (y_dip * s).round() as i32,
            };
            (bar.monitor.clone(), bar.bar_pos, edge_px, pt)
        }) else {
            return;
        };

        let mut items: Vec<MenuEntry> = Vec::new();
        if let Some(ref app) = dock_app {
            items.push(MenuEntry::Item {
                label: if app.is_running {
                    "New Window".to_string()
                } else {
                    format!("Launch {}", app.short_name)
                },
                hint: String::new(),
                danger: false,
                action: ContextMenuAction::DockNewInstance(app.clone()),
            });
            items.push(MenuEntry::Item {
                label: if app.is_pinned {
                    "Unpin from Dock".to_string()
                } else {
                    "Pin to Dock".to_string()
                },
                hint: String::new(),
                danger: false,
                action: ContextMenuAction::DockPinToggle(app.clone()),
            });
            if let Some(pidx) = app.pin_index {
                if pidx > 0 {
                    items.push(MenuEntry::Item {
                        label: "Move Pin Left".to_string(),
                        hint: "←".to_string(),
                        danger: false,
                        action: ContextMenuAction::DockMoveLeft(pidx),
                    });
                }
                if pidx + 1 < self.profile_store.pinned_dock().len() {
                    items.push(MenuEntry::Item {
                        label: "Move Pin Right".to_string(),
                        hint: "→".to_string(),
                        danger: false,
                        action: ContextMenuAction::DockMoveRight(pidx),
                    });
                }
            }
            if app.is_running && (app.hwnd != 0 || !app.windows.is_empty()) {
                items.push(MenuEntry::Item {
                    label: "Fit Clear of Bar".to_string(),
                    hint: String::new(),
                    danger: false,
                    action: ContextMenuAction::DockFitClearOfBar(app.clone()),
                });
                let win_count = app.windows.len().max(1);
                items.push(MenuEntry::Item {
                    label: if win_count > 1 {
                        format!("Close All Windows ({win_count})")
                    } else {
                        "Close Window".to_string()
                    },
                    hint: String::new(),
                    danger: true,
                    action: ContextMenuAction::DockCloseAll(app.clone()),
                });
            }
            items.push(MenuEntry::Separator);
        }

        items.push(MenuEntry::Item {
            label: "Search Anything".to_string(),
            hint: "Win".to_string(),
            danger: false,
            action: ContextMenuAction::OpenSearch(bar_idx),
        });
        items.push(MenuEntry::Item {
            label: "Customization Studio".to_string(),
            hint: String::new(),
            danger: false,
            action: ContextMenuAction::OpenStudio,
        });
        items.push(MenuEntry::Item {
            label: if self.edit_mode_active {
                "Exit Edit Mode".to_string()
            } else {
                "Edit Bar Layout".to_string()
            },
            hint: String::new(),
            danger: false,
            action: ContextMenuAction::ToggleEditMode,
        });
        items.push(MenuEntry::Separator);
        items.push(MenuEntry::Item {
            label: match self.cfg_store.config.theme {
                ThemeMode::Dark => "Switch to Light Glass".to_string(),
                ThemeMode::Light => "Switch to Dark Glass".to_string(),
            },
            hint: String::new(),
            danger: false,
            action: ContextMenuAction::ToggleTheme,
        });
        items.push(MenuEntry::Item {
            label: "Open config.toml".to_string(),
            hint: String::new(),
            danger: false,
            action: ContextMenuAction::OpenConfig,
        });
        items.push(MenuEntry::Separator);
        items.push(MenuEntry::Item {
            label: "Quit BloodShard".to_string(),
            hint: String::new(),
            danger: true,
            action: ContextMenuAction::Quit,
        });

        let mut pt = fallback_pt;
        if !self.cfg_store.cli.open_context_menu {
            let mut cur = POINT::default();
            if unsafe { GetCursorPos(&mut cur) }.is_ok() {
                pt = cur;
            }
        }

        if self.context_menu.is_none() {
            if let Ok(m) =
                GlassContextMenu::new(&self.gfx, self.controller_hwnd, WM_APP_OVERLAY_EVENT)
            {
                self.context_menu = Some(m);
            }
        }
        if let Some(ref mut menu) = self.context_menu {
            menu.open_at(
                &self.gfx,
                &self.master_core,
                &self.cfg_store.config,
                &mon,
                bar_pos,
                pt,
                anchor_edge_px,
                dock_app,
                items,
            );
        }
    }

    fn handle_drop_files(&mut self, hdrop: HDROP) {
        unsafe {
            let count = DragQueryFileW(hdrop, u32::MAX, None);
            let mut added = false;
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None);
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; (len as usize) + 1];
                let got = DragQueryFileW(hdrop, i, Some(&mut buf));
                if got == 0 {
                    continue;
                }
                let path_str = String::from_utf16_lossy(&buf[..got as usize]);
                let lower = path_str.to_ascii_lowercase();
                if lower.ends_with(".exe") || lower.ends_with(".lnk") || lower.ends_with(".bat") {
                    let stem = Path::new(&path_str)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("App");
                    let title = derive_short_name(stem, &path_str);
                    if self.profile_store.pin_dock(PinnedDockItem {
                        id: format!("dock:{lower}"),
                        title,
                        target: path_str.clone(),
                        icon_path: path_str,
                    }) {
                        added = true;
                    }
                }
            }
            DragFinish(hdrop);
            if added {
                let _ = self.profile_store.save();
                self.refresh_dock_apps();
            }
        }
    }

    fn on_hotkey(&mut self, id: i32) {
        if id == HOTKEY_PRTSC_ID && self.cfg_store.config.single_monitor_prtsc {
            self.monitors = enumerate_monitors();
            let mon = active_monitor(&self.monitors).clone();
            if let Some(alert) = self.stash.capture_active_monitor(mon.rc_monitor) {
                self.push_pill_alert(alert);
            }
            return;
        }

        if id == HOTKEY_SEARCH_ID {
            let own = self.own_hwnds();
            let gs = detect_game_focus(&own);
            self.master_core
                .set_game_state(gs.is_game_focused, gs.is_fullscreen);
            if self.master_core.should_suppress_hotkey() {
                return;
            }

            if self.launcher.as_ref().map(|l| l.is_open()).unwrap_or(false) {
                if let Some(ref mut l) = self.launcher {
                    l.close(&self.master_core);
                }
                self.last_tick = Instant::now();
                self.sync_anim_timer();
            } else {
                self.open_launcher_ui(None, None, None);
            }
        }
    }

    fn on_anim_tick(&mut self) {
        let now = Instant::now();
        let dt = now
            .duration_since(self.last_tick)
            .as_secs_f32()
            .clamp(0.001, 0.05);
        self.last_tick = now;

        if self.cfg_store.config.audio_reactive_pill {
            self.sync_audio_to_cores();
        }

        if self.cfg_store.cli.launcher_morph_frames.is_some() {
            return;
        }
        self.master_core.tick(dt);
        for idx in 0..self.bars.len() {
            self.bars[idx].core.tick(dt);
            self.drain_actions_for_bar(idx);
        }

        if self.active_alert.is_some() && self.master_core.pill_get_event_state().active == 0 {
            self.active_alert = None;
            self.alert_copied_until = None;
        }

        self.render_all_bars();

        // Keep rendering Launcher during BOTH open AND smooth close morph animations!
        let mut launcher_just_closed = false;
        let pending_cmd = if let Some(ref mut launcher) = self.launcher {
            if launcher.is_open() || launcher.is_animating(&self.master_core) {
                let cmd = launcher.sync_and_render(&self.gfx, &self.master_core, &mut self.search_index);
                if !launcher.is_open() && !launcher.is_animating(&self.master_core) {
                    launcher_just_closed = true;
                }
                cmd
            } else {
                if self.win_key_peek_active {
                    launcher_just_closed = true;
                }
                None
            }
        } else {
            None
        };
        if launcher_just_closed && self.win_key_peek_active {
            self.win_key_peek_active = false;
            self.push_effective_visibility();
        }
        if let Some(cmd) = pending_cmd {
            self.handle_host_command(cmd);
        }
        if let Some(ref mut studio) = self.studio {
            if studio.is_open() {
                let _ = studio.render(&self.gfx, &self.master_core);
            }
        }

        if let Some(dirty_at) = self.config_dirty_since {
            if dirty_at.elapsed().as_millis() >= 250 {
                self.cfg_store.save();
                self.config_dirty_since = None;
            }
        }

        self.sync_anim_timer();
    }

    fn on_warmup_tick(&mut self) {
        unsafe {
            let _ = KillTimer(self.controller_hwnd, TIMER_WARMUP_ID);
        }
        if self.replacing_taskbar {
            taskbar::hide_taskbar_windows_only();
            self.monitors = enumerate_monitors();
        }
        // Broadcast TaskbarCreated now that the message loop is live so all running tray apps
        // (Steam, Discord, Telegram, Stream Deck, G HUB, Google Drive, etc.) register live callbacks!
        self.tray_mgr.broadcast_taskbar_created();
        self.apps = enumerate_apps(
            self.controller_hwnd,
            self.profile_store.pinned_dock(),
            &mut self.app_dock_order,
        );
        self.last_apps_refresh = Instant::now();
        if let Some(col) = self.wallpaper.refresh(true) {
            self.master_core.set_wallpaper_rgb(col.r, col.g, col.b);
            for bar in &mut self.bars {
                bar.core.set_wallpaper_rgb(col.r, col.g, col.b);
            }
        }
        self.telemetry.ensure_gpu_init();
        let telem = self.telemetry.sample();
        push_telemetry(&self.master_core, &telem);

        self.audio.refresh_full();
        self.sync_audio_to_cores();
        self.spawn_bg_index_refresh();

        for bar in &mut self.bars {
            push_apps(&bar.core, &self.apps);
            push_telemetry(&bar.core, &telem);
            bar.core.tick(0.016);
        }
        if self.cfg_store.cli.launcher_morph_frames.is_none() {
            self.master_core.tick(0.016);
        }
        self.render_all_bars();
        if let Some(ref mut studio) = self.studio {
            if studio.is_open() {
                let _ = studio.render(&self.gfx, &self.master_core);
            }
        }
        self.gfx.trim_memory();
        unsafe {
            let _ = K32EmptyWorkingSet(GetCurrentProcess());
        }
        self.sync_anim_timer();
    }

    fn on_slow_tick(&mut self) {
        self.poll_bg_index_result();
        if let Some(dirty_at) = self.config_dirty_since {
            if dirty_at.elapsed().as_millis() >= 250 {
                self.cfg_store.save();
                self.config_dirty_since = None;
            }
        }

        let own = self.own_hwnds();
        let gs = detect_game_focus(&own);
        self.last_game_focus = gs;
        let hiding_for_game =
            gs.is_fullscreen && self.cfg_store.config.auto_hide_in_fullscreen_game;
        self.in_fullscreen_game = hiding_for_game;

        let launcher_open = self
            .launcher
            .as_ref()
            .map(|l| l.is_open())
            .unwrap_or(false);
        if self.win_key_peek_active && !launcher_open {
            self.win_key_peek_active = false;
        }
        let peek_override = self.win_key_peek_active || launcher_open;
        let any_overlay = self
            .context_menu
            .as_ref()
            .map(|m| m.is_open())
            .unwrap_or(false)
            || self
                .preview_popup
                .as_ref()
                .map(|p| p.is_open())
                .unwrap_or(false)
            || launcher_open
            || self.studio.as_ref().map(|s| s.is_open()).unwrap_or(false);

        let auto_hide_game = self.cfg_store.config.auto_hide_in_fullscreen_game;
        let only_game_mon = self.cfg_store.config.hide_only_game_monitor;
        let edge_hidden = self.cfg_store.config.auto_hide_bar && !self.bar_edge_revealed;
        let mut any_state_changed = false;
        let mut all_bars_hidden = !self.bars.is_empty();
        let mut any_bar_hidden = false;

        for bar in &mut self.bars {
            let game_hides_bar = should_hide_bar_for_game(
                bar.monitor.rc_monitor,
                bar.monitor.is_primary,
                &gs,
                auto_hide_game,
                only_game_mon,
            );
            let bar_hidden = !peek_override && (game_hides_bar || edge_hidden);
            let bar_changed = bar_hidden != bar.is_hidden;
            bar.is_hidden = bar_hidden;
            if bar_changed {
                any_state_changed = true;
            }
            if bar_hidden {
                any_bar_hidden = true;
            } else {
                all_bars_hidden = false;
            }

            bar.core
                .set_screen_metrics(&make_metrics(&bar.monitor, bar_hidden));
            bar.core
                .set_game_state(gs.is_game_focused && !peek_override, bar_hidden);
            // ONLY re-assert HWND_TOPMOST on visibility transitions — NEVER every 1s while visible,
            // otherwise bar.hwnd yanks itself above native Steam/Discord menus & BloodShard context menus!
            if bar_changed && !bar_hidden && !any_overlay {
                unsafe {
                    let _ = SetWindowPos(
                        bar.hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
        }
        self.master_core
            .set_game_state(gs.is_game_focused && !peek_override, any_bar_hidden);

        // One-shot fallback retry (~1.8s after boot) ONLY if zero live items arrived yet
        if !self.tray_rebroadcast_done && self.start_time.elapsed() >= Duration::from_millis(1800) {
            self.tray_rebroadcast_done = true;
            if self.tray_mgr.live_count() == 0 {
                self.tray_mgr.broadcast_taskbar_created();
            }
        }

        // Only pause clock/telemetry updates when EVERY bar is hidden (keep live GPU temps/clock on side panel!)
        if all_bars_hidden && hiding_for_game && !any_state_changed && !self.any_animating() {
            return;
        }

        if self.tray_mgr.poll_and_prune(false) {
            self.sync_tray_to_bars();
        }

        push_clock(&self.master_core);
        let telem = self.telemetry.sample();
        push_telemetry(&self.master_core, &telem);

        let net_snap = if self.cfg_store.config.show_network_stats {
            self.network.poll_if_due(hiding_for_game)
        } else {
            self.network.snapshot()
        };
        self.telemetry.push_network_sample(
            if net_snap.online {
                net_snap.ping_ms
            } else {
                0.0
            },
            net_snap.down_mbps,
            net_snap.up_mbps,
        );
        if self.perf_popover_open {
            self.top_apps = self
                .telemetry
                .sample_top_resource_apps(self.perf_tab == PerfTab::Cpu, 3);
        }
        self.master_core.set_network_stats(
            net_snap.ping_ms,
            net_snap.down_mbps,
            net_snap.up_mbps,
            net_snap.online,
        );

        let any_pill_open = self.bars.iter().any(|b| b.core.get_pill().is_open != 0);
        if any_pill_open && self.last_audio_refresh.elapsed().as_secs_f32() >= 1.5 {
            self.audio.refresh_full();
            self.last_audio_refresh = Instant::now();
        }
        self.sync_audio_to_cores();

        let media_snap = self.media.snapshot();
        let mic_muted = self.audio.snapshot().mic_muted;
        push_media(&self.master_core, &media_snap, mic_muted);

        self.ai_monitor.poll_if_due(false);
        let ai_snap = self.ai_monitor.snapshot();
        push_ai(&self.master_core, &ai_snap);

        if let Some(alert) = self
            .stash
            .poll(self.cfg_store.config.screenshot_flyin_enabled)
        {
            if alert.kind == PillAlertKind::ScreenshotFlyIn {
                self.stash_items = list_recent_stash(8);
            }
            self.push_pill_alert(alert);
        }

        let refreshed_apps = self.last_apps_refresh.elapsed().as_secs_f32() >= 1.5;
        if refreshed_apps {
            self.apps = enumerate_apps(
                self.controller_hwnd,
                self.profile_store.pinned_dock(),
                &mut self.app_dock_order,
            );
            self.last_apps_refresh = Instant::now();
        }

        for bar in &mut self.bars {
            push_clock(&bar.core);
            push_telemetry(&bar.core, &telem);
            bar.core.set_network_stats(
                net_snap.ping_ms,
                net_snap.down_mbps,
                net_snap.up_mbps,
                net_snap.online,
            );
            push_media(&bar.core, &media_snap, mic_muted);
            push_ai(&bar.core, &ai_snap);
            if refreshed_apps {
                push_apps(&bar.core, &self.apps);
            }
        }

        if self.cfg_store.poll_hot_reload() {
            let reloaded = self.cfg_store.config.clone();
            self.apply_config_live(reloaded, false);
            return;
        }

        self.master_core.tick(0.016);
        for idx in 0..self.bars.len() {
            self.bars[idx].core.tick(0.016);
            self.drain_actions_for_bar(idx);
        }
        if self.active_alert.is_some() && self.master_core.pill_get_event_state().active == 0 {
            self.active_alert = None;
            self.alert_copied_until = None;
        }
        self.render_all_bars();
        self.sync_anim_timer();
    }

    fn on_setting_change(&mut self) {
        if let Some(col) = self.wallpaper.refresh(false) {
            self.master_core.set_wallpaper_rgb(col.r, col.g, col.b);
            for bar in &mut self.bars {
                bar.core.set_wallpaper_rgb(col.r, col.g, col.b);
            }
        }
        let reduced = query_os_reduced_motion();
        let bs_cfg = self.cfg_store.config.to_bs_config_v3(reduced);
        self.master_core.set_config_v3(&bs_cfg);
        let tray_w = self.tray_mgr.desired_pill_width_dip();
        self.master_core
            .set_tray_state(self.cfg_store.config.show_tray_shard, tray_w);
        for bar in &mut self.bars {
            let mon_bs = self
                .cfg_store
                .config
                .to_bs_config_v3_for_monitor(reduced, bar.monitor.index);
            bar.core.set_config_v3(&mon_bs);
            let mask = self
                .cfg_store
                .config
                .effective_shards_for_monitor(bar.monitor.index);
            bar.core.set_tray_state(mask.tray, tray_w);
        }

        self.win_key.set_enabled(
            self.cfg_store.config.replace_win_key && !self.cfg_store.cli.no_hotkey,
        );
        self.render_all_bars();
        if let Some(ref mut studio) = self.studio {
            if studio.is_open() {
                let _ = studio.render(&self.gfx, &self.master_core);
            }
        }
        self.sync_anim_timer();
    }
}

fn lparam_to_dip(lparam: LPARAM, dpi: f32) -> (f32, f32) {
    let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
    let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    let scale = (dpi / 96.0).max(0.5);
    (x_px / scale, y_px / scale)
}

unsafe extern "system" fn controller_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWL_USERDATA) as *mut AppState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;

    if msg == state.quit_msg || msg == WM_CLOSE {
        if let Some(ref mut guard) = state.taskbar_guard {
            guard.restore();
        }
        let _ = DestroyWindow(hwnd);
        return LRESULT(0);
    }

    match msg {
        WM_QUERYENDSESSION => {
            if let Some(ref mut guard) = state.taskbar_guard {
                guard.restore();
            }
            LRESULT(1)
        }
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                if let Some(ref mut guard) = state.taskbar_guard {
                    guard.restore();
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            if let Some(ref mut guard) = state.taskbar_guard {
                guard.restore();
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_ANIM_ID {
                state.on_anim_tick();
            } else if wparam.0 == TIMER_WARMUP_ID {
                state.on_warmup_tick();
            } else if wparam.0 == TIMER_SLOW_ID {
                state.on_slow_tick();
            } else if wparam.0 == TIMER_EDGE_ID {
                state.on_edge_tick();
            } else if wparam.0 == TIMER_PREVIEW_ID {
                state.on_preview_tick();
            } else if wparam.0 == TIMER_POPOVER_OUTSIDE_ID {
                state.on_popover_outside_tick();
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            state.on_hotkey(wparam.0 as i32);
            LRESULT(0)
        }
        WM_APP_OVERLAY_EVENT => {
            state.process_overlay_events();
            LRESULT(0)
        }
        WM_APP_TRAY_EVENT => {
            if state.tray_mgr.poll_and_prune(false) {
                state.sync_tray_to_bars();
                state.render_all_bars();
            }
            LRESULT(0)
        }
        WM_APP_WIN_KEY_SEARCH => {
            state.on_win_key_search();
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            state.on_setting_change();
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            state.rebuild_bars();
            if let Some(ref mut studio) = state.studio {
                if studio.is_open() {
                    studio.sync_config(&state.cfg_store.config, &state.monitors);
                    let _ = studio.render(&state.gfx, &state.master_core);
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn bar_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWL_USERDATA) as *mut AppState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;
    let Some(bar_idx) = state.bars.iter().position(|b| b.hwnd == hwnd) else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };

    match msg {
        WM_DROPFILES => {
            state.handle_drop_files(HDROP(wparam.0 as *mut c_void));
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if state.edit_mode_active {
                let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
                let step = if shift { 10.0 } else { 1.0 };
                match wparam.0 as u16 {
                    x if x == VK_LEFT.0 => {
                        state.bars[bar_idx].core.edit_nudge(-step, 0.0);
                        state.render_bar_index(bar_idx);
                    }
                    x if x == VK_RIGHT.0 => {
                        state.bars[bar_idx].core.edit_nudge(step, 0.0);
                        state.render_bar_index(bar_idx);
                    }
                    x if x == VK_UP.0 => {
                        state.bars[bar_idx].core.edit_nudge(0.0, -step);
                        state.render_bar_index(bar_idx);
                    }
                    x if x == VK_DOWN.0 => {
                        state.bars[bar_idx].core.edit_nudge(0.0, step);
                        state.render_bar_index(bar_idx);
                    }
                    x if x == VK_ESCAPE.0 => {
                        state.set_edit_mode(false);
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_NCHITTEST => {
            if state.edit_mode_active {
                return LRESULT(HTCLIENT as isize);
            }
            let mut pt = POINT {
                x: (lparam.0 & 0xFFFF) as i16 as i32,
                y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            let _ = ScreenToClient(hwnd, &mut pt);
            let scale = state.bars[bar_idx].dpi_scale();
            let x = pt.x as f32 / scale;
            let y = pt.y as f32 / scale;
            let hm = &state.bars[bar_idx].hit_map;
            if hm.home_panel_rect.map(|r| rect_contains(r, x, y)).unwrap_or(false)
                || hm.tray_popover_rect.map(|r| rect_contains(r, x, y)).unwrap_or(false)
                || hm.perf_popover_rect.map(|r| rect_contains(r, x, y)).unwrap_or(false)
                || hm.ai_popover_rect.map(|r| rect_contains(r, x, y)).unwrap_or(false)
                || hm.alert_banner_rect.map(|r| rect_contains(r, x, y)).unwrap_or(false)
                || hm.shard_rects.iter().any(|(_, r)| rect_contains(*r, x, y))
            {
                return LRESULT(HTCLIENT as isize);
            }
            let hit = state.bars[bar_idx].core.hit_test(x, y);
            if hit >= 0 {
                LRESULT(HTCLIENT as isize)
            } else {
                LRESULT(HTTRANSPARENT as isize)
            }
        }
        WM_MOUSEMOVE => {
            if !state.bars[bar_idx].tracking_mouse {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
                state.bars[bar_idx].tracking_mouse = true;
            }
            let dpi = state.bars[bar_idx].monitor.dpi;
            let (x, y) = lparam_to_dip(lparam, dpi);
            state.bars[bar_idx].hover_dip = Some((x, y));

            // Real Windows OLE Drag-and-Drop when user drags >= 5px on a Screenshot Snip or Stash row!
            if let Some((px, py)) = state.bars[bar_idx].pending_snip_drag {
                if (x - px).hypot(y - py) >= 5.0 {
                    state.bars[bar_idx].pending_snip_drag = None;
                    if let Some(path) = state
                        .active_alert
                        .as_ref()
                        .and_then(|a| a.file_path.clone())
                    {
                        let _ = start_file_drag(&path);
                    }
                    return LRESULT(0);
                }
            }
            if let Some((px, py, ref path)) = state.bars[bar_idx].pending_stash_drag {
                if (x - px).hypot(y - py) >= 5.0 {
                    let drag_path = path.clone();
                    state.bars[bar_idx].pending_stash_drag = None;
                    let _ = start_file_drag(&drag_path);
                    return LRESULT(0);
                }
            }

            if let Some((sl_r, pid_opt)) = state.bars[bar_idx].dragging_slider {
                state.apply_slider_drag(sl_r, pid_opt, x);
                return LRESULT(0);
            }

            if state.edit_mode_active {
                let alt_down = (GetKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
                if state.bars[bar_idx].core.edit_get_state().dragging != 0 {
                    state.bars[bar_idx].core.edit_drag_to(x, y, alt_down);
                }
                state.render_bar_index(bar_idx);
                return LRESULT(0);
            }

            state.bars[bar_idx].core.on_pointer_move(x, y);
            state.bars[bar_idx].core.tick(0.004);
            state.render_bar_index(bar_idx);

            // Track App Dock icon hover for live frosted-glass DWM Window Preview Strip!
            if let Some(app) = state.find_dock_app_at(bar_idx, x, y) {
                if app.is_running && !app.windows.is_empty() {
                    let same = state
                        .hover_dock_target
                        .map(|(b, id, _)| b == bar_idx && id == app.id)
                        .unwrap_or(false);
                    if !same {
                        state.hover_dock_target = Some((bar_idx, app.id, Instant::now()));
                    }
                    state.preview_leave_since = None;
                    state.sync_preview_timer();
                } else {
                    state.hover_dock_target = None;
                }
            } else if state.hover_dock_target.is_some() {
                state.hover_dock_target = None;
                state.preview_leave_since = Some(Instant::now());
                state.sync_preview_timer();
            }

            state.sync_anim_timer();
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if state.tray_popover_bar_idx == Some(bar_idx) && state.tray_customize_mode {
                let delta = ((wparam.0 >> 16) as u16) as i16;
                let max_scroll = state
                    .tray_mgr
                    .entries()
                    .len()
                    .saturating_sub(TRAY_CUSTOMIZE_VISIBLE_ROWS);
                if delta < 0 {
                    state.tray_customize_scroll = (state.tray_customize_scroll + 2).min(max_scroll);
                } else if delta > 0 {
                    state.tray_customize_scroll = state.tray_customize_scroll.saturating_sub(2);
                }
                state.render_bar_index(bar_idx);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            state.bars[bar_idx].tracking_mouse = false;
            state.bars[bar_idx].hover_dip = None;
            state.bars[bar_idx].dragging_slider = None;
            state.bars[bar_idx].pending_snip_drag = None;
            state.bars[bar_idx].pending_stash_drag = None;
            if state.hover_dock_target.map(|(b, _, _)| b == bar_idx).unwrap_or(false) {
                state.hover_dock_target = None;
                state.preview_leave_since = Some(Instant::now());
                state.sync_preview_timer();
            }
            state.bars[bar_idx].core.on_pointer_leave();
            state.bars[bar_idx].core.tick(0.004);
            state.render_bar_index(bar_idx);
            state.sync_anim_timer();
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            let dpi = state.bars[bar_idx].monitor.dpi;
            let (x, y) = lparam_to_dip(lparam, dpi);

            if msg == WM_LBUTTONDOWN && state.edit_mode_active {
                let edit_btn = state.bars[bar_idx]
                    .hit_map
                    .edit_buttons
                    .iter()
                    .find(|(r, _)| rect_contains(*r, x, y))
                    .map(|(_, a)| a.clone());
                if let Some(act) = edit_btn {
                    match act {
                        EditToolbarAction::SaveProfile => {
                            state.save_edit_layout_to_profile();
                            state.set_edit_mode(false);
                        }
                        EditToolbarAction::ResetLayout => {
                            for bar in &mut state.bars {
                                bar.core.edit_reset_layout();
                            }
                            state.render_all_bars();
                        }
                        EditToolbarAction::Done => {
                            state.set_edit_mode(false);
                        }
                    }
                    return LRESULT(0);
                }

                let hit = state.bars[bar_idx].core.hit_test(x, y);
                if hit >= 0 && hit != BS_SHARD_HOME_PANEL as i32 {
                    state.bars[bar_idx].core.edit_select_shard(hit);
                    state.bars[bar_idx].core.edit_begin_drag(hit as u32, x, y);
                } else {
                    state.bars[bar_idx].core.edit_select_shard(-1);
                }
                state.render_bar_index(bar_idx);
                return LRESULT(0);
            }

            if msg == WM_LBUTTONDOWN {
                // -1. System Tray Overflow Popover buttons & inline/overflow tray icons
                let tray_btn = state.bars[bar_idx]
                    .hit_map
                    .tray_popover_buttons
                    .iter()
                    .find(|(r, _)| rect_contains(*r, x, y))
                    .map(|(_, a)| a.clone());
                if let Some(act) = tray_btn {
                    match act {
                        TrayPopoverAction::ToggleCustomize => {
                            state.tray_customize_mode = !state.tray_customize_mode;
                            state.tray_customize_scroll = 0;
                            state.render_all_bars();
                        }
                        TrayPopoverAction::SetPlacement(pref_key, placement) => {
                            state.tray_mgr.set_placement(&pref_key, placement);
                            state.sync_tray_to_bars();
                            state.render_all_bars();
                        }
                        TrayPopoverAction::ScrollCustomize(delta) => {
                            let max_scroll = state
                                .tray_mgr
                                .entries()
                                .len()
                                .saturating_sub(TRAY_CUSTOMIZE_VISIBLE_ROWS);
                            if delta > 0 {
                                state.tray_customize_scroll =
                                    (state.tray_customize_scroll + delta as usize).min(max_scroll);
                            } else {
                                state.tray_customize_scroll = state
                                    .tray_customize_scroll
                                    .saturating_sub(delta.unsigned_abs() as usize);
                            }
                            state.render_all_bars();
                        }
                        TrayPopoverAction::UnhideAll => {
                            state.tray_mgr.cycle_unhide_all();
                            state.sync_tray_to_bars();
                            state.render_all_bars();
                        }
                        TrayPopoverAction::Close => {
                            state.tray_popover_bar_idx = None;
                            state.tray_customize_mode = false;
                            state.tray_customize_scroll = 0;
                            state.render_all_bars();
                        }
                    }
                    return LRESULT(0);
                }

                let tray_icon = state.bars[bar_idx]
                    .hit_map
                    .tray_icon_hits
                    .iter()
                    .find(|h| rect_contains(h.rect, x, y))
                    .cloned();
                if let Some(th) = tray_icon {
                    let was_overflow = th.placement == TrayPlacement::Overflow;
                    state.tray_mgr.activate_icon(&th.runtime_id, false, false);
                    if was_overflow {
                        state.tray_popover_bar_idx = None;
                        state.tray_customize_mode = false;
                        state.render_all_bars();
                    }
                    return LRESULT(0);
                }

                if let Some(cr) = state.bars[bar_idx].hit_map.tray_chevron_rect {
                    if rect_contains(cr, x, y) {
                        state.toggle_tray_popover(bar_idx);
                        return LRESULT(0);
                    }
                }
                if state.bars[bar_idx]
                    .hit_map
                    .tray_popover_rect
                    .map(|r| rect_contains(r, x, y))
                    .unwrap_or(false)
                {
                    return LRESULT(0);
                }

                // 0. In-app Performance Popover buttons (tabs, inline × kill, >top, close)
                let perf_act = state.bars[bar_idx]
                    .hit_map
                    .perf_buttons
                    .iter()
                    .find(|(r, _)| rect_contains(*r, x, y))
                    .map(|(_, a)| a.clone());
                if let Some(act) = perf_act {
                    match act {
                        PerfHitAction::SelectTab(tab) => {
                            state.perf_tab = tab;
                            state.top_apps = state
                                .telemetry
                                .sample_top_resource_apps(tab == PerfTab::Cpu, 3);
                            state.render_all_bars();
                        }
                        PerfHitAction::KillProcess(pid) => {
                            let _ = kill_process(pid);
                            state.top_apps = state
                                .telemetry
                                .sample_top_resource_apps(state.perf_tab == PerfTab::Cpu, 3);
                            state.render_all_bars();
                        }
                        PerfHitAction::OpenTopInSearch => {
                            state.perf_popover_open = false;
                            state.render_all_bars();
                            state.open_launcher_ui(Some(bar_idx), Some(">top"), None);
                        }
                        PerfHitAction::Close => {
                            state.perf_popover_open = false;
                            state.render_all_bars();
                        }
                    }
                    return LRESULT(0);
                }
                if state.bars[bar_idx]
                    .hit_map
                    .perf_popover_rect
                    .map(|r| rect_contains(r, x, y))
                    .unwrap_or(false)
                {
                    return LRESULT(0);
                }

                // 1. In-app AI Limits Popover buttons
                let ai_act = state.bars[bar_idx]
                    .hit_map
                    .ai_popover_buttons
                    .iter()
                    .find(|(r, _)| rect_contains(*r, x, y))
                    .map(|(_, a)| a.clone());
                if let Some(act) = ai_act {
                    match act {
                        AiPopoverAction::Refresh => {
                            state.ai_monitor.poll_if_due(true);
                            let snap = state.ai_monitor.snapshot();
                            push_ai(&state.master_core, &snap);
                            for bar in &mut state.bars {
                                push_ai(&bar.core, &snap);
                            }
                            state.render_all_bars();
                        }
                        AiPopoverAction::ConfigureInStudio => {
                            state.ai_popover_open = false;
                            state.render_all_bars();
                            state.open_studio_ui(Some(BS_STUDIO_TAB_SHARDS));
                        }
                        AiPopoverAction::Close => {
                            state.ai_popover_open = false;
                            state.render_all_bars();
                        }
                    }
                    return LRESULT(0);
                }

                // 2a. Stash row drag-vs-click (drag >= 5px -> OLE DoDragDrop, click -> copy!)
                let stash_row = state.bars[bar_idx]
                    .hit_map
                    .stash_drag_rows
                    .iter()
                    .find(|(r, _)| rect_contains(*r, x, y))
                    .map(|(_, p)| p.clone());
                if let Some(path) = stash_row {
                    state.bars[bar_idx].pending_stash_drag = Some((x, y, path));
                    return LRESULT(0);
                }

                // 2b. Gamer Sound Suite sliders & buttons
                let sl_hit = state.bars[bar_idx]
                    .hit_map
                    .home_sliders
                    .iter()
                    .find(|s| rect_contains(s.rect, x, y))
                    .cloned();
                if let Some(sl) = sl_hit {
                    state.bars[bar_idx].dragging_slider = Some((sl.rect, sl.pid));
                    state.apply_slider_drag(sl.rect, sl.pid, x);
                    return LRESULT(0);
                }

                let home_act = state.bars[bar_idx]
                    .hit_map
                    .home_buttons
                    .iter()
                    .find(|(r, _)| rect_contains(*r, x, y))
                    .map(|(_, a)| a.clone());
                if let Some(act) = home_act {
                    state.handle_home_button_action(act);
                    return LRESULT(0);
                }

                // 3. Compact Pill Mic-Mute badge click
                if let Some(mr) = state.bars[bar_idx].hit_map.pill_mic_rect {
                    if rect_contains(mr, x, y) {
                        state.handle_home_button_action(HomeHitAction::ToggleMicMute);
                        return LRESULT(0);
                    }
                }

                // 4. Living Pill Alert / Screenshot Snip Banner
                if let Some(ar) = state.bars[bar_idx].hit_map.alert_banner_rect {
                    if rect_contains(ar, x, y) {
                        // Explicit [Open] button on Snip card
                        if let Some(or) = state.bars[bar_idx].hit_map.alert_open_btn {
                            if rect_contains(or, x, y) {
                                if let Some(alert) = state.active_alert.take() {
                                    open_alert_screenshot(&alert);
                                }
                                state.master_core.pill_clear_event();
                                for bar in &mut state.bars {
                                    bar.core.pill_clear_event();
                                }
                                state.render_all_bars();
                                return LRESULT(0);
                            }
                        }
                        // Explicit [×] close button on Snip card
                        if let Some(cr) = state.bars[bar_idx].hit_map.alert_close_btn {
                            if rect_contains(cr, x, y) {
                                state.active_alert = None;
                                state.alert_copied_until = None;
                                state.master_core.pill_clear_event();
                                for bar in &mut state.bars {
                                    bar.core.pill_clear_event();
                                }
                                state.render_all_bars();
                                return LRESULT(0);
                            }
                        }
                        // For Screenshot Snip: record drag start — NEVER auto-open!
                        if state
                            .active_alert
                            .as_ref()
                            .map(|a| a.kind == PillAlertKind::ScreenshotFlyIn)
                            .unwrap_or(false)
                        {
                            state.bars[bar_idx].pending_snip_drag = Some((x, y));
                            return LRESULT(0);
                        }
                        // For Agent Notice: focus window & dismiss
                        if let Some(alert) = state.active_alert.take() {
                            if alert.kind == PillAlertKind::AgentNotice
                                && !alert.focus_window.is_empty()
                            {
                                focus_window_by_title(&alert.focus_window);
                            }
                        }
                        state.master_core.pill_clear_event();
                        for bar in &mut state.bars {
                            bar.core.pill_clear_event();
                        }
                        state.render_all_bars();
                        return LRESULT(0);
                    }
                }

                // 5. Clicking shards works identically across Horizontal (Bottom/Top) AND Vertical (Left/Right) bars!
                let hit = state.bars[bar_idx]
                    .hit_map
                    .shard_rects
                    .iter()
                    .find(|(_, r)| rect_contains(*r, x, y))
                    .map(|(sid, _)| *sid as i32)
                    .unwrap_or_else(|| state.bars[bar_idx].core.hit_test(x, y));

                if state.bars[bar_idx].bar_pos.is_vertical() {
                    if let Some(app) = state.find_dock_app_at(bar_idx, x, y) {
                        activate_or_launch(&app);
                        return LRESULT(0);
                    }
                    if hit == BS_SHARD_SEARCH as i32 {
                        state.toggle_launcher_from_bar(bar_idx);
                        return LRESULT(0);
                    }
                    if hit == BS_SHARD_PILL as i32 {
                        state.perf_popover_open = false;
                        state.ai_popover_open = false;
                        state.tray_popover_bar_idx = None;
                        state.bars[bar_idx].core.toggle_pill();
                        if state.bars[bar_idx].core.get_pill().is_open != 0 {
                            state.audio.refresh_full();
                            state.sync_audio_to_cores();
                            state.bring_bar_to_top(bar_idx);
                        }
                        state.render_bar_index(bar_idx);
                        state.sync_anim_timer();
                        return LRESULT(0);
                    }
                }
                if hit == BS_SHARD_TELEMETRY as i32 {
                    let tab = state.bars[bar_idx]
                        .hit_map
                        .telemetry_cols
                        .iter()
                        .find(|(r, _)| rect_contains(*r, x, y))
                        .map(|(_, t)| *t)
                        .unwrap_or(PerfTab::Cpu);
                    state.toggle_perf_popover(tab);
                    return LRESULT(0);
                }
                if hit == BS_SHARD_TRAY as i32 {
                    state.toggle_tray_popover(bar_idx);
                    return LRESULT(0);
                }
                if hit == BS_SHARD_AI as i32 {
                    state.toggle_ai_popover();
                    return LRESULT(0);
                }
                if hit == BS_SHARD_PILL as i32 {
                    state.perf_popover_open = false;
                    state.ai_popover_open = false;
                    state.tray_popover_bar_idx = None;
                }
            }

            // Right-clicking a tray icon is dispatched cleanly on WM_RBUTTONUP (not WM_RBUTTONDOWN)
            // so native context menus (Steam, Discord, etc.) stay rock-solid open when button releases!
            if msg == WM_RBUTTONDOWN {
                let on_tray = state.bars[bar_idx]
                    .hit_map
                    .tray_icon_hits
                    .iter()
                    .any(|h| rect_contains(h.rect, x, y));
                if on_tray {
                    return LRESULT(0);
                }
            }
            if msg == WM_LBUTTONDOWN {
                state.close_context_menu();
                state.close_preview_popup();
                state.bring_bar_to_top(bar_idx);
            }

            let btn = match msg {
                WM_RBUTTONDOWN => BS_BUTTON_RIGHT,
                WM_MBUTTONDOWN => BS_BUTTON_MIDDLE,
                _ => BS_BUTTON_LEFT,
            };
            state.bars[bar_idx].core.on_pointer_down(x, y, btn);
            state.bars[bar_idx].core.tick(0.004);
            state.drain_actions_for_bar(bar_idx);
            state.render_bar_index(bar_idx);
            state.sync_anim_timer();
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
            let dpi = state.bars[bar_idx].monitor.dpi;
            let (x, y) = lparam_to_dip(lparam, dpi);

            if state.bars[bar_idx].dragging_slider.is_some() {
                state.bars[bar_idx].dragging_slider = None;
                return LRESULT(0);
            }

            // Single-click (< 5px movement) on Stash tab row copies snip to clipboard
            if msg == WM_LBUTTONUP {
                if let Some((_, _, path)) = state.bars[bar_idx].pending_stash_drag.take() {
                    let _ = copy_stash_file_to_clipboard(&path);
                    return LRESULT(0);
                }
            }

            // Single-click (< 5px movement) on Screenshot Snip card copies to clipboard (never opens viewer!)
            if msg == WM_LBUTTONUP && state.bars[bar_idx].pending_snip_drag.take().is_some() {
                if let Some(ref alert) = state.active_alert {
                    if copy_alert_screenshot(alert) {
                        state.alert_copied_until = Some(Instant::now() + Duration::from_secs(2));
                        state.render_all_bars();
                    }
                }
                return LRESULT(0);
            }

            if state.edit_mode_active && msg == WM_LBUTTONUP {
                if state.bars[bar_idx].core.edit_get_state().dragging != 0 {
                    state.bars[bar_idx].core.edit_end_drag();
                    state.render_bar_index(bar_idx);
                }
                return LRESULT(0);
            }

            // Handle System Tray right-click FIRST on WM_RBUTTONUP (before bar core / render!)
            // and close our overflow popup cleanly so Steam/Discord/Telegram's native context menu
            // opens immediately in front without our bar redrawing over it!
            if msg == WM_RBUTTONUP {
                let tray_icon = state.bars[bar_idx]
                    .hit_map
                    .tray_icon_hits
                    .iter()
                    .find(|h| rect_contains(h.rect, x, y))
                    .cloned();
                if let Some(th) = tray_icon {
                    state.close_context_menu();
                    let shift = (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
                    if shift {
                        let next_pl = match th.placement {
                            TrayPlacement::Pinned => TrayPlacement::Overflow,
                            TrayPlacement::Overflow => TrayPlacement::Pinned,
                            TrayPlacement::Hidden => TrayPlacement::Overflow,
                        };
                        state.tray_mgr.set_placement(&th.pref_key, next_pl);
                        state.sync_tray_to_bars();
                        state.render_all_bars();
                    } else {
                        if state.tray_popover_bar_idx.is_some() {
                            state.tray_popover_bar_idx = None;
                            state.tray_customize_mode = false;
                            state.render_all_bars();
                        }
                        state.tray_mgr.activate_icon(&th.runtime_id, true, false);
                    }
                    return LRESULT(0);
                }
            }

            let btn = match msg {
                WM_RBUTTONUP => BS_BUTTON_RIGHT,
                WM_MBUTTONUP => BS_BUTTON_MIDDLE,
                _ => BS_BUTTON_LEFT,
            };
            let was_open = state.bars[bar_idx].core.get_pill().is_open != 0;
            state.bars[bar_idx].core.on_pointer_up(x, y, btn);
            state.bars[bar_idx].core.tick(0.004);
            let now_open = state.bars[bar_idx].core.get_pill().is_open != 0;
            if now_open && !was_open {
                state.close_context_menu();
                state.ai_popover_open = false;
                state.audio.refresh_full();
                state.sync_audio_to_cores();
                state.bring_bar_to_top(bar_idx);
            }
            state.drain_actions_for_bar(bar_idx);
            state.render_bar_index(bar_idx);
            state.sync_anim_timer();
            if msg == WM_RBUTTONUP {
                state.show_bar_context_menu(hwnd, bar_idx, x, y);
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let d = (wparam.0 & 0xFFFF) as f32;
            let new_dpi = if d >= 48.0 {
                d
            } else {
                let q = GetDpiForWindow(hwnd);
                if q >= 48 { q as f32 } else { 96.0 }
            };
            state.bars[bar_idx].monitor.dpi = new_dpi;
            let mon_clone = state.bars[bar_idx].monitor.clone();
            state.bars[bar_idx]
                .core
                .set_screen_metrics(&make_metrics(&mon_clone, state.in_fullscreen_game));
            state.bars[bar_idx].last_region_sig.clear();
            state.render_bar_index(bar_idx);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
