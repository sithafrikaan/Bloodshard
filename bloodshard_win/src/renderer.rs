use crate::ai_limits::AiLimitsData;
use crate::apps::AppEntry;
use crate::audio::AudioSnapshot;
use crate::calendar_hub::{CalDate, CalendarAndTodoHub};
use crate::compositor::{BackdropRegion, GraphicsCore, TextFormats, WindowSurface};
use crate::config::{
    BarPosition, HostConfig, BTN_STYLE_CAPSULE, BTN_STYLE_SHARP, CONTROLS_SLIDER2_OFF,
    TRAY_ICON_DOTS, TRAY_ICON_GRID, TRAY_ICON_MINIMAL,
};
use crate::core_abi::*;
use crate::hub_ui::{
    compute_controls_popover_rect, draw_controls_flyout, draw_controls_shard_contents,
    draw_expanded_command_hub, ControlsHitAction, ControlsSliderHit, PillInputFocus,
    PowerMenuAction, BS_SHARD_CONTROLS,
};
use crate::media::MediaState;
use crate::quick_settings::QuickSettingsSnapshot;
use crate::stash_bridge::{PillAlert, PillAlertKind, StashEntry};
use crate::telemetry::{PerfHistory, RigTelemetry, TopResourceApp};
use crate::tray::{TrayIconEntry, TrayPlacement};
use std::collections::BTreeMap;
use std::f32::consts::PI;
use std::path::PathBuf;
use windows::core::HSTRING;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Factory, ID2D1Factory1, ID2D1RenderTarget,
    ID2D1SolidColorBrush, ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT,
    D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_DASH, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_INTERPOLATION_MODE_LINEAR,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_LINE_JOIN_ROUND, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
};
use windows::Win32::Graphics::DirectWrite::{IDWriteTextFormat, DWRITE_MEASURING_MODE_NATURAL};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomePanelTab {
    SoundSuite = 0,
    Stash = 1,
    Calendar = 2,
    Todo = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerfTab {
    Cpu = 0,
    Ram = 1,
    Gpu = 2,
    Net = 3,
}

#[derive(Debug, Clone)]
pub enum PerfHitAction {
    SelectTab(PerfTab),
    KillProcess(u32),
    OpenTopInSearch,
    Close,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum TrayPopoverAction {
    ToggleCustomize,
    SetPlacement(String, TrayPlacement),
    ScrollCustomize(i32),
    UnhideAll,
    Close,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct TrayIconHit {
    pub rect: BsRect,
    pub runtime_id: String,
    pub pref_key: String,
    pub label: String,
    pub placement: TrayPlacement,
}

pub struct FrameContext<'a> {
    pub apps: &'a [AppEntry],
    pub media: &'a MediaState,
    pub telemetry_raw: &'a RigTelemetry,
    pub perf_history: &'a PerfHistory,
    pub top_apps: &'a [TopResourceApp],
    pub perf_popover_open: bool,
    pub perf_pop_t: f32,
    pub perf_tab: PerfTab,
    pub tray_entries: &'a [TrayIconEntry],
    pub tray_popover_open: bool,
    pub tray_pop_t: f32,
    pub tray_customize_mode: bool,
    pub tray_customize_scroll: usize,
    pub ai_data: &'a AiLimitsData,
    pub cfg: &'a HostConfig,
    pub bar_position: BarPosition,
    pub surf_size_dip: (f32, f32),
    pub audio: &'a AudioSnapshot,
    pub audio_render: BsAudioRender,
    pub net_render: BsNetworkRender,
    pub pill_event: BsPillEventState,
    pub active_alert: Option<&'a PillAlert>,
    pub alert_copied_flash: bool,
    pub ai_popover_open: bool,
    pub ai_pop_t: f32,
    pub show_controls_shard: bool,
    pub controls_popover_open: bool,
    pub controls_pop_t: f32,
    pub controls_audio_list_open: bool,
    pub quick_settings: &'a QuickSettingsSnapshot,
    pub oled_dimmer_enabled: bool,
    pub oled_dimmer_opacity_pct: u8,
    pub calendar_hub: &'a CalendarAndTodoHub,
    pub cal_week_offset: i32,
    pub cal_selected_date: CalDate,
    pub pill_input_focus: PillInputFocus,
    pub pill_input_text: &'a str,
    pub power_menu_open: bool,
    pub power_menu_t: f32,
    pub power_confirm: Option<PowerMenuAction>,
    pub onboarding_empty_beacon: bool,
    pub onboarding_highlight: Option<(u32, f32)>,
    pub onboarding_sweep_t: f32,
    pub home_tab: HomePanelTab,
    pub stash_items: &'a [StashEntry],
    pub local_date: (u16, u16, u16, u16), // (year, month 1..12, day 1..31, dow 0=Sun..6=Sat)
    pub edit_state: BsEditState,
    pub edit_guides: &'a [BsSnapGuide],
    pub shard_overrides: &'a [BsShardLayoutOverride],
    pub profile_names: &'a [String],
    pub active_profile: &'a str,
    pub hover_dip: Option<(f32, f32)>,
    pub time_secs: f32,
}

#[derive(Debug, Clone)]
pub enum HomeHitAction {
    SelectTab(HomePanelTab),
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    ToggleTheme,
    OpenStudio,
    ToggleEditMode,
    FitActiveWindowClear,
    Quit,
    ToggleMicMute,
    ToggleSoloComms,
    SwitchAudioDevice(String),
    ToggleSessionMute(Option<u32>),
    SwitchProfile(String),
    CopyStashItem(PathBuf),
    OpenStashItem(PathBuf),
    ClearStash,
    OpenStashFolder,
    OpenClipboardSearch,
    ToggleOledDimmer,
    ToggleTodo(u64),
    DeleteTodo(u64),
    FocusTodoInput,
    SubmitTodoInput,
    CalWeekStep(i32),
    CalJumpToday,
    CalSelectDate(CalDate),
    CalSyncNow,
    CalDeleteLocalEvent(u64),
    FocusCalendarInput,
    SubmitCalendarInput,
    TogglePowerMenu,
    PowerAction(PowerMenuAction),
}

#[derive(Debug, Clone)]
pub struct SliderHit {
    pub rect: BsRect,
    pub pid: Option<u32>,
}

#[derive(Debug, Clone)]
pub enum EditToolbarAction {
    SaveProfile,
    ResetLayout,
    Done,
}

#[derive(Debug, Clone)]
pub enum AiPopoverAction {
    Refresh,
    ConfigureInStudio,
    Close,
}

#[derive(Debug, Clone, Default)]
pub struct BarHitMap {
    /// Horizontal DIP shift applied to the 6 core shards when centering the Controls shard.
    /// Add this to client `x` before calling `bar.core.hit_test` / `on_pointer_*` so cursor
    /// hover and clicks align to 0.00px!
    pub core_shift_x: f32,
    pub shard_rects: Vec<(u32, BsRect)>,
    pub dock_app_hits: Vec<(BsRect, u32)>,
    pub home_panel_rect: Option<BsRect>,
    pub home_buttons: Vec<(BsRect, HomeHitAction)>,
    pub home_sliders: Vec<SliderHit>,
    pub power_menu_rect: Option<BsRect>,
    pub power_menu_buttons: Vec<(BsRect, HomeHitAction)>,
    pub stash_drag_rows: Vec<(BsRect, PathBuf)>,
    pub pill_mic_rect: Option<BsRect>,
    pub alert_banner_rect: Option<BsRect>,
    pub alert_open_btn: Option<BsRect>,
    pub alert_close_btn: Option<BsRect>,
    pub ai_popover_rect: Option<BsRect>,
    pub ai_popover_buttons: Vec<(BsRect, AiPopoverAction)>,
    pub telemetry_cols: Vec<(BsRect, PerfTab)>,
    pub perf_popover_rect: Option<BsRect>,
    pub perf_buttons: Vec<(BsRect, PerfHitAction)>,
    pub tray_chevron_rect: Option<BsRect>,
    pub tray_icon_hits: Vec<TrayIconHit>,
    pub tray_popover_rect: Option<BsRect>,
    pub tray_popover_buttons: Vec<(BsRect, TrayPopoverAction)>,
    pub controls_popover_rect: Option<BsRect>,
    pub controls_buttons: Vec<(BsRect, ControlsHitAction)>,
    pub controls_sliders: Vec<ControlsSliderHit>,
    /// Stable full-open (`open_t = 1.0`) bounding rect of whichever single popover/hub/alert is
    /// currently open or animating, so `SetWindowRgn` updates ONCE on open & ONCE on close
    /// (0 per-frame GDI churn, 0 visual clipping, AND 100% click-through across the rest of the screen!).
    pub popover_region_rect: Option<BsRect>,
    pub edit_toolbar_rect: Option<BsRect>,
    pub edit_buttons: Vec<(BsRect, EditToolbarAction)>,
}

#[inline]
pub fn rect_contains(r: BsRect, x: f32, y: f32) -> bool {
    r.w > 0.0 && r.h > 0.0 && x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h
}

#[inline]
pub fn to_d2d(c: BsColor, alpha_mul: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c.r.clamp(0.0, 1.0),
        g: c.g.clamp(0.0, 1.0),
        b: c.b.clamp(0.0, 1.0),
        a: (c.a * alpha_mul).clamp(0.0, 1.0),
    }
}

#[inline]
pub fn to_rect(r: BsRect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.x + r.w,
        bottom: r.y + r.h,
    }
}

#[inline]
pub fn to_rounded(r: BsRect) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: to_rect(r),
        radiusX: r.radius,
        radiusY: r.radius,
    }
}

pub fn compute_home_suite_rect(
    bounds: &BsSurfaceBounds,
    pill: &BsPillRender,
    pos: BarPosition,
    expanded_hub: bool,
    show_calendar: bool,
) -> BsRect {
    let open_t = pill.open_t.clamp(0.0, 1.0);
    let (ideal_w, ideal_h) = if expanded_hub {
        (464.0f32, if show_calendar { 554.0f32 } else { 412.0f32 })
    } else {
        (480.0f32, 262.0f32)
    };
    if pos.is_vertical() {
        let target_w = ideal_w.min((bounds.surface_width - pill.pill_rect.w - 28.0).max(340.0));
        let target_h = ideal_h.min((bounds.surface_height - 16.0).max(200.0));
        let w = pill.pill_rect.w + (target_w - pill.pill_rect.w) * open_t;
        let h = pill.pill_rect.h + (target_h - pill.pill_rect.h) * open_t;
        let gap = 10.0 * open_t;
        let x = match pos {
            BarPosition::Left => (pill.pill_rect.x + pill.pill_rect.w + gap)
                .min((bounds.surface_width - w - 6.0).max(6.0)),
            _ => (pill.pill_rect.x - gap - w).max(6.0),
        };
        let cy = pill.pill_rect.y + pill.pill_rect.h * 0.5;
        let y = (cy - h * 0.5).clamp(8.0, (bounds.surface_height - h - 8.0).max(8.0));
        return BsRect {
            x,
            y,
            w,
            h,
            radius: 20.0,
        };
    }
    let target_w = ideal_w.min((bounds.surface_width - 16.0).max(360.0));
    let target_h = ideal_h.min((bounds.surface_height - bounds.bar_height - 20.0).max(200.0));
    let w = pill.pill_rect.w + (target_w - pill.pill_rect.w) * open_t;
    let h = 42.0 + (target_h - 42.0) * open_t;
    let cx = pill.pill_rect.x + pill.pill_rect.w * 0.5;
    let x = (cx - w * 0.5).clamp(8.0, (bounds.surface_width - w - 8.0).max(8.0));
    let gap = 10.0 * open_t;
    let y = match pos {
        BarPosition::Top => (pill.pill_rect.y + pill.pill_rect.h + gap)
            .min((bounds.surface_height - h - 6.0).max(6.0)),
        _ => (pill.pill_rect.y - gap - h).max(6.0),
    };
    BsRect {
        x,
        y,
        w,
        h,
        radius: 20.0,
    }
}

pub const TRAY_CUSTOMIZE_VISIBLE_ROWS: usize = 7;

pub fn button_radius_for(style: u32, default_r: f32, h: f32) -> f32 {
    match style {
        BTN_STYLE_CAPSULE => (h * 0.5).max(default_r),
        BTN_STYLE_SHARP => (default_r * 0.45).max(3.0),
        _ => default_r,
    }
}

fn place_popover_relative(
    bounds: &BsSurfaceBounds,
    anchor: &BsRect,
    w: f32,
    h: f32,
    pos: BarPosition,
    radius: f32,
    open_t: f32,
) -> BsRect {
    let t = open_t.clamp(0.0, 1.0);
    let gap = 10.0 * t;
    if pos.is_vertical() {
        let max_w = w.min((bounds.surface_width - anchor.w - 28.0).max(176.0));
        let max_h = h.min((bounds.surface_height - 16.0).max(104.0));
        let cur_w = anchor.w.min(max_w) + (max_w - anchor.w.min(max_w)) * t;
        let cur_h = anchor.h.min(max_h) + (max_h - anchor.h.min(max_h)) * t;
        let x = match pos {
            BarPosition::Left => (anchor.x + anchor.w + gap)
                .min((bounds.surface_width - cur_w - 6.0).max(6.0)),
            _ => (anchor.x - gap - cur_w).max(6.0),
        };
        let cy = anchor.y + anchor.h * 0.5;
        let y = (cy - cur_h * 0.5).clamp(8.0, (bounds.surface_height - cur_h - 8.0).max(8.0));
        return BsRect { x, y, w: cur_w, h: cur_h, radius };
    }
    let max_w = w.min((bounds.surface_width - 16.0).max(176.0));
    let max_h = h.min((bounds.surface_height - bounds.bar_height - 16.0).max(104.0));
    let start_w = anchor.w.clamp(48.0, max_w);
    let start_h = 38.0f32.min(max_h);
    let cur_w = start_w + (max_w - start_w) * t;
    let cur_h = start_h + (max_h - start_h) * t;
    let cx = anchor.x + anchor.w * 0.5;
    let x = (cx - cur_w * 0.5).clamp(10.0, (bounds.surface_width - cur_w - 10.0).max(10.0));
    let y = match pos {
        BarPosition::Top => (anchor.y + anchor.h + gap)
            .min((bounds.surface_height - cur_h - 6.0).max(6.0)),
        _ => (anchor.y - gap - cur_h).max(8.0),
    };
    BsRect { x, y, w: cur_w, h: cur_h, radius }
}

pub fn compute_tray_popover_rect(
    bounds: &BsSurfaceBounds,
    tray_rect: &BsRect,
    item_count: usize,
    customize_mode: bool,
    pos: BarPosition,
    open_t: f32,
) -> BsRect {
    let (w, h) = if customize_mode {
        let rows = item_count.clamp(1, TRAY_CUSTOMIZE_VISIBLE_ROWS) as f32;
        (332.0f32, (62.0 + rows * 27.0).min(286.0))
    } else {
        let cols = item_count.clamp(3, 5);
        let rows = item_count.max(1).div_ceil(cols).clamp(1, 5) as f32;
        let tile_w = 34.0f32;
        let tile_h = 32.0f32;
        let gap = 4.0f32;
        let pad = 10.0f32;
        let grid_w = (cols as f32) * tile_w + ((cols - 1) as f32) * gap;
        let w_calc = (grid_w + pad * 2.0).max(176.0);
        let h_calc = 58.0 + rows * tile_h + (rows - 1.0).max(0.0) * gap;
        (w_calc, h_calc.min(244.0))
    };
    place_popover_relative(bounds, tray_rect, w, h, pos, 16.0, open_t)
}

pub fn compute_perf_popover_rect(
    bounds: &BsSurfaceBounds,
    telem_rect: &BsRect,
    pos: BarPosition,
    open_t: f32,
) -> BsRect {
    place_popover_relative(bounds, telem_rect, 376.0, 258.0, pos, 18.0, open_t)
}

pub fn compute_ai_popover_rect(
    bounds: &BsSurfaceBounds,
    ai_rect: &BsRect,
    pos: BarPosition,
    open_t: f32,
) -> BsRect {
    place_popover_relative(bounds, ai_rect, 264.0, 162.0, pos, 18.0, open_t)
}

pub fn compute_alert_banner_rect(
    bounds: &BsSurfaceBounds,
    pill_rect: &BsRect,
    expand_t: f32,
    has_thumb: bool,
    pos: BarPosition,
) -> BsRect {
    let target_w = if has_thumb { 408.0 } else { 336.0 };
    let target_h = if has_thumb { 70.0 } else { 56.0 };
    let t = expand_t.clamp(0.0, 1.0);
    let w = 180.0 + (target_w - 180.0) * t;
    let h = 28.0 + (target_h - 28.0) * t;
    place_popover_relative(bounds, pill_rect, w, h, pos, 16.0, 1.0)
}

pub fn compute_edit_toolbar_rect(bounds: &BsSurfaceBounds, pos: BarPosition) -> BsRect {
    let w = 590.0f32.min((bounds.surface_width - 24.0).max(360.0));
    let h = 42.0;
    let x = ((bounds.surface_width - w) * 0.5).max(12.0);
    let y = match pos {
        BarPosition::Top => (bounds.surface_height - h - 18.0).max(80.0),
        _ => 16.0,
    };
    BsRect {
        x,
        y,
        w,
        h,
        radius: 14.0,
    }
}

pub fn render_frame(
    gfx: &GraphicsCore,
    surface: &mut WindowSurface,
    core: &BloodCore,
    fctx: &FrameContext<'_>,
) -> windows::core::Result<BarHitMap> {
    let mut bounds = core.get_surface_bounds();
    let palette = core.get_palette();
    let global_alpha = bounds.visible_opacity.clamp(0.0, 1.0);
    let glow_strength = fctx.cfg.border_glow.clamp(0.0, 1.0);

    let mut shard_search = core.get_shard(BS_SHARD_SEARCH);
    let mut shard_apps = core.get_shard(BS_SHARD_APPS);
    let mut shard_pill = core.get_shard(BS_SHARD_PILL);
    let mut shard_telem = core.get_shard(BS_SHARD_TELEMETRY);
    let mut shard_tray = core.get_shard(BS_SHARD_TRAY);
    let mut shard_ai = core.get_shard(BS_SHARD_AI);
    let shard_panel = core.get_shard(BS_SHARD_HOME_PANEL);

    let mut pill = core.get_pill();
    let telem = core.get_telemetry();
    let ai = core.get_ai();

    let is_vertical = fctx.bar_position.is_vertical();
    let app_count = core.get_app_count() as usize;
    let mut app_renders = Vec::with_capacity(app_count);
    let mut app_icons = Vec::with_capacity(app_count);
    for idx in 0..app_count {
        if let Some(item) = core.get_app_item(idx as u32) {
            let entry = fctx.apps.iter().find(|a| a.id as u64 == item.app_id);
            let bmp = entry.and_then(|e| surface.get_or_load_icon(e));
            app_renders.push((item, entry));
            app_icons.push(bmp);
        }
    }

    let mut tray_icons: Vec<Option<ID2D1Bitmap1>> = Vec::with_capacity(fctx.tray_entries.len());
    for entry in fctx.tray_entries {
        let bmp = surface.get_or_load_tray_icon(
            &entry.runtime_id,
            entry.icon_rev,
            entry.icon_pixels.as_ref(),
        );
        tray_icons.push(bmp);
    }

    let alert_thumb_bmp = fctx.active_alert.and_then(|al| {
        if al.thumb_w > 0 && al.thumb_h > 0 && !al.thumb_pbgra.is_empty() {
            let key = (al.thumb_pbgra.as_ptr() as u64)
                ^ ((al.thumb_w as u64) << 32)
                ^ (al.thumb_h as u64);
            surface.get_or_create_alert_thumb(key, al.thumb_w, al.thumb_h, &al.thumb_pbgra)
        } else {
            None
        }
    });

    let media_art_bmp = surface.get_or_create_media_art(
        fctx.media.art_rev,
        fctx.media.art_w,
        fctx.media.art_h,
        &fctx.media.art_pbgra,
    );

    let mut shard_controls = BsShardRender {
        rect: BsRect::default(),
        fill: palette.glass_fill,
        border: palette.glass_border,
        opacity: 1.0,
        elevation: 0.65,
        hover_t: 0.0,
        visible: u8::from(fctx.show_controls_shard),
        hovered: 0,
        active: u8::from(fctx.controls_popover_open),
        _pad0: 0,
    };

    let mut hit_map = BarHitMap::default();

    // Vertical Left/Right edge bar layout: stack visible shards cleanly into a sleek vertical glass rail!
    if is_vertical {
        bounds.surface_width = fctx.surf_size_dip.0.max(520.0);
        bounds.surface_height = fctx.surf_size_dip.1.max(360.0);
        let rail_w = (54.0 * fctx.cfg.bar_scale).clamp(46.0, 66.0);
        let margin = fctx.cfg.edge_margin.clamp(4.0, 48.0);
        let rail_x = match fctx.bar_position {
            BarPosition::Left => margin,
            _ => (bounds.surface_width - margin - rail_w).max(4.0),
        };
        let gap = fctx.cfg.shard_spacing.clamp(4.0, 20.0);
        let rad = fctx.cfg.corner_radius.min(rail_w * 0.48);

        let pinned_tray_cnt = fctx
            .tray_entries
            .iter()
            .filter(|e| e.placement == TrayPlacement::Pinned)
            .count()
            .min(6);
        let apps_shown = app_renders.len().min(10);

        let h_search = if shard_search.visible != 0 { 44.0 } else { 0.0 };
        let h_apps = if shard_apps.visible != 0 && apps_shown > 0 {
            12.0 + (apps_shown as f32) * 38.0
        } else {
            0.0
        };
        let h_pill = if shard_pill.visible != 0 {
            if fctx.cfg.clock_show_date { 64.0 } else { 48.0 }
        } else {
            0.0
        };
        let h_telem = if shard_telem.visible != 0 {
            let mut rows = 0;
            if fctx.cfg.show_cpu { rows += 1; }
            if fctx.cfg.show_ram { rows += 1; }
            if fctx.cfg.show_gpu && telem.gpu_available != 0 { rows += 1; }
            if fctx.cfg.show_network_stats { rows += 1; }
            (16.0 + (rows.max(1) as f32) * 24.0).clamp(44.0, 120.0)
        } else {
            0.0
        };
        let h_tray = if shard_tray.visible != 0 {
            14.0 + 26.0 + (pinned_tray_cnt as f32) * 26.0
        } else {
            0.0
        };
        let h_ai = if shard_ai.visible != 0 && ai.visible != 0 {
            52.0
        } else {
            0.0
        };
        let h_controls = if fctx.show_controls_shard { 72.0 } else { 0.0 };

        let heights = [h_search, h_apps, h_pill, h_telem, h_tray, h_ai, h_controls];
        let active_cnt = heights.iter().filter(|&&h| h > 0.0).count();
        let total_h: f32 =
            heights.iter().sum::<f32>() + (active_cnt.saturating_sub(1) as f32) * gap;
        let mut cur_y = ((bounds.surface_height - total_h) * 0.5).max(10.0);

        let place = |sh: &mut BsShardRender, h: f32, cy: &mut f32| {
            if h > 0.0 {
                let r = BsRect {
                    x: rail_x,
                    y: *cy,
                    w: rail_w,
                    h,
                    radius: rad,
                };
                sh.rect = r;
                sh.opacity = 1.0;
                if let Some((hx, hy)) = fctx.hover_dip {
                    let hov = rect_contains(r, hx, hy);
                    sh.hovered = u8::from(hov);
                    sh.hover_t = if hov { 1.0 } else { 0.0 };
                }
                *cy += h + gap;
            } else {
                sh.rect.w = 0.0;
                sh.rect.h = 0.0;
            }
        };

        place(&mut shard_search, h_search, &mut cur_y);
        place(&mut shard_apps, h_apps, &mut cur_y);
        place(&mut shard_pill, h_pill, &mut cur_y);
        place(&mut shard_telem, h_telem, &mut cur_y);
        place(&mut shard_tray, h_tray, &mut cur_y);
        place(&mut shard_ai, h_ai, &mut cur_y);
        place(&mut shard_controls, h_controls, &mut cur_y);
        pill.pill_rect = shard_pill.rect;

        // Recompute vertical app dock slots so hover previews & clicks match exact pixel positions
        if shard_apps.visible != 0 && shard_apps.rect.h > 4.0 {
            let slot_w = rail_w - 8.0;
            let slot_h = 36.0;
            for (idx, (item, _)) in app_renders.iter_mut().take(apps_shown).enumerate() {
                let r = BsRect {
                    x: shard_apps.rect.x + 4.0,
                    y: shard_apps.rect.y + 6.0 + (idx as f32) * 38.0,
                    w: slot_w,
                    h: slot_h,
                    radius: 10.0,
                };
                item.rect = r;
                item.offset_y = 0.0;
                item.scale = 1.0;
                let hov = fctx
                    .hover_dip
                    .map(|(hx, hy)| rect_contains(r, hx, hy))
                    .unwrap_or(false);
                item.hover_t = if hov { 1.0 } else { 0.0 };
            }
        }
    } else if fctx.show_controls_shard {
        // Horizontal bars: place the dedicated Controls shard cleanly to the right of the rightmost
        // visible shard and gently re-center the row so the entire floating glass bar stays balanced!
        let ctrl_w = (94.0 * fctx.cfg.bar_scale).clamp(76.0, 124.0);
        let gap = fctx.cfg.shard_spacing.clamp(4.0, 24.0);
        let mut ref_right = 0.0f32;
        let mut ref_y = 0.0f32;
        let mut ref_h = (52.0 * fctx.cfg.bar_scale).clamp(38.0, 76.0);
        let mut ref_rad = fctx.cfg.corner_radius;
        let mut any_other = false;
        for (sid, sh) in [
            (BS_SHARD_SEARCH, &shard_search),
            (BS_SHARD_APPS, &shard_apps),
            (BS_SHARD_PILL, &shard_pill),
            (BS_SHARD_TELEMETRY, &shard_telem),
            (BS_SHARD_TRAY, &shard_tray),
            (BS_SHARD_AI, &shard_ai),
        ] {
            let extra_vis = if sid == BS_SHARD_AI { ai.visible != 0 } else { true };
            if sh.visible != 0 && extra_vis && sh.rect.w > 2.0 {
                ref_right = ref_right.max(sh.rect.x + sh.rect.w);
                ref_y = sh.rect.y;
                ref_h = sh.rect.h;
                ref_rad = sh.rect.radius;
                any_other = true;
            }
        }
        let cx = if any_other {
            let shift = if fctx.edit_state.active == 0 && fctx.shard_overrides.is_empty() {
                let half = (ctrl_w + gap) * 0.5;
                // Only shift if all shards still stay safely inside bounds
                let min_x = [
                    &shard_search,
                    &shard_apps,
                    &shard_pill,
                    &shard_telem,
                    &shard_tray,
                    &shard_ai,
                ]
                .iter()
                .filter(|s| s.visible != 0 && s.rect.w > 2.0)
                .map(|s| s.rect.x)
                .fold(f32::MAX, f32::min);
                if min_x - half >= 8.0 {
                    half
                } else {
                    0.0
                }
            } else {
                0.0
            };
            if shift > 0.1 {
                hit_map.core_shift_x = shift;
                for sh in [
                    &mut shard_search,
                    &mut shard_apps,
                    &mut shard_pill,
                    &mut shard_telem,
                    &mut shard_tray,
                    &mut shard_ai,
                ] {
                    if sh.visible != 0 && sh.rect.w > 2.0 {
                        sh.rect.x -= shift;
                    }
                }
                pill.pill_rect.x -= shift;
                for (item, _) in &mut app_renders {
                    item.rect.x -= shift;
                }
                ref_right -= shift;
            }
            (ref_right + gap).min((bounds.surface_width - ctrl_w - 8.0).max(8.0))
        } else {
            ((bounds.surface_width - ctrl_w) * 0.5).max(8.0)
        };
        let cy = if any_other {
            ref_y
        } else if matches!(fctx.bar_position, BarPosition::Top) {
            fctx.cfg.edge_margin
        } else {
            (bounds.surface_height - fctx.cfg.edge_margin - ref_h).max(8.0)
        };
        let cr = BsRect {
            x: cx,
            y: cy,
            w: ctrl_w,
            h: ref_h,
            radius: ref_rad,
        };
        shard_controls.rect = cr;
        if let Some((hx, hy)) = fctx.hover_dip {
            let hov = rect_contains(cr, hx, hy);
            shard_controls.hovered = u8::from(hov);
            shard_controls.hover_t = if hov { 1.0 } else { 0.0 };
        }
    }

    for (sid, sh) in [
        (BS_SHARD_SEARCH, &shard_search),
        (BS_SHARD_APPS, &shard_apps),
        (BS_SHARD_PILL, &shard_pill),
        (BS_SHARD_TELEMETRY, &shard_telem),
        (BS_SHARD_TRAY, &shard_tray),
        (BS_SHARD_AI, &shard_ai),
        (BS_SHARD_CONTROLS, &shard_controls),
    ] {
        let extra_vis = if sid == BS_SHARD_AI {
            ai.visible != 0
        } else {
            true
        };
        if sh.visible != 0 && extra_vis && sh.rect.w > 2.0 && sh.rect.h > 2.0 {
            hit_map.shard_rects.push((sid, sh.rect));
        }
    }
    for (item, _) in &app_renders {
        if item.rect.w > 2.0 && item.rect.h > 2.0 {
            hit_map.dock_app_hits.push((item.rect, item.app_id as u32));
        }
    }

    let bar_shards_pre: [(u32, BsShardRender); 6] = [
        (BS_SHARD_SEARCH, shard_search),
        (BS_SHARD_APPS, shard_apps),
        (BS_SHARD_PILL, shard_pill),
        (BS_SHARD_TELEMETRY, shard_telem),
        (BS_SHARD_TRAY, shard_tray),
        (BS_SHARD_AI, shard_ai),
    ];
    let mut fused_groups: BTreeMap<i32, Vec<(u32, BsRect)>> = BTreeMap::new();
    for (sid, sh) in &bar_shards_pre {
        if sh.visible != 0 && sh.rect.w > 2.0 {
            if let Some(ov) = fctx.shard_overrides.iter().find(|o| o.shard_id == *sid) {
                if ov.fused_group >= 0 {
                    fused_groups
                        .entry(ov.fused_group)
                        .or_default()
                        .push((*sid, sh.rect));
                }
            }
        }
    }
    let mut fused_member_ids = [false; 7];
    let mut fused_capsules: Vec<(BsRect, Vec<BsRect>)> = Vec::new();
    for (_gid, members) in fused_groups {
        if members.len() >= 2 {
            let mut min_x = f32::MAX;
            let mut min_y = f32::MAX;
            let mut max_x = f32::MIN;
            let mut max_y = f32::MIN;
            let mut radius = fctx.cfg.corner_radius;
            let mut rects = Vec::with_capacity(members.len());
            for (sid, r) in members {
                if (sid as usize) < fused_member_ids.len() {
                    fused_member_ids[sid as usize] = true;
                }
                min_x = min_x.min(r.x);
                min_y = min_y.min(r.y);
                max_x = max_x.max(r.x + r.w);
                max_y = max_y.max(r.y + r.h);
                radius = radius.max(r.radius);
                rects.push(r);
            }
            rects.sort_by(|a, b| a.x.total_cmp(&b.x));
            fused_capsules.push((
                BsRect {
                    x: min_x,
                    y: min_y,
                    w: max_x - min_x,
                    h: max_y - min_y,
                    radius,
                },
                rects,
            ));
        }
    }

    let live_blur = fctx.cfg.backdrop_blur && surface.has_live_blur();
    let mut backdrop_regions: Vec<BackdropRegion> = Vec::with_capacity(8);

    // Pre-compute live Windows 11 HostBackdropBrush blur regions for every visible glass island
    if live_blur && fctx.onboarding_empty_beacon {
        let bw = 250.0f32.min((bounds.surface_width - 24.0).max(160.0));
        let bh = (50.0 * fctx.cfg.bar_scale).clamp(38.0, 66.0);
        let bx = (bounds.surface_width - bw) * 0.5;
        let by = match fctx.bar_position {
            BarPosition::Top => fctx.cfg.edge_margin,
            _ => (bounds.surface_height - fctx.cfg.edge_margin - bh).max(8.0),
        };
        backdrop_regions.push(BackdropRegion {
            x: bx,
            y: by,
            w: bw,
            h: bh,
            radius: bh * 0.5,
            opacity: 0.72,
        });
    } else if live_blur && (global_alpha > 0.01 || fctx.edit_state.active != 0) {
        let eff_alpha = if fctx.edit_state.active != 0 {
            global_alpha.max(0.95)
        } else {
            global_alpha
        };
        for (cap_r, _) in &fused_capsules {
            backdrop_regions.push(BackdropRegion {
                x: cap_r.x,
                y: cap_r.y,
                w: cap_r.w,
                h: cap_r.h,
                radius: cap_r.radius,
                opacity: eff_alpha,
            });
        }
        for (sid, sh) in &bar_shards_pre {
            let extra_vis = if *sid == BS_SHARD_AI {
                ai.visible != 0
            } else {
                true
            };
            if sh.visible != 0
                && extra_vis
                && sh.rect.w > 2.0
                && !fused_member_ids[*sid as usize]
            {
                backdrop_regions.push(BackdropRegion {
                    x: sh.rect.x,
                    y: sh.rect.y,
                    w: sh.rect.w,
                    h: sh.rect.h,
                    radius: sh.rect.radius,
                    opacity: (sh.opacity * eff_alpha).clamp(0.0, 1.0),
                });
            }
        }
        if fctx.show_controls_shard && shard_controls.rect.w > 2.0 {
            backdrop_regions.push(BackdropRegion {
                x: shard_controls.rect.x,
                y: shard_controls.rect.y,
                w: shard_controls.rect.w,
                h: shard_controls.rect.h,
                radius: shard_controls.rect.radius,
                opacity: (shard_controls.opacity * eff_alpha).clamp(0.0, 1.0),
            });
        }
        if fctx.edit_state.active == 0 {
            if shard_panel.visible != 0 && pill.open_t > 0.01 && shard_pill.rect.w > 2.0 {
                let sr = compute_home_suite_rect(
                    &bounds,
                    &pill,
                    fctx.bar_position,
                    fctx.cfg.pill_hub_expanded,
                    fctx.cfg.pill_show_calendar,
                );
                backdrop_regions.push(BackdropRegion {
                    x: sr.x,
                    y: sr.y,
                    w: sr.w,
                    h: sr.h,
                    radius: sr.radius,
                    opacity: (shard_panel.opacity * pill.open_t * eff_alpha).clamp(0.0, 1.0),
                });
            } else if fctx.controls_popover_open
                && fctx.controls_pop_t > 0.01
                && shard_controls.rect.w > 2.0
            {
                let cr = compute_controls_popover_rect(
                    &bounds,
                    &shard_controls.rect,
                    fctx.cfg.controls_second_slider != CONTROLS_SLIDER2_OFF,
                    fctx.controls_audio_list_open,
                    fctx.audio.devices.len(),
                    fctx.bar_position,
                    fctx.controls_pop_t,
                );
                backdrop_regions.push(BackdropRegion {
                    x: cr.x,
                    y: cr.y,
                    w: cr.w,
                    h: cr.h,
                    radius: cr.radius,
                    opacity: (eff_alpha * fctx.controls_pop_t).clamp(0.0, 1.0),
                });
            } else if fctx.tray_popover_open && shard_tray.visible != 0 && shard_tray.rect.w > 2.0 {
                let vis_cnt = if fctx.tray_customize_mode {
                    fctx.tray_entries.len()
                } else {
                    fctx.tray_entries
                        .iter()
                        .filter(|e| e.placement == TrayPlacement::Overflow)
                        .count()
                };
                let tr = compute_tray_popover_rect(
                    &bounds,
                    &shard_tray.rect,
                    vis_cnt,
                    fctx.tray_customize_mode,
                    fctx.bar_position,
                    fctx.tray_pop_t,
                );
                backdrop_regions.push(BackdropRegion {
                    x: tr.x,
                    y: tr.y,
                    w: tr.w,
                    h: tr.h,
                    radius: tr.radius,
                    opacity: (eff_alpha * fctx.tray_pop_t).clamp(0.0, 1.0),
                });
            } else if fctx.perf_popover_open
                && fctx.perf_pop_t > 0.01
                && shard_telem.visible != 0
                && shard_telem.rect.w > 2.0
            {
                let pr = compute_perf_popover_rect(
                    &bounds,
                    &shard_telem.rect,
                    fctx.bar_position,
                    fctx.perf_pop_t,
                );
                backdrop_regions.push(BackdropRegion {
                    x: pr.x,
                    y: pr.y,
                    w: pr.w,
                    h: pr.h,
                    radius: pr.radius,
                    opacity: (eff_alpha * fctx.perf_pop_t).clamp(0.0, 1.0),
                });
            } else if fctx.ai_popover_open
                && fctx.ai_pop_t > 0.01
                && shard_ai.visible != 0
                && shard_ai.rect.w > 2.0
            {
                let pr = compute_ai_popover_rect(
                    &bounds,
                    &shard_ai.rect,
                    fctx.bar_position,
                    fctx.ai_pop_t,
                );
                backdrop_regions.push(BackdropRegion {
                    x: pr.x,
                    y: pr.y,
                    w: pr.w,
                    h: pr.h,
                    radius: pr.radius,
                    opacity: (eff_alpha * fctx.ai_pop_t).clamp(0.0, 1.0),
                });
            } else if fctx.pill_event.active != 0
                && fctx.pill_event.expand_progress > 0.02
                && shard_pill.rect.w > 2.0
                && fctx.active_alert.is_some()
            {
                let br = compute_alert_banner_rect(
                    &bounds,
                    &shard_pill.rect,
                    fctx.pill_event.expand_progress,
                    alert_thumb_bmp.is_some(),
                    fctx.bar_position,
                );
                backdrop_regions.push(BackdropRegion {
                    x: br.x,
                    y: br.y,
                    w: br.w,
                    h: br.h,
                    radius: br.radius,
                    opacity: (fctx.pill_event.expand_progress * eff_alpha).clamp(0.0, 1.0),
                });
            }
        } else {
            let tr = compute_edit_toolbar_rect(&bounds, fctx.bar_position);
            backdrop_regions.push(BackdropRegion {
                x: tr.x,
                y: tr.y,
                w: tr.w,
                h: tr.h,
                radius: tr.radius,
                opacity: 1.0,
            });
        }
    }
    surface.set_backdrop_regions(&backdrop_regions);

    // Adjust glass fill alpha gracefully when real 26px Gaussian frosted backdrop blur is behind us
    let mut palette = palette;
    if live_blur {
        let is_light = palette.glass_fill.r > 0.5 && palette.glass_fill.g > 0.5;
        let glass_mul = if is_light { 0.72 } else { 0.58 };
        let panel_mul = if is_light { 0.74 } else { 0.56 };
        palette.glass_fill.a = (palette.glass_fill.a * glass_mul).clamp(0.32, 0.72);
        palette.panel_fill.a = (palette.panel_fill.a * panel_mul).clamp(0.36, 0.72);
        for sh in [
            &mut shard_search,
            &mut shard_apps,
            &mut shard_pill,
            &mut shard_telem,
            &mut shard_tray,
            &mut shard_ai,
            &mut shard_controls,
        ] {
            sh.fill.a = (sh.fill.a * glass_mul).clamp(0.32, 0.68);
        }
    }

    let bar_shards: [(u32, &BsShardRender); 6] = [
        (BS_SHARD_SEARCH, &shard_search),
        (BS_SHARD_APPS, &shard_apps),
        (BS_SHARD_PILL, &shard_pill),
        (BS_SHARD_TELEMETRY, &shard_telem),
        (BS_SHARD_TRAY, &shard_tray),
        (BS_SHARD_AI, &shard_ai),
    ];

    unsafe {
        let ctx = &surface.d2d_ctx;
        ctx.BeginDraw();
        ctx.Clear(Some(&D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        }));

        if fctx.onboarding_empty_beacon {
            // Subtle breathing arrival silhouette on Stage 1 / pre-forge Stage 2!
            let bw = 250.0f32.min((bounds.surface_width - 24.0).max(160.0));
            let bh = (50.0 * fctx.cfg.bar_scale).clamp(38.0, 66.0);
            let bx = (bounds.surface_width - bw) * 0.5;
            let by = match fctx.bar_position {
                BarPosition::Top => fctx.cfg.edge_margin,
                _ => (bounds.surface_height - fctx.cfg.edge_margin - bh).max(8.0),
            };
            let pulse = 0.55 + 0.45 * (fctx.time_secs * 2.6).sin();
            let br = BsRect {
                x: bx,
                y: by,
                w: bw,
                h: bh,
                radius: bh * 0.5,
            };
            hit_map.shard_rects.clear();
            hit_map.shard_rects.push((BS_SHARD_PILL, br));
            surface
                .solid_brush
                .SetColor(&to_d2d(palette.accent_glow, 0.16 * pulse));
            ctx.FillRoundedRectangle(
                &to_rounded(BsRect {
                    x: br.x - 4.0,
                    y: br.y - 4.0,
                    w: br.w + 8.0,
                    h: br.h + 8.0,
                    radius: br.radius + 4.0,
                }),
                &surface.solid_brush,
            );
            surface
                .solid_brush
                .SetColor(&to_d2d(palette.glass_fill, 0.52));
            ctx.FillRoundedRectangle(&to_rounded(br), &surface.solid_brush);
            surface
                .solid_brush
                .SetColor(&to_d2d(palette.accent, 0.45 + 0.40 * pulse));
            ctx.DrawRoundedRectangle(&to_rounded(br), &surface.solid_brush, 1.4, None);
            let lbl_br = ctx.CreateSolidColorBrush(
                &to_d2d(palette.text_primary, 0.72 + 0.20 * pulse),
                None,
            )?;
            draw_text(
                ctx,
                &gfx.fonts.button_lbl,
                "✦  Ready for your first shard",
                to_rect(br),
                &lbl_br,
            );
        } else if global_alpha > 0.005 || fctx.edit_state.active != 0 {
            let eff_alpha = if fctx.edit_state.active != 0 {
                global_alpha.max(0.95)
            } else {
                global_alpha
            };

            // 1. Floating Popovers (Expanded Command Hub / Sound Suite, Controls Flyout, Tray, Perf, AI, OR Living Pill Banner)
            if fctx.edit_state.active == 0 {
                if shard_panel.visible != 0 && pill.open_t > 0.01 && shard_pill.rect.w > 2.0 {
                    let suite_rect = compute_home_suite_rect(
                        &bounds,
                        &pill,
                        fctx.bar_position,
                        fctx.cfg.pill_hub_expanded,
                        fctx.cfg.pill_show_calendar,
                    );
                    let mut full_pill = pill;
                    full_pill.open_t = 1.0;
                    hit_map.popover_region_rect = Some(compute_home_suite_rect(
                        &bounds,
                        &full_pill,
                        fctx.bar_position,
                        fctx.cfg.pill_hub_expanded,
                        fctx.cfg.pill_show_calendar,
                    ));
                    let panel_alpha = (shard_panel.opacity * pill.open_t * eff_alpha).clamp(0.0, 1.0);
                    hit_map.home_panel_rect = Some(suite_rect);
                    if fctx.cfg.pill_hub_expanded {
                        ctx.PushAxisAlignedClip(
                            &to_rect(suite_rect),
                            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        );
                        let res = draw_expanded_command_hub(
                            ctx,
                            &surface.solid_brush,
                            &gfx.fonts,
                            &palette,
                            &suite_rect,
                            &pill,
                            fctx,
                            media_art_bmp.as_ref(),
                            panel_alpha,
                            glow_strength,
                            &mut hit_map,
                        );
                        ctx.PopAxisAlignedClip();
                        res?;
                    } else {
                        draw_gamer_sound_suite_panel(
                            ctx,
                            &surface.solid_brush,
                            &gfx.fonts,
                            &palette,
                            &suite_rect,
                            &pill,
                            &telem,
                            fctx,
                            panel_alpha,
                            glow_strength,
                            &mut hit_map,
                        )?;
                    }
                } else if fctx.controls_popover_open
                    && fctx.controls_pop_t > 0.01
                    && shard_controls.rect.w > 2.0
                {
                    let pop_rect = compute_controls_popover_rect(
                        &bounds,
                        &shard_controls.rect,
                        fctx.cfg.controls_second_slider != CONTROLS_SLIDER2_OFF,
                        fctx.controls_audio_list_open,
                        fctx.audio.devices.len(),
                        fctx.bar_position,
                        fctx.controls_pop_t,
                    );
                    hit_map.popover_region_rect = Some(compute_controls_popover_rect(
                        &bounds,
                        &shard_controls.rect,
                        fctx.cfg.controls_second_slider != CONTROLS_SLIDER2_OFF,
                        fctx.controls_audio_list_open,
                        fctx.audio.devices.len(),
                        fctx.bar_position,
                        1.0,
                    ));
                    let pop_alpha = (eff_alpha * fctx.controls_pop_t).clamp(0.0, 1.0);
                    hit_map.controls_popover_rect = Some(pop_rect);
                    ctx.PushAxisAlignedClip(&to_rect(pop_rect), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    let res = draw_controls_flyout(
                        ctx,
                        &surface.solid_brush,
                        &gfx.fonts,
                        &palette,
                        &pop_rect,
                        fctx,
                        pop_alpha,
                        glow_strength,
                        &mut hit_map,
                    );
                    ctx.PopAxisAlignedClip();
                    res?;
                } else if fctx.tray_popover_open
                    && fctx.tray_pop_t > 0.01
                    && shard_tray.visible != 0
                    && shard_tray.rect.w > 2.0
                {
                    let vis_cnt = if fctx.tray_customize_mode {
                        fctx.tray_entries.len()
                    } else {
                        fctx.tray_entries
                            .iter()
                            .filter(|e| e.placement == TrayPlacement::Overflow)
                            .count()
                    };
                    let pop_rect = compute_tray_popover_rect(
                        &bounds,
                        &shard_tray.rect,
                        vis_cnt,
                        fctx.tray_customize_mode,
                        fctx.bar_position,
                        fctx.tray_pop_t,
                    );
                    hit_map.popover_region_rect = Some(compute_tray_popover_rect(
                        &bounds,
                        &shard_tray.rect,
                        vis_cnt,
                        fctx.tray_customize_mode,
                        fctx.bar_position,
                        1.0,
                    ));
                    let pop_alpha = (eff_alpha * fctx.tray_pop_t).clamp(0.0, 1.0);
                    hit_map.tray_popover_rect = Some(pop_rect);
                    ctx.PushAxisAlignedClip(&to_rect(pop_rect), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    let res = draw_tray_overflow_popover(
                        ctx,
                        &surface.solid_brush,
                        &gfx.fonts,
                        &palette,
                        &pop_rect,
                        fctx.tray_entries,
                        &tray_icons,
                        fctx.tray_customize_mode,
                        fctx.tray_customize_scroll,
                        fctx.cfg.button_style,
                        fctx.hover_dip,
                        pop_alpha,
                        glow_strength,
                        &mut hit_map,
                    );
                    ctx.PopAxisAlignedClip();
                    res?;
                } else if fctx.perf_popover_open
                    && fctx.perf_pop_t > 0.01
                    && shard_telem.visible != 0
                    && shard_telem.rect.w > 2.0
                {
                    let pop_rect = compute_perf_popover_rect(
                        &bounds,
                        &shard_telem.rect,
                        fctx.bar_position,
                        fctx.perf_pop_t,
                    );
                    hit_map.popover_region_rect = Some(compute_perf_popover_rect(
                        &bounds,
                        &shard_telem.rect,
                        fctx.bar_position,
                        1.0,
                    ));
                    let pop_alpha = (eff_alpha * fctx.perf_pop_t).clamp(0.0, 1.0);
                    hit_map.perf_popover_rect = Some(pop_rect);
                    ctx.PushAxisAlignedClip(&to_rect(pop_rect), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    let res = draw_perf_popover(
                        ctx,
                        &surface.solid_brush,
                        &gfx.d2d_factory,
                        &gfx.fonts,
                        &palette,
                        &pop_rect,
                        &telem,
                        fctx,
                        pop_alpha,
                        glow_strength,
                        &mut hit_map,
                    );
                    ctx.PopAxisAlignedClip();
                    res?;
                } else if fctx.ai_popover_open
                    && fctx.ai_pop_t > 0.01
                    && shard_ai.visible != 0
                    && shard_ai.rect.w > 2.0
                {
                    let pop_rect = compute_ai_popover_rect(
                        &bounds,
                        &shard_ai.rect,
                        fctx.bar_position,
                        fctx.ai_pop_t,
                    );
                    hit_map.popover_region_rect = Some(compute_ai_popover_rect(
                        &bounds,
                        &shard_ai.rect,
                        fctx.bar_position,
                        1.0,
                    ));
                    let pop_alpha = (eff_alpha * fctx.ai_pop_t).clamp(0.0, 1.0);
                    hit_map.ai_popover_rect = Some(pop_rect);
                    ctx.PushAxisAlignedClip(&to_rect(pop_rect), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    let res = draw_ai_limits_popover(
                        ctx,
                        &surface.solid_brush,
                        &gfx.d2d_factory,
                        &gfx.fonts,
                        &palette,
                        &pop_rect,
                        &ai,
                        fctx.ai_data,
                        fctx.cfg,
                        fctx.hover_dip,
                        pop_alpha,
                        glow_strength,
                        &mut hit_map,
                    );
                    ctx.PopAxisAlignedClip();
                    res?;
                } else if fctx.pill_event.active != 0
                    && fctx.pill_event.expand_progress > 0.02
                    && shard_pill.rect.w > 2.0
                {
                    if let Some(alert) = fctx.active_alert {
                        let has_thumb = alert_thumb_bmp.is_some();
                        let banner_rect = compute_alert_banner_rect(
                            &bounds,
                            &shard_pill.rect,
                            fctx.pill_event.expand_progress,
                            has_thumb,
                            fctx.bar_position,
                        );
                        hit_map.popover_region_rect = Some(compute_alert_banner_rect(
                            &bounds,
                            &shard_pill.rect,
                            1.0,
                            has_thumb,
                            fctx.bar_position,
                        ));
                        let banner_alpha =
                            (fctx.pill_event.expand_progress * eff_alpha).clamp(0.0, 1.0);
                        hit_map.alert_banner_rect = Some(banner_rect);
                        draw_pill_alert_banner(
                            ctx,
                            &surface.solid_brush,
                            &gfx.fonts,
                            &palette,
                            &banner_rect,
                            &fctx.pill_event,
                            alert,
                            fctx.alert_copied_flash,
                            alert_thumb_bmp.as_ref(),
                            fctx.hover_dip,
                            banner_alpha,
                            glow_strength,
                            &mut hit_map,
                        )?;
                    }
                }
            }

            // 2. Unified Fused Glass Capsules
            for (capsule_rect, member_rects) in &fused_capsules {
                let cap_shard = BsShardRender {
                    rect: *capsule_rect,
                    fill: palette.glass_fill,
                    border: palette.glass_border,
                    opacity: eff_alpha,
                    elevation: 0.65,
                    hover_t: 0.0,
                    visible: 1,
                    hovered: 0,
                    active: 0,
                    _pad0: 0,
                };
                draw_glass_shard(ctx, &surface.solid_brush, &palette, &cap_shard, eff_alpha, false, glow_strength)?;
                surface.solid_brush.SetColor(&to_d2d(palette.glass_border, eff_alpha * 0.55));
                for pair in member_rects.windows(2) {
                    let sx = (pair[0].x + pair[0].w + pair[1].x) * 0.5;
                    ctx.DrawLine(
                        D2D_POINT_2F {
                            x: sx,
                            y: capsule_rect.y + 10.0,
                        },
                        D2D_POINT_2F {
                            x: sx,
                            y: capsule_rect.y + capsule_rect.h - 10.0,
                        },
                        &surface.solid_brush,
                        1.0,
                        None,
                    );
                }
            }

            // 3. Search Anything Trigger Shard (stationary hover glow + vertical spring lift)
            if shard_search.visible != 0 && shard_search.rect.w > 2.0 {
                let alpha = (shard_search.opacity * eff_alpha).clamp(0.0, 1.0);
                if !fused_member_ids[BS_SHARD_SEARCH as usize] {
                    let accent_rim = shard_search.hovered != 0 || shard_search.active != 0;
                    let hov_glow = (glow_strength + shard_search.hover_t * 0.35).min(1.0);
                    draw_glass_shard(ctx, &surface.solid_brush, &palette, &shard_search, alpha, accent_rim, hov_glow)?;
                }
                draw_search_shard_contents(ctx, &gfx.fonts, &palette, &shard_search, alpha)?;
            }

            // 4. App Dock Shard
            if shard_apps.visible != 0 && shard_apps.rect.w > 2.0 {
                let alpha = (shard_apps.opacity * eff_alpha).clamp(0.0, 1.0);
                if !fused_member_ids[BS_SHARD_APPS as usize] {
                    let hov_glow = (glow_strength + shard_apps.hover_t * 0.25).min(1.0);
                    draw_glass_shard(ctx, &surface.solid_brush, &palette, &shard_apps, alpha, false, hov_glow)?;
                }
                draw_app_dock_contents(
                    ctx,
                    &gfx.fonts,
                    &palette,
                    &app_renders,
                    &app_icons,
                    alpha,
                )?;
            }

            // 5. Central Dynamic Pill Shard
            if shard_pill.visible != 0 && shard_pill.rect.w > 2.0 {
                let alpha = (shard_pill.opacity * eff_alpha).clamp(0.0, 1.0);
                if !fused_member_ids[BS_SHARD_PILL as usize] {
                    let reactive_boost = if fctx.audio_render.reactive_active != 0 {
                        fctx.audio_render.rim_glow.clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let is_open_accent = pill.is_open != 0
                        || pill.is_playing != 0
                        || fctx.audio_render.reactive_active != 0
                        || fctx.pill_event.active != 0
                        || shard_pill.hovered != 0;
                    draw_glass_shard(
                        ctx,
                        &surface.solid_brush,
                        &palette,
                        &shard_pill,
                        alpha,
                        is_open_accent,
                        (glow_strength + reactive_boost * 0.55 + shard_pill.hover_t * 0.25).min(1.0),
                    )?;
                }
                if is_vertical {
                    draw_vertical_pill_contents(
                        ctx,
                        &gfx.fonts,
                        &palette,
                        &shard_pill.rect,
                        &pill,
                        fctx.cfg,
                        fctx.local_date,
                        fctx.time_secs,
                        alpha,
                    )?;
                } else {
                    hit_map.pill_mic_rect = draw_pill_contents(
                        ctx,
                        &gfx.fonts,
                        &palette,
                        &shard_pill.rect,
                        &pill,
                        fctx.media,
                        fctx.audio,
                        &fctx.audio_render,
                        fctx.cfg,
                        fctx.local_date,
                        fctx.time_secs,
                        alpha,
                    )?;
                }
            }

            // 6. Rig Telemetry Shard
            if shard_telem.visible != 0 && shard_telem.rect.w > 2.0 {
                let alpha = (shard_telem.opacity * eff_alpha).clamp(0.0, 1.0);
                if !fused_member_ids[BS_SHARD_TELEMETRY as usize] {
                    let thermal_pulse = if fctx.cfg.thermal_pulse_glow {
                        fctx.net_render.thermal_pulse.clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let alert_glow = telem.alert_level >= BS_ALERT_HOT
                        || fctx.perf_popover_open
                        || thermal_pulse > 0.05
                        || shard_telem.hovered != 0;
                    draw_glass_shard(
                        ctx,
                        &surface.solid_brush,
                        &palette,
                        &shard_telem,
                        alpha,
                        alert_glow,
                        (glow_strength + thermal_pulse * 0.6 + shard_telem.hover_t * 0.25).min(1.0),
                    )?;
                    if thermal_pulse > 0.03 {
                        draw_thermal_breathing_rim(
                            ctx,
                            &shard_telem.rect,
                            telem.temp_color,
                            thermal_pulse * alpha,
                        )?;
                    }
                }
                if is_vertical {
                    draw_vertical_telemetry_contents(
                        ctx,
                        &gfx.fonts,
                        &palette,
                        &shard_telem.rect,
                        &telem,
                        &fctx.net_render,
                        fctx.cfg,
                        alpha,
                        &mut hit_map,
                    )?;
                } else {
                    draw_telemetry_contents(
                        ctx,
                        &gfx.fonts,
                        &palette,
                        &shard_telem.rect,
                        &telem,
                        &fctx.net_render,
                        fctx.cfg,
                        alpha,
                        &mut hit_map,
                    )?;
                }
            }

            // 6b. Dedicated System Tray Shard (Pinned Icons + Overflow Chevron)
            if shard_tray.visible != 0 && shard_tray.rect.w > 2.0 {
                let alpha = (shard_tray.opacity * eff_alpha).clamp(0.0, 1.0);
                if !fused_member_ids[BS_SHARD_TRAY as usize] {
                    let tray_glow = fctx.tray_popover_open || shard_tray.hovered != 0;
                    draw_glass_shard(
                        ctx,
                        &surface.solid_brush,
                        &palette,
                        &shard_tray,
                        alpha,
                        tray_glow,
                        (glow_strength + shard_tray.hover_t * 0.28).min(1.0),
                    )?;
                }
                if is_vertical {
                    draw_vertical_tray_shard_contents(
                        ctx,
                        &gfx.d2d_factory,
                        &gfx.fonts,
                        &palette,
                        &shard_tray.rect,
                        fctx.tray_entries,
                        &tray_icons,
                        fctx.tray_popover_open,
                        fctx.bar_position,
                        fctx.cfg.tray_icon_style,
                        fctx.cfg.button_style,
                        fctx.hover_dip,
                        alpha,
                        &mut hit_map,
                    )?;
                } else {
                    draw_tray_shard_contents(
                        ctx,
                        &gfx.d2d_factory,
                        &gfx.fonts,
                        &palette,
                        &shard_tray.rect,
                        fctx.tray_entries,
                        &tray_icons,
                        fctx.tray_popover_open,
                        fctx.cfg.tray_icon_style,
                        fctx.cfg.button_style,
                        fctx.hover_dip,
                        alpha,
                        &mut hit_map,
                    )?;
                }
            }

            // 7. Optional AI Limits Shard
            if shard_ai.visible != 0 && ai.visible != 0 && shard_ai.rect.w > 2.0 {
                let alpha = (shard_ai.opacity * eff_alpha).clamp(0.0, 1.0);
                if !fused_member_ids[BS_SHARD_AI as usize] {
                    let alert_glow = ai.alert_level >= BS_ALERT_HOT
                        || fctx.ai_popover_open
                        || shard_ai.hovered != 0;
                    draw_glass_shard(
                        ctx,
                        &surface.solid_brush,
                        &palette,
                        &shard_ai,
                        alpha,
                        alert_glow,
                        (glow_strength + shard_ai.hover_t * 0.30).min(1.0),
                    )?;
                }
                draw_ai_contents(
                    ctx,
                    &gfx.d2d_factory,
                    &gfx.fonts,
                    &palette,
                    &shard_ai.rect,
                    &ai,
                    fctx.ai_data,
                    alpha,
                )?;
            }

            // 7b. Dedicated Quick Settings Controls Shard (Wi-Fi/Eth + Volume + Quick Controls)
            if fctx.show_controls_shard && shard_controls.rect.w > 2.0 {
                let alpha = (shard_controls.opacity * eff_alpha).clamp(0.0, 1.0);
                let ctrl_glow = fctx.controls_popover_open || shard_controls.hovered != 0;
                draw_glass_shard(
                    ctx,
                    &surface.solid_brush,
                    &palette,
                    &shard_controls,
                    alpha,
                    ctrl_glow,
                    (glow_strength + shard_controls.hover_t * 0.30).min(1.0),
                )?;
                draw_controls_shard_contents(
                    ctx,
                    &surface.solid_brush,
                    &palette,
                    &shard_controls.rect,
                    fctx.quick_settings,
                    fctx.audio.master_muted,
                    fctx.controls_popover_open,
                    is_vertical,
                    alpha,
                )?;
            }

            // 7c. Onboarding Shard-Forge Accent Halo & Finale Celebration Light-Wave Sweep!
            if let Some((hl_sid, pulse_t)) = fctx.onboarding_highlight {
                let p = pulse_t.clamp(0.0, 1.0);
                if p > 0.01 {
                    if let Some((_, hr)) = hit_map.shard_rects.iter().find(|(s, _)| *s == hl_sid) {
                        let expand = (1.0 - p) * 14.0;
                        let halo_r = BsRect {
                            x: hr.x - expand,
                            y: hr.y - expand,
                            w: hr.w + expand * 2.0,
                            h: hr.h + expand * 2.0,
                            radius: hr.radius + expand * 0.6,
                        };
                        surface
                            .solid_brush
                            .SetColor(&to_d2d(palette.accent_glow, p * 0.34));
                        ctx.FillRoundedRectangle(&to_rounded(halo_r), &surface.solid_brush);
                        surface
                            .solid_brush
                            .SetColor(&to_d2d(palette.accent, p * 0.95));
                        ctx.DrawRoundedRectangle(&to_rounded(*hr), &surface.solid_brush, 2.2, None);
                    }
                }
            }
            if fctx.onboarding_sweep_t > 0.005 && fctx.onboarding_sweep_t < 0.995 {
                let mut min_x = f32::MAX;
                let mut max_x = f32::MIN;
                for (_, r) in &hit_map.shard_rects {
                    min_x = min_x.min(r.x);
                    max_x = max_x.max(r.x + r.w);
                }
                if max_x > min_x + 10.0 {
                    let wave_x = min_x + (max_x - min_x) * fctx.onboarding_sweep_t;
                    for (_, r) in &hit_map.shard_rects {
                        let cx = r.x + r.w * 0.5;
                        let dist = ((cx - wave_x).abs() / 160.0).clamp(0.0, 1.0);
                        let glow = (1.0 - dist).powi(2);
                        if glow > 0.04 {
                            surface
                                .solid_brush
                                .SetColor(&to_d2d(palette.accent_glow, glow * 0.36));
                            ctx.FillRoundedRectangle(&to_rounded(*r), &surface.solid_brush);
                            surface
                                .solid_brush
                                .SetColor(&to_d2d(palette.accent, glow * 0.95));
                            ctx.DrawRoundedRectangle(
                                &to_rounded(*r),
                                &surface.solid_brush,
                                2.0,
                                None,
                            );
                        }
                    }
                }
            }

            // 8. Interactive Edit Mode Overlay
            if fctx.edit_state.active != 0 {
                draw_edit_mode_overlay(
                    ctx,
                    &surface.solid_brush,
                    &gfx.d2d_factory,
                    &gfx.fonts,
                    &palette,
                    &bounds,
                    &bar_shards,
                    &fctx.edit_state,
                    fctx.edit_guides,
                    fctx.cfg.position,
                    fctx.hover_dip,
                    &mut hit_map,
                )?;
            }
        }

        ctx.EndDraw(None, None)?;
    }

    surface.present()?;
    Ok(hit_map)
}

unsafe fn draw_thermal_breathing_rim(
    ctx: &ID2D1DeviceContext,
    rect: &BsRect,
    temp_color: BsColor,
    intensity: f32,
) -> windows::core::Result<()> {
    let glow = D2D1_COLOR_F {
        r: temp_color.r.clamp(0.0, 1.0),
        g: temp_color.g.clamp(0.0, 1.0),
        b: temp_color.b.clamp(0.0, 1.0),
        a: (intensity * 0.45).clamp(0.0, 0.55),
    };
    let outer = BsRect {
        x: rect.x - 1.5,
        y: rect.y - 1.5,
        w: rect.w + 3.0,
        h: rect.h + 3.0,
        radius: rect.radius + 1.5,
    };
    let brush = ctx.CreateSolidColorBrush(&glow, None)?;
    ctx.DrawRoundedRectangle(&to_rounded(outer), &brush, 2.5, None);
    Ok(())
}

pub unsafe fn draw_glass_shard(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    palette: &BsPalette,
    shard: &BsShardRender,
    alpha: f32,
    accent_rim: bool,
    glow_strength: f32,
) -> windows::core::Result<()> {
    let r = shard.rect;
    // Softly deepen drop shadow on hover for stationary tactile lift
    let elev = (shard.elevation + shard.hover_t * 0.30).clamp(0.2, 1.65);

    for (spread, y_off, strength) in [
        (5.0 * elev, 4.0 * elev, 0.14),
        (2.8 * elev, 2.2 * elev, 0.22),
        (1.0 * elev, 1.0 * elev, 0.28),
    ] {
        let shadow_rect = BsRect {
            x: r.x - spread,
            y: r.y - spread * 0.4 + y_off,
            w: r.w + spread * 2.0,
            h: r.h + spread * 1.4,
            radius: r.radius + spread * 0.6,
        };
        solid_brush.SetColor(&to_d2d(palette.shadow, alpha * strength));
        ctx.FillRoundedRectangle(&to_rounded(shadow_rect), solid_brush);
    }

    let sheen = 0.04 + 0.06 * glow_strength + 0.03 * shard.hover_t;
    let top_fill = BsColor {
        r: (shard.fill.r + sheen).min(1.0),
        g: (shard.fill.g + sheen).min(1.0),
        b: (shard.fill.b + sheen * 1.1).min(1.0),
        a: (shard.fill.a * 1.04).min(0.98),
    };
    let bot_fill = BsColor {
        r: (shard.fill.r * 0.90).max(0.0),
        g: (shard.fill.g * 0.90).max(0.0),
        b: (shard.fill.b * 0.92).max(0.0),
        a: shard.fill.a,
    };

    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: to_d2d(top_fill, alpha),
        },
        D2D1_GRADIENT_STOP {
            position: 0.45,
            color: to_d2d(shard.fill, alpha),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: to_d2d(bot_fill, alpha),
        },
    ];
    let stop_col = ID2D1RenderTarget::CreateGradientStopCollection(
        ctx,
        &stops,
        D2D1_GAMMA_2_2,
        D2D1_EXTEND_MODE_CLAMP,
    )?;
    let grad_props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: D2D_POINT_2F { x: r.x, y: r.y },
        endPoint: D2D_POINT_2F {
            x: r.x,
            y: r.y + r.h,
        },
    };
    let fill_brush = ctx.CreateLinearGradientBrush(&grad_props, None, &stop_col)?;
    ctx.FillRoundedRectangle(&to_rounded(r), &fill_brush);

    let inset_x = (r.radius * 0.65).min(r.w * 0.25);
    let spec_a = (0.12 + 0.24 * glow_strength + 0.10 * shard.hover_t) * alpha;
    solid_brush.SetColor(&D2D1_COLOR_F {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: spec_a.clamp(0.0, 0.72),
    });
    ctx.DrawLine(
        D2D_POINT_2F {
            x: r.x + inset_x,
            y: r.y + 1.0,
        },
        D2D_POINT_2F {
            x: r.x + r.w - inset_x,
            y: r.y + 1.0,
        },
        solid_brush,
        1.0,
        None,
    );

    let border_col = if accent_rim {
        let mix = (0.40 + 0.45 * glow_strength).clamp(0.25, 0.85);
        BsColor {
            r: shard.border.r * (1.0 - mix) + palette.accent.r * mix,
            g: shard.border.g * (1.0 - mix) + palette.accent.g * mix,
            b: shard.border.b * (1.0 - mix) + palette.accent.b * mix,
            a: (shard.border.a.max(0.45 + 0.35 * glow_strength)).min(0.95),
        }
    } else {
        BsColor {
            r: shard.border.r,
            g: shard.border.g,
            b: shard.border.b,
            a: (shard.border.a * (0.65 + 0.75 * glow_strength)).clamp(0.10, 0.85),
        }
    };
    solid_brush.SetColor(&to_d2d(border_col, alpha));
    let border_rect = BsRect {
        x: r.x + 0.5,
        y: r.y + 0.5,
        w: (r.w - 1.0).max(0.0),
        h: (r.h - 1.0).max(0.0),
        radius: (r.radius - 0.5).max(0.0),
    };
    ctx.DrawRoundedRectangle(&to_rounded(border_rect), solid_brush, 1.0, None);

    Ok(())
}

unsafe fn draw_search_shard_contents(
    ctx: &ID2D1DeviceContext,
    fonts: &TextFormats,
    palette: &BsPalette,
    shard: &BsShardRender,
    alpha: f32,
) -> windows::core::Result<()> {
    let r = shard.rect;
    let is_hot = shard.hovered != 0 || shard.active != 0;
    let icon_col = if is_hot {
        palette.accent
    } else {
        palette.text_primary
    };
    let icon_brush = ctx.CreateSolidColorBrush(&to_d2d(icon_col, alpha), None)?;
    let compact = r.w < 78.0;

    let cx = if compact {
        r.x + r.w * 0.5 - 1.5
    } else {
        r.x + 19.0
    };
    let cy = r.y + r.h * 0.5 - 1.5;
    let lens_r = (r.h * 0.145).clamp(5.5, 8.0);

    if shard.hover_t > 0.05 || shard.active != 0 {
        let halo_a = (shard.hover_t.max(if shard.active != 0 { 0.8 } else { 0.0 }) * 0.25) * alpha;
        let halo = ctx.CreateSolidColorBrush(&to_d2d(palette.accent_glow, halo_a), None)?;
        ctx.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: lens_r + 5.0,
                radiusY: lens_r + 5.0,
            },
            &halo,
        );
    }

    ctx.DrawEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: lens_r,
            radiusY: lens_r,
        },
        &icon_brush,
        1.8,
        None,
    );
    let diag = lens_r * 0.72;
    ctx.DrawLine(
        D2D_POINT_2F {
            x: cx + diag,
            y: cy + diag,
        },
        D2D_POINT_2F {
            x: cx + diag + 4.5,
            y: cy + diag + 4.5,
        },
        &icon_brush,
        2.0,
        None,
    );

    if !compact {
        let text_brush = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;
        let lbl_rect = D2D_RECT_F {
            left: cx + lens_r + 10.0,
            top: r.y,
            right: r.x + r.w - 10.0,
            bottom: r.y + r.h,
        };
        draw_text(ctx, &fonts.pill_sub, "Search", lbl_rect, &text_brush);
    }

    Ok(())
}

unsafe fn draw_app_dock_contents(
    ctx: &ID2D1DeviceContext,
    fonts: &TextFormats,
    palette: &BsPalette,
    items: &[(BsAppItemRender, Option<&AppEntry>)],
    icons: &[Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>],
    alpha: f32,
) -> windows::core::Result<()> {
    for ((item, entry), icon_opt) in items.iter().zip(icons.iter()) {
        let base = item.rect;
        let cx = base.x + base.w * 0.5;
        let cy = base.y + base.h * 0.5 + item.offset_y;
        let scale = item.scale.clamp(0.80, 1.24);

        let tile_size = (base.w.min(base.h) * 0.88) * scale;
        let tile_rect = BsRect {
            x: cx - tile_size * 0.5,
            y: cy - tile_size * 0.5,
            w: tile_size,
            h: tile_size,
            radius: 10.0 * scale,
        };

        if item.hover_t > 0.02 || item.is_focused != 0 {
            let bg_a = (item.hover_t * 0.24 + if item.is_focused != 0 { 0.14 } else { 0.0 })
                .min(0.36);
            let tile_col = if item.is_focused != 0 {
                BsColor {
                    r: palette.accent.r,
                    g: palette.accent.g,
                    b: palette.accent.b,
                    a: bg_a,
                }
            } else {
                BsColor {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: bg_a,
                }
            };
            let brush = ctx.CreateSolidColorBrush(&to_d2d(tile_col, alpha), None)?;
            ctx.FillRoundedRectangle(&to_rounded(tile_rect), &brush);

            if item.hover_t > 0.1 {
                let rim = ctx.CreateSolidColorBrush(
                    &to_d2d(palette.glass_border, alpha * item.hover_t * 0.55),
                    None,
                )?;
                ctx.DrawRoundedRectangle(&to_rounded(tile_rect), &rim, 0.9, None);
            }
        }

        let icon_size = (base.w.min(base.h) * 0.62) * scale;
        let dest = D2D_RECT_F {
            left: cx - icon_size * 0.5,
            top: cy - icon_size * 0.5,
            right: cx + icon_size * 0.5,
            bottom: cy + icon_size * 0.5,
        };

        if let Some(bmp) = icon_opt {
            ID2D1RenderTarget::DrawBitmap(
                ctx,
                bmp,
                Some(&dest),
                alpha,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        } else {
            let badge_brush = ctx.CreateSolidColorBrush(
                &to_d2d(
                    BsColor {
                        r: palette.accent.r * 0.8,
                        g: palette.accent.g * 0.8,
                        b: palette.accent.b * 0.8,
                        a: 0.72,
                    },
                    alpha,
                ),
                None,
            )?;
            let mono_r = BsRect {
                x: dest.left,
                y: dest.top,
                w: icon_size,
                h: icon_size,
                radius: 7.0,
            };
            ctx.FillRoundedRectangle(&to_rounded(mono_r), &badge_brush);

            let initial = entry
                .and_then(|e| e.short_name.chars().next())
                .unwrap_or('A')
                .to_ascii_uppercase()
                .to_string();
            let text_brush =
                ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
            draw_text(ctx, &fonts.badge_small, &initial, dest, &text_brush);
        }

        if item.indicator_width > 0.5 && (item.is_running != 0 || item.is_focused != 0) {
            let multi_win = entry.map(|e| e.windows.len() > 1).unwrap_or(false);
            let ind_w = item.indicator_width.clamp(3.0, base.w * 0.55);
            let ind_h = 3.0;
            let ind_y = base.y + base.h - 4.5;
            let ind_brush =
                ctx.CreateSolidColorBrush(&to_d2d(item.indicator_color, alpha), None)?;
            if multi_win {
                // Sleek double-pill indicator signaling multiple open windows (hover to pick!)
                let main_w = (ind_w * 0.72).max(5.0);
                let dot_w = 3.5;
                let total_w = main_w + 2.5 + dot_w;
                let sx = cx - total_w * 0.5;
                ctx.FillRoundedRectangle(
                    &to_rounded(BsRect {
                        x: sx,
                        y: ind_y,
                        w: main_w,
                        h: ind_h,
                        radius: 1.5,
                    }),
                    &ind_brush,
                );
                let dot_br =
                    ctx.CreateSolidColorBrush(&to_d2d(item.indicator_color, alpha * 0.72), None)?;
                ctx.FillRoundedRectangle(
                    &to_rounded(BsRect {
                        x: sx + main_w + 2.5,
                        y: ind_y,
                        w: dot_w,
                        h: ind_h,
                        radius: 1.5,
                    }),
                    &dot_br,
                );
            } else {
                let ind_rect = BsRect {
                    x: cx - ind_w * 0.5,
                    y: ind_y,
                    w: ind_w,
                    h: ind_h,
                    radius: 1.5,
                };
                ctx.FillRoundedRectangle(&to_rounded(ind_rect), &ind_brush);
            }
        }
    }
    Ok(())
}

fn format_clock(hour: u32, minute: u32, second: u32, cfg: &HostConfig) -> String {
    if cfg.clock_24h {
        if cfg.clock_show_seconds {
            format!("{hour:02}:{minute:02}:{second:02}")
        } else {
            format!("{hour:02}:{minute:02}")
        }
    } else {
        let (h12, ampm) = match hour {
            0 => (12, "AM"),
            1..=11 => (hour, "AM"),
            12 => (12, "PM"),
            _ => (hour - 12, "PM"),
        };
        if cfg.clock_show_seconds {
            format!("{h12}:{minute:02}:{second:02} {ampm}")
        } else {
            format!("{h12}:{minute:02} {ampm}")
        }
    }
}

fn format_short_date(local_date: (u16, u16, u16, u16)) -> String {
    let (_year, month, day, dow) = local_date;
    let dow_s = match dow {
        0 => "Sun",
        1 => "Mon",
        2 => "Tue",
        3 => "Wed",
        4 => "Thu",
        5 => "Fri",
        _ => "Sat",
    };
    let mon_s = match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    };
    format!("{dow_s} {day} {mon_s}")
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_pill_contents(
    ctx: &ID2D1DeviceContext,
    fonts: &TextFormats,
    palette: &BsPalette,
    rect: &BsRect,
    pill: &BsPillRender,
    media: &MediaState,
    audio: &AudioSnapshot,
    audio_render: &BsAudioRender,
    cfg: &HostConfig,
    local_date: (u16, u16, u16, u16),
    time_secs: f32,
    alpha: f32,
) -> windows::core::Result<Option<BsRect>> {
    let text_primary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let text_secondary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;
    let accent_brush = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha), None)?;

    let dot_x = rect.x + 15.0;
    let dot_y = rect.y + rect.h * 0.5;
    let glow_r = if pill.is_open != 0 || pill.is_playing != 0 || audio_render.reactive_active != 0 {
        5.5 + 1.4 * (time_secs * 3.8).sin().abs() + audio_render.rim_glow * 2.5
    } else {
        4.0
    };
    let glow_brush =
        ctx.CreateSolidColorBrush(&to_d2d(palette.accent_glow, alpha * 0.45), None)?;
    ctx.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: dot_x, y: dot_y },
            radiusX: glow_r,
            radiusY: glow_r,
        },
        &glow_brush,
    );
    ctx.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: dot_x, y: dot_y },
            radiusX: 3.2,
            radiusY: 3.2,
        },
        &accent_brush,
    );

    let clock_str = format_clock(pill.hour, pill.minute, pill.second, cfg);
    let base_clock_w: f32 = if cfg.clock_show_seconds {
        if cfg.clock_24h { 72.0 } else { 94.0 }
    } else if cfg.clock_24h {
        52.0
    } else {
        74.0
    };
    let clock_w = if cfg.clock_show_date {
        base_clock_w.max(66.0)
    } else {
        base_clock_w
    };

    let clock_left = rect.x + 24.0;
    let clock_right = (clock_left + clock_w).min(rect.x + rect.w - 14.0);
    if cfg.clock_show_date && rect.h >= 34.0 {
        let time_rect = D2D_RECT_F {
            left: clock_left,
            top: rect.y + 3.0,
            right: clock_right,
            bottom: rect.y + rect.h * 0.58,
        };
        draw_text(ctx, &fonts.clock, &clock_str, time_rect, &text_primary);

        let date_str = format_short_date(local_date);
        let date_rect = D2D_RECT_F {
            left: clock_left,
            top: rect.y + rect.h * 0.54,
            right: clock_right,
            bottom: rect.y + rect.h - 3.0,
        };
        draw_text(ctx, &fonts.badge_small, &date_str, date_rect, &text_secondary);
    } else {
        let clock_rect = D2D_RECT_F {
            left: clock_left,
            top: rect.y,
            right: clock_right,
            bottom: rect.y + rect.h,
        };
        draw_text(ctx, &fonts.clock, &clock_str, clock_rect, &text_primary);
    }

    let mut mic_rect_out = None;
    let right_limit = if audio.has_mic || audio.mic_muted {
        let badge_w = if audio.mic_muted { 44.0 } else { 22.0 };
        let badge_h = 20.0;
        let br = BsRect {
            x: rect.x + rect.w - badge_w - 10.0,
            y: rect.y + (rect.h - badge_h) * 0.5,
            w: badge_w,
            h: badge_h,
            radius: 10.0,
        };
        let bg_col = if audio.mic_muted {
            BsColor {
                r: 0.90,
                g: 0.14,
                b: 0.28,
                a: 0.85,
            }
        } else {
            BsColor {
                r: 0.10,
                g: 0.72,
                b: 0.45,
                a: 0.25,
            }
        };
        let bg_b = ctx.CreateSolidColorBrush(&to_d2d(bg_col, alpha), None)?;
        ctx.FillRoundedRectangle(&to_rounded(br), &bg_b);
        if audio.mic_muted {
            let white = ctx.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: alpha,
                },
                None,
            )?;
            draw_text(ctx, &fonts.badge_small, "MUTE", to_rect(br), &white);
        } else {
            let green = ctx.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.16,
                    g: 0.88,
                    b: 0.55,
                    a: alpha,
                },
                None,
            )?;
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: br.x + br.w * 0.5,
                        y: br.y + br.h * 0.5,
                    },
                    radiusX: 3.5,
                    radiusY: 3.5,
                },
                &green,
            );
        }
        mic_rect_out = Some(br);
        br.x - 6.0
    } else {
        rect.x + rect.w - 10.0
    };

    let div_x = clock_right + 5.0;
    if div_x + 30.0 < right_limit {
        let div_brush =
            ctx.CreateSolidColorBrush(&to_d2d(palette.glass_border, alpha * 0.75), None)?;
        ctx.DrawLine(
            D2D_POINT_2F {
                x: div_x,
                y: rect.y + 12.0,
            },
            D2D_POINT_2F {
                x: div_x,
                y: rect.y + rect.h - 12.0,
            },
            &div_brush,
            1.0,
            None,
        );

        let eq_x = div_x + 8.0;
        let eq_cy = rect.y + rect.h * 0.5;
        let show_reactive = audio_render.reactive_active != 0
            || audio_render.bars.iter().any(|&v| v > 0.01);
        let eq_end_x = if show_reactive {
            for i in 0..BS_AUDIO_BAR_COUNT {
                let h = 3.2 + 15.8 * audio_render.bars[i].clamp(0.0, 1.0);
                let bar = BsRect {
                    x: eq_x + (i as f32) * 3.8,
                    y: eq_cy - h * 0.5,
                    w: 2.3,
                    h,
                    radius: 1.15,
                };
                ctx.FillRoundedRectangle(&to_rounded(bar), &accent_brush);
            }
            eq_x + (BS_AUDIO_BAR_COUNT as f32) * 3.8 + 6.0
        } else if media.has_session {
            for i in 0..3 {
                let h = if media.is_playing {
                    4.0 + 7.0 * ((time_secs * 5.2 + (i as f32) * 1.4).sin() * 0.5 + 0.5)
                } else {
                    3.5 + (i as f32) * 1.2
                };
                let bar = BsRect {
                    x: eq_x + (i as f32) * 4.0,
                    y: eq_cy - h * 0.5,
                    w: 2.2,
                    h,
                    radius: 1.1,
                };
                let b = if media.is_playing {
                    &accent_brush
                } else {
                    &text_secondary
                };
                ctx.FillRoundedRectangle(&to_rounded(bar), b);
            }
            eq_x + 16.0
        } else {
            eq_x
        };

        let label = if media.has_session && !media.title.is_empty() {
            truncate_chars(&media.title, 18)
        } else if pill.is_open != 0 {
            "Sound Suite".to_string()
        } else {
            "BloodShard".to_string()
        };

        if eq_end_x + 24.0 < right_limit {
            let sub_rect = D2D_RECT_F {
                left: eq_end_x,
                top: rect.y,
                right: right_limit,
                bottom: rect.y + rect.h,
            };
            draw_text(ctx, &fonts.pill_sub, &label, sub_rect, &text_secondary);
        }
    }

    Ok(mic_rect_out)
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_telemetry_contents(
    ctx: &ID2D1DeviceContext,
    fonts: &TextFormats,
    palette: &BsPalette,
    rect: &BsRect,
    telem: &BsTelemetryRender,
    net: &BsNetworkRender,
    cfg: &HostConfig,
    alpha: f32,
    hit_map: &mut BarHitMap,
) -> windows::core::Result<()> {
    let text_primary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let text_secondary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;
    let track_brush = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: palette.text_primary.r,
            g: palette.text_primary.g,
            b: palette.text_primary.b,
            a: 0.14 * alpha,
        },
        None,
    )?;

    let mut cols: Vec<(&str, PerfTab, String, f32, BsColor)> = Vec::with_capacity(3);
    if cfg.show_cpu {
        cols.push((
            "CPU",
            PerfTab::Cpu,
            format!("{:.0}%", telem.cpu_pct.clamp(0.0, 100.0)),
            telem.cpu_pct / 100.0,
            telem.cpu_color,
        ));
    }
    if cfg.show_ram {
        cols.push((
            "RAM",
            PerfTab::Ram,
            format!("{:.0}%", telem.ram_pct.clamp(0.0, 100.0)),
            telem.ram_pct / 100.0,
            telem.ram_color,
        ));
    }
    if cfg.show_gpu && telem.gpu_available != 0 {
        let gpu_s = if telem.temp_available != 0 && telem.gpu_temp_c > 1.0 {
            format!("{:.0}°", telem.gpu_temp_c)
        } else {
            format!("{:.0}%", telem.gpu_pct.clamp(0.0, 100.0))
        };
        let bar_col = if telem.temp_available != 0 && telem.gpu_temp_c > 1.0 {
            telem.temp_color
        } else {
            telem.gpu_color
        };
        cols.push(("GPU", PerfTab::Gpu, gpu_s, telem.gpu_pct / 100.0, bar_col));
    }

    let show_net = cfg.show_network_stats && rect.w >= 175.0;
    let pad_x = 12.0;
    let net_w = if show_net { 56.0 } else { 0.0 };
    let metrics_w = (rect.w - pad_x * 2.0 - if show_net { net_w + 10.0 } else { 0.0 }).max(40.0);

    if !cols.is_empty() {
        let gap = 8.0;
        let col_w = (metrics_w - gap * ((cols.len() - 1) as f32)) / (cols.len() as f32);

        for (col_idx, (label, tab, value_str, frac, bar_color)) in cols.iter().enumerate() {
            let x = rect.x + pad_x + (col_idx as f32) * (col_w + gap);
            hit_map.telemetry_cols.push((
                BsRect {
                    x: x - 3.0,
                    y: rect.y,
                    w: col_w + 6.0,
                    h: rect.h,
                    radius: 8.0,
                },
                *tab,
            ));

            let lbl_rect = D2D_RECT_F {
                left: x,
                top: rect.y + 5.0,
                right: x + col_w,
                bottom: rect.y + 18.0,
            };
            draw_text(ctx, &fonts.metric_lbl, label, lbl_rect, &text_secondary);

            let val_rect = D2D_RECT_F {
                left: x,
                top: rect.y + 17.0,
                right: x + col_w,
                bottom: rect.y + 36.0,
            };
            let val_brush = if *frac > 0.85 {
                ctx.CreateSolidColorBrush(&to_d2d(*bar_color, alpha), None)?
            } else {
                text_primary.clone()
            };
            draw_text(ctx, &fonts.panel_body, value_str, val_rect, &val_brush);

            let bar_y = rect.y + rect.h - 9.5;
            let bar_h = 3.0;
            let track = BsRect {
                x,
                y: bar_y,
                w: col_w,
                h: bar_h,
                radius: 1.5,
            };
            ctx.FillRoundedRectangle(&to_rounded(track), &track_brush);

            let fill_w = (col_w * frac.clamp(0.03, 1.0)).max(3.0);
            let fill = BsRect {
                x,
                y: bar_y,
                w: fill_w,
                h: bar_h,
                radius: 1.5,
            };
            let bar_brush = ctx.CreateSolidColorBrush(&to_d2d(*bar_color, alpha), None)?;
            ctx.FillRoundedRectangle(&to_rounded(fill), &bar_brush);
        }
    }

    if show_net {
        let div_x = rect.x + pad_x + metrics_w + 4.0;
        let div_brush =
            ctx.CreateSolidColorBrush(&to_d2d(palette.glass_border, alpha * 0.65), None)?;
        ctx.DrawLine(
            D2D_POINT_2F {
                x: div_x,
                y: rect.y + 10.0,
            },
            D2D_POINT_2F {
                x: div_x,
                y: rect.y + rect.h - 10.0,
            },
            &div_brush,
            1.0,
            None,
        );

        let nx = div_x + 6.0;
        let nw = (rect.x + rect.w - 10.0 - nx).max(40.0);
        hit_map.telemetry_cols.push((
            BsRect {
                x: div_x,
                y: rect.y,
                w: (rect.x + rect.w - div_x).max(40.0),
                h: rect.h,
                radius: 8.0,
            },
            PerfTab::Net,
        ));

        let ping_str = if net.online != 0 && net.ping_ms >= 0.0 {
            format!("{:.0}ms", net.ping_ms)
        } else {
            "--ms".to_string()
        };
        let ping_col = if net.online == 0 {
            palette.text_secondary
        } else if net.ping_ms >= 90.0 {
            palette.crit_color
        } else if net.ping_ms >= 45.0 {
            palette.warn_color
        } else {
            palette.ok_color
        };
        let ping_brush = ctx.CreateSolidColorBrush(&to_d2d(ping_col, alpha), None)?;
        let ping_rect = D2D_RECT_F {
            left: nx,
            top: rect.y + 5.0,
            right: nx + nw,
            bottom: rect.y + 19.0,
        };
        draw_text(ctx, &fonts.metric_lbl, &ping_str, ping_rect, &ping_brush);

        let spd_str = format!(
            "↓{:.0} ↑{:.0}",
            net.down_mbps.clamp(0.0, 9999.0),
            net.up_mbps.clamp(0.0, 9999.0)
        );
        let spd_rect = D2D_RECT_F {
            left: nx,
            top: rect.y + 18.0,
            right: nx + nw,
            bottom: rect.y + 34.0,
        };
        draw_text(ctx, &fonts.metric_lbl, &spd_str, spd_rect, &text_secondary);

        let sc = (net.sample_count as usize).min(BS_NET_SPARKLINE_LEN);
        let sp_y = rect.y + rect.h - 14.0;
        let sp_h = 8.0;
        if sc >= 2 {
            let mut max_p = 40.0f32;
            for v in &net.sparkline[..sc] {
                if *v > max_p {
                    max_p = *v;
                }
            }
            for i in 0..(sc - 1) {
                let x1 = nx + (i as f32 / (sc - 1) as f32) * nw;
                let x2 = nx + ((i + 1) as f32 / (sc - 1) as f32) * nw;
                let y1 = sp_y + sp_h - (net.sparkline[i].clamp(0.0, max_p) / max_p) * sp_h;
                let y2 = sp_y + sp_h - (net.sparkline[i + 1].clamp(0.0, max_p) / max_p) * sp_h;
                ctx.DrawLine(
                    D2D_POINT_2F { x: x1, y: y1 },
                    D2D_POINT_2F { x: x2, y: y2 },
                    &ping_brush,
                    1.2,
                    None,
                );
            }
        } else {
            let flat = BsRect {
                x: nx,
                y: rect.y + rect.h - 9.5,
                w: nw,
                h: 2.5,
                radius: 1.25,
            };
            ctx.FillRoundedRectangle(&to_rounded(flat), &track_brush);
        }
    }

    Ok(())
}

unsafe fn draw_ring_arc(
    ctx: &ID2D1DeviceContext,
    factory: &ID2D1Factory1,
    cx: f32,
    cy: f32,
    ring_r: f32,
    stroke_w: f32,
    progress: f32,
    track_col: BsColor,
    ring_col: BsColor,
    alpha: f32,
) -> windows::core::Result<()> {
    let track_brush = ctx.CreateSolidColorBrush(&to_d2d(track_col, alpha), None)?;
    ctx.DrawEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: ring_r,
            radiusY: ring_r,
        },
        &track_brush,
        stroke_w,
        None,
    );

    let p = progress.clamp(0.0, 1.0);
    if p > 0.005 {
        let ring_brush = ctx.CreateSolidColorBrush(&to_d2d(ring_col, alpha), None)?;
        let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            ..Default::default()
        };
        let stroke_style: ID2D1StrokeStyle =
            ID2D1Factory::CreateStrokeStyle(factory, &stroke_props, None)?;

        if p >= 0.995 {
            ctx.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: ring_r,
                    radiusY: ring_r,
                },
                &ring_brush,
                stroke_w,
                Some(&stroke_style),
            );
        } else {
            let start_angle = -PI * 0.5;
            let sweep = p * 2.0 * PI;
            let end_angle = start_angle + sweep;
            let start_pt = D2D_POINT_2F {
                x: cx + ring_r * start_angle.cos(),
                y: cy + ring_r * start_angle.sin(),
            };
            let end_pt = D2D_POINT_2F {
                x: cx + ring_r * end_angle.cos(),
                y: cy + ring_r * end_angle.sin(),
            };
            let geom = factory.CreatePathGeometry()?;
            let sink = geom.Open()?;
            sink.BeginFigure(start_pt, D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: end_pt,
                size: windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_F {
                    width: ring_r,
                    height: ring_r,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if sweep > PI {
                    D2D1_ARC_SIZE_LARGE
                } else {
                    D2D1_ARC_SIZE_SMALL
                },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            ctx.DrawGeometry(&geom, &ring_brush, stroke_w, Some(&stroke_style));
        }
    }
    Ok(())
}

unsafe fn draw_ai_contents(
    ctx: &ID2D1DeviceContext,
    factory: &ID2D1Factory1,
    fonts: &TextFormats,
    palette: &BsPalette,
    rect: &BsRect,
    ai: &BsAiRender,
    ai_data: &AiLimitsData,
    alpha: f32,
) -> windows::core::Result<()> {
    let ring_r = ((rect.h * 0.5) - 9.0).clamp(10.0, 16.0);
    let compact = rect.w < 78.0;
    let cx = if compact {
        rect.x + rect.w * 0.5
    } else {
        rect.x + 12.0 + ring_r
    };
    let cy = rect.y + rect.h * 0.5;

    let progress = ai.ring_progress.clamp(0.0, 1.0);
    draw_ring_arc(
        ctx,
        factory,
        cx,
        cy,
        ring_r,
        3.0,
        progress,
        ai.track_color,
        ai.ring_color,
        alpha,
    )?;

    let text_primary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let pct_str = if ai.available != 0 {
        format!("{:.0}", progress * 100.0)
    } else {
        "--".to_string()
    };
    let pct_rect = D2D_RECT_F {
        left: cx - ring_r,
        top: cy - ring_r,
        right: cx + ring_r,
        bottom: cy + ring_r,
    };
    draw_text(ctx, &fonts.ai_pct, &pct_str, pct_rect, &text_primary);

    if !compact {
        let text_sec = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;
        let lbl_x = cx + ring_r + 8.0;
        let lbl_rect = D2D_RECT_F {
            left: lbl_x,
            top: rect.y + 8.0,
            right: rect.x + rect.w - 8.0,
            bottom: rect.y + rect.h * 0.52,
        };
        let name = truncate_chars(&ai_data.label, 8);
        draw_text(ctx, &fonts.metric_lbl, &name, lbl_rect, &text_primary);

        let sub_rect = D2D_RECT_F {
            left: lbl_x,
            top: rect.y + rect.h * 0.48,
            right: rect.x + rect.w - 8.0,
            bottom: rect.y + rect.h - 6.0,
        };
        let sub = if ai.available != 0 {
            if !ai_data.detail.is_empty() {
                truncate_chars(&ai_data.detail, 8)
            } else {
                "Quota".to_string()
            }
        } else {
            "Idle".to_string()
        };
        draw_text(ctx, &fonts.metric_lbl, &sub, sub_rect, &text_sec);
    }

    Ok(())
}

/// Renders the v0.04 in-app frosted-glass AI Limits popover directly above the AI shard
/// (never opens VS Code / external editor on click!).
#[allow(clippy::too_many_arguments)]
unsafe fn draw_ai_limits_popover(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    factory: &ID2D1Factory1,
    fonts: &TextFormats,
    palette: &BsPalette,
    r: &BsRect,
    ai: &BsAiRender,
    ai_data: &AiLimitsData,
    cfg: &HostConfig,
    hover: Option<(f32, f32)>,
    alpha: f32,
    glow_strength: f32,
    hit_map: &mut BarHitMap,
) -> windows::core::Result<()> {
    let pop_shard = BsShardRender {
        rect: *r,
        fill: palette.panel_fill,
        border: palette.glass_border,
        opacity: alpha,
        elevation: 0.9,
        hover_t: 0.0,
        visible: 1,
        hovered: 0,
        active: 1,
        _pad0: 0,
    };
    draw_glass_shard(ctx, solid_brush, palette, &pop_shard, alpha, true, glow_strength)?;

    let text_primary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let text_secondary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;
    let accent_brush = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha), None)?;
    let white_brush = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: alpha,
        },
        None,
    )?;

    // Top accent bar
    ctx.FillRoundedRectangle(
        &to_rounded(BsRect {
            x: r.x + 14.0,
            y: r.y + 6.0,
            w: 26.0,
            h: 2.5,
            radius: 1.25,
        }),
        &accent_brush,
    );

    // Header + close button
    let header_s = format!("{} Plan Limits", truncate_chars(&ai_data.label, 14));
    draw_text(
        ctx,
        &fonts.panel_title,
        &header_s,
        D2D_RECT_F {
            left: r.x + 14.0,
            top: r.y + 11.0,
            right: r.x + r.w - 38.0,
            bottom: r.y + 33.0,
        },
        &text_primary,
    );

    let close_r = BsRect {
        x: r.x + r.w - 30.0,
        y: r.y + 11.0,
        w: 20.0,
        h: 20.0,
        radius: 10.0,
    };
    let close_hov = hover.map(|(hx, hy)| rect_contains(close_r, hx, hy)).unwrap_or(false);
    let close_bg = ctx.CreateSolidColorBrush(
        &to_d2d(
            BsColor {
                r: palette.text_primary.r,
                g: palette.text_primary.g,
                b: palette.text_primary.b,
                a: if close_hov { 0.24 } else { 0.10 },
            },
            alpha,
        ),
        None,
    )?;
    ctx.FillRoundedRectangle(&to_rounded(close_r), &close_bg);
    draw_text(ctx, &fonts.badge_small, "×", to_rect(close_r), &text_primary);
    hit_map
        .ai_popover_buttons
        .push((close_r, AiPopoverAction::Close));

    // Middle status card: Large Ring + Usage % + Reset Countdown + Source
    let ring_r = 22.0;
    let cx = r.x + 16.0 + ring_r;
    let cy = r.y + 68.0;
    let progress = ai.ring_progress.clamp(0.0, 1.0);
    draw_ring_arc(
        ctx,
        factory,
        cx,
        cy,
        ring_r,
        4.0,
        progress,
        ai.track_color,
        ai.ring_color,
        alpha,
    )?;
    let pct_s = if ai.available != 0 {
        format!("{:.0}%", progress * 100.0)
    } else {
        "--".to_string()
    };
    draw_text(
        ctx,
        &fonts.badge_small,
        &pct_s,
        D2D_RECT_F {
            left: cx - ring_r,
            top: cy - ring_r,
            right: cx + ring_r,
            bottom: cy + ring_r,
        },
        &text_primary,
    );

    let info_x = cx + ring_r + 14.0;
    let status_main = if ai.available != 0 {
        format!("{:.0}% quota used", progress * 100.0)
    } else {
        "No live feed yet".to_string()
    };
    draw_text(
        ctx,
        &fonts.result_title,
        &status_main,
        D2D_RECT_F {
            left: info_x,
            top: r.y + 44.0,
            right: r.x + r.w - 14.0,
            bottom: r.y + 64.0,
        },
        &text_primary,
    );

    let reset_s = if ai.available != 0 && !ai_data.detail.is_empty() {
        format!("Reset: {}", truncate_chars(&ai_data.detail, 20))
    } else if ai.available != 0 {
        "Active plan quota".to_string()
    } else {
        "Drop ai_limits.json or set URL".to_string()
    };
    draw_text(
        ctx,
        &fonts.result_sub,
        &reset_s,
        D2D_RECT_F {
            left: info_x,
            top: r.y + 64.0,
            right: r.x + r.w - 14.0,
            bottom: r.y + 82.0,
        },
        &text_secondary,
    );

    let src_s = if cfg.ai_limits_source.trim().is_empty() {
        "Source: %LOCALAPPDATA%\\BloodShard\\ai_limits.json".to_string()
    } else {
        format!("Source: {}", truncate_chars(&cfg.ai_limits_source, 28))
    };
    draw_text(
        ctx,
        &fonts.metric_lbl,
        &src_s,
        D2D_RECT_F {
            left: r.x + 14.0,
            top: r.y + 98.0,
            right: r.x + r.w - 14.0,
            bottom: r.y + 114.0,
        },
        &text_secondary,
    );

    // Bottom buttons: [Refresh Now]  [✦ Configure in Studio]
    let btn_y = r.y + r.h - 36.0;
    let btn_h = 25.0;
    let gap = 8.0;
    let w1 = 92.0;
    let w2 = (r.w - 28.0 - w1 - gap).max(110.0);

    let b1 = BsRect {
        x: r.x + 14.0,
        y: btn_y,
        w: w1,
        h: btn_h,
        radius: 8.0,
    };
    let b2 = BsRect {
        x: b1.x + w1 + gap,
        y: btn_y,
        w: w2,
        h: btn_h,
        radius: 8.0,
    };

    for (br, lbl, is_accent, act) in [
        (b1, "↻ Refresh", false, AiPopoverAction::Refresh),
        (
            b2,
            "✦ Configure in Studio",
            true,
            AiPopoverAction::ConfigureInStudio,
        ),
    ] {
        let hov = hover.map(|(hx, hy)| rect_contains(br, hx, hy)).unwrap_or(false);
        let bg = if is_accent {
            BsColor {
                r: palette.accent.r,
                g: palette.accent.g,
                b: palette.accent.b,
                a: if hov { 0.94 } else { 0.78 },
            }
        } else {
            BsColor {
                r: palette.text_primary.r,
                g: palette.text_primary.g,
                b: palette.text_primary.b,
                a: if hov { 0.24 } else { 0.11 },
            }
        };
        let b_brush = ctx.CreateSolidColorBrush(&to_d2d(bg, alpha), None)?;
        ctx.FillRoundedRectangle(&to_rounded(br), &b_brush);
        let rim = ctx.CreateSolidColorBrush(
            &to_d2d(
                if hov {
                    palette.accent
                } else {
                    palette.glass_border
                },
                alpha * 0.75,
            ),
            None,
        )?;
        ctx.DrawRoundedRectangle(&to_rounded(br), &rim, 1.0, None);
        draw_text(
            ctx,
            &fonts.badge_small,
            lbl,
            to_rect(br),
            if is_accent {
                &white_brush
            } else {
                &text_primary
            },
        );
        hit_map.ai_popover_buttons.push((br, act));
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_perf_popover(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    factory: &ID2D1Factory1,
    fonts: &TextFormats,
    palette: &BsPalette,
    r: &BsRect,
    telem: &BsTelemetryRender,
    fctx: &FrameContext<'_>,
    alpha: f32,
    glow_strength: f32,
    hit_map: &mut BarHitMap,
) -> windows::core::Result<()> {
    let panel_shard = BsShardRender {
        rect: *r,
        fill: palette.panel_fill,
        border: palette.glass_border,
        opacity: alpha,
        elevation: 0.95,
        hover_t: 0.0,
        visible: 1,
        hovered: 0,
        active: 1,
        _pad0: 0,
    };
    draw_glass_shard(ctx, solid_brush, palette, &panel_shard, alpha, true, glow_strength)?;

    let text_primary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let text_secondary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;
    let white_brush = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: alpha,
        },
        None,
    )?;
    let hover = fctx.hover_dip;
    let pad = 12.0;
    let inner_x = r.x + pad;
    let inner_w = r.w - pad * 2.0;

    // Active tab color & live headline readout
    let (accent_col, headline, unit_max, series_vals): (BsColor, String, f32, Vec<f32>) =
        match fctx.perf_tab {
            PerfTab::Cpu => (
                telem.cpu_color,
                format!("CPU {:.0}%", fctx.telemetry_raw.cpu_percent.clamp(0.0, 100.0)),
                100.0,
                fctx.perf_history.cpu.iter().copied().collect(),
            ),
            PerfTab::Ram => (
                telem.ram_color,
                format!(
                    "RAM {:.1} / {:.0} GB ({:.0}%)",
                    fctx.telemetry_raw.ram_used_gb,
                    fctx.telemetry_raw.ram_total_gb,
                    fctx.telemetry_raw.ram_percent.clamp(0.0, 100.0),
                ),
                100.0,
                fctx.perf_history.ram.iter().copied().collect(),
            ),
            PerfTab::Gpu => {
                let g_col = if telem.temp_available != 0 && telem.gpu_temp_c > 1.0 {
                    telem.temp_color
                } else {
                    telem.gpu_color
                };
                let hl = if telem.gpu_available != 0 {
                    format!(
                        "GPU {:.0}°C · {:.0}%",
                        fctx.telemetry_raw.gpu_temp_c,
                        fctx.telemetry_raw.gpu_percent.clamp(0.0, 100.0)
                    )
                } else {
                    "GPU Unavailable".to_string()
                };
                let vals: Vec<f32> = if fctx.perf_history.gpu_util.iter().any(|&v| v > 0.5) {
                    fctx.perf_history.gpu_util.iter().copied().collect()
                } else {
                    fctx.perf_history.gpu_temp.iter().copied().collect()
                };
                (g_col, hl, 100.0, vals)
            }
            PerfTab::Net => {
                let p = fctx.net_render.ping_ms;
                let hl = if fctx.net_render.online != 0 && p >= 0.0 {
                    format!(
                        "{:.0} ms · ↓{:.1} ↑{:.1} Mbps",
                        p, fctx.net_render.down_mbps, fctx.net_render.up_mbps
                    )
                } else {
                    "Network Offline".to_string()
                };
                let vals: Vec<f32> = fctx.perf_history.ping_ms.iter().copied().collect();
                let dyn_max = vals
                    .iter()
                    .copied()
                    .fold(60.0f32, f32::max)
                    .clamp(60.0, 300.0);
                (palette.ok_color, hl, dyn_max, vals)
            }
        };

    // 1. Header Row: live status dot + "Performance" + active metric readout + close button
    let dot_br = ctx.CreateSolidColorBrush(&to_d2d(accent_col, alpha), None)?;
    ctx.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F {
                x: inner_x + 5.0,
                y: r.y + 19.0,
            },
            radiusX: 4.0,
            radiusY: 4.0,
        },
        &dot_br,
    );
    draw_text(
        ctx,
        &fonts.panel_title,
        "Performance",
        D2D_RECT_F {
            left: inner_x + 14.0,
            top: r.y + 9.0,
            right: inner_x + 118.0,
            bottom: r.y + 29.0,
        },
        &text_primary,
    );
    draw_text(
        ctx,
        &fonts.metric_lbl,
        &headline,
        D2D_RECT_F {
            left: inner_x + 116.0,
            top: r.y + 10.0,
            right: r.x + r.w - 36.0,
            bottom: r.y + 28.0,
        },
        &text_secondary,
    );

    let close_r = BsRect {
        x: r.x + r.w - 30.0,
        y: r.y + 9.0,
        w: 20.0,
        h: 20.0,
        radius: 6.0,
    };
    let close_hov = hover
        .map(|(hx, hy)| rect_contains(close_r, hx, hy))
        .unwrap_or(false);
    let close_bg = ctx.CreateSolidColorBrush(
        &to_d2d(
            palette.text_primary,
            alpha * if close_hov { 0.22 } else { 0.09 },
        ),
        None,
    )?;
    ctx.FillRoundedRectangle(&to_rounded(close_r), &close_bg);
    draw_text(ctx, &fonts.badge_small, "×", to_rect(close_r), &text_primary);
    hit_map.perf_buttons.push((close_r, PerfHitAction::Close));

    // 2. Metric Switcher Tabs: [CPU] [RAM] [GPU] [NET]
    let tab_y = r.y + 34.0;
    let tab_h = 22.0;
    let tab_gap = 6.0;
    let tab_w = (inner_w - tab_gap * 3.0) / 4.0;
    let tabs = [
        ("CPU", PerfTab::Cpu),
        ("RAM", PerfTab::Ram),
        ("GPU", PerfTab::Gpu),
        ("NET", PerfTab::Net),
    ];
    for (ti, (lbl, tab)) in tabs.iter().enumerate() {
        let tr = BsRect {
            x: inner_x + (ti as f32) * (tab_w + tab_gap),
            y: tab_y,
            w: tab_w,
            h: tab_h,
            radius: 7.0,
        };
        let active = fctx.perf_tab == *tab;
        let hov = hover
            .map(|(hx, hy)| rect_contains(tr, hx, hy))
            .unwrap_or(false);
        let bg = if active {
            BsColor {
                r: palette.accent.r,
                g: palette.accent.g,
                b: palette.accent.b,
                a: if hov { 0.96 } else { 0.84 },
            }
        } else {
            BsColor {
                r: palette.text_primary.r,
                g: palette.text_primary.g,
                b: palette.text_primary.b,
                a: if hov { 0.18 } else { 0.08 },
            }
        };
        let br_bg = ctx.CreateSolidColorBrush(&to_d2d(bg, alpha), None)?;
        ctx.FillRoundedRectangle(&to_rounded(tr), &br_bg);
        let br_rim = ctx.CreateSolidColorBrush(
            &to_d2d(
                if active {
                    palette.accent
                } else {
                    palette.glass_border
                },
                alpha * if active { 0.85 } else { 0.42 },
            ),
            None,
        )?;
        ctx.DrawRoundedRectangle(&to_rounded(tr), &br_rim, 0.9, None);
        draw_text(
            ctx,
            &fonts.badge_small,
            lbl,
            to_rect(tr),
            if active { &white_brush } else { &text_primary },
        );
        hit_map
            .perf_buttons
            .push((tr, PerfHitAction::SelectTab(*tab)));
    }

    // 3. Live 60-Second Rolling Area + Line Graph
    let graph_r = BsRect {
        x: inner_x,
        y: r.y + 63.0,
        w: inner_w,
        h: 72.0,
        radius: 10.0,
    };
    let graph_bg = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: palette.shadow.r,
            g: palette.shadow.g,
            b: palette.shadow.b,
            a: alpha * 0.24,
        },
        None,
    )?;
    ctx.FillRoundedRectangle(&to_rounded(graph_r), &graph_bg);
    let graph_rim = ctx.CreateSolidColorBrush(
        &to_d2d(palette.glass_border, alpha * 0.36),
        None,
    )?;
    ctx.DrawRoundedRectangle(&to_rounded(graph_r), &graph_rim, 0.8, None);

    // Subtle 25% / 50% / 75% horizontal gridlines
    let grid_br = ctx.CreateSolidColorBrush(
        &to_d2d(palette.text_primary, alpha * 0.08),
        None,
    )?;
    for frac in [0.25f32, 0.50, 0.75] {
        let gy = graph_r.y + graph_r.h * frac;
        ctx.DrawLine(
            D2D_POINT_2F {
                x: graph_r.x + 4.0,
                y: gy,
            },
            D2D_POINT_2F {
                x: graph_r.x + graph_r.w - 4.0,
                y: gy,
            },
            &grid_br,
            0.7,
            None,
        );
    }

    // Plot smooth area + stroked curve
    let gx0 = graph_r.x + 6.0;
    let gw = (graph_r.w - 12.0).max(20.0);
    let gy_top = graph_r.y + 10.0;
    let gy_bot = graph_r.y + graph_r.h - 6.0;
    let gh = (gy_bot - gy_top).max(12.0);
    let samples: Vec<f32> = if series_vals.len() >= 2 {
        series_vals
    } else if let Some(&v) = series_vals.first() {
        vec![v, v]
    } else {
        vec![0.0, 0.0]
    };

    let peak_val = samples.iter().copied().fold(0.0f32, f32::max);
    let denom = unit_max.max(1.0);
    let n = samples.len();

    let area_geom = factory.CreatePathGeometry()?;
    let area_sink = area_geom.Open()?;
    let line_geom = factory.CreatePathGeometry()?;
    let line_sink = line_geom.Open()?;

    let pt_for = |i: usize| -> D2D_POINT_2F {
        let t = i as f32 / (n - 1).max(1) as f32;
        let v_norm = (samples[i] / denom).clamp(0.0, 1.0);
        D2D_POINT_2F {
            x: gx0 + t * gw,
            y: gy_bot - v_norm * gh,
        }
    };

    let first_pt = pt_for(0);
    area_sink.BeginFigure(
        D2D_POINT_2F {
            x: first_pt.x,
            y: gy_bot,
        },
        D2D1_FIGURE_BEGIN_FILLED,
    );
    area_sink.AddLine(first_pt);
    line_sink.BeginFigure(first_pt, D2D1_FIGURE_BEGIN_HOLLOW);
    for i in 1..n {
        let pt = pt_for(i);
        area_sink.AddLine(pt);
        line_sink.AddLine(pt);
    }
    let last_pt = pt_for(n - 1);
    area_sink.AddLine(D2D_POINT_2F {
        x: last_pt.x,
        y: gy_bot,
    });
    area_sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    area_sink.Close()?;
    line_sink.EndFigure(D2D1_FIGURE_END_OPEN);
    line_sink.Close()?;

    let area_stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: to_d2d(accent_col, alpha * 0.36),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: to_d2d(accent_col, alpha * 0.03),
        },
    ];
    let stop_col = ID2D1RenderTarget::CreateGradientStopCollection(
        ctx,
        &area_stops,
        D2D1_GAMMA_2_2,
        D2D1_EXTEND_MODE_CLAMP,
    )?;
    let area_brush = ctx.CreateLinearGradientBrush(
        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F {
                x: gx0,
                y: gy_top,
            },
            endPoint: D2D_POINT_2F {
                x: gx0,
                y: gy_bot,
            },
        },
        None,
        &stop_col,
    )?;
    ctx.FillGeometry(&area_geom, &area_brush, None);

    let line_brush = ctx.CreateSolidColorBrush(&to_d2d(accent_col, alpha * 0.95), None)?;
    ctx.DrawGeometry(&line_geom, &line_brush, 1.9, None);
    // Glowing live endpoint dot
    ctx.FillEllipse(
        &D2D1_ELLIPSE {
            point: last_pt,
            radiusX: 3.0,
            radiusY: 3.0,
        },
        &line_brush,
    );

    // Subtle graph corner labels
    let peak_lbl = match fctx.perf_tab {
        PerfTab::Net => format!("Peak {:.0}ms", peak_val),
        PerfTab::Gpu if !fctx.perf_history.gpu_util.iter().any(|&v| v > 0.5) => {
            format!("Peak {:.0}°C", peak_val)
        }
        _ => format!("Peak {:.0}%", peak_val),
    };
    draw_text(
        ctx,
        &fonts.metric_lbl,
        "60s history",
        D2D_RECT_F {
            left: graph_r.x + 8.0,
            top: graph_r.y + 2.0,
            right: graph_r.x + 110.0,
            bottom: graph_r.y + 16.0,
        },
        &text_secondary,
    );
    draw_text(
        ctx,
        &fonts.metric_lbl,
        &peak_lbl,
        D2D_RECT_F {
            left: graph_r.x + graph_r.w - 92.0,
            top: graph_r.y + 2.0,
            right: graph_r.x + graph_r.w - 6.0,
            bottom: graph_r.y + 16.0,
        },
        &text_secondary,
    );

    // 4. Top 3 Resource Consumers Header + Quick ">top" Button
    let sec_y = r.y + 141.0;
    let sec_title = if fctx.perf_tab == PerfTab::Cpu {
        "TOP 3 APPS · CPU"
    } else {
        "TOP 3 APPS · MEMORY"
    };
    draw_text(
        ctx,
        &fonts.metric_lbl,
        sec_title,
        D2D_RECT_F {
            left: inner_x,
            top: sec_y,
            right: inner_x + 190.0,
            bottom: sec_y + 16.0,
        },
        &text_secondary,
    );

    let more_r = BsRect {
        x: inner_x + inner_w - 86.0,
        y: sec_y - 2.0,
        w: 86.0,
        h: 18.0,
        radius: 6.0,
    };
    let more_hov = hover
        .map(|(hx, hy)| rect_contains(more_r, hx, hy))
        .unwrap_or(false);
    let more_bg = ctx.CreateSolidColorBrush(
        &to_d2d(
            palette.text_primary,
            alpha * if more_hov { 0.20 } else { 0.08 },
        ),
        None,
    )?;
    ctx.FillRoundedRectangle(&to_rounded(more_r), &more_bg);
    draw_text(
        ctx,
        &fonts.badge_small,
        "More (>top)",
        to_rect(more_r),
        &text_secondary,
    );
    hit_map
        .perf_buttons
        .push((more_r, PerfHitAction::OpenTopInSearch));

    // 5. Top 3 App Rows (Proportional bar + Name + Metric + inline × Kill)
    let list_y = r.y + 162.0;
    if fctx.top_apps.is_empty() {
        draw_text(
            ctx,
            &fonts.panel_body,
            "Sampling active processes...",
            D2D_RECT_F {
                left: inner_x,
                top: list_y + 22.0,
                right: inner_x + inner_w,
                bottom: list_y + 44.0,
            },
            &text_secondary,
        );
    } else {
        let max_metric = fctx
            .top_apps
            .iter()
            .take(3)
            .map(|a| {
                if fctx.perf_tab == PerfTab::Cpu {
                    a.cpu_pct.max(1.0)
                } else {
                    a.ram_mb.max(64.0)
                }
            })
            .fold(1.0f32, f32::max);

        for (idx, app) in fctx.top_apps.iter().take(3).enumerate() {
            let ry = list_y + (idx as f32) * 28.0;
            let row_r = BsRect {
                x: inner_x,
                y: ry,
                w: inner_w,
                h: 24.0,
                radius: 7.0,
            };
            let row_bg = ctx.CreateSolidColorBrush(
                &to_d2d(palette.text_primary, alpha * 0.06),
                None,
            )?;
            ctx.FillRoundedRectangle(&to_rounded(row_r), &row_bg);

            // Proportional live usage fill bar behind the row
            let val = if fctx.perf_tab == PerfTab::Cpu {
                app.cpu_pct
            } else {
                app.ram_mb
            };
            let frac = (val / max_metric).clamp(0.06, 1.0);
            let fill_w = ((row_r.w - 28.0) * frac).max(10.0);
            let bar_r = BsRect {
                x: row_r.x,
                y: row_r.y,
                w: fill_w,
                h: row_r.h,
                radius: row_r.radius,
            };
            let fill_br = ctx.CreateSolidColorBrush(
                &to_d2d(
                    accent_col,
                    alpha * if idx == 0 { 0.24 } else { 0.14 },
                ),
                None,
            )?;
            ctx.FillRoundedRectangle(&to_rounded(bar_r), &fill_br);

            let kill_r = BsRect {
                x: row_r.x + row_r.w - 24.0,
                y: ry + 3.0,
                w: 20.0,
                h: 18.0,
                radius: 5.0,
            };
            let kill_hov = hover
                .map(|(hx, hy)| rect_contains(kill_r, hx, hy))
                .unwrap_or(false);
            let kill_bg = ctx.CreateSolidColorBrush(
                &to_d2d(
                    if kill_hov {
                        palette.crit_color
                    } else {
                        palette.text_primary
                    },
                    alpha * if kill_hov { 0.85 } else { 0.10 },
                ),
                None,
            )?;
            ctx.FillRoundedRectangle(&to_rounded(kill_r), &kill_bg);
            draw_text(
                ctx,
                &fonts.badge_small,
                "×",
                to_rect(kill_r),
                if kill_hov { &white_brush } else { &text_secondary },
            );
            hit_map
                .perf_buttons
                .push((kill_r, PerfHitAction::KillProcess(app.pid)));

            draw_text(
                ctx,
                &fonts.panel_body,
                &format!("{}. {}", idx + 1, truncate_chars(&app.name, 20)),
                D2D_RECT_F {
                    left: row_r.x + 8.0,
                    top: ry + 1.0,
                    right: kill_r.x - 98.0,
                    bottom: ry + 23.0,
                },
                &text_primary,
            );

            let stat_txt = if fctx.perf_tab == PerfTab::Cpu {
                format!("{:.1}% · {:.0} MB", app.cpu_pct, app.ram_mb)
            } else if app.ram_mb >= 1024.0 {
                format!("{:.2} GB", app.ram_mb / 1024.0)
            } else {
                format!("{:.0} MB", app.ram_mb)
            };
            draw_text(
                ctx,
                &fonts.metric_lbl,
                &stat_txt,
                D2D_RECT_F {
                    left: kill_r.x - 98.0,
                    top: ry + 1.0,
                    right: kill_r.x - 6.0,
                    bottom: ry + 23.0,
                },
                &text_secondary,
            );
        }
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_tray_shard_contents(
    ctx: &ID2D1DeviceContext,
    factory: &ID2D1Factory1,
    fonts: &TextFormats,
    palette: &BsPalette,
    rect: &BsRect,
    entries: &[TrayIconEntry],
    icons: &[Option<ID2D1Bitmap1>],
    popover_open: bool,
    tray_icon_style: u32,
    button_style: u32,
    hover: Option<(f32, f32)>,
    alpha: f32,
    hit_map: &mut BarHitMap,
) -> windows::core::Result<()> {
    let text_primary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let accent_brush = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha), None)?;

    let cy = rect.y + rect.h * 0.5;
    let chev_r = BsRect {
        x: rect.x + 8.0,
        y: cy - 13.0,
        w: 24.0,
        h: 26.0,
        radius: button_radius_for(button_style, 8.0, 26.0),
    };
    let chev_hov = hover
        .map(|(hx, hy)| rect_contains(chev_r, hx, hy))
        .unwrap_or(false);
    if popover_open || chev_hov {
        let cbg = ctx.CreateSolidColorBrush(
            &to_d2d(
                if popover_open {
                    palette.accent
                } else {
                    palette.text_primary
                },
                alpha * if popover_open { 0.28 } else { 0.14 },
            ),
            None,
        )?;
        ctx.FillRoundedRectangle(&to_rounded(chev_r), &cbg);
    }

    // Crisp anti-aliased Direct2D vector icon (replaces ugly misaligned Unicode font glyph!)
    let icon_br = if popover_open {
        &accent_brush
    } else {
        &text_primary
    };
    let icx = chev_r.x + chev_r.w * 0.5;
    let icy = chev_r.y + chev_r.h * 0.5;
    match tray_icon_style {
        TRAY_ICON_DOTS => {
            for dx in [-5.0f32, 0.0, 5.0] {
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: icx + dx,
                            y: icy,
                        },
                        radiusX: 1.75,
                        radiusY: 1.75,
                    },
                    icon_br,
                );
            }
        }
        TRAY_ICON_GRID => {
            let sz = 3.8f32;
            let gap = 2.4f32;
            let half = (sz * 2.0 + gap) * 0.5;
            for gx in 0..2 {
                for gy in 0..2 {
                    let sq = BsRect {
                        x: icx - half + (gx as f32) * (sz + gap),
                        y: icy - half + (gy as f32) * (sz + gap),
                        w: sz,
                        h: sz,
                        radius: 1.1,
                    };
                    ctx.FillRoundedRectangle(&to_rounded(sq), icon_br);
                }
            }
        }
        TRAY_ICON_MINIMAL => {
            let bar_w = if popover_open { 12.0 } else { 10.0 };
            let bar_r = BsRect {
                x: icx - bar_w * 0.5,
                y: icy - 1.5,
                w: bar_w,
                h: 3.0,
                radius: 1.5,
            };
            ctx.FillRoundedRectangle(&to_rounded(bar_r), icon_br);
        }
        _ => {
            // TRAY_ICON_CHEVRON: sleek Windows 11-grade round-capped vector chevron (^ / v)
            let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                ..Default::default()
            };
            let stroke: ID2D1StrokeStyle =
                ID2D1Factory::CreateStrokeStyle(factory, &stroke_props, None)?;
            let dir = if popover_open { 1.0f32 } else { -1.0f32 };
            let geom = factory.CreatePathGeometry()?;
            let sink = geom.Open()?;
            sink.BeginFigure(
                D2D_POINT_2F {
                    x: icx - 4.2,
                    y: icy - dir * 1.9,
                },
                D2D1_FIGURE_BEGIN_HOLLOW,
            );
            sink.AddLine(D2D_POINT_2F {
                x: icx,
                y: icy + dir * 2.3,
            });
            sink.AddLine(D2D_POINT_2F {
                x: icx + 4.2,
                y: icy - dir * 1.9,
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            ctx.DrawGeometry(&geom, icon_br, 1.85, Some(&stroke));
        }
    }
    hit_map.tray_chevron_rect = Some(chev_r);

    // Inline pinned tray icons right beside the overflow button
    let mut cx = chev_r.x + chev_r.w + 4.0;
    let max_x = rect.x + rect.w - 8.0;
    for (idx, entry) in entries.iter().enumerate() {
        if entry.placement != TrayPlacement::Pinned {
            continue;
        }
        if cx + 24.0 > max_x + 2.0 {
            break;
        }
        let slot = BsRect {
            x: cx,
            y: cy - 13.0,
            w: 24.0,
            h: 26.0,
            radius: button_radius_for(button_style, 7.0, 26.0),
        };
        let hov = hover
            .map(|(hx, hy)| rect_contains(slot, hx, hy))
            .unwrap_or(false);
        if hov {
            let hbg = ctx.CreateSolidColorBrush(
                &to_d2d(palette.text_primary, alpha * 0.16),
                None,
            )?;
            ctx.FillRoundedRectangle(&to_rounded(slot), &hbg);
        }

        if let Some(bmp) = icons.get(idx).and_then(|b| b.as_ref()) {
            let isz = 18.0;
            let ix = slot.x + (slot.w - isz) * 0.5;
            let iy = slot.y + (slot.h - isz) * 0.5;
            ctx.DrawBitmap(
                bmp,
                Some(&D2D_RECT_F {
                    left: ix,
                    top: iy,
                    right: ix + isz,
                    bottom: iy + isz,
                }),
                alpha,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                None,
            );
        } else {
            let ch = entry
                .label
                .chars()
                .next()
                .unwrap_or('•')
                .to_uppercase()
                .to_string();
            let orb = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha * 0.30), None)?;
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: slot.x + slot.w * 0.5,
                        y: slot.y + slot.h * 0.5,
                    },
                    radiusX: 8.5,
                    radiusY: 8.5,
                },
                &orb,
            );
            draw_text(ctx, &fonts.badge_small, &ch, to_rect(slot), &text_primary);
        }

        hit_map.tray_icon_hits.push(TrayIconHit {
            rect: slot,
            runtime_id: entry.runtime_id.clone(),
            pref_key: entry.pref_key.clone(),
            label: entry.label.clone(),
            placement: entry.placement,
        });
        cx += 26.0;
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_tray_overflow_popover(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    fonts: &TextFormats,
    palette: &BsPalette,
    r: &BsRect,
    entries: &[TrayIconEntry],
    icons: &[Option<ID2D1Bitmap1>],
    customize_mode: bool,
    customize_scroll: usize,
    button_style: u32,
    hover: Option<(f32, f32)>,
    alpha: f32,
    glow_strength: f32,
    hit_map: &mut BarHitMap,
) -> windows::core::Result<()> {
    let panel_shard = BsShardRender {
        rect: *r,
        fill: palette.panel_fill,
        border: palette.glass_border,
        opacity: alpha,
        elevation: 0.95,
        hover_t: 0.0,
        visible: 1,
        hovered: 0,
        active: 1,
        _pad0: 0,
    };
    draw_glass_shard(ctx, solid_brush, palette, &panel_shard, alpha, true, glow_strength)?;

    let text_primary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let text_secondary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;
    let white_brush = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: alpha,
        },
        None,
    )?;

    let pad = 10.0;
    let inner_x = r.x + pad;
    let inner_w = r.w - pad * 2.0;

    // Compact Header: "Tray" / "Customize Tray" + [Pin/Done] + [×]
    draw_text(
        ctx,
        &fonts.panel_title,
        if customize_mode {
            "Customize Tray"
        } else {
            "System Tray"
        },
        D2D_RECT_F {
            left: inner_x,
            top: r.y + 7.0,
            right: r.x + r.w - 86.0,
            bottom: r.y + 26.0,
        },
        &text_primary,
    );

    let cust_r = BsRect {
        x: r.x + r.w - 82.0,
        y: r.y + 7.0,
        w: 50.0,
        h: 19.0,
        radius: button_radius_for(button_style, 6.0, 19.0),
    };
    let cust_hov = hover
        .map(|(hx, hy)| rect_contains(cust_r, hx, hy))
        .unwrap_or(false);
    let cust_bg = ctx.CreateSolidColorBrush(
        &to_d2d(
            if customize_mode {
                palette.accent
            } else {
                palette.text_primary
            },
            alpha
                * if customize_mode {
                    0.85
                } else if cust_hov {
                    0.22
                } else {
                    0.10
                },
        ),
        None,
    )?;
    ctx.FillRoundedRectangle(&to_rounded(cust_r), &cust_bg);
    draw_text(
        ctx,
        &fonts.badge_small,
        if customize_mode { "Done" } else { "Pin" },
        to_rect(cust_r),
        if customize_mode {
            &white_brush
        } else {
            &text_primary
        },
    );
    hit_map
        .tray_popover_buttons
        .push((cust_r, TrayPopoverAction::ToggleCustomize));

    let close_r = BsRect {
        x: r.x + r.w - 28.0,
        y: r.y + 7.0,
        w: 19.0,
        h: 19.0,
        radius: button_radius_for(button_style, 6.0, 19.0),
    };
    let close_hov = hover
        .map(|(hx, hy)| rect_contains(close_r, hx, hy))
        .unwrap_or(false);
    let close_bg = ctx.CreateSolidColorBrush(
        &to_d2d(
            palette.text_primary,
            alpha * if close_hov { 0.22 } else { 0.09 },
        ),
        None,
    )?;
    ctx.FillRoundedRectangle(&to_rounded(close_r), &close_bg);
    draw_text(ctx, &fonts.badge_small, "×", to_rect(close_r), &text_primary);
    hit_map
        .tray_popover_buttons
        .push((close_r, TrayPopoverAction::Close));

    let body_y = r.y + 31.0;
    let footer_y = r.y + r.h - 22.0;

    if customize_mode {
        // Scrollable Customize list: ALL discovered tray icons reachable via mouse wheel or ▲/▼!
        let total = entries.len();
        let max_scroll = total.saturating_sub(TRAY_CUSTOMIZE_VISIBLE_ROWS);
        let scroll = customize_scroll.min(max_scroll);
        let needs_scroll = total > TRAY_CUSTOMIZE_VISIBLE_ROWS;
        let list_w = if needs_scroll { inner_w - 8.0 } else { inner_w };

        if entries.is_empty() {
            draw_text(
                ctx,
                &fonts.panel_body,
                "No tray icons detected yet",
                D2D_RECT_F {
                    left: inner_x,
                    top: body_y + 8.0,
                    right: inner_x + inner_w,
                    bottom: body_y + 30.0,
                },
                &text_secondary,
            );
        } else {
            for (vis_idx, (idx, entry)) in entries
                .iter()
                .enumerate()
                .skip(scroll)
                .take(TRAY_CUSTOMIZE_VISIBLE_ROWS)
                .enumerate()
            {
                let ry = body_y + (vis_idx as f32) * 27.0;
                if ry + 24.0 > footer_y - 2.0 {
                    break;
                }
                let row_r = BsRect {
                    x: inner_x,
                    y: ry,
                    w: list_w,
                    h: 24.0,
                    radius: button_radius_for(button_style, 6.0, 24.0),
                };
                let row_bg = ctx.CreateSolidColorBrush(
                    &to_d2d(palette.text_primary, alpha * 0.06),
                    None,
                )?;
                ctx.FillRoundedRectangle(&to_rounded(row_r), &row_bg);

                if let Some(bmp) = icons.get(idx).and_then(|b| b.as_ref()) {
                    ctx.DrawBitmap(
                        bmp,
                        Some(&D2D_RECT_F {
                            left: row_r.x + 5.0,
                            top: ry + 4.0,
                            right: row_r.x + 21.0,
                            bottom: ry + 20.0,
                        }),
                        alpha,
                        D2D1_INTERPOLATION_MODE_LINEAR,
                        None,
                        None,
                    );
                }

                let btn_w = 40.0;
                let btn_gap = 3.0;
                let right_edge = row_r.x + row_r.w - 3.0;
                let hide_r = BsRect {
                    x: right_edge - btn_w,
                    y: ry + 2.5,
                    w: btn_w,
                    h: 19.0,
                    radius: button_radius_for(button_style, 5.5, 19.0),
                };
                let pop_r = BsRect {
                    x: hide_r.x - btn_gap - btn_w,
                    y: ry + 2.5,
                    w: btn_w,
                    h: 19.0,
                    radius: button_radius_for(button_style, 5.5, 19.0),
                };
                let pin_r = BsRect {
                    x: pop_r.x - btn_gap - btn_w,
                    y: ry + 2.5,
                    w: btn_w,
                    h: 19.0,
                    radius: button_radius_for(button_style, 5.5, 19.0),
                };

                draw_text(
                    ctx,
                    &fonts.panel_body,
                    &truncate_chars(&entry.label, 19),
                    D2D_RECT_F {
                        left: row_r.x + 25.0,
                        top: ry,
                        right: pin_r.x - 5.0,
                        bottom: ry + 24.0,
                    },
                    &text_primary,
                );

                for (br, lbl, target_pl) in [
                    (pin_r, "Pill", TrayPlacement::Pinned),
                    (pop_r, "Popup", TrayPlacement::Overflow),
                    (hide_r, "Hide", TrayPlacement::Hidden),
                ] {
                    let active = entry.placement == target_pl;
                    let hov = hover
                        .map(|(hx, hy)| rect_contains(br, hx, hy))
                        .unwrap_or(false);
                    let bg = ctx.CreateSolidColorBrush(
                        &to_d2d(
                            if active {
                                palette.accent
                            } else {
                                palette.text_primary
                            },
                            alpha
                                * if active {
                                    0.85
                                } else if hov {
                                    0.20
                                } else {
                                    0.09
                                },
                        ),
                        None,
                    )?;
                    ctx.FillRoundedRectangle(&to_rounded(br), &bg);
                    draw_text(
                        ctx,
                        &fonts.badge_small,
                        lbl,
                        to_rect(br),
                        if active { &white_brush } else { &text_secondary },
                    );
                    hit_map.tray_popover_buttons.push((
                        br,
                        TrayPopoverAction::SetPlacement(entry.pref_key.clone(), target_pl),
                    ));
                }
            }

            // Sleek scrollbar indicator on the right when more than 8 apps exist
            if needs_scroll {
                let track_h = (footer_y - body_y - 4.0).max(20.0);
                let track_r = BsRect {
                    x: inner_x + inner_w - 4.0,
                    y: body_y,
                    w: 3.5,
                    h: track_h,
                    radius: 1.75,
                };
                let tr_bg = ctx.CreateSolidColorBrush(
                    &to_d2d(palette.text_primary, alpha * 0.12),
                    None,
                )?;
                ctx.FillRoundedRectangle(&to_rounded(track_r), &tr_bg);

                let thumb_h = ((TRAY_CUSTOMIZE_VISIBLE_ROWS as f32 / total as f32) * track_h)
                    .clamp(18.0, track_h);
                let frac = if max_scroll > 0 {
                    scroll as f32 / max_scroll as f32
                } else {
                    0.0
                };
                let thumb_r = BsRect {
                    x: track_r.x,
                    y: track_r.y + frac * (track_h - thumb_h),
                    w: track_r.w,
                    h: thumb_h,
                    radius: 1.75,
                };
                let th_bg = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha * 0.85), None)?;
                ctx.FillRoundedRectangle(&to_rounded(thumb_r), &th_bg);
            }
        }

        // Footer with live range readout + clickable ▲ / ▼ buttons when scrollable
        if needs_scroll {
            let shown_end = (scroll + TRAY_CUSTOMIZE_VISIBLE_ROWS).min(total);
            let range_s = format!(
                "{}–{} of {} · Scroll wheel",
                scroll + 1,
                shown_end,
                total
            );
            draw_text(
                ctx,
                &fonts.metric_lbl,
                &range_s,
                D2D_RECT_F {
                    left: inner_x,
                    top: footer_y + 1.0,
                    right: inner_x + inner_w - 52.0,
                    bottom: footer_y + 17.0,
                },
                &text_secondary,
            );

            let down_r = BsRect {
                x: inner_x + inner_w - 22.0,
                y: footer_y,
                w: 22.0,
                h: 17.0,
                radius: 5.0,
            };
            let up_r = BsRect {
                x: down_r.x - 26.0,
                y: footer_y,
                w: 22.0,
                h: 17.0,
                radius: 5.0,
            };
            for (br, lbl, delta, enabled) in [
                (up_r, "▲", -3i32, scroll > 0),
                (down_r, "▼", 3i32, scroll < max_scroll),
            ] {
                let hov = enabled
                    && hover
                        .map(|(hx, hy)| rect_contains(br, hx, hy))
                        .unwrap_or(false);
                let bg = ctx.CreateSolidColorBrush(
                    &to_d2d(
                        palette.text_primary,
                        alpha * if hov { 0.24 } else if enabled { 0.11 } else { 0.04 },
                    ),
                    None,
                )?;
                ctx.FillRoundedRectangle(&to_rounded(br), &bg);
                draw_text(
                    ctx,
                    &fonts.badge_small,
                    lbl,
                    to_rect(br),
                    if enabled { &text_primary } else { &text_secondary },
                );
                if enabled {
                    hit_map
                        .tray_popover_buttons
                        .push((br, TrayPopoverAction::ScrollCustomize(delta)));
                }
            }
        } else {
            draw_text(
                ctx,
                &fonts.metric_lbl,
                &format!("{total} tray apps · Pill, Popup, or Hide"),
                D2D_RECT_F {
                    left: inner_x,
                    top: footer_y,
                    right: inner_x + inner_w,
                    bottom: footer_y + 16.0,
                },
                &text_secondary,
            );
        }
    } else {
        // Sleek compact frosted icon grid (tightly wrapped, crisp 18x18 icons!)
        let overflow_indices: Vec<usize> = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.placement == TrayPlacement::Overflow)
            .map(|(i, _)| i)
            .collect();

        let mut hovered_tip: Option<String> = None;

        if overflow_indices.is_empty() {
            draw_text(
                ctx,
                &fonts.panel_body,
                "All icons pinned · click Pin",
                D2D_RECT_F {
                    left: inner_x,
                    top: body_y + 6.0,
                    right: inner_x + inner_w,
                    bottom: body_y + 28.0,
                },
                &text_secondary,
            );
        } else {
            let cols = overflow_indices.len().clamp(3, 5);
            let gap = 4.0f32;
            let cell_w = ((inner_w - gap * ((cols - 1) as f32)) / (cols as f32)).floor();
            let cell_h = 32.0f32;

            for (grid_i, &entry_idx) in overflow_indices.iter().take(25).enumerate() {
                let entry = &entries[entry_idx];
                let col = grid_i % cols;
                let row = grid_i / cols;
                let cx = inner_x + (col as f32) * (cell_w + gap);
                let cy = body_y + (row as f32) * (cell_h + gap);
                if cy + cell_h > footer_y + 1.0 {
                    break;
                }
                let cell = BsRect {
                    x: cx,
                    y: cy,
                    w: cell_w,
                    h: cell_h,
                    radius: button_radius_for(button_style, 8.0, cell_h),
                };
                let hov = hover
                    .map(|(hx, hy)| rect_contains(cell, hx, hy))
                    .unwrap_or(false);
                if hov {
                    hovered_tip = Some(entry.label.clone());
                    let bg = ctx.CreateSolidColorBrush(
                        &to_d2d(palette.accent, alpha * 0.24),
                        None,
                    )?;
                    ctx.FillRoundedRectangle(&to_rounded(cell), &bg);
                    let rim = ctx.CreateSolidColorBrush(
                        &to_d2d(palette.accent, alpha * 0.72),
                        None,
                    )?;
                    ctx.DrawRoundedRectangle(&to_rounded(cell), &rim, 0.9, None);
                } else {
                    let bg = ctx.CreateSolidColorBrush(
                        &to_d2d(palette.text_primary, alpha * 0.05),
                        None,
                    )?;
                    ctx.FillRoundedRectangle(&to_rounded(cell), &bg);
                }

                if let Some(bmp) = icons.get(entry_idx).and_then(|b| b.as_ref()) {
                    let isz = 18.0;
                    let ix = cell.x + (cell.w - isz) * 0.5;
                    let iy = cell.y + (cell.h - isz) * 0.5;
                    ctx.DrawBitmap(
                        bmp,
                        Some(&D2D_RECT_F {
                            left: ix,
                            top: iy,
                            right: ix + isz,
                            bottom: iy + isz,
                        }),
                        alpha,
                        D2D1_INTERPOLATION_MODE_LINEAR,
                        None,
                        None,
                    );
                } else {
                    let ch = entry
                        .label
                        .chars()
                        .next()
                        .unwrap_or('•')
                        .to_uppercase()
                        .to_string();
                    draw_text(ctx, &fonts.panel_body, &ch, to_rect(cell), &text_primary);
                }

                hit_map.tray_icon_hits.push(TrayIconHit {
                    rect: cell,
                    runtime_id: entry.runtime_id.clone(),
                    pref_key: entry.pref_key.clone(),
                    label: entry.label.clone(),
                    placement: entry.placement,
                });
            }
        }

        let footer_txt = hovered_tip.unwrap_or_else(|| {
            let hidden = entries
                .iter()
                .filter(|e| e.placement == TrayPlacement::Hidden)
                .count();
            if hidden > 0 {
                format!("Right-click menu · {hidden} hidden")
            } else {
                "Right-click for app menu".to_string()
            }
        });
        draw_text(
            ctx,
            &fonts.metric_lbl,
            &truncate_chars(&footer_txt, 36),
            D2D_RECT_F {
                left: inner_x,
                top: footer_y,
                right: inner_x + inner_w,
                bottom: footer_y + 16.0,
            },
            &text_secondary,
        );
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_gamer_sound_suite_panel(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    fonts: &TextFormats,
    palette: &BsPalette,
    r: &BsRect,
    pill: &BsPillRender,
    telem: &BsTelemetryRender,
    fctx: &FrameContext<'_>,
    alpha: f32,
    glow_strength: f32,
    hit_map: &mut BarHitMap,
) -> windows::core::Result<()> {
    let panel_shard = BsShardRender {
        rect: *r,
        fill: palette.panel_fill,
        border: palette.glass_border,
        opacity: alpha,
        elevation: 0.9,
        hover_t: 0.0,
        visible: 1,
        hovered: 0,
        active: 1,
        _pad0: 0,
    };
    draw_glass_shard(ctx, solid_brush, palette, &panel_shard, alpha, true, glow_strength)?;

    if pill.open_t < 0.35 {
        return Ok(());
    }
    let content_alpha = ((pill.open_t - 0.35) / 0.65 * alpha).clamp(0.0, 1.0);
    let hover = fctx.hover_dip;

    let text_primary =
        ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, content_alpha), None)?;
    let text_secondary =
        ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, content_alpha), None)?;
    let accent_brush = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, content_alpha), None)?;
    let white_brush = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: content_alpha,
        },
        None,
    )?;

    ctx.FillRoundedRectangle(
        &to_rounded(BsRect {
            x: r.x + 14.0,
            y: r.y + 6.0,
            w: 28.0,
            h: 2.5,
            radius: 1.25,
        }),
        &accent_brush,
    );

    let greeting = if pill.hour < 12 {
        "Good morning"
    } else if pill.hour < 18 {
        "Good afternoon"
    } else {
        "Good evening"
    };
    let header_title = format!(
        "{}, {} · {:02}:{:02}",
        greeting,
        truncate_chars(&fctx.cfg.user_greeting_name, 12),
        pill.hour,
        pill.minute
    );
    draw_text(
        ctx,
        &fonts.panel_title,
        &header_title,
        D2D_RECT_F {
            left: r.x + 14.0,
            top: r.y + 10.0,
            right: r.x + 230.0,
            bottom: r.y + 34.0,
        },
        &text_primary,
    );

    let mut draw_pill_btn = |br: BsRect,
                             label: &str,
                             active_col: Option<BsColor>,
                             action: HomeHitAction|
     -> windows::core::Result<()> {
        let is_hov = hover.map(|(hx, hy)| rect_contains(br, hx, hy)).unwrap_or(false);
        let bg = if let Some(ac) = active_col {
            BsColor {
                r: ac.r,
                g: ac.g,
                b: ac.b,
                a: if is_hov { 0.92 } else { 0.76 },
            }
        } else if is_hov {
            BsColor {
                r: palette.text_primary.r,
                g: palette.text_primary.g,
                b: palette.text_primary.b,
                a: 0.22,
            }
        } else {
            BsColor {
                r: palette.text_primary.r,
                g: palette.text_primary.g,
                b: palette.text_primary.b,
                a: 0.10,
            }
        };
        let bg_b = ctx.CreateSolidColorBrush(&to_d2d(bg, content_alpha), None)?;
        ctx.FillRoundedRectangle(&to_rounded(br), &bg_b);
        let rim = if is_hov {
            palette.accent
        } else {
            palette.glass_border
        };
        let rim_b = ctx.CreateSolidColorBrush(&to_d2d(rim, content_alpha * 0.75), None)?;
        ctx.DrawRoundedRectangle(&to_rounded(br), &rim_b, 1.0, None);
        let fg = if active_col.is_some() {
            &white_brush
        } else {
            &text_primary
        };
        draw_text(ctx, &fonts.badge_small, label, to_rect(br), fg);
        hit_map.home_buttons.push((br, action));
        Ok(())
    };

    let edit_r = BsRect {
        x: r.x + r.w - 64.0,
        y: r.y + 11.0,
        w: 50.0,
        h: 22.0,
        radius: 11.0,
    };
    draw_pill_btn(edit_r, "Edit", None, HomeHitAction::ToggleEditMode)?;

    let fit_r = BsRect {
        x: edit_r.x - 66.0,
        y: r.y + 11.0,
        w: 60.0,
        h: 22.0,
        radius: 11.0,
    };
    draw_pill_btn(fit_r, "Fit Clear", None, HomeHitAction::FitActiveWindowClear)?;

    let solo_r = BsRect {
        x: fit_r.x - 68.0,
        y: r.y + 11.0,
        w: 62.0,
        h: 22.0,
        radius: 11.0,
    };
    draw_pill_btn(
        solo_r,
        if fctx.audio.solo_comms_active {
            "Solo: ON"
        } else {
            "Solo"
        },
        if fctx.audio.solo_comms_active {
            Some(palette.accent)
        } else {
            None
        },
        HomeHitAction::ToggleSoloComms,
    )?;

    let mic_r = BsRect {
        x: solo_r.x - 68.0,
        y: r.y + 11.0,
        w: 62.0,
        h: 22.0,
        radius: 11.0,
    };
    let mic_col = if fctx.audio.mic_muted {
        Some(BsColor {
            r: 0.88,
            g: 0.14,
            b: 0.28,
            a: 1.0,
        })
    } else {
        Some(BsColor {
            r: 0.12,
            g: 0.66,
            b: 0.42,
            a: 0.85,
        })
    };
    draw_pill_btn(
        mic_r,
        if fctx.audio.mic_muted {
            "Mic: Muted"
        } else {
            "Mic: Live"
        },
        mic_col,
        HomeHitAction::ToggleMicMute,
    )?;

    // Smooth-inspired segmented tab bar: [Sound Suite] [Stash (N)] [Calendar]
    let tab_y = r.y + 39.0;
    let tab_h = 22.0;
    let tab_w = (r.w - 28.0 - 12.0) / 3.0;
    let stash_lbl = if fctx.stash_items.is_empty() {
        "Stash & Clips".to_string()
    } else {
        format!("Stash ({})", fctx.stash_items.len())
    };
    let tab_defs: [(HomePanelTab, String); 3] = [
        (HomePanelTab::SoundSuite, "Sound Suite".to_string()),
        (HomePanelTab::Stash, stash_lbl),
        (HomePanelTab::Calendar, "Calendar".to_string()),
    ];
    for (ti, (tab_id, lbl)) in tab_defs.iter().enumerate() {
        let tr = BsRect {
            x: r.x + 14.0 + (ti as f32) * (tab_w + 6.0),
            y: tab_y,
            w: tab_w,
            h: tab_h,
            radius: 8.0,
        };
        draw_pill_btn(
            tr,
            lbl,
            if fctx.home_tab == *tab_id {
                Some(palette.accent)
            } else {
                None
            },
            HomeHitAction::SelectTab(*tab_id),
        )?;
    }

    let div_brush =
        ctx.CreateSolidColorBrush(&to_d2d(palette.glass_border, content_alpha * 0.48), None)?;
    let body_top = tab_y + tab_h + 7.0;
    ctx.DrawLine(
        D2D_POINT_2F {
            x: r.x + 14.0,
            y: body_top - 3.0,
        },
        D2D_POINT_2F {
            x: r.x + r.w - 14.0,
            y: body_top - 3.0,
        },
        &div_brush,
        1.0,
        None,
    );

    let left_x = r.x + 14.0;
    let left_w = 216.0;
    let mid_x = left_x + left_w + 10.0;
    let right_x = mid_x + 10.0;
    let right_w = (r.x + r.w - 14.0 - right_x).max(165.0);
    let bot_y = r.y + r.h - 33.0;

    // Bottom footer controls (shared across all 3 tabs)
    let q_w = (left_w - 10.0) / 3.0;
    draw_pill_btn(
        BsRect {
            x: left_x,
            y: bot_y,
            w: q_w,
            h: 23.0,
            radius: 8.0,
        },
        if pill.theme == BS_THEME_LIGHT {
            "Light"
        } else {
            "Dark"
        },
        None,
        HomeHitAction::ToggleTheme,
    )?;
    draw_pill_btn(
        BsRect {
            x: left_x + q_w + 5.0,
            y: bot_y,
            w: q_w,
            h: 23.0,
            radius: 8.0,
        },
        "✦ Studio",
        None,
        HomeHitAction::OpenStudio,
    )?;
    draw_pill_btn(
        BsRect {
            x: left_x + (q_w + 5.0) * 2.0,
            y: bot_y,
            w: q_w,
            h: 23.0,
            radius: 8.0,
        },
        "Quit",
        Some(BsColor {
            r: 0.80,
            g: 0.14,
            b: 0.28,
            a: 0.9,
        }),
        HomeHitAction::Quit,
    )?;

    let prof_count = fctx.profile_names.len().min(4);
    if prof_count > 0 {
        let p_gap = 4.0;
        let p_w = (right_w - p_gap * ((prof_count - 1) as f32)) / (prof_count as f32);
        for (i, pname) in fctx.profile_names.iter().take(4).enumerate() {
            let is_act = pname.eq_ignore_ascii_case(fctx.active_profile);
            draw_pill_btn(
                BsRect {
                    x: right_x + (i as f32) * (p_w + p_gap),
                    y: bot_y,
                    w: p_w,
                    h: 23.0,
                    radius: 8.0,
                },
                &truncate_chars(pname, 8),
                if is_act { Some(palette.accent) } else { None },
                HomeHitAction::SwitchProfile(pname.clone()),
            )?;
        }
    }

    match fctx.home_tab {
        HomePanelTab::Stash => {
            // Tab 1: Persistent Drag-Anywhere Screenshot Stash + Clips & OLED Quick Actions
            draw_text(
                ctx,
                &fonts.metric_lbl,
                "STASH & CLIPS · DRAG SNIP OR CLICK TO COPY",
                D2D_RECT_F {
                    left: left_x,
                    top: body_top,
                    right: r.x + r.w - 262.0,
                    bottom: body_top + 16.0,
                },
                &text_secondary,
            );
            draw_pill_btn(
                BsRect {
                    x: r.x + r.w - 256.0,
                    y: body_top - 1.0,
                    w: 54.0,
                    h: 18.0,
                    radius: 6.0,
                },
                "Clips",
                Some(palette.accent),
                HomeHitAction::OpenClipboardSearch,
            )?;
            draw_pill_btn(
                BsRect {
                    x: r.x + r.w - 196.0,
                    y: body_top - 1.0,
                    w: 58.0,
                    h: 18.0,
                    radius: 6.0,
                },
                "OLED Dim",
                None,
                HomeHitAction::ToggleOledDimmer,
            )?;
            draw_pill_btn(
                BsRect {
                    x: r.x + r.w - 132.0,
                    y: body_top - 1.0,
                    w: 56.0,
                    h: 18.0,
                    radius: 6.0,
                },
                "Folder",
                None,
                HomeHitAction::OpenStashFolder,
            )?;
            draw_pill_btn(
                BsRect {
                    x: r.x + r.w - 70.0,
                    y: body_top - 1.0,
                    w: 56.0,
                    h: 18.0,
                    radius: 6.0,
                },
                "Clear",
                None,
                HomeHitAction::ClearStash,
            )?;

            if fctx.stash_items.is_empty() {
                draw_text(
                    ctx,
                    &fonts.panel_body,
                    "No screenshots stashed yet — press Win+Shift+S or take a Steam screenshot!",
                    D2D_RECT_F {
                        left: left_x,
                        top: body_top + 48.0,
                        right: r.x + r.w - 14.0,
                        bottom: body_top + 96.0,
                    },
                    &text_secondary,
                );
            } else {
                let row_w = r.w - 28.0;
                let mut stash_copy_hits: Vec<(BsRect, HomeHitAction)> = Vec::new();
                for (si, entry) in fctx.stash_items.iter().take(4).enumerate() {
                    let sy = body_top + 22.0 + (si as f32) * 32.0;
                    if sy + 28.0 > bot_y - 4.0 {
                        break;
                    }
                    let row_r = BsRect {
                        x: left_x,
                        y: sy,
                        w: row_w,
                        h: 28.0,
                        radius: 8.0,
                    };
                    let open_r = BsRect {
                        x: row_r.x + row_r.w - 50.0,
                        y: sy + 4.0,
                        w: 44.0,
                        h: 20.0,
                        radius: 6.0,
                    };
                    let hov = hover
                        .map(|(hx, hy)| rect_contains(row_r, hx, hy))
                        .unwrap_or(false);
                    let row_bg = ctx.CreateSolidColorBrush(
                        &to_d2d(
                            if hov { palette.accent } else { palette.text_primary },
                            content_alpha * if hov { 0.18 } else { 0.06 },
                        ),
                        None,
                    )?;
                    ctx.FillRoundedRectangle(&to_rounded(row_r), &row_bg);

                    draw_text(
                        ctx,
                        &fonts.panel_body,
                        &truncate_chars(&entry.file_name, 30),
                        D2D_RECT_F {
                            left: row_r.x + 10.0,
                            top: sy + 2.0,
                            right: row_r.x + row_r.w - 165.0,
                            bottom: sy + 26.0,
                        },
                        &text_primary,
                    );
                    draw_text(
                        ctx,
                        &fonts.metric_lbl,
                        &format!("{} KB · {}", entry.size_kb, entry.age_label),
                        D2D_RECT_F {
                            left: row_r.x + row_r.w - 160.0,
                            top: sy + 2.0,
                            right: open_r.x - 8.0,
                            bottom: sy + 26.0,
                        },
                        &text_secondary,
                    );

                    let drag_rect = BsRect {
                        x: row_r.x,
                        y: row_r.y,
                        w: (open_r.x - row_r.x - 4.0).max(40.0),
                        h: row_r.h,
                        radius: row_r.radius,
                    };
                    hit_map.stash_drag_rows.push((drag_rect, entry.path.clone()));
                    stash_copy_hits.push((
                        drag_rect,
                        HomeHitAction::CopyStashItem(entry.path.clone()),
                    ));
                    draw_pill_btn(
                        open_r,
                        "Open",
                        None,
                        HomeHitAction::OpenStashItem(entry.path.clone()),
                    )?;
                }
                drop(draw_pill_btn);
                hit_map.home_buttons.extend(stash_copy_hits);
            }
            return Ok(());
        }
        HomePanelTab::Calendar => {
            // Tab 2: Smooth-Inspired Live Monthly Calendar + Rig Snapshot
            let (year, month, day, dow) = fctx.local_date;
            let month_names = [
                "January", "February", "March", "April", "May", "June", "July", "August",
                "September", "October", "November", "December",
            ];
            let day_names = [
                "Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday",
            ];
            let m_name = month_names
                .get((month.saturating_sub(1)) as usize)
                .copied()
                .unwrap_or("December");
            let d_name = day_names.get(dow as usize).copied().unwrap_or("Today");

            draw_text(
                ctx,
                &fonts.panel_title,
                &format!("{m_name} {year}"),
                D2D_RECT_F {
                    left: left_x,
                    top: body_top,
                    right: left_x + 210.0,
                    bottom: body_top + 20.0,
                },
                &text_primary,
            );
            draw_text(
                ctx,
                &fonts.metric_val,
                &format!("{d_name}, {m_name} {day}"),
                D2D_RECT_F {
                    left: left_x + 200.0,
                    top: body_top,
                    right: r.x + r.w - 14.0,
                    bottom: body_top + 20.0,
                },
                &text_secondary,
            );

            // Mon-Sun header + month grid
            let cols = 7usize;
            let cal_w = r.w - 28.0;
            let cell_w = cal_w / 7.0;
            let hdr_y = body_top + 22.0;
            for (ci, lbl) in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
                .iter()
                .enumerate()
            {
                draw_text(
                    ctx,
                    &fonts.badge_small,
                    lbl,
                    D2D_RECT_F {
                        left: left_x + (ci as f32) * cell_w,
                        top: hdr_y,
                        right: left_x + ((ci + 1) as f32) * cell_w,
                        bottom: hdr_y + 16.0,
                    },
                    &text_secondary,
                );
            }

            let days_in_m = days_in_month(year, month);
            // Convert (day, dow[0=Sun..6=Sat]) -> Monday-indexed weekday of day 1 (0=Mon..6=Sun)
            let dow_mon_today = ((dow as i32) + 6) % 7;
            let first_col = ((dow_mon_today - ((day as i32) - 1)) % 7 + 7) % 7;

            let grid_y = hdr_y + 18.0;
            let row_h = 19.5;
            for d in 1..=days_in_m {
                let slot = (first_col as usize) + (d as usize) - 1;
                let col = slot % cols;
                let row = slot / cols;
                if row >= 6 {
                    break;
                }
                let cx = left_x + (col as f32) * cell_w;
                let cy = grid_y + (row as f32) * row_h;
                let is_today = d == day;
                if is_today {
                    let pill_r = BsRect {
                        x: cx + (cell_w - 24.0) * 0.5,
                        y: cy + 0.5,
                        w: 24.0,
                        h: row_h - 1.5,
                        radius: 7.0,
                    };
                    ctx.FillRoundedRectangle(&to_rounded(pill_r), &accent_brush);
                }
                draw_text(
                    ctx,
                    &fonts.badge_small,
                    &format!("{d}"),
                    D2D_RECT_F {
                        left: cx,
                        top: cy,
                        right: cx + cell_w,
                        bottom: cy + row_h,
                    },
                    if is_today { &white_brush } else { &text_primary },
                );
            }
            return Ok(());
        }
        HomePanelTab::SoundSuite | HomePanelTab::Todo => {}
    }

    // Tab 0: Gamer Sound Suite (2-column layout)
    ctx.DrawLine(
        D2D_POINT_2F {
            x: mid_x,
            y: body_top + 2.0,
        },
        D2D_POINT_2F {
            x: mid_x,
            y: bot_y - 6.0,
        },
        &div_brush,
        1.0,
        None,
    );

    let media_line = if fctx.media.has_session && !fctx.media.title.is_empty() {
        let full = if fctx.media.artist.is_empty() {
            format!("♪ {}", fctx.media.title)
        } else {
            format!("♪ {} — {}", fctx.media.title, fctx.media.artist)
        };
        truncate_chars(&full, 30)
    } else if telem.gpu_available != 0 {
        format!(
            "CPU {:.0}% · RAM {:.0}/{:.0}G · {:.0}°C",
            telem.cpu_pct,
            fctx.telemetry_raw.ram_used_gb,
            fctx.telemetry_raw.ram_total_gb,
            telem.gpu_temp_c
        )
    } else {
        format!(
            "CPU {:.0}% · RAM {:.0}/{:.0} GB",
            telem.cpu_pct, fctx.telemetry_raw.ram_used_gb, fctx.telemetry_raw.ram_total_gb
        )
    };
    draw_text(
        ctx,
        &fonts.pill_sub,
        &media_line,
        D2D_RECT_F {
            left: left_x,
            top: body_top,
            right: left_x + left_w,
            bottom: body_top + 17.0,
        },
        &text_secondary,
    );

    let mbtn_w = (left_w - 12.0) / 3.0;
    let mbtn_y = body_top + 20.0;
    draw_pill_btn(
        BsRect {
            x: left_x,
            y: mbtn_y,
            w: mbtn_w,
            h: 24.0,
            radius: 8.0,
        },
        "⏮ Prev",
        None,
        HomeHitAction::MediaPrev,
    )?;
    draw_pill_btn(
        BsRect {
            x: left_x + mbtn_w + 6.0,
            y: mbtn_y,
            w: mbtn_w,
            h: 24.0,
            radius: 8.0,
        },
        if pill.is_playing != 0 {
            "⏸ Pause"
        } else {
            "▶ Play"
        },
        if pill.is_playing != 0 {
            Some(palette.accent)
        } else {
            None
        },
        HomeHitAction::MediaPlayPause,
    )?;
    draw_pill_btn(
        BsRect {
            x: left_x + (mbtn_w + 6.0) * 2.0,
            y: mbtn_y,
            w: mbtn_w,
            h: 24.0,
            radius: 8.0,
        },
        "Next ⏭",
        None,
        HomeHitAction::MediaNext,
    )?;

    draw_text(
        ctx,
        &fonts.metric_lbl,
        "AUDIO OUTPUT (1-CLICK SWITCH)",
        D2D_RECT_F {
            left: left_x,
            top: body_top + 51.0,
            right: left_x + left_w,
            bottom: body_top + 66.0,
        },
        &text_secondary,
    );

    let dev_y = body_top + 68.0;
    if fctx.audio.devices.is_empty() {
        draw_text(
            ctx,
            &fonts.pill_sub,
            "No active audio outputs",
            D2D_RECT_F {
                left: left_x,
                top: dev_y,
                right: left_x + left_w,
                bottom: dev_y + 24.0,
            },
            &text_secondary,
        );
    } else {
        for (i, dev) in fctx.audio.devices.iter().take(3).enumerate() {
            let dy = dev_y + (i as f32) * 24.0;
            if dy + 20.0 > bot_y - 4.0 {
                break;
            }
            let short_dev = truncate_chars(&dev.name, 26);
            let label = if dev.is_default {
                format!("● {short_dev}")
            } else {
                short_dev
            };
            draw_pill_btn(
                BsRect {
                    x: left_x,
                    y: dy,
                    w: left_w,
                    h: 20.5,
                    radius: 7.0,
                },
                &label,
                if dev.is_default {
                    Some(palette.accent)
                } else {
                    None
                },
                HomeHitAction::SwitchAudioDevice(dev.id.clone()),
            )?;
        }
    }

    draw_text(
        ctx,
        &fonts.metric_lbl,
        "PER-APP VOLUME MIXER",
        D2D_RECT_F {
            left: right_x,
            top: body_top,
            right: right_x + right_w,
            bottom: body_top + 16.0,
        },
        &text_secondary,
    );

    let track_bg = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: palette.text_primary.r,
            g: palette.text_primary.g,
            b: palette.text_primary.b,
            a: 0.16 * content_alpha,
        },
        None,
    )?;

    let mut rows: Vec<(Option<u32>, String, f32, bool, bool)> = Vec::with_capacity(4);
    rows.push((
        None,
        "Master".to_string(),
        fctx.audio.master_vol,
        fctx.audio.master_muted,
        false,
    ));
    for sess in fctx.audio.sessions.iter().take(3) {
        rows.push((
            Some(sess.pid),
            sess.name.clone(),
            sess.volume,
            sess.muted,
            sess.is_comms,
        ));
    }

    for (idx, (pid_opt, name, vol, muted, is_comms)) in rows.into_iter().enumerate() {
        let ry = body_top + 20.0 + (idx as f32) * 30.0;
        if ry + 22.0 > bot_y - 4.0 {
            break;
        }
        let mute_r = BsRect {
            x: right_x,
            y: ry + 2.0,
            w: 22.0,
            h: 20.0,
            radius: 6.0,
        };
        draw_pill_btn(
            mute_r,
            if muted { "✕" } else { "♪" },
            if muted {
                Some(BsColor {
                    r: 0.85,
                    g: 0.18,
                    b: 0.28,
                    a: 0.9,
                })
            } else {
                None
            },
            HomeHitAction::ToggleSessionMute(pid_opt),
        )?;

        let label_s = if is_comms {
            format!("• {}", truncate_chars(&name, 10))
        } else {
            truncate_chars(&name, 11)
        };
        draw_text(
            ctx,
            &fonts.metric_lbl,
            &label_s,
            D2D_RECT_F {
                left: right_x + 26.0,
                top: ry,
                right: right_x + 96.0,
                bottom: ry + 24.0,
            },
            &text_primary,
        );

        let sl_x = right_x + 96.0;
        let sl_w = (right_w - 126.0).max(52.0);
        let sl_hit = BsRect {
            x: sl_x,
            y: ry + 2.0,
            w: sl_w,
            h: 20.0,
            radius: 5.0,
        };
        let bar_y = ry + 10.0;
        ctx.FillRoundedRectangle(
            &to_rounded(BsRect {
                x: sl_x,
                y: bar_y,
                w: sl_w,
                h: 4.5,
                radius: 2.25,
            }),
            &track_bg,
        );
        let clamped_v = if muted { 0.0 } else { vol.clamp(0.0, 1.0) };
        let fill_w = (sl_w * clamped_v).max(3.0);
        ctx.FillRoundedRectangle(
            &to_rounded(BsRect {
                x: sl_x,
                y: bar_y,
                w: fill_w,
                h: 4.5,
                radius: 2.25,
            }),
            &accent_brush,
        );
        ctx.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: sl_x + sl_w * clamped_v,
                    y: bar_y + 2.25,
                },
                radiusX: 5.0,
                radiusY: 5.0,
            },
            &white_brush,
        );
        hit_map.home_sliders.push(SliderHit {
            rect: sl_hit,
            pid: pid_opt,
        });

        let pct_s = format!("{:.0}%", vol.clamp(0.0, 1.0) * 100.0);
        draw_text(
            ctx,
            &fonts.metric_lbl,
            &pct_s,
            D2D_RECT_F {
                left: sl_x + sl_w + 4.0,
                top: ry,
                right: right_x + right_w,
                bottom: ry + 24.0,
            },
            &text_secondary,
        );
    }

    Ok(())
}

fn days_in_month(year: u16, month: u16) -> u16 {
    let leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if leap { 29 } else { 28 },
        _ => 30,
    }
}

/// Renders the Living Pill Fly-In Banner with explicit `Open` and `×` micro-buttons on Screenshot Snips
/// (so dragging performs real OLE `DoDragDrop` and single-clicking copies to clipboard!).
#[allow(clippy::too_many_arguments)]
unsafe fn draw_pill_alert_banner(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    fonts: &TextFormats,
    palette: &BsPalette,
    r: &BsRect,
    ev: &BsPillEventState,
    alert: &PillAlert,
    copied_flash: bool,
    thumb: Option<&windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>,
    hover: Option<(f32, f32)>,
    alpha: f32,
    glow_strength: f32,
    hit_map: &mut BarHitMap,
) -> windows::core::Result<()> {
    let accent = BsColor {
        r: ev.accent_r as f32 / 255.0,
        g: ev.accent_g as f32 / 255.0,
        b: ev.accent_b as f32 / 255.0,
        a: 1.0,
    };
    let mut banner_pal = *palette;
    banner_pal.accent = accent;
    let shard = BsShardRender {
        rect: *r,
        fill: palette.panel_fill,
        border: accent,
        opacity: alpha,
        elevation: 0.85,
        hover_t: 0.0,
        visible: 1,
        hovered: 0,
        active: 1,
        _pad0: 0,
    };
    draw_glass_shard(ctx, solid_brush, &banner_pal, &shard, alpha, true, glow_strength)?;

    let accent_brush = ctx.CreateSolidColorBrush(&to_d2d(accent, alpha), None)?;
    let text_primary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let text_secondary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;

    ctx.FillRoundedRectangle(
        &to_rounded(BsRect {
            x: r.x + 10.0,
            y: r.y + 10.0,
            w: 3.5,
            h: (r.h - 20.0).max(8.0),
            radius: 1.75,
        }),
        &accent_brush,
    );

    let mut text_x = r.x + 22.0;
    if let Some(bmp) = thumb {
        let th_h = (r.h - 16.0).max(24.0);
        let th_w = (th_h * 1.65).min(86.0);
        let dest = D2D_RECT_F {
            left: text_x,
            top: r.y + (r.h - th_h) * 0.5,
            right: text_x + th_w,
            bottom: r.y + (r.h + th_h) * 0.5,
        };
        ID2D1RenderTarget::DrawBitmap(
            ctx,
            bmp,
            Some(&dest),
            alpha,
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            None,
        );
        text_x += th_w + 10.0;
    }

    let is_snip = alert.kind == PillAlertKind::ScreenshotFlyIn;
    let right_reserved = if is_snip { 80.0 } else { 60.0 };

    let title_s = truncate_chars(&alert.title, 26);
    let sub_s = if is_snip {
        if copied_flash {
            "Copied to clipboard!".to_string()
        } else {
            "Drag anywhere · Click to copy".to_string()
        }
    } else if alert.subtitle.is_empty() {
        "Click to jump to window".to_string()
    } else {
        truncate_chars(&alert.subtitle, 34)
    };

    draw_text(
        ctx,
        &fonts.result_title,
        &title_s,
        D2D_RECT_F {
            left: text_x,
            top: r.y + 8.0,
            right: r.x + r.w - right_reserved,
            bottom: r.y + r.h * 0.50,
        },
        &text_primary,
    );
    draw_text(
        ctx,
        &fonts.result_sub,
        &sub_s,
        D2D_RECT_F {
            left: text_x,
            top: r.y + r.h * 0.48,
            right: r.x + r.w - right_reserved,
            bottom: r.y + r.h - 8.0,
        },
        if copied_flash {
            &accent_brush
        } else {
            &text_secondary
        },
    );

    if is_snip {
        // Explicit [Open] and [×] micro-buttons on the right
        let close_r = BsRect {
            x: r.x + r.w - 28.0,
            y: r.y + (r.h - 22.0) * 0.5,
            w: 20.0,
            h: 22.0,
            radius: 7.0,
        };
        let open_r = BsRect {
            x: close_r.x - 46.0,
            y: r.y + (r.h - 22.0) * 0.5,
            w: 42.0,
            h: 22.0,
            radius: 7.0,
        };

        for (br, lbl) in [(open_r, "Open"), (close_r, "×")] {
            let hov = hover.map(|(hx, hy)| rect_contains(br, hx, hy)).unwrap_or(false);
            let bg = ctx.CreateSolidColorBrush(
                &to_d2d(
                    BsColor {
                        r: palette.text_primary.r,
                        g: palette.text_primary.g,
                        b: palette.text_primary.b,
                        a: if hov { 0.26 } else { 0.12 },
                    },
                    alpha,
                ),
                None,
            )?;
            ctx.FillRoundedRectangle(&to_rounded(br), &bg);
            draw_text(ctx, &fonts.badge_small, lbl, to_rect(br), &text_primary);
        }
        hit_map.alert_open_btn = Some(open_r);
        hit_map.alert_close_btn = Some(close_r);
    } else {
        let badge = match alert.kind {
            PillAlertKind::AgentNotice => "AGENT",
            PillAlertKind::AudioToast => "AUDIO",
            PillAlertKind::ScreenshotFlyIn => "SNIP",
        };
        let badge_r = BsRect {
            x: r.x + r.w - 54.0,
            y: r.y + 9.0,
            w: 42.0,
            h: 17.0,
            radius: 8.5,
        };
        let badge_bg = ctx.CreateSolidColorBrush(&to_d2d(accent, alpha * 0.25), None)?;
        ctx.FillRoundedRectangle(&to_rounded(badge_r), &badge_bg);
        draw_text(ctx, &fonts.badge_small, badge, to_rect(badge_r), &accent_brush);
    }

    let ttl = alert.ttl_secs.max(1.0);
    let frac = (ev.remaining_secs / ttl).clamp(0.0, 1.0);
    ctx.FillRoundedRectangle(
        &to_rounded(BsRect {
            x: r.x + 14.0,
            y: r.y + r.h - 3.5,
            w: (r.w - 28.0) * frac,
            h: 2.0,
            radius: 1.0,
        }),
        &accent_brush,
    );

    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_edit_mode_overlay(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    factory: &ID2D1Factory1,
    fonts: &TextFormats,
    palette: &BsPalette,
    bounds: &BsSurfaceBounds,
    bar_shards: &[(u32, &BsShardRender)],
    edit: &BsEditState,
    guides: &[BsSnapGuide],
    pos: BarPosition,
    hover: Option<(f32, f32)>,
    hit_map: &mut BarHitMap,
) -> windows::core::Result<()> {
    let dash_props = D2D1_STROKE_STYLE_PROPERTIES {
        dashStyle: D2D1_DASH_STYLE_DASH,
        ..Default::default()
    };
    let dash_style: ID2D1StrokeStyle =
        ID2D1Factory::CreateStrokeStyle(factory, &dash_props, None)?;

    let accent_brush = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, 0.95), None)?;
    let soft_dash = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, 0.55), None)?;
    let white_brush = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 0.96,
        },
        None,
    )?;

    for (sid, sh) in bar_shards {
        if sh.visible == 0 || sh.rect.w <= 2.0 {
            continue;
        }
        let is_sel = edit.selected_shard == (*sid as i32);
        let pad = if is_sel { 3.0 } else { 2.0 };
        let frame = BsRect {
            x: sh.rect.x - pad,
            y: sh.rect.y - pad,
            w: sh.rect.w + pad * 2.0,
            h: sh.rect.h + pad * 2.0,
            radius: sh.rect.radius + pad,
        };
        ctx.DrawRoundedRectangle(
            &to_rounded(frame),
            if is_sel { &accent_brush } else { &soft_dash },
            if is_sel { 2.0 } else { 1.3 },
            Some(&dash_style),
        );

        let name = match *sid {
            BS_SHARD_SEARCH => "Search Shard",
            BS_SHARD_APPS => "App Dock",
            BS_SHARD_PILL => "Central Pill",
            BS_SHARD_TELEMETRY => "Rig Telemetry",
            BS_SHARD_TRAY => "System Tray",
            BS_SHARD_AI => "AI Limits",
            _ => "Shard",
        };
        let tag_w = ((name.len() as f32) * 6.5 + 16.0).max(66.0);
        let tag_x = (sh.rect.x + (sh.rect.w - tag_w) * 0.5)
            .clamp(4.0, (bounds.surface_width - tag_w - 4.0).max(4.0));
        let tag_r = BsRect {
            x: tag_x,
            y: (sh.rect.y - 23.0).max(4.0),
            w: tag_w,
            h: 18.0,
            radius: 9.0,
        };
        let tag_bg = ctx.CreateSolidColorBrush(
            &to_d2d(
                if is_sel {
                    palette.accent
                } else {
                    palette.panel_fill
                },
                0.94,
            ),
            None,
        )?;
        ctx.FillRoundedRectangle(&to_rounded(tag_r), &tag_bg);
        let tag_rim = ctx.CreateSolidColorBrush(
            &to_d2d(
                if is_sel {
                    palette.text_primary
                } else {
                    palette.accent
                },
                0.75,
            ),
            None,
        )?;
        ctx.DrawRoundedRectangle(&to_rounded(tag_r), &tag_rim, 0.9, None);
        draw_text(ctx, &fonts.badge_small, name, to_rect(tag_r), &white_brush);
    }

    for g in guides {
        let g_col = match g.kind {
            BS_GUIDE_FUSE_TARGET => D2D1_COLOR_F {
                r: 0.12,
                g: 0.90,
                b: 0.58,
                a: 0.95,
            },
            BS_GUIDE_CENTERLINE => D2D1_COLOR_F {
                r: 0.15,
                g: 0.80,
                b: 1.0,
                a: 0.90,
            },
            _ => D2D1_COLOR_F {
                r: palette.accent.r,
                g: palette.accent.g,
                b: palette.accent.b,
                a: 0.92,
            },
        };
        let g_brush = ctx.CreateSolidColorBrush(&g_col, None)?;
        ctx.DrawLine(
            D2D_POINT_2F { x: g.x1, y: g.y1 },
            D2D_POINT_2F { x: g.x2, y: g.y2 },
            &g_brush,
            1.6,
            None,
        );
    }

    let tb = compute_edit_toolbar_rect(bounds, pos);
    hit_map.edit_toolbar_rect = Some(tb);
    let tb_shard = BsShardRender {
        rect: tb,
        fill: palette.panel_fill,
        border: palette.accent,
        opacity: 0.96,
        elevation: 0.85,
        hover_t: 0.0,
        visible: 1,
        hovered: 0,
        active: 1,
        _pad0: 0,
    };
    draw_glass_shard(ctx, solid_brush, palette, &tb_shard, 0.96, true, 0.8)?;

    let text_primary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, 0.96), None)?;
    let hint = if edit.snap_enabled != 0 {
        "✦ Edit Mode · Drag shards · Arrows nudge (Shift=10px) · Alt=free"
    } else {
        "✦ Edit Mode (Free) · Drag shards · Arrows nudge"
    };
    draw_text(
        ctx,
        &fonts.pill_sub,
        hint,
        D2D_RECT_F {
            left: tb.x + 14.0,
            top: tb.y,
            right: tb.x + tb.w - 224.0,
            bottom: tb.y + tb.h,
        },
        &text_primary,
    );

    let btns: [(&str, f32, bool, EditToolbarAction); 3] = [
        ("Save Profile", 82.0, false, EditToolbarAction::SaveProfile),
        ("Reset", 54.0, false, EditToolbarAction::ResetLayout),
        ("Done", 56.0, true, EditToolbarAction::Done),
    ];
    let mut bx = tb.x + tb.w - 210.0;
    for (lbl, bw, is_accent, act) in btns {
        let br = BsRect {
            x: bx,
            y: tb.y + 8.0,
            w: bw,
            h: 26.0,
            radius: 9.0,
        };
        let is_hov = hover.map(|(hx, hy)| rect_contains(br, hx, hy)).unwrap_or(false);
        let bg = if is_accent {
            BsColor {
                r: palette.accent.r,
                g: palette.accent.g,
                b: palette.accent.b,
                a: if is_hov { 0.95 } else { 0.82 },
            }
        } else {
            BsColor {
                r: palette.text_primary.r,
                g: palette.text_primary.g,
                b: palette.text_primary.b,
                a: if is_hov { 0.24 } else { 0.12 },
            }
        };
        let b_brush = ctx.CreateSolidColorBrush(&to_d2d(bg, 1.0), None)?;
        ctx.FillRoundedRectangle(&to_rounded(br), &b_brush);
        draw_text(
            ctx,
            &fonts.badge_small,
            lbl,
            to_rect(br),
            if is_accent {
                &white_brush
            } else {
                &text_primary
            },
        );
        hit_map.edit_buttons.push((br, act));
        bx += bw + 6.0;
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_vertical_pill_contents(
    ctx: &ID2D1DeviceContext,
    fonts: &TextFormats,
    palette: &BsPalette,
    rect: &BsRect,
    pill: &BsPillRender,
    cfg: &HostConfig,
    local_date: (u16, u16, u16, u16),
    time_secs: f32,
    alpha: f32,
) -> windows::core::Result<()> {
    let text_primary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let text_secondary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;
    let accent_brush = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha), None)?;

    let cx = rect.x + rect.w * 0.5;
    let dot_y = rect.y + 10.0;
    let glow_r = if pill.is_open != 0 || pill.is_playing != 0 {
        4.8 + 1.2 * (time_secs * 3.8).sin().abs()
    } else {
        3.4
    };
    let glow_b = ctx.CreateSolidColorBrush(&to_d2d(palette.accent_glow, alpha * 0.45), None)?;
    ctx.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: dot_y },
            radiusX: glow_r,
            radiusY: glow_r,
        },
        &glow_b,
    );
    ctx.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: dot_y },
            radiusX: 2.6,
            radiusY: 2.6,
        },
        &accent_brush,
    );

    let time_s = if cfg.clock_24h {
        format!("{:02}:{:02}", pill.hour, pill.minute)
    } else {
        let h12 = match pill.hour {
            0 => 12,
            1..=12 => pill.hour,
            _ => pill.hour - 12,
        };
        format!("{h12}:{:02}", pill.minute)
    };
    if cfg.clock_show_date {
        draw_text(
            ctx,
            &fonts.panel_title,
            &time_s,
            D2D_RECT_F {
                left: rect.x + 2.0,
                top: rect.y + 16.0,
                right: rect.x + rect.w - 2.0,
                bottom: rect.y + 40.0,
            },
            &text_primary,
        );
        let (_, _, day, dow) = local_date;
        let dow_s = match dow {
            0 => "Sun",
            1 => "Mon",
            2 => "Tue",
            3 => "Wed",
            4 => "Thu",
            5 => "Fri",
            _ => "Sat",
        };
        let short_d = format!("{dow_s} {day}");
        draw_text(
            ctx,
            &fonts.badge_small,
            &short_d,
            D2D_RECT_F {
                left: rect.x + 2.0,
                top: rect.y + 39.0,
                right: rect.x + rect.w - 2.0,
                bottom: rect.y + rect.h - 4.0,
            },
            &text_secondary,
        );
    } else {
        draw_text(
            ctx,
            &fonts.panel_title,
            &time_s,
            D2D_RECT_F {
                left: rect.x + 2.0,
                top: rect.y + 18.0,
                right: rect.x + rect.w - 2.0,
                bottom: rect.y + rect.h - 4.0,
            },
            &text_primary,
        );
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_vertical_telemetry_contents(
    ctx: &ID2D1DeviceContext,
    fonts: &TextFormats,
    palette: &BsPalette,
    rect: &BsRect,
    telem: &BsTelemetryRender,
    net: &BsNetworkRender,
    cfg: &HostConfig,
    alpha: f32,
    hit_map: &mut BarHitMap,
) -> windows::core::Result<()> {
    let text_primary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let text_secondary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;
    let track_brush = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: palette.text_primary.r,
            g: palette.text_primary.g,
            b: palette.text_primary.b,
            a: 0.14 * alpha,
        },
        None,
    )?;

    let mut rows: Vec<(&str, PerfTab, String, f32, BsColor)> = Vec::with_capacity(4);
    if cfg.show_cpu {
        rows.push((
            "CPU",
            PerfTab::Cpu,
            format!("{:.0}%", telem.cpu_pct.clamp(0.0, 100.0)),
            telem.cpu_pct / 100.0,
            telem.cpu_color,
        ));
    }
    if cfg.show_ram {
        rows.push((
            "RAM",
            PerfTab::Ram,
            format!("{:.0}%", telem.ram_pct.clamp(0.0, 100.0)),
            telem.ram_pct / 100.0,
            telem.ram_color,
        ));
    }
    if cfg.show_gpu && telem.gpu_available != 0 {
        let s = if telem.temp_available != 0 && telem.gpu_temp_c > 1.0 {
            format!("{:.0}°", telem.gpu_temp_c)
        } else {
            format!("{:.0}%", telem.gpu_pct.clamp(0.0, 100.0))
        };
        let c = if telem.temp_available != 0 && telem.gpu_temp_c > 1.0 {
            telem.temp_color
        } else {
            telem.gpu_color
        };
        rows.push(("GPU", PerfTab::Gpu, s, telem.gpu_pct / 100.0, c));
    }
    if cfg.show_network_stats {
        let ps = if net.online != 0 && net.ping_ms >= 0.0 {
            format!("{:.0}ms", net.ping_ms)
        } else {
            "--ms".to_string()
        };
        rows.push(("NET", PerfTab::Net, ps, 0.35, palette.ok_color));
    }

    if rows.is_empty() {
        return Ok(());
    }
    let pad = 6.0;
    let row_h = ((rect.h - pad * 2.0) / rows.len() as f32).max(18.0);
    for (idx, (lbl, tab, val_s, frac, col)) in rows.iter().enumerate() {
        let ry = rect.y + pad + (idx as f32) * row_h;
        let hit = BsRect {
            x: rect.x,
            y: ry,
            w: rect.w,
            h: row_h,
            radius: 6.0,
        };
        hit_map.telemetry_cols.push((hit, *tab));

        draw_text(
            ctx,
            &fonts.badge_small,
            val_s,
            D2D_RECT_F {
                left: rect.x + 2.0,
                top: ry,
                right: rect.x + rect.w - 2.0,
                bottom: ry + row_h - 6.0,
            },
            if *tab == PerfTab::Net {
                &text_secondary
            } else {
                &text_primary
            },
        );
        let bw = (rect.w - 14.0).max(12.0);
        let bx = rect.x + 7.0;
        let by = ry + row_h - 5.0;
        ctx.FillRoundedRectangle(
            &to_rounded(BsRect {
                x: bx,
                y: by,
                w: bw,
                h: 2.5,
                radius: 1.25,
            }),
            &track_brush,
        );
        let bar_br = ctx.CreateSolidColorBrush(&to_d2d(*col, alpha), None)?;
        ctx.FillRoundedRectangle(
            &to_rounded(BsRect {
                x: bx,
                y: by,
                w: (bw * frac.clamp(0.06, 1.0)).max(3.0),
                h: 2.5,
                radius: 1.25,
            }),
            &bar_br,
        );
        let _ = lbl;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_vertical_tray_shard_contents(
    ctx: &ID2D1DeviceContext,
    factory: &ID2D1Factory1,
    fonts: &TextFormats,
    palette: &BsPalette,
    rect: &BsRect,
    entries: &[TrayIconEntry],
    icons: &[Option<ID2D1Bitmap1>],
    popover_open: bool,
    bar_pos: BarPosition,
    tray_icon_style: u32,
    button_style: u32,
    hover: Option<(f32, f32)>,
    alpha: f32,
    hit_map: &mut BarHitMap,
) -> windows::core::Result<()> {
    let text_primary = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let accent_brush = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha), None)?;

    let cx = rect.x + rect.w * 0.5;
    let chev_r = BsRect {
        x: cx - 13.0,
        y: rect.y + 7.0,
        w: 26.0,
        h: 24.0,
        radius: button_radius_for(button_style, 8.0, 24.0),
    };
    let chev_hov = hover
        .map(|(hx, hy)| rect_contains(chev_r, hx, hy))
        .unwrap_or(false);
    if popover_open || chev_hov {
        let cbg = ctx.CreateSolidColorBrush(
            &to_d2d(
                if popover_open {
                    palette.accent
                } else {
                    palette.text_primary
                },
                alpha * if popover_open { 0.28 } else { 0.14 },
            ),
            None,
        )?;
        ctx.FillRoundedRectangle(&to_rounded(chev_r), &cbg);
    }

    let icon_br = if popover_open {
        &accent_brush
    } else {
        &text_primary
    };
    let icx = chev_r.x + chev_r.w * 0.5;
    let icy = chev_r.y + chev_r.h * 0.5;
    match tray_icon_style {
        TRAY_ICON_DOTS => {
            for dx in [-5.0f32, 0.0, 5.0] {
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: icx + dx,
                            y: icy,
                        },
                        radiusX: 1.75,
                        radiusY: 1.75,
                    },
                    icon_br,
                );
            }
        }
        TRAY_ICON_GRID => {
            let sz = 3.8f32;
            let gap = 2.4f32;
            let half = (sz * 2.0 + gap) * 0.5;
            for gx in 0..2 {
                for gy in 0..2 {
                    ctx.FillRoundedRectangle(
                        &to_rounded(BsRect {
                            x: icx - half + (gx as f32) * (sz + gap),
                            y: icy - half + (gy as f32) * (sz + gap),
                            w: sz,
                            h: sz,
                            radius: 1.1,
                        }),
                        icon_br,
                    );
                }
            }
        }
        TRAY_ICON_MINIMAL => {
            ctx.FillRoundedRectangle(
                &to_rounded(BsRect {
                    x: icx - 1.5,
                    y: icy - 5.5,
                    w: 3.0,
                    h: 11.0,
                    radius: 1.5,
                }),
                icon_br,
            );
        }
        _ => {
            let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                ..Default::default()
            };
            let stroke: ID2D1StrokeStyle =
                ID2D1Factory::CreateStrokeStyle(factory, &stroke_props, None)?;
            // Points inward toward desktop (> for Left bar, < for Right bar), flips when open!
            let base_dir = if bar_pos == BarPosition::Left { 1.0f32 } else { -1.0f32 };
            let dir = if popover_open { -base_dir } else { base_dir };
            let geom = factory.CreatePathGeometry()?;
            let sink = geom.Open()?;
            sink.BeginFigure(
                D2D_POINT_2F {
                    x: icx - dir * 1.9,
                    y: icy - 4.2,
                },
                D2D1_FIGURE_BEGIN_HOLLOW,
            );
            sink.AddLine(D2D_POINT_2F {
                x: icx + dir * 2.3,
                y: icy,
            });
            sink.AddLine(D2D_POINT_2F {
                x: icx - dir * 1.9,
                y: icy + 4.2,
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            ctx.DrawGeometry(&geom, icon_br, 1.85, Some(&stroke));
        }
    }
    hit_map.tray_chevron_rect = Some(chev_r);

    let mut cy = chev_r.y + chev_r.h + 4.0;
    let max_y = rect.y + rect.h - 6.0;
    for (idx, entry) in entries.iter().enumerate() {
        if entry.placement != TrayPlacement::Pinned {
            continue;
        }
        if cy + 24.0 > max_y + 2.0 {
            break;
        }
        let slot = BsRect {
            x: cx - 13.0,
            y: cy,
            w: 26.0,
            h: 24.0,
            radius: button_radius_for(button_style, 7.0, 24.0),
        };
        let hov = hover
            .map(|(hx, hy)| rect_contains(slot, hx, hy))
            .unwrap_or(false);
        if hov {
            let hbg = ctx.CreateSolidColorBrush(
                &to_d2d(palette.text_primary, alpha * 0.16),
                None,
            )?;
            ctx.FillRoundedRectangle(&to_rounded(slot), &hbg);
        }
        if let Some(bmp) = icons.get(idx).and_then(|b| b.as_ref()) {
            let isz = 18.0;
            let ix = slot.x + (slot.w - isz) * 0.5;
            let iy = slot.y + (slot.h - isz) * 0.5;
            ctx.DrawBitmap(
                bmp,
                Some(&D2D_RECT_F {
                    left: ix,
                    top: iy,
                    right: ix + isz,
                    bottom: iy + isz,
                }),
                alpha,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                None,
            );
        } else {
            let ch = entry
                .label
                .chars()
                .next()
                .unwrap_or('•')
                .to_uppercase()
                .to_string();
            draw_text(ctx, &fonts.badge_small, &ch, to_rect(slot), &text_primary);
        }
        hit_map.tray_icon_hits.push(TrayIconHit {
            rect: slot,
            runtime_id: entry.runtime_id.clone(),
            pref_key: entry.pref_key.clone(),
            label: entry.label.clone(),
            placement: entry.placement,
        });
        cy += 26.0;
    }
    Ok(())
}

pub unsafe fn draw_text(
    ctx: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    text: &str,
    rect: D2D_RECT_F,
    brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
) {
    let wide = HSTRING::from(text);
    ctx.DrawText(
        wide.as_wide(),
        fmt,
        &rect,
        brush,
        D2D1_DRAW_TEXT_OPTIONS_CLIP,
        DWRITE_MEASURING_MODE_NATURAL,
    );
}

pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        s.chars().take(max_chars.saturating_sub(1)).collect::<String>() + "…"
    }
}
