//! BloodShard v1.2.0 — Dedicated 180 Hz Animated First-Time Setup Wizard ("Forge Your Shell").
//!
//! Native WinRT `HostBackdropBrush` (26 px Gaussian frosted blur) + Direct2D + DirectWrite window
//! synchronized with the live BloodShard desktop bar underneath:
//! - Stage 0: Welcome & Identity (breathing crystal emblem + live Greeting Name input)
//! - Stage 1: Forge Your First Shard (Central Pill launches smoothly onto your real bottom bar!)
//! - Stage 2: Assemble Your Bar (quick presets + 6 live interactive shard forge cards)
//! - Stage 3: Make It Yours (Dark/Light glass, 7 accent swatches, Motion bounce, Power & Tray icons)
//! - Stage 4: Displays & Taskbar Safety (Interactive Monitor Canvas + Watchdog-backed Taskbar choice)
//! - Stage 5: Master Your Shell & Finale (animated Studio / Edit Mode snap / Search / Test Pill Alert)
//!
//! Drops completely (`None`) the moment setup finishes — zero residual RAM, 0.00% idle CPU.

use crate::compositor::{BackdropRegion, GraphicsCore, WindowSurface};
use crate::config::{
    BarPosition, HostConfig, MonitorShardMask, MotionPreset, ThemeMode, UiSpring, APP_VERSION,
    POWER_ICON_BOLT, POWER_ICON_CLASSIC, POWER_ICON_MINIMAL, POWER_ICON_RING, TRAY_ICON_CHEVRON,
    TRAY_ICON_DOTS, TRAY_ICON_GRID, TRAY_ICON_MINIMAL,
};
use crate::core_abi::{
    BloodCore, BsColor, BsPalette, BsRect, BS_MONITOR_ALL, BS_MONITOR_PRIMARY, BS_SHARD_AI,
    BS_SHARD_APPS, BS_SHARD_PILL, BS_SHARD_SEARCH, BS_SHARD_TELEMETRY, BS_SHARD_TRAY,
};
use crate::hub_ui::{draw_power_icon_glyph, BS_SHARD_CONTROLS};
use crate::monitors::MonitorInfo;
use crate::renderer::{draw_text, rect_contains, to_d2d, to_rect, to_rounded, truncate_chars};
use crate::taskbar::is_start_with_windows_enabled;
use std::collections::VecDeque;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DeviceContext, ID2D1RenderTarget, ID2D1SolidColorBrush, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK,
    VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, GetWindowLongPtrW,
    GetWindowRect, RegisterClassW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, GWL_USERDATA, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNORMAL, WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WNDCLASSW, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const ONBOARDING_CLASS: &str = "BloodShardOnboardingGlass";
const WM_MOUSELEAVE: u32 = 0x02A3;
pub const ONBOARDING_STAGE_COUNT: usize = 6;

const WIZ_W_DIP: f32 = 780.0;
const WIZ_H_DIP: f32 = 560.0;
const WIZ_PAD_DIP: f32 = 18.0;

#[derive(Debug, Clone, Copy)]
struct SetupSwatch {
    name: &'static str,
    rgb: (u8, u8, u8),
    is_wallpaper: bool,
}

const SETUP_SWATCHES: [SetupSwatch; 7] = [
    SetupSwatch { name: "Crimson", rgb: (225, 29, 72), is_wallpaper: false },
    SetupSwatch { name: "Violet", rgb: (139, 92, 246), is_wallpaper: false },
    SetupSwatch { name: "Cyan", rgb: (6, 182, 212), is_wallpaper: false },
    SetupSwatch { name: "Emerald", rgb: (16, 185, 129), is_wallpaper: false },
    SetupSwatch { name: "Amber", rgb: (245, 158, 11), is_wallpaper: false },
    SetupSwatch { name: "Rose", rgb: (244, 114, 182), is_wallpaper: false },
    SetupSwatch { name: "Wallpaper", rgb: (180, 195, 220), is_wallpaper: true },
];

/// Starter shard preset masks for Stage 2 quick-forge buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShardPresetKind {
    GamerFullRig,
    CleanEssentials,
    MinimalZen,
}

impl ShardPresetKind {
    pub fn mask(self) -> MonitorShardMask {
        match self {
            Self::GamerFullRig => MonitorShardMask {
                search: true,
                apps: true,
                pill: true,
                telemetry: true,
                tray: true,
                ai_limits: false,
                controls: true,
            },
            Self::CleanEssentials => MonitorShardMask {
                search: true,
                apps: true,
                pill: true,
                telemetry: false,
                tray: false,
                ai_limits: false,
                controls: true,
            },
            Self::MinimalZen => MonitorShardMask {
                search: false,
                apps: false,
                pill: true,
                telemetry: false,
                tray: false,
                ai_limits: false,
                controls: true,
            },
        }
    }
}

/// Live events sent from `OnboardingWindow` back to `main.rs`.
#[derive(Debug, Clone)]
pub enum OnboardingEvent {
    /// Updates live bar preview configuration (shards, theme, accent, motion, monitor edges, name).
    LivePreviewConfig {
        cfg: HostConfig,
        highlight_shard: Option<u32>,
    },
    /// User clicked "Forge Central Pill" on Stage 1 — launches the live Pill onto the bar!
    ForgeFirstShard(HostConfig),
    /// User clicked "Send Live Test Pill Alert" on Stage 5!
    SendTestPillAlert,
    /// User completed or skipped onboarding.
    Finish {
        cfg: HostConfig,
        start_with_windows: bool,
        open_studio_after: bool,
        skipped: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WizControl {
    CloseSkip,
    BackBtn,
    NextBtn,
    StepDot(usize),
    NameInput,
    ForgePillBtn,
    KeepJustPillBtn,
    PresetBtn(u8),
    ShardToggle(u32),
    ThemeBtn(u8),
    SwatchBtn(usize),
    MotionBtn(u8),
    BounceTestBtn,
    PowerIconBtn(u32),
    TrayIconBtn(u32),
    MonCard(u32),
    MonEdgeBtn(u32, u8),
    MonModeBtn(u32),
    HideOnlyGameMonToggle,
    TaskbarModeCard(bool),
    StartWithWinToggle,
    SendTestAlertBtn,
    OpenStudioAfterToggle,
    LaunchDesktopBtn,
}

#[derive(Debug, Clone, Copy)]
struct WizHit {
    id: WizControl,
    rect: BsRect,
}

struct OnboardingWndState {
    host_hwnd: HWND,
    notify_msg: u32,
    dpi: f32,
    stage: usize,
    pill_forged: bool,
    name_focused: bool,
    selected_mon_idx: u32,
    start_with_windows: bool,
    open_studio_after: bool,
    cfg: HostConfig,
    monitors: Vec<MonitorInfo>,
    hover: Option<WizControl>,
    hits: Vec<WizHit>,
    dragging_window: bool,
    drag_offset: POINT,
    // 180 Hz Springs & Animation Timers
    open_spring: UiSpring,
    step_slide_spring: UiSpring,
    forge_arc_spring: UiSpring,
    forge_arc_active: bool,
    forge_arc_fired_event: bool,
    demo_bounce_spring: UiSpring,
    anim_time: f32,
    closing: bool,
    pending_finish: Option<(bool, bool)>, // (open_studio_after, skipped)
    events: VecDeque<OnboardingEvent>,
}

impl OnboardingWndState {
    fn wake_host(&self) {
        if !self.host_hwnd.0.is_null() {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    self.host_hwnd,
                    self.notify_msg,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    fn emit_preview(&mut self, highlight_shard: Option<u32>) {
        self.events.push_back(OnboardingEvent::LivePreviewConfig {
            cfg: self.cfg.clone(),
            highlight_shard,
        });
        self.wake_host();
    }

    fn go_to_stage(&mut self, target: usize) {
        let clamped = target.min(ONBOARDING_STAGE_COUNT - 1);
        if clamped == self.stage {
            return;
        }
        let dir = if clamped > self.stage { 1.0 } else { -1.0 };
        self.stage = clamped;
        self.name_focused = false;
        self.hover = None;
        let (k, c) = self.cfg.effective_spring_params();
        self.step_slide_spring.set_params(k, c);
        self.step_slide_spring.position = dir;
        self.step_slide_spring.velocity = 0.0;
        self.step_slide_spring.target = 0.0;
        // If user jumps to stage >= 2 directly via stepper dots, ensure the Central Pill is forged!
        if clamped >= 2 && !self.pill_forged {
            self.pill_forged = true;
            self.cfg.show_pill = true;
            self.events
                .push_back(OnboardingEvent::ForgeFirstShard(self.cfg.clone()));
        }
        self.wake_host();
    }

    fn apply_preset(&mut self, preset: ShardPresetKind) {
        let m = preset.mask();
        self.cfg.show_search_shard = m.search;
        self.cfg.show_apps = m.apps;
        self.cfg.show_pill = true;
        self.cfg.show_telemetry = m.telemetry;
        self.cfg.show_tray_shard = m.tray;
        self.cfg.show_ai_limits = m.ai_limits;
        self.cfg.show_controls_shard = m.controls;
        // Update primary monitor override if present so changes reflect immediately
        if let Some(ov) = self.cfg.monitor_shards.get_mut(&0) {
            *ov = m;
        }
        self.pill_forged = true;
        self.emit_preview(Some(BS_SHARD_PILL));
    }

    fn toggle_shard(&mut self, sid: u32) {
        let turned_on = match sid {
            BS_SHARD_SEARCH => {
                self.cfg.show_search_shard = !self.cfg.show_search_shard;
                self.cfg.show_search_shard
            }
            BS_SHARD_APPS => {
                self.cfg.show_apps = !self.cfg.show_apps;
                self.cfg.show_apps
            }
            BS_SHARD_TELEMETRY => {
                self.cfg.show_telemetry = !self.cfg.show_telemetry;
                self.cfg.show_telemetry
            }
            BS_SHARD_TRAY => {
                self.cfg.show_tray_shard = !self.cfg.show_tray_shard;
                self.cfg.show_tray_shard
            }
            BS_SHARD_CONTROLS => {
                self.cfg.show_controls_shard = !self.cfg.show_controls_shard;
                self.cfg.show_controls_shard
            }
            BS_SHARD_AI => {
                self.cfg.show_ai_limits = !self.cfg.show_ai_limits;
                self.cfg.show_ai_limits
            }
            _ => false,
        };
        if let Some(ov) = self.cfg.monitor_shards.get_mut(&0) {
            ov.search = self.cfg.show_search_shard;
            ov.apps = self.cfg.show_apps;
            ov.pill = true;
            ov.telemetry = self.cfg.show_telemetry;
            ov.tray = self.cfg.show_tray_shard;
            ov.controls = self.cfg.show_controls_shard;
            ov.ai_limits = self.cfg.show_ai_limits;
        }
        self.emit_preview(if turned_on { Some(sid) } else { None });
    }

    fn begin_close(&mut self, open_studio_after: bool, skipped: bool) {
        if self.closing {
            return;
        }
        self.closing = true;
        self.pending_finish = Some((open_studio_after, skipped));
        let (k, c) = self.cfg.effective_spring_params();
        self.open_spring.set_params(k * 1.25, c);
        self.open_spring.target = 0.0;
        self.wake_host();
    }

    fn handle_click(&mut self, x: f32, y: f32) -> bool {
        let hit = self
            .hits
            .iter()
            .rev()
            .find(|h| rect_contains(h.rect, x, y))
            .map(|h| h.id);

        let Some(cid) = hit else {
            if self.name_focused {
                self.name_focused = false;
                self.wake_host();
            }
            return false;
        };

        if cid != WizControl::NameInput {
            self.name_focused = false;
        }

        match cid {
            WizControl::CloseSkip => {
                self.begin_close(false, true);
            }
            WizControl::BackBtn => {
                if self.stage > 0 {
                    self.go_to_stage(self.stage - 1);
                }
            }
            WizControl::NextBtn => {
                if self.stage + 1 < ONBOARDING_STAGE_COUNT {
                    self.go_to_stage(self.stage + 1);
                } else {
                    self.begin_close(self.open_studio_after, false);
                }
            }
            WizControl::StepDot(idx) => {
                self.go_to_stage(idx);
            }
            WizControl::NameInput => {
                self.name_focused = true;
                self.wake_host();
            }
            WizControl::ForgePillBtn => {
                if !self.pill_forged {
                    self.forge_arc_active = true;
                    self.forge_arc_fired_event = false;
                    self.forge_arc_spring.set_params(180.0, 22.0);
                    self.forge_arc_spring.snap(0.0);
                    self.forge_arc_spring.target = 1.0;
                    self.forge_arc_spring.impulse(2.8);
                    self.wake_host();
                } else {
                    self.go_to_stage(2);
                }
            }
            WizControl::KeepJustPillBtn => {
                if !self.pill_forged {
                    self.pill_forged = true;
                    self.cfg.show_pill = true;
                    self.events
                        .push_back(OnboardingEvent::ForgeFirstShard(self.cfg.clone()));
                }
                self.apply_preset(ShardPresetKind::MinimalZen);
                self.go_to_stage(3);
            }
            WizControl::PresetBtn(idx) => match idx {
                0 => self.apply_preset(ShardPresetKind::GamerFullRig),
                1 => self.apply_preset(ShardPresetKind::CleanEssentials),
                _ => self.apply_preset(ShardPresetKind::MinimalZen),
            },
            WizControl::ShardToggle(sid) => {
                self.toggle_shard(sid);
            }
            WizControl::ThemeBtn(idx) => {
                self.cfg.theme = if idx == 1 {
                    ThemeMode::Light
                } else {
                    ThemeMode::Dark
                };
                self.emit_preview(None);
            }
            WizControl::SwatchBtn(idx) => {
                if let Some(sw) = SETUP_SWATCHES.get(idx) {
                    if sw.is_wallpaper {
                        self.cfg.use_wallpaper_accent = true;
                    } else {
                        self.cfg.use_wallpaper_accent = false;
                        self.cfg.accent_r = sw.rgb.0;
                        self.cfg.accent_g = sw.rgb.1;
                        self.cfg.accent_b = sw.rgb.2;
                    }
                    self.emit_preview(Some(BS_SHARD_PILL));
                }
            }
            WizControl::MotionBtn(idx) => {
                self.cfg.motion = match idx {
                    0 => MotionPreset::Snappy,
                    2 => MotionPreset::Calm,
                    _ => MotionPreset::Smooth,
                };
                self.cfg.custom_stiffness = 0.0;
                self.cfg.custom_damping = 0.0;
                let (k, c) = self.cfg.effective_spring_params();
                self.demo_bounce_spring.set_params(k, c);
                self.demo_bounce_spring.position = 0.0;
                self.demo_bounce_spring.velocity = 0.0;
                self.demo_bounce_spring.target = 1.0;
                self.emit_preview(None);
            }
            WizControl::BounceTestBtn => {
                let (k, c) = self.cfg.effective_spring_params();
                self.demo_bounce_spring.set_params(k, c);
                let next_t = if self.demo_bounce_spring.target > 0.5 {
                    0.0
                } else {
                    1.0
                };
                self.demo_bounce_spring.target = next_t;
                self.wake_host();
            }
            WizControl::PowerIconBtn(style) => {
                self.cfg.power_icon_style = style.min(POWER_ICON_MINIMAL);
                self.emit_preview(None);
            }
            WizControl::TrayIconBtn(style) => {
                self.cfg.tray_icon_style = style.min(TRAY_ICON_MINIMAL);
                self.emit_preview(Some(BS_SHARD_TRAY));
            }
            WizControl::MonCard(idx) => {
                self.selected_mon_idx = idx;
                self.wake_host();
            }
            WizControl::MonEdgeBtn(mon_idx, edge_idx) => {
                let edge = match edge_idx {
                    1 => BarPosition::Top,
                    2 => BarPosition::Left,
                    3 => BarPosition::Right,
                    _ => BarPosition::Bottom,
                };
                if mon_idx == 0 {
                    self.cfg.position = edge;
                    self.cfg.monitor_positions.remove(&0);
                } else {
                    self.cfg.monitor_positions.insert(mon_idx, edge);
                }
                self.emit_preview(None);
            }
            WizControl::MonModeBtn(mode) => {
                self.cfg.monitor_mode = mode;
                self.emit_preview(None);
            }
            WizControl::HideOnlyGameMonToggle => {
                self.cfg.hide_only_game_monitor = !self.cfg.hide_only_game_monitor;
                self.emit_preview(None);
            }
            WizControl::TaskbarModeCard(replace) => {
                self.cfg.replace_taskbar = replace;
                self.wake_host();
            }
            WizControl::StartWithWinToggle => {
                self.start_with_windows = !self.start_with_windows;
                self.wake_host();
            }
            WizControl::SendTestAlertBtn => {
                self.events.push_back(OnboardingEvent::SendTestPillAlert);
                self.wake_host();
            }
            WizControl::OpenStudioAfterToggle => {
                self.open_studio_after = !self.open_studio_after;
                self.wake_host();
            }
            WizControl::LaunchDesktopBtn => {
                self.begin_close(self.open_studio_after, false);
            }
        }
        true
    }
}

pub struct OnboardingWindow {
    hwnd: HWND,
    surface: WindowSurface,
    state: Box<OnboardingWndState>,
    is_visible: bool,
}

impl OnboardingWindow {
    pub fn new(
        gfx: &GraphicsCore,
        host_hwnd: HWND,
        notify_msg: u32,
        mon: &MonitorInfo,
        monitors: &[MonitorInfo],
        initial_cfg: &HostConfig,
        start_stage: usize,
    ) -> Result<Self, String> {
        let hinstance = unsafe { GetModuleHandleW(None).map_err(|e| e.to_string())? };
        let class_name = HSTRING::from(ONBOARDING_CLASS);
        unsafe {
            let _ = RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(onboarding_wnd_proc),
                hInstance: hinstance.into(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            });
        }

        let scale = mon.dpi_scale();
        let total_w_dip = WIZ_W_DIP + WIZ_PAD_DIP * 2.0;
        let total_h_dip = WIZ_H_DIP + WIZ_PAD_DIP * 2.0;
        let w_px = (total_w_dip * scale).round() as i32;
        let h_px = (total_h_dip * scale).round() as i32;

        let rc = mon.rc_work;
        let work_w = rc.right - rc.left;
        let work_h = rc.bottom - rc.top;
        // Offset gently upward so the user clearly sees their live desktop bar forging below!
        let x = rc.left + (work_w - w_px) / 2;
        let y = (rc.top + (work_h - h_px) / 2 - (38.0 * scale).round() as i32).max(rc.top + 12);

        let title = HSTRING::from("BloodShard Setup");
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                x,
                y,
                w_px.max(1),
                h_px.max(1),
                HWND::default(),
                None,
                hinstance,
                None,
            )
            .map_err(|e| format!("CreateWindowExW (onboarding) failed: {e}"))?
        };

        let surface = gfx
            .create_surface(hwnd, w_px.max(1) as u32, h_px.max(1) as u32, mon.dpi)
            .map_err(|e| format!("Onboarding WindowSurface init failed: {e}"))?;

        let stage = start_stage.min(ONBOARDING_STAGE_COUNT - 1);
        let pill_forged = stage >= 2;
        let mut cfg = initial_cfg.clone();
        // Keep stage 0 & 1 cleanly staged with Pill ready to forge on fresh setup
        if !pill_forged {
            cfg.show_pill = true;
        }

        let (sp_k, sp_c) = cfg.effective_spring_params();
        let mut open_spring = UiSpring::new(0.0);
        open_spring.set_params(sp_k, sp_c);
        open_spring.target = 1.0;
        open_spring.impulse(1.4);

        let mut step_slide_spring = UiSpring::new(0.0);
        step_slide_spring.set_params(sp_k, sp_c);

        let mut demo_bounce_spring = UiSpring::new(0.0);
        demo_bounce_spring.set_params(sp_k, sp_c);

        let mut state = Box::new(OnboardingWndState {
            host_hwnd,
            notify_msg,
            dpi: mon.dpi,
            stage,
            pill_forged,
            name_focused: false,
            selected_mon_idx: 0,
            start_with_windows: is_start_with_windows_enabled(),
            open_studio_after: false,
            cfg,
            monitors: monitors.to_vec(),
            hover: None,
            hits: Vec::new(),
            dragging_window: false,
            drag_offset: POINT { x: 0, y: 0 },
            open_spring,
            step_slide_spring,
            forge_arc_spring: UiSpring::new(0.0),
            forge_arc_active: false,
            forge_arc_fired_event: false,
            demo_bounce_spring,
            anim_time: 0.0,
            closing: false,
            pending_finish: None,
            events: VecDeque::new(),
        });

        let ptr = (&mut *state as *mut OnboardingWndState) as isize;
        unsafe {
            SetWindowLongPtrW(hwnd, GWL_USERDATA, ptr);
        }

        Ok(Self {
            hwnd,
            surface,
            state,
            is_visible: false,
        })
    }

    pub fn hwnd(&self) -> Option<HWND> {
        (!self.hwnd.0.is_null()).then_some(self.hwnd)
    }

    pub fn is_open(&self) -> bool {
        self.is_visible || !self.state.closing
    }

    pub fn show_empty_bar_beacon(&self) -> bool {
        !self.state.pill_forged && !self.state.closing
    }

    pub fn snap_open_for_cli(&mut self) {
        self.state.open_spring.snap(1.0);
        self.state.step_slide_spring.snap(0.0);
        self.state.anim_time = 1.6;
        if self.state.stage == 1 {
            self.state.pill_forged = false;
        }
    }

    pub fn reveal(&mut self) {
        if !self.is_visible {
            self.is_visible = true;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNORMAL);
                let _ = SetForegroundWindow(self.hwnd);
                let _ = SetFocus(self.hwnd);
            }
        }
    }

    /// True whenever the wizard needs 180 Hz VBlank ticks (opening, sliding, forge arc, bounce,
    /// OR stages with continuous ambient crystal/demo animation: stages 0, 1, 5).
    pub fn is_animating(&self) -> bool {
        if !self.state.open_spring.is_settled()
            || !self.state.step_slide_spring.is_settled()
            || !self.state.demo_bounce_spring.is_settled()
            || self.state.forge_arc_active
        {
            return true;
        }
        // Gentle live ambient animations on Welcome (crystal), Stage 1 (EQ), Stage 5 (Snap/Search tour)
        matches!(self.state.stage, 0 | 1 | 5) && !self.state.closing
    }

    pub fn has_burst_animation(&self) -> bool {
        !self.state.open_spring.is_settled()
            || !self.state.step_slide_spring.is_settled()
            || !self.state.demo_bounce_spring.is_settled()
            || self.state.forge_arc_active
    }

    /// Advances all 180 Hz springs & returns `true` when the close animation has finished and
    /// `OnboardingWindow` is ready to be dropped for 0 KB overhead.
    pub fn step(&mut self, dt: f32) -> bool {
        self.state.anim_time += dt;
        let (k, c) = self.state.cfg.effective_spring_params();

        if !self.state.open_spring.is_settled() {
            self.state.open_spring.step(dt);
        }
        if !self.state.step_slide_spring.is_settled() {
            self.state.step_slide_spring.set_params(k, c);
            self.state.step_slide_spring.step(dt);
        }
        if !self.state.demo_bounce_spring.is_settled() {
            self.state.demo_bounce_spring.set_params(k, c);
            self.state.demo_bounce_spring.step(dt);
        }

        if self.state.forge_arc_active {
            self.state.forge_arc_spring.step(dt);
            if self.state.forge_arc_spring.position >= 0.72 && !self.state.forge_arc_fired_event {
                self.state.forge_arc_fired_event = true;
                self.state.pill_forged = true;
                self.state.cfg.show_pill = true;
                self.state
                    .events
                    .push_back(OnboardingEvent::ForgeFirstShard(self.state.cfg.clone()));
            }
            if self.state.forge_arc_spring.is_settled()
                || self.state.forge_arc_spring.position >= 0.99
            {
                self.state.forge_arc_active = false;
            }
        }

        if self.state.closing && self.state.open_spring.position <= 0.03 {
            if let Some((open_studio_after, skipped)) = self.state.pending_finish.take() {
                self.state.cfg.onboarding_completed = true;
                self.state.events.push_back(OnboardingEvent::Finish {
                    cfg: self.state.cfg.clone(),
                    start_with_windows: self.state.start_with_windows,
                    open_studio_after,
                    skipped,
                });
            }
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.is_visible = false;
            return true;
        }
        false
    }

    pub fn drain_events(&mut self) -> Vec<OnboardingEvent> {
        self.state.events.drain(..).collect()
    }

    pub fn render(&mut self, gfx: &GraphicsCore, core: &BloodCore) -> Result<(), String> {
        let palette = core.get_palette();
        let open_t = self.state.open_spring.position.clamp(0.0, 1.05);
        let alpha = open_t.clamp(0.0, 1.0);
        if alpha <= 0.01 {
            return Ok(());
        }

        let scale_f = 0.92 + 0.08 * open_t;
        let cur_w = WIZ_W_DIP * scale_f;
        let cur_h = WIZ_H_DIP * scale_f;
        let total_w = WIZ_W_DIP + WIZ_PAD_DIP * 2.0;
        let total_h = WIZ_H_DIP + WIZ_PAD_DIP * 2.0;
        let shell_r = BsRect {
            x: (total_w - cur_w) * 0.5,
            y: (total_h - cur_h) * 0.5,
            w: cur_w,
            h: cur_h,
            radius: 22.0,
        };

        let live_blur = self.state.cfg.backdrop_blur && self.surface.has_live_blur();
        if live_blur {
            self.surface.set_backdrop_regions(&[BackdropRegion {
                x: shell_r.x,
                y: shell_r.y,
                w: shell_r.w,
                h: shell_r.h,
                radius: shell_r.radius,
                opacity: alpha,
            }]);
        } else {
            self.surface.set_backdrop_regions(&[]);
        }

        self.state.hits.clear();

        unsafe {
            let ctx = &self.surface.d2d_ctx;
            ctx.BeginDraw();
            ctx.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            draw_wizard_glass_shell(ctx, &self.surface.solid_brush, &palette, shell_r, alpha, live_blur)
                .map_err(|e| e.to_string())?;

            if alpha > 0.25 {
                let ca = ((alpha - 0.25) / 0.75).clamp(0.0, 1.0);
                draw_wizard_contents(
                    ctx,
                    &self.surface.solid_brush,
                    gfx,
                    &palette,
                    shell_r,
                    &mut self.state,
                    ca,
                )
                .map_err(|e| e.to_string())?;
            }

            // Stage 1 downward glowing Pill Launch Arc!
            if self.state.forge_arc_active {
                let t = self.state.forge_arc_spring.position.clamp(0.0, 1.0);
                let sx = shell_r.x + shell_r.w * 0.5;
                let sy = shell_r.y + 260.0;
                let ey = total_h - 10.0;
                let cy = sy + (ey - sy) * t * t;
                let pw = 210.0 - 30.0 * t;
                let ph = 46.0 - 6.0 * t;
                let pa = (1.0 - (t - 0.75).max(0.0) * 4.0).clamp(0.0, 1.0);
                let pr = BsRect {
                    x: sx - pw * 0.5,
                    y: cy - ph * 0.5,
                    w: pw,
                    h: ph,
                    radius: ph * 0.5,
                };
                self.surface
                    .solid_brush
                    .SetColor(&to_d2d(palette.accent_glow, pa * 0.42));
                ctx.FillRoundedRectangle(
                    &to_rounded(BsRect {
                        x: pr.x - 6.0,
                        y: pr.y - 6.0,
                        w: pr.w + 12.0,
                        h: pr.h + 12.0,
                        radius: pr.radius + 6.0,
                    }),
                    &self.surface.solid_brush,
                );
                self.surface
                    .solid_brush
                    .SetColor(&to_d2d(palette.accent, pa * 0.92));
                ctx.FillRoundedRectangle(&to_rounded(pr), &self.surface.solid_brush);
                let white_br = ctx
                    .CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: pa,
                        },
                        None,
                    )
                    .map_err(|e| e.to_string())?;
                draw_text(ctx, &gfx.fonts.button_lbl, "✦ Central Pill", to_rect(pr), &white_br);
            }

            ctx.EndDraw(None, None).map_err(|e| e.to_string())?;
        }

        self.surface.present().map_err(|e| e.to_string())
    }
}

impl Drop for OnboardingWindow {
    fn drop(&mut self) {
        if !self.hwnd.0.is_null() {
            unsafe {
                SetWindowLongPtrW(self.hwnd, GWL_USERDATA, 0);
                let _ = DestroyWindow(self.hwnd);
            }
            self.hwnd = HWND::default();
        }
    }
}

// ============================================================================
// Frosted Glass Shell & All 6 Interactive Stages
// ============================================================================

unsafe fn draw_wizard_glass_shell(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    palette: &BsPalette,
    r: BsRect,
    alpha: f32,
    live_blur: bool,
) -> windows::core::Result<()> {
    for (spread, y_off, strength) in [
        (14.0, 11.0, 0.08),
        (9.0, 7.0, 0.14),
        (4.5, 3.5, 0.22),
    ] {
        solid_brush.SetColor(&to_d2d(palette.shadow, alpha * strength));
        ctx.FillRoundedRectangle(
            &to_rounded(BsRect {
                x: r.x - spread,
                y: r.y - spread * 0.3 + y_off,
                w: r.w + spread * 2.0,
                h: r.h + spread * 1.35,
                radius: r.radius + spread * 0.5,
            }),
            solid_brush,
        );
    }

    // Subtle accent outer aura
    solid_brush.SetColor(&to_d2d(palette.accent_glow, alpha * 0.22));
    ctx.FillRoundedRectangle(
        &to_rounded(BsRect {
            x: r.x - 2.0,
            y: r.y - 2.0,
            w: r.w + 4.0,
            h: r.h + 4.0,
            radius: r.radius + 2.0,
        }),
        solid_brush,
    );

    let base = palette.panel_fill;
    let is_light = base.r > 0.5 && base.g > 0.5 && base.b > 0.5;
    let base_a = if live_blur {
        if is_light {
            (base.a * 0.74).clamp(0.50, 0.74)
        } else {
            (base.a * 0.62).clamp(0.42, 0.64)
        }
    } else {
        base.a.clamp(0.90, 0.97)
    };
    let top_col = BsColor {
        r: (base.r + 0.06).min(1.0),
        g: (base.g + 0.06).min(1.0),
        b: (base.b + 0.08).min(1.0),
        a: (base_a * 1.04).min(0.97),
    };
    let bot_col = BsColor {
        r: (base.r * 0.88).max(0.0),
        g: (base.g * 0.88).max(0.0),
        b: (base.b * 0.92).max(0.0),
        a: (base_a * 1.08).min(0.98),
    };
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: to_d2d(top_col, alpha),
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

    // Crisp rim highlight
    solid_brush.SetColor(&to_d2d(palette.accent, alpha * 0.55));
    ctx.DrawRoundedRectangle(
        &to_rounded(BsRect {
            x: r.x + 0.6,
            y: r.y + 0.6,
            w: r.w - 1.2,
            h: r.h - 1.2,
            radius: r.radius - 0.6,
        }),
        solid_brush,
        1.15,
        None,
    );
    Ok(())
}

unsafe fn draw_wizard_contents(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    gfx: &GraphicsCore,
    palette: &BsPalette,
    r: BsRect,
    st: &mut OnboardingWndState,
    alpha: f32,
) -> windows::core::Result<()> {
    let pri = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let sec = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;
    let acc = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha), None)?;
    let white = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: alpha,
        },
        None,
    )?;

    let pad = 26.0;
    let inner_x = r.x + pad;
    let inner_w = r.w - pad * 2.0;

    // ── TOP BAR: Brand + Interactive 6-Stage Stepper + Skip ──
    let top_y = r.y + 16.0;
    ctx.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F {
                x: inner_x + 6.0,
                y: top_y + 12.0,
            },
            radiusX: 5.5,
            radiusY: 5.5,
        },
        &acc,
    );
    draw_text(
        ctx,
        &gfx.fonts.panel_title,
        &format!("BloodShard  v{APP_VERSION}"),
        D2D_RECT_F {
            left: inner_x + 18.0,
            top: top_y + 1.0,
            right: inner_x + 190.0,
            bottom: top_y + 23.0,
        },
        &pri,
    );

    // 6-stage interactive stepper pills centered in header
    let step_labels = ["Welcome", "Pill", "Shards", "Style", "Displays", "Tour"];
    let dot_w = 56.0f32;
    let dot_gap = 6.0f32;
    let stepper_w = (dot_w * 6.0) + (dot_gap * 5.0);
    let sx0 = r.x + (r.w - stepper_w) * 0.5 + 16.0;
    for (i, lbl) in step_labels.iter().enumerate() {
        let dr = BsRect {
            x: sx0 + (i as f32) * (dot_w + dot_gap),
            y: top_y + 2.0,
            w: dot_w,
            h: 22.0,
            radius: 11.0,
        };
        st.hits.push(WizHit {
            id: WizControl::StepDot(i),
            rect: dr,
        });
        let is_cur = i == st.stage;
        let is_done = i < st.stage;
        let hov = st.hover == Some(WizControl::StepDot(i));
        let fill = if is_cur {
            to_d2d(palette.accent, alpha * 0.90)
        } else if is_done {
            to_d2d(palette.accent, alpha * if hov { 0.34 } else { 0.22 })
        } else {
            to_d2d(palette.text_primary, alpha * if hov { 0.14 } else { 0.06 })
        };
        solid_brush.SetColor(&fill);
        ctx.FillRoundedRectangle(&to_rounded(dr), solid_brush);
        draw_text(
            ctx,
            &gfx.fonts.badge_small,
            lbl,
            to_rect(dr),
            if is_cur {
                &white
            } else if is_done {
                &pri
            } else {
                &sec
            },
        );
    }

    // Subtle Skip button (top right)
    let skip_r = BsRect {
        x: r.x + r.w - pad - 56.0,
        y: top_y + 1.0,
        w: 56.0,
        h: 24.0,
        radius: 8.0,
    };
    st.hits.push(WizHit {
        id: WizControl::CloseSkip,
        rect: skip_r,
    });
    let skip_hov = st.hover == Some(WizControl::CloseSkip);
    solid_brush.SetColor(&to_d2d(
        palette.text_primary,
        alpha * if skip_hov { 0.16 } else { 0.06 },
    ));
    ctx.FillRoundedRectangle(&to_rounded(skip_r), solid_brush);
    draw_text(ctx, &gfx.fonts.badge_small, "Skip", to_rect(skip_r), &sec);

    // Subtle top hairline
    solid_brush.SetColor(&to_d2d(palette.glass_border, alpha * 0.28));
    ctx.DrawLine(
        D2D_POINT_2F {
            x: inner_x,
            y: r.y + 52.0,
        },
        D2D_POINT_2F {
            x: inner_x + inner_w,
            y: r.y + 52.0,
        },
        solid_brush,
        0.9,
        None,
    );

    // ── BODY STAGE AREA (with silky 180 Hz horizontal slide offset!) ──
    let slide_dx = st.step_slide_spring.position * 48.0;
    let body_x = inner_x + slide_dx;
    let body_y = r.y + 64.0;
    let body_h = r.h - 134.0;

    match st.stage {
        0 => draw_stage_welcome(ctx, solid_brush, gfx, palette, body_x, body_y, inner_w, body_h, st, alpha, &pri, &sec, &acc, &white)?,
        1 => draw_stage_first_shard(ctx, solid_brush, gfx, palette, body_x, body_y, inner_w, body_h, st, alpha, &pri, &sec, &acc, &white)?,
        2 => draw_stage_shards(ctx, solid_brush, gfx, palette, body_x, body_y, inner_w, body_h, st, alpha, &pri, &sec, &white)?,
        3 => draw_stage_style(ctx, solid_brush, gfx, palette, body_x, body_y, inner_w, body_h, st, alpha, &pri, &sec, &acc, &white)?,
        4 => draw_stage_displays(ctx, solid_brush, gfx, palette, body_x, body_y, inner_w, body_h, st, alpha, &pri, &sec, &white)?,
        _ => draw_stage_tour_and_finale(ctx, solid_brush, gfx, palette, body_x, body_y, inner_w, body_h, st, alpha, &pri, &sec, &acc, &white)?,
    }

    // ── BOTTOM FOOTER NAVIGATION ──
    let foot_y = r.y + r.h - 54.0;
    solid_brush.SetColor(&to_d2d(palette.glass_border, alpha * 0.25));
    ctx.DrawLine(
        D2D_POINT_2F {
            x: inner_x,
            y: foot_y - 10.0,
        },
        D2D_POINT_2F {
            x: inner_x + inner_w,
            y: foot_y - 10.0,
        },
        solid_brush,
        0.9,
        None,
    );

    if st.stage > 0 {
        let back_r = BsRect {
            x: inner_x,
            y: foot_y,
            w: 96.0,
            h: 34.0,
            radius: 10.0,
        };
        st.hits.push(WizHit {
            id: WizControl::BackBtn,
            rect: back_r,
        });
        let hov = st.hover == Some(WizControl::BackBtn);
        solid_brush.SetColor(&to_d2d(
            palette.text_primary,
            alpha * if hov { 0.16 } else { 0.08 },
        ));
        ctx.FillRoundedRectangle(&to_rounded(back_r), solid_brush);
        draw_text(ctx, &gfx.fonts.button_lbl, "← Back", to_rect(back_r), &pri);
    } else {
        draw_text(
            ctx,
            &gfx.fonts.metric_lbl,
            "Zero Electron · Zero DLL injection · 0.00% idle CPU · Powered by Blood",
            D2D_RECT_F {
                left: inner_x,
                top: foot_y + 7.0,
                right: inner_x + 420.0,
                bottom: foot_y + 28.0,
            },
            &sec,
        );
    }

    if st.stage == 5 {
        // Optional "Open Studio after launch" toggle + Grand Finale CTA
        let st_r = BsRect {
            x: inner_x + 112.0,
            y: foot_y + 2.0,
            w: 220.0,
            h: 30.0,
            radius: 9.0,
        };
        st.hits.push(WizHit {
            id: WizControl::OpenStudioAfterToggle,
            rect: st_r,
        });
        let st_hov = st.hover == Some(WizControl::OpenStudioAfterToggle);
        solid_brush.SetColor(&to_d2d(
            if st.open_studio_after {
                palette.accent
            } else {
                palette.text_primary
            },
            alpha
                * if st.open_studio_after {
                    0.22
                } else if st_hov {
                    0.12
                } else {
                    0.06
                },
        ));
        ctx.FillRoundedRectangle(&to_rounded(st_r), solid_brush);
        draw_text(
            ctx,
            &gfx.fonts.badge_small,
            if st.open_studio_after {
                "☑ Open Studio after launch"
            } else {
                "☐ Open Studio after launch"
            },
            to_rect(st_r),
            if st.open_studio_after { &pri } else { &sec },
        );

        let go_r = BsRect {
            x: inner_x + inner_w - 196.0,
            y: foot_y,
            w: 196.0,
            h: 34.0,
            radius: 11.0,
        };
        st.hits.push(WizHit {
            id: WizControl::LaunchDesktopBtn,
            rect: go_r,
        });
        let hov = st.hover == Some(WizControl::LaunchDesktopBtn);
        solid_brush.SetColor(&to_d2d(
            palette.accent,
            alpha * if hov { 0.98 } else { 0.88 },
        ));
        ctx.FillRoundedRectangle(&to_rounded(go_r), solid_brush);
        draw_text(
            ctx,
            &gfx.fonts.button_lbl,
            "✦ Launch My Desktop",
            to_rect(go_r),
            &white,
        );
    } else if st.stage == 1 && !st.pill_forged {
        // Stage 1 pre-forge: secondary skip-to-minimal + main CTA inside hero card
        let nxt_r = BsRect {
            x: inner_x + inner_w - 168.0,
            y: foot_y,
            w: 168.0,
            h: 34.0,
            radius: 11.0,
        };
        st.hits.push(WizHit {
            id: WizControl::ForgePillBtn,
            rect: nxt_r,
        });
        let hov = st.hover == Some(WizControl::ForgePillBtn);
        solid_brush.SetColor(&to_d2d(
            palette.accent,
            alpha * if hov { 0.98 } else { 0.86 },
        ));
        ctx.FillRoundedRectangle(&to_rounded(nxt_r), solid_brush);
        draw_text(
            ctx,
            &gfx.fonts.button_lbl,
            "✦ Forge Central Pill",
            to_rect(nxt_r),
            &white,
        );
    } else {
        let lbl = match st.stage {
            0 => "Begin Setup →",
            1 => "Add More Shards →",
            _ => "Continue →",
        };
        let nxt_w = 162.0;
        let nxt_r = BsRect {
            x: inner_x + inner_w - nxt_w,
            y: foot_y,
            w: nxt_w,
            h: 34.0,
            radius: 11.0,
        };
        st.hits.push(WizHit {
            id: WizControl::NextBtn,
            rect: nxt_r,
        });
        let hov = st.hover == Some(WizControl::NextBtn);
        solid_brush.SetColor(&to_d2d(
            palette.accent,
            alpha * if hov { 0.98 } else { 0.86 },
        ));
        ctx.FillRoundedRectangle(&to_rounded(nxt_r), solid_brush);
        draw_text(ctx, &gfx.fonts.button_lbl, lbl, to_rect(nxt_r), &white);
    }

    Ok(())
}

// ── STAGE 0: WELCOME & IDENTITY ──────────────────────────────────────────────
#[allow(clippy::too_many_arguments)]
unsafe fn draw_stage_welcome(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    gfx: &GraphicsCore,
    palette: &BsPalette,
    x: f32,
    y: f32,
    w: f32,
    _h: f32,
    st: &mut OnboardingWndState,
    alpha: f32,
    pri: &ID2D1SolidColorBrush,
    sec: &ID2D1SolidColorBrush,
    acc: &ID2D1SolidColorBrush,
    _white: &ID2D1SolidColorBrush,
) -> windows::core::Result<()> {
    let cx = x + w * 0.5;
    let cy = y + 92.0;
    let breath = 0.5 + 0.5 * (st.anim_time * 2.2).sin();

    // Animated breathing radial aura + faceted obsidian-blood crystal emblem!
    for (rad, a_mul) in [(66.0 + 6.0 * breath, 0.10), (48.0 + 4.0 * breath, 0.18)] {
        solid_brush.SetColor(&to_d2d(palette.accent_glow, alpha * a_mul));
        ctx.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: rad,
                radiusY: rad,
            },
            solid_brush,
        );
    }
    // Orbiting accent sparkle dot
    let orb_a = st.anim_time * 1.1;
    solid_brush.SetColor(&to_d2d(palette.accent, alpha * 0.72));
    ctx.DrawEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: 54.0,
            radiusY: 22.0,
        },
        solid_brush,
        0.9,
        None,
    );
    ctx.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F {
                x: cx + orb_a.cos() * 54.0,
                y: cy + orb_a.sin() * 22.0,
            },
            radiusX: 3.4,
            radiusY: 3.4,
        },
        acc,
    );

    // Faceted crystal diamond lines
    let top = D2D_POINT_2F { x: cx, y: cy - 38.0 };
    let bot = D2D_POINT_2F { x: cx, y: cy + 38.0 };
    let left = D2D_POINT_2F { x: cx - 26.0, y: cy };
    let right = D2D_POINT_2F { x: cx + 26.0, y: cy };
    let mid_l = D2D_POINT_2F { x: cx - 10.0, y: cy - 6.0 };
    let mid_r = D2D_POINT_2F { x: cx + 10.0, y: cy + 6.0 };

    solid_brush.SetColor(&to_d2d(palette.accent, alpha * 0.94));
    for (a, b) in [
        (top, left),
        (left, bot),
        (bot, right),
        (right, top),
        (top, mid_l),
        (mid_l, bot),
        (top, mid_r),
        (mid_r, bot),
        (left, mid_l),
        (mid_l, mid_r),
        (mid_r, right),
    ] {
        ctx.DrawLine(a, b, solid_brush, 1.8, None);
    }

    draw_text(
        ctx,
        &gfx.fonts.studio_header,
        "Forge Your Desktop Shell",
        D2D_RECT_F {
            left: cx - 122.0,
            top: y + 148.0,
            right: cx + 160.0,
            bottom: y + 184.0,
        },
        pri,
    );
    draw_text(
        ctx,
        &gfx.fonts.badge_small,
        "Floating frosted-glass shards powered by pure Blood & native Windows 11 DirectComposition.\nBuild your bar live below in 60 seconds — every pixel is yours.",
        D2D_RECT_F {
            left: x + 40.0,
            top: y + 186.0,
            right: x + w - 40.0,
            bottom: y + 230.0,
        },
        sec,
    );

    // Inline live Greeting Name personalization card
    let card_w = 430.0;
    let card_r = BsRect {
        x: cx - card_w * 0.5,
        y: y + 250.0,
        w: card_w,
        h: 112.0,
        radius: 15.0,
    };
    solid_brush.SetColor(&to_d2d(palette.text_primary, alpha * 0.06));
    ctx.FillRoundedRectangle(&to_rounded(card_r), solid_brush);
    solid_brush.SetColor(&to_d2d(
        if st.name_focused {
            palette.accent
        } else {
            palette.glass_border
        },
        alpha * if st.name_focused { 0.88 } else { 0.36 },
    ));
    ctx.DrawRoundedRectangle(&to_rounded(card_r), solid_brush, 1.1, None);

    draw_text(
        ctx,
        &gfx.fonts.badge_small,
        "WHAT SHOULD BLOODSHARD CALL YOU?",
        D2D_RECT_F {
            left: card_r.x + 16.0,
            top: card_r.y + 12.0,
            right: card_r.x + card_r.w - 16.0,
            bottom: card_r.y + 28.0,
        },
        sec,
    );

    let in_r = BsRect {
        x: card_r.x + 16.0,
        y: card_r.y + 34.0,
        w: card_r.w - 32.0,
        h: 36.0,
        radius: 10.0,
    };
    st.hits.push(WizHit {
        id: WizControl::NameInput,
        rect: in_r,
    });
    let hov = st.hover == Some(WizControl::NameInput);
    solid_brush.SetColor(&to_d2d(
        palette.text_primary,
        alpha * if st.name_focused { 0.14 } else if hov { 0.11 } else { 0.08 },
    ));
    ctx.FillRoundedRectangle(&to_rounded(in_r), solid_brush);
    if st.name_focused {
        solid_brush.SetColor(&to_d2d(palette.accent, alpha * 0.90));
        ctx.DrawRoundedRectangle(&to_rounded(in_r), solid_brush, 1.3, None);
    }

    let name_txt = if st.name_focused {
        format!("{}|", st.cfg.user_greeting_name)
    } else if st.cfg.user_greeting_name.trim().is_empty() {
        "Click to type your name or callsign...".to_string()
    } else {
        st.cfg.user_greeting_name.clone()
    };
    draw_text(
        ctx,
        &gfx.fonts.panel_title,
        &name_txt,
        D2D_RECT_F {
            left: in_r.x + 12.0,
            top: in_r.y,
            right: in_r.x + in_r.w - 12.0,
            bottom: in_r.y + in_r.h,
        },
        pri,
    );

    let preview_name = if st.cfg.user_greeting_name.trim().is_empty() {
        "Gamer"
    } else {
        st.cfg.user_greeting_name.trim()
    };
    draw_text(
        ctx,
        &gfx.fonts.metric_lbl,
        &format!("Live Greeting Preview:  \"Good morning, {}\"", truncate_chars(preview_name, 20)),
        D2D_RECT_F {
            left: card_r.x + 16.0,
            top: card_r.y + 78.0,
            right: card_r.x + card_r.w - 16.0,
            bottom: card_r.y + 100.0,
        },
        acc,
    );

    Ok(())
}

// ── STAGE 1: SELECT YOUR FIRST SHARD (THE CENTRAL PILL!) ─────────────────────
#[allow(clippy::too_many_arguments)]
unsafe fn draw_stage_first_shard(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    gfx: &GraphicsCore,
    palette: &BsPalette,
    x: f32,
    y: f32,
    w: f32,
    _h: f32,
    st: &mut OnboardingWndState,
    alpha: f32,
    pri: &ID2D1SolidColorBrush,
    sec: &ID2D1SolidColorBrush,
    acc: &ID2D1SolidColorBrush,
    white: &ID2D1SolidColorBrush,
) -> windows::core::Result<()> {
    draw_text(
        ctx,
        &gfx.fonts.studio_header,
        "Select Your First Shard",
        D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + 34.0,
        },
        pri,
    );
    draw_text(
        ctx,
        &gfx.fonts.panel_body,
        "Every BloodShard desktop begins with the Dynamic Central Pill — your live clock, audio-reactive\nmedia bar, 1-click headset switcher, calendar hub, and animated power menu.",
        D2D_RECT_F {
            left: x,
            top: y + 36.0,
            right: x + w,
            bottom: y + 78.0,
        },
        sec,
    );

    // Hero Interactive Central Pill Forge Card
    let card_r = BsRect {
        x: x + 36.0,
        y: y + 92.0,
        w: w - 72.0,
        h: 224.0,
        radius: 18.0,
    };
    let hov = st.hover == Some(WizControl::ForgePillBtn);
    solid_brush.SetColor(&to_d2d(
        if st.pill_forged {
            palette.accent
        } else {
            palette.text_primary
        },
        alpha * if st.pill_forged { 0.14 } else if hov { 0.11 } else { 0.06 },
    ));
    ctx.FillRoundedRectangle(&to_rounded(card_r), solid_brush);
    solid_brush.SetColor(&to_d2d(
        palette.accent,
        alpha * if st.pill_forged || hov { 0.85 } else { 0.42 },
    ));
    ctx.DrawRoundedRectangle(&to_rounded(card_r), solid_brush, 1.3, None);

    // Animated live miniature Central Pill right inside the hero card!
    let pill_w = 286.0f32;
    let pill_h = 54.0f32;
    let pill_r = BsRect {
        x: card_r.x + (card_r.w - pill_w) * 0.5,
        y: card_r.y + 30.0,
        w: pill_w,
        h: pill_h,
        radius: 27.0,
    };
    solid_brush.SetColor(&to_d2d(palette.glass_fill, alpha * 0.90));
    ctx.FillRoundedRectangle(&to_rounded(pill_r), solid_brush);
    solid_brush.SetColor(&to_d2d(palette.accent, alpha * 0.82));
    ctx.DrawRoundedRectangle(&to_rounded(pill_r), solid_brush, 1.35, None);

    // Accent dot + Clock + Divider + Animated 5-bar Audio EQ + Mic live dot!
    ctx.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F {
                x: pill_r.x + 22.0,
                y: pill_r.y + pill_r.h * 0.5,
            },
            radiusX: 4.0,
            radiusY: 4.0,
        },
        acc,
    );
    draw_text(
        ctx,
        &gfx.fonts.clock,
        "12:00",
        D2D_RECT_F {
            left: pill_r.x + 32.0,
            top: pill_r.y + 7.0,
            right: pill_r.x + 114.0,
            bottom: pill_r.y + 32.0,
        },
        pri,
    );
    draw_text(
        ctx,
        &gfx.fonts.badge_small,
        "Command Hub",
        D2D_RECT_F {
            left: pill_r.x + 32.0,
            top: pill_r.y + 30.0,
            right: pill_r.x + 124.0,
            bottom: pill_r.y + 46.0,
        },
        sec,
    );
    solid_brush.SetColor(&to_d2d(palette.glass_border, alpha * 0.40));
    ctx.DrawLine(
        D2D_POINT_2F {
            x: pill_r.x + 132.0,
            y: pill_r.y + 12.0,
        },
        D2D_POINT_2F {
            x: pill_r.x + 132.0,
            y: pill_r.y + pill_r.h - 12.0,
        },
        solid_brush,
        1.0,
        None,
    );
    // 5 live animated audio-reactive EQ bars
    for bi in 0..5usize {
        let phase = st.anim_time * 4.2 + (bi as f32) * 1.1;
        let bh = 8.0 + 14.0 * (0.5 + 0.5 * phase.sin());
        let bx = pill_r.x + 148.0 + (bi as f32) * 8.0;
        let by = pill_r.y + (pill_r.h - bh) * 0.5;
        ctx.FillRoundedRectangle(
            &to_rounded(BsRect {
                x: bx,
                y: by,
                w: 4.5,
                h: bh,
                radius: 2.25,
            }),
            acc,
        );
    }
    let uname = truncate_chars(&st.cfg.user_greeting_name, 10);
    draw_text(
        ctx,
        &gfx.fonts.badge_small,
        &format!("Hi, {uname}"),
        D2D_RECT_F {
            left: pill_r.x + 194.0,
            top: pill_r.y + 15.0,
            right: pill_r.x + pill_r.w - 38.0,
            bottom: pill_r.y + 39.0,
        },
        pri,
    );
    solid_brush.SetColor(&D2D1_COLOR_F {
        r: 0.14,
        g: 0.82,
        b: 0.48,
        a: alpha,
    });
    ctx.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F {
                x: pill_r.x + pill_r.w - 22.0,
                y: pill_r.y + pill_r.h * 0.5,
            },
            radiusX: 5.5,
            radiusY: 5.5,
        },
        solid_brush,
    );

    // Feature highlight pills under mini preview
    draw_text(
        ctx,
        &gfx.fonts.panel_body,
        "1-Click Audio Switcher  ·  Album-Art Now Playing  ·  7-Day Calendar & To-Do  ·  Power Menu",
        D2D_RECT_F {
            left: card_r.x + 16.0,
            top: card_r.y + 104.0,
            right: card_r.x + card_r.w - 16.0,
            bottom: card_r.y + 128.0,
        },
        sec,
    );

    // Big interactive Forge CTA right inside the card!
    let btn_w = 248.0;
    let btn_r = BsRect {
        x: card_r.x + (card_r.w - btn_w) * 0.5,
        y: card_r.y + 144.0,
        w: btn_w,
        h: 44.0,
        radius: 14.0,
    };
    st.hits.push(WizHit {
        id: WizControl::ForgePillBtn,
        rect: btn_r,
    });
    let btn_col = if st.pill_forged {
        BsColor {
            r: 0.12,
            g: 0.72,
            b: 0.45,
            a: 0.90,
        }
    } else {
        palette.accent
    };
    solid_brush.SetColor(&to_d2d(
        btn_col,
        alpha * if hov { 0.98 } else { 0.88 },
    ));
    ctx.FillRoundedRectangle(&to_rounded(btn_r), solid_brush);
    draw_text(
        ctx,
        &gfx.fonts.button_lbl,
        if st.pill_forged {
            "✓  Forged on Your Bar!  Next →"
        } else {
            "✦  Forge Central Pill"
        },
        to_rect(btn_r),
        white,
    );

    // Secondary ultra-minimal shortcut below card
    let min_r = BsRect {
        x: x + (w - 260.0) * 0.5,
        y: card_r.y + card_r.h + 18.0,
        w: 260.0,
        h: 28.0,
        radius: 9.0,
    };
    st.hits.push(WizHit {
        id: WizControl::KeepJustPillBtn,
        rect: min_r,
    });
    let m_hov = st.hover == Some(WizControl::KeepJustPillBtn);
    if m_hov {
        solid_brush.SetColor(&to_d2d(palette.text_primary, alpha * 0.10));
        ctx.FillRoundedRectangle(&to_rounded(min_r), solid_brush);
    }
    draw_text(
        ctx,
        &gfx.fonts.badge_small,
        "Prefer ultra-minimal? Keep just Pill + Controls →",
        to_rect(min_r),
        sec,
    );

    Ok(())
}

// ── STAGE 2: ASSEMBLE YOUR BAR (LIVE SHARD FORGE!) ───────────────────────────
#[allow(clippy::too_many_arguments)]
unsafe fn draw_stage_shards(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    gfx: &GraphicsCore,
    palette: &BsPalette,
    x: f32,
    y: f32,
    w: f32,
    _h: f32,
    st: &mut OnboardingWndState,
    alpha: f32,
    pri: &ID2D1SolidColorBrush,
    sec: &ID2D1SolidColorBrush,
    white: &ID2D1SolidColorBrush,
) -> windows::core::Result<()> {
    draw_text(
        ctx,
        &gfx.fonts.studio_header,
        "Assemble Your Bar",
        D2D_RECT_F {
            left: x,
            top: y,
            right: x + 320.0,
            bottom: y + 32.0,
        },
        pri,
    );
    draw_text(
        ctx,
        &gfx.fonts.metric_lbl,
        "Click any shard to forge or remove it live on your bar below — or grab a starter preset:",
        D2D_RECT_F {
            left: x,
            top: y + 34.0,
            right: x + w,
            bottom: y + 54.0,
        },
        sec,
    );

    // 3 Quick-Forge Presets row
    let py = y + 60.0;
    let p_gap = 10.0;
    let p_w = (w - p_gap * 2.0) / 3.0;
    for (idx, (lbl, sub)) in [
        ("⚡ Gamer Full Rig", "All essentials + Controls"),
        ("✦ Clean Essentials", "Search, Dock, Pill & Controls"),
        ("◎ Minimal Zen", "Central Pill + Controls only"),
    ]
    .into_iter()
    .enumerate()
    {
        let pr = BsRect {
            x: x + (idx as f32) * (p_w + p_gap),
            y: py,
            w: p_w,
            h: 44.0,
            radius: 11.0,
        };
        let cid = WizControl::PresetBtn(idx as u8);
        st.hits.push(WizHit { id: cid, rect: pr });
        let hov = st.hover == Some(cid);
        solid_brush.SetColor(&to_d2d(
            palette.accent,
            alpha * if hov { 0.24 } else { 0.11 },
        ));
        ctx.FillRoundedRectangle(&to_rounded(pr), solid_brush);
        solid_brush.SetColor(&to_d2d(palette.accent, alpha * if hov { 0.80 } else { 0.35 }));
        ctx.DrawRoundedRectangle(&to_rounded(pr), solid_brush, 0.9, None);
        draw_text(
            ctx,
            &gfx.fonts.button_lbl,
            lbl,
            D2D_RECT_F {
                left: pr.x + 10.0,
                top: pr.y + 4.0,
                right: pr.x + pr.w - 10.0,
                bottom: pr.y + 23.0,
            },
            pri,
        );
        draw_text(
            ctx,
            &gfx.fonts.badge_small,
            sub,
            D2D_RECT_F {
                left: pr.x + 10.0,
                top: pr.y + 22.0,
                right: pr.x + pr.w - 10.0,
                bottom: pr.y + 40.0,
            },
            sec,
        );
    }

    // 2×3 Live Interactive Shard Cards
    let cards: [(u32, &str, &str, &str, bool); 6] = [
        (
            BS_SHARD_SEARCH,
            "⌕",
            "Search Anything",
            "Games, apps, settings, >clip,\nsha256, weather & currency",
            st.cfg.show_search_shard,
        ),
        (
            BS_SHARD_APPS,
            "⊞",
            "App Dock",
            "Pinned apps + live DWM\nwindow hover previews",
            st.cfg.show_apps,
        ),
        (
            BS_SHARD_TELEMETRY,
            "∿",
            "Rig Telemetry",
            "CPU, RAM, GPU temp glow &\nrouter ping sparkline",
            st.cfg.show_telemetry,
        ),
        (
            BS_SHARD_TRAY,
            "⌃",
            "System Tray",
            "Steam, Discord & tray apps\nwith real native menus",
            st.cfg.show_tray_shard,
        ),
        (
            BS_SHARD_CONTROLS,
            "⚙",
            "Controls Center",
            "Wi-Fi/Eth, Bluetooth, Power\nPlan, Volume & quick tools",
            st.cfg.show_controls_shard,
        ),
        (
            BS_SHARD_AI,
            "◎",
            "AI Plan Ring",
            "Optional compact usage ring\nfor Claude / Codex / feeds",
            st.cfg.show_ai_limits,
        ),
    ];

    let gy = py + 58.0;
    let c_gap = 10.0;
    let c_w = (w - c_gap * 2.0) / 3.0;
    let c_h = 114.0;

    for (i, (sid, icon, title, desc, enabled)) in cards.into_iter().enumerate() {
        let col = i % 3;
        let row = i / 3;
        let cr = BsRect {
            x: x + (col as f32) * (c_w + c_gap),
            y: gy + (row as f32) * (c_h + c_gap),
            w: c_w,
            h: c_h,
            radius: 14.0,
        };
        let cid = WizControl::ShardToggle(sid);
        st.hits.push(WizHit { id: cid, rect: cr });
        let hov = st.hover == Some(cid);

        solid_brush.SetColor(&to_d2d(
            if enabled {
                palette.accent
            } else {
                palette.text_primary
            },
            alpha
                * if enabled {
                    if hov { 0.24 } else { 0.16 }
                } else if hov {
                    0.12
                } else {
                    0.06
                },
        ));
        ctx.FillRoundedRectangle(&to_rounded(cr), solid_brush);
        solid_brush.SetColor(&to_d2d(
            if enabled {
                palette.accent
            } else {
                palette.glass_border
            },
            alpha * if enabled { 0.88 } else { 0.34 },
        ));
        ctx.DrawRoundedRectangle(&to_rounded(cr), solid_brush, if enabled { 1.3 } else { 0.9 }, None);

        // Top badge circle + ON/OFF chip
        let ic_r = BsRect {
            x: cr.x + 12.0,
            y: cr.y + 12.0,
            w: 30.0,
            h: 30.0,
            radius: 15.0,
        };
        solid_brush.SetColor(&to_d2d(
            if enabled { palette.accent } else { palette.text_primary },
            alpha * if enabled { 0.88 } else { 0.12 },
        ));
        ctx.FillRoundedRectangle(&to_rounded(ic_r), solid_brush);
        draw_text(
            ctx,
            &gfx.fonts.clock,
            icon,
            to_rect(ic_r),
            if enabled { white } else { pri },
        );

        let st_r = BsRect {
            x: cr.x + cr.w - 58.0,
            y: cr.y + 16.0,
            w: 46.0,
            h: 20.0,
            radius: 10.0,
        };
        solid_brush.SetColor(&to_d2d(
            if enabled { palette.accent } else { palette.text_primary },
            alpha * if enabled { 0.86 } else { 0.10 },
        ));
        ctx.FillRoundedRectangle(&to_rounded(st_r), solid_brush);
        draw_text(
            ctx,
            &gfx.fonts.badge_small,
            if enabled { "ON" } else { "ADD" },
            to_rect(st_r),
            if enabled { white } else { sec },
        );

        draw_text(
            ctx,
            &gfx.fonts.panel_title,
            title,
            D2D_RECT_F {
                left: cr.x + 12.0,
                top: cr.y + 48.0,
                right: cr.x + cr.w - 10.0,
                bottom: cr.y + 70.0,
            },
            pri,
        );
        draw_text(
            ctx,
            &gfx.fonts.metric_lbl,
            desc,
            D2D_RECT_F {
                left: cr.x + 12.0,
                top: cr.y + 70.0,
                right: cr.x + cr.w - 10.0,
                bottom: cr.y + cr.h - 8.0,
            },
            sec,
        );
    }

    Ok(())
}

// ── STAGE 3: MAKE IT YOURS (LIVE GLASS, ACCENT, MOTION & SIGNATURE ICONS!) ──
#[allow(clippy::too_many_arguments)]
unsafe fn draw_stage_style(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    gfx: &GraphicsCore,
    palette: &BsPalette,
    x: f32,
    mut y: f32,
    w: f32,
    _h: f32,
    st: &mut OnboardingWndState,
    alpha: f32,
    pri: &ID2D1SolidColorBrush,
    sec: &ID2D1SolidColorBrush,
    acc: &ID2D1SolidColorBrush,
    white: &ID2D1SolidColorBrush,
) -> windows::core::Result<()> {
    draw_text(
        ctx,
        &gfx.fonts.studio_header,
        "Make It Yours",
        D2D_RECT_F {
            left: x,
            top: y,
            right: x + 280.0,
            bottom: y + 32.0,
        },
        pri,
    );
    draw_text(
        ctx,
        &gfx.fonts.metric_lbl,
        "Every pick updates both this window and your live desktop bar immediately.",
        D2D_RECT_F {
            left: x,
            top: y + 33.0,
            right: x + w,
            bottom: y + 51.0,
        },
        sec,
    );
    y += 58.0;

    // 1. Glass Theme (Dark Obsidian vs Light Frosted)
    let half_w = (w - 12.0) * 0.5;
    for (idx, (lbl, is_sel)) in [
        ("☾  Dark Obsidian Glass", matches!(st.cfg.theme, ThemeMode::Dark)),
        ("☀  Light Frosted Glass", matches!(st.cfg.theme, ThemeMode::Light)),
    ]
    .into_iter()
    .enumerate()
    {
        let tr = BsRect {
            x: x + (idx as f32) * (half_w + 12.0),
            y,
            w: half_w,
            h: 38.0,
            radius: 11.0,
        };
        let cid = WizControl::ThemeBtn(idx as u8);
        st.hits.push(WizHit { id: cid, rect: tr });
        let hov = st.hover == Some(cid);
        solid_brush.SetColor(&to_d2d(
            if is_sel { palette.accent } else { palette.text_primary },
            alpha * if is_sel { 0.88 } else if hov { 0.16 } else { 0.08 },
        ));
        ctx.FillRoundedRectangle(&to_rounded(tr), solid_brush);
        draw_text(
            ctx,
            &gfx.fonts.button_lbl,
            lbl,
            to_rect(tr),
            if is_sel { white } else { pri },
        );
    }
    y += 52.0;

    // 2. Signature Accent Swatches (7 circles)
    draw_text(
        ctx,
        &gfx.fonts.badge_small,
        "SIGNATURE ACCENT COLOR",
        D2D_RECT_F {
            left: x,
            top: y,
            right: x + 240.0,
            bottom: y + 16.0,
        },
        sec,
    );
    y += 20.0;
    let sw_step = w / (SETUP_SWATCHES.len() as f32);
    for (i, sw) in SETUP_SWATCHES.iter().enumerate() {
        let scx = x + (i as f32) * sw_step + sw_step * 0.5;
        let scy = y + 20.0;
        let hit_r = BsRect {
            x: scx - 36.0,
            y,
            w: 72.0,
            h: 56.0,
            radius: 10.0,
        };
        let cid = WizControl::SwatchBtn(i);
        st.hits.push(WizHit {
            id: cid,
            rect: hit_r,
        });
        let selected = if sw.is_wallpaper {
            st.cfg.use_wallpaper_accent
        } else {
            !st.cfg.use_wallpaper_accent
                && st.cfg.accent_r == sw.rgb.0
                && st.cfg.accent_g == sw.rgb.1
                && st.cfg.accent_b == sw.rgb.2
        };
        let hov = st.hover == Some(cid);
        if selected || hov {
            solid_brush.SetColor(&to_d2d(
                palette.text_primary,
                alpha * if selected { 0.92 } else { 0.45 },
            ));
            ctx.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: scx, y: scy },
                    radiusX: 18.5,
                    radiusY: 18.5,
                },
                solid_brush,
                if selected { 2.0 } else { 1.2 },
                None,
            );
        }
        solid_brush.SetColor(&D2D1_COLOR_F {
            r: sw.rgb.0 as f32 / 255.0,
            g: sw.rgb.1 as f32 / 255.0,
            b: sw.rgb.2 as f32 / 255.0,
            a: alpha,
        });
        ctx.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: scx, y: scy },
                radiusX: 14.5,
                radiusY: 14.5,
            },
            solid_brush,
        );
        if selected {
            draw_text(
                ctx,
                &gfx.fonts.button_lbl,
                "✓",
                D2D_RECT_F {
                    left: scx - 10.0,
                    top: scy - 10.0,
                    right: scx + 10.0,
                    bottom: scy + 10.0,
                },
                white,
            );
        }
        draw_text(
            ctx,
            &gfx.fonts.badge_small,
            sw.name,
            D2D_RECT_F {
                left: scx - 36.0,
                top: y + 40.0,
                right: scx + 36.0,
                bottom: y + 56.0,
            },
            if selected { pri } else { sec },
        );
    }
    y += 66.0;

    // 3. Spring Motion Feel + Live 180 Hz Bounce Track
    draw_text(
        ctx,
        &gfx.fonts.badge_small,
        "180 HZ SPRING MOTION FEEL",
        D2D_RECT_F {
            left: x,
            top: y,
            right: x + 220.0,
            bottom: y + 16.0,
        },
        sec,
    );
    y += 20.0;
    let m_w = 96.0;
    for (idx, (lbl, active)) in [
        ("Snappy", matches!(st.cfg.motion, MotionPreset::Snappy)),
        ("Smooth", matches!(st.cfg.motion, MotionPreset::Smooth)),
        ("Calm", matches!(st.cfg.motion, MotionPreset::Calm)),
    ]
    .into_iter()
    .enumerate()
    {
        let mr = BsRect {
            x: x + (idx as f32) * (m_w + 6.0),
            y,
            w: m_w,
            h: 32.0,
            radius: 9.5,
        };
        let cid = WizControl::MotionBtn(idx as u8);
        st.hits.push(WizHit { id: cid, rect: mr });
        let hov = st.hover == Some(cid);
        solid_brush.SetColor(&to_d2d(
            if active { palette.accent } else { palette.text_primary },
            alpha * if active { 0.88 } else if hov { 0.16 } else { 0.08 },
        ));
        ctx.FillRoundedRectangle(&to_rounded(mr), solid_brush);
        draw_text(
            ctx,
            &gfx.fonts.button_lbl,
            lbl,
            to_rect(mr),
            if active { white } else { pri },
        );
    }
    // Live interactive bounce pill track right next to presets!
    let trk_x = x + (m_w + 6.0) * 3.0 + 10.0;
    let trk_w = (x + w - trk_x).max(160.0);
    let trk_r = BsRect {
        x: trk_x,
        y,
        w: trk_w,
        h: 32.0,
        radius: 16.0,
    };
    st.hits.push(WizHit {
        id: WizControl::BounceTestBtn,
        rect: trk_r,
    });
    solid_brush.SetColor(&to_d2d(palette.text_primary, alpha * 0.08));
    ctx.FillRoundedRectangle(&to_rounded(trk_r), solid_brush);
    let bp_w = 88.0;
    let travel = (trk_w - bp_w - 10.0).max(20.0);
    let bx = (trk_x + 5.0 + travel * st.demo_bounce_spring.position.clamp(-0.06, 1.08))
        .clamp(trk_x + 3.0, trk_x + trk_w - bp_w - 3.0);
    ctx.FillRoundedRectangle(
        &to_rounded(BsRect {
            x: bx,
            y: trk_r.y + 4.0,
            w: bp_w,
            h: 24.0,
            radius: 12.0,
        }),
        acc,
    );
    draw_text(
        ctx,
        &gfx.fonts.badge_small,
        "▶ Test Spring",
        D2D_RECT_F {
            left: bx,
            top: trk_r.y + 4.0,
            right: bx + bp_w,
            bottom: trk_r.y + 28.0,
        },
        white,
    );
    y += 48.0;

    // 4. Signature Power Menu Icon & Tray Overflow Icon pickers side-by-side!
    let col_w = (w - 16.0) * 0.5;
    draw_text(
        ctx,
        &gfx.fonts.badge_small,
        "POWER MENU ICON STYLE",
        D2D_RECT_F {
            left: x,
            top: y,
            right: x + col_w,
            bottom: y + 16.0,
        },
        sec,
    );
    draw_text(
        ctx,
        &gfx.fonts.badge_small,
        "TRAY OVERFLOW ICON STYLE",
        D2D_RECT_F {
            left: x + col_w + 16.0,
            top: y,
            right: x + w,
            bottom: y + 16.0,
        },
        sec,
    );
    y += 20.0;

    let p_bw = (col_w - 18.0) / 4.0;
    for (idx, (style, lbl)) in [
        (POWER_ICON_CLASSIC, "Classic"),
        (POWER_ICON_BOLT, "Bolt"),
        (POWER_ICON_RING, "Ring"),
        (POWER_ICON_MINIMAL, "Minimal"),
    ]
    .into_iter()
    .enumerate()
    {
        let br = BsRect {
            x: x + (idx as f32) * (p_bw + 6.0),
            y,
            w: p_bw,
            h: 52.0,
            radius: 10.0,
        };
        let cid = WizControl::PowerIconBtn(style);
        st.hits.push(WizHit { id: cid, rect: br });
        let active = st.cfg.power_icon_style == style;
        let hov = st.hover == Some(cid);
        solid_brush.SetColor(&to_d2d(
            if active { palette.accent } else { palette.text_primary },
            alpha * if active { 0.88 } else if hov { 0.16 } else { 0.08 },
        ));
        ctx.FillRoundedRectangle(&to_rounded(br), solid_brush);
        let glyph_col = if active {
            D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: alpha,
            }
        } else {
            to_d2d(palette.text_primary, alpha)
        };
        draw_power_icon_glyph(
            ctx,
            solid_brush,
            style,
            br.x + br.w * 0.5,
            br.y + 18.0,
            glyph_col,
            0.0,
        )?;
        draw_text(
            ctx,
            &gfx.fonts.badge_small,
            lbl,
            D2D_RECT_F {
                left: br.x,
                top: br.y + 32.0,
                right: br.x + br.w,
                bottom: br.y + 48.0,
            },
            if active { white } else { sec },
        );
    }

    let rx = x + col_w + 16.0;
    for (idx, (style, sym, lbl)) in [
        (TRAY_ICON_CHEVRON, "⌃", "Chevron"),
        (TRAY_ICON_DOTS, "•••", "Dots"),
        (TRAY_ICON_GRID, "⊞", "Grid"),
        (TRAY_ICON_MINIMAL, "—", "Minimal"),
    ]
    .into_iter()
    .enumerate()
    {
        let br = BsRect {
            x: rx + (idx as f32) * (p_bw + 6.0),
            y,
            w: p_bw,
            h: 52.0,
            radius: 10.0,
        };
        let cid = WizControl::TrayIconBtn(style);
        st.hits.push(WizHit { id: cid, rect: br });
        let active = st.cfg.tray_icon_style == style;
        let hov = st.hover == Some(cid);
        solid_brush.SetColor(&to_d2d(
            if active { palette.accent } else { palette.text_primary },
            alpha * if active { 0.88 } else if hov { 0.16 } else { 0.08 },
        ));
        ctx.FillRoundedRectangle(&to_rounded(br), solid_brush);
        draw_text(
            ctx,
            &gfx.fonts.clock,
            sym,
            D2D_RECT_F {
                left: br.x,
                top: br.y + 6.0,
                right: br.x + br.w,
                bottom: br.y + 30.0,
            },
            if active { white } else { pri },
        );
        draw_text(
            ctx,
            &gfx.fonts.badge_small,
            lbl,
            D2D_RECT_F {
                left: br.x,
                top: br.y + 32.0,
                right: br.x + br.w,
                bottom: br.y + 48.0,
            },
            if active { white } else { sec },
        );
    }

    Ok(())
}

// ── STAGE 4: YOUR DISPLAYS & TASKBAR SAFETY ──────────────────────────────────
#[allow(clippy::too_many_arguments)]
unsafe fn draw_stage_displays(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    gfx: &GraphicsCore,
    palette: &BsPalette,
    x: f32,
    mut y: f32,
    w: f32,
    _h: f32,
    st: &mut OnboardingWndState,
    alpha: f32,
    pri: &ID2D1SolidColorBrush,
    sec: &ID2D1SolidColorBrush,
    white: &ID2D1SolidColorBrush,
) -> windows::core::Result<()> {
    draw_text(
        ctx,
        &gfx.fonts.studio_header,
        "Your Displays & Taskbar Mode",
        D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + 32.0,
        },
        pri,
    );
    draw_text(
        ctx,
        &gfx.fonts.metric_lbl,
        "Click any connected monitor to choose its bar edge (Bottom, Top, Left, or Right).",
        D2D_RECT_F {
            left: x,
            top: y + 33.0,
            right: x + w,
            bottom: y + 51.0,
        },
        sec,
    );
    y += 56.0;

    // 1. Interactive Connected Monitor Canvas
    let canvas_r = BsRect {
        x,
        y,
        w,
        h: 126.0,
        radius: 14.0,
    };
    solid_brush.SetColor(&to_d2d(palette.text_primary, alpha * 0.05));
    ctx.FillRoundedRectangle(&to_rounded(canvas_r), solid_brush);
    solid_brush.SetColor(&to_d2d(palette.glass_border, alpha * 0.30));
    ctx.DrawRoundedRectangle(&to_rounded(canvas_r), solid_brush, 0.9, None);

    let sel_mon = st
        .monitors
        .iter()
        .find(|m| m.index == st.selected_mon_idx)
        .or_else(|| st.monitors.first())
        .map(|m| m.index)
        .unwrap_or(0);

    if !st.monitors.is_empty() {
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        for m in &st.monitors {
            min_x = min_x.min(m.rc_monitor.left);
            min_y = min_y.min(m.rc_monitor.top);
            max_x = max_x.max(m.rc_monitor.right);
            max_y = max_y.max(m.rc_monitor.bottom);
        }
        let span_w = ((max_x - min_x).max(1)) as f32;
        let span_h = ((max_y - min_y).max(1)) as f32;
        let sc = ((canvas_r.w - 40.0) / span_w)
            .min((canvas_r.h - 24.0) / span_h)
            .min(0.055);
        let draw_w = span_w * sc;
        let draw_h = span_h * sc;
        let ox = canvas_r.x + (canvas_r.w - draw_w) * 0.5;
        let oy = canvas_r.y + (canvas_r.h - draw_h) * 0.5;

        for m in &st.monitors {
            let mr = BsRect {
                x: ox + ((m.rc_monitor.left - min_x) as f32) * sc + 2.0,
                y: oy + ((m.rc_monitor.top - min_y) as f32) * sc + 2.0,
                w: (((m.rc_monitor.right - m.rc_monitor.left) as f32) * sc - 4.0).max(52.0),
                h: (((m.rc_monitor.bottom - m.rc_monitor.top) as f32) * sc - 4.0).max(40.0),
                radius: 8.0,
            };
            let cid = WizControl::MonCard(m.index);
            st.hits.push(WizHit { id: cid, rect: mr });
            let is_sel = m.index == sel_mon;
            solid_brush.SetColor(&to_d2d(
                if is_sel { palette.accent } else { palette.text_primary },
                alpha * if is_sel { 0.22 } else { 0.08 },
            ));
            ctx.FillRoundedRectangle(&to_rounded(mr), solid_brush);
            solid_brush.SetColor(&to_d2d(
                if is_sel { palette.accent } else { palette.glass_border },
                alpha * if is_sel { 0.92 } else { 0.45 },
            ));
            ctx.DrawRoundedRectangle(&to_rounded(mr), solid_brush, if is_sel { 1.5 } else { 0.9 }, None);

            // Show active bar edge glow strip inside monitor!
            let edge = st.cfg.effective_position_for_monitor(m.index);
            let strip = match edge {
                BarPosition::Bottom => BsRect { x: mr.x + 6.0, y: mr.y + mr.h - 5.5, w: (mr.w - 12.0).max(8.0), h: 3.0, radius: 1.5 },
                BarPosition::Top => BsRect { x: mr.x + 6.0, y: mr.y + 2.5, w: (mr.w - 12.0).max(8.0), h: 3.0, radius: 1.5 },
                BarPosition::Left => BsRect { x: mr.x + 2.5, y: mr.y + 6.0, w: 3.0, h: (mr.h - 12.0).max(8.0), radius: 1.5 },
                BarPosition::Right => BsRect { x: mr.x + mr.w - 5.5, y: mr.y + 6.0, w: 3.0, h: (mr.h - 12.0).max(8.0), radius: 1.5 },
            };
            solid_brush.SetColor(&to_d2d(palette.accent, alpha * 0.95));
            ctx.FillRoundedRectangle(&to_rounded(strip), solid_brush);

            let lbl = if m.is_primary {
                format!("D{} ★", m.index + 1)
            } else {
                format!("D{}", m.index + 1)
            };
            draw_text(
                ctx,
                &gfx.fonts.button_lbl,
                &lbl,
                D2D_RECT_F {
                    left: mr.x + 4.0,
                    top: mr.y + 6.0,
                    right: mr.x + mr.w - 4.0,
                    bottom: mr.y + 24.0,
                },
                pri,
            );
            let res_txt = if mr.w >= 70.0 {
                format!("{}×{}", m.monitor_width_px(), m.monitor_height_px())
            } else {
                format!("{}p", m.monitor_width_px().min(m.monitor_height_px()))
            };
            draw_text(
                ctx,
                &gfx.fonts.badge_small,
                &res_txt,
                D2D_RECT_F {
                    left: mr.x + 4.0,
                    top: mr.y + 24.0,
                    right: mr.x + mr.w - 4.0,
                    bottom: mr.y + mr.h - 8.0,
                },
                sec,
            );
        }
    }
    y += 136.0;

    // 2. Selected Display Edge + Multi-Monitor Mode Row
    let sel_edge = st.cfg.effective_position_for_monitor(sel_mon);
    draw_text(
        ctx,
        &gfx.fonts.panel_body,
        &format!("Display {} Edge:", sel_mon + 1),
        D2D_RECT_F {
            left: x,
            top: y + 4.0,
            right: x + 114.0,
            bottom: y + 26.0,
        },
        pri,
    );
    for (ei, (lbl, pos)) in [
        ("Bottom", BarPosition::Bottom),
        ("Top", BarPosition::Top),
        ("Left", BarPosition::Left),
        ("Right", BarPosition::Right),
    ]
    .into_iter()
    .enumerate()
    {
        let er = BsRect {
            x: x + 116.0 + (ei as f32) * 64.0,
            y,
            w: 58.0,
            h: 28.0,
            radius: 8.5,
        };
        let cid = WizControl::MonEdgeBtn(sel_mon, ei as u8);
        st.hits.push(WizHit { id: cid, rect: er });
        let act = sel_edge == pos;
        let hov = st.hover == Some(cid);
        solid_brush.SetColor(&to_d2d(
            if act { palette.accent } else { palette.text_primary },
            alpha * if act { 0.88 } else if hov { 0.16 } else { 0.08 },
        ));
        ctx.FillRoundedRectangle(&to_rounded(er), solid_brush);
        draw_text(
            ctx,
            &gfx.fonts.badge_small,
            lbl,
            to_rect(er),
            if act { white } else { pri },
        );
    }

    // All Monitors vs Primary Only + Hide Only Game Monitor
    let all_r = BsRect { x: x + w - 208.0, y, w: 100.0, h: 28.0, radius: 8.5 };
    let pri_r = BsRect { x: x + w - 102.0, y, w: 102.0, h: 28.0, radius: 8.5 };
    for (br, lbl, mode) in [
        (all_r, "All Displays", BS_MONITOR_ALL),
        (pri_r, "Primary Only", BS_MONITOR_PRIMARY),
    ] {
        let cid = WizControl::MonModeBtn(mode);
        st.hits.push(WizHit { id: cid, rect: br });
        let act = st.cfg.monitor_mode == mode;
        solid_brush.SetColor(&to_d2d(
            if act { palette.accent } else { palette.text_primary },
            alpha * if act { 0.88 } else { 0.08 },
        ));
        ctx.FillRoundedRectangle(&to_rounded(br), solid_brush);
        draw_text(ctx, &gfx.fonts.badge_small, lbl, to_rect(br), if act { white } else { pri });
    }
    y += 40.0;

    // 3. Taskbar Mode Choice Cards (2 side-by-side cards!)
    let half_w = (w - 12.0) * 0.5;
    for (idx, (replace, title, sub)) in [
        (
            true,
            "✦ Replace Windows Taskbar (Recommended)",
            "Edge-to-edge full-height apps + 152 KB crash-safe\nWatchdog restores Windows taskbar in ~35 ms.",
        ),
        (
            false,
            "Side-by-Side Preview Mode",
            "Leaves the standard Windows taskbar visible\nwhile BloodShard floats cleanly above it.",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let cr = BsRect {
            x: x + (idx as f32) * (half_w + 12.0),
            y,
            w: half_w,
            h: 82.0,
            radius: 13.0,
        };
        let cid = WizControl::TaskbarModeCard(replace);
        st.hits.push(WizHit { id: cid, rect: cr });
        let act = st.cfg.replace_taskbar == replace;
        let hov = st.hover == Some(cid);
        solid_brush.SetColor(&to_d2d(
            if act { palette.accent } else { palette.text_primary },
            alpha * if act { 0.20 } else if hov { 0.12 } else { 0.06 },
        ));
        ctx.FillRoundedRectangle(&to_rounded(cr), solid_brush);
        solid_brush.SetColor(&to_d2d(
            if act { palette.accent } else { palette.glass_border },
            alpha * if act { 0.90 } else { 0.34 },
        ));
        ctx.DrawRoundedRectangle(&to_rounded(cr), solid_brush, if act { 1.3 } else { 0.9 }, None);
        draw_text(
            ctx,
            &gfx.fonts.button_lbl,
            title,
            D2D_RECT_F {
                left: cr.x + 12.0,
                top: cr.y + 8.0,
                right: cr.x + cr.w - 12.0,
                bottom: cr.y + 28.0,
            },
            pri,
        );
        draw_text(
            ctx,
            &gfx.fonts.metric_lbl,
            sub,
            D2D_RECT_F {
                left: cr.x + 12.0,
                top: cr.y + 30.0,
                right: cr.x + cr.w - 12.0,
                bottom: cr.y + cr.h - 8.0,
            },
            sec,
        );
    }
    y += 94.0;

    // 4. Two quick safety/convenience toggles
    for (idx, (lbl, active, cid)) in [
        (
            "Keep Side Display Visible While Gaming",
            st.cfg.hide_only_game_monitor,
            WizControl::HideOnlyGameMonToggle,
        ),
        (
            "Start BloodShard Automatically with Windows",
            st.start_with_windows,
            WizControl::StartWithWinToggle,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let tr = BsRect {
            x: x + (idx as f32) * (half_w + 12.0),
            y,
            w: half_w,
            h: 34.0,
            radius: 10.0,
        };
        st.hits.push(WizHit { id: cid, rect: tr });
        let hov = st.hover == Some(cid);
        solid_brush.SetColor(&to_d2d(
            if active { palette.accent } else { palette.text_primary },
            alpha * if active { 0.18 } else if hov { 0.12 } else { 0.06 },
        ));
        ctx.FillRoundedRectangle(&to_rounded(tr), solid_brush);
        draw_text(
            ctx,
            &gfx.fonts.badge_small,
            &format!("{}  {lbl}", if active { "☑" } else { "☐" }),
            to_rect(tr),
            if active { pri } else { sec },
        );
    }

    Ok(())
}

// ── STAGE 5: MASTER YOUR SHELL (ANIMATED TOUR + LIVE TEST PILL ALERT!) ───────
#[allow(clippy::too_many_arguments)]
unsafe fn draw_stage_tour_and_finale(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    gfx: &GraphicsCore,
    palette: &BsPalette,
    x: f32,
    mut y: f32,
    w: f32,
    _h: f32,
    st: &mut OnboardingWndState,
    alpha: f32,
    pri: &ID2D1SolidColorBrush,
    sec: &ID2D1SolidColorBrush,
    acc: &ID2D1SolidColorBrush,
    white: &ID2D1SolidColorBrush,
) -> windows::core::Result<()> {
    let uname = truncate_chars(&st.cfg.user_greeting_name, 18);
    draw_text(
        ctx,
        &gfx.fonts.studio_header,
        &format!("It's Yours, {uname}."),
        D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + 32.0,
        },
        pri,
    );
    draw_text(
        ctx,
        &gfx.fonts.metric_lbl,
        "4 superpowers to keep in your back pocket — your entire shell is ready to fly:",
        D2D_RECT_F {
            left: x,
            top: y + 33.0,
            right: x + w,
            bottom: y + 51.0,
        },
        sec,
    );
    y += 58.0;

    let gap = 12.0;
    let cw = (w - gap) * 0.5;
    let ch = 166.0;

    // Helper for card shell
    let draw_card_box = |cx: f32, cy: f32| -> windows::core::Result<BsRect> {
        let cr = BsRect {
            x: cx,
            y: cy,
            w: cw,
            h: ch,
            radius: 14.0,
        };
        solid_brush.SetColor(&to_d2d(palette.text_primary, alpha * 0.06));
        ctx.FillRoundedRectangle(&to_rounded(cr), solid_brush);
        solid_brush.SetColor(&to_d2d(palette.glass_border, alpha * 0.34));
        ctx.DrawRoundedRectangle(&to_rounded(cr), solid_brush, 0.9, None);
        Ok(cr)
    };

    // ── CARD 1 (Top-Left): Finding Customization Studio ──
    let c1 = draw_card_box(x, y)?;
    draw_text(
        ctx,
        &gfx.fonts.panel_title,
        "✦  Finding Customization Studio",
        D2D_RECT_F { left: c1.x + 14.0, top: c1.y + 10.0, right: c1.x + c1.w - 14.0, bottom: c1.y + 30.0 },
        pri,
    );
    // Animated mini-pill header showing glowing [Studio] button!
    let demo1 = BsRect { x: c1.x + 14.0, y: c1.y + 38.0, w: c1.w - 28.0, h: 42.0, radius: 10.0 };
    solid_brush.SetColor(&to_d2d(palette.glass_fill, alpha * 0.72));
    ctx.FillRoundedRectangle(&to_rounded(demo1), solid_brush);
    draw_text(
        ctx,
        &gfx.fonts.badge_small,
        &format!("Good morning, {}", truncate_chars(&st.cfg.user_greeting_name, 10)),
        D2D_RECT_F { left: demo1.x + 10.0, top: demo1.y, right: demo1.x + 160.0, bottom: demo1.y + demo1.h },
        pri,
    );
    let st_btn = BsRect { x: demo1.x + demo1.w - 64.0, y: demo1.y + 9.0, w: 54.0, h: 24.0, radius: 8.0 };
    let pulse1 = 0.55 + 0.45 * (st.anim_time * 3.4).sin();
    solid_brush.SetColor(&to_d2d(palette.accent_glow, alpha * 0.35 * pulse1));
    ctx.FillRoundedRectangle(
        &to_rounded(BsRect { x: st_btn.x - 4.0, y: st_btn.y - 4.0, w: st_btn.w + 8.0, h: st_btn.h + 8.0, radius: 12.0 }),
        solid_brush,
    );
    ctx.FillRoundedRectangle(&to_rounded(st_btn), acc);
    draw_text(ctx, &gfx.fonts.badge_small, "Studio", to_rect(st_btn), white);
    draw_text(
        ctx,
        &gfx.fonts.metric_lbl,
        "Open anytime via Main Pill → Studio, Controls → Studio,\nor Right-Click any bar → Customization Studio.\nIncludes Wallpapers (1–5 panels), Display Split & Motion.",
        D2D_RECT_F { left: c1.x + 14.0, top: c1.y + 90.0, right: c1.x + c1.w - 14.0, bottom: c1.y + c1.h - 10.0 },
        sec,
    );

    // ── CARD 2 (Top-Right): Edit Mode & Magnetic Snapping (LIVE ANIMATED DEMO!) ──
    let c2 = draw_card_box(x + cw + gap, y)?;
    draw_text(
        ctx,
        &gfx.fonts.panel_title,
        "⊞  Edit Mode & Magnetic Snap",
        D2D_RECT_F { left: c2.x + 14.0, top: c2.y + 10.0, right: c2.x + c2.w - 14.0, bottom: c2.y + 30.0 },
        pri,
    );
    let demo2 = BsRect { x: c2.x + 14.0, y: c2.y + 38.0, w: c2.w - 28.0, h: 46.0, radius: 10.0 };
    solid_brush.SetColor(&to_d2d(palette.glass_fill, alpha * 0.72));
    ctx.FillRoundedRectangle(&to_rounded(demo2), solid_brush);
    // Animated two shards gliding together, flashing a snap rail, and fusing!
    let cyc = (st.anim_time * 0.55) % 1.0;
    let close_t = if cyc < 0.35 {
        (cyc / 0.35).powi(2)
    } else if cyc < 0.72 {
        1.0
    } else {
        1.0 - ((cyc - 0.72) / 0.28)
    };
    let mid_x = demo2.x + demo2.w * 0.5;
    let sep = 26.0 * (1.0 - close_t);
    let s1 = BsRect { x: mid_x - 84.0 - sep, y: demo2.y + 10.0, w: 78.0, h: 26.0, radius: 13.0 };
    let s2 = BsRect { x: mid_x + 6.0 + sep, y: demo2.y + 10.0, w: 78.0, h: 26.0, radius: 13.0 };
    if close_t > 0.92 {
        // Fused unified capsule!
        let fused = BsRect { x: s1.x, y: s1.y, w: (s2.x + s2.w) - s1.x, h: 26.0, radius: 13.0 };
        solid_brush.SetColor(&to_d2d(palette.accent, alpha * 0.34));
        ctx.FillRoundedRectangle(&to_rounded(fused), solid_brush);
        solid_brush.SetColor(&to_d2d(palette.accent, alpha * 0.92));
        ctx.DrawRoundedRectangle(&to_rounded(fused), solid_brush, 1.4, None);
        // Glowing magnetic snap guide rail!
        ctx.DrawLine(
            D2D_POINT_2F { x: mid_x, y: demo2.y + 4.0 },
            D2D_POINT_2F { x: mid_x, y: demo2.y + demo2.h - 4.0 },
            acc,
            1.4,
            None,
        );
    } else {
        for sr in [s1, s2] {
            solid_brush.SetColor(&to_d2d(palette.text_primary, alpha * 0.14));
            ctx.FillRoundedRectangle(&to_rounded(sr), solid_brush);
            solid_brush.SetColor(&to_d2d(palette.glass_border, alpha * 0.55));
            ctx.DrawRoundedRectangle(&to_rounded(sr), solid_brush, 1.0, None);
        }
    }
    draw_text(ctx, &gfx.fonts.badge_small, "Dock", to_rect(s1), pri);
    draw_text(ctx, &gfx.fonts.badge_small, "Pill", to_rect(s2), pri);

    draw_text(
        ctx,
        &gfx.fonts.metric_lbl,
        "Click Edit in the Main Pill (or Right-Click → Edit Bar).\nDrag shards to align or fuse · Hold Alt for free placement.\nArrow keys nudge 1px (Shift = 10px) · Save Named Profiles.",
        D2D_RECT_F { left: c2.x + 14.0, top: c2.y + 92.0, right: c2.x + c2.w - 14.0, bottom: c2.y + c2.h - 10.0 },
        sec,
    );

    // ── CARD 3 (Bottom-Left): Search Anything Power Commands (CYCLING LIVE TICKER!) ──
    let c3 = draw_card_box(x, y + ch + gap)?;
    draw_text(
        ctx,
        &gfx.fonts.panel_title,
        "⌕  Search Anything  (Win / Alt+Space)",
        D2D_RECT_F { left: c3.x + 14.0, top: c3.y + 10.0, right: c3.x + c3.w - 14.0, bottom: c3.y + 30.0 },
        pri,
    );
    let demo_queries = [
        (">clip ", "Clipboard History & Paste Queue"),
        (">top", "Top-5 CPU/RAM Offenders + 1-Click Kill"),
        ("144 fps to ms", "Instant Math, Units & Timezones"),
        ("sha256 blood", "DevTools: SHA-256, UUID, Base64, OKLCH"),
        ("weather", "On-Demand Weather, FX & Speedtest"),
    ];
    let q_idx = ((st.anim_time * 0.45) as usize) % demo_queries.len();
    let (q_str, q_desc) = demo_queries[q_idx];
    let demo3 = BsRect { x: c3.x + 14.0, y: c3.y + 38.0, w: c3.w - 28.0, h: 42.0, radius: 10.0 };
    solid_brush.SetColor(&to_d2d(palette.glass_fill, alpha * 0.72));
    ctx.FillRoundedRectangle(&to_rounded(demo3), solid_brush);
    solid_brush.SetColor(&to_d2d(palette.accent, alpha * 0.55));
    ctx.DrawRoundedRectangle(&to_rounded(demo3), solid_brush, 1.0, None);
    draw_text(
        ctx,
        &gfx.fonts.panel_body,
        &format!("⌕  {q_str}|"),
        D2D_RECT_F { left: demo3.x + 12.0, top: demo3.y + 3.0, right: demo3.x + demo3.w - 10.0, bottom: demo3.y + 23.0 },
        pri,
    );
    draw_text(
        ctx,
        &gfx.fonts.metric_lbl,
        q_desc,
        D2D_RECT_F { left: demo3.x + 12.0, top: demo3.y + 22.0, right: demo3.x + demo3.w - 10.0, bottom: demo3.y + 39.0 },
        acc,
    );
    draw_text(
        ctx,
        &gfx.fonts.metric_lbl,
        "Finds Steam/Epic games, apps, Windows settings & files.\nAutomatically suppressed while playing fullscreen games\nso an accidental keypress never minimizes your match.",
        D2D_RECT_F { left: c3.x + 14.0, top: c3.y + 90.0, right: c3.x + c3.w - 14.0, bottom: c3.y + c3.h - 10.0 },
        sec,
    );

    // ── CARD 4 (Bottom-Right): Living Pill, Power Menu & Live Test Alert! ──
    let c4 = draw_card_box(x + cw + gap, y + ch + gap)?;
    draw_text(
        ctx,
        &gfx.fonts.panel_title,
        "⚡  Living Pill & Power Menu",
        D2D_RECT_F { left: c4.x + 14.0, top: c4.y + 10.0, right: c4.x + c4.w - 14.0, bottom: c4.y + 30.0 },
        pri,
    );
    draw_text(
        ctx,
        &gfx.fonts.metric_lbl,
        "Click your Central Pill anytime for Sound Suite, Stash\nsnips, To-Do, Google Calendar & the bottom-right Power\nmenu (2-click safety confirm on Restart & Shut Down).",
        D2D_RECT_F { left: c4.x + 14.0, top: c4.y + 36.0, right: c4.x + c4.w - 14.0, bottom: c4.y + 96.0 },
        sec,
    );

    // Fun live interactive test pill alert button!
    let test_r = BsRect {
        x: c4.x + 14.0,
        y: c4.y + 106.0,
        w: c4.w - 28.0,
        h: 42.0,
        radius: 11.0,
    };
    st.hits.push(WizHit {
        id: WizControl::SendTestAlertBtn,
        rect: test_r,
    });
    let t_hov = st.hover == Some(WizControl::SendTestAlertBtn);
    solid_brush.SetColor(&to_d2d(
        palette.accent,
        alpha * if t_hov { 0.34 } else { 0.18 },
    ));
    ctx.FillRoundedRectangle(&to_rounded(test_r), solid_brush);
    solid_brush.SetColor(&to_d2d(palette.accent, alpha * 0.85));
    ctx.DrawRoundedRectangle(&to_rounded(test_r), solid_brush, 1.1, None);
    draw_text(
        ctx,
        &gfx.fonts.button_lbl,
        "⚡  Send Live Test Notification to My Pill",
        to_rect(test_r),
        pri,
    );

    Ok(())
}

// ============================================================================
// Win32 Window Procedure (Drag, Hover, Click, Inline Name Typing, Keyboard Nav)
// ============================================================================

unsafe extern "system" fn onboarding_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWL_USERDATA) as *mut OnboardingWndState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;
    let scale = (st.dpi / 96.0).max(0.5);

    match msg {
        WM_CHAR => {
            if st.name_focused {
                if let Some(ch) = char::from_u32(wparam.0 as u32) {
                    if !ch.is_control() && st.cfg.user_greeting_name.chars().count() < 24 {
                        st.cfg.user_greeting_name.push(ch);
                        st.emit_preview(None);
                    }
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            if st.name_focused {
                if vk == VK_BACK.0 {
                    st.cfg.user_greeting_name.pop();
                    st.emit_preview(None);
                } else if vk == VK_RETURN.0 || vk == VK_ESCAPE.0 {
                    st.name_focused = false;
                    st.wake_host();
                }
                return LRESULT(0);
            }
            if vk == VK_ESCAPE.0 {
                st.begin_close(false, true);
            } else if vk == VK_RETURN.0 {
                if st.stage == 1 && !st.pill_forged {
                    st.handle_click(-1.0, -1.0); // no-op fallback
                    st.forge_arc_active = true;
                    st.forge_arc_fired_event = false;
                    st.forge_arc_spring.set_params(180.0, 22.0);
                    st.forge_arc_spring.snap(0.0);
                    st.forge_arc_spring.target = 1.0;
                    st.forge_arc_spring.impulse(2.8);
                    st.wake_host();
                } else if st.stage + 1 < ONBOARDING_STAGE_COUNT {
                    st.go_to_stage(st.stage + 1);
                } else {
                    st.begin_close(st.open_studio_after, false);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if st.dragging_window {
                let mut pt = POINT::default();
                if GetCursorPos(&mut pt).is_ok() {
                    let _ = SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        pt.x - st.drag_offset.x,
                        pt.y - st.drag_offset.y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                }
                return LRESULT(0);
            }
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut tme);

            let x = ((lparam.0 & 0xFFFF) as i16 as f32) / scale;
            let y = (((lparam.0 >> 16) & 0xFFFF) as i16 as f32) / scale;
            let new_hov = st
                .hits
                .iter()
                .rev()
                .find(|h| rect_contains(h.rect, x, y))
                .map(|h| h.id);
            if new_hov != st.hover {
                st.hover = new_hov;
                st.wake_host();
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if st.hover.is_some() {
                st.hover = None;
                st.wake_host();
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = ((lparam.0 & 0xFFFF) as i16 as f32) / scale;
            let y = (((lparam.0 >> 16) & 0xFFFF) as i16 as f32) / scale;
            if !st.handle_click(x, y) && y <= WIZ_PAD_DIP + 54.0 {
                // Drag the frosted-glass Setup window freely by its top header bar
                let mut pt = POINT::default();
                let mut wr = RECT::default();
                if GetCursorPos(&mut pt).is_ok() && GetWindowRect(hwnd, &mut wr).is_ok() {
                    st.dragging_window = true;
                    st.drag_offset = POINT {
                        x: pt.x - wr.left,
                        y: pt.y - wr.top,
                    };
                    SetCapture(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if st.dragging_window {
                st.dragging_window = false;
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_forge_presets_always_keep_pill_and_controls() {
        for preset in [
            ShardPresetKind::GamerFullRig,
            ShardPresetKind::CleanEssentials,
            ShardPresetKind::MinimalZen,
        ] {
            let m = preset.mask();
            assert!(m.pill, "Central Pill must always remain active");
            assert!(m.controls, "Controls shard should be included in starter presets");
        }
        let gamer = ShardPresetKind::GamerFullRig.mask();
        assert!(gamer.search && gamer.apps && gamer.telemetry && gamer.tray);
        let zen = ShardPresetKind::MinimalZen.mask();
        assert!(!zen.search && !zen.apps && !zen.telemetry);
    }

    #[test]
    fn onboarding_stage_count_and_swatches_valid() {
        assert_eq!(ONBOARDING_STAGE_COUNT, 6);
        assert_eq!(SETUP_SWATCHES.len(), 7);
        assert!(SETUP_SWATCHES.last().unwrap().is_wallpaper);
    }
}
