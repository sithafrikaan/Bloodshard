#![allow(dead_code)]

use libloading::Library;
use std::ffi::CStr;
use std::os::raw::c_char;
use std::path::{Path, PathBuf};

pub const BS_ABI_VERSION: u32 = 4;

pub const BS_SPLIT_NONE: u32 = 0;
pub const BS_SPLIT_VERT_50_50: u32 = 1;
pub const BS_SPLIT_VERT_70_30: u32 = 2;
pub const BS_SPLIT_VERT_3_COL: u32 = 3;
pub const BS_SPLIT_ULTRAWIDE_25_50_25: u32 = 4;
pub const BS_SPLIT_HORIZ_TOP_BOTTOM: u32 = 5;
pub const BS_SPLIT_QUAD_2X2: u32 = 6;

pub const BS_WP_FIT_FILL: u32 = 0;
pub const BS_WP_FIT_FIT: u32 = 1;
pub const BS_WP_FIT_STRETCH: u32 = 2;
pub const BS_WP_FIT_CENTER: u32 = 3;
pub const BS_WP_FIT_TILE: u32 = 4;
pub const BS_WP_FIT_SPAN: u32 = 5;

pub const BS_BAR_BOTTOM: u32 = 0;
pub const BS_BAR_TOP: u32 = 1;

pub const BS_THEME_DARK: u32 = 0;
pub const BS_THEME_LIGHT: u32 = 1;

pub const BS_MOTION_SNAPPY: u32 = 0;
pub const BS_MOTION_SMOOTH: u32 = 1;
pub const BS_MOTION_CALM: u32 = 2;

pub const BS_MONITOR_PRIMARY: u32 = 0;
pub const BS_MONITOR_SPECIFIC: u32 = 1;
pub const BS_MONITOR_ALL: u32 = 2;

pub const BS_HOTKEY_ALT_SPACE: u32 = 0;
pub const BS_HOTKEY_CTRL_SPACE: u32 = 1;
pub const BS_HOTKEY_WIN_SPACE: u32 = 2;
pub const BS_HOTKEY_DISABLED: u32 = 3;

pub const BS_SEARCH_ANIM_MORPH: u32 = 0;
pub const BS_SEARCH_ANIM_CENTER_POP: u32 = 1;
pub const BS_SEARCH_ANIM_INSTANT: u32 = 2;

pub const BS_SHARD_APPS: u32 = 0;
pub const BS_SHARD_PILL: u32 = 1;
pub const BS_SHARD_TELEMETRY: u32 = 2;
pub const BS_SHARD_AI: u32 = 3;
pub const BS_SHARD_HOME_PANEL: u32 = 4;
pub const BS_SHARD_SEARCH: u32 = 5;
pub const BS_SHARD_TRAY: u32 = 6;
pub const BS_SHARD_COUNT: u32 = 7;

pub const BS_BUTTON_LEFT: u32 = 0;
pub const BS_BUTTON_RIGHT: u32 = 1;
pub const BS_BUTTON_MIDDLE: u32 = 2;

pub const BS_ALERT_NORMAL: u32 = 0;
pub const BS_ALERT_WARM: u32 = 1;
pub const BS_ALERT_HOT: u32 = 2;
pub const BS_ALERT_CRITICAL: u32 = 3;

pub const BS_CAT_ALL: i32 = -1;
pub const BS_CAT_GAME: u32 = 0;
pub const BS_CAT_APP: u32 = 1;
pub const BS_CAT_WINDOW: u32 = 2;
pub const BS_CAT_COMMAND: u32 = 3;

pub const BS_STUDIO_TAB_GLASS: u32 = 0;
pub const BS_STUDIO_TAB_DISPLAYS: u32 = 1;
pub const BS_STUDIO_TAB_MOTION: u32 = 2;
pub const BS_STUDIO_TAB_SHARDS: u32 = 3;
pub const BS_STUDIO_TAB_LAUNCHER: u32 = 4;
pub const BS_STUDIO_TAB_PROFILES: u32 = 5;
pub const BS_STUDIO_TAB_WALLPAPERS: u32 = 6;
pub const BS_STUDIO_TAB_COUNT: u32 = 7;

pub const BS_GUIDE_VERTICAL: u8 = 0;
pub const BS_GUIDE_HORIZONTAL: u8 = 1;

pub const BS_GUIDE_SHARD_EDGE: u8 = 0;
pub const BS_GUIDE_CENTERLINE: u8 = 1;
pub const BS_GUIDE_SCREEN_EDGE: u8 = 2;
pub const BS_GUIDE_FUSE_TARGET: u8 = 3;

pub const BS_PILL_EVENT_NONE: u8 = 0;
pub const BS_PILL_EVENT_AGENT_NOTICE: u8 = 1;
pub const BS_PILL_EVENT_SCREENSHOT_FLYIN: u8 = 2;
pub const BS_PILL_EVENT_AUDIO_TOAST: u8 = 3;

pub const BS_HOME_BTN_NONE: i32 = -1;
pub const BS_HOME_BTN_MEDIA_PREV: i32 = 0;
pub const BS_HOME_BTN_MEDIA_PLAY: i32 = 1;
pub const BS_HOME_BTN_MEDIA_NEXT: i32 = 2;
pub const BS_HOME_BTN_THEME: i32 = 3;
pub const BS_HOME_BTN_MOTION: i32 = 4;
pub const BS_HOME_BTN_CONFIG: i32 = 5;
pub const BS_HOME_BTN_QUIT: i32 = 6;
pub const BS_HOME_BTN_STUDIO: i32 = 7;

pub const BS_ACTION_NONE: u32 = 0;
pub const BS_ACTION_FOCUS_APP: u32 = 1;
pub const BS_ACTION_LAUNCH_APP: u32 = 2;
pub const BS_ACTION_MEDIA_PLAY_PAUSE: u32 = 3;
pub const BS_ACTION_MEDIA_PREV: u32 = 4;
pub const BS_ACTION_MEDIA_NEXT: u32 = 5;
pub const BS_ACTION_OPEN_CONFIG: u32 = 6;
pub const BS_ACTION_SAVE_CONFIG: u32 = 7;
pub const BS_ACTION_QUIT: u32 = 8;
pub const BS_ACTION_TOGGLE_MIC: u32 = 9;
pub const BS_ACTION_OPEN_LAUNCHER: u32 = 10;
pub const BS_ACTION_OPEN_STUDIO: u32 = 11;
pub const BS_ACTION_PIN_TOGGLE: u32 = 12;
pub const BS_ACTION_TOGGLE_EDIT_MODE: u32 = 13;
pub const BS_ACTION_APPLY_ACCENT: u32 = 14;

pub const BS_MAX_LAUNCHER_RESULTS: u32 = 12;
pub const BS_MAX_SNAP_GUIDES: u32 = 8;
pub const BS_AUDIO_BAR_COUNT: usize = 5;
pub const BS_NET_SPARKLINE_LEN: usize = 16;

pub type BsHandle = u64;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub radius: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BsPixelRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BsWindowSnapOut {
    pub rect: BsPixelRect,
    pub snapped_x: u8,
    pub snapped_y: u8,
    pub _pad0: u8,
    pub _pad1: u8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsConfig {
    pub bar_position: u32,
    pub theme: u32,
    pub motion_preset: u32,
    pub show_apps: u8,
    pub show_pill: u8,
    pub show_telemetry: u8,
    pub show_ai: u8,
    pub reduced_motion: u8,
    pub auto_hide_fullscreen: u8,
    pub _pad0: u8,
    pub _pad1: u8,
    pub bar_margin_px: f32,
    pub glass_opacity: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsConfigV2 {
    pub bar_position: u32,
    pub theme: u32,
    pub motion_preset: u32,
    pub show_apps: u8,
    pub show_pill: u8,
    pub show_telemetry: u8,
    pub show_ai: u8,
    pub reduced_motion: u8,
    pub auto_hide_fullscreen: u8,
    pub show_search_shard: u8,
    pub clock_24h: u8,

    pub accent_r: u8,
    pub accent_g: u8,
    pub accent_b: u8,
    pub use_wallpaper_accent: u8,
    pub glass_opacity: f32,
    pub wallpaper_tint_strength: f32,
    pub corner_radius: f32,
    pub border_glow: f32,

    pub monitor_mode: u32,
    pub target_monitor: u32,
    pub edge_margin: f32,
    pub horizontal_offset: f32,
    pub bar_scale: f32,
    pub shard_spacing: f32,

    pub custom_stiffness: f32,
    pub custom_damping: f32,
    pub hover_lift: f32,

    pub clock_show_seconds: u8,
    pub show_cpu: u8,
    pub show_ram: u8,
    pub show_gpu: u8,
    pub temp_warn_c: f32,
    pub temp_crit_c: f32,

    pub launcher_hotkey: u32,
    pub suppress_hotkey_in_game: u8,
    pub auto_hide_in_fullscreen_game: u8,
    pub index_games: u8,
    pub index_apps: u8,
    pub index_windows: u8,
    pub index_commands: u8,
    pub _pad0: u8,
    pub _pad1: u8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsConfigV3 {
    pub bar_position: u32,
    pub theme: u32,
    pub motion_preset: u32,
    pub show_apps: u8,
    pub show_pill: u8,
    pub show_telemetry: u8,
    pub show_ai: u8,
    pub reduced_motion: u8,
    pub auto_hide_fullscreen: u8,
    pub show_search_shard: u8,
    pub clock_24h: u8,

    pub accent_r: u8,
    pub accent_g: u8,
    pub accent_b: u8,
    pub use_wallpaper_accent: u8,
    pub glass_opacity: f32,
    pub wallpaper_tint_strength: f32,
    pub corner_radius: f32,
    pub border_glow: f32,

    pub monitor_mode: u32,
    pub target_monitor: u32,
    pub edge_margin: f32,
    pub horizontal_offset: f32,
    pub bar_scale: f32,
    pub shard_spacing: f32,

    pub custom_stiffness: f32,
    pub custom_damping: f32,
    pub hover_lift: f32,

    pub clock_show_seconds: u8,
    pub show_cpu: u8,
    pub show_ram: u8,
    pub show_gpu: u8,
    pub temp_warn_c: f32,
    pub temp_crit_c: f32,

    pub launcher_hotkey: u32,
    pub suppress_hotkey_in_game: u8,
    pub auto_hide_in_fullscreen_game: u8,
    pub index_games: u8,
    pub index_apps: u8,
    pub index_windows: u8,
    pub index_commands: u8,

    pub search_morph_anim: u8,
    pub audio_reactive_pill: u8,
    pub thermal_pulse_glow: u8,
    pub show_network_stats: u8,
    pub auto_switch_profiles: u8,
    pub single_monitor_prtsc: u8,
    pub screenshot_flyin_enabled: u8,
    pub edit_mode_snap: u8,
    pub _pad0: u8,
    pub _pad1: u8,
    pub edit_mode_snap_px: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsScreenMetrics {
    pub work_width: f32,
    pub work_height: f32,
    pub dpi_scale: f32,
    pub taskbar_inset: f32,
    pub fullscreen_active: u8,
    pub _pad0: u8,
    pub _pad1: u8,
    pub _pad2: u8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsTelemetryIn {
    pub cpu_pct: f32,
    pub ram_pct: f32,
    pub gpu_pct: f32,
    pub cpu_temp_c: f32,
    pub gpu_temp_c: f32,
    pub net_down_mbps: f32,
    pub net_up_mbps: f32,
    pub gpu_available: u8,
    pub temp_available: u8,
    pub _pad0: u8,
    pub _pad1: u8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsMediaIn {
    pub has_session: u8,
    pub is_playing: u8,
    pub mic_muted: u8,
    pub volume_pct: u8,
    pub progress: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsAiLimitsIn {
    pub available: u8,
    pub _pad0: u8,
    pub _pad1: u8,
    pub _pad2: u8,
    pub used_ratio: f32,
    pub remaining_mins: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsAppItemIn {
    pub app_id: u64,
    pub is_running: u8,
    pub is_focused: u8,
    pub is_pinned: u8,
    pub has_alert: u8,
    pub _pad0: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsPalette {
    pub glass_fill: BsColor,
    pub glass_fill_hover: BsColor,
    pub glass_border: BsColor,
    pub panel_fill: BsColor,
    pub text_primary: BsColor,
    pub text_secondary: BsColor,
    pub accent: BsColor,
    pub accent_glow: BsColor,
    pub shadow: BsColor,
    pub ok_color: BsColor,
    pub warn_color: BsColor,
    pub crit_color: BsColor,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsShardRender {
    pub rect: BsRect,
    pub fill: BsColor,
    pub border: BsColor,
    pub opacity: f32,
    pub elevation: f32,
    pub hover_t: f32,
    pub visible: u8,
    pub hovered: u8,
    pub active: u8,
    pub _pad0: u8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsAppItemRender {
    pub app_id: u64,
    pub rect: BsRect,
    pub offset_y: f32,
    pub scale: f32,
    pub hover_t: f32,
    pub press_t: f32,
    pub indicator_width: f32,
    pub indicator_color: BsColor,
    pub is_running: u8,
    pub is_focused: u8,
    pub is_pinned: u8,
    pub is_hovered: u8,
    pub _pad0: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsPillRender {
    pub pill_rect: BsRect,
    pub panel_rect: BsRect,
    pub open_t: f32,
    pub is_open: u8,
    pub has_media: u8,
    pub is_playing: u8,
    pub mic_muted: u8,
    pub media_progress: f32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub theme: u32,
    pub motion_preset: u32,
    pub btn_media_prev: BsRect,
    pub btn_media_play_pause: BsRect,
    pub btn_media_next: BsRect,
    pub btn_theme_toggle: BsRect,
    pub btn_motion_cycle: BsRect,
    pub btn_open_config: BsRect,
    pub btn_quit: BsRect,
    pub btn_open_studio: BsRect,
    pub hovered_button: i32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsTelemetryRender {
    pub cpu_pct: f32,
    pub ram_pct: f32,
    pub gpu_pct: f32,
    pub cpu_temp_c: f32,
    pub gpu_temp_c: f32,
    pub max_temp_c: f32,
    pub alert_level: u32,
    pub cpu_color: BsColor,
    pub ram_color: BsColor,
    pub gpu_color: BsColor,
    pub temp_color: BsColor,
    pub gpu_available: u8,
    pub temp_available: u8,
    pub _pad0: u8,
    pub _pad1: u8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsAiRender {
    pub ring_progress: f32,
    pub ring_color: BsColor,
    pub track_color: BsColor,
    pub remaining_mins: u32,
    pub alert_level: u32,
    pub available: u8,
    pub visible: u8,
    pub _pad0: u8,
    pub _pad1: u8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsSurfaceBounds {
    pub surface_width: f32,
    pub surface_height: f32,
    pub bar_y: f32,
    pub bar_height: f32,
    pub visible_opacity: f32,
    pub bar_hide_offset: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsAction {
    pub kind: u32,
    pub _pad0: u32,
    pub payload_u64: u64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsLauncherState {
    pub open: u8,
    pub has_calc_result: u8,
    pub _pad0: u8,
    pub _pad1: u8,
    pub open_progress: f32,
    pub selected_index: u32,
    pub result_count: u32,
    pub category_filter: i32,
    pub total_items: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsLauncherHit {
    pub item_id: u64,
    pub title_match_mask: u64,
    pub score: i32,
    pub category: u8,
    pub pinned: u8,
    pub _pad0: u8,
    pub _pad1: u8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsStudioState {
    pub open: u8,
    pub _pad0: u8,
    pub _pad1: u8,
    pub _pad2: u8,
    pub open_progress: f32,
    pub active_tab: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsShardLayoutOverride {
    pub shard_id: u32,
    pub monitor_index: u32,
    pub x: f32,
    pub y: f32,
    pub fused_group: i32,
    pub has_custom_pos: u8,
    pub _pad: [u8; 3],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsSnapGuide {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    pub orientation: u8,
    pub kind: u8,
    pub _pad: [u8; 2],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsEditState {
    pub active: u8,
    pub dragging: u8,
    pub snap_enabled: u8,
    pub _pad0: u8,
    pub selected_shard: i32,
    pub guide_count: u32,
    pub drag_x: f32,
    pub drag_y: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsAudioInput {
    pub master_vol: f32,
    pub audio_peak: f32,
    pub mic_muted: u8,
    pub solo_comms_active: u8,
    pub device_count: u8,
    pub session_count: u8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsAudioRender {
    pub bars: [f32; BS_AUDIO_BAR_COUNT],
    pub rim_glow: f32,
    pub mic_muted: u8,
    pub solo_comms_active: u8,
    pub reactive_active: u8,
    pub _pad0: u8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsNetworkRender {
    pub ping_ms: f32,
    pub down_mbps: f32,
    pub up_mbps: f32,
    pub sparkline: [f32; BS_NET_SPARKLINE_LEN],
    pub sample_count: u32,
    pub thermal_pulse: f32,
    pub online: u8,
    pub _pad: [u8; 3],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsColorPreview {
    pub valid: u8,
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub h: f32,
    pub s: f32,
    pub l: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct BsPillEventState {
    pub active: u8,
    pub kind: u8,
    pub accent_r: u8,
    pub accent_g: u8,
    pub accent_b: u8,
    pub _pad: [u8; 3],
    pub expand_progress: f32,
    pub remaining_secs: f32,
}

// Compile-time ABI v3 layout verification matching abi/bloodshard_abi.h (all 29 structs)
const _: () = {
    assert!(std::mem::size_of::<BsColor>() == 16);
    assert!(std::mem::size_of::<BsRect>() == 20);
    assert!(std::mem::size_of::<BsConfig>() == 28);
    assert!(std::mem::size_of::<BsConfigV2>() == 100);
    assert!(std::mem::size_of::<BsConfigV3>() == 112);
    assert!(std::mem::size_of::<BsScreenMetrics>() == 20);
    assert!(std::mem::size_of::<BsTelemetryIn>() == 32);
    assert!(std::mem::size_of::<BsMediaIn>() == 8);
    assert!(std::mem::size_of::<BsAiLimitsIn>() == 12);
    assert!(std::mem::size_of::<BsAppItemIn>() == 16);
    assert!(std::mem::size_of::<BsPalette>() == 192);
    assert!(std::mem::size_of::<BsShardRender>() == 68);
    assert!(std::mem::size_of::<BsAppItemRender>() == 72);
    assert!(std::mem::size_of::<BsPillRender>() == 236);
    assert!(std::mem::size_of::<BsTelemetryRender>() == 96);
    assert!(std::mem::size_of::<BsAiRender>() == 48);
    assert!(std::mem::size_of::<BsSurfaceBounds>() == 24);
    assert!(std::mem::size_of::<BsAction>() == 16);
    assert!(std::mem::size_of::<BsLauncherState>() == 24);
    assert!(std::mem::size_of::<BsLauncherHit>() == 24);
    assert!(std::mem::size_of::<BsStudioState>() == 12);
    assert!(std::mem::size_of::<BsShardLayoutOverride>() == 24);
    assert!(std::mem::size_of::<BsSnapGuide>() == 20);
    assert!(std::mem::size_of::<BsEditState>() == 20);
    assert!(std::mem::size_of::<BsAudioInput>() == 12);
    assert!(std::mem::size_of::<BsAudioRender>() == 28);
    assert!(std::mem::size_of::<BsNetworkRender>() == 88);
    assert!(std::mem::size_of::<BsColorPreview>() == 16);
    assert!(std::mem::size_of::<BsPillEventState>() == 16);
};

#[derive(Clone, Copy)]
struct CoreFns {
    bs_abi_version: unsafe extern "C" fn() -> u32,
    bs_init: unsafe extern "C" fn() -> BsHandle,
    bs_shutdown: unsafe extern "C" fn(BsHandle),
    bs_tick: unsafe extern "C" fn(BsHandle, f32) -> i32,
    bs_is_animating: unsafe extern "C" fn(BsHandle) -> i32,

    bs_set_config: unsafe extern "C" fn(BsHandle, *const BsConfig) -> i32,
    bs_get_config: unsafe extern "C" fn(BsHandle, *mut BsConfig) -> i32,
    bs_load_config_toml: unsafe extern "C" fn(BsHandle, *const u8, usize) -> i32,
    bs_serialize_config_toml: unsafe extern "C" fn(BsHandle, *mut u8, usize) -> u32,

    bs_set_config_v2: unsafe extern "C" fn(BsHandle, *const BsConfigV2) -> i32,
    bs_get_config_v2: unsafe extern "C" fn(BsHandle, *mut BsConfigV2) -> i32,
    bs_reset_config: unsafe extern "C" fn(BsHandle) -> i32,
    bs_parse_toml_config_v2: unsafe extern "C" fn(BsHandle, *const u8, usize) -> i32,
    bs_serialize_toml_config_v2: unsafe extern "C" fn(BsHandle, *mut u8, usize) -> u32,

    bs_set_config_v3: unsafe extern "C" fn(BsHandle, *const BsConfigV3) -> i32,
    bs_get_config_v3: unsafe extern "C" fn(BsHandle, *mut BsConfigV3) -> i32,
    bs_parse_toml_config_v3: unsafe extern "C" fn(BsHandle, *const u8, usize) -> i32,
    bs_serialize_toml_config_v3: unsafe extern "C" fn(BsHandle, *mut u8, usize) -> u32,

    bs_set_wallpaper_rgb: unsafe extern "C" fn(BsHandle, u8, u8, u8) -> i32,
    bs_set_screen_metrics: unsafe extern "C" fn(BsHandle, *const BsScreenMetrics) -> i32,

    bs_set_game_state: unsafe extern "C" fn(BsHandle, u8, u8) -> i32,
    bs_should_suppress_hotkey: unsafe extern "C" fn(BsHandle) -> u8,

    bs_set_clock: unsafe extern "C" fn(BsHandle, u32, u32, u32, u32, u32, u32) -> i32,
    bs_set_telemetry: unsafe extern "C" fn(BsHandle, *const BsTelemetryIn) -> i32,
    bs_set_media: unsafe extern "C" fn(BsHandle, *const BsMediaIn) -> i32,
    bs_set_ai_limits: unsafe extern "C" fn(BsHandle, *const BsAiLimitsIn) -> i32,
    bs_set_app_count: unsafe extern "C" fn(BsHandle, u32) -> i32,
    bs_set_app_item: unsafe extern "C" fn(BsHandle, u32, *const BsAppItemIn) -> i32,
    bs_set_tray_state: unsafe extern "C" fn(BsHandle, u8, f32) -> i32,

    bs_set_audio_state: unsafe extern "C" fn(BsHandle, *const BsAudioInput) -> i32,
    bs_get_audio_render: unsafe extern "C" fn(BsHandle, *mut BsAudioRender) -> i32,

    bs_set_network_stats: unsafe extern "C" fn(BsHandle, f32, f32, f32, u8) -> i32,
    bs_get_network_render: unsafe extern "C" fn(BsHandle, *mut BsNetworkRender) -> i32,

    bs_hit_test: unsafe extern "C" fn(BsHandle, f32, f32) -> i32,
    bs_on_pointer_move: unsafe extern "C" fn(BsHandle, f32, f32) -> i32,
    bs_on_pointer_down: unsafe extern "C" fn(BsHandle, f32, f32, u32) -> i32,
    bs_on_pointer_up: unsafe extern "C" fn(BsHandle, f32, f32, u32) -> i32,
    bs_on_pointer_leave: unsafe extern "C" fn(BsHandle) -> i32,
    bs_toggle_pill: unsafe extern "C" fn(BsHandle) -> i32,
    bs_cycle_theme: unsafe extern "C" fn(BsHandle) -> i32,
    bs_cycle_motion: unsafe extern "C" fn(BsHandle) -> i32,

    bs_get_surface_bounds: unsafe extern "C" fn(BsHandle, *mut BsSurfaceBounds) -> i32,
    bs_get_palette: unsafe extern "C" fn(BsHandle, *mut BsPalette) -> i32,
    bs_get_shard: unsafe extern "C" fn(BsHandle, u32, *mut BsShardRender) -> i32,
    bs_get_app_count: unsafe extern "C" fn(BsHandle) -> u32,
    bs_get_app_item: unsafe extern "C" fn(BsHandle, u32, *mut BsAppItemRender) -> i32,
    bs_get_pill: unsafe extern "C" fn(BsHandle, *mut BsPillRender) -> i32,
    bs_get_telemetry: unsafe extern "C" fn(BsHandle, *mut BsTelemetryRender) -> i32,
    bs_get_ai: unsafe extern "C" fn(BsHandle, *mut BsAiRender) -> i32,
    bs_poll_action: unsafe extern "C" fn(BsHandle, *mut BsAction) -> i32,

    bs_launcher_clear_items: unsafe extern "C" fn(BsHandle) -> i32,
    bs_launcher_add_item:
        unsafe extern "C" fn(BsHandle, u64, u32, u8, *const u8, usize, *const u8, usize) -> i32,
    bs_launcher_set_open: unsafe extern "C" fn(BsHandle, u8) -> i32,
    bs_launcher_set_category_filter: unsafe extern "C" fn(BsHandle, i32) -> i32,
    bs_launcher_set_query: unsafe extern "C" fn(BsHandle, *const u8, usize) -> i32,
    bs_launcher_move_selection: unsafe extern "C" fn(BsHandle, i32) -> i32,
    bs_launcher_set_selection: unsafe extern "C" fn(BsHandle, u32) -> i32,
    bs_launcher_get_state: unsafe extern "C" fn(BsHandle, *mut BsLauncherState) -> i32,
    bs_launcher_get_result: unsafe extern "C" fn(BsHandle, u32, *mut BsLauncherHit) -> i32,
    bs_launcher_get_calc_preview: unsafe extern "C" fn(BsHandle, *mut u8, usize) -> u32,

    bs_launcher_record_launch: unsafe extern "C" fn(BsHandle, u64) -> i32,
    bs_launcher_get_color_preview: unsafe extern "C" fn(BsHandle, *mut BsColorPreview) -> i32,
    bs_launcher_set_origin_rect: unsafe extern "C" fn(BsHandle, f32, f32, f32, f32) -> i32,
    bs_launcher_get_morph_rect: unsafe extern "C" fn(
        BsHandle,
        f32,
        f32,
        f32,
        f32,
        *mut BsRect,
        *mut f32,
        *mut f32,
    ) -> i32,

    bs_studio_set_open: unsafe extern "C" fn(BsHandle, u8) -> i32,
    bs_studio_set_tab: unsafe extern "C" fn(BsHandle, u32) -> i32,
    bs_studio_get_state: unsafe extern "C" fn(BsHandle, *mut BsStudioState) -> i32,

    bs_edit_set_active: unsafe extern "C" fn(BsHandle, u8) -> i32,
    bs_edit_get_state: unsafe extern "C" fn(BsHandle, *mut BsEditState) -> i32,
    bs_edit_select_shard: unsafe extern "C" fn(BsHandle, i32) -> i32,
    bs_edit_begin_drag: unsafe extern "C" fn(BsHandle, u32, f32, f32) -> i32,
    bs_edit_drag_to: unsafe extern "C" fn(BsHandle, f32, f32, u8) -> i32,
    bs_edit_end_drag: unsafe extern "C" fn(BsHandle) -> i32,
    bs_edit_nudge: unsafe extern "C" fn(BsHandle, f32, f32) -> i32,
    bs_edit_reset_layout: unsafe extern "C" fn(BsHandle) -> i32,
    bs_edit_get_shard_override: unsafe extern "C" fn(BsHandle, u32, *mut BsShardLayoutOverride) -> i32,
    bs_edit_set_shard_override: unsafe extern "C" fn(BsHandle, *const BsShardLayoutOverride) -> i32,
    bs_edit_get_guide: unsafe extern "C" fn(BsHandle, u32, *mut BsSnapGuide) -> i32,

    bs_pill_push_event: unsafe extern "C" fn(BsHandle, u8, f32, u8, u8, u8) -> i32,
    bs_pill_clear_event: unsafe extern "C" fn(BsHandle) -> i32,
    bs_pill_get_event_state: unsafe extern "C" fn(BsHandle, *mut BsPillEventState) -> i32,

    bs_display_zone_count: unsafe extern "C" fn(u32) -> u32,
    bs_display_get_zone:
        unsafe extern "C" fn(*const BsPixelRect, u32, i32, u32, i32, u32, *mut BsPixelRect) -> i32,
    bs_display_solve_snap: unsafe extern "C" fn(
        *const BsPixelRect,
        *const BsPixelRect,
        u32,
        i32,
        u32,
        i32,
        i32,
        u8,
        u8,
        *mut BsWindowSnapOut,
    ) -> i32,
    bs_display_cycle_zone: unsafe extern "C" fn(
        *const BsPixelRect,
        *const BsPixelRect,
        u32,
        i32,
        u32,
        i32,
        i32,
        *mut BsPixelRect,
    ) -> i32,
    bs_wallpaper_compute_rect:
        unsafe extern "C" fn(i32, i32, i32, i32, u32, i32, i32, i32, *mut BsPixelRect) -> i32,
    bs_trigger_matches: unsafe extern "C" fn(
        *const u8,
        usize,
        *const u8,
        usize,
        *const u8,
        usize,
        *const u8,
        usize,
    ) -> u8,
    bs_clip_should_exclude: unsafe extern "C" fn(*const u8, usize, *const u8, usize) -> u8,
    bs_clip_classify: unsafe extern "C" fn(*const u8, usize) -> u32,
    bs_clip_transform: unsafe extern "C" fn(*const u8, usize, u32, *mut u8, usize) -> u32,
    bs_eval_answer:
        unsafe extern "C" fn(*const u8, usize, i32, i32, i32, i32, i32, *mut u8, usize) -> u32,
    bs_eval_devtool:
        unsafe extern "C" fn(*const u8, usize, i64, u64, u64, *mut u8, usize) -> u32,

    blood_last_trap_code: Option<unsafe extern "C" fn() -> i32>,
    blood_last_trap_msg: Option<unsafe extern "C" fn() -> *const c_char>,
}

pub struct BloodCore {
    fns: CoreFns,
    handle: BsHandle,
    dll_path: PathBuf,
}

impl BloodCore {
    pub fn load() -> Result<Self, String> {
        let candidates = candidate_dll_paths();
        let mut last_err = String::new();
        let mut loaded: Option<(Library, PathBuf)> = None;

        for path in &candidates {
            if !path.exists() {
                continue;
            }
            match unsafe { Library::new(path) } {
                Ok(lib) => {
                    loaded = Some((lib, path.clone()));
                    break;
                }
                Err(e) => {
                    last_err = format!("Failed to load {}: {}", path.display(), e);
                }
            }
        }

        if loaded.is_none() {
            match unsafe { Library::new("bloodshard_core.dll") } {
                Ok(lib) => {
                    loaded = Some((lib, PathBuf::from("bloodshard_core.dll")));
                }
                Err(e) => {
                    if last_err.is_empty() {
                        last_err = format!("Could not find bloodshard_core.dll ({e})");
                    }
                }
            }
        }

        let (lib, dll_path) = loaded.ok_or_else(|| {
            let searched: Vec<String> = candidates.iter().map(|p| p.display().to_string()).collect();
            format!("{last_err}\nSearched:\n  {}", searched.join("\n  "))
        })?;

        // CRITICAL (Blood 0.0.23 Windows cdylib lifetime rule):
        // Keep bloodshard_core.dll mapped until process exit to avoid exit-hook fault.
        let lib: &'static Library = Box::leak(Box::new(lib));

        unsafe {
            let fns = CoreFns {
                bs_abi_version: *lib.get(b"bs_abi_version\0").map_err(sym_err)?,
                bs_init: *lib.get(b"bs_init\0").map_err(sym_err)?,
                bs_shutdown: *lib.get(b"bs_shutdown\0").map_err(sym_err)?,
                bs_tick: *lib.get(b"bs_tick\0").map_err(sym_err)?,
                bs_is_animating: *lib.get(b"bs_is_animating\0").map_err(sym_err)?,

                bs_set_config: *lib.get(b"bs_set_config\0").map_err(sym_err)?,
                bs_get_config: *lib.get(b"bs_get_config\0").map_err(sym_err)?,
                bs_load_config_toml: *lib.get(b"bs_load_config_toml\0").map_err(sym_err)?,
                bs_serialize_config_toml: *lib.get(b"bs_serialize_config_toml\0").map_err(sym_err)?,

                bs_set_config_v2: *lib.get(b"bs_set_config_v2\0").map_err(sym_err)?,
                bs_get_config_v2: *lib.get(b"bs_get_config_v2\0").map_err(sym_err)?,
                bs_reset_config: *lib.get(b"bs_reset_config\0").map_err(sym_err)?,
                bs_parse_toml_config_v2: *lib.get(b"bs_parse_toml_config_v2\0").map_err(sym_err)?,
                bs_serialize_toml_config_v2: *lib
                    .get(b"bs_serialize_toml_config_v2\0")
                    .map_err(sym_err)?,

                bs_set_config_v3: *lib.get(b"bs_set_config_v3\0").map_err(sym_err)?,
                bs_get_config_v3: *lib.get(b"bs_get_config_v3\0").map_err(sym_err)?,
                bs_parse_toml_config_v3: *lib.get(b"bs_parse_toml_config_v3\0").map_err(sym_err)?,
                bs_serialize_toml_config_v3: *lib
                    .get(b"bs_serialize_toml_config_v3\0")
                    .map_err(sym_err)?,

                bs_set_wallpaper_rgb: *lib.get(b"bs_set_wallpaper_rgb\0").map_err(sym_err)?,
                bs_set_screen_metrics: *lib.get(b"bs_set_screen_metrics\0").map_err(sym_err)?,

                bs_set_game_state: *lib.get(b"bs_set_game_state\0").map_err(sym_err)?,
                bs_should_suppress_hotkey: *lib
                    .get(b"bs_should_suppress_hotkey\0")
                    .map_err(sym_err)?,

                bs_set_clock: *lib.get(b"bs_set_clock\0").map_err(sym_err)?,
                bs_set_telemetry: *lib.get(b"bs_set_telemetry\0").map_err(sym_err)?,
                bs_set_media: *lib.get(b"bs_set_media\0").map_err(sym_err)?,
                bs_set_ai_limits: *lib.get(b"bs_set_ai_limits\0").map_err(sym_err)?,
                bs_set_app_count: *lib.get(b"bs_set_app_count\0").map_err(sym_err)?,
                bs_set_app_item: *lib.get(b"bs_set_app_item\0").map_err(sym_err)?,
                bs_set_tray_state: *lib.get(b"bs_set_tray_state\0").map_err(sym_err)?,

                bs_set_audio_state: *lib.get(b"bs_set_audio_state\0").map_err(sym_err)?,
                bs_get_audio_render: *lib.get(b"bs_get_audio_render\0").map_err(sym_err)?,

                bs_set_network_stats: *lib.get(b"bs_set_network_stats\0").map_err(sym_err)?,
                bs_get_network_render: *lib.get(b"bs_get_network_render\0").map_err(sym_err)?,

                bs_hit_test: *lib.get(b"bs_hit_test\0").map_err(sym_err)?,
                bs_on_pointer_move: *lib.get(b"bs_on_pointer_move\0").map_err(sym_err)?,
                bs_on_pointer_down: *lib.get(b"bs_on_pointer_down\0").map_err(sym_err)?,
                bs_on_pointer_up: *lib.get(b"bs_on_pointer_up\0").map_err(sym_err)?,
                bs_on_pointer_leave: *lib.get(b"bs_on_pointer_leave\0").map_err(sym_err)?,
                bs_toggle_pill: *lib.get(b"bs_toggle_pill\0").map_err(sym_err)?,
                bs_cycle_theme: *lib.get(b"bs_cycle_theme\0").map_err(sym_err)?,
                bs_cycle_motion: *lib.get(b"bs_cycle_motion\0").map_err(sym_err)?,

                bs_get_surface_bounds: *lib.get(b"bs_get_surface_bounds\0").map_err(sym_err)?,
                bs_get_palette: *lib.get(b"bs_get_palette\0").map_err(sym_err)?,
                bs_get_shard: *lib.get(b"bs_get_shard\0").map_err(sym_err)?,
                bs_get_app_count: *lib.get(b"bs_get_app_count\0").map_err(sym_err)?,
                bs_get_app_item: *lib.get(b"bs_get_app_item\0").map_err(sym_err)?,
                bs_get_pill: *lib.get(b"bs_get_pill\0").map_err(sym_err)?,
                bs_get_telemetry: *lib.get(b"bs_get_telemetry\0").map_err(sym_err)?,
                bs_get_ai: *lib.get(b"bs_get_ai\0").map_err(sym_err)?,
                bs_poll_action: *lib.get(b"bs_poll_action\0").map_err(sym_err)?,

                bs_launcher_clear_items: *lib.get(b"bs_launcher_clear_items\0").map_err(sym_err)?,
                bs_launcher_add_item: *lib.get(b"bs_launcher_add_item\0").map_err(sym_err)?,
                bs_launcher_set_open: *lib.get(b"bs_launcher_set_open\0").map_err(sym_err)?,
                bs_launcher_set_category_filter: *lib
                    .get(b"bs_launcher_set_category_filter\0")
                    .map_err(sym_err)?,
                bs_launcher_set_query: *lib.get(b"bs_launcher_set_query\0").map_err(sym_err)?,
                bs_launcher_move_selection: *lib
                    .get(b"bs_launcher_move_selection\0")
                    .map_err(sym_err)?,
                bs_launcher_set_selection: *lib
                    .get(b"bs_launcher_set_selection\0")
                    .map_err(sym_err)?,
                bs_launcher_get_state: *lib.get(b"bs_launcher_get_state\0").map_err(sym_err)?,
                bs_launcher_get_result: *lib.get(b"bs_launcher_get_result\0").map_err(sym_err)?,
                bs_launcher_get_calc_preview: *lib
                    .get(b"bs_launcher_get_calc_preview\0")
                    .map_err(sym_err)?,

                bs_launcher_record_launch: *lib
                    .get(b"bs_launcher_record_launch\0")
                    .map_err(sym_err)?,
                bs_launcher_get_color_preview: *lib
                    .get(b"bs_launcher_get_color_preview\0")
                    .map_err(sym_err)?,
                bs_launcher_set_origin_rect: *lib
                    .get(b"bs_launcher_set_origin_rect\0")
                    .map_err(sym_err)?,
                bs_launcher_get_morph_rect: *lib
                    .get(b"bs_launcher_get_morph_rect\0")
                    .map_err(sym_err)?,

                bs_studio_set_open: *lib.get(b"bs_studio_set_open\0").map_err(sym_err)?,
                bs_studio_set_tab: *lib.get(b"bs_studio_set_tab\0").map_err(sym_err)?,
                bs_studio_get_state: *lib.get(b"bs_studio_get_state\0").map_err(sym_err)?,

                bs_edit_set_active: *lib.get(b"bs_edit_set_active\0").map_err(sym_err)?,
                bs_edit_get_state: *lib.get(b"bs_edit_get_state\0").map_err(sym_err)?,
                bs_edit_select_shard: *lib.get(b"bs_edit_select_shard\0").map_err(sym_err)?,
                bs_edit_begin_drag: *lib.get(b"bs_edit_begin_drag\0").map_err(sym_err)?,
                bs_edit_drag_to: *lib.get(b"bs_edit_drag_to\0").map_err(sym_err)?,
                bs_edit_end_drag: *lib.get(b"bs_edit_end_drag\0").map_err(sym_err)?,
                bs_edit_nudge: *lib.get(b"bs_edit_nudge\0").map_err(sym_err)?,
                bs_edit_reset_layout: *lib.get(b"bs_edit_reset_layout\0").map_err(sym_err)?,
                bs_edit_get_shard_override: *lib
                    .get(b"bs_edit_get_shard_override\0")
                    .map_err(sym_err)?,
                bs_edit_set_shard_override: *lib
                    .get(b"bs_edit_set_shard_override\0")
                    .map_err(sym_err)?,
                bs_edit_get_guide: *lib.get(b"bs_edit_get_guide\0").map_err(sym_err)?,

                bs_pill_push_event: *lib.get(b"bs_pill_push_event\0").map_err(sym_err)?,
                bs_pill_clear_event: *lib.get(b"bs_pill_clear_event\0").map_err(sym_err)?,
                bs_pill_get_event_state: *lib.get(b"bs_pill_get_event_state\0").map_err(sym_err)?,

                bs_display_zone_count: *lib.get(b"bs_display_zone_count\0").map_err(sym_err)?,
                bs_display_get_zone: *lib.get(b"bs_display_get_zone\0").map_err(sym_err)?,
                bs_display_solve_snap: *lib.get(b"bs_display_solve_snap\0").map_err(sym_err)?,
                bs_display_cycle_zone: *lib.get(b"bs_display_cycle_zone\0").map_err(sym_err)?,
                bs_wallpaper_compute_rect: *lib
                    .get(b"bs_wallpaper_compute_rect\0")
                    .map_err(sym_err)?,
                bs_trigger_matches: *lib.get(b"bs_trigger_matches\0").map_err(sym_err)?,
                bs_clip_should_exclude: *lib.get(b"bs_clip_should_exclude\0").map_err(sym_err)?,
                bs_clip_classify: *lib.get(b"bs_clip_classify\0").map_err(sym_err)?,
                bs_clip_transform: *lib.get(b"bs_clip_transform\0").map_err(sym_err)?,
                bs_eval_answer: *lib.get(b"bs_eval_answer\0").map_err(sym_err)?,
                bs_eval_devtool: *lib.get(b"bs_eval_devtool\0").map_err(sym_err)?,

                blood_last_trap_code: lib.get(b"blood_last_trap_code\0").ok().map(|s| *s),
                blood_last_trap_msg: lib.get(b"blood_last_trap_msg\0").ok().map(|s| *s),
            };

            let ver = (fns.bs_abi_version)();
            if ver != BS_ABI_VERSION {
                return Err(format!(
                    "bloodshard_core.dll ABI mismatch: expected v{BS_ABI_VERSION}, got v{ver}"
                ));
            }

            let handle = (fns.bs_init)();
            if handle == 0 {
                return Err("bs_init() returned null handle (0)".to_string());
            }

            Ok(Self {
                fns,
                handle,
                dll_path,
            })
        }
    }

    pub fn dll_path(&self) -> &Path {
        &self.dll_path
    }

    /// Creates an independent BloodCore state instance sharing the already-loaded DLL.
    pub fn spawn_sibling(&self) -> Result<Self, String> {
        let handle = unsafe { (self.fns.bs_init)() };
        if handle == 0 {
            return Err("bs_init() returned null handle for sibling instance".to_string());
        }
        Ok(Self {
            fns: self.fns,
            handle,
            dll_path: self.dll_path.clone(),
        })
    }

    pub fn last_trap(&self) -> Option<(i32, String)> {
        unsafe {
            let code = self.fns.blood_last_trap_code.map(|f| f()).unwrap_or(0);
            if code == 0 {
                return None;
            }
            let msg = self
                .fns
                .blood_last_trap_msg
                .map(|f| {
                    let ptr = f();
                    if ptr.is_null() {
                        String::new()
                    } else {
                        CStr::from_ptr(ptr).to_string_lossy().into_owned()
                    }
                })
                .unwrap_or_default();
            Some((code, msg))
        }
    }

    pub fn tick(&self, dt_secs: f32) -> bool {
        unsafe { (self.fns.bs_tick)(self.handle, dt_secs) != 0 }
    }

    pub fn is_animating(&self) -> bool {
        unsafe { (self.fns.bs_is_animating)(self.handle) != 0 }
    }

    pub fn set_config(&self, cfg: &BsConfig) -> bool {
        unsafe { (self.fns.bs_set_config)(self.handle, cfg) != 0 }
    }

    pub fn get_config(&self) -> Option<BsConfig> {
        let mut out = BsConfig::default();
        let ok = unsafe { (self.fns.bs_get_config)(self.handle, &mut out) != 0 };
        ok.then_some(out)
    }

    pub fn set_config_v2(&self, cfg: &BsConfigV2) -> bool {
        unsafe { (self.fns.bs_set_config_v2)(self.handle, cfg) != 0 }
    }

    pub fn get_config_v2(&self) -> Option<BsConfigV2> {
        let mut out = BsConfigV2::default();
        let ok = unsafe { (self.fns.bs_get_config_v2)(self.handle, &mut out) != 0 };
        ok.then_some(out)
    }

    pub fn set_config_v3(&self, cfg: &BsConfigV3) -> bool {
        unsafe { (self.fns.bs_set_config_v3)(self.handle, cfg) != 0 }
    }

    pub fn get_config_v3(&self) -> Option<BsConfigV3> {
        let mut out = BsConfigV3::default();
        let ok = unsafe { (self.fns.bs_get_config_v3)(self.handle, &mut out) != 0 };
        ok.then_some(out)
    }

    pub fn reset_config(&self) -> bool {
        unsafe { (self.fns.bs_reset_config)(self.handle) != 0 }
    }

    pub fn parse_toml_config_v3(&self, toml: &[u8]) -> bool {
        let ptr = if toml.is_empty() {
            std::ptr::null()
        } else {
            toml.as_ptr()
        };
        unsafe { (self.fns.bs_parse_toml_config_v3)(self.handle, ptr, toml.len()) != 0 }
    }

    pub fn serialize_toml_config_v3(&self) -> String {
        let mut buf = vec![0u8; 4096];
        let written = unsafe {
            (self.fns.bs_serialize_toml_config_v3)(self.handle, buf.as_mut_ptr(), buf.len())
        } as usize;
        let len = written.min(buf.len());
        String::from_utf8_lossy(&buf[..len]).into_owned()
    }

    pub fn set_wallpaper_rgb(&self, r: u8, g: u8, b: u8) {
        unsafe {
            let _ = (self.fns.bs_set_wallpaper_rgb)(self.handle, r, g, b);
        }
    }

    pub fn set_screen_metrics(&self, metrics: &BsScreenMetrics) {
        unsafe {
            let _ = (self.fns.bs_set_screen_metrics)(self.handle, metrics);
        }
    }

    pub fn set_game_state(&self, is_game_focused: bool, is_fullscreen: bool) {
        unsafe {
            let _ = (self.fns.bs_set_game_state)(
                self.handle,
                u8::from(is_game_focused),
                u8::from(is_fullscreen),
            );
        }
    }

    pub fn should_suppress_hotkey(&self) -> bool {
        unsafe { (self.fns.bs_should_suppress_hotkey)(self.handle) != 0 }
    }

    pub fn set_clock(
        &self,
        hour: u32,
        minute: u32,
        second: u32,
        weekday: u32,
        day: u32,
        month: u32,
    ) {
        unsafe {
            let _ = (self.fns.bs_set_clock)(self.handle, hour, minute, second, weekday, day, month);
        }
    }

    pub fn set_telemetry(&self, t: &BsTelemetryIn) {
        unsafe {
            let _ = (self.fns.bs_set_telemetry)(self.handle, t);
        }
    }

    pub fn set_media(&self, m: &BsMediaIn) {
        unsafe {
            let _ = (self.fns.bs_set_media)(self.handle, m);
        }
    }

    pub fn set_ai_limits(&self, ai: &BsAiLimitsIn) {
        unsafe {
            let _ = (self.fns.bs_set_ai_limits)(self.handle, ai);
        }
    }

    pub fn set_apps(&self, items: &[BsAppItemIn]) {
        unsafe {
            let count = items.len().min(16) as u32;
            let _ = (self.fns.bs_set_app_count)(self.handle, count);
            for (idx, item) in items.iter().take(16).enumerate() {
                let _ = (self.fns.bs_set_app_item)(self.handle, idx as u32, item);
            }
        }
    }

    pub fn set_tray_state(&self, visible: bool, width_dip: f32) {
        unsafe {
            let _ = (self.fns.bs_set_tray_state)(self.handle, u8::from(visible), width_dip);
        }
    }

    // --- Audio & Network (v3) ---

    pub fn set_audio_state(&self, audio: &BsAudioInput) {
        unsafe {
            let _ = (self.fns.bs_set_audio_state)(self.handle, audio);
        }
    }

    pub fn get_audio_render(&self) -> BsAudioRender {
        let mut out = BsAudioRender::default();
        unsafe {
            let _ = (self.fns.bs_get_audio_render)(self.handle, &mut out);
        }
        out
    }

    pub fn set_network_stats(&self, ping_ms: f32, down_mbps: f32, up_mbps: f32, online: bool) {
        unsafe {
            let _ = (self.fns.bs_set_network_stats)(
                self.handle,
                ping_ms,
                down_mbps,
                up_mbps,
                u8::from(online),
            );
        }
    }

    pub fn get_network_render(&self) -> BsNetworkRender {
        let mut out = BsNetworkRender::default();
        unsafe {
            let _ = (self.fns.bs_get_network_render)(self.handle, &mut out);
        }
        out
    }

    // --- Pointer & Bar Input ---

    pub fn hit_test(&self, x: f32, y: f32) -> i32 {
        unsafe { (self.fns.bs_hit_test)(self.handle, x, y) }
    }

    pub fn on_pointer_move(&self, x: f32, y: f32) -> bool {
        unsafe { (self.fns.bs_on_pointer_move)(self.handle, x, y) != 0 }
    }

    pub fn on_pointer_down(&self, x: f32, y: f32, button: u32) -> bool {
        unsafe { (self.fns.bs_on_pointer_down)(self.handle, x, y, button) != 0 }
    }

    pub fn on_pointer_up(&self, x: f32, y: f32, button: u32) -> bool {
        unsafe { (self.fns.bs_on_pointer_up)(self.handle, x, y, button) != 0 }
    }

    pub fn on_pointer_leave(&self) {
        unsafe {
            let _ = (self.fns.bs_on_pointer_leave)(self.handle);
        }
    }

    pub fn toggle_pill(&self) {
        unsafe {
            let _ = (self.fns.bs_toggle_pill)(self.handle);
        }
    }

    pub fn cycle_theme(&self) {
        unsafe {
            let _ = (self.fns.bs_cycle_theme)(self.handle);
        }
    }

    pub fn cycle_motion(&self) {
        unsafe {
            let _ = (self.fns.bs_cycle_motion)(self.handle);
        }
    }

    pub fn get_surface_bounds(&self) -> BsSurfaceBounds {
        let mut out = BsSurfaceBounds::default();
        unsafe {
            let _ = (self.fns.bs_get_surface_bounds)(self.handle, &mut out);
        }
        out
    }

    pub fn get_palette(&self) -> BsPalette {
        let mut out = BsPalette::default();
        unsafe {
            let _ = (self.fns.bs_get_palette)(self.handle, &mut out);
        }
        out
    }

    pub fn get_shard(&self, shard_id: u32) -> BsShardRender {
        let mut out = BsShardRender::default();
        unsafe {
            let _ = (self.fns.bs_get_shard)(self.handle, shard_id, &mut out);
        }
        out
    }

    pub fn get_app_count(&self) -> u32 {
        unsafe { (self.fns.bs_get_app_count)(self.handle) }
    }

    pub fn get_app_item(&self, index: u32) -> Option<BsAppItemRender> {
        let mut out = BsAppItemRender::default();
        let ok = unsafe { (self.fns.bs_get_app_item)(self.handle, index, &mut out) != 0 };
        ok.then_some(out)
    }

    pub fn get_pill(&self) -> BsPillRender {
        let mut out = BsPillRender::default();
        unsafe {
            let _ = (self.fns.bs_get_pill)(self.handle, &mut out);
        }
        out
    }

    pub fn get_telemetry(&self) -> BsTelemetryRender {
        let mut out = BsTelemetryRender::default();
        unsafe {
            let _ = (self.fns.bs_get_telemetry)(self.handle, &mut out);
        }
        out
    }

    pub fn get_ai(&self) -> BsAiRender {
        let mut out = BsAiRender::default();
        unsafe {
            let _ = (self.fns.bs_get_ai)(self.handle, &mut out);
        }
        out
    }

    pub fn poll_action(&self) -> Option<BsAction> {
        let mut out = BsAction::default();
        let ok = unsafe { (self.fns.bs_poll_action)(self.handle, &mut out) != 0 };
        if ok && out.kind != BS_ACTION_NONE {
            Some(out)
        } else {
            None
        }
    }

    // --- Search Anything Launcher API (v2 + v3) ---

    pub fn launcher_clear_items(&self) {
        unsafe {
            let _ = (self.fns.bs_launcher_clear_items)(self.handle);
        }
    }

    pub fn launcher_add_item(
        &self,
        id: u64,
        category: u32,
        pinned: bool,
        title: &str,
        subtitle: &str,
    ) {
        let tb = title.as_bytes();
        let sb = subtitle.as_bytes();
        let tp = if tb.is_empty() {
            std::ptr::null()
        } else {
            tb.as_ptr()
        };
        let sp = if sb.is_empty() {
            std::ptr::null()
        } else {
            sb.as_ptr()
        };
        unsafe {
            let _ = (self.fns.bs_launcher_add_item)(
                self.handle,
                id,
                category,
                u8::from(pinned),
                tp,
                tb.len(),
                sp,
                sb.len(),
            );
        }
    }

    pub fn launcher_set_open(&self, open: bool) {
        unsafe {
            let _ = (self.fns.bs_launcher_set_open)(self.handle, u8::from(open));
        }
    }

    pub fn launcher_set_category_filter(&self, category: i32) {
        unsafe {
            let _ = (self.fns.bs_launcher_set_category_filter)(self.handle, category);
        }
    }

    pub fn launcher_set_query(&self, query: &str) {
        let qb = query.as_bytes();
        let qp = if qb.is_empty() {
            std::ptr::null()
        } else {
            qb.as_ptr()
        };
        unsafe {
            let _ = (self.fns.bs_launcher_set_query)(self.handle, qp, qb.len());
        }
    }

    pub fn launcher_move_selection(&self, delta: i32) {
        unsafe {
            let _ = (self.fns.bs_launcher_move_selection)(self.handle, delta);
        }
    }

    pub fn launcher_set_selection(&self, index: u32) {
        unsafe {
            let _ = (self.fns.bs_launcher_set_selection)(self.handle, index);
        }
    }

    pub fn launcher_get_state(&self) -> BsLauncherState {
        let mut out = BsLauncherState::default();
        unsafe {
            let _ = (self.fns.bs_launcher_get_state)(self.handle, &mut out);
        }
        out
    }

    pub fn launcher_get_result(&self, rank_index: u32) -> Option<BsLauncherHit> {
        let mut out = BsLauncherHit::default();
        let ok =
            unsafe { (self.fns.bs_launcher_get_result)(self.handle, rank_index, &mut out) != 0 };
        ok.then_some(out)
    }

    pub fn launcher_get_calc_preview(&self) -> Option<String> {
        let mut buf = [0u8; 256];
        let written = unsafe {
            (self.fns.bs_launcher_get_calc_preview)(self.handle, buf.as_mut_ptr(), buf.len())
        } as usize;
        if written == 0 {
            return None;
        }
        let len = written.min(buf.len());
        let s = String::from_utf8_lossy(&buf[..len]).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }

    pub fn launcher_record_launch(&self, item_id: u64) {
        unsafe {
            let _ = (self.fns.bs_launcher_record_launch)(self.handle, item_id);
        }
    }

    pub fn launcher_get_color_preview(&self) -> Option<BsColorPreview> {
        let mut out = BsColorPreview::default();
        let ok = unsafe { (self.fns.bs_launcher_get_color_preview)(self.handle, &mut out) != 0 };
        if ok && out.valid != 0 {
            Some(out)
        } else {
            None
        }
    }

    pub fn launcher_set_origin_rect(&self, x: f32, y: f32, w: f32, h: f32) {
        unsafe {
            let _ = (self.fns.bs_launcher_set_origin_rect)(self.handle, x, y, w, h);
        }
    }

    pub fn launcher_get_morph_rect(
        &self,
        target_x: f32,
        target_y: f32,
        target_w: f32,
        target_h: f32,
    ) -> (BsRect, f32, f32) {
        let mut rect = BsRect {
            x: target_x,
            y: target_y,
            w: target_w,
            h: target_h,
            radius: 20.0,
        };
        let mut radius = 20.0f32;
        let mut alpha = 1.0f32;
        unsafe {
            let _ = (self.fns.bs_launcher_get_morph_rect)(
                self.handle,
                target_x,
                target_y,
                target_w,
                target_h,
                &mut rect,
                &mut radius,
                &mut alpha,
            );
        }
        (rect, radius, alpha)
    }

    // --- Customization Studio API (v2 + v3) ---

    pub fn studio_set_open(&self, open: bool) {
        unsafe {
            let _ = (self.fns.bs_studio_set_open)(self.handle, u8::from(open));
        }
    }

    pub fn studio_set_tab(&self, tab_id: u32) {
        unsafe {
            let _ = (self.fns.bs_studio_set_tab)(self.handle, tab_id);
        }
    }

    pub fn studio_get_state(&self) -> BsStudioState {
        let mut out = BsStudioState::default();
        unsafe {
            let _ = (self.fns.bs_studio_get_state)(self.handle, &mut out);
        }
        out
    }

    // --- Interactive Edit Mode API (v3) ---

    pub fn edit_set_active(&self, active: bool) {
        unsafe {
            let _ = (self.fns.bs_edit_set_active)(self.handle, u8::from(active));
        }
    }

    pub fn edit_get_state(&self) -> BsEditState {
        let mut out = BsEditState::default();
        unsafe {
            let _ = (self.fns.bs_edit_get_state)(self.handle, &mut out);
        }
        out
    }

    pub fn edit_select_shard(&self, shard_id: i32) {
        unsafe {
            let _ = (self.fns.bs_edit_select_shard)(self.handle, shard_id);
        }
    }

    pub fn edit_begin_drag(&self, shard_id: u32, x: f32, y: f32) {
        unsafe {
            let _ = (self.fns.bs_edit_begin_drag)(self.handle, shard_id, x, y);
        }
    }

    pub fn edit_drag_to(&self, x: f32, y: f32, bypass_snap: bool) {
        unsafe {
            let _ = (self.fns.bs_edit_drag_to)(self.handle, x, y, u8::from(bypass_snap));
        }
    }

    pub fn edit_end_drag(&self) {
        unsafe {
            let _ = (self.fns.bs_edit_end_drag)(self.handle);
        }
    }

    pub fn edit_nudge(&self, dx: f32, dy: f32) {
        unsafe {
            let _ = (self.fns.bs_edit_nudge)(self.handle, dx, dy);
        }
    }

    pub fn edit_reset_layout(&self) {
        unsafe {
            let _ = (self.fns.bs_edit_reset_layout)(self.handle);
        }
    }

    pub fn edit_get_shard_override(&self, shard_id: u32) -> Option<BsShardLayoutOverride> {
        let mut out = BsShardLayoutOverride::default();
        let ok = unsafe { (self.fns.bs_edit_get_shard_override)(self.handle, shard_id, &mut out) != 0 };
        ok.then_some(out)
    }

    pub fn edit_set_shard_override(&self, ov: &BsShardLayoutOverride) {
        unsafe {
            let _ = (self.fns.bs_edit_set_shard_override)(self.handle, ov);
        }
    }

    pub fn edit_get_guide(&self, index: u32) -> Option<BsSnapGuide> {
        let mut out = BsSnapGuide::default();
        let ok = unsafe { (self.fns.bs_edit_get_guide)(self.handle, index, &mut out) != 0 };
        ok.then_some(out)
    }

    // --- Dynamic Pill Live Events (v3) ---

    pub fn pill_push_event(&self, kind: u8, ttl_secs: f32, r: u8, g: u8, b: u8) {
        unsafe {
            let _ = (self.fns.bs_pill_push_event)(self.handle, kind, ttl_secs, r, g, b);
        }
    }

    pub fn pill_clear_event(&self) {
        unsafe {
            let _ = (self.fns.bs_pill_clear_event)(self.handle);
        }
    }

    pub fn pill_get_event_state(&self) -> BsPillEventState {
        let mut out = BsPillEventState::default();
        unsafe {
            let _ = (self.fns.bs_pill_get_event_state)(self.handle, &mut out);
        }
        out
    }

    // --- UltraDisplay Blood Engine (v4) ---

    pub fn display_zone_count(&self, preset: u32) -> u32 {
        unsafe { (self.fns.bs_display_zone_count)(preset) }
    }

    pub fn display_get_zones(
        &self,
        work: BsPixelRect,
        bar_edge: u32,
        bar_inset_px: i32,
        preset: u32,
        padding_px: i32,
    ) -> Vec<BsPixelRect> {
        let count = self.display_zone_count(preset);
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count {
            let mut z = BsPixelRect::default();
            let ok = unsafe {
                (self.fns.bs_display_get_zone)(
                    &work,
                    bar_edge,
                    bar_inset_px,
                    preset,
                    padding_px,
                    i,
                    &mut z,
                ) != 0
            };
            if ok {
                out.push(z);
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    pub fn display_solve_snap(
        &self,
        win: BsPixelRect,
        work: BsPixelRect,
        bar_edge: u32,
        bar_inset_px: i32,
        preset: u32,
        padding_px: i32,
        snap_dist_px: i32,
        snap_monitor_edges: bool,
        snap_virtual_splits: bool,
    ) -> BsWindowSnapOut {
        let mut out = BsWindowSnapOut::default();
        unsafe {
            let _ = (self.fns.bs_display_solve_snap)(
                &win,
                &work,
                bar_edge,
                bar_inset_px,
                preset,
                padding_px,
                snap_dist_px,
                u8::from(snap_monitor_edges),
                u8::from(snap_virtual_splits),
                &mut out,
            );
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    pub fn display_cycle_zone(
        &self,
        win: BsPixelRect,
        work: BsPixelRect,
        bar_edge: u32,
        bar_inset_px: i32,
        preset: u32,
        padding_px: i32,
        direction: i32,
    ) -> BsPixelRect {
        let mut out = BsPixelRect::default();
        unsafe {
            let _ = (self.fns.bs_display_cycle_zone)(
                &win,
                &work,
                bar_edge,
                bar_inset_px,
                preset,
                padding_px,
                direction,
                &mut out,
            );
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    pub fn wallpaper_compute_rect(
        &self,
        src_w: i32,
        src_h: i32,
        dst_w: i32,
        dst_h: i32,
        fit_mode: u32,
        scale_pct: i32,
        bezel_x: i32,
        bezel_y: i32,
    ) -> BsPixelRect {
        let mut out = BsPixelRect::default();
        unsafe {
            let _ = (self.fns.bs_wallpaper_compute_rect)(
                src_w,
                src_h,
                dst_w,
                dst_h,
                fit_mode,
                scale_pct,
                bezel_x,
                bezel_y,
                &mut out,
            );
        }
        out
    }

    pub fn trigger_matches(
        &self,
        proc_filter: &str,
        title_filter: &str,
        actual_proc: &str,
        actual_title: &str,
    ) -> bool {
        let pf = proc_filter.as_bytes();
        let tf = title_filter.as_bytes();
        let ap = actual_proc.as_bytes();
        let at = actual_title.as_bytes();
        unsafe {
            (self.fns.bs_trigger_matches)(
                if pf.is_empty() { std::ptr::null() } else { pf.as_ptr() },
                pf.len(),
                if tf.is_empty() { std::ptr::null() } else { tf.as_ptr() },
                tf.len(),
                if ap.is_empty() { std::ptr::null() } else { ap.as_ptr() },
                ap.len(),
                if at.is_empty() { std::ptr::null() } else { at.as_ptr() },
                at.len(),
            ) != 0
        }
    }

    pub fn clip_should_exclude(&self, proc_name: &str, text: &str) -> bool {
        let pb = proc_name.as_bytes();
        let tb = text.as_bytes();
        unsafe {
            (self.fns.bs_clip_should_exclude)(
                if pb.is_empty() { std::ptr::null() } else { pb.as_ptr() },
                pb.len(),
                if tb.is_empty() { std::ptr::null() } else { tb.as_ptr() },
                tb.len(),
            ) != 0
        }
    }

    pub fn clip_classify(&self, text: &str) -> u32 {
        let tb = text.as_bytes();
        unsafe {
            (self.fns.bs_clip_classify)(
                if tb.is_empty() { std::ptr::null() } else { tb.as_ptr() },
                tb.len(),
            )
        }
    }

    pub fn clip_transform(&self, text: &str, mode: u32) -> String {
        let tb = text.as_bytes();
        let mut buf = vec![0u8; (tb.len() * 4).clamp(1024, 65536)];
        let n = unsafe {
            (self.fns.bs_clip_transform)(
                if tb.is_empty() { std::ptr::null() } else { tb.as_ptr() },
                tb.len(),
                mode,
                buf.as_mut_ptr(),
                buf.len(),
            ) as usize
        };
        if n == 0 {
            return text.to_string();
        }
        String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
    }

    pub fn eval_answer(
        &self,
        query: &str,
        utc_year: i32,
        utc_month: i32,
        utc_day: i32,
        utc_hour: i32,
        utc_min: i32,
    ) -> Option<BsInlineCard> {
        let qb = query.as_bytes();
        if qb.is_empty() {
            return None;
        }
        let mut buf = [0u8; 2048];
        let n = unsafe {
            (self.fns.bs_eval_answer)(
                qb.as_ptr(),
                qb.len(),
                utc_year,
                utc_month,
                utc_day,
                utc_hour,
                utc_min,
                buf.as_mut_ptr(),
                buf.len(),
            ) as usize
        };
        parse_packed_card(&buf[..n.min(buf.len())])
    }

    pub fn eval_devtool(
        &self,
        query: &str,
        now_unix: i64,
        ent_hi: u64,
        ent_lo: u64,
    ) -> Option<BsInlineCard> {
        let qb = query.as_bytes();
        if qb.is_empty() {
            return None;
        }
        let mut buf = [0u8; 8192];
        let n = unsafe {
            (self.fns.bs_eval_devtool)(
                qb.as_ptr(),
                qb.len(),
                now_unix,
                ent_hi,
                ent_lo,
                buf.as_mut_ptr(),
                buf.len(),
            ) as usize
        };
        parse_packed_card(&buf[..n.min(buf.len())])
    }
}

/// Instant Answer or DevTool inline card returned by pure-Blood `answers.blood` / `devtools.blood`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BsInlineCard {
    pub badge: String,
    pub title: String,
    pub subtitle: String,
    pub copy_value: String,
}

fn parse_packed_card(bytes: &[u8]) -> Option<BsInlineCard> {
    if bytes.is_empty() {
        return None;
    }
    let s = std::str::from_utf8(bytes).ok()?;
    let mut parts = s.splitn(4, '\t');
    let badge = parts.next()?.to_string();
    let title = parts.next()?.to_string();
    let subtitle = parts.next()?.to_string();
    let copy_value = parts.next()?.to_string();
    Some(BsInlineCard {
        badge,
        title,
        subtitle,
        copy_value,
    })
}

impl Drop for BloodCore {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe {
                (self.fns.bs_shutdown)(self.handle);
            }
            self.handle = 0;
        }
    }
}

fn sym_err(e: libloading::Error) -> String {
    format!("Missing required symbol in bloodshard_core.dll: {e}")
}

fn candidate_dll_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join("bloodshard_core.dll"));
            paths.push(dir.join("bloodshard_core").join("bloodshard_core.dll"));
            if let Some(parent) = dir.parent() {
                paths.push(parent.join("bloodshard_core").join("bloodshard_core.dll"));
                paths.push(parent.join("dist").join("bloodshard_core.dll"));
                if let Some(gp) = parent.parent() {
                    paths.push(gp.join("bloodshard_core").join("bloodshard_core.dll"));
                    paths.push(gp.join("dist").join("bloodshard_core.dll"));
                    if let Some(ggp) = gp.parent() {
                        paths.push(ggp.join("bloodshard_core").join("bloodshard_core.dll"));
                    }
                }
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        paths.push(cwd.join("bloodshard_core.dll"));
        paths.push(cwd.join("dist").join("bloodshard_core.dll"));
        paths.push(cwd.join("bloodshard_core").join("bloodshard_core.dll"));
    }
    paths
}
