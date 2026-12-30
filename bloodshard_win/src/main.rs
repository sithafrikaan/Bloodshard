#![windows_subsystem = "windows"]

mod ai_limits;
mod apps;
mod audio;
mod calendar_hub;
mod clipboard_mgr;
mod compositor;
mod config;
mod context_menu;
mod core_abi;
mod ctl_mcp;
mod display_config;
mod game_detect;
mod hub_ui;
mod indexer;
mod launcher_ui;
mod live_tools;
mod media;
mod monitor_fader;
mod monitors;
mod network;
mod onboarding_ui;
mod plugins;
mod preview_ui;
mod profiles;
mod quick_settings;
mod renderer;
mod stash_bridge;
mod studio_ui;
mod taskbar;
mod telemetry;
mod tray;
mod wallpaper;
mod wallpaper_engine;
mod win_key;
mod window_mgr;

use crate::ai_limits::AiLimitsMonitor;
use crate::apps::{
    activate_or_launch, close_all_app_windows, close_window_hwnd, derive_short_name,
    enumerate_apps, fit_window_clear_of_bar, focus_window_hwnd, get_foreground_pid,
    launch_new_instance, open_path_in_shell, AppEntry,
};
use crate::audio::AudioSuite;
use crate::calendar_hub::{current_local_date, CalDate, CalendarAndTodoHub};
use crate::clipboard_mgr::{write_clipboard_unicode, ClipboardManager};
use crate::compositor::{GraphicsCore, WindowSurface};
use crate::config::{
    app_data_dir, BarPosition, CliOptions, ConfigStore, HostConfig, ThemeMode, UiSpring,
    APP_VERSION, CONTROLS_SLIDER2_BRIGHTNESS,
};
use crate::context_menu::{ContextMenuAction, GlassContextMenu, MenuEntry};
use crate::core_abi::*;
use crate::ctl_mcp::{run_ctl_cli, run_mcp_stdio_server, CtlPipeServer, CtlRequest, CtlResponse};
use crate::display_config::{
    apply_display_entries, apply_single_display_entry, capture_current_monitor_profile,
    query_live_display_modes, DisplaySuiteConfig, WallpaperSourceKind,
};
use crate::game_detect::{detect_game_focus, should_hide_bar_for_game, GameFocusState};
use crate::hub_ui::{
    ControlsHitAction, ControlsSliderKind, PillInputFocus, PowerMenuAction, BS_SHARD_CONTROLS,
};
use crate::indexer::{build_static_items_bg, kill_process, HostCommand, SearchIndex, SearchItem};
use crate::launcher_ui::{parse_clip_query, ClipUiAction, LauncherWindow};
use crate::live_tools::LiveToolsManager;
use crate::media::MediaController;
use crate::monitor_fader::MonitorFader;
use crate::monitors::{active_monitor, enumerate_monitors, MonitorInfo};
use crate::network::NetworkMonitor;
use crate::onboarding_ui::{OnboardingEvent, OnboardingWindow};
use crate::plugins::PluginRegistry;
use crate::preview_ui::{PreviewEvent, WindowPreviewPopup};
use crate::profiles::{PinnedDockItem, PinnedSearchItem, ProfileStore, ShardLayoutOverride};
use crate::quick_settings::QuickSettingsController;
use crate::renderer::{
    rect_contains, render_frame, AiPopoverAction, BarHitMap, EditToolbarAction, FrameContext,
    HomeHitAction, HomePanelTab, PerfHitAction, PerfTab, TrayPopoverAction,
    TRAY_CUSTOMIZE_VISIBLE_ROWS,
};
use crate::stash_bridge::{
    clear_stash_files, copy_alert_screenshot, copy_stash_file_to_clipboard, focus_window_by_title,
    list_recent_stash, open_alert_screenshot, open_stash_file, open_stash_folder,
    pick_folder_dialog, pick_image_file_dialog, set_custom_stash_dir, stash_dir, start_file_drag,
    PillAlert, PillAlertKind, StashBridge, StashEntry,
};
use crate::studio_ui::{StudioEvent, StudioWindow};
use crate::taskbar::{restore_all_taskbars, set_start_with_windows, TaskbarGuard};
use crate::telemetry::{TelemetryMonitor, TopResourceApp};
use crate::tray::{SystemTrayManager, TrayPlacement};
use crate::wallpaper::WallpaperSampler;
use crate::wallpaper_engine::WallpaperEngine;
use crate::win_key::WinKeyInterceptor;
use crate::window_mgr::{
    capture_window_position_profile, center_foreground_window, move_foreground_to_monitor,
    restore_window_position_profile, snap_foreground_to_zone, toggle_foreground_always_on_top,
    toggle_foreground_transparency, WindowManager,
};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, ScreenToClient, SetWindowRgn, HRGN,
    RGN_OR,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, RegisterHotKey, SetFocus, TrackMouseEvent, UnregisterHotKey,
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_WIN, TME_LEAVE, TRACKMOUSEEVENT,
    VK_BACK, VK_DOWN, VK_ESCAPE, VK_LBUTTON, VK_LEFT, VK_MENU, VK_RBUTTON, VK_RETURN, VK_RIGHT,
    VK_SHIFT, VK_SNAPSHOT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, GetClassNameW,
    GetCursorPos, GetMessageW, GetWindow, GetWindowLongPtrW, GetWindowLongW, GetWindowRect,
    IsWindowVisible, KillTimer, PeekMessageW, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, SystemParametersInfoW, TranslateMessage, CW_USEDEFAULT, GWL_EXSTYLE, GWL_STYLE,
    GWL_USERDATA, GW_HWNDPREV, HTCLIENT, HTTRANSPARENT, HWND_TOPMOST, MSG, PM_REMOVE,
    SPI_GETCLIENTAREAANIMATION, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SW_SHOWNOACTIVATE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_APP,
    WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_DROPFILES, WM_ENDSESSION,
    WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_QUERYENDSESSION, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_CAPTION, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_THICKFRAME,
};

const CONTROLLER_CLASS: &str = "BloodShardGlassHost";
const BAR_CLASS: &str = "BloodShardGlassBar";
const WINDOW_TITLE: &str = "BloodShard";
const QUIT_MSG_NAME: &str = "BloodShard_Quit_Signal_v1";
const WM_MOUSELEAVE: u32 = 0x02A3;
pub const WM_APP_OVERLAY_EVENT: u32 = WM_APP + 10;
const WM_APP_TRAY_EVENT: u32 = WM_APP + 11;
const WM_APP_WIN_KEY_SEARCH: u32 = WM_APP + 12;
const WM_APP_WIN_SNAP: u32 = WM_APP + 13;
const WM_APP_WIN_SHOW: u32 = WM_APP + 14;
const WM_APP_LIVE_TOOL: u32 = WM_APP + 15;
const WM_APP_CTL_CMD: u32 = WM_APP + 16;
const WM_APP_WIN_FG: u32 = WM_APP + 17;
const WM_APP_VSYNC_TICK: u32 = WM_APP + 18;
const WM_CLIPBOARDUPDATE: u32 = 0x031D;
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
const WTS_SESSION_UNLOCK: usize = 0x8;
const WM_POWERBROADCAST: u32 = 0x0218;
const PBT_APMRESUMEAUTOMATIC: usize = 0x12;
const PBT_APMRESUMESUSPEND: usize = 0x07;

const TIMER_ANIM_ID: usize = 1;
const TIMER_SLOW_ID: usize = 2;
const TIMER_WARMUP_ID: usize = 3;
const TIMER_EDGE_ID: usize = 4;
const TIMER_PREVIEW_ID: usize = 5;
const TIMER_POPOVER_OUTSIDE_ID: usize = 6;
const HOTKEY_SEARCH_ID: i32 = 1;
const HOTKEY_PRTSC_ID: i32 = 2;
const HOTKEY_CLIP_ID: i32 = 3;
const SLOW_INTERVAL_MS: u32 = 1000; // 1 Hz clock & telemetry at rest
const EDGE_INTERVAL_MS: u32 = 60; // Lightweight edge-peek poll ONLY when auto_hide_bar is enabled
const PREVIEW_INTERVAL_MS: u32 = 45; // Lightweight hover-preview poll ONLY while hovering dock / preview
const POPOVER_OUTSIDE_INTERVAL_MS: u32 = 30; // Lightweight click-outside/Esc dismiss ONLY while a bar popover is open (0% CPU when closed)

#[derive(Clone, Copy, PartialEq, Eq)]
enum PacerMode {
    Idle,
    AmbientEq,   // ~35fps lean cadence for background audio equalizer / thermal glow
    FullRefresh, // Locked native monitor VBlank (up to 180Hz/240Hz) via DwmFlush!
}

/// DWM VBlank-locked animation pacer (auto-locks to 60/120/144/180/240Hz native monitor refresh).
/// Parks completely on a `Condvar` when idle (0.00% CPU, zero kernel wakeups) and coalesces
/// `WM_APP_VSYNC_TICK` via an `AtomicBool` so slow frames never pile up stale messages.
struct VsyncPacer {
    state: Arc<(Mutex<(PacerMode, bool)>, Condvar)>, // (mode, shutdown)
    frame_pending: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl VsyncPacer {
    fn start(target_hwnd: HWND, msg: u32) -> Self {
        let state = Arc::new((Mutex::new((PacerMode::Idle, false)), Condvar::new()));
        let frame_pending = Arc::new(AtomicBool::new(false));
        let st_bg = Arc::clone(&state);
        let fp_bg = Arc::clone(&frame_pending);
        let hwnd_raw = target_hwnd.0 as isize;

        let join = std::thread::Builder::new()
            .name("bs-vsync-pacer".to_string())
            .spawn(move || {
                let (lock, cvar) = &*st_bg;
                loop {
                    let mode = {
                        let mut guard = match lock.lock() {
                            Ok(g) => g,
                            Err(_) => break,
                        };
                        while guard.0 == PacerMode::Idle && !guard.1 {
                            guard = match cvar.wait(guard) {
                                Ok(g) => g,
                                Err(_) => return,
                            };
                        }
                        if guard.1 {
                            break;
                        }
                        guard.0
                    };

                    match mode {
                        PacerMode::FullRefresh => {
                            // Block cleanly in Windows DWM until exact native monitor VBlank (e.g. 180Hz = 5.55ms)
                            if unsafe { DwmFlush().is_err() } {
                                std::thread::sleep(Duration::from_millis(5));
                            }
                        }
                        PacerMode::AmbientEq => {
                            // ~35fps silky cadence for ambient audio equalizer (keeps CPU ~1% during music/Twitch!)
                            std::thread::sleep(Duration::from_millis(28));
                        }
                        PacerMode::Idle => continue,
                    }

                    let still_active = lock
                        .lock()
                        .map(|g| g.0 != PacerMode::Idle && !g.1)
                        .unwrap_or(false);
                    if !still_active {
                        continue;
                    }
                    if !fp_bg.swap(true, Ordering::AcqRel) && hwnd_raw != 0 {
                        unsafe {
                            let _ = PostMessageW(
                                HWND(hwnd_raw as *mut c_void),
                                msg,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                }
            })
            .ok();

        Self {
            state,
            frame_pending,
            join,
        }
    }

    fn set_mode(&self, mode: PacerMode) {
        let (lock, cvar) = &*self.state;
        if let Ok(mut guard) = lock.lock() {
            if guard.0 != mode {
                let was_idle = guard.0 == PacerMode::Idle;
                guard.0 = mode;
                if mode != PacerMode::Idle {
                    if was_idle {
                        self.frame_pending.store(false, Ordering::Release);
                    }
                    cvar.notify_one();
                }
            }
        }
    }

    fn clear_pending(&self) {
        self.frame_pending.store(false, Ordering::Release);
    }
}

impl Drop for VsyncPacer {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.state;
        if let Ok(mut guard) = lock.lock() {
            guard.0 = PacerMode::Idle;
            guard.1 = true;
            cvar.notify_all();
        }
        if let Some(h) = self.join.take() {
            let _ = h.join();
        }
    }
}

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
    dragging_controls_slider: Option<(BsRect, ControlsSliderKind)>,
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
    display_suite: DisplaySuiteConfig,
    wallpaper_engine: WallpaperEngine,
    window_mgr: WindowManager,
    monitor_fader: MonitorFader,
    clipboard_mgr: ClipboardManager,
    live_tools: LiveToolsManager,
    plugins: PluginRegistry,
    ctl_server: CtlPipeServer,
    clip_hotkey_registered: bool,
    apps: Vec<AppEntry>,
    app_dock_order: Vec<String>,
    tray_rebroadcast_done: bool,
    search_index: SearchIndex,
    bg_index_rx: Option<mpsc::Receiver<Vec<SearchItem>>>,
    launcher: Option<LauncherWindow>,
    studio: Option<StudioWindow>,
    onboarding: Option<OnboardingWindow>,
    onboarding_pre_backup_cfg: Option<HostConfig>,
    onboarding_highlight: Option<(u32, f32)>,
    onboarding_sweep_t: f32,
    onboarding_sweep_active: bool,
    preview_popup: Option<WindowPreviewPopup>,
    context_menu: Option<GlassContextMenu>,
    active_alert: Option<PillAlert>,
    alert_copied_until: Option<Instant>,
    ai_popover_open: bool,
    ai_pop_spring: UiSpring,
    perf_popover_open: bool,
    perf_pop_spring: UiSpring,
    perf_tab: PerfTab,
    top_apps: Vec<TopResourceApp>,
    tray_popover_bar_idx: Option<usize>,
    tray_pop_last_bar_idx: usize,
    tray_pop_spring: UiSpring,
    tray_customize_mode: bool,
    tray_customize_scroll: usize,
    quick_settings: QuickSettingsController,
    calendar_hub: CalendarAndTodoHub,
    controls_popover_bar_idx: Option<usize>,
    controls_pop_last_bar_idx: usize,
    controls_pop_spring: UiSpring,
    controls_audio_list_open: bool,
    cal_week_offset: i32,
    cal_selected_date: CalDate,
    pill_input_focus: PillInputFocus,
    pill_input_text: String,
    pill_input_bar_idx: Option<usize>,
    power_menu_open: bool,
    power_menu_spring: UiSpring,
    power_confirm: Option<PowerMenuAction>,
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
    last_audio_eq_tick: Instant,
    idle_since: Option<Instant>,
    last_apps_refresh: Instant,
    last_audio_refresh: Instant,
    config_dirty_since: Option<Instant>,
    anim_timer_active: bool,
    vsync_pacer: VsyncPacer,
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
    // Subcommand dispatch for `bloodshard ctl <cmd> ...` and `bloodshard mcp` (AI stdio MCP server)
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(first) = raw_args.first() {
        if first.eq_ignore_ascii_case("ctl") {
            attach_parent_console();
            let code = run_ctl_cli(&raw_args[1..]);
            std::process::exit(code);
        }
        if first.eq_ignore_ascii_case("mcp") {
            attach_parent_console();
            let code = run_mcp_stdio_server();
            std::process::exit(code);
        }
    }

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

fn sync_clip_hotkey(hwnd: HWND, enabled: bool, currently_reg: &mut bool) {
    if enabled && !*currently_reg {
        unsafe {
            let ok = RegisterHotKey(
                hwnd,
                HOTKEY_CLIP_ID,
                HOT_KEY_MODIFIERS((MOD_WIN | MOD_NOREPEAT).0),
                0x56, // VK_V
            )
            .is_ok();
            *currently_reg = ok;
        }
    } else if !enabled && *currently_reg {
        unsafe {
            let _ = UnregisterHotKey(hwnd, HOTKEY_CLIP_ID);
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
        dragging_controls_slider: None,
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
    let should_launch_onboarding = cli.run_setup
        || (!cfg_store.config.onboarding_completed
            && !cli.expand_pill
            && !cli.open_launcher
            && !cli.open_studio
            && !cli.open_controls
            && !cli.open_power_menu
            && !cli.open_preview
            && !cli.open_context_menu);
    // On a true fresh install, keep Windows taskbar visible during setup until user chooses on Stage 4!
    let defer_taskbar_for_fresh_setup =
        should_launch_onboarding && !cfg_store.config.onboarding_completed;
    let replacing_taskbar =
        !cli.try_mode && cfg_store.config.replace_taskbar && !defer_taskbar_for_fresh_setup;
    let taskbar_guard = if replacing_taskbar {
        Some(TaskbarGuard::activate_with_options(
            cfg_store.config.full_height_windows,
        ))
    } else {
        None
    };
    let reduced_motion = cfg_store
        .config
        .effective_reduced_motion(query_os_reduced_motion());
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
    let display_suite = DisplaySuiteConfig::load_or_default();
    let wallpaper_engine = WallpaperEngine::new();
    let window_mgr = WindowManager::start(
        controller_hwnd,
        WM_APP_WIN_SNAP,
        WM_APP_WIN_SHOW,
        WM_APP_WIN_FG,
    );
    let monitor_fader = MonitorFader::new();
    let clipboard_mgr = ClipboardManager::start(
        controller_hwnd,
        cfg_store.config.clipboard_history_enabled,
    );
    let live_tools = LiveToolsManager::new(
        controller_hwnd,
        WM_APP_LIVE_TOOL,
        cfg_store.config.live_search_tools_enabled,
    );
    let plugins = PluginRegistry::new();
    let ctl_server = CtlPipeServer::start(controller_hwnd, WM_APP_CTL_CMD);
    let mut clip_hotkey_registered = false;
    sync_clip_hotkey(
        controller_hwnd,
        cfg_store.config.clipboard_win_v_hotkey,
        &mut clip_hotkey_registered,
    );
    unsafe {
        let _ = WTSRegisterSessionNotification(controller_hwnd, NOTIFY_FOR_THIS_SESSION);
    }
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

    let mut search_index = SearchIndex::new();
    search_index.merge_extension_items(plugins.to_search_items());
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
        Some(3) => HomePanelTab::Todo,
        _ => HomePanelTab::SoundSuite,
    };
    let mut quick_settings = QuickSettingsController::new();
    quick_settings.refresh(cfg_store.config.controls_second_slider == CONTROLS_SLIDER2_BRIGHTNESS);
    let calendar_hub = CalendarAndTodoHub::load(&cfg_store.config.calendar_ics_url);
    let init_cal_date = current_local_date();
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
        display_suite,
        wallpaper_engine,
        window_mgr,
        monitor_fader,
        clipboard_mgr,
        live_tools,
        plugins,
        ctl_server,
        clip_hotkey_registered,
        apps,
        app_dock_order: Vec::new(),
        tray_rebroadcast_done: false,
        search_index,
        bg_index_rx: None,
        launcher: None,
        studio: None,
        onboarding: None,
        onboarding_pre_backup_cfg: None,
        onboarding_highlight: None,
        onboarding_sweep_t: 0.0,
        onboarding_sweep_active: false,
        preview_popup: None,
        context_menu: None,
        active_alert: None,
        alert_copied_until: None,
        ai_popover_open: cli.open_ai_popover,
        ai_pop_spring: UiSpring::new(if cli.open_ai_popover { 1.0 } else { 0.0 }),
        perf_popover_open: cli.open_perf_popover,
        perf_pop_spring: UiSpring::new(if cli.open_perf_popover { 1.0 } else { 0.0 }),
        perf_tab: init_perf_tab,
        top_apps: init_top_apps,
        tray_popover_bar_idx: if cli.open_tray_popover { Some(0) } else { None },
        tray_pop_last_bar_idx: 0,
        tray_pop_spring: UiSpring::new(if cli.open_tray_popover { 1.0 } else { 0.0 }),
        tray_customize_mode: cli.open_tray_customize,
        tray_customize_scroll: 0,
        quick_settings,
        calendar_hub,
        controls_popover_bar_idx: if cli.open_controls { Some(0) } else { None },
        controls_pop_last_bar_idx: 0,
        controls_pop_spring: UiSpring::new(if cli.open_controls { 1.0 } else { 0.0 }),
        controls_audio_list_open: false,
        cal_week_offset: 0,
        cal_selected_date: init_cal_date,
        pill_input_focus: PillInputFocus::None,
        pill_input_text: String::new(),
        pill_input_bar_idx: None,
        power_menu_open: cli.open_power_menu,
        power_menu_spring: UiSpring::new(if cli.open_power_menu { 1.0 } else { 0.0 }),
        power_confirm: None,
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
        last_audio_eq_tick: Instant::now(),
        idle_since: None,
        last_apps_refresh: Instant::now(),
        last_audio_refresh: Instant::now(),
        config_dirty_since: None,
        anim_timer_active: false,
        vsync_pacer: VsyncPacer::start(controller_hwnd, WM_APP_VSYNC_TICK),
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

    if cli.expand_pill || cli.open_controls {
        state.audio.refresh_full();
        state.quick_settings.refresh(
            state.cfg_store.config.controls_second_slider == CONTROLS_SLIDER2_BRIGHTNESS,
        );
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
    if should_launch_onboarding {
        state.open_onboarding_ui(cli.setup_step.unwrap_or(0), cli.setup_step.is_some());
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
            if let Some(ref mut prev) = state.preview_popup {
                prev.snap_open_for_cli(&state.gfx, &state.master_core, &state.cfg_store.config);
            }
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
            if let Some(ref mut menu) = state.context_menu {
                menu.snap_open_for_cli(&state.gfx, &state.master_core, &state.cfg_store.config);
            }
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

    fn update_click_through_region(&mut self, edit_mode: bool, suspend_for_anim: bool) {
        let scale = self.dpi_scale();
        // NEVER churn GDI SetWindowRgn per-frame mid-animation — WM_NCHITTEST already handles exact
        // pixel-perfect click-through, and suspending GDI region rebuilds prevents synchronous DWM
        // clip-tree stalls during 180Hz Pill/Popover springs!
        if (edit_mode && !self.bar_pos.is_vertical()) || suspend_for_anim {
            let w_px = (self.surface_w_dip * scale).round() as i32;
            let h_px = (self.surface_h_dip * scale).round() as i32;
            let sig = vec![(0, 0, w_px, h_px)];
            if sig != self.last_region_sig {
                self.last_region_sig = sig;
                unsafe {
                    let _ = SetWindowRgn(self.hwnd, HRGN::default(), false);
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

            // Include expanded Sound Suite, System Tray Overflow, Performance Popover, AI Limits Popover, Controls Flyout, OR Living Pill Banner
            for extra in [
                self.hit_map.home_panel_rect,
                self.hit_map.tray_popover_rect,
                self.hit_map.perf_popover_rect,
                self.hit_map.ai_popover_rect,
                self.hit_map.controls_popover_rect,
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
            let _ = SetWindowRgn(self.hwnd, combined, false);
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
        if let Some(h) = self.onboarding.as_ref().and_then(|o| o.hwnd()) {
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

    /// True ONLY when a burst/interactive spring (Search, Central Pill, Context Menus, Window
    /// Previews, Popovers, Studio, or Pill Alert expand) is actively in flight — runs at full
    /// unlocked 180Hz/240Hz DWM VBlank and defers 1Hz housekeeping so nothing ever hitches!
    /// Explicitly excludes ambient audio equalizer so music/Twitch NEVER spins 180Hz!
    fn has_interactive_animation(&self) -> bool {
        if self
            .launcher
            .as_ref()
            .map(|l| l.is_animating(&self.master_core))
            .unwrap_or(false)
        {
            return true;
        }
        let st_studio = self.master_core.studio_get_state();
        if (st_studio.open != 0 && st_studio.open_progress < 0.996)
            || (st_studio.open == 0 && st_studio.open_progress > 0.004)
        {
            return true;
        }
        let pe = self.master_core.pill_get_event_state();
        if (pe.active != 0 && pe.expand_progress < 0.996)
            || (pe.active == 0 && pe.expand_progress > 0.004)
        {
            return true;
        }
        if self
            .context_menu
            .as_ref()
            .map(|m| m.is_animating())
            .unwrap_or(false)
        {
            return true;
        }
        if self
            .preview_popup
            .as_ref()
            .map(|p| p.is_animating())
            .unwrap_or(false)
        {
            return true;
        }
        if self
            .studio
            .as_ref()
            .map(|s| s.is_preview_animating())
            .unwrap_or(false)
        {
            return true;
        }
        if self
            .onboarding
            .as_ref()
            .map(|o| o.has_burst_animation())
            .unwrap_or(false)
            || self.onboarding_highlight.is_some()
            || self.onboarding_sweep_active
        {
            return true;
        }
        if !self.perf_pop_spring.is_settled()
            || !self.tray_pop_spring.is_settled()
            || !self.ai_pop_spring.is_settled()
            || !self.controls_pop_spring.is_settled()
            || !self.power_menu_spring.is_settled()
        {
            return true;
        }
        if self.edit_mode_active {
            return false;
        }
        self.bars.iter().any(|b| {
            let p = b.core.get_pill();
            (p.is_open != 0 && p.open_t < 0.996) || (p.is_open == 0 && p.open_t > 0.004)
        })
    }

    fn desired_pacer_mode(&self) -> PacerMode {
        if self.has_interactive_animation() {
            return PacerMode::FullRefresh;
        }
        if self.edit_mode_active {
            return PacerMode::Idle;
        }
        // Mouse hovering over a bar (dock icon lift / shard hover) runs at full 180Hz too!
        if self.bars.iter().any(|b| b.hover_dip.is_some() && b.core.is_animating()) {
            return PacerMode::FullRefresh;
        }
        if self.any_animating() {
            PacerMode::AmbientEq
        } else {
            PacerMode::Idle
        }
    }

    fn any_animating(&self) -> bool {
        if self.has_interactive_animation() {
            return true;
        }
        if self
            .onboarding
            .as_ref()
            .map(|o| o.is_animating())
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
        let mode = self.desired_pacer_mode();
        let want = mode != PacerMode::Idle;
        self.vsync_pacer.set_mode(mode);
        if want && !self.anim_timer_active {
            self.last_tick = Instant::now();
            self.idle_since = None;
            self.anim_timer_active = true;
        } else if !want && self.anim_timer_active {
            self.anim_timer_active = false;
            self.idle_since = Some(Instant::now());
            // Tighten GDI click-through regions cleanly once springs settle (zero mid-flight churn!)
            for bar in &mut self.bars {
                bar.update_click_through_region(self.edit_mode_active, false);
            }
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

        let popover_anim = !self.perf_pop_spring.is_settled()
            || !self.tray_pop_spring.is_settled()
            || !self.ai_pop_spring.is_settled()
            || !self.controls_pop_spring.is_settled()
            || !self.power_menu_spring.is_settled();

        if let Some(bar) = self.bars.get_mut(idx) {
            let mon_pos = cfg.effective_position_for_monitor(bar.monitor.index);
            let mon_mask = cfg.effective_shards_for_monitor(bar.monitor.index);
            bar.ensure_surface_matches_bounds(mon_pos, self.replacing_taskbar);
            let audio_render = bar.core.get_audio_render();
            let net_render = bar.core.get_network_render();
            let pill_event = bar.core.pill_get_event_state();
            let edit_state = if self.edit_mode_active {
                bar.core.edit_get_state()
            } else {
                BsEditState::default()
            };
            let mut guides = Vec::new();
            let mut overrides = Vec::new();
            if self.edit_mode_active {
                for gi in 0..edit_state.guide_count.min(BS_MAX_SNAP_GUIDES) {
                    if let Some(g) = bar.core.edit_get_guide(gi) {
                        guides.push(g);
                    }
                }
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
            }

            let fctx = FrameContext {
                apps: &self.apps,
                media: &media_snap,
                telemetry_raw: &self.telemetry.latest,
                perf_history: &self.telemetry.history,
                top_apps: &self.top_apps,
                perf_popover_open: (self.perf_popover_open || self.perf_pop_spring.position > 0.01)
                    && idx == 0,
                perf_pop_t: self.perf_pop_spring.position.clamp(0.0, 1.0),
                perf_tab: self.perf_tab,
                tray_entries: self.tray_mgr.entries(),
                tray_popover_open: (self.tray_popover_bar_idx == Some(idx))
                    || (self.tray_pop_spring.position > 0.01 && self.tray_pop_last_bar_idx == idx),
                tray_pop_t: self.tray_pop_spring.position.clamp(0.0, 1.0),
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
                ai_popover_open: (self.ai_popover_open || self.ai_pop_spring.position > 0.01)
                    && idx == 0,
                ai_pop_t: self.ai_pop_spring.position.clamp(0.0, 1.0),
                show_controls_shard: mon_mask.controls,
                controls_popover_open: (self.controls_popover_bar_idx == Some(idx))
                    || (self.controls_pop_spring.position > 0.01
                        && self.controls_pop_last_bar_idx == idx),
                controls_pop_t: self.controls_pop_spring.position.clamp(0.0, 1.0),
                controls_audio_list_open: self.controls_audio_list_open,
                quick_settings: self.quick_settings.snapshot(),
                oled_dimmer_enabled: self.display_suite.monitor_fade.enabled,
                oled_dimmer_opacity_pct: self.display_suite.monitor_fade.opacity_pct,
                calendar_hub: &self.calendar_hub,
                cal_week_offset: self.cal_week_offset,
                cal_selected_date: self.cal_selected_date,
                pill_input_focus: self.pill_input_focus,
                pill_input_text: &self.pill_input_text,
                power_menu_open: self.power_menu_open,
                power_menu_t: self.power_menu_spring.position.clamp(0.0, 1.0),
                power_confirm: self.power_confirm,
                onboarding_empty_beacon: idx == 0
                    && self
                        .onboarding
                        .as_ref()
                        .map(|o| o.show_empty_bar_beacon())
                        .unwrap_or(false),
                onboarding_highlight: self.onboarding_highlight,
                onboarding_sweep_t: if self.onboarding_sweep_active {
                    self.onboarding_sweep_t
                } else {
                    0.0
                },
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
            let bar_in_motion = popover_anim || bar.core.is_animating();
            bar.update_click_through_region(self.edit_mode_active, bar_in_motion);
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
            || self.controls_popover_bar_idx.is_some()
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
            && !self.cfg_store.cli.open_ai_popover
            && !self.cfg_store.cli.open_controls;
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
        let (k, c) = self.cfg_store.config.effective_spring_params();
        if self.perf_popover_open {
            self.perf_popover_open = false;
            self.perf_pop_spring.set_params(k, c);
            self.perf_pop_spring.target = 0.0;
            changed = true;
        }
        if self.ai_popover_open {
            self.ai_popover_open = false;
            self.ai_pop_spring.set_params(k, c);
            self.ai_pop_spring.target = 0.0;
            changed = true;
        }
        if self.tray_popover_bar_idx.is_some() {
            self.tray_popover_bar_idx = None;
            self.tray_customize_mode = false;
            self.tray_customize_scroll = 0;
            self.tray_pop_spring.set_params(k, c);
            self.tray_pop_spring.target = 0.0;
            changed = true;
        }
        if self.controls_popover_bar_idx.is_some() {
            self.controls_popover_bar_idx = None;
            self.controls_audio_list_open = false;
            self.controls_pop_spring.set_params(k, c);
            self.controls_pop_spring.target = 0.0;
            changed = true;
        }
        self.blur_pill_input();
        if self.power_menu_open || self.power_menu_spring.position > 0.01 {
            self.power_menu_open = false;
            self.power_confirm = None;
            self.power_menu_spring.set_params(k, c);
            self.power_menu_spring.target = 0.0;
            changed = true;
        }
        for bar in &mut self.bars {
            if bar.core.get_pill().is_open != 0 {
                bar.core.toggle_pill();
                changed = true;
            }
        }
        if changed {
            self.last_tick = Instant::now();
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
            self.onboarding.as_ref().filter(|o| o.is_open()).and_then(|o| o.hwnd()),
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
                || hm.controls_popover_rect.map(|r| rect_contains(r, lx, ly)).unwrap_or(false)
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
        let (k, c) = self.cfg_store.config.effective_spring_params();
        self.ai_popover_open = !self.ai_popover_open;
        self.ai_pop_spring.set_params(k, c);
        if self.ai_popover_open {
            self.perf_popover_open = false;
            self.perf_pop_spring.snap(0.0);
            self.tray_popover_bar_idx = None;
            self.tray_pop_spring.snap(0.0);
            self.controls_popover_bar_idx = None;
            self.controls_pop_spring.snap(0.0);
            self.controls_audio_list_open = false;
            self.blur_pill_input();
            self.ai_pop_spring.target = 1.0;
            self.ai_pop_spring.impulse(1.8);
            self.ai_pop_spring.step(1.0 / 120.0);
            // Close expanded Home Panel if open so popovers don't overlap
            for bar in &mut self.bars {
                if bar.core.get_pill().is_open != 0 {
                    bar.core.toggle_pill();
                }
            }
            self.bring_bar_to_top(0);
        } else {
            self.ai_pop_spring.target = 0.0;
        }
        self.last_tick = Instant::now();
        self.render_all_bars();
        self.sync_anim_timer();
    }

    fn toggle_perf_popover(&mut self, tab: PerfTab) {
        self.close_context_menu();
        self.close_preview_popup();
        let (k, c) = self.cfg_store.config.effective_spring_params();
        self.perf_pop_spring.set_params(k, c);
        if self.perf_popover_open && self.perf_tab == tab {
            self.perf_popover_open = false;
            self.perf_pop_spring.target = 0.0;
        } else {
            let was_open = self.perf_popover_open;
            self.perf_tab = tab;
            self.perf_popover_open = true;
            self.ai_popover_open = false;
            self.ai_pop_spring.snap(0.0);
            self.tray_popover_bar_idx = None;
            self.tray_pop_spring.snap(0.0);
            self.controls_popover_bar_idx = None;
            self.controls_pop_spring.snap(0.0);
            self.controls_audio_list_open = false;
            self.blur_pill_input();
            self.perf_pop_spring.target = 1.0;
            if !was_open {
                self.perf_pop_spring.impulse(1.8);
                self.perf_pop_spring.step(1.0 / 120.0);
            }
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
        self.last_tick = Instant::now();
        self.render_all_bars();
        self.sync_anim_timer();
    }

    fn toggle_tray_popover(&mut self, bar_idx: usize) {
        self.close_context_menu();
        self.close_preview_popup();
        let (k, c) = self.cfg_store.config.effective_spring_params();
        self.tray_pop_spring.set_params(k, c);
        if self.tray_popover_bar_idx == Some(bar_idx) {
            self.tray_popover_bar_idx = None;
            self.tray_customize_mode = false;
            self.tray_customize_scroll = 0;
            self.tray_pop_spring.target = 0.0;
        } else {
            self.tray_popover_bar_idx = Some(bar_idx);
            self.tray_pop_last_bar_idx = bar_idx;
            self.tray_customize_mode = false;
            self.tray_customize_scroll = 0;
            self.perf_popover_open = false;
            self.perf_pop_spring.snap(0.0);
            self.ai_popover_open = false;
            self.ai_pop_spring.snap(0.0);
            self.controls_popover_bar_idx = None;
            self.controls_pop_spring.snap(0.0);
            self.controls_audio_list_open = false;
            self.blur_pill_input();
            self.tray_pop_spring.snap(0.0);
            self.tray_pop_spring.target = 1.0;
            self.tray_pop_spring.impulse(1.8);
            self.tray_pop_spring.step(1.0 / 120.0);
            for bar in &mut self.bars {
                if bar.core.get_pill().is_open != 0 {
                    bar.core.toggle_pill();
                }
            }
            self.tray_mgr.poll_and_prune(false);
            self.sync_tray_to_bars();
            self.bring_bar_to_top(bar_idx);
        }
        self.last_tick = Instant::now();
        self.render_all_bars();
        self.sync_anim_timer();
    }

    fn toggle_controls_popover(&mut self, bar_idx: usize) {
        self.close_context_menu();
        self.close_preview_popup();
        self.blur_pill_input();
        let (k, c) = self.cfg_store.config.effective_spring_params();
        self.controls_pop_spring.set_params(k, c);
        if self.controls_popover_bar_idx == Some(bar_idx) {
            self.controls_popover_bar_idx = None;
            self.controls_audio_list_open = false;
            self.controls_pop_spring.target = 0.0;
        } else {
            self.controls_popover_bar_idx = Some(bar_idx);
            self.controls_pop_last_bar_idx = bar_idx;
            self.controls_audio_list_open = false;
            self.perf_popover_open = false;
            self.perf_pop_spring.snap(0.0);
            self.ai_popover_open = false;
            self.ai_pop_spring.snap(0.0);
            self.tray_popover_bar_idx = None;
            self.tray_pop_spring.snap(0.0);
            self.tray_customize_mode = false;
            self.controls_pop_spring.snap(0.0);
            self.controls_pop_spring.target = 1.0;
            self.controls_pop_spring.impulse(1.8);
            self.controls_pop_spring.step(1.0 / 120.0);
            for bar in &mut self.bars {
                if bar.core.get_pill().is_open != 0 {
                    bar.core.toggle_pill();
                }
            }
            self.quick_settings.refresh(
                self.cfg_store.config.controls_second_slider == CONTROLS_SLIDER2_BRIGHTNESS,
            );
            self.audio.refresh_full();
            self.sync_audio_to_cores();
            self.bring_bar_to_top(bar_idx);
        }
        self.last_tick = Instant::now();
        self.render_all_bars();
        self.sync_anim_timer();
    }

    fn set_pill_input_focus(&mut self, bar_idx: usize, focus: PillInputFocus) {
        if focus == PillInputFocus::None {
            self.blur_pill_input();
            return;
        }
        if self.pill_input_focus != focus {
            self.pill_input_text.clear();
        }
        self.pill_input_focus = focus;
        if let Some(prev_idx) = self.pill_input_bar_idx {
            if prev_idx != bar_idx {
                self.restore_bar_noactivate(prev_idx);
            }
        }
        self.pill_input_bar_idx = Some(bar_idx);
        if let Some(bar) = self.bars.get(bar_idx) {
            unsafe {
                let mut ex = GetWindowLongPtrW(bar.hwnd, GWL_EXSTYLE) as u32;
                ex &= !WS_EX_NOACTIVATE.0;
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
                let _ = SetForegroundWindow(bar.hwnd);
                let _ = SetFocus(bar.hwnd);
            }
        }
        self.render_all_bars();
    }

    fn restore_bar_noactivate(&self, bar_idx: usize) {
        if self.edit_mode_active {
            return;
        }
        if let Some(bar) = self.bars.get(bar_idx) {
            unsafe {
                let mut ex = GetWindowLongPtrW(bar.hwnd, GWL_EXSTYLE) as u32;
                ex |= WS_EX_NOACTIVATE.0;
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
    }

    fn blur_pill_input(&mut self) {
        if self.pill_input_focus == PillInputFocus::None && self.pill_input_bar_idx.is_none() {
            return;
        }
        self.pill_input_focus = PillInputFocus::None;
        if let Some(prev_idx) = self.pill_input_bar_idx.take() {
            self.restore_bar_noactivate(prev_idx);
        }
    }

    fn handle_controls_action(&mut self, act: ControlsHitAction) {
        match act {
            ControlsHitAction::OpenNetwork => {
                self.quick_settings.open_network_settings();
                self.close_all_bar_popovers();
            }
            ControlsHitAction::OpenBluetooth => {
                self.quick_settings.open_bluetooth_settings();
                self.close_all_bar_popovers();
            }
            ControlsHitAction::ToggleAudioList => {
                self.controls_audio_list_open = !self.controls_audio_list_open;
                if self.controls_audio_list_open {
                    self.audio.refresh_full();
                    self.sync_audio_to_cores();
                }
                self.render_all_bars();
            }
            ControlsHitAction::SwitchAudioDevice(dev_id) => {
                self.handle_home_button_action(0, HomeHitAction::SwitchAudioDevice(dev_id));
            }
            ControlsHitAction::CyclePowerPlan => {
                let plan = self.quick_settings.cycle_power_plan();
                self.render_all_bars();
                self.push_pill_alert(PillAlert {
                    kind: PillAlertKind::AudioToast,
                    title: format!("Power Plan → {}", plan.label()),
                    subtitle: "Active Windows power scheme updated".to_string(),
                    status: "info".to_string(),
                    focus_window: String::new(),
                    file_path: None,
                    ttl_secs: 3.0,
                    thumb_w: 0,
                    thumb_h: 0,
                    thumb_pbgra: Vec::new(),
                });
            }
            ControlsHitAction::ToggleMasterMute => {
                let cur_muted = self.audio.snapshot().master_muted;
                self.audio
                    .set_master_volume(if cur_muted { 0.65 } else { 0.0 });
                self.audio.refresh_full();
                self.sync_audio_to_cores();
                self.render_all_bars();
            }
            ControlsHitAction::ToggleTheme => {
                self.handle_home_button_action(0, HomeHitAction::ToggleTheme);
            }
            ControlsHitAction::ToggleOledDimmer => {
                self.handle_host_command(HostCommand::ToggleMonitorDimmer(None));
                self.render_all_bars();
            }
            ControlsHitAction::CaptureSnip => {
                self.close_all_bar_popovers();
                self.monitors = enumerate_monitors();
                let mon = active_monitor(&self.monitors).clone();
                if let Some(alert) = self.stash.capture_active_monitor(mon.rc_monitor) {
                    self.stash_items = list_recent_stash(8);
                    self.push_pill_alert(alert);
                }
            }
            ControlsHitAction::ColorPicker => {
                if let Some((r, g, b, hex)) = QuickSettingsController::sample_cursor_color() {
                    write_clipboard_unicode(self.controller_hwnd, &hex);
                    self.push_pill_alert(PillAlert {
                        kind: PillAlertKind::AudioToast,
                        title: format!("Copied Color {hex}"),
                        subtitle: format!("RGB({r}, {g}, {b}) sampled at cursor"),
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
            ControlsHitAction::OpenNightLight => {
                self.quick_settings.open_night_light_settings();
                self.close_all_bar_popovers();
            }
            ControlsHitAction::ToggleMicMute => {
                self.audio.toggle_mic_mute();
                self.sync_audio_to_cores();
                self.render_all_bars();
            }
            ControlsHitAction::ToggleSoloComms => {
                let fg_pid = get_foreground_pid();
                self.audio.toggle_solo_comms(fg_pid);
                self.sync_audio_to_cores();
                self.render_all_bars();
            }
            ControlsHitAction::OpenDisplayCast => {
                self.quick_settings.open_display_cast();
                self.close_all_bar_popovers();
            }
            ControlsHitAction::LockPc => {
                self.close_all_bar_popovers();
                self.quick_settings.lock_workstation();
            }
            ControlsHitAction::OpenStudio => {
                self.close_all_bar_popovers();
                self.open_studio_ui(None);
            }
            ControlsHitAction::SleepPc => {
                self.close_all_bar_popovers();
                self.quick_settings.sleep_pc();
            }
        }
    }

    fn apply_controls_slider_drag(
        &mut self,
        sl_rect: BsRect,
        kind: ControlsSliderKind,
        x_dip: f32,
    ) {
        let frac = ((x_dip - sl_rect.x) / sl_rect.w.max(1.0)).clamp(0.0, 1.0);
        match kind {
            ControlsSliderKind::MasterVolume => {
                self.audio.set_master_volume(frac);
                self.sync_audio_to_cores();
            }
            ControlsSliderKind::OledDimmerOpacity => {
                let pct = (10.0 + frac * 80.0).round().clamp(10.0, 90.0) as u8;
                self.display_suite.monitor_fade.opacity_pct = pct;
                self.display_suite.monitor_fade.enabled = true;
                self.monitor_fader.sync(
                    &self.monitors,
                    &self.display_suite.monitor_fade,
                    &self.last_game_focus,
                );
            }
            ControlsSliderKind::MonitorBrightness => {
                let pct = (frac * 100.0).round().clamp(0.0, 100.0) as u32;
                let _ = self.quick_settings.set_brightness(pct);
            }
        }
        self.render_all_bars();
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
        self.last_tick = Instant::now();
        self.sync_preview_timer();
        self.sync_anim_timer();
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
            || self.studio.as_ref().map(|s| s.is_open()).unwrap_or(false)
            || self.onboarding.is_some();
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
            || self.tray_popover_bar_idx.is_some()
            || self.controls_popover_bar_idx.is_some()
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
            self.controls_popover_bar_idx = None;
            self.controls_audio_list_open = false;
            self.blur_pill_input();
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
        let os_reduced = query_os_reduced_motion();
        let reduced = self.cfg_store.config.effective_reduced_motion(os_reduced);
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
        self.calendar_hub
            .set_ics_url(&self.cfg_store.config.calendar_ics_url);
        if self.controls_popover_bar_idx.is_some()
            && self.cfg_store.config.controls_second_slider == CONTROLS_SLIDER2_BRIGHTNESS
        {
            self.quick_settings.refresh(true);
        }

        if self.cfg_store.config.launcher_hotkey != old_hk {
            register_search_hotkey(self.controller_hwnd, self.cfg_store.config.launcher_hotkey);
            self.registered_hotkey = self.cfg_store.config.launcher_hotkey;
        }
        sync_prtsc_hotkey(
            self.controller_hwnd,
            self.cfg_store.config.single_monitor_prtsc,
            &mut self.prtsc_registered,
        );
        sync_clip_hotkey(
            self.controller_hwnd,
            self.cfg_store.config.clipboard_win_v_hotkey,
            &mut self.clip_hotkey_registered,
        );
        self.clipboard_mgr
            .set_enabled(self.cfg_store.config.clipboard_history_enabled);
        self.live_tools.enabled = self.cfg_store.config.live_search_tools_enabled;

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
        let reduced = self
            .cfg_store
            .config
            .effective_reduced_motion(query_os_reduced_motion());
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
                        // Re-run active query against the freshly synced items so results never drop to 0!
                        self.master_core.launcher_set_query(l.current_query());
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
        let center_pop = self.cfg_store.config.search_morph_anim == BS_SEARCH_ANIM_CENTER_POP;
        launcher.open(
            &mon,
            origin_rect,
            center_pop,
            &self.master_core,
            &mut self.search_index,
        );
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
        self.push_v1_tools_to_launcher();
        let _ = self
            .launcher
            .as_mut()
            .unwrap()
            .sync_and_render(&self.gfx, &self.master_core, &mut self.search_index);
        self.launcher.as_mut().unwrap().reveal();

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
        let live_modes = query_live_display_modes();
        studio.sync_v1_suite(
            &self.display_suite,
            &live_modes,
            self.plugins.extension_count(),
            self.plugins.plugin_count(),
        );
        let wd_active = self
            .taskbar_guard
            .as_ref()
            .map(|g| g.watchdog_active())
            .unwrap_or(false);
        studio.set_taskbar_status(self.replacing_taskbar, wd_active);
        studio.set_os_reduced_motion(query_os_reduced_motion());
        studio.open(
            &mon,
            &self.cfg_store.config,
            &self.monitors,
            &self.master_core,
        );
        if let Some(t) = tab {
            studio.set_tab(t, &self.master_core);
        }
        if self.cfg_store.cli.open_studio {
            for _ in 0..24 {
                self.master_core.tick(1.0 / 60.0);
            }
        } else {
            self.master_core.tick(1.0 / 120.0);
        }
        let _ = studio.render(&self.gfx, &self.master_core);
        self.last_tick = Instant::now();
        self.sync_anim_timer();
    }

    fn open_onboarding_ui(&mut self, start_stage: usize, snap_for_cli: bool) {
        self.close_all_bar_popovers();
        self.close_context_menu();
        self.close_preview_popup();
        if let Some(ref mut studio) = self.studio {
            if studio.is_open() {
                studio.close(&self.master_core);
            }
        }
        self.monitors = enumerate_monitors();
        let pri_mon = self
            .monitors
            .iter()
            .find(|m| m.is_primary)
            .cloned()
            .unwrap_or_else(|| self.monitors[0].clone());
        self.onboarding_pre_backup_cfg = Some(self.cfg_store.config.clone());

        if let Ok(mut ob) = OnboardingWindow::new(
            &self.gfx,
            self.controller_hwnd,
            WM_APP_OVERLAY_EVENT,
            &pri_mon,
            &self.monitors,
            &self.cfg_store.config,
            start_stage,
        ) {
            if snap_for_cli {
                ob.snap_open_for_cli();
            }
            let _ = ob.render(&self.gfx, &self.master_core);
            ob.reveal();
            self.onboarding = Some(ob);
            self.render_all_bars();
            self.last_tick = Instant::now();
            self.sync_anim_timer();
        }
    }

    fn handle_onboarding_events(&mut self, events: Vec<OnboardingEvent>) {
        for ev in events {
            match ev {
                OnboardingEvent::LivePreviewConfig {
                    mut cfg,
                    highlight_shard,
                } => {
                    // Never toggle Windows taskbar mid-wizard; apply it cleanly on Finish!
                    cfg.replace_taskbar = self.cfg_store.config.replace_taskbar;
                    if let Some(sid) = highlight_shard {
                        self.onboarding_highlight = Some((sid, 1.0));
                    }
                    self.apply_config_live(cfg, false);
                }
                OnboardingEvent::ForgeFirstShard(mut cfg) => {
                    cfg.replace_taskbar = self.cfg_store.config.replace_taskbar;
                    cfg.show_pill = true;
                    self.onboarding_highlight = Some((BS_SHARD_PILL, 1.0));
                    self.apply_config_live(cfg, false);
                }
                OnboardingEvent::SendTestPillAlert => {
                    let uname = self.cfg_store.config.user_greeting_name.clone();
                    self.push_pill_alert(PillAlert {
                        kind: PillAlertKind::AgentNotice,
                        title: format!("✦ Ready to Roll, {uname}!"),
                        subtitle: "Living Pill Bridge & Notifications are live".to_string(),
                        status: "success".to_string(),
                        focus_window: String::new(),
                        file_path: None,
                        ttl_secs: 6.0,
                        thumb_w: 0,
                        thumb_h: 0,
                        thumb_pbgra: Vec::new(),
                    });
                }
                OnboardingEvent::Finish {
                    mut cfg,
                    start_with_windows,
                    open_studio_after,
                    skipped,
                } => {
                    self.onboarding = None;
                    if skipped {
                        if let Some(mut backup) = self.onboarding_pre_backup_cfg.take() {
                            backup.onboarding_completed = true;
                            self.apply_config_live(backup, true);
                        } else {
                            cfg.onboarding_completed = true;
                            self.apply_config_live(cfg, true);
                        }
                    } else {
                        self.onboarding_pre_backup_cfg = None;
                        cfg.onboarding_completed = true;
                        let _ = set_start_with_windows(start_with_windows);
                        // Activate or restore TaskbarGuard based on the user's explicit choice!
                        if !self.cfg_store.cli.try_mode && cfg.replace_taskbar && !self.replacing_taskbar {
                            let guard = TaskbarGuard::activate_with_options(cfg.full_height_windows);
                            self.replacing_taskbar = guard.is_active();
                            self.taskbar_guard = Some(guard);
                        }
                        self.apply_config_live(cfg, true);
                        // Fire 180 Hz left-to-right celebration ripple across all forged shards!
                        self.onboarding_sweep_active = true;
                        self.onboarding_sweep_t = 0.01;
                        if open_studio_after {
                            self.open_studio_ui(None);
                        }
                    }
                    self.gfx.trim_memory();
                    self.sync_anim_timer();
                }
            }
        }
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
            HostCommand::SnapWindowZone(dir) => {
                let _ = snap_foreground_to_zone(
                    &self.master_core,
                    &self.monitors,
                    &self.cfg_store.config,
                    &self.display_suite,
                    dir,
                );
            }
            HostCommand::MoveWindowMonitor(delta) => {
                let _ = move_foreground_to_monitor(&self.monitors, delta, false);
            }
            HostCommand::CenterWindow => {
                let _ = center_foreground_window(&self.monitors);
            }
            HostCommand::ToggleWindowOnTop => {
                let _ = toggle_foreground_always_on_top();
            }
            HostCommand::ToggleWindowTransparency => {
                let _ = toggle_foreground_transparency();
            }
            HostCommand::ToggleMonitorDimmer(explicit) => {
                self.display_suite.monitor_fade.enabled =
                    explicit.unwrap_or(!self.display_suite.monitor_fade.enabled);
                let _ = self.display_suite.save();
                self.monitor_fader.sync(
                    &self.monitors,
                    &self.display_suite.monitor_fade,
                    &self.last_game_focus,
                );
                let label = if self.display_suite.monitor_fade.enabled {
                    "OLED Monitor Dimmer: ON"
                } else {
                    "OLED Monitor Dimmer: OFF"
                };
                self.push_pill_alert(PillAlert {
                    kind: PillAlertKind::AudioToast,
                    title: label.to_string(),
                    subtitle: format!(
                        "{}% opacity · never dims active games",
                        self.display_suite.monitor_fade.opacity_pct
                    ),
                    status: "info".to_string(),
                    focus_window: String::new(),
                    file_path: None,
                    ttl_secs: 3.0,
                    thumb_w: 0,
                    thumb_h: 0,
                    thumb_pbgra: Vec::new(),
                });
            }
            HostCommand::ApplyWallpapers { advance_slide } => {
                let applied = self.wallpaper_engine.apply_all(
                    &self.master_core,
                    &self.monitors,
                    &mut self.display_suite,
                    true,
                    advance_slide,
                );
                if applied {
                    self.refresh_wallpaper_tint();
                }
                self.push_pill_alert(PillAlert {
                    kind: PillAlertKind::AudioToast,
                    title: if applied {
                        "Wallpapers Applied".to_string()
                    } else {
                        "No Per-Monitor Wallpapers Configured".to_string()
                    },
                    subtitle: self.wallpaper_engine.last_status.clone(),
                    status: "info".to_string(),
                    focus_window: String::new(),
                    file_path: None,
                    ttl_secs: 3.5,
                    thumb_w: 0,
                    thumb_h: 0,
                    thumb_pbgra: Vec::new(),
                });
            }
            HostCommand::SaveWindowLayout(name) => {
                let prof = capture_window_position_profile(&name);
                let count = prof.windows.len();
                self.display_suite
                    .window_profiles
                    .retain(|p| !p.name.eq_ignore_ascii_case(&name));
                self.display_suite.window_profiles.push(prof);
                let _ = self.display_suite.save();
                self.push_pill_alert(PillAlert {
                    kind: PillAlertKind::AudioToast,
                    title: format!("Saved Layout \"{name}\""),
                    subtitle: format!("Captured {count} open windows across monitors"),
                    status: "info".to_string(),
                    focus_window: String::new(),
                    file_path: None,
                    ttl_secs: 3.5,
                    thumb_w: 0,
                    thumb_h: 0,
                    thumb_pbgra: Vec::new(),
                });
            }
            HostCommand::RestoreWindowLayout(name) => {
                let found = self
                    .display_suite
                    .window_profiles
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(&name))
                    .cloned();
                if let Some(prof) = found {
                    let count = restore_window_position_profile(&prof);
                    self.push_pill_alert(PillAlert {
                        kind: PillAlertKind::AudioToast,
                        title: format!("Restored Layout \"{}\"", prof.name),
                        subtitle: format!("Repositioned {count} open windows"),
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
            HostCommand::SaveDisplayProfile(name) => {
                let prof = capture_current_monitor_profile(&name, None);
                let count = prof.displays.len();
                self.display_suite
                    .monitor_profiles
                    .retain(|p| !p.name.eq_ignore_ascii_case(&name));
                self.display_suite.monitor_profiles.push(prof);
                let _ = self.display_suite.save();
                self.push_pill_alert(PillAlert {
                    kind: PillAlertKind::AudioToast,
                    title: format!("Saved Monitor Profile \"{name}\""),
                    subtitle: format!("Captured {count} displays (Hz, resolution & orientation)"),
                    status: "info".to_string(),
                    focus_window: String::new(),
                    file_path: None,
                    ttl_secs: 3.5,
                    thumb_w: 0,
                    thumb_h: 0,
                    thumb_pbgra: Vec::new(),
                });
            }
            HostCommand::ApplyDisplayProfile(name) => {
                let found = self
                    .display_suite
                    .monitor_profiles
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(&name))
                    .cloned();
                if let Some(prof) = found {
                    let ok = apply_display_entries(&prof.displays);
                    if ok {
                        self.display_suite.active_monitor_profile = prof.name.clone();
                        if let Some(ref wp_name) = prof.linked_wallpaper_profile {
                            if let Some(wp_prof) = self
                                .display_suite
                                .wallpaper_profiles
                                .iter()
                                .find(|w| w.name.eq_ignore_ascii_case(wp_name))
                                .cloned()
                            {
                                self.display_suite.monitor_wallpapers = wp_prof.monitors;
                                self.wallpaper_engine
                                    .schedule_guard_restore(&self.display_suite);
                            }
                        }
                        let _ = self.display_suite.save();
                    }
                    self.push_pill_alert(PillAlert {
                        kind: PillAlertKind::AudioToast,
                        title: if ok {
                            format!("Monitor Profile → {}", prof.name)
                        } else {
                            format!("Monitor Profile \"{}\" failed", prof.name)
                        },
                        subtitle: format!("{} displays configured", prof.displays.len()),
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
            HostCommand::OpenClipboardSearch => {
                self.open_launcher_ui(Some(0), Some(">clip "), None);
            }
            HostCommand::OpenSpeedtestSearch => {
                self.live_tools.trigger_speedtest_refresh();
                self.open_launcher_ui(Some(0), Some(">speed"), None);
            }
        }
    }

    fn push_v1_tools_to_launcher(&mut self) {
        let query = match self.launcher.as_ref() {
            Some(l) => l.current_query().to_string(),
            None => return,
        };
        let mut live_card = self.live_tools.resolve(&query);
        if live_card.is_none() {
            if let Some((title, term, url)) = self.plugins.match_quicklink(&query) {
                live_card = Some(BsInlineCard {
                    badge: "EXT".to_string(),
                    title: format!("{title}: {term}"),
                    subtitle: format!("{url} · Enter to copy URL"),
                    copy_value: url,
                });
            }
        }
        let clip_entries = if let Some(filter) = parse_clip_query(&query) {
            self.clipboard_mgr
                .search(filter, 12)
                .into_iter()
                .map(|e| {
                    let q = self.clipboard_mgr.is_queued(e.id);
                    (e, q)
                })
                .collect()
        } else {
            Vec::new()
        };
        let qlen = self.clipboard_mgr.queue_len();
        if let Some(ref mut l) = self.launcher {
            l.set_v1_tools_state(live_card, clip_entries, qlen);
        }
    }

    fn handle_clip_ui_action(&mut self, act: ClipUiAction) {
        match act {
            ClipUiAction::Copy { id, transform_mode } => {
                let _ = self
                    .clipboard_mgr
                    .copy_entry(id, Some(&self.master_core), transform_mode);
            }
            ClipUiAction::TogglePin(id) => {
                self.clipboard_mgr.toggle_pin(id);
            }
            ClipUiAction::ToggleQueue(id) => {
                self.clipboard_mgr.toggle_queue(id);
            }
            ClipUiAction::FlushQueue => {
                let _ = self.clipboard_mgr.flush_paste_queue("\n");
            }
            ClipUiAction::ClearUnpinned => {
                self.clipboard_mgr.clear_unpinned();
            }
        }
    }

    fn refresh_wallpaper_tint(&mut self) {
        if let Some(col) = self.wallpaper.refresh(true) {
            self.master_core.set_wallpaper_rgb(col.r, col.g, col.b);
            for bar in &mut self.bars {
                bar.core.set_wallpaper_rgb(col.r, col.g, col.b);
            }
        }
    }

    fn process_ctl_pipe_requests(&mut self) {
        while let Some(call) = self.ctl_server.try_recv() {
            let resp = self.execute_ctl_request(&call.req);
            let _ = call.reply_tx.send(resp);
        }
    }

    fn execute_ctl_request(&mut self, req: &CtlRequest) -> CtlResponse {
        let arg0 = req.args.first().map(|s| s.as_str()).unwrap_or("");
        match req.cmd.as_str() {
            "status" => {
                let mon_list: Vec<serde_json::Value> = self
                    .monitors
                    .iter()
                    .map(|m| {
                        serde_json::json!({
                            "index": m.index,
                            "name": m.name,
                            "width": m.monitor_width_px(),
                            "height": m.monitor_height_px(),
                            "primary": m.is_primary,
                        })
                    })
                    .collect();
                let data = serde_json::json!({
                    "version": APP_VERSION,
                    "abi_version": BS_ABI_VERSION,
                    "theme": match self.cfg_store.config.theme {
                        ThemeMode::Dark => "dark",
                        ThemeMode::Light => "light",
                    },
                    "accent": format!(
                        "#{:02X}{:02X}{:02X}",
                        self.cfg_store.config.accent_r,
                        self.cfg_store.config.accent_g,
                        self.cfg_store.config.accent_b
                    ),
                    "active_profile": self.profile_store.active_profile(),
                    "monitors": mon_list,
                    "bars_active": self.bars.len(),
                    "replacing_taskbar": self.replacing_taskbar,
                    "oled_dimmer_enabled": self.display_suite.monitor_fade.enabled,
                    "magnetic_window_snap": self.display_suite.window_snap.enabled,
                    "clipboard_entries": self.clipboard_mgr.entries().len(),
                    "extensions_loaded": self.plugins.extension_count(),
                    "plugins_loaded": self.plugins.plugin_count(),
                    "pipe": self.ctl_server.pipe_name,
                });
                CtlResponse {
                    ok: true,
                    message: format!("BloodShard v{APP_VERSION} running"),
                    data: Some(data),
                }
            }
            "theme" => {
                let mut cfg = self.cfg_store.config.clone();
                cfg.theme = if arg0.eq_ignore_ascii_case("light") {
                    ThemeMode::Light
                } else {
                    ThemeMode::Dark
                };
                self.apply_config_live(cfg, true);
                CtlResponse {
                    ok: true,
                    message: format!("Theme switched to {arg0}"),
                    data: None,
                }
            }
            "accent" => {
                let hex = arg0.trim().trim_start_matches('#');
                if hex.len() == 6 {
                    if let (Ok(r), Ok(g), Ok(b)) = (
                        u8::from_str_radix(&hex[0..2], 16),
                        u8::from_str_radix(&hex[2..4], 16),
                        u8::from_str_radix(&hex[4..6], 16),
                    ) {
                        self.handle_host_command(HostCommand::ApplyAccent(r, g, b));
                        return CtlResponse {
                            ok: true,
                            message: format!("Applied accent #{:02X}{:02X}{:02X}", r, g, b),
                            data: None,
                        };
                    }
                }
                CtlResponse {
                    ok: false,
                    message: "Expected #RRGGBB hex color".to_string(),
                    data: None,
                }
            }
            "profile" => {
                if arg0.is_empty() {
                    return CtlResponse {
                        ok: false,
                        message: "Missing profile name".to_string(),
                        data: None,
                    };
                }
                self.handle_host_command(HostCommand::SwitchProfile(arg0.to_string()));
                CtlResponse {
                    ok: true,
                    message: format!("Switched profile to {arg0}"),
                    data: None,
                }
            }
            "display-profile" => {
                if arg0.is_empty() {
                    return CtlResponse {
                        ok: false,
                        message: "Missing display profile name".to_string(),
                        data: None,
                    };
                }
                self.handle_host_command(HostCommand::ApplyDisplayProfile(arg0.to_string()));
                CtlResponse {
                    ok: true,
                    message: format!("Applied display profile {arg0}"),
                    data: None,
                }
            }
            "wallpaper-apply" => {
                self.handle_host_command(HostCommand::ApplyWallpapers {
                    advance_slide: false,
                });
                CtlResponse {
                    ok: true,
                    message: self.wallpaper_engine.last_status.clone(),
                    data: None,
                }
            }
            "wallpaper-next" => {
                self.handle_host_command(HostCommand::ApplyWallpapers {
                    advance_slide: true,
                });
                CtlResponse {
                    ok: true,
                    message: self.wallpaper_engine.last_status.clone(),
                    data: None,
                }
            }
            "dim" => {
                let explicit = match arg0.to_ascii_lowercase().as_str() {
                    "on" | "1" | "true" => Some(true),
                    "off" | "0" | "false" => Some(false),
                    _ => None,
                };
                self.handle_host_command(HostCommand::ToggleMonitorDimmer(explicit));
                CtlResponse {
                    ok: true,
                    message: format!(
                        "OLED Monitor Dimmer: {}",
                        if self.display_suite.monitor_fade.enabled {
                            "ON"
                        } else {
                            "OFF"
                        }
                    ),
                    data: None,
                }
            }
            "audio" => {
                if arg0.is_empty() {
                    return CtlResponse {
                        ok: false,
                        message: "Missing audio device substring".to_string(),
                        data: None,
                    };
                }
                self.handle_host_command(HostCommand::SwitchAudioDevice(arg0.to_string()));
                CtlResponse {
                    ok: true,
                    message: format!("Switched audio device matching \"{arg0}\""),
                    data: None,
                }
            }
            "mute" => {
                self.handle_host_command(HostCommand::ToggleMicMute);
                CtlResponse {
                    ok: true,
                    message: "Toggled microphone mute".to_string(),
                    data: None,
                }
            }
            "notify" => {
                let title = if arg0.is_empty() { "BloodShard" } else { arg0 };
                let sub = req.args.get(1).cloned().unwrap_or_default();
                self.push_pill_alert(PillAlert {
                    kind: PillAlertKind::AgentNotice,
                    title: title.to_string(),
                    subtitle: sub,
                    status: "info".to_string(),
                    focus_window: String::new(),
                    file_path: None,
                    ttl_secs: 6.0,
                    thumb_w: 0,
                    thumb_h: 0,
                    thumb_pbgra: Vec::new(),
                });
                CtlResponse {
                    ok: true,
                    message: format!("Pushed pill notification: {title}"),
                    data: None,
                }
            }
            "search" => {
                let q = if arg0.is_empty() {
                    None
                } else {
                    Some(req.args.join(" "))
                };
                self.open_launcher_ui(Some(0), q.as_deref(), None);
                CtlResponse {
                    ok: true,
                    message: "Opened Search Anything".to_string(),
                    data: None,
                }
            }
            other => CtlResponse {
                ok: false,
                message: format!("Unknown ctl command: {other}"),
                data: None,
            },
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

        self.push_v1_tools_to_launcher();
        let (pending_cmd, pending_clip) = if let Some(ref mut launcher) = self.launcher {
            let cmd = launcher.sync_and_render(&self.gfx, &self.master_core, &mut self.search_index);
            let clip_act = launcher.drain_clip_action();
            (cmd, clip_act)
        } else {
            (None, None)
        };
        if let Some(cact) = pending_clip {
            self.handle_clip_ui_action(cact);
            self.push_v1_tools_to_launcher();
            if let Some(ref mut launcher) = self.launcher {
                if launcher.is_open() {
                    let _ =
                        launcher.sync_and_render(&self.gfx, &self.master_core, &mut self.search_index);
                }
            }
        }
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
                StudioEvent::DisplaySuiteChanged(new_suite) => {
                    self.display_suite = new_suite;
                    let _ = self.display_suite.save();
                    self.monitor_fader.sync(
                        &self.monitors,
                        &self.display_suite.monitor_fade,
                        &self.last_game_focus,
                    );
                    if let Some(ref mut studio) = self.studio {
                        let live_modes = query_live_display_modes();
                        studio.sync_v1_suite(
                            &self.display_suite,
                            &live_modes,
                            self.plugins.extension_count(),
                            self.plugins.plugin_count(),
                        );
                    }
                }
                StudioEvent::ApplyDisplayMode(entry) => {
                    if apply_single_display_entry(&entry) {
                        self.monitors = enumerate_monitors();
                        self.rebuild_bars();
                        self.wallpaper_engine
                            .schedule_guard_restore(&self.display_suite);
                    }
                    if let Some(ref mut studio) = self.studio {
                        let live_modes = query_live_display_modes();
                        studio.sync_config(&self.cfg_store.config, &self.monitors);
                        studio.sync_v1_suite(
                            &self.display_suite,
                            &live_modes,
                            self.plugins.extension_count(),
                            self.plugins.plugin_count(),
                        );
                    }
                }
                StudioEvent::SaveDisplayProfile => {
                    let idx = self.display_suite.monitor_profiles.len() + 1;
                    let name = format!("Display Setup {idx}");
                    let prof = capture_current_monitor_profile(&name, None);
                    self.display_suite.monitor_profiles.push(prof);
                    let _ = self.display_suite.save();
                    self.push_pill_alert(PillAlert {
                        kind: PillAlertKind::AudioToast,
                        title: format!("Saved Monitor Profile \"{name}\""),
                        subtitle: "Apply anytime via Search (>disp apply) or bloodshard ctl"
                            .to_string(),
                        status: "info".to_string(),
                        focus_window: String::new(),
                        file_path: None,
                        ttl_secs: 3.5,
                        thumb_w: 0,
                        thumb_h: 0,
                        thumb_pbgra: Vec::new(),
                    });
                }
                StudioEvent::PickWallpaperImage(mon_idx, slot_idx) => {
                    let owner = self
                        .studio
                        .as_ref()
                        .and_then(|s| s.hwnd())
                        .unwrap_or(self.controller_hwnd);
                    if let Some(chosen) = pick_image_file_dialog(owner) {
                        let dev = self
                            .monitors
                            .iter()
                            .find(|m| m.index == mon_idx)
                            .map(|m| m.device_name.clone())
                            .unwrap_or_default();
                        let spec = self
                            .display_suite
                            .wallpaper_for_monitor_mut(mon_idx, &dev, "");
                        let mut slot = spec.get_panel_slot(slot_idx);
                        slot.source_kind = WallpaperSourceKind::SingleImage;
                        slot.image_path = chosen.to_string_lossy().into_owned();
                        spec.set_panel_slot(slot_idx, slot);
                        self.display_suite.save();
                        if let Some(ref mut studio) = self.studio {
                            let live_modes = query_live_display_modes();
                            studio.sync_v1_suite(
                                &self.display_suite,
                                &live_modes,
                                self.plugins.extension_count(),
                                self.plugins.plugin_count(),
                            );
                        }
                    }
                }
                StudioEvent::PickWallpaperFolder(mon_idx, slot_idx) => {
                    let owner = self
                        .studio
                        .as_ref()
                        .and_then(|s| s.hwnd())
                        .unwrap_or(self.controller_hwnd);
                    if let Some(chosen) = pick_folder_dialog(owner, None) {
                        let dev = self
                            .monitors
                            .iter()
                            .find(|m| m.index == mon_idx)
                            .map(|m| m.device_name.clone())
                            .unwrap_or_default();
                        let spec = self
                            .display_suite
                            .wallpaper_for_monitor_mut(mon_idx, &dev, "");
                        let mut slot = spec.get_panel_slot(slot_idx);
                        slot.source_kind = WallpaperSourceKind::FolderSlideshow;
                        slot.folder_path = chosen.to_string_lossy().into_owned();
                        spec.set_panel_slot(slot_idx, slot);
                        self.display_suite.save();
                        if let Some(ref mut studio) = self.studio {
                            let live_modes = query_live_display_modes();
                            studio.sync_v1_suite(
                                &self.display_suite,
                                &live_modes,
                                self.plugins.extension_count(),
                                self.plugins.plugin_count(),
                            );
                        }
                    }
                }
                StudioEvent::ApplyWallpapersNow { advance_slide } => {
                    self.handle_host_command(HostCommand::ApplyWallpapers { advance_slide });
                }
                StudioEvent::OpenExtensionsFolder => {
                    let dir = PluginRegistry::extensions_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    open_path_in_shell(&dir);
                }
                StudioEvent::ClearClipboardHistory => {
                    self.clipboard_mgr.clear_unpinned();
                }
                StudioEvent::OpenOnboarding => {
                    self.open_onboarding_ui(0, false);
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
        let ob_events = if let Some(ref mut ob) = self.onboarding {
            let evs = ob.drain_events();
            if ob.is_open() {
                let _ = ob.render(&self.gfx, &self.master_core);
            }
            evs
        } else {
            Vec::new()
        };
        if !ob_events.is_empty() {
            self.handle_onboarding_events(ob_events);
        }
        self.sync_anim_timer();
    }

    fn close_power_menu(&mut self) {
        if self.power_menu_open || self.power_confirm.is_some() {
            let (k, c) = self.cfg_store.config.effective_spring_params();
            self.power_menu_open = false;
            self.power_confirm = None;
            self.power_menu_spring.set_params(k, c);
            self.power_menu_spring.target = 0.0;
            self.last_tick = Instant::now();
            self.render_all_bars();
            self.sync_anim_timer();
        }
    }

    fn toggle_power_menu(&mut self) {
        self.blur_pill_input();
        let (k, c) = self.cfg_store.config.effective_spring_params();
        self.power_menu_spring.set_params(k, c);
        self.power_menu_open = !self.power_menu_open;
        self.power_confirm = None;
        if self.power_menu_open {
            self.power_menu_spring.target = 1.0;
            self.power_menu_spring.impulse(2.0);
            self.power_menu_spring.step(1.0 / 120.0);
        } else {
            self.power_menu_spring.target = 0.0;
        }
        self.last_tick = Instant::now();
        self.render_all_bars();
        self.sync_anim_timer();
    }

    fn handle_home_button_action(&mut self, bar_idx: usize, action: HomeHitAction) {
        match action {
            HomeHitAction::TogglePowerMenu => {
                self.toggle_power_menu();
            }
            HomeHitAction::PowerAction(pact) => match pact {
                PowerMenuAction::Lock => {
                    self.close_all_bar_popovers();
                    self.quick_settings.lock_workstation();
                }
                PowerMenuAction::Sleep => {
                    self.close_all_bar_popovers();
                    self.quick_settings.sleep_pc();
                }
                PowerMenuAction::SignOut => {
                    self.close_all_bar_popovers();
                    self.quick_settings.sign_out();
                }
                PowerMenuAction::Restart => {
                    if self.power_confirm == Some(PowerMenuAction::Restart) {
                        self.close_all_bar_popovers();
                        self.quick_settings.restart_pc();
                    } else {
                        self.power_confirm = Some(PowerMenuAction::Restart);
                        self.render_all_bars();
                    }
                }
                PowerMenuAction::ShutDown => {
                    if self.power_confirm == Some(PowerMenuAction::ShutDown) {
                        self.close_all_bar_popovers();
                        self.quick_settings.shutdown_pc();
                    } else {
                        self.power_confirm = Some(PowerMenuAction::ShutDown);
                        self.render_all_bars();
                    }
                }
                PowerMenuAction::QuitBloodShard => unsafe {
                    let _ = DestroyWindow(self.controller_hwnd);
                },
            },
            HomeHitAction::SelectTab(tab) => {
                self.blur_pill_input();
                self.home_tab = tab;
                if tab == HomePanelTab::Stash {
                    self.stash_items = list_recent_stash(8);
                }
                self.render_all_bars();
            }
            HomeHitAction::ToggleTodo(id) => {
                self.calendar_hub.toggle_todo(id);
                self.render_all_bars();
            }
            HomeHitAction::DeleteTodo(id) => {
                self.calendar_hub.delete_todo(id);
                self.render_all_bars();
            }
            HomeHitAction::FocusTodoInput => {
                self.set_pill_input_focus(bar_idx, PillInputFocus::TodoQuickAdd);
            }
            HomeHitAction::SubmitTodoInput => {
                let text = self.pill_input_text.trim().to_string();
                if !text.is_empty() {
                    self.calendar_hub.add_todo(&text);
                    self.pill_input_text.clear();
                } else {
                    self.set_pill_input_focus(bar_idx, PillInputFocus::TodoQuickAdd);
                    return;
                }
                self.render_all_bars();
            }
            HomeHitAction::CalWeekStep(delta) => {
                self.cal_week_offset = (self.cal_week_offset + delta).clamp(-52, 52);
                self.cal_selected_date = self.cal_selected_date.add_days((delta as i64) * 7);
                self.render_all_bars();
            }
            HomeHitAction::CalJumpToday => {
                self.cal_week_offset = 0;
                self.cal_selected_date = current_local_date();
                self.render_all_bars();
            }
            HomeHitAction::CalSelectDate(date) => {
                self.cal_selected_date = date;
                self.render_all_bars();
            }
            HomeHitAction::CalSyncNow => {
                self.calendar_hub.trigger_ics_refresh_now();
                self.render_all_bars();
            }
            HomeHitAction::CalDeleteLocalEvent(id) => {
                if self.calendar_hub.delete_local_event(id) {
                    self.render_all_bars();
                }
            }
            HomeHitAction::FocusCalendarInput => {
                self.set_pill_input_focus(bar_idx, PillInputFocus::CalendarQuickAdd);
            }
            HomeHitAction::SubmitCalendarInput => {
                let text = self.pill_input_text.trim().to_string();
                self.calendar_hub.quick_add_event(
                    self.cal_selected_date,
                    &text,
                    self.cfg_store.config.calendar_provider,
                );
                self.pill_input_text.clear();
                self.blur_pill_input();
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
            HomeHitAction::OpenClipboardSearch => {
                for bar in &mut self.bars {
                    if bar.core.get_pill().is_open != 0 {
                        bar.core.toggle_pill();
                    }
                }
                self.open_launcher_ui(Some(0), Some(">clip "), None);
            }
            HomeHitAction::ToggleOledDimmer => {
                self.handle_host_command(HostCommand::ToggleMonitorDimmer(None));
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
        self.perf_pop_spring.snap(0.0);
        self.ai_popover_open = false;
        self.ai_pop_spring.snap(0.0);
        self.tray_popover_bar_idx = None;
        self.tray_pop_spring.snap(0.0);
        self.tray_customize_mode = false;
        self.controls_popover_bar_idx = None;
        self.controls_pop_spring.snap(0.0);
        self.controls_audio_list_open = false;
        self.blur_pill_input();
        self.power_menu_open = false;
        self.power_confirm = None;
        self.power_menu_spring.snap(0.0);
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
        self.last_tick = Instant::now();
        self.sync_anim_timer();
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

        if id == HOTKEY_CLIP_ID && self.cfg_store.config.clipboard_win_v_hotkey {
            self.open_launcher_ui(None, Some(">clip "), None);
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
        if self.cfg_store.cli.launcher_morph_frames.is_some() {
            return;
        }
        let interactive = self.has_interactive_animation();
        let now = Instant::now();

        let dt = now
            .duration_since(self.last_tick)
            .as_secs_f32()
            .clamp(0.001, 0.05);
        self.last_tick = now;

        if self.cfg_store.config.audio_reactive_pill
            && (!interactive || now.duration_since(self.last_audio_eq_tick) >= Duration::from_millis(28))
        {
            self.last_audio_eq_tick = now;
            self.sync_audio_to_cores();
        }

        let master_was_anim = self.master_core.is_animating();
        self.master_core.tick(dt);

        let (sp_k, sp_c) = self.cfg_store.config.effective_spring_params();
        let mut popovers_dirty = false;
        for sp in [
            &mut self.perf_pop_spring,
            &mut self.tray_pop_spring,
            &mut self.ai_pop_spring,
            &mut self.controls_pop_spring,
            &mut self.power_menu_spring,
        ] {
            if !sp.is_settled() {
                sp.set_params(sp_k, sp_c);
                sp.step(dt);
                popovers_dirty = true;
            }
        }

        let audio_reactive_active = self.cfg_store.config.audio_reactive_pill
            && self.audio.snapshot().peak > 0.015;

        let mut bar_dirty = vec![false; self.bars.len()];
        if let Some((sid, mut pulse)) = self.onboarding_highlight {
            pulse -= dt * 1.45;
            if pulse <= 0.01 {
                self.onboarding_highlight = None;
            } else {
                self.onboarding_highlight = Some((sid, pulse));
            }
            for d in &mut bar_dirty {
                *d = true;
            }
        }
        if self.onboarding_sweep_active {
            self.onboarding_sweep_t += dt * 1.35;
            if self.onboarding_sweep_t >= 1.0 {
                self.onboarding_sweep_active = false;
                self.onboarding_sweep_t = 0.0;
            }
            for d in &mut bar_dirty {
                *d = true;
            }
        }
        if self
            .onboarding
            .as_ref()
            .map(|o| o.show_empty_bar_beacon())
            .unwrap_or(false)
            && !bar_dirty.is_empty()
        {
            bar_dirty[0] = true;
        }
        for idx in 0..self.bars.len() {
            let was_anim = self.bars[idx].core.is_animating();
            self.bars[idx].core.tick(dt);
            self.drain_actions_for_bar(idx);
            let pill_shown = self
                .cfg_store
                .config
                .effective_shards_for_monitor(self.bars[idx].monitor.index)
                .pill;
            if was_anim
                || self.bars[idx].core.is_animating()
                || popovers_dirty
                || (audio_reactive_active && pill_shown)
            {
                bar_dirty[idx] = true;
            }
        }

        if self.active_alert.is_some() && self.master_core.pill_get_event_state().active == 0 {
            self.active_alert = None;
            self.alert_copied_until = None;
            for d in &mut bar_dirty {
                *d = true;
            }
        }

        for (idx, dirty) in bar_dirty.into_iter().enumerate() {
            if dirty {
                self.render_bar_index(idx);
            }
        }

        // Smooth GPU spring reveal for Skinned Frosted-Glass Context Menu & Window Preview Strip
        if let Some(ref mut menu) = self.context_menu {
            if menu.is_animating() {
                menu.tick_and_render(dt, &self.gfx, &self.master_core, &self.cfg_store.config);
            }
        }
        if let Some(ref mut prev) = self.preview_popup {
            if prev.is_animating() {
                prev.tick_and_render(dt, &self.gfx, &self.master_core, &self.cfg_store.config);
            }
        }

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
            let preview_anim = studio.is_preview_animating();
            if preview_anim {
                studio.step_preview_spring(dt);
            }
            if studio.is_open() && (master_was_anim || self.master_core.is_animating() || preview_anim) {
                let _ = studio.render(&self.gfx, &self.master_core);
            }
        }
        let (ob_done, ob_events) = if let Some(ref mut ob) = self.onboarding {
            let done = ob.step(dt);
            let evs = ob.drain_events();
            if !done {
                let _ = ob.render(&self.gfx, &self.master_core);
            }
            (done, evs)
        } else {
            (false, Vec::new())
        };
        if !ob_events.is_empty() {
            self.handle_onboarding_events(ob_events);
        } else if ob_done {
            self.onboarding = None;
            self.gfx.trim_memory();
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
        // NEVER inject a 1Hz EnumWindows / NVML / Toolhelp32 hitch mid-animation!
        // Defers cleanly by ~200-400ms until the active spring settles at 180Hz.
        if self.has_interactive_animation() {
            return;
        }

        // Deferred GPU memory trim after 15s sustained idle (keeps D2D glyph/shader caches hot
        // during active desktop interactions while keeping resting RAM lean!).
        if let Some(idle_at) = self.idle_since {
            if idle_at.elapsed() >= Duration::from_secs(15) {
                self.gfx.trim_memory();
                self.idle_since = None;
            }
        }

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
            || self.studio.as_ref().map(|s| s.is_open()).unwrap_or(false)
            || self.onboarding.is_some();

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
            // Re-assert HWND_TOPMOST on visibility transitions OR if a normal desktop window
            // (e.g. Firefox snapped/maximized at Display 2's top edge) slipped above bar.hwnd,
            // while NEVER yanking bar.hwnd above native Steam/Discord popup context menus!
            if !bar_hidden
                && !any_overlay
                && (bar_changed || is_normal_app_above_bar(bar.hwnd, &own))
            {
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
        let controls_open = self.controls_popover_bar_idx.is_some();
        if (any_pill_open || controls_open) && self.last_audio_refresh.elapsed().as_secs_f32() >= 1.5
        {
            self.audio.refresh_full();
            if controls_open {
                self.quick_settings.refresh(false);
            }
            self.last_audio_refresh = Instant::now();
        }
        self.sync_audio_to_cores();
        let _ = self.calendar_hub.poll_background(hiding_for_game);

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

        if self.plugins.poll_hot_reload() {
            self.search_index
                .merge_extension_items(self.plugins.to_search_items());
            self.search_index.sync_to_core(&self.master_core);
        }

        // BloodShard v1.0: Per-Monitor Wallpaper Anti-Reset Guard / Slideshow + OLED Monitor Dimmer
        if self.wallpaper_engine.poll_tick(
            &self.master_core,
            &self.monitors,
            &mut self.display_suite,
        ) {
            self.refresh_wallpaper_tint();
        }
        self.monitor_fader.sync(
            &self.monitors,
            &self.display_suite.monitor_fade,
            &self.last_game_focus,
        );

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
        let os_reduced = query_os_reduced_motion();
        let reduced = self.cfg_store.config.effective_reduced_motion(os_reduced);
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
            studio.set_os_reduced_motion(os_reduced);
            if studio.is_open() {
                let _ = studio.render(&self.gfx, &self.master_core);
            }
        }
        self.sync_anim_timer();
    }

    fn ensure_bars_above_normal_apps(&self) {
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
            || self.launcher.as_ref().map(|l| l.is_open()).unwrap_or(false)
            || self.studio.as_ref().map(|s| s.is_open()).unwrap_or(false)
            || self.onboarding.is_some();
        if any_overlay {
            return;
        }
        let own = self.own_hwnds();
        for bar in &self.bars {
            if !bar.is_hidden && is_normal_app_above_bar(bar.hwnd, &own) {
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
    }
}

/// Returns `true` if `bar_hwnd` lost `WS_EX_TOPMOST` OR if any visible normal desktop app window
/// (such as Firefox snapped/maximized/fullscreen at Display 2's top edge) overlaps `bar_hwnd`
/// from a higher Z-order slot — while explicitly ignoring popup/context menus (`#32768`, tooltips,
/// Steam/Discord captionless tray menus) so native menus ALWAYS remain unobstructed!
fn is_normal_app_above_bar(bar_hwnd: HWND, own_hwnds: &[HWND]) -> bool {
    unsafe {
        if bar_hwnd.0.is_null() || !IsWindowVisible(bar_hwnd).as_bool() {
            return false;
        }
        let bar_ex = GetWindowLongW(bar_hwnd, GWL_EXSTYLE) as u32;
        if (bar_ex & WS_EX_TOPMOST.0) == 0 {
            return true;
        }
        let mut bar_rc = RECT::default();
        if GetWindowRect(bar_hwnd, &mut bar_rc).is_err() {
            return false;
        }

        let mut cur = GetWindow(bar_hwnd, GW_HWNDPREV).ok();
        let mut steps = 0usize;
        while let Some(h) = cur {
            if h.0.is_null() || steps >= 64 {
                break;
            }
            steps += 1;
            if !own_hwnds.iter().any(|o| !o.0.is_null() && o.0 == h.0)
                && IsWindowVisible(h).as_bool()
            {
                let mut r = RECT::default();
                if GetWindowRect(h, &mut r).is_ok() {
                    let w = r.right - r.left;
                    let ht = r.bottom - r.top;
                    let overlaps = w > 120
                        && ht > 80
                        && r.left < bar_rc.right
                        && r.right > bar_rc.left
                        && r.top < bar_rc.bottom
                        && r.bottom > bar_rc.top;
                    if overlaps {
                        let style = GetWindowLongW(h, GWL_STYLE) as u32;
                        let is_popup_menu = (style & WS_POPUP.0) != 0
                            && (style & WS_CAPTION.0) == 0
                            && (style & WS_THICKFRAME.0) == 0
                            && (w < 600 || ht < 500);
                        if !is_popup_menu {
                            let mut cls_buf = [0u16; 96];
                            let n = GetClassNameW(h, &mut cls_buf) as usize;
                            let cls = String::from_utf16_lossy(&cls_buf[..n]);
                            let is_transient_menu = matches!(
                                cls.as_str(),
                                "#32768"
                                    | "tooltips_class32"
                                    | "MozillaDropShadowWindowClass"
                                    | "Xaml_WindowedPopupClass"
                                    | "Shell_TrayWnd"
                                    | "Shell_SecondaryTrayWnd"
                                    | "NotifyIconOverflowWindow"
                                    | "TopLevelWindowForOverflowXamlIsland"
                                    | "TaskListThumbnailWnd"
                            );
                            if !is_transient_menu {
                                return true;
                            }
                        }
                    }
                }
            }
            cur = GetWindow(h, GW_HWNDPREV).ok();
        }
        false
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
            let _ = WTSUnRegisterSessionNotification(hwnd);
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
        WM_APP_WIN_SNAP => {
            let target = HWND(wparam.0 as *mut c_void);
            state.window_mgr.on_window_move_end(
                target,
                &state.master_core,
                &state.monitors,
                &state.cfg_store.config,
                &state.display_suite,
            );
            state.ensure_bars_above_normal_apps();
            LRESULT(0)
        }
        WM_APP_WIN_SHOW => {
            let target = HWND(wparam.0 as *mut c_void);
            state.window_mgr.on_window_show(
                target,
                &state.master_core,
                &state.monitors,
                &state.cfg_store.config,
                &state.display_suite,
            );
            state.ensure_bars_above_normal_apps();
            LRESULT(0)
        }
        WM_APP_WIN_FG => {
            state.ensure_bars_above_normal_apps();
            LRESULT(0)
        }
        WM_APP_VSYNC_TICK => {
            state.vsync_pacer.clear_pending();
            state.on_anim_tick();
            LRESULT(0)
        }
        WM_APP_LIVE_TOOL => {
            if state.live_tools.poll_results() {
                state.push_v1_tools_to_launcher();
                if let Some(ref mut launcher) = state.launcher {
                    if launcher.is_open() {
                        let _ = launcher.sync_and_render(
                            &state.gfx,
                            &state.master_core,
                            &mut state.search_index,
                        );
                    }
                }
            }
            LRESULT(0)
        }
        WM_APP_CTL_CMD => {
            state.process_ctl_pipe_requests();
            LRESULT(0)
        }
        WM_CLIPBOARDUPDATE => {
            if state.clipboard_mgr.on_clipboard_update(&state.master_core) {
                state.push_v1_tools_to_launcher();
                if let Some(ref mut launcher) = state.launcher {
                    if launcher.is_open() && parse_clip_query(launcher.current_query()).is_some() {
                        let _ = launcher.sync_and_render(
                            &state.gfx,
                            &state.master_core,
                            &mut state.search_index,
                        );
                    }
                }
            }
            LRESULT(0)
        }
        WM_WTSSESSION_CHANGE => {
            if wparam.0 == WTS_SESSION_UNLOCK {
                state
                    .wallpaper_engine
                    .schedule_guard_restore(&state.display_suite);
            }
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            if wparam.0 == PBT_APMRESUMEAUTOMATIC || wparam.0 == PBT_APMRESUMESUSPEND {
                state
                    .wallpaper_engine
                    .schedule_guard_restore(&state.display_suite);
            }
            LRESULT(1)
        }
        WM_SETTINGCHANGE => {
            state.on_setting_change();
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            state.rebuild_bars();
            state
                .wallpaper_engine
                .schedule_guard_restore(&state.display_suite);
            state.monitor_fader.sync(
                &state.monitors,
                &state.display_suite.monitor_fade,
                &state.last_game_focus,
            );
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
        WM_CHAR => {
            if state.pill_input_focus != PillInputFocus::None {
                let code = wparam.0 as u32;
                if let Some(ch) = char::from_u32(code) {
                    if !ch.is_control() && state.pill_input_text.chars().count() < 80 {
                        state.pill_input_text.push(ch);
                        state.render_all_bars();
                    }
                }
                return LRESULT(0);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if state.pill_input_focus != PillInputFocus::None {
                match wparam.0 as u16 {
                    x if x == VK_RETURN.0 => {
                        match state.pill_input_focus {
                            PillInputFocus::TodoQuickAdd => {
                                state.handle_home_button_action(
                                    bar_idx,
                                    HomeHitAction::SubmitTodoInput,
                                );
                            }
                            PillInputFocus::CalendarQuickAdd => {
                                state.handle_home_button_action(
                                    bar_idx,
                                    HomeHitAction::SubmitCalendarInput,
                                );
                            }
                            PillInputFocus::None => {}
                        }
                    }
                    x if x == VK_BACK.0 => {
                        state.pill_input_text.pop();
                        state.render_all_bars();
                    }
                    x if x == VK_ESCAPE.0 => {
                        state.blur_pill_input();
                        state.render_all_bars();
                    }
                    _ => {}
                }
                return LRESULT(0);
            }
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
                || hm.controls_popover_rect.map(|r| rect_contains(r, x, y)).unwrap_or(false)
                || hm.alert_banner_rect.map(|r| rect_contains(r, x, y)).unwrap_or(false)
                || hm.shard_rects.iter().any(|(_, r)| rect_contains(*r, x, y))
            {
                return LRESULT(HTCLIENT as isize);
            }
            let core_x = x + hm.core_shift_x;
            let hit = state.bars[bar_idx].core.hit_test(core_x, y);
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

            if let Some((sl_r, kind)) = state.bars[bar_idx].dragging_controls_slider {
                state.apply_controls_slider_drag(sl_r, kind, x);
                return LRESULT(0);
            }

            if let Some((sl_r, pid_opt)) = state.bars[bar_idx].dragging_slider {
                state.apply_slider_drag(sl_r, pid_opt, x);
                return LRESULT(0);
            }

            let core_x = x + state.bars[bar_idx].hit_map.core_shift_x;

            if state.edit_mode_active {
                let alt_down = (GetKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
                if state.bars[bar_idx].core.edit_get_state().dragging != 0 {
                    state.bars[bar_idx].core.edit_drag_to(core_x, y, alt_down);
                }
                state.render_bar_index(bar_idx);
                return LRESULT(0);
            }

            state.bars[bar_idx].core.on_pointer_move(core_x, y);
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
            state.bars[bar_idx].dragging_controls_slider = None;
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

            let core_x = x + state.bars[bar_idx].hit_map.core_shift_x;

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

                let hit = state.bars[bar_idx].core.hit_test(core_x, y);
                if hit >= 0 && hit != BS_SHARD_HOME_PANEL as i32 {
                    state.bars[bar_idx].core.edit_select_shard(hit);
                    state.bars[bar_idx].core.edit_begin_drag(hit as u32, core_x, y);
                } else {
                    state.bars[bar_idx].core.edit_select_shard(-1);
                }
                state.render_bar_index(bar_idx);
                return LRESULT(0);
            }

            if msg == WM_LBUTTONDOWN {
                // -2. Controls Quick Settings Flyout sliders & buttons
                let ctl_sl = state.bars[bar_idx]
                    .hit_map
                    .controls_sliders
                    .iter()
                    .find(|s| rect_contains(s.rect, x, y))
                    .cloned();
                if let Some(sl) = ctl_sl {
                    state.bars[bar_idx].dragging_controls_slider = Some((sl.rect, sl.kind));
                    state.apply_controls_slider_drag(sl.rect, sl.kind, x);
                    return LRESULT(0);
                }

                let ctl_btn = state.bars[bar_idx]
                    .hit_map
                    .controls_buttons
                    .iter()
                    .find(|(r, _)| rect_contains(*r, x, y))
                    .map(|(_, a)| a.clone());
                if let Some(act) = ctl_btn {
                    state.handle_controls_action(act);
                    return LRESULT(0);
                }
                if state.bars[bar_idx]
                    .hit_map
                    .controls_popover_rect
                    .map(|r| rect_contains(r, x, y))
                    .unwrap_or(false)
                {
                    return LRESULT(0);
                }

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
                            state.tray_pop_spring.target = 0.0;
                            state.last_tick = Instant::now();
                            state.render_all_bars();
                            state.sync_anim_timer();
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
                        state.tray_pop_spring.target = 0.0;
                        state.last_tick = Instant::now();
                        state.render_all_bars();
                        state.sync_anim_timer();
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
                            state.perf_pop_spring.snap(0.0);
                            state.render_all_bars();
                            state.open_launcher_ui(Some(bar_idx), Some(">top"), None);
                        }
                        PerfHitAction::Close => {
                            state.perf_popover_open = false;
                            state.perf_pop_spring.target = 0.0;
                            state.last_tick = Instant::now();
                            state.render_all_bars();
                            state.sync_anim_timer();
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
                            state.ai_pop_spring.snap(0.0);
                            state.render_all_bars();
                            state.open_studio_ui(Some(BS_STUDIO_TAB_SHARDS));
                        }
                        AiPopoverAction::Close => {
                            state.ai_popover_open = false;
                            state.ai_pop_spring.target = 0.0;
                            state.last_tick = Instant::now();
                            state.render_all_bars();
                            state.sync_anim_timer();
                        }
                    }
                    return LRESULT(0);
                }

                // 2.0 Animated Power Menu Popover (always captures clicks above underlying Hub rows!)
                if state.power_menu_open {
                    let pwr_act = state.bars[bar_idx]
                        .hit_map
                        .power_menu_buttons
                        .iter()
                        .find(|(r, _)| rect_contains(*r, x, y))
                        .map(|(_, a)| a.clone());
                    if let Some(act) = pwr_act {
                        state.handle_home_button_action(bar_idx, act);
                        return LRESULT(0);
                    }
                    if state.bars[bar_idx]
                        .hit_map
                        .power_menu_rect
                        .map(|r| rect_contains(r, x, y))
                        .unwrap_or(false)
                    {
                        return LRESULT(0);
                    }
                    // Clicked outside the Power Menu — if it wasn't the Power button itself, fold it closed!
                    let on_pwr_trigger = state.bars[bar_idx]
                        .hit_map
                        .home_buttons
                        .iter()
                        .any(|(r, a)| {
                            matches!(a, HomeHitAction::TogglePowerMenu) && rect_contains(*r, x, y)
                        });
                    if !on_pwr_trigger {
                        state.close_power_menu();
                    }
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
                    state.handle_home_button_action(bar_idx, act);
                    return LRESULT(0);
                }

                if state.pill_input_focus != PillInputFocus::None {
                    state.blur_pill_input();
                    state.render_all_bars();
                }

                // 3. Compact Pill Mic-Mute badge click
                if let Some(mr) = state.bars[bar_idx].hit_map.pill_mic_rect {
                    if rect_contains(mr, x, y) {
                        state.handle_home_button_action(bar_idx, HomeHitAction::ToggleMicMute);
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
                    .unwrap_or_else(|| state.bars[bar_idx].core.hit_test(core_x, y));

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
                        state.controls_popover_bar_idx = None;
                        state.controls_audio_list_open = false;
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
                if hit == BS_SHARD_CONTROLS as i32 {
                    state.toggle_controls_popover(bar_idx);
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
                    state.controls_popover_bar_idx = None;
                    state.controls_audio_list_open = false;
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
            state.bars[bar_idx].core.on_pointer_down(core_x, y, btn);
            state.bars[bar_idx].core.tick(0.004);
            state.drain_actions_for_bar(bar_idx);
            state.render_bar_index(bar_idx);
            state.sync_anim_timer();
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
            let dpi = state.bars[bar_idx].monitor.dpi;
            let (x, y) = lparam_to_dip(lparam, dpi);

            if state.bars[bar_idx].dragging_controls_slider.is_some() {
                state.bars[bar_idx].dragging_controls_slider = None;
                let _ = state.display_suite.save();
                return LRESULT(0);
            }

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
            let core_x = x + state.bars[bar_idx].hit_map.core_shift_x;
            let was_open = state.bars[bar_idx].core.get_pill().is_open != 0;
            state.bars[bar_idx].core.on_pointer_up(core_x, y, btn);
            state.bars[bar_idx].core.tick(0.004);
            let now_open = state.bars[bar_idx].core.get_pill().is_open != 0;
            if !now_open && was_open {
                state.close_power_menu();
                state.blur_pill_input();
            }
            if now_open && !was_open {
                state.close_context_menu();
                state.ai_popover_open = false;
                state.perf_popover_open = false;
                state.tray_popover_bar_idx = None;
                state.controls_popover_bar_idx = None;
                state.controls_audio_list_open = false;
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
