//! Native DirectComposition + Direct2D frosted-glass "Customization Studio" window (v0.03).
//!
//! 6 interactive sidebar tabs with live instant preview:
//! - Glass & Theme (+ Audio-Reactive Pill & GPU Thermal-Breathing Glow)
//! - Displays & Layout
//! - Motion (+ Search Morph-from-Icon Animation selector)
//! - Shards (+ Network Ping & Router Speed toggle)
//! - Launcher (+ Screenshot Fly-In & opt-in Single-Monitor PrintScreen OFF by default)
//! - Profiles & Edit (Enter Edit Mode, Magnetic Snap, Named Profiles, Auto-Switch OFF by default)

use crate::compositor::{BackdropRegion, GraphicsCore, WindowSurface};
use crate::config::{
    BarPosition, HostConfig, MotionPreset, ThemeMode, APP_VERSION, BTN_STYLE_CAPSULE,
    BTN_STYLE_ROUNDED, BTN_STYLE_SHARP, TRAY_ICON_CHEVRON, TRAY_ICON_DOTS, TRAY_ICON_GRID,
    TRAY_ICON_MINIMAL,
};
use crate::core_abi::{
    BloodCore, BsColor, BsPalette, BsRect, BS_HOTKEY_ALT_SPACE, BS_HOTKEY_CTRL_SPACE,
    BS_HOTKEY_DISABLED, BS_HOTKEY_WIN_SPACE, BS_MONITOR_ALL, BS_MONITOR_PRIMARY,
    BS_MONITOR_SPECIFIC, BS_SEARCH_ANIM_CENTER_POP, BS_SEARCH_ANIM_INSTANT, BS_SEARCH_ANIM_MORPH,
    BS_STUDIO_TAB_COUNT, BS_STUDIO_TAB_DISPLAYS, BS_STUDIO_TAB_GLASS, BS_STUDIO_TAB_LAUNCHER,
    BS_STUDIO_TAB_MOTION, BS_STUDIO_TAB_PROFILES, BS_STUDIO_TAB_SHARDS,
};
use crate::monitors::MonitorInfo;
use crate::renderer::{draw_text, to_d2d, to_rect, to_rounded, truncate_chars};
use std::collections::VecDeque;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DeviceContext, ID2D1RenderTarget, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, GetWindowLongPtrW, GetWindowRect,
    PostMessageW, RegisterClassW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    GWL_USERDATA, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE,
    SW_SHOWNORMAL, WM_DPICHANGED, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WNDCLASSW, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const STUDIO_CLASS: &str = "BloodShardStudio";
const STUDIO_TITLE: &str = "BloodShard Customization Studio";
const WM_MOUSELEAVE: u32 = 0x02A3;

// Surface dimensions (logical DIPs)
const SURF_W: f32 = 824.0;
const SURF_H: f32 = 716.0;
const SHADOW_PAD: f32 = 22.0;
const CARD_X: f32 = SHADOW_PAD;
const CARD_Y: f32 = SHADOW_PAD;
const CARD_W: f32 = SURF_W - SHADOW_PAD * 2.0; // 780 DIPs
const CARD_H: f32 = SURF_H - SHADOW_PAD * 2.0; // 672 DIPs
const CARD_RADIUS: f32 = 20.0;

const SIDEBAR_W: f32 = 198.0;
const TITLEBAR_H: f32 = 54.0;

const TAB_LABELS: [&str; 6] = [
    "Appearance",
    "Displays & Bars",
    "Motion",
    "Widgets",
    "Search & Capture",
    "Profiles & Edit",
];

struct AccentSwatch {
    name: &'static str,
    rgb: (u8, u8, u8),
    is_wallpaper: bool,
}

const ACCENT_SWATCHES: &[AccentSwatch] = &[
    AccentSwatch { name: "Crimson", rgb: (225, 29, 72), is_wallpaper: false },
    AccentSwatch { name: "Amber", rgb: (245, 158, 11), is_wallpaper: false },
    AccentSwatch { name: "Emerald", rgb: (16, 185, 129), is_wallpaper: false },
    AccentSwatch { name: "Cyan", rgb: (6, 182, 212), is_wallpaper: false },
    AccentSwatch { name: "Violet", rgb: (139, 92, 246), is_wallpaper: false },
    AccentSwatch { name: "Rose", rgb: (244, 114, 182), is_wallpaper: false },
    AccentSwatch { name: "Wallpaper", rgb: (180, 195, 220), is_wallpaper: true },
];

/// Events emitted by the Customization Studio for `main.rs` to apply live and persist.
#[derive(Debug, Clone)]
pub enum StudioEvent {
    ConfigChanged(HostConfig),
    ResetDefaults,
    EnterEditMode,
    SwitchProfile(String),
    CreateProfile,
    DeleteProfile(String),
    ToggleStartWithWindows(bool),
    PickStashFolder,
    OpenStashFolder,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
enum SliderId {
    Opacity,
    WallpaperTint,
    CornerRadius,
    BorderGlow,
    EdgeMargin,
    HorizontalOffset,
    BarScale,
    ShardSpacing,
    CustomStiffness,
    CustomDamping,
    HoverLift,
    TempWarn,
    TempCrit,
    EditSnapPx,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToggleId {
    ShowNetworkStats,
    Clock24h,
    ClockSeconds,
    ClockShowDate,
    ShowCpu,
    ShowRam,
    ShowGpu,
    AudioReactivePill,
    ThermalPulseGlow,
    SuppressInGame,
    ReplaceWinKey,
    AutoHideFullscreen,
    HideOnlyGameMonitor,
    ScreenshotFlyIn,
    SingleMonitorPrtSc,
    IndexGames,
    IndexApps,
    IndexWindows,
    IndexCommands,
    EditModeSnap,
    AutoSwitchProfiles,
    BackdropBlur,
    ReplaceTaskbar,
    FullHeightWindows,
    AutoHideBar,
    StartWithWindows,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ControlId {
    CloseBtn,
    ResetBtn,
    Tab(u32),
    ThemeSeg(u32),
    FontSeg(u32),
    ButtonStyleSeg(u32),
    TrayIconSeg(u32),
    Swatch(usize),
    BrowseStashBtn,
    OpenStashBtn,
    ResetStashBtn,
    MonitorModeSeg(u32),
    MonitorCard(u32),
    MonShardChip(u32, u8),
    MonEdgeChip(u32, u8),
    MonShardReset(u32),
    MotionSeg(u32),
    SearchAnimSeg(u32),
    HotkeySeg(u32),
    Toggle(ToggleId),
    Slider(SliderId),
    EnterEditModeBtn,
    CreateProfileBtn,
    ProfileCard(usize),
    DeleteProfileBtn(usize),
}

#[derive(Debug, Clone, Copy)]
struct HitZone {
    id: ControlId,
    rect: BsRect,
}

#[derive(Debug, Clone, Copy)]
struct SliderZone {
    id: SliderId,
    track: BsRect,
    min: f32,
    max: f32,
    step: f32,
}

struct StudioWndState {
    host_hwnd: HWND,
    notify_msg: u32,
    dpi: f32,
    active_tab: u32,
    tab_dirty_for_core: bool,
    cfg: HostConfig,
    monitors: Vec<MonitorInfo>,
    selected_monitor_idx: u32,
    active_profile: String,
    profile_names: Vec<String>,
    replacing_taskbar: bool,
    watchdog_active: bool,
    start_with_windows: bool,
    events: VecDeque<StudioEvent>,
    hit_zones: Vec<HitZone>,
    slider_zones: Vec<SliderZone>,
    hover: Option<ControlId>,
    dragging_slider: Option<SliderZone>,
    dragging_window: bool,
    drag_start_cursor: POINT,
    drag_start_win: POINT,
    tracking_mouse: bool,
    is_visible: bool,
    pending_close: bool,
}

impl StudioWndState {
    fn wake_host(&self) {
        if !self.host_hwnd.0.is_null() {
            unsafe {
                let _ = PostMessageW(self.host_hwnd, self.notify_msg, WPARAM(0), LPARAM(0));
            }
        }
    }

    fn emit_config_changed(&mut self) {
        self.events
            .push_back(StudioEvent::ConfigChanged(self.cfg.clone()));
        self.wake_host();
    }

    fn hit_test_control(&self, x: f32, y: f32) -> Option<ControlId> {
        for z in self.hit_zones.iter().rev() {
            if rect_contains(z.rect, x, y) {
                return Some(z.id);
            }
        }
        None
    }

    fn apply_slider_x(&mut self, sz: SliderZone, x: f32) {
        let t = ((x - sz.track.x) / sz.track.w.max(1.0)).clamp(0.0, 1.0);
        let raw = sz.min + t * (sz.max - sz.min);
        let snapped = if sz.step > 0.0 {
            ((raw / sz.step).round() * sz.step).clamp(sz.min, sz.max)
        } else {
            raw.clamp(sz.min, sz.max)
        };
        let changed = match sz.id {
            SliderId::Opacity => set_f32(&mut self.cfg.opacity, snapped),
            SliderId::WallpaperTint => set_f32(&mut self.cfg.wallpaper_tint_strength, snapped),
            SliderId::CornerRadius => set_f32(&mut self.cfg.corner_radius, snapped),
            SliderId::BorderGlow => set_f32(&mut self.cfg.border_glow, snapped),
            SliderId::EdgeMargin => set_f32(&mut self.cfg.edge_margin, snapped),
            SliderId::HorizontalOffset => set_f32(&mut self.cfg.horizontal_offset, snapped),
            SliderId::BarScale => set_f32(&mut self.cfg.bar_scale, snapped),
            SliderId::ShardSpacing => set_f32(&mut self.cfg.shard_spacing, snapped),
            SliderId::CustomStiffness => set_f32(&mut self.cfg.custom_stiffness, snapped),
            SliderId::CustomDamping => set_f32(&mut self.cfg.custom_damping, snapped),
            SliderId::HoverLift => set_f32(&mut self.cfg.hover_lift, snapped),
            SliderId::TempWarn => {
                let v = snapped.min(self.cfg.temp_crit_c - 5.0);
                set_f32(&mut self.cfg.temp_warn_c, v)
            }
            SliderId::TempCrit => {
                let v = snapped.max(self.cfg.temp_warn_c + 5.0);
                set_f32(&mut self.cfg.temp_crit_c, v)
            }
            SliderId::EditSnapPx => set_f32(&mut self.cfg.edit_mode_snap_px, snapped),
        };
        if changed {
            self.emit_config_changed();
        }
    }

    fn handle_control_click(&mut self, id: ControlId, x: f32, hwnd: HWND) {
        match id {
            ControlId::CloseBtn => {
                self.pending_close = true;
                self.events.push_back(StudioEvent::Closed);
                self.wake_host();
            }
            ControlId::ResetBtn => {
                self.cfg = HostConfig::default();
                self.events.push_back(StudioEvent::ResetDefaults);
                self.wake_host();
            }
            ControlId::EnterEditModeBtn => {
                self.events.push_back(StudioEvent::EnterEditMode);
                self.wake_host();
            }
            ControlId::CreateProfileBtn => {
                self.events.push_back(StudioEvent::CreateProfile);
                self.wake_host();
            }
            ControlId::ProfileCard(idx) => {
                if let Some(name) = self.profile_names.get(idx).cloned() {
                    self.active_profile = name.clone();
                    self.events.push_back(StudioEvent::SwitchProfile(name));
                    self.wake_host();
                }
            }
            ControlId::DeleteProfileBtn(idx) => {
                if let Some(name) = self.profile_names.get(idx).cloned() {
                    self.events.push_back(StudioEvent::DeleteProfile(name));
                    self.wake_host();
                }
            }
            ControlId::Tab(t) => {
                let clamped = t.min(BS_STUDIO_TAB_COUNT - 1);
                if self.active_tab != clamped {
                    self.active_tab = clamped;
                    self.tab_dirty_for_core = true;
                    self.wake_host();
                }
            }
            ControlId::ThemeSeg(idx) => {
                self.cfg.theme = if idx == 1 {
                    ThemeMode::Light
                } else {
                    ThemeMode::Dark
                };
                self.emit_config_changed();
            }
            ControlId::FontSeg(idx) => {
                self.cfg.ui_font_family = match idx {
                    1 => "Segoe UI",
                    2 => "Cascadia Code",
                    3 => "Bahnschrift",
                    _ => "Segoe UI Variable",
                }
                .to_string();
                self.emit_config_changed();
            }
            ControlId::ButtonStyleSeg(style) => {
                self.cfg.button_style = style.min(BTN_STYLE_SHARP);
                self.emit_config_changed();
            }
            ControlId::TrayIconSeg(style) => {
                self.cfg.tray_icon_style = style.min(TRAY_ICON_MINIMAL);
                self.emit_config_changed();
            }
            ControlId::BrowseStashBtn => {
                self.events.push_back(StudioEvent::PickStashFolder);
                self.wake_host();
            }
            ControlId::OpenStashBtn => {
                self.events.push_back(StudioEvent::OpenStashFolder);
                self.wake_host();
            }
            ControlId::ResetStashBtn => {
                self.cfg.stash_dir.clear();
                self.emit_config_changed();
            }
            ControlId::Swatch(idx) => {
                if let Some(sw) = ACCENT_SWATCHES.get(idx) {
                    if sw.is_wallpaper {
                        self.cfg.use_wallpaper_accent = true;
                    } else {
                        self.cfg.use_wallpaper_accent = false;
                        self.cfg.accent_r = sw.rgb.0;
                        self.cfg.accent_g = sw.rgb.1;
                        self.cfg.accent_b = sw.rgb.2;
                    }
                    self.emit_config_changed();
                }
            }
            ControlId::MonitorModeSeg(mode) => {
                self.cfg.monitor_mode = mode.min(BS_MONITOR_ALL);
                self.emit_config_changed();
            }
            ControlId::MonitorCard(mon_idx) => {
                self.selected_monitor_idx = mon_idx;
                self.cfg.target_monitor = mon_idx;
                if self.cfg.monitor_mode == BS_MONITOR_PRIMARY {
                    self.cfg.monitor_mode = BS_MONITOR_SPECIFIC;
                    self.emit_config_changed();
                } else if self.cfg.monitor_mode == BS_MONITOR_SPECIFIC {
                    self.emit_config_changed();
                } else {
                    // In All Monitors mode, clicking a display card selects it to customize its pills!
                    self.wake_host();
                }
            }
            ControlId::MonShardChip(mon_idx, bit) => {
                let mut mask = self.cfg.effective_shards_for_monitor(mon_idx);
                match bit {
                    0 => mask.search = !mask.search,
                    1 => mask.apps = !mask.apps,
                    2 => mask.pill = !mask.pill,
                    3 => mask.telemetry = !mask.telemetry,
                    4 => mask.tray = !mask.tray,
                    5 => mask.ai_limits = !mask.ai_limits,
                    _ => {}
                }
                if !mask.search
                    && !mask.apps
                    && !mask.pill
                    && !mask.telemetry
                    && !mask.tray
                    && !mask.ai_limits
                {
                    mask.pill = true;
                }
                self.cfg.monitor_shards.insert(mon_idx, mask);
                self.emit_config_changed();
            }
            ControlId::MonEdgeChip(mon_idx, edge_idx) => {
                let pos = match edge_idx {
                    1 => BarPosition::Top,
                    2 => BarPosition::Left,
                    3 => BarPosition::Right,
                    _ => BarPosition::Bottom,
                };
                self.cfg.monitor_positions.insert(mon_idx, pos);
                if self.cfg.monitor_mode == BS_MONITOR_PRIMARY
                    || (self.cfg.monitor_mode == BS_MONITOR_SPECIFIC
                        && self.cfg.target_monitor == mon_idx)
                {
                    self.cfg.position = pos;
                }
                self.emit_config_changed();
            }
            ControlId::MonShardReset(mon_idx) => {
                self.cfg.monitor_shards.remove(&mon_idx);
                self.cfg.monitor_positions.remove(&mon_idx);
                self.emit_config_changed();
            }
            ControlId::MotionSeg(idx) => {
                self.cfg.motion = match idx {
                    0 => MotionPreset::Snappy,
                    2 => MotionPreset::Calm,
                    _ => MotionPreset::Smooth,
                };
                self.cfg.custom_stiffness = 0.0;
                self.cfg.custom_damping = 0.0;
                self.emit_config_changed();
            }
            ControlId::SearchAnimSeg(mode) => {
                self.cfg.search_morph_anim = mode.min(BS_SEARCH_ANIM_INSTANT);
                self.emit_config_changed();
            }
            ControlId::HotkeySeg(hk) => {
                self.cfg.launcher_hotkey = hk.min(BS_HOTKEY_DISABLED);
                self.emit_config_changed();
            }
            ControlId::Toggle(tid) => {
                match tid {
                    ToggleId::ShowNetworkStats => {
                        self.cfg.show_network_stats = !self.cfg.show_network_stats
                    }
                    ToggleId::Clock24h => self.cfg.clock_24h = !self.cfg.clock_24h,
                    ToggleId::ClockSeconds => {
                        self.cfg.clock_show_seconds = !self.cfg.clock_show_seconds
                    }
                    ToggleId::ClockShowDate => {
                        self.cfg.clock_show_date = !self.cfg.clock_show_date
                    }
                    ToggleId::ShowCpu => self.cfg.show_cpu = !self.cfg.show_cpu,
                    ToggleId::ShowRam => self.cfg.show_ram = !self.cfg.show_ram,
                    ToggleId::ShowGpu => self.cfg.show_gpu = !self.cfg.show_gpu,
                    ToggleId::AudioReactivePill => {
                        self.cfg.audio_reactive_pill = !self.cfg.audio_reactive_pill
                    }
                    ToggleId::ThermalPulseGlow => {
                        self.cfg.thermal_pulse_glow = !self.cfg.thermal_pulse_glow
                    }
                    ToggleId::SuppressInGame => {
                        self.cfg.suppress_hotkey_in_game = !self.cfg.suppress_hotkey_in_game
                    }
                    ToggleId::ReplaceWinKey => {
                        self.cfg.replace_win_key = !self.cfg.replace_win_key
                    }
                    ToggleId::AutoHideFullscreen => {
                        self.cfg.auto_hide_in_fullscreen_game =
                            !self.cfg.auto_hide_in_fullscreen_game
                    }
                    ToggleId::HideOnlyGameMonitor => {
                        self.cfg.hide_only_game_monitor = !self.cfg.hide_only_game_monitor
                    }
                    ToggleId::ScreenshotFlyIn => {
                        self.cfg.screenshot_flyin_enabled = !self.cfg.screenshot_flyin_enabled
                    }
                    ToggleId::SingleMonitorPrtSc => {
                        self.cfg.single_monitor_prtsc = !self.cfg.single_monitor_prtsc
                    }
                    ToggleId::IndexGames => self.cfg.index_games = !self.cfg.index_games,
                    ToggleId::IndexApps => self.cfg.index_apps = !self.cfg.index_apps,
                    ToggleId::IndexWindows => self.cfg.index_windows = !self.cfg.index_windows,
                    ToggleId::IndexCommands => self.cfg.index_commands = !self.cfg.index_commands,
                    ToggleId::EditModeSnap => self.cfg.edit_mode_snap = !self.cfg.edit_mode_snap,
                    ToggleId::AutoSwitchProfiles => {
                        self.cfg.auto_switch_profiles = !self.cfg.auto_switch_profiles
                    }
                    ToggleId::BackdropBlur => {
                        self.cfg.backdrop_blur = !self.cfg.backdrop_blur
                    }
                    ToggleId::ReplaceTaskbar => {
                        self.cfg.replace_taskbar = !self.cfg.replace_taskbar
                    }
                    ToggleId::FullHeightWindows => {
                        self.cfg.full_height_windows = !self.cfg.full_height_windows
                    }
                    ToggleId::AutoHideBar => {
                        self.cfg.auto_hide_bar = !self.cfg.auto_hide_bar
                    }
                    ToggleId::StartWithWindows => {
                        self.start_with_windows = !self.start_with_windows;
                        self.events
                            .push_back(StudioEvent::ToggleStartWithWindows(self.start_with_windows));
                        self.wake_host();
                        return;
                    }
                }
                self.emit_config_changed();
            }
            ControlId::Slider(sid) => {
                if let Some(sz) = self.slider_zones.iter().copied().find(|s| s.id == sid) {
                    self.dragging_slider = Some(sz);
                    unsafe {
                        SetCapture(hwnd);
                    }
                    self.apply_slider_x(sz, x);
                }
            }
        }
    }
}

fn set_f32(slot: &mut f32, val: f32) -> bool {
    if (*slot - val).abs() > 0.0005 {
        *slot = val;
        true
    } else {
        false
    }
}

/// Native frosted-glass Customization Studio window.
pub struct StudioWindow {
    hwnd: HWND,
    surface: WindowSurface,
    state: Box<StudioWndState>,
    open_target: bool,
}

impl StudioWindow {
    pub fn new(
        gfx: &GraphicsCore,
        host_hwnd: HWND,
        notify_msg: u32,
    ) -> windows::core::Result<Self> {
        let hinstance = unsafe { GetModuleHandleW(None)? };
        let cls = HSTRING::from(STUDIO_CLASS);
        let title = HSTRING::from(STUDIO_TITLE);

        let wc = WNDCLASSW {
            lpfnWndProc: Some(studio_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(cls.as_ptr()),
            ..Default::default()
        };
        unsafe {
            RegisterClassW(&wc);
        }

        let ex_style = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP;
        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                PCWSTR(cls.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                -2200,
                -2200,
                SURF_W as i32,
                SURF_H as i32,
                HWND::default(),
                None,
                hinstance,
                None,
            )?
        };

        let surface = gfx.create_surface(hwnd, SURF_W as u32, SURF_H as u32, 96.0)?;

        let mut state = Box::new(StudioWndState {
            host_hwnd,
            notify_msg,
            dpi: 96.0,
            active_tab: BS_STUDIO_TAB_GLASS,
            tab_dirty_for_core: false,
            cfg: HostConfig::default(),
            monitors: Vec::new(),
            selected_monitor_idx: 0,
            active_profile: "Default".to_string(),
            profile_names: vec![
                "Default".to_string(),
                "Work".to_string(),
                "Gaming".to_string(),
                "Minimal".to_string(),
            ],
            replacing_taskbar: true,
            watchdog_active: true,
            start_with_windows: crate::taskbar::is_start_with_windows_enabled(),
            events: VecDeque::new(),
            hit_zones: Vec::with_capacity(72),
            slider_zones: Vec::with_capacity(16),
            hover: None,
            dragging_slider: None,
            dragging_window: false,
            drag_start_cursor: POINT::default(),
            drag_start_win: POINT::default(),
            tracking_mouse: false,
            is_visible: false,
            pending_close: false,
        });

        unsafe {
            SetWindowLongPtrW(
                hwnd,
                GWL_USERDATA,
                (&mut *state as *mut StudioWndState) as isize,
            );
        }

        Ok(Self {
            hwnd,
            surface,
            state,
            open_target: false,
        })
    }

    pub fn hwnd(&self) -> Option<HWND> {
        (!self.hwnd.0.is_null()).then_some(self.hwnd)
    }

    pub fn is_open(&self) -> bool {
        self.open_target || self.state.is_visible
    }

    pub fn open(
        &mut self,
        mon: &MonitorInfo,
        cfg: &HostConfig,
        monitors: &[MonitorInfo],
        core: &BloodCore,
    ) {
        self.open_target = true;
        self.state.is_visible = true;
        self.state.pending_close = false;
        self.state.cfg = cfg.clone();
        self.state.monitors = monitors.to_vec();
        self.state.hover = None;
        self.state.dragging_slider = None;
        self.state.dragging_window = false;
        self.state.events.clear();

        self.position_on_monitor(mon);

        core.studio_set_tab(self.state.active_tab);
        core.studio_set_open(true);

        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
        }
    }

    pub fn close(&mut self, core: &BloodCore) {
        self.open_target = false;
        self.state.dragging_slider = None;
        self.state.dragging_window = false;
        core.studio_set_open(false);
    }

    pub fn set_tab(&mut self, tab: u32, core: &BloodCore) {
        let clamped = tab.min(BS_STUDIO_TAB_COUNT - 1);
        self.state.active_tab = clamped;
        self.state.tab_dirty_for_core = false;
        core.studio_set_tab(clamped);
    }

    pub fn sync_config(&mut self, cfg: &HostConfig, monitors: &[MonitorInfo]) {
        self.state.cfg = cfg.clone();
        self.state.monitors = monitors.to_vec();
    }

    /// Updates the Named Profiles list displayed on Tab 5 (Profiles & Edit).
    pub fn sync_profiles(&mut self, active: &str, profile_names: &[String]) {
        self.state.active_profile = active.to_string();
        if !profile_names.is_empty() {
            self.state.profile_names = profile_names.to_vec();
        }
    }

    /// Updates the Taskbar Replacement status banner shown in Tab 1 (Displays & Layout).
    pub fn set_taskbar_status(&mut self, replacing_taskbar: bool, watchdog_active: bool) {
        self.state.replacing_taskbar = replacing_taskbar;
        self.state.watchdog_active = watchdog_active;
        self.state.start_with_windows = crate::taskbar::is_start_with_windows_enabled();
    }

    pub fn drain_events(&mut self) -> Vec<StudioEvent> {
        self.state.events.drain(..).collect()
    }

    fn position_on_monitor(&mut self, mon: &MonitorInfo) {
        self.state.dpi = mon.dpi;
        let scale = mon.dpi_scale();
        let w_px = (SURF_W * scale).round().max(1.0) as i32;
        let h_px = (SURF_H * scale).round().max(1.0) as i32;

        let work_w = (mon.rc_work.right - mon.rc_work.left).max(w_px);
        let work_h = (mon.rc_work.bottom - mon.rc_work.top).max(h_px);

        let x = mon.rc_work.left + (work_w - w_px) / 2;
        let y = (mon.rc_work.top + (work_h - h_px) / 2)
            .clamp(mon.rc_work.top + 8, (mon.rc_work.bottom - h_px - 8).max(mon.rc_work.top));

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y,
                w_px,
                h_px,
                SWP_SHOWWINDOW,
            );
        }
        let _ = self.surface.resize(w_px as u32, h_px as u32, mon.dpi);
    }

    pub fn render(
        &mut self,
        gfx: &GraphicsCore,
        core: &BloodCore,
    ) -> windows::core::Result<()> {
        if self.state.pending_close {
            self.state.pending_close = false;
            self.close(core);
        }
        if self.state.tab_dirty_for_core {
            self.state.tab_dirty_for_core = false;
            core.studio_set_tab(self.state.active_tab);
        }

        let st = core.studio_get_state();
        if st.open == 0 && st.open_progress <= 0.01 {
            if self.state.is_visible {
                self.state.is_visible = false;
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
            }
            return Ok(());
        }
        if !self.state.is_visible {
            return Ok(());
        }

        let palette = core.get_palette();
        let alpha = st.open_progress.clamp(0.0, 1.0);
        let pop_y = (1.0 - alpha) * 12.0;

        let card = BsRect {
            x: CARD_X,
            y: CARD_Y + pop_y,
            w: CARD_W,
            h: CARD_H,
            radius: CARD_RADIUS,
        };

        let live_blur = self.state.cfg.backdrop_blur && self.surface.has_live_blur();
        if live_blur && alpha > 0.01 {
            self.surface.set_backdrop_regions(&[BackdropRegion {
                x: card.x,
                y: card.y,
                w: card.w,
                h: card.h,
                radius: card.radius,
                opacity: alpha,
            }]);
        } else {
            self.surface.set_backdrop_regions(&[]);
        }

        let mut hit_zones = Vec::with_capacity(72);
        let mut slider_zones = Vec::with_capacity(16);

        unsafe {
            let ctx = &self.surface.d2d_ctx;
            ctx.BeginDraw();
            ctx.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            if alpha > 0.01 {
                draw_studio_glass_shell(ctx, &palette, card, alpha, live_blur)?;

                let text_pri =
                    ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
                let text_sec =
                    ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;
                let accent_br = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha), None)?;
                let div_br = ctx.CreateSolidColorBrush(
                    &to_d2d(palette.glass_border, alpha * 0.50),
                    None,
                )?;

                // Sidebar subtle translucent pane
                let sb_rect = BsRect {
                    x: card.x + 1.0,
                    y: card.y + 1.0,
                    w: SIDEBAR_W,
                    h: card.h - 2.0,
                    radius: CARD_RADIUS - 1.0,
                };
                let sb_bg = ctx.CreateSolidColorBrush(
                    &to_d2d(
                        BsColor {
                            r: palette.shadow.r,
                            g: palette.shadow.g,
                            b: palette.shadow.b,
                            a: if self.state.cfg.theme == ThemeMode::Light {
                                0.05
                            } else {
                                0.22
                            },
                        },
                        alpha,
                    ),
                    None,
                )?;
                ctx.FillRoundedRectangle(&to_rounded(sb_rect), &sb_bg);

                let split_x = card.x + SIDEBAR_W;
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: split_x,
                        y: card.y + 14.0,
                    },
                    D2D_POINT_2F {
                        x: split_x,
                        y: card.y + card.h - 14.0,
                    },
                    &div_br,
                    1.0,
                    None,
                );

                // Brand title in top-left of sidebar
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: card.x + 26.0,
                            y: card.y + 29.0,
                        },
                        radiusX: 5.0,
                        radiusY: 5.0,
                    },
                    &accent_br,
                );
                draw_text(
                    ctx,
                    &gfx.fonts.panel_title,
                    "BloodShard",
                    D2D_RECT_F {
                        left: card.x + 38.0,
                        top: card.y + 14.0,
                        right: split_x - 10.0,
                        bottom: card.y + 34.0,
                    },
                    &text_pri,
                );
                draw_text(
                    ctx,
                    &gfx.fonts.metric_lbl,
                    &format!("STUDIO · v{APP_VERSION}"),
                    D2D_RECT_F {
                        left: card.x + 38.0,
                        top: card.y + 33.0,
                        right: split_x - 10.0,
                        bottom: card.y + 48.0,
                    },
                    &accent_br,
                );

                // Left sidebar navigation tabs (6 tabs)
                let mut tab_y = card.y + 66.0;
                for (i, label) in TAB_LABELS.iter().enumerate() {
                    let tab_id = i as u32;
                    let tr = BsRect {
                        x: card.x + 14.0,
                        y: tab_y,
                        w: SIDEBAR_W - 28.0,
                        h: 38.0,
                        radius: 10.0,
                    };
                    hit_zones.push(HitZone {
                        id: ControlId::Tab(tab_id),
                        rect: tr,
                    });

                    let active = self.state.active_tab == tab_id;
                    let hovered = self.state.hover == Some(ControlId::Tab(tab_id));

                    if active || hovered {
                        let bg_col = if active {
                            BsColor {
                                r: palette.accent.r,
                                g: palette.accent.g,
                                b: palette.accent.b,
                                a: 0.24,
                            }
                        } else {
                            BsColor {
                                r: palette.text_primary.r,
                                g: palette.text_primary.g,
                                b: palette.text_primary.b,
                                a: 0.09,
                            }
                        };
                        let bg_br = ctx.CreateSolidColorBrush(&to_d2d(bg_col, alpha), None)?;
                        ctx.FillRoundedRectangle(&to_rounded(tr), &bg_br);

                        if active {
                            let bar = BsRect {
                                x: tr.x + 2.5,
                                y: tr.y + 8.0,
                                w: 3.0,
                                h: tr.h - 16.0,
                                radius: 1.5,
                            };
                            ctx.FillRoundedRectangle(&to_rounded(bar), &accent_br);
                            let rim = ctx.CreateSolidColorBrush(
                                &to_d2d(palette.accent, alpha * 0.45),
                                None,
                            )?;
                            ctx.DrawRoundedRectangle(&to_rounded(tr), &rim, 0.9, None);
                        }
                    }

                    let lbl_br = if active { &text_pri } else { &text_sec };
                    draw_text(
                        ctx,
                        &gfx.fonts.panel_body,
                        label,
                        D2D_RECT_F {
                            left: tr.x + 14.0,
                            top: tr.y,
                            right: tr.x + tr.w - 8.0,
                            bottom: tr.y + tr.h,
                        },
                        lbl_br,
                    );
                    tab_y += 43.0;
                }

                // Active profile pill + Live Preview indicator + Reset Defaults button
                let ok_br = ctx.CreateSolidColorBrush(&to_d2d(palette.ok_color, alpha), None)?;
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: card.x + 24.0,
                            y: card.y + card.h - 70.0,
                        },
                        radiusX: 3.8,
                        radiusY: 3.8,
                    },
                    &ok_br,
                );
                draw_text(
                    ctx,
                    &gfx.fonts.metric_lbl,
                    &format!("Profile: {}", truncate_chars(&self.state.active_profile, 14)),
                    D2D_RECT_F {
                        left: card.x + 34.0,
                        top: card.y + card.h - 80.0,
                        right: split_x - 10.0,
                        bottom: card.y + card.h - 60.0,
                    },
                    &text_sec,
                );

                let reset_r = BsRect {
                    x: card.x + 14.0,
                    y: card.y + card.h - 48.0,
                    w: SIDEBAR_W - 28.0,
                    h: 32.0,
                    radius: 9.0,
                };
                hit_zones.push(HitZone {
                    id: ControlId::ResetBtn,
                    rect: reset_r,
                });
                let reset_hov = self.state.hover == Some(ControlId::ResetBtn);
                let reset_bg = ctx.CreateSolidColorBrush(
                    &to_d2d(
                        if reset_hov {
                            palette.accent
                        } else {
                            palette.text_primary
                        },
                        alpha * if reset_hov { 0.25 } else { 0.09 },
                    ),
                    None,
                )?;
                ctx.FillRoundedRectangle(&to_rounded(reset_r), &reset_bg);
                let reset_rim = ctx.CreateSolidColorBrush(
                    &to_d2d(
                        if reset_hov {
                            palette.accent
                        } else {
                            palette.glass_border
                        },
                        alpha * 0.75,
                    ),
                    None,
                )?;
                ctx.DrawRoundedRectangle(&to_rounded(reset_r), &reset_rim, 0.9, None);
                draw_text(
                    ctx,
                    &gfx.fonts.button_lbl,
                    "Reset to Defaults",
                    to_rect(reset_r),
                    &text_pri,
                );

                // Top Header Bar
                let content_x = split_x + 24.0;
                let content_w = card.w - SIDEBAR_W - 48.0;
                let tab_title = TAB_LABELS
                    .get(self.state.active_tab as usize)
                    .copied()
                    .unwrap_or("Glass & Theme");
                draw_text(
                    ctx,
                    &gfx.fonts.studio_header,
                    tab_title,
                    D2D_RECT_F {
                        left: content_x,
                        top: card.y + 12.0,
                        right: card.x + card.w - 58.0,
                        bottom: card.y + TITLEBAR_H - 6.0,
                    },
                    &text_pri,
                );

                let close_r = BsRect {
                    x: card.x + card.w - 44.0,
                    y: card.y + 14.0,
                    w: 28.0,
                    h: 28.0,
                    radius: 9.0,
                };
                hit_zones.push(HitZone {
                    id: ControlId::CloseBtn,
                    rect: close_r,
                });
                let close_hov = self.state.hover == Some(ControlId::CloseBtn);
                let close_bg = ctx.CreateSolidColorBrush(
                    &to_d2d(
                        if close_hov {
                            palette.crit_color
                        } else {
                            palette.text_primary
                        },
                        alpha * if close_hov { 0.85 } else { 0.10 },
                    ),
                    None,
                )?;
                ctx.FillRoundedRectangle(&to_rounded(close_r), &close_bg);
                draw_text(ctx, &gfx.fonts.button_lbl, "×", to_rect(close_r), &text_pri);

                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: content_x,
                        y: card.y + TITLEBAR_H,
                    },
                    D2D_POINT_2F {
                        x: content_x + content_w,
                        y: card.y + TITLEBAR_H,
                    },
                    &div_br,
                    1.0,
                    None,
                );

                let body_y = card.y + TITLEBAR_H + 16.0;
                let mut ui = UiDrawCtx {
                    ctx,
                    gfx,
                    palette: &palette,
                    alpha,
                    hover: self.state.hover,
                    dragging: self.state.dragging_slider.map(|s| s.id),
                    hit_zones: &mut hit_zones,
                    slider_zones: &mut slider_zones,
                };

                match self.state.active_tab {
                    BS_STUDIO_TAB_GLASS => {
                        draw_tab_glass(&mut ui, &self.state.cfg, content_x, body_y, content_w)?
                    }
                    BS_STUDIO_TAB_DISPLAYS => draw_tab_displays(
                        &mut ui,
                        &self.state.cfg,
                        &self.state.monitors,
                        self.state.selected_monitor_idx,
                        self.state.replacing_taskbar,
                        self.state.watchdog_active,
                        self.state.start_with_windows,
                        content_x,
                        body_y,
                        content_w,
                    )?,
                    BS_STUDIO_TAB_MOTION => {
                        draw_tab_motion(&mut ui, &self.state.cfg, content_x, body_y, content_w)?
                    }
                    BS_STUDIO_TAB_SHARDS => {
                        draw_tab_shards(&mut ui, &self.state.cfg, content_x, body_y, content_w)?
                    }
                    BS_STUDIO_TAB_LAUNCHER => {
                        draw_tab_launcher(&mut ui, &self.state.cfg, content_x, body_y, content_w)?
                    }
                    BS_STUDIO_TAB_PROFILES => draw_tab_profiles(
                        &mut ui,
                        &self.state.cfg,
                        &self.state.active_profile,
                        &self.state.profile_names,
                        content_x,
                        body_y,
                        content_w,
                    )?,
                    _ => draw_tab_glass(&mut ui, &self.state.cfg, content_x, body_y, content_w)?,
                }
            }

            ctx.EndDraw(None, None)?;
        }

        self.state.hit_zones = hit_zones;
        self.state.slider_zones = slider_zones;
        self.surface.present()
    }
}

impl Drop for StudioWindow {
    fn drop(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWL_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

// ============================================================================
// Reusable Native Direct2D Control Primitives
// ============================================================================

struct UiDrawCtx<'a> {
    ctx: &'a ID2D1DeviceContext,
    gfx: &'a GraphicsCore,
    palette: &'a BsPalette,
    alpha: f32,
    hover: Option<ControlId>,
    dragging: Option<SliderId>,
    hit_zones: &'a mut Vec<HitZone>,
    slider_zones: &'a mut Vec<SliderZone>,
}

impl<'a> UiDrawCtx<'a> {
    unsafe fn section_label(&self, x: f32, y: f32, w: f32, text: &str) -> windows::core::Result<()> {
        let br = self
            .ctx
            .CreateSolidColorBrush(&to_d2d(self.palette.text_secondary, self.alpha), None)?;
        draw_text(
            self.ctx,
            &self.gfx.fonts.studio_section,
            text,
            D2D_RECT_F {
                left: x,
                top: y,
                right: x + w,
                bottom: y + 20.0,
            },
            &br,
        );
        Ok(())
    }

    unsafe fn segmented_row(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        label: &str,
        options: &[(&str, ControlId)],
        active_idx: usize,
    ) -> windows::core::Result<f32> {
        let pri = self
            .ctx
            .CreateSolidColorBrush(&to_d2d(self.palette.text_primary, self.alpha), None)?;
        let sec = self
            .ctx
            .CreateSolidColorBrush(&to_d2d(self.palette.text_secondary, self.alpha), None)?;
        let white = self.ctx.CreateSolidColorBrush(
            &D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: self.alpha,
            },
            None,
        )?;

        draw_text(
            self.ctx,
            &self.gfx.fonts.panel_body,
            label,
            D2D_RECT_F {
                left: x,
                top: y,
                right: x + w * 0.40,
                bottom: y + 32.0,
            },
            &pri,
        );

        let seg_x = x + w * 0.40;
        let seg_w = w * 0.60;
        let track = BsRect {
            x: seg_x,
            y,
            w: seg_w,
            h: 32.0,
            radius: 10.0,
        };
        let track_bg = self.ctx.CreateSolidColorBrush(
            &to_d2d(self.palette.text_primary, self.alpha * 0.08),
            None,
        )?;
        self.ctx
            .FillRoundedRectangle(&to_rounded(track), &track_bg);

        let n = options.len().max(1) as f32;
        let pad = 3.0;
        let btn_w = (seg_w - pad * 2.0) / n;
        for (i, &(opt_lbl, cid)) in options.iter().enumerate() {
            let br_rect = BsRect {
                x: seg_x + pad + (i as f32) * btn_w,
                y: y + pad,
                w: btn_w,
                h: 32.0 - pad * 2.0,
                radius: 7.5,
            };
            self.hit_zones.push(HitZone {
                id: cid,
                rect: br_rect,
            });
            let active = i == active_idx;
            let hovered = self.hover == Some(cid);
            if active {
                let acc = self.ctx.CreateSolidColorBrush(
                    &to_d2d(self.palette.accent, self.alpha * 0.90),
                    None,
                )?;
                self.ctx.FillRoundedRectangle(&to_rounded(br_rect), &acc);
            } else if hovered {
                let hov = self.ctx.CreateSolidColorBrush(
                    &to_d2d(self.palette.text_primary, self.alpha * 0.12),
                    None,
                )?;
                self.ctx.FillRoundedRectangle(&to_rounded(br_rect), &hov);
            }
            let txt_br = if active { &white } else { &sec };
            draw_text(
                self.ctx,
                &self.gfx.fonts.button_lbl,
                opt_lbl,
                to_rect(br_rect),
                txt_br,
            );
        }

        Ok(y + 42.0)
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn slider_row(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        label: &str,
        value_text: &str,
        id: SliderId,
        val: f32,
        min: f32,
        max: f32,
        step: f32,
    ) -> windows::core::Result<f32> {
        let pri = self
            .ctx
            .CreateSolidColorBrush(&to_d2d(self.palette.text_primary, self.alpha), None)?;
        let acc = self
            .ctx
            .CreateSolidColorBrush(&to_d2d(self.palette.accent, self.alpha), None)?;

        draw_text(
            self.ctx,
            &self.gfx.fonts.panel_body,
            label,
            D2D_RECT_F {
                left: x,
                top: y,
                right: x + w - 96.0,
                bottom: y + 20.0,
            },
            &pri,
        );
        draw_text(
            self.ctx,
            &self.gfx.fonts.metric_val,
            value_text,
            D2D_RECT_F {
                left: x + w - 104.0,
                top: y,
                right: x + w,
                bottom: y + 20.0,
            },
            &acc,
        );

        let track_y = y + 25.0;
        let track = BsRect {
            x,
            y: track_y,
            w,
            h: 6.0,
            radius: 3.0,
        };
        let hit_r = BsRect {
            x: x - 8.0,
            y: track_y - 10.0,
            w: w + 16.0,
            h: 26.0,
            radius: 6.0,
        };
        self.hit_zones.push(HitZone {
            id: ControlId::Slider(id),
            rect: hit_r,
        });
        self.slider_zones.push(SliderZone {
            id,
            track,
            min,
            max,
            step,
        });

        let track_bg = self.ctx.CreateSolidColorBrush(
            &to_d2d(self.palette.text_primary, self.alpha * 0.14),
            None,
        )?;
        self.ctx
            .FillRoundedRectangle(&to_rounded(track), &track_bg);

        let frac = ((val - min) / (max - min).max(0.0001)).clamp(0.0, 1.0);
        let fill_w = (w * frac).max(6.0);
        let fill = BsRect {
            x,
            y: track_y,
            w: fill_w,
            h: 6.0,
            radius: 3.0,
        };
        self.ctx.FillRoundedRectangle(&to_rounded(fill), &acc);

        let thumb_x = x + w * frac;
        let thumb_y = track_y + 3.0;
        let active = self.dragging == Some(id) || self.hover == Some(ControlId::Slider(id));
        if active {
            let halo = self.ctx.CreateSolidColorBrush(
                &to_d2d(self.palette.accent_glow, self.alpha * 0.45),
                None,
            )?;
            self.ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: thumb_x,
                        y: thumb_y,
                    },
                    radiusX: 11.5,
                    radiusY: 11.5,
                },
                &halo,
            );
        }
        let white = self.ctx.CreateSolidColorBrush(
            &D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: self.alpha,
            },
            None,
        )?;
        self.ctx.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: thumb_x,
                    y: thumb_y,
                },
                radiusX: if active { 8.0 } else { 7.0 },
                radiusY: if active { 8.0 } else { 7.0 },
            },
            &white,
        );
        self.ctx.DrawEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: thumb_x,
                    y: thumb_y,
                },
                radiusX: if active { 8.0 } else { 7.0 },
                radiusY: if active { 8.0 } else { 7.0 },
            },
            &acc,
            2.0,
            None,
        );

        Ok(y + 44.0)
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn toggle_tile(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: &str,
        sub: Option<&str>,
        id: ToggleId,
        checked: bool,
    ) -> windows::core::Result<()> {
        let tile = BsRect {
            x,
            y,
            w,
            h,
            radius: 11.0,
        };
        let cid = ControlId::Toggle(id);
        self.hit_zones.push(HitZone { id: cid, rect: tile });
        let hovered = self.hover == Some(cid);

        let bg = self.ctx.CreateSolidColorBrush(
            &to_d2d(
                self.palette.text_primary,
                self.alpha * if hovered { 0.13 } else { 0.06 },
            ),
            None,
        )?;
        self.ctx.FillRoundedRectangle(&to_rounded(tile), &bg);

        let rim = self.ctx.CreateSolidColorBrush(
            &to_d2d(
                if checked {
                    self.palette.accent
                } else {
                    self.palette.glass_border
                },
                self.alpha * if checked { 0.42 } else { 0.35 },
            ),
            None,
        )?;
        self.ctx
            .DrawRoundedRectangle(&to_rounded(tile), &rim, 0.9, None);

        let pri = self
            .ctx
            .CreateSolidColorBrush(&to_d2d(self.palette.text_primary, self.alpha), None)?;
        let sec = self
            .ctx
            .CreateSolidColorBrush(&to_d2d(self.palette.text_secondary, self.alpha), None)?;

        if let Some(sub_text) = sub {
            draw_text(
                self.ctx,
                &self.gfx.fonts.panel_body,
                label,
                D2D_RECT_F {
                    left: x + 12.0,
                    top: y + 5.0,
                    right: x + w - 58.0,
                    bottom: y + 24.0,
                },
                &pri,
            );
            draw_text(
                self.ctx,
                &self.gfx.fonts.metric_lbl,
                sub_text,
                D2D_RECT_F {
                    left: x + 12.0,
                    top: y + 23.0,
                    right: x + w - 58.0,
                    bottom: y + h - 4.0,
                },
                &sec,
            );
        } else {
            draw_text(
                self.ctx,
                &self.gfx.fonts.panel_body,
                label,
                D2D_RECT_F {
                    left: x + 12.0,
                    top: y,
                    right: x + w - 58.0,
                    bottom: y + h,
                },
                &pri,
            );
        }

        let sw_w = 40.0;
        let sw_h = 22.0;
        let sw = BsRect {
            x: x + w - sw_w - 12.0,
            y: y + (h - sw_h) * 0.5,
            w: sw_w,
            h: sw_h,
            radius: sw_h * 0.5,
        };
        let sw_bg = self.ctx.CreateSolidColorBrush(
            &to_d2d(
                if checked {
                    self.palette.accent
                } else {
                    self.palette.text_secondary
                },
                self.alpha * if checked { 0.92 } else { 0.30 },
            ),
            None,
        )?;
        self.ctx.FillRoundedRectangle(&to_rounded(sw), &sw_bg);

        let knob_x = if checked {
            sw.x + sw.w - 11.0
        } else {
            sw.x + 11.0
        };
        let white = self.ctx.CreateSolidColorBrush(
            &D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: self.alpha,
            },
            None,
        )?;
        self.ctx.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: knob_x,
                    y: sw.y + sw.h * 0.5,
                },
                radiusX: 7.5,
                radiusY: 7.5,
            },
            &white,
        );
        Ok(())
    }
}

// ============================================================================
// 6 Tab Renderers
// ============================================================================

unsafe fn draw_tab_glass(
    ui: &mut UiDrawCtx<'_>,
    cfg: &HostConfig,
    x: f32,
    mut y: f32,
    w: f32,
) -> windows::core::Result<()> {
    y = ui.segmented_row(
        x,
        y,
        w,
        "Glass Theme",
        &[
            ("Dark Glass", ControlId::ThemeSeg(0)),
            ("Light Glass", ControlId::ThemeSeg(1)),
        ],
        if cfg.theme == ThemeMode::Light { 1 } else { 0 },
    )?;

    ui.section_label(x, y + 2.0, w * 0.6, "Accent Color")?;
    let hex_str = if cfg.use_wallpaper_accent {
        "Wallpaper Adaptive".to_string()
    } else {
        format!("#{:02X}{:02X}{:02X}", cfg.accent_r, cfg.accent_g, cfg.accent_b)
    };
    let acc_br = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.accent, ui.alpha), None)?;
    draw_text(
        ui.ctx,
        &ui.gfx.fonts.metric_val,
        &hex_str,
        D2D_RECT_F {
            left: x + w * 0.55,
            top: y + 2.0,
            right: x + w,
            bottom: y + 22.0,
        },
        &acc_br,
    );
    y += 26.0;

    let swatch_slot = w / (ACCENT_SWATCHES.len() as f32);
    let sec_br = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.text_secondary, ui.alpha), None)?;
    let white_br = ui.ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: ui.alpha,
        },
        None,
    )?;

    for (i, sw) in ACCENT_SWATCHES.iter().enumerate() {
        let cx = x + (i as f32 + 0.5) * swatch_slot;
        let cy = y + 17.0;
        let hit = BsRect {
            x: cx - 26.0,
            y: cy - 17.0,
            w: 52.0,
            h: 52.0,
            radius: 10.0,
        };
        let cid = ControlId::Swatch(i);
        ui.hit_zones.push(HitZone { id: cid, rect: hit });

        let selected = if sw.is_wallpaper {
            cfg.use_wallpaper_accent
        } else {
            !cfg.use_wallpaper_accent
                && cfg.accent_r == sw.rgb.0
                && cfg.accent_g == sw.rgb.1
                && cfg.accent_b == sw.rgb.2
        };
        let hovered = ui.hover == Some(cid);

        if selected || hovered {
            let ring = ui.ctx.CreateSolidColorBrush(
                &to_d2d(
                    if selected {
                        ui.palette.text_primary
                    } else {
                        ui.palette.glass_border
                    },
                    ui.alpha * if selected { 0.90 } else { 0.55 },
                ),
                None,
            )?;
            ui.ctx.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: 17.0,
                    radiusY: 17.0,
                },
                &ring,
                2.0,
                None,
            );
        }

        if sw.is_wallpaper {
            let stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: D2D1_COLOR_F {
                        r: 0.96,
                        g: 0.25,
                        b: 0.45,
                        a: ui.alpha,
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 0.5,
                    color: D2D1_COLOR_F {
                        r: 0.25,
                        g: 0.78,
                        b: 0.96,
                        a: ui.alpha,
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: D2D1_COLOR_F {
                        r: 0.55,
                        g: 0.36,
                        b: 0.96,
                        a: ui.alpha,
                    },
                },
            ];
            let col = ID2D1RenderTarget::CreateGradientStopCollection(
                ui.ctx,
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let grad = ui.ctx.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F {
                        x: cx - 13.0,
                        y: cy - 13.0,
                    },
                    endPoint: D2D_POINT_2F {
                        x: cx + 13.0,
                        y: cy + 13.0,
                    },
                },
                None,
                &col,
            )?;
            ui.ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: 13.0,
                    radiusY: 13.0,
                },
                &grad,
            );
        } else {
            let sw_br = ui.ctx.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: sw.rgb.0 as f32 / 255.0,
                    g: sw.rgb.1 as f32 / 255.0,
                    b: sw.rgb.2 as f32 / 255.0,
                    a: ui.alpha,
                },
                None,
            )?;
            ui.ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: 13.0,
                    radiusY: 13.0,
                },
                &sw_br,
            );
        }

        if selected {
            draw_text(
                ui.ctx,
                &ui.gfx.fonts.badge_small,
                "✓",
                D2D_RECT_F {
                    left: cx - 12.0,
                    top: cy - 12.0,
                    right: cx + 12.0,
                    bottom: cy + 12.0,
                },
                &white_br,
            );
        }

        draw_text(
            ui.ctx,
            &ui.gfx.fonts.badge_small,
            sw.name,
            D2D_RECT_F {
                left: cx - 32.0,
                top: cy + 18.0,
                right: cx + 32.0,
                bottom: cy + 34.0,
            },
            &sec_br,
        );
    }
    y += 62.0;

    y = ui.slider_row(
        x,
        y,
        w,
        "Glass Opacity",
        &format!("{:.0}%", cfg.opacity * 100.0),
        SliderId::Opacity,
        cfg.opacity,
        0.35,
        0.98,
        0.01,
    )?;
    y = ui.slider_row(
        x,
        y,
        w,
        "Wallpaper Tint Strength",
        &format!("{:.0}%", cfg.wallpaper_tint_strength * 100.0),
        SliderId::WallpaperTint,
        cfg.wallpaper_tint_strength,
        0.0,
        1.0,
        0.02,
    )?;
    y = ui.slider_row(
        x,
        y,
        w,
        "Shard Corner Radius",
        &format!("{:.0} px", cfg.corner_radius),
        SliderId::CornerRadius,
        cfg.corner_radius,
        8.0,
        28.0,
        1.0,
    )?;
    y = ui.slider_row(
        x,
        y,
        w,
        "Glass Border Glow",
        &format!("{:.0}%", cfg.border_glow * 100.0),
        SliderId::BorderGlow,
        cfg.border_glow,
        0.0,
        1.0,
        0.05,
    )?;

    // v0.05 Live Frosted Backdrop + Reactive Effects toggles
    ui.toggle_tile(
        x,
        y + 2.0,
        w,
        38.0,
        "Live Frosted Backdrop Blur",
        Some("Hardware Windows 11 Gaussian blur behind glass shards & panels"),
        ToggleId::BackdropBlur,
        cfg.backdrop_blur,
    )?;
    y += 44.0;

    let col_gap = 10.0;
    let half_w = (w - col_gap) * 0.5;
    ui.toggle_tile(
        x,
        y,
        half_w,
        40.0,
        "Audio-Reactive Pill",
        Some("Live equalizer & rim glow"),
        ToggleId::AudioReactivePill,
        cfg.audio_reactive_pill,
    )?;
    ui.toggle_tile(
        x + half_w + col_gap,
        y,
        half_w,
        40.0,
        "GPU Thermal Glow",
        Some("Breathing rim under load"),
        ToggleId::ThermalPulseGlow,
        cfg.thermal_pulse_glow,
    )?;
    y += 48.0;

    let font_idx = match cfg.ui_font_family.to_ascii_lowercase().as_str() {
        "segoe ui" => 1,
        "cascadia code" => 2,
        "bahnschrift" => 3,
        _ => 0,
    };
    y = ui.segmented_row(
        x,
        y,
        w,
        "UI Font Family",
        &[
            ("Segoe Var", ControlId::FontSeg(0)),
            ("Segoe UI", ControlId::FontSeg(1)),
            ("Cascadia", ControlId::FontSeg(2)),
            ("Bahnschrift", ControlId::FontSeg(3)),
        ],
        font_idx,
    )?;

    let _ = ui.segmented_row(
        x,
        y,
        w,
        "Button & Tile Style",
        &[
            ("Rounded", ControlId::ButtonStyleSeg(BTN_STYLE_ROUNDED)),
            ("Capsule", ControlId::ButtonStyleSeg(BTN_STYLE_CAPSULE)),
            ("Sharp", ControlId::ButtonStyleSeg(BTN_STYLE_SHARP)),
        ],
        cfg.button_style as usize,
    )?;

    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_tab_displays(
    ui: &mut UiDrawCtx<'_>,
    cfg: &HostConfig,
    monitors: &[MonitorInfo],
    selected_mon_idx: u32,
    replacing_taskbar: bool,
    watchdog_active: bool,
    start_with_windows: bool,
    x: f32,
    mut y: f32,
    w: f32,
) -> windows::core::Result<()> {
    // Taskbar Replacement Status readout pill
    let status_r = BsRect {
        x,
        y,
        w,
        h: 40.0,
        radius: 11.0,
    };
    let dot_col = if replacing_taskbar {
        ui.palette.ok_color
    } else {
        ui.palette.warn_color
    };
    let s_bg = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(dot_col, ui.alpha * 0.13), None)?;
    ui.ctx.FillRoundedRectangle(&to_rounded(status_r), &s_bg);
    let s_rim = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(dot_col, ui.alpha * 0.50), None)?;
    ui.ctx
        .DrawRoundedRectangle(&to_rounded(status_r), &s_rim, 0.9, None);
    let dot_br = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(dot_col, ui.alpha), None)?;
    ui.ctx.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F {
                x: x + 16.0,
                y: y + 20.0,
            },
            radiusX: 4.2,
            radiusY: 4.2,
        },
        &dot_br,
    );
    let pri_s = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.text_primary, ui.alpha), None)?;
    let sec_s = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.text_secondary, ui.alpha), None)?;
    let status_title = if replacing_taskbar && watchdog_active {
        "Replacing Windows Taskbar · Watchdog Active"
    } else if replacing_taskbar {
        "Replacing Windows Taskbar · --restore Available"
    } else {
        "--try Preview Mode · Windows Taskbar Visible"
    };
    let status_sub = if replacing_taskbar {
        "Bottom bar sits at rc_monitor.bottom · Side panels respected"
    } else {
        "Floating above rc_work.bottom · Run without --try to replace taskbar"
    };
    draw_text(
        ui.ctx,
        &ui.gfx.fonts.panel_body,
        status_title,
        D2D_RECT_F {
            left: x + 28.0,
            top: y + 3.0,
            right: x + w - 12.0,
            bottom: y + 21.0,
        },
        &pri_s,
    );
    draw_text(
        ui.ctx,
        &ui.gfx.fonts.metric_lbl,
        status_sub,
        D2D_RECT_F {
            left: x + 28.0,
            top: y + 20.0,
            right: x + w - 12.0,
            bottom: y + 37.0,
        },
        &sec_s,
    );
    y += 48.0;

    let col_gap = 10.0;
    let half_w = (w - col_gap) * 0.5;
    ui.toggle_tile(
        x,
        y,
        half_w,
        34.0,
        "Replace Taskbar",
        None,
        ToggleId::ReplaceTaskbar,
        cfg.replace_taskbar,
    )?;
    ui.toggle_tile(
        x + half_w + col_gap,
        y,
        half_w,
        34.0,
        "Full-Height Apps",
        None,
        ToggleId::FullHeightWindows,
        cfg.full_height_windows,
    )?;
    y += 40.0;
    ui.toggle_tile(
        x,
        y,
        half_w,
        34.0,
        "Auto-Hide (Edge Peek)",
        None,
        ToggleId::AutoHideBar,
        cfg.auto_hide_bar,
    )?;
    ui.toggle_tile(
        x + half_w + col_gap,
        y,
        half_w,
        34.0,
        "Start w/ Windows",
        None,
        ToggleId::StartWithWindows,
        start_with_windows,
    )?;
    y += 42.0;

    y = ui.segmented_row(
        x,
        y,
        w,
        "Display Mode",
        &[
            ("Primary", ControlId::MonitorModeSeg(BS_MONITOR_PRIMARY)),
            ("Specific", ControlId::MonitorModeSeg(BS_MONITOR_SPECIFIC)),
            ("All Monitors", ControlId::MonitorModeSeg(BS_MONITOR_ALL)),
        ],
        cfg.monitor_mode as usize,
    )?;

    ui.section_label(
        x,
        y,
        w,
        &format!(
            "Connected Displays ({}) · Always respects rcWork & side panels",
            monitors.len()
        ),
    )?;
    y += 24.0;

    let visible_mons = monitors.len().min(3).max(1);
    let card_gap = 10.0;
    let card_w = (w - card_gap * ((visible_mons - 1) as f32)) / (visible_mons as f32);
    let card_h = 54.0;

    let pri = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.text_primary, ui.alpha), None)?;
    let sec = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.text_secondary, ui.alpha), None)?;

    let sel_mon = monitors
        .iter()
        .find(|m| m.index == selected_mon_idx)
        .or_else(|| monitors.first())
        .map(|m| m.index)
        .unwrap_or(0);

    for (idx, mon) in monitors.iter().take(3).enumerate() {
        let mx = x + (idx as f32) * (card_w + card_gap);
        let mr = BsRect {
            x: mx,
            y,
            w: card_w,
            h: card_h,
            radius: 11.0,
        };
        let cid = ControlId::MonitorCard(mon.index);
        ui.hit_zones.push(HitZone { id: cid, rect: mr });

        let is_selected = mon.index == sel_mon;
        let is_active = match cfg.monitor_mode {
            BS_MONITOR_ALL => true,
            BS_MONITOR_SPECIFIC => cfg.target_monitor == mon.index,
            _ => mon.is_primary,
        };
        let hovered = ui.hover == Some(cid);

        let bg = ui.ctx.CreateSolidColorBrush(
            &to_d2d(
                if is_selected {
                    ui.palette.accent
                } else {
                    ui.palette.text_primary
                },
                ui.alpha
                    * if is_selected {
                        0.22
                    } else if hovered {
                        0.12
                    } else if is_active {
                        0.08
                    } else {
                        0.04
                    },
            ),
            None,
        )?;
        ui.ctx.FillRoundedRectangle(&to_rounded(mr), &bg);

        let rim = ui.ctx.CreateSolidColorBrush(
            &to_d2d(
                if is_selected {
                    ui.palette.accent
                } else {
                    ui.palette.glass_border
                },
                ui.alpha * if is_selected { 0.92 } else { 0.42 },
            ),
            None,
        )?;
        ui.ctx.DrawRoundedRectangle(&to_rounded(mr), &rim, if is_selected { 1.4 } else { 1.0 }, None);

        let title = if !mon.name.is_empty() {
            mon.name.split(" · ").next().unwrap_or(&mon.name).to_string()
        } else if mon.is_primary {
            format!("Display {} (Primary)", mon.index + 1)
        } else {
            format!("Display {}", mon.index + 1)
        };
        draw_text(
            ui.ctx,
            &ui.gfx.fonts.panel_body,
            &truncate_chars(&title, 22),
            D2D_RECT_F {
                left: mx + 10.0,
                top: y + 4.0,
                right: mx + card_w - 10.0,
                bottom: y + 22.0,
            },
            &pri,
        );
        let has_custom = cfg.monitor_shards.contains_key(&mon.index)
            || cfg.monitor_positions.contains_key(&mon.index);
        let mon_edge = cfg.effective_position_for_monitor(mon.index);
        let edge_lbl = match mon_edge {
            BarPosition::Bottom => "Bottom",
            BarPosition::Top => "Top",
            BarPosition::Left => "Left",
            BarPosition::Right => "Right",
        };
        let sub = format!(
            "{}×{} · {}{}",
            mon.monitor_width_px(),
            mon.monitor_height_px(),
            edge_lbl,
            if has_custom { " · Custom" } else { "" }
        );
        draw_text(
            ui.ctx,
            &ui.gfx.fonts.metric_lbl,
            &sub,
            D2D_RECT_F {
                left: mx + 10.0,
                top: y + 21.0,
                right: mx + card_w - 10.0,
                bottom: y + 36.0,
            },
            &sec,
        );
        let work_sub = format!("Work {}×{}", mon.work_width_px(), mon.work_height_px());
        draw_text(
            ui.ctx,
            &ui.gfx.fonts.metric_lbl,
            &work_sub,
            D2D_RECT_F {
                left: mx + 10.0,
                top: y + 35.0,
                right: mx + card_w - 10.0,
                bottom: y + 50.0,
            },
            &sec,
        );
    }
    y += card_h + 10.0;

    // Selected Display Configuration Card (Per-Monitor Pills + Per-Monitor Edge!)
    let mask = cfg.effective_shards_for_monitor(sel_mon);
    let sel_edge = cfg.effective_position_for_monitor(sel_mon);
    let has_override = cfg.monitor_shards.contains_key(&sel_mon)
        || cfg.monitor_positions.contains_key(&sel_mon);

    let cfg_box = BsRect {
        x,
        y,
        w,
        h: 96.0,
        radius: 12.0,
    };
    let box_bg = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.text_primary, ui.alpha * 0.055), None)?;
    ui.ctx.FillRoundedRectangle(&to_rounded(cfg_box), &box_bg);
    let box_rim = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.accent, ui.alpha * 0.42), None)?;
    ui.ctx
        .DrawRoundedRectangle(&to_rounded(cfg_box), &box_rim, 0.9, None);

    let inner_x = x + 10.0;
    let inner_w = w - 20.0;
    draw_text(
        ui.ctx,
        &ui.gfx.fonts.panel_body,
        &format!(
            "Display {} Bar & Pills{}",
            sel_mon + 1,
            if has_override { " · Custom" } else { " · Default" }
        ),
        D2D_RECT_F {
            left: inner_x,
            top: y + 5.0,
            right: inner_x + inner_w - 64.0,
            bottom: y + 23.0,
        },
        &pri,
    );
    if has_override {
        let rst_r = BsRect {
            x: inner_x + inner_w - 58.0,
            y: y + 6.0,
            w: 58.0,
            h: 18.0,
            radius: 6.0,
        };
        ui.hit_zones.push(HitZone {
            id: ControlId::MonShardReset(sel_mon),
            rect: rst_r,
        });
        let rst_bg = ui.ctx.CreateSolidColorBrush(
            &to_d2d(ui.palette.text_primary, ui.alpha * 0.12),
            None,
        )?;
        ui.ctx.FillRoundedRectangle(&to_rounded(rst_r), &rst_bg);
        draw_text(ui.ctx, &ui.gfx.fonts.badge_small, "Reset", to_rect(rst_r), &sec);
    }

    let chip_gap = 6.0;
    let chip_w = (inner_w - chip_gap * 5.0) / 6.0;
    let white_br = ui.ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: ui.alpha,
        },
        None,
    )?;
    let pills_y = y + 28.0;
    for (ci, (lbl, bit, on)) in [
        ("Search", 0u8, mask.search),
        ("App Dock", 1u8, mask.apps),
        ("Pill", 2u8, mask.pill),
        ("Telemetry", 3u8, mask.telemetry),
        ("Tray", 4u8, mask.tray),
        ("AI", 5u8, mask.ai_limits),
    ]
    .iter()
    .enumerate()
    {
        let cr = BsRect {
            x: inner_x + (ci as f32) * (chip_w + chip_gap),
            y: pills_y,
            w: chip_w,
            h: 24.0,
            radius: 7.0,
        };
        let cid = ControlId::MonShardChip(sel_mon, *bit);
        ui.hit_zones.push(HitZone { id: cid, rect: cr });
        let hov = ui.hover == Some(cid);
        let bg = ui.ctx.CreateSolidColorBrush(
            &to_d2d(
                if *on {
                    ui.palette.accent
                } else {
                    ui.palette.text_primary
                },
                ui.alpha
                    * if *on {
                        if hov { 0.96 } else { 0.80 }
                    } else if hov {
                        0.18
                    } else {
                        0.07
                    },
            ),
            None,
        )?;
        ui.ctx.FillRoundedRectangle(&to_rounded(cr), &bg);
        draw_text(
            ui.ctx,
            &ui.gfx.fonts.badge_small,
            lbl,
            to_rect(cr),
            if *on { &white_br } else { &sec },
        );
    }

    // Per-Monitor Edge selector (Bottom | Top | Left | Right) right inside the selected Display card!
    let edge_y = y + 60.0;
    draw_text(
        ui.ctx,
        &ui.gfx.fonts.metric_lbl,
        "Screen Edge",
        D2D_RECT_F {
            left: inner_x,
            top: edge_y,
            right: inner_x + 88.0,
            bottom: edge_y + 26.0,
        },
        &sec,
    );
    let edge_x0 = inner_x + 92.0;
    let edge_tot_w = inner_w - 92.0;
    let edge_w = (edge_tot_w - chip_gap * 3.0) / 4.0;
    for (ei, (elbl, pos_val)) in [
        ("Bottom", BarPosition::Bottom),
        ("Top", BarPosition::Top),
        ("Left", BarPosition::Left),
        ("Right", BarPosition::Right),
    ]
    .iter()
    .enumerate()
    {
        let er = BsRect {
            x: edge_x0 + (ei as f32) * (edge_w + chip_gap),
            y: edge_y,
            w: edge_w,
            h: 26.0,
            radius: 7.5,
        };
        let cid = ControlId::MonEdgeChip(sel_mon, ei as u8);
        ui.hit_zones.push(HitZone { id: cid, rect: er });
        let on = sel_edge == *pos_val;
        let hov = ui.hover == Some(cid);
        let bg = ui.ctx.CreateSolidColorBrush(
            &to_d2d(
                if on {
                    ui.palette.accent
                } else {
                    ui.palette.text_primary
                },
                ui.alpha
                    * if on {
                        if hov { 0.96 } else { 0.84 }
                    } else if hov {
                        0.18
                    } else {
                        0.08
                    },
            ),
            None,
        )?;
        ui.ctx.FillRoundedRectangle(&to_rounded(er), &bg);
        draw_text(
            ui.ctx,
            &ui.gfx.fonts.button_lbl,
            elbl,
            to_rect(er),
            if on { &white_br } else { &sec },
        );
    }
    y += cfg_box.h + 10.0;

    y = ui.slider_row(
        x,
        y,
        w,
        "Edge Margin",
        &format!("{:.0} px", cfg.edge_margin),
        SliderId::EdgeMargin,
        cfg.edge_margin,
        0.0,
        48.0,
        1.0,
    )?;
    y = ui.slider_row(
        x,
        y,
        w,
        "Bar Scale",
        &format!("{:.2}×", cfg.bar_scale),
        SliderId::BarScale,
        cfg.bar_scale,
        0.75,
        1.50,
        0.05,
    )?;
    let _ = ui.slider_row(
        x,
        y,
        w,
        "Shard Spacing",
        &format!("{:.0} px", cfg.shard_spacing),
        SliderId::ShardSpacing,
        cfg.shard_spacing,
        4.0,
        24.0,
        1.0,
    )?;
    Ok(())
}

unsafe fn draw_tab_motion(
    ui: &mut UiDrawCtx<'_>,
    cfg: &HostConfig,
    x: f32,
    mut y: f32,
    w: f32,
) -> windows::core::Result<()> {
    let preset_idx = match cfg.motion {
        MotionPreset::Snappy => 0,
        MotionPreset::Smooth => 1,
        MotionPreset::Calm => 2,
    };
    y = ui.segmented_row(
        x,
        y,
        w,
        "Spring Preset",
        &[
            ("Snappy", ControlId::MotionSeg(0)),
            ("Smooth", ControlId::MotionSeg(1)),
            ("Calm", ControlId::MotionSeg(2)),
        ],
        preset_idx,
    )?;

    y = ui.segmented_row(
        x,
        y,
        w,
        "Search Animation",
        &[
            ("Morph Icon", ControlId::SearchAnimSeg(BS_SEARCH_ANIM_MORPH)),
            ("Center Pop", ControlId::SearchAnimSeg(BS_SEARCH_ANIM_CENTER_POP)),
            ("Instant", ControlId::SearchAnimSeg(BS_SEARCH_ANIM_INSTANT)),
        ],
        cfg.search_morph_anim as usize,
    )?;

    let stiff_lbl = if cfg.custom_stiffness <= 0.5 {
        "Preset".to_string()
    } else {
        format!("{:.0}", cfg.custom_stiffness)
    };
    y = ui.slider_row(
        x,
        y + 6.0,
        w,
        "Custom Spring Stiffness (0 = Preset)",
        &stiff_lbl,
        SliderId::CustomStiffness,
        cfg.custom_stiffness,
        0.0,
        600.0,
        10.0,
    )?;

    let damp_lbl = if cfg.custom_damping <= 0.5 {
        "Preset".to_string()
    } else {
        format!("{:.0}", cfg.custom_damping)
    };
    y = ui.slider_row(
        x,
        y,
        w,
        "Custom Spring Damping (0 = Preset)",
        &damp_lbl,
        SliderId::CustomDamping,
        cfg.custom_damping,
        0.0,
        60.0,
        1.0,
    )?;

    y = ui.slider_row(
        x,
        y,
        w,
        "App Icon Hover Lift",
        &format!("{:.1} px", cfg.hover_lift),
        SliderId::HoverLift,
        cfg.hover_lift,
        0.0,
        14.0,
        0.5,
    )?;

    let info_r = BsRect {
        x,
        y: y + 12.0,
        w,
        h: 72.0,
        radius: 12.0,
    };
    let info_bg = ui.ctx.CreateSolidColorBrush(
        &to_d2d(ui.palette.text_primary, ui.alpha * 0.06),
        None,
    )?;
    ui.ctx.FillRoundedRectangle(&to_rounded(info_r), &info_bg);
    let info_rim = ui.ctx.CreateSolidColorBrush(
        &to_d2d(ui.palette.glass_border, ui.alpha * 0.45),
        None,
    )?;
    ui.ctx
        .DrawRoundedRectangle(&to_rounded(info_r), &info_rim, 0.9, None);

    let pri = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.text_primary, ui.alpha), None)?;
    let sec = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.text_secondary, ui.alpha), None)?;
    draw_text(
        ui.ctx,
        &ui.gfx.fonts.studio_section,
        "Blood Interruptible Spring Engine",
        D2D_RECT_F {
            left: x + 14.0,
            top: info_r.y + 10.0,
            right: x + w - 14.0,
            bottom: info_r.y + 30.0,
        },
        &pri,
    );
    draw_text(
        ui.ctx,
        &ui.gfx.fonts.panel_body,
        "Search morphs smoothly out of the Search shard and sleeps at 0% CPU at rest.",
        D2D_RECT_F {
            left: x + 14.0,
            top: info_r.y + 34.0,
            right: x + w - 14.0,
            bottom: info_r.y + 58.0,
        },
        &sec,
    );

    Ok(())
}

unsafe fn draw_tab_shards(
    ui: &mut UiDrawCtx<'_>,
    cfg: &HostConfig,
    x: f32,
    mut y: f32,
    w: f32,
) -> windows::core::Result<()> {
    let col_gap = 10.0;
    let third_w = (w - col_gap * 2.0) / 3.0;
    let th = 38.0;

    // Clear UX guidance: per-monitor pill visibility lives in Displays & Bars; Widgets configures each widget's details!
    let tip_r = BsRect {
        x,
        y,
        w,
        h: 32.0,
        radius: 9.0,
    };
    let tip_bg = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.accent, ui.alpha * 0.11), None)?;
    ui.ctx.FillRoundedRectangle(&to_rounded(tip_r), &tip_bg);
    let tip_sec = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.text_secondary, ui.alpha), None)?;
    draw_text(
        ui.ctx,
        &ui.gfx.fonts.metric_lbl,
        "Tip: Choose which pills & screen edge appear on each display in Displays & Bars.",
        D2D_RECT_F {
            left: x + 12.0,
            top: y,
            right: x + w - 12.0,
            bottom: y + 32.0,
        },
        &tip_sec,
    );
    y += 42.0;

    ui.section_label(x, y, w, "Central Pill Clock")?;
    y += 24.0;
    ui.toggle_tile(x, y, third_w, th, "24-Hour Clock", None, ToggleId::Clock24h, cfg.clock_24h)?;
    ui.toggle_tile(x + third_w + col_gap, y, third_w, th, "Clock Seconds", None, ToggleId::ClockSeconds, cfg.clock_show_seconds)?;
    ui.toggle_tile(x + (third_w + col_gap) * 2.0, y, third_w, th, "Day & Date", None, ToggleId::ClockShowDate, cfg.clock_show_date)?;
    y += th + 14.0;

    ui.section_label(x, y, w, "System Tray")?;
    y += 24.0;
    y = ui.segmented_row(
        x,
        y,
        w,
        "Tray Overflow Icon",
        &[
            ("Chevron", ControlId::TrayIconSeg(TRAY_ICON_CHEVRON)),
            ("Dots", ControlId::TrayIconSeg(TRAY_ICON_DOTS)),
            ("Grid", ControlId::TrayIconSeg(TRAY_ICON_GRID)),
            ("Minimal", ControlId::TrayIconSeg(TRAY_ICON_MINIMAL)),
        ],
        cfg.tray_icon_style as usize,
    )?;
    y += 8.0;

    ui.section_label(x, y, w, "Rig Telemetry & Network")?;
    y += 24.0;
    let quad_w = (w - col_gap * 3.0) / 4.0;
    ui.toggle_tile(x, y, quad_w, 36.0, "CPU", None, ToggleId::ShowCpu, cfg.show_cpu)?;
    ui.toggle_tile(x + quad_w + col_gap, y, quad_w, 36.0, "RAM", None, ToggleId::ShowRam, cfg.show_ram)?;
    ui.toggle_tile(x + (quad_w + col_gap) * 2.0, y, quad_w, 36.0, "GPU", None, ToggleId::ShowGpu, cfg.show_gpu)?;
    ui.toggle_tile(x + (quad_w + col_gap) * 3.0, y, quad_w, 36.0, "Net Ping", None, ToggleId::ShowNetworkStats, cfg.show_network_stats)?;
    y += 46.0;

    y = ui.slider_row(
        x,
        y,
        w,
        "Warm Temp Alert (Amber)",
        &format!("{:.0}°C", cfg.temp_warn_c),
        SliderId::TempWarn,
        cfg.temp_warn_c,
        50.0,
        90.0,
        1.0,
    )?;
    y = ui.slider_row(
        x,
        y,
        w,
        "Critical Temp Alert (Crimson)",
        &format!("{:.0}°C", cfg.temp_crit_c),
        SliderId::TempCrit,
        cfg.temp_crit_c,
        60.0,
        105.0,
        1.0,
    )?;

    // In-app AI Limits configuration status readout (never shells out to VS Code)
    let ai_r = BsRect {
        x,
        y: y + 2.0,
        w,
        h: 48.0,
        radius: 11.0,
    };
    let ai_bg = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.text_primary, ui.alpha * 0.06), None)?;
    ui.ctx.FillRoundedRectangle(&to_rounded(ai_r), &ai_bg);
    let ai_rim = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.glass_border, ui.alpha * 0.42), None)?;
    ui.ctx
        .DrawRoundedRectangle(&to_rounded(ai_r), &ai_rim, 0.9, None);
    let pri = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.text_primary, ui.alpha), None)?;
    let sec = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.text_secondary, ui.alpha), None)?;
    let src_disp = if cfg.ai_limits_source.trim().is_empty() {
        "%LOCALAPPDATA%\\BloodShard\\ai_limits.json".to_string()
    } else {
        truncate_chars(&cfg.ai_limits_source, 42)
    };
    let ai_head = format!(
        "AI Limits ({}) · {} · Source: {}",
        cfg.ai_limits_label,
        if cfg.show_ai_limits { "Enabled" } else { "Hidden" },
        src_disp
    );
    draw_text(
        ui.ctx,
        &ui.gfx.fonts.panel_body,
        &truncate_chars(&ai_head, 62),
        D2D_RECT_F {
            left: x + 12.0,
            top: ai_r.y + 5.0,
            right: x + w - 12.0,
            bottom: ai_r.y + 24.0,
        },
        &pri,
    );
    draw_text(
        ui.ctx,
        &ui.gfx.fonts.metric_lbl,
        "Clicking the AI shard opens the in-app AI Limits popover (never opens an external editor)",
        D2D_RECT_F {
            left: x + 12.0,
            top: ai_r.y + 24.0,
            right: x + w - 12.0,
            bottom: ai_r.y + 44.0,
        },
        &sec,
    );
    Ok(())
}

unsafe fn draw_tab_launcher(
    ui: &mut UiDrawCtx<'_>,
    cfg: &HostConfig,
    x: f32,
    mut y: f32,
    w: f32,
) -> windows::core::Result<()> {
    y = ui.segmented_row(
        x,
        y,
        w,
        "Search Hotkey",
        &[
            ("Alt+Space", ControlId::HotkeySeg(BS_HOTKEY_ALT_SPACE)),
            ("Ctrl+Space", ControlId::HotkeySeg(BS_HOTKEY_CTRL_SPACE)),
            ("Win+Space", ControlId::HotkeySeg(BS_HOTKEY_WIN_SPACE)),
            ("Disabled", ControlId::HotkeySeg(BS_HOTKEY_DISABLED)),
        ],
        cfg.launcher_hotkey as usize,
    )?;

    ui.section_label(x, y, w, "Zero-Injection Game Safety & Capture")?;
    y += 24.0;

    let col_gap = 10.0;
    let half_w = (w - col_gap) * 0.5;
    ui.toggle_tile(
        x,
        y,
        half_w,
        44.0,
        "Replace Windows Key",
        Some("Solo Win tap opens BloodShard Search"),
        ToggleId::ReplaceWinKey,
        cfg.replace_win_key,
    )?;
    ui.toggle_tile(
        x + half_w + col_gap,
        y,
        half_w,
        44.0,
        "Suppress Hotkey in Game",
        Some("Blocks Alt+Space while gaming"),
        ToggleId::SuppressInGame,
        cfg.suppress_hotkey_in_game,
    )?;
    y += 50.0;

    ui.toggle_tile(
        x,
        y,
        half_w,
        44.0,
        "Auto-Hide in Fullscreen",
        Some("Hide bar on the gaming screen"),
        ToggleId::AutoHideFullscreen,
        cfg.auto_hide_in_fullscreen_game,
    )?;
    ui.toggle_tile(
        x + half_w + col_gap,
        y,
        half_w,
        44.0,
        "Keep on Other Monitors",
        Some("Stay visible on side panel while gaming"),
        ToggleId::HideOnlyGameMonitor,
        cfg.hide_only_game_monitor,
    )?;
    y += 50.0;
    ui.toggle_tile(
        x,
        y,
        half_w,
        44.0,
        "Screenshot Fly-In",
        Some("8s preview banner in Dynamic Pill"),
        ToggleId::ScreenshotFlyIn,
        cfg.screenshot_flyin_enabled,
    )?;
    ui.toggle_tile(
        x + half_w + col_gap,
        y,
        half_w,
        44.0,
        "Single-Monitor PrtSc",
        Some("Off by default — opt-in active screen"),
        ToggleId::SingleMonitorPrtSc,
        cfg.single_monitor_prtsc,
    )?;
    y += 56.0;

    ui.section_label(x, y, w, "4-Layer Search Anything Sources")?;
    y += 24.0;

    ui.toggle_tile(
        x,
        y,
        half_w,
        42.0,
        "Installed Games",
        Some("Steam, Epic, GOG, Xbox"),
        ToggleId::IndexGames,
        cfg.index_games,
    )?;
    ui.toggle_tile(
        x + half_w + col_gap,
        y,
        half_w,
        42.0,
        "Apps, Store & Settings",
        Some("AppsFolder, App Paths, ms-settings"),
        ToggleId::IndexApps,
        cfg.index_apps,
    )?;
    y += 48.0;

    ui.toggle_tile(
        x,
        y,
        half_w,
        42.0,
        "Open Windows",
        Some("Live running desktop windows"),
        ToggleId::IndexWindows,
        cfg.index_windows,
    )?;
    ui.toggle_tile(
        x + half_w + col_gap,
        y,
        half_w,
        42.0,
        "Commands, Files & Web",
        Some(">top, #hex, Everything, yt/gh/g"),
        ToggleId::IndexCommands,
        cfg.index_commands,
    )?;
    y += 54.0;

    // v0.07 Configurable Screenshot Stash Folder Card
    ui.section_label(x, y, w, "Screenshot Stash Location")?;
    y += 22.0;

    let stash_card = BsRect {
        x,
        y,
        w,
        h: 54.0,
        radius: 11.0,
    };
    let s_bg = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.text_primary, ui.alpha * 0.06), None)?;
    ui.ctx.FillRoundedRectangle(&to_rounded(stash_card), &s_bg);
    let s_rim = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.glass_border, ui.alpha * 0.42), None)?;
    ui.ctx
        .DrawRoundedRectangle(&to_rounded(stash_card), &s_rim, 0.9, None);

    let pri = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.text_primary, ui.alpha), None)?;
    let sec = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.text_secondary, ui.alpha), None)?;
    let white = ui.ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: ui.alpha,
        },
        None,
    )?;

    let stash_display = if cfg.stash_dir.trim().is_empty() {
        crate::stash_bridge::stash_dir()
            .to_string_lossy()
            .into_owned()
    } else {
        cfg.stash_dir.clone()
    };
    draw_text(
        ui.ctx,
        &ui.gfx.fonts.panel_body,
        if cfg.stash_dir.trim().is_empty() {
            "Default Stash Folder"
        } else {
            "Custom Stash Folder"
        },
        D2D_RECT_F {
            left: x + 12.0,
            top: y + 6.0,
            right: x + w - 210.0,
            bottom: y + 25.0,
        },
        &pri,
    );
    draw_text(
        ui.ctx,
        &ui.gfx.fonts.metric_lbl,
        &truncate_chars(&stash_display, 48),
        D2D_RECT_F {
            left: x + 12.0,
            top: y + 26.0,
            right: x + w - 210.0,
            bottom: y + 46.0,
        },
        &sec,
    );

    let browse_r = BsRect {
        x: x + w - 202.0,
        y: y + 13.0,
        w: 76.0,
        h: 28.0,
        radius: 8.0,
    };
    let open_r = BsRect {
        x: browse_r.x + 82.0,
        y: y + 13.0,
        w: 54.0,
        h: 28.0,
        radius: 8.0,
    };
    let reset_r = BsRect {
        x: open_r.x + 60.0,
        y: y + 13.0,
        w: 52.0,
        h: 28.0,
        radius: 8.0,
    };

    for (br, lbl, cid, accent) in [
        (browse_r, "Browse...", ControlId::BrowseStashBtn, true),
        (open_r, "Open", ControlId::OpenStashBtn, false),
        (reset_r, "Reset", ControlId::ResetStashBtn, false),
    ] {
        ui.hit_zones.push(HitZone { id: cid, rect: br });
        let hov = ui.hover == Some(cid);
        let bg = ui.ctx.CreateSolidColorBrush(
            &to_d2d(
                if accent {
                    ui.palette.accent
                } else {
                    ui.palette.text_primary
                },
                ui.alpha
                    * if accent {
                        if hov { 0.96 } else { 0.84 }
                    } else if hov {
                        0.22
                    } else {
                        0.10
                    },
            ),
            None,
        )?;
        ui.ctx.FillRoundedRectangle(&to_rounded(br), &bg);
        draw_text(
            ui.ctx,
            &ui.gfx.fonts.badge_small,
            lbl,
            to_rect(br),
            if accent { &white } else { &pri },
        );
    }

    Ok(())
}

unsafe fn draw_tab_profiles(
    ui: &mut UiDrawCtx<'_>,
    cfg: &HostConfig,
    active_profile: &str,
    profile_names: &[String],
    x: f32,
    mut y: f32,
    w: f32,
) -> windows::core::Result<()> {
    let pri = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.text_primary, ui.alpha), None)?;
    let sec = ui
        .ctx
        .CreateSolidColorBrush(&to_d2d(ui.palette.text_secondary, ui.alpha), None)?;
    let white = ui.ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: ui.alpha,
        },
        None,
    )?;

    // 1. Prominent Interactive Edit Mode Hero Card
    let edit_card = BsRect {
        x,
        y,
        w,
        h: 72.0,
        radius: 13.0,
    };
    let card_bg = ui.ctx.CreateSolidColorBrush(
        &to_d2d(ui.palette.accent, ui.alpha * 0.14),
        None,
    )?;
    ui.ctx.FillRoundedRectangle(&to_rounded(edit_card), &card_bg);
    let card_rim = ui.ctx.CreateSolidColorBrush(
        &to_d2d(ui.palette.accent, ui.alpha * 0.55),
        None,
    )?;
    ui.ctx
        .DrawRoundedRectangle(&to_rounded(edit_card), &card_rim, 1.1, None);

    draw_text(
        ui.ctx,
        &ui.gfx.fonts.panel_title,
        "Interactive Shard Layout Edit Mode",
        D2D_RECT_F {
            left: x + 14.0,
            top: y + 10.0,
            right: x + w - 180.0,
            bottom: y + 34.0,
        },
        &pri,
    );
    draw_text(
        ui.ctx,
        &ui.gfx.fonts.metric_lbl,
        "Drag shards freely · Magnetic snap & fuse · Arrow keys nudge · Alt = free",
        D2D_RECT_F {
            left: x + 14.0,
            top: y + 36.0,
            right: x + w - 180.0,
            bottom: y + 60.0,
        },
        &sec,
    );

    let edit_btn = BsRect {
        x: x + w - 168.0,
        y: y + 18.0,
        w: 154.0,
        h: 36.0,
        radius: 10.0,
    };
    ui.hit_zones.push(HitZone {
        id: ControlId::EnterEditModeBtn,
        rect: edit_btn,
    });
    let edit_hov = ui.hover == Some(ControlId::EnterEditModeBtn);
    let edit_bg = ui.ctx.CreateSolidColorBrush(
        &to_d2d(ui.palette.accent, ui.alpha * if edit_hov { 0.98 } else { 0.86 }),
        None,
    )?;
    ui.ctx.FillRoundedRectangle(&to_rounded(edit_btn), &edit_bg);
    draw_text(
        ui.ctx,
        &ui.gfx.fonts.button_lbl,
        "✦ Enter Edit Mode",
        to_rect(edit_btn),
        &white,
    );
    y += 84.0;

    // 2. Magnetic Snap toggle + Snap threshold slider
    ui.toggle_tile(
        x,
        y,
        w,
        40.0,
        "Magnetic Snap & Fuse Guides",
        Some("Snap shards to sibling edges, centerlines & screen edges"),
        ToggleId::EditModeSnap,
        cfg.edit_mode_snap,
    )?;
    y += 48.0;

    y = ui.slider_row(
        x,
        y,
        w,
        "Magnetic Snap Threshold",
        &format!("{:.0} px", cfg.edit_mode_snap_px),
        SliderId::EditSnapPx,
        cfg.edit_mode_snap_px,
        4.0,
        24.0,
        1.0,
    )?;

    // 3. Named Profiles Header + Save Current as New Profile button
    ui.section_label(x, y + 6.0, w * 0.55, "Named Profiles")?;
    let create_r = BsRect {
        x: x + w - 188.0,
        y: y + 1.0,
        w: 188.0,
        h: 26.0,
        radius: 8.0,
    };
    ui.hit_zones.push(HitZone {
        id: ControlId::CreateProfileBtn,
        rect: create_r,
    });
    let cr_hov = ui.hover == Some(ControlId::CreateProfileBtn);
    let cr_bg = ui.ctx.CreateSolidColorBrush(
        &to_d2d(
            ui.palette.accent,
            ui.alpha * if cr_hov { 0.34 } else { 0.18 },
        ),
        None,
    )?;
    ui.ctx.FillRoundedRectangle(&to_rounded(create_r), &cr_bg);
    let cr_rim = ui.ctx.CreateSolidColorBrush(
        &to_d2d(ui.palette.accent, ui.alpha * 0.70),
        None,
    )?;
    ui.ctx
        .DrawRoundedRectangle(&to_rounded(create_r), &cr_rim, 0.9, None);
    draw_text(
        ui.ctx,
        &ui.gfx.fonts.button_lbl,
        "+ Save Current as New",
        to_rect(create_r),
        &pri,
    );
    y += 34.0;

    // 2-column grid of Named Profile cards (up to 6 visible)
    let col_gap = 10.0;
    let half_w = (w - col_gap) * 0.5;
    let p_h = 46.0;
    let shown = profile_names.len().min(6);
    for (idx, name) in profile_names.iter().take(shown).enumerate() {
        let col = idx % 2;
        let row = idx / 2;
        let px = x + (col as f32) * (half_w + col_gap);
        let py = y + (row as f32) * (p_h + 8.0);
        let pr = BsRect {
            x: px,
            y: py,
            w: half_w,
            h: p_h,
            radius: 11.0,
        };
        let cid = ControlId::ProfileCard(idx);
        ui.hit_zones.push(HitZone { id: cid, rect: pr });

        let is_active = name.eq_ignore_ascii_case(active_profile);
        let is_builtin = matches!(name.as_str(), "Default" | "Work" | "Gaming" | "Minimal");
        let hovered = ui.hover == Some(cid);

        let bg = ui.ctx.CreateSolidColorBrush(
            &to_d2d(
                if is_active {
                    ui.palette.accent
                } else {
                    ui.palette.text_primary
                },
                ui.alpha
                    * if is_active {
                        0.22
                    } else if hovered {
                        0.12
                    } else {
                        0.06
                    },
            ),
            None,
        )?;
        ui.ctx.FillRoundedRectangle(&to_rounded(pr), &bg);
        let rim = ui.ctx.CreateSolidColorBrush(
            &to_d2d(
                if is_active {
                    ui.palette.accent
                } else {
                    ui.palette.glass_border
                },
                ui.alpha * if is_active { 0.85 } else { 0.42 },
            ),
            None,
        )?;
        ui.ctx.DrawRoundedRectangle(&to_rounded(pr), &rim, 1.0, None);

        draw_text(
            ui.ctx,
            &ui.gfx.fonts.panel_body,
            &truncate_chars(name, 18),
            D2D_RECT_F {
                left: px + 12.0,
                top: py + 6.0,
                right: px + half_w - 72.0,
                bottom: py + 26.0,
            },
            &pri,
        );
        let desc = match name.as_str() {
            "Default" => "Balanced Blood glass",
            "Work" => "Clean top bar & calm motion",
            "Gaming" => "Snappy & fullscreen-safe",
            "Minimal" => "Compact pill & search only",
            _ => "Custom saved layout",
        };
        draw_text(
            ui.ctx,
            &ui.gfx.fonts.metric_lbl,
            desc,
            D2D_RECT_F {
                left: px + 12.0,
                top: py + 25.0,
                right: px + half_w - 72.0,
                bottom: py + p_h - 4.0,
            },
            &sec,
        );

        if is_active {
            let badge_r = BsRect {
                x: px + half_w - 64.0,
                y: py + (p_h - 20.0) * 0.5,
                w: 54.0,
                h: 20.0,
                radius: 10.0,
            };
            let acc_bg = ui
                .ctx
                .CreateSolidColorBrush(&to_d2d(ui.palette.accent, ui.alpha * 0.90), None)?;
            ui.ctx
                .FillRoundedRectangle(&to_rounded(badge_r), &acc_bg);
            draw_text(
                ui.ctx,
                &ui.gfx.fonts.badge_small,
                "ACTIVE",
                to_rect(badge_r),
                &white,
            );
        } else if !is_builtin {
            let del_r = BsRect {
                x: px + half_w - 30.0,
                y: py + (p_h - 22.0) * 0.5,
                w: 22.0,
                h: 22.0,
                radius: 6.0,
            };
            let del_cid = ControlId::DeleteProfileBtn(idx);
            ui.hit_zones.push(HitZone {
                id: del_cid,
                rect: del_r,
            });
            let del_hov = ui.hover == Some(del_cid);
            let del_bg = ui.ctx.CreateSolidColorBrush(
                &to_d2d(
                    ui.palette.crit_color,
                    ui.alpha * if del_hov { 0.85 } else { 0.25 },
                ),
                None,
            )?;
            ui.ctx.FillRoundedRectangle(&to_rounded(del_r), &del_bg);
            draw_text(ui.ctx, &ui.gfx.fonts.badge_small, "×", to_rect(del_r), &white);
        }
    }

    let rows = shown.div_ceil(2).max(1);
    y += (rows as f32) * (p_h + 8.0) + 8.0;

    // 4. Auto-Switch Context Profiles toggle (OFF by default!)
    ui.toggle_tile(
        x,
        y,
        w,
        46.0,
        "Auto-Switch Context Profiles",
        Some("Off by default — switch manually unless enabled"),
        ToggleId::AutoSwitchProfiles,
        cfg.auto_switch_profiles,
    )?;

    Ok(())
}

// ============================================================================
// Frosted Glass Window Shell
// ============================================================================

unsafe fn draw_studio_glass_shell(
    ctx: &ID2D1DeviceContext,
    palette: &BsPalette,
    r: BsRect,
    alpha: f32,
    live_blur: bool,
) -> windows::core::Result<()> {
    for (spread, y_off, strength) in [
        (14.0, 12.0, 0.08),
        (9.0, 7.5, 0.14),
        (4.5, 4.0, 0.22),
        (1.5, 1.5, 0.28),
    ] {
        let sr = BsRect {
            x: r.x - spread,
            y: r.y - spread * 0.35 + y_off,
            w: r.w + spread * 2.0,
            h: r.h + spread * 1.4,
            radius: r.radius + spread * 0.5,
        };
        let br = ctx.CreateSolidColorBrush(&to_d2d(palette.shadow, alpha * strength), None)?;
        ctx.FillRoundedRectangle(&to_rounded(sr), &br);
    }

    let glow_r = BsRect {
        x: r.x - 2.0,
        y: r.y - 2.0,
        w: r.w + 4.0,
        h: r.h + 4.0,
        radius: r.radius + 2.0,
    };
    let glow_br = ctx.CreateSolidColorBrush(&to_d2d(palette.accent_glow, alpha * 0.20), None)?;
    ctx.FillRoundedRectangle(&to_rounded(glow_r), &glow_br);

    let base = palette.panel_fill;
    let is_light = base.r > 0.5 && base.g > 0.5 && base.b > 0.5;
    let base_a = if live_blur {
        if is_light {
            (base.a * 0.72).clamp(0.46, 0.72)
        } else {
            (base.a * 0.56).clamp(0.36, 0.58)
        }
    } else {
        base.a.max(0.88).min(0.97)
    };
    let top_col = BsColor {
        r: (base.r + 0.06).min(1.0),
        g: (base.g + 0.06).min(1.0),
        b: (base.b + 0.08).min(1.0),
        a: (base_a * 1.04).min(0.97),
    };
    let bot_col = BsColor {
        r: (base.r * 0.89).max(0.0),
        g: (base.g * 0.89).max(0.0),
        b: (base.b * 0.92).max(0.0),
        a: (base_a * 1.06).min(0.98),
    };
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: to_d2d(top_col, alpha),
        },
        D2D1_GRADIENT_STOP {
            position: 0.5,
            color: to_d2d(
                BsColor {
                    a: base_a,
                    ..base
                },
                alpha,
            ),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: to_d2d(bot_col, alpha),
        },
    ];
    let col = ID2D1RenderTarget::CreateGradientStopCollection(
        ctx,
        &stops,
        D2D1_GAMMA_2_2,
        D2D1_EXTEND_MODE_CLAMP,
    )?;
    let grad = ctx.CreateLinearGradientBrush(
        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F { x: r.x, y: r.y },
            endPoint: D2D_POINT_2F {
                x: r.x,
                y: r.y + r.h,
            },
        },
        None,
        &col,
    )?;
    ctx.FillRoundedRectangle(&to_rounded(r), &grad);

    let spec = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: (0.25 * alpha).clamp(0.0, 1.0),
        },
        None,
    )?;
    ctx.DrawLine(
        D2D_POINT_2F {
            x: r.x + r.radius,
            y: r.y + 1.0,
        },
        D2D_POINT_2F {
            x: r.x + r.w - r.radius,
            y: r.y + 1.0,
        },
        &spec,
        1.1,
        None,
    );

    let rim_col = BsColor {
        r: palette.glass_border.r * 0.65 + palette.accent.r * 0.35,
        g: palette.glass_border.g * 0.65 + palette.accent.g * 0.35,
        b: palette.glass_border.b * 0.65 + palette.accent.b * 0.35,
        a: palette.glass_border.a.max(0.50).min(0.88),
    };
    let rim = ctx.CreateSolidColorBrush(&to_d2d(rim_col, alpha), None)?;
    let br = BsRect {
        x: r.x + 0.5,
        y: r.y + 0.5,
        w: r.w - 1.0,
        h: r.h - 1.0,
        radius: (r.radius - 0.5).max(0.0),
    };
    ctx.DrawRoundedRectangle(&to_rounded(br), &rim, 1.1, None);
    Ok(())
}

// ============================================================================
// Win32 Window Procedure
// ============================================================================

unsafe extern "system" fn studio_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWL_USERDATA) as *mut StudioWndState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;

    match msg {
        WM_KEYDOWN => {
            if (wparam.0 as u16) == VK_ESCAPE.0 {
                st.pending_close = true;
                st.events.push_back(StudioEvent::Closed);
                st.wake_host();
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if !st.tracking_mouse {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
                st.tracking_mouse = true;
            }
            if st.dragging_window {
                let mut cur = POINT::default();
                if GetCursorPos(&mut cur).is_ok() {
                    let nx = st.drag_start_win.x + (cur.x - st.drag_start_cursor.x);
                    let ny = st.drag_start_win.y + (cur.y - st.drag_start_cursor.y);
                    let _ = SetWindowPos(
                        hwnd,
                        HWND::default(),
                        nx,
                        ny,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                return LRESULT(0);
            }
            let (x, y) = lparam_to_dip(lparam, st.dpi);
            if let Some(sz) = st.dragging_slider {
                st.apply_slider_x(sz, x);
                return LRESULT(0);
            }
            let new_hover = st.hit_test_control(x, y);
            if new_hover != st.hover {
                st.hover = new_hover;
                st.wake_host();
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            st.tracking_mouse = false;
            if st.hover.is_some() && st.dragging_slider.is_none() {
                st.hover = None;
                st.wake_host();
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = lparam_to_dip(lparam, st.dpi);
            if let Some(cid) = st.hit_test_control(x, y) {
                st.handle_control_click(cid, x, hwnd);
                return LRESULT(0);
            }
            let titlebar = BsRect {
                x: CARD_X,
                y: CARD_Y,
                w: CARD_W,
                h: TITLEBAR_H,
                radius: 0.0,
            };
            if rect_contains(titlebar, x, y) {
                let mut cur = POINT::default();
                let mut wr = RECT::default();
                if GetCursorPos(&mut cur).is_ok() && GetWindowRect(hwnd, &mut wr).is_ok() {
                    st.dragging_window = true;
                    st.drag_start_cursor = cur;
                    st.drag_start_win = POINT {
                        x: wr.left,
                        y: wr.top,
                    };
                    SetCapture(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if st.dragging_slider.is_some() || st.dragging_window {
                st.dragging_slider = None;
                st.dragging_window = false;
                let _ = ReleaseCapture();
                st.wake_host();
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as f32;
            if new_dpi >= 48.0 {
                st.dpi = new_dpi;
                st.wake_host();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[inline]
fn lparam_to_dip(lparam: LPARAM, dpi: f32) -> (f32, f32) {
    let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
    let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    let scale = (dpi / 96.0).max(0.5);
    (x_px / scale, y_px / scale)
}

#[inline]
fn rect_contains(r: BsRect, x: f32, y: f32) -> bool {
    r.w > 0.0 && r.h > 0.0 && x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h
}
