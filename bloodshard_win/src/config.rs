use crate::core_abi::*;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const APP_VERSION: &str = "1.2.0";

pub const CONTROLS_SLIDER2_OFF: u32 = 0;
pub const CONTROLS_SLIDER2_OLED_DIMMER: u32 = 1;
pub const CONTROLS_SLIDER2_BRIGHTNESS: u32 = 2;

pub const TRAY_ICON_CHEVRON: u32 = 0;
pub const TRAY_ICON_DOTS: u32 = 1;
pub const TRAY_ICON_GRID: u32 = 2;
pub const TRAY_ICON_MINIMAL: u32 = 3;

pub const POWER_ICON_CLASSIC: u32 = 0;
pub const POWER_ICON_BOLT: u32 = 1;
pub const POWER_ICON_RING: u32 = 2;
pub const POWER_ICON_MINIMAL: u32 = 3;

pub const BTN_STYLE_ROUNDED: u32 = 0;
pub const BTN_STYLE_CAPSULE: u32 = 1;
pub const BTN_STYLE_SHARP: u32 = 2;

/// Per-monitor custom shard visibility override (lets e.g. Primary gaming display show lean pills
/// while Portrait side display shows full Telemetry + System Tray + AI Limits!).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorShardMask {
    pub search: bool,
    pub apps: bool,
    pub pill: bool,
    pub telemetry: bool,
    pub tray: bool,
    pub ai_limits: bool,
    pub controls: bool,
}

impl MonitorShardMask {
    pub fn to_csv(self) -> String {
        let mut parts = Vec::new();
        if self.search { parts.push("search"); }
        if self.apps { parts.push("apps"); }
        if self.pill { parts.push("pill"); }
        if self.telemetry { parts.push("telemetry"); }
        if self.tray { parts.push("tray"); }
        if self.ai_limits { parts.push("ai"); }
        if self.controls { parts.push("controls"); }
        parts.join(",")
    }

    pub fn from_csv(s: &str) -> Self {
        let mut m = Self {
            search: false,
            apps: false,
            pill: false,
            telemetry: false,
            tray: false,
            ai_limits: false,
            controls: false,
        };
        for tok in s.split(',') {
            match tok.trim().to_ascii_lowercase().as_str() {
                "search" => m.search = true,
                "apps" | "dock" => m.apps = true,
                "pill" => m.pill = true,
                "telemetry" | "perf" => m.telemetry = true,
                "tray" | "systray" => m.tray = true,
                "ai" | "ai_limits" => m.ai_limits = true,
                "controls" | "quick_settings" => m.controls = true,
                _ => {}
            }
        }
        // Always ensure at least one pill remains visible so a monitor bar is never invisible/stuck
        if !m.search && !m.apps && !m.pill && !m.telemetry && !m.tray && !m.ai_limits && !m.controls
        {
            m.pill = true;
        }
        m
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarPosition {
    Bottom = 0,
    Top = 1,
    Left = 2,
    Right = 3,
}

impl BarPosition {
    pub fn is_vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bottom => "bottom",
            Self::Top => "top",
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "bottom" | "0" => Some(Self::Bottom),
            "top" | "1" => Some(Self::Top),
            "left" | "2" => Some(Self::Left),
            "right" | "3" => Some(Self::Right),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark = 0,
    Light = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionPreset {
    Snappy = 0,
    Smooth = 1,
    Calm = 2,
}

#[derive(Debug, Clone)]
pub struct HostConfig {
    // Core placement, theme, motion
    pub position: BarPosition,
    pub theme: ThemeMode,
    pub motion: MotionPreset,
    pub show_apps: bool,
    pub show_pill: bool,
    pub show_telemetry: bool,
    pub show_ai_limits: bool,
    pub show_search_shard: bool,
    pub clock_24h: bool,
    pub clock_show_seconds: bool,
    pub clock_show_date: bool,

    // Glass & Theme
    pub accent_r: u8,
    pub accent_g: u8,
    pub accent_b: u8,
    pub use_wallpaper_accent: bool,
    pub opacity: f32,
    pub wallpaper_tint_strength: f32,
    pub corner_radius: f32,
    pub border_glow: f32,

    // Displays & Layout
    pub monitor_mode: u32, // BS_MONITOR_PRIMARY | SPECIFIC | ALL
    pub target_monitor: u32,
    pub edge_margin: f32,
    pub horizontal_offset: f32,
    pub bar_scale: f32,
    pub shard_spacing: f32,

    // Motion Physics
    pub custom_stiffness: f32, // 0.0 = use preset
    pub custom_damping: f32,   // 0.0 = use preset
    pub hover_lift: f32,
    pub respect_os_reduced_motion: bool, // OFF by default so Windows "Animation effects = OFF" never kills BloodShard springs!

    // Telemetry toggles & thresholds
    pub show_cpu: bool,
    pub show_ram: bool,
    pub show_gpu: bool,
    pub temp_warn_c: f32,
    pub temp_crit_c: f32,

    // Launcher & Game Safety
    pub launcher_hotkey: u32, // BS_HOTKEY_*
    pub suppress_hotkey_in_game: bool,
    pub auto_hide_in_fullscreen_game: bool,
    pub hide_only_game_monitor: bool,
    pub index_games: bool,
    pub index_apps: bool,
    pub index_windows: bool,
    pub index_commands: bool,

    // v0.03 Living Pill, Telemetry, Edit Mode & Opt-In Safety Flags
    pub search_morph_anim: u32, // BS_SEARCH_ANIM_MORPH | CENTER_POP | INSTANT
    pub audio_reactive_pill: bool,
    pub thermal_pulse_glow: bool,
    pub show_network_stats: bool,
    pub auto_switch_profiles: bool, // OFF by default!
    pub single_monitor_prtsc: bool, // OFF by default!
    pub screenshot_flyin_enabled: bool,
    pub edit_mode_snap: bool,
    pub edit_mode_snap_px: f32,

    // AI Limits feed settings
    pub ai_limits_source: String,
    pub ai_limits_label: String,
    pub ai_poll_interval_secs: u64,

    // v0.05/v0.06/v0.07 True Glass Backdrop, Taskbar, Edge-Peek, System Tray, Win-Key, Custom UI & Stash
    pub backdrop_blur: bool,
    pub replace_taskbar: bool,
    pub full_height_windows: bool,
    pub auto_hide_bar: bool,
    pub show_tray_shard: bool,
    pub replace_win_key: bool,
    pub user_greeting_name: String,
    pub stash_dir: String,
    pub tray_icon_style: u32,
    pub power_icon_style: u32,
    pub ui_font_family: String,
    pub button_style: u32,
    pub monitor_shards: BTreeMap<u32, MonitorShardMask>,
    pub monitor_positions: BTreeMap<u32, BarPosition>,
    // v1.0 Search Power-Ups, Clipboard History & Live Tools
    pub clipboard_history_enabled: bool,
    pub clipboard_win_v_hotkey: bool, // Opt-in OFF by default
    pub live_search_tools_enabled: bool,
    // v1.1 Controls Shard, Expanded Command Hub, Calendar Sync & To-Do
    pub show_controls_shard: bool,
    pub controls_second_slider: u32, // 0=Off, 1=OLED Dimmer, 2=Brightness (DDC/CI)
    pub pill_hub_expanded: bool,
    pub pill_show_todo_tab: bool,
    pub pill_show_calendar: bool,
    pub calendar_ics_url: String,
    pub calendar_provider: u32, // 0=Google, 1=Outlook, 2=Local, 3=Local+Google
    // v1.2 First-Time Setup ("Forge Your Shell")
    pub onboarding_completed: bool,
}

impl HostConfig {
    /// Returns the effective bar edge (`Bottom`, `Top`, `Left`, or `Right`) for `mon_idx`.
    pub fn effective_position_for_monitor(&self, mon_idx: u32) -> BarPosition {
        self.monitor_positions
            .get(&mon_idx)
            .copied()
            .unwrap_or(self.position)
    }

    /// Returns the effective shard visibility for monitor index `mon_idx` (uses per-monitor override
    /// when configured, otherwise inherits the global shard toggles).
    pub fn effective_shards_for_monitor(&self, mon_idx: u32) -> MonitorShardMask {
        if let Some(ov) = self.monitor_shards.get(&mon_idx) {
            *ov
        } else {
            MonitorShardMask {
                search: self.show_search_shard,
                apps: self.show_apps,
                pill: self.show_pill,
                telemetry: self.show_telemetry,
                tray: self.show_tray_shard,
                ai_limits: self.show_ai_limits,
                controls: self.show_controls_shard,
            }
        }
    }

    /// Returns whether BloodShard should honor OS reduced-motion suppression.
    /// Defaults to `false` so disabling Windows' slow maximize/minimize animations never
    /// silently kills BloodShard's Search morph or Spring presets unless the user opts in.
    pub fn effective_reduced_motion(&self, os_reduced_motion: bool) -> bool {
        self.respect_os_reduced_motion && os_reduced_motion
    }

    /// Returns `(stiffness, damping)` matching `bloodshard_core/motion.blood` for host overlays
    /// (Context Menu, Window Preview Strip, Bar Popovers, Studio Live Spring Preview).
    pub fn effective_spring_params(&self) -> (f32, f32) {
        let (base_k, base_c) = match self.motion {
            MotionPreset::Snappy => (520.0f32, 24.0f32),
            MotionPreset::Smooth => (240.0f32, 26.0f32),
            MotionPreset::Calm => (110.0f32, 23.0f32),
        };
        let k = if self.custom_stiffness > 0.5 {
            self.custom_stiffness.clamp(40.0, 1200.0)
        } else {
            base_k
        };
        let c = if self.custom_damping > 0.5 {
            self.custom_damping.clamp(5.0, 100.0)
        } else {
            base_c
        };
        (k, c)
    }

    /// Converts config to `BsConfigV3` with per-monitor shard & edge overrides applied for `mon_idx`.
    pub fn to_bs_config_v3_for_monitor(&self, reduced_motion: bool, mon_idx: u32) -> BsConfigV3 {
        let mut bs = self.to_bs_config_v3(reduced_motion);
        let mask = self.effective_shards_for_monitor(mon_idx);
        let pos = self.effective_position_for_monitor(mon_idx);
        bs.bar_position = match pos {
            BarPosition::Top => BS_BAR_TOP,
            _ => BS_BAR_BOTTOM,
        };
        bs.show_search_shard = u8::from(mask.search);
        bs.show_apps = u8::from(mask.apps);
        bs.show_pill = u8::from(mask.pill);
        bs.show_telemetry = u8::from(mask.telemetry);
        bs.show_ai = u8::from(mask.ai_limits);
        bs
    }
}

pub fn default_user_greeting_name() -> String {
    let raw = std::env::var("USERNAME").unwrap_or_else(|_| "Gamer".to_string());
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "Gamer".to_string();
    }
    let mut chars = trimmed.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => "Gamer".to_string(),
    }
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            position: BarPosition::Bottom,
            theme: ThemeMode::Dark,
            motion: MotionPreset::Smooth,
            show_apps: true,
            show_pill: true,
            show_telemetry: true,
            show_ai_limits: true,
            show_search_shard: true,
            clock_24h: true,
            clock_show_seconds: false,
            clock_show_date: true,

            accent_r: 225, // Blood Crimson #E11D48
            accent_g: 29,
            accent_b: 72,
            use_wallpaper_accent: false,
            opacity: 0.78,
            wallpaper_tint_strength: 0.35,
            corner_radius: 18.0,
            border_glow: 0.45,

            monitor_mode: BS_MONITOR_PRIMARY,
            target_monitor: 0,
            edge_margin: 10.0,
            horizontal_offset: 0.0,
            bar_scale: 1.0,
            shard_spacing: 10.0,

            custom_stiffness: 0.0,
            custom_damping: 0.0,
            hover_lift: 5.0,
            respect_os_reduced_motion: false,

            show_cpu: true,
            show_ram: true,
            show_gpu: true,
            temp_warn_c: 75.0,
            temp_crit_c: 88.0,

            launcher_hotkey: BS_HOTKEY_ALT_SPACE,
            suppress_hotkey_in_game: true,
            auto_hide_in_fullscreen_game: true,
            hide_only_game_monitor: true,
            index_games: true,
            index_apps: true,
            index_windows: true,
            index_commands: true,

            search_morph_anim: BS_SEARCH_ANIM_MORPH,
            audio_reactive_pill: true,
            thermal_pulse_glow: true,
            show_network_stats: true,
            auto_switch_profiles: false, // STRICT default OFF
            single_monitor_prtsc: false, // STRICT default OFF
            screenshot_flyin_enabled: true,
            edit_mode_snap: true,
            edit_mode_snap_px: 12.0,

            ai_limits_source: String::new(),
            ai_limits_label: "AI".to_string(),
            ai_poll_interval_secs: 30,

            backdrop_blur: true,
            replace_taskbar: true,
            full_height_windows: true,
            auto_hide_bar: false,
            show_tray_shard: true,
            replace_win_key: true,
            user_greeting_name: default_user_greeting_name(),
            stash_dir: String::new(),
            tray_icon_style: TRAY_ICON_CHEVRON,
            power_icon_style: POWER_ICON_CLASSIC,
            ui_font_family: "Segoe UI Variable".to_string(),
            button_style: BTN_STYLE_ROUNDED,
            monitor_shards: BTreeMap::new(),
            monitor_positions: BTreeMap::new(),
            clipboard_history_enabled: true,
            clipboard_win_v_hotkey: false,
            live_search_tools_enabled: true,
            show_controls_shard: true,
            controls_second_slider: CONTROLS_SLIDER2_OFF,
            pill_hub_expanded: true,
            pill_show_todo_tab: true,
            pill_show_calendar: true,
            calendar_ics_url: String::new(),
            calendar_provider: 3, // Local + Google Calendar pre-filled quick-add!
            onboarding_completed: true, // Existing configs default true; fresh install sets false!
        }
    }
}

impl HostConfig {
    pub fn to_bs_config_v3(&self, reduced_motion: bool) -> BsConfigV3 {
        BsConfigV3 {
            bar_position: match self.position {
                BarPosition::Top => BS_BAR_TOP,
                _ => BS_BAR_BOTTOM,
            },
            theme: match self.theme {
                ThemeMode::Dark => BS_THEME_DARK,
                ThemeMode::Light => BS_THEME_LIGHT,
            },
            motion_preset: match self.motion {
                MotionPreset::Snappy => BS_MOTION_SNAPPY,
                MotionPreset::Smooth => BS_MOTION_SMOOTH,
                MotionPreset::Calm => BS_MOTION_CALM,
            },
            show_apps: u8::from(self.show_apps),
            show_pill: u8::from(self.show_pill),
            show_telemetry: u8::from(self.show_telemetry),
            show_ai: u8::from(self.show_ai_limits),
            reduced_motion: u8::from(reduced_motion),
            auto_hide_fullscreen: u8::from(self.auto_hide_in_fullscreen_game),
            show_search_shard: u8::from(self.show_search_shard),
            clock_24h: u8::from(self.clock_24h),

            accent_r: self.accent_r,
            accent_g: self.accent_g,
            accent_b: self.accent_b,
            use_wallpaper_accent: u8::from(self.use_wallpaper_accent),
            glass_opacity: self.opacity.clamp(0.35, 0.98),
            wallpaper_tint_strength: self.wallpaper_tint_strength.clamp(0.0, 1.0),
            corner_radius: self.corner_radius.clamp(8.0, 28.0),
            border_glow: self.border_glow.clamp(0.0, 1.0),

            monitor_mode: self.monitor_mode.min(BS_MONITOR_ALL),
            target_monitor: self.target_monitor,
            edge_margin: self.edge_margin.clamp(0.0, 64.0),
            horizontal_offset: self.horizontal_offset.clamp(-400.0, 400.0),
            bar_scale: self.bar_scale.clamp(0.75, 1.5),
            shard_spacing: self.shard_spacing.clamp(4.0, 24.0),

            custom_stiffness: self.custom_stiffness.max(0.0),
            custom_damping: self.custom_damping.max(0.0),
            hover_lift: self.hover_lift.clamp(0.0, 14.0),

            clock_show_seconds: u8::from(self.clock_show_seconds),
            show_cpu: u8::from(self.show_cpu),
            show_ram: u8::from(self.show_ram),
            show_gpu: u8::from(self.show_gpu),
            temp_warn_c: self.temp_warn_c.clamp(45.0, 95.0),
            temp_crit_c: self.temp_crit_c.clamp(55.0, 110.0),

            launcher_hotkey: self.launcher_hotkey.min(BS_HOTKEY_DISABLED),
            suppress_hotkey_in_game: u8::from(self.suppress_hotkey_in_game),
            auto_hide_in_fullscreen_game: u8::from(self.auto_hide_in_fullscreen_game),
            index_games: u8::from(self.index_games),
            index_apps: u8::from(self.index_apps),
            index_windows: u8::from(self.index_windows),
            index_commands: u8::from(self.index_commands),

            search_morph_anim: self.search_morph_anim.min(BS_SEARCH_ANIM_INSTANT) as u8,
            audio_reactive_pill: u8::from(self.audio_reactive_pill),
            thermal_pulse_glow: u8::from(self.thermal_pulse_glow),
            show_network_stats: u8::from(self.show_network_stats),
            auto_switch_profiles: u8::from(self.auto_switch_profiles),
            single_monitor_prtsc: u8::from(self.single_monitor_prtsc),
            screenshot_flyin_enabled: u8::from(self.screenshot_flyin_enabled),
            edit_mode_snap: u8::from(self.edit_mode_snap),
            _pad0: 0,
            _pad1: 0,
            edit_mode_snap_px: self.edit_mode_snap_px.clamp(4.0, 32.0),
        }
    }

    pub fn apply_bs_config_v3(&mut self, bs: &BsConfigV3) {
        self.position = if bs.bar_position == BS_BAR_TOP {
            BarPosition::Top
        } else {
            BarPosition::Bottom
        };
        self.theme = if bs.theme == BS_THEME_LIGHT {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        };
        self.motion = match bs.motion_preset {
            BS_MOTION_SNAPPY => MotionPreset::Snappy,
            BS_MOTION_CALM => MotionPreset::Calm,
            _ => MotionPreset::Smooth,
        };
        self.show_apps = bs.show_apps != 0;
        self.show_pill = bs.show_pill != 0;
        self.show_telemetry = bs.show_telemetry != 0;
        self.show_ai_limits = bs.show_ai != 0;
        self.show_search_shard = bs.show_search_shard != 0;
        self.clock_24h = bs.clock_24h != 0;
        self.clock_show_seconds = bs.clock_show_seconds != 0;

        self.accent_r = bs.accent_r;
        self.accent_g = bs.accent_g;
        self.accent_b = bs.accent_b;
        self.use_wallpaper_accent = bs.use_wallpaper_accent != 0;
        self.opacity = bs.glass_opacity.clamp(0.35, 0.98);
        self.wallpaper_tint_strength = bs.wallpaper_tint_strength.clamp(0.0, 1.0);
        self.corner_radius = bs.corner_radius.clamp(8.0, 28.0);
        self.border_glow = bs.border_glow.clamp(0.0, 1.0);

        self.monitor_mode = bs.monitor_mode.min(BS_MONITOR_ALL);
        self.target_monitor = bs.target_monitor;
        self.edge_margin = bs.edge_margin.clamp(0.0, 64.0);
        self.horizontal_offset = bs.horizontal_offset.clamp(-400.0, 400.0);
        self.bar_scale = bs.bar_scale.clamp(0.75, 1.5);
        self.shard_spacing = bs.shard_spacing.clamp(4.0, 24.0);

        self.custom_stiffness = bs.custom_stiffness.max(0.0);
        self.custom_damping = bs.custom_damping.max(0.0);
        self.hover_lift = bs.hover_lift.clamp(0.0, 14.0);

        self.show_cpu = bs.show_cpu != 0;
        self.show_ram = bs.show_ram != 0;
        self.show_gpu = bs.show_gpu != 0;
        self.temp_warn_c = bs.temp_warn_c;
        self.temp_crit_c = bs.temp_crit_c;

        self.launcher_hotkey = bs.launcher_hotkey.min(BS_HOTKEY_DISABLED);
        self.suppress_hotkey_in_game = bs.suppress_hotkey_in_game != 0;
        self.auto_hide_in_fullscreen_game = bs.auto_hide_in_fullscreen_game != 0;
        self.index_games = bs.index_games != 0;
        self.index_apps = bs.index_apps != 0;
        self.index_windows = bs.index_windows != 0;
        self.index_commands = bs.index_commands != 0;

        self.search_morph_anim = (bs.search_morph_anim as u32).min(BS_SEARCH_ANIM_INSTANT);
        self.audio_reactive_pill = bs.audio_reactive_pill != 0;
        self.thermal_pulse_glow = bs.thermal_pulse_glow != 0;
        self.show_network_stats = bs.show_network_stats != 0;
        self.auto_switch_profiles = bs.auto_switch_profiles != 0;
        self.single_monitor_prtsc = bs.single_monitor_prtsc != 0;
        self.screenshot_flyin_enabled = bs.screenshot_flyin_enabled != 0;
        self.edit_mode_snap = bs.edit_mode_snap != 0;
        self.edit_mode_snap_px = bs.edit_mode_snap_px.clamp(4.0, 32.0);
    }

    #[allow(dead_code)]
    pub fn to_bs_config_v2(&self, reduced_motion: bool) -> BsConfigV2 {
        let v3 = self.to_bs_config_v3(reduced_motion);
        BsConfigV2 {
            bar_position: v3.bar_position,
            theme: v3.theme,
            motion_preset: v3.motion_preset,
            show_apps: v3.show_apps,
            show_pill: v3.show_pill,
            show_telemetry: v3.show_telemetry,
            show_ai: v3.show_ai,
            reduced_motion: v3.reduced_motion,
            auto_hide_fullscreen: v3.auto_hide_fullscreen,
            show_search_shard: v3.show_search_shard,
            clock_24h: v3.clock_24h,
            accent_r: v3.accent_r,
            accent_g: v3.accent_g,
            accent_b: v3.accent_b,
            use_wallpaper_accent: v3.use_wallpaper_accent,
            glass_opacity: v3.glass_opacity,
            wallpaper_tint_strength: v3.wallpaper_tint_strength,
            corner_radius: v3.corner_radius,
            border_glow: v3.border_glow,
            monitor_mode: v3.monitor_mode,
            target_monitor: v3.target_monitor,
            edge_margin: v3.edge_margin,
            horizontal_offset: v3.horizontal_offset,
            bar_scale: v3.bar_scale,
            shard_spacing: v3.shard_spacing,
            custom_stiffness: v3.custom_stiffness,
            custom_damping: v3.custom_damping,
            hover_lift: v3.hover_lift,
            clock_show_seconds: v3.clock_show_seconds,
            show_cpu: v3.show_cpu,
            show_ram: v3.show_ram,
            show_gpu: v3.show_gpu,
            temp_warn_c: v3.temp_warn_c,
            temp_crit_c: v3.temp_crit_c,
            launcher_hotkey: v3.launcher_hotkey,
            suppress_hotkey_in_game: v3.suppress_hotkey_in_game,
            auto_hide_in_fullscreen_game: v3.auto_hide_in_fullscreen_game,
            index_games: v3.index_games,
            index_apps: v3.index_apps,
            index_windows: v3.index_windows,
            index_commands: v3.index_commands,
            _pad0: 0,
            _pad1: 0,
        }
    }

    #[allow(dead_code)]
    pub fn apply_bs_config_v2(&mut self, bs: &BsConfigV2) {
        self.position = if bs.bar_position == BS_BAR_TOP {
            BarPosition::Top
        } else {
            BarPosition::Bottom
        };
        self.theme = if bs.theme == BS_THEME_LIGHT {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        };
        self.motion = match bs.motion_preset {
            BS_MOTION_SNAPPY => MotionPreset::Snappy,
            BS_MOTION_CALM => MotionPreset::Calm,
            _ => MotionPreset::Smooth,
        };
        self.show_apps = bs.show_apps != 0;
        self.show_pill = bs.show_pill != 0;
        self.show_telemetry = bs.show_telemetry != 0;
        self.show_ai_limits = bs.show_ai != 0;
        self.show_search_shard = bs.show_search_shard != 0;
        self.clock_24h = bs.clock_24h != 0;
        self.clock_show_seconds = bs.clock_show_seconds != 0;
        self.accent_r = bs.accent_r;
        self.accent_g = bs.accent_g;
        self.accent_b = bs.accent_b;
        self.use_wallpaper_accent = bs.use_wallpaper_accent != 0;
        self.opacity = bs.glass_opacity.clamp(0.35, 0.98);
        self.wallpaper_tint_strength = bs.wallpaper_tint_strength.clamp(0.0, 1.0);
        self.corner_radius = bs.corner_radius.clamp(8.0, 28.0);
        self.border_glow = bs.border_glow.clamp(0.0, 1.0);
        self.monitor_mode = bs.monitor_mode.min(BS_MONITOR_ALL);
        self.target_monitor = bs.target_monitor;
        self.edge_margin = bs.edge_margin.clamp(0.0, 64.0);
        self.horizontal_offset = bs.horizontal_offset.clamp(-400.0, 400.0);
        self.bar_scale = bs.bar_scale.clamp(0.75, 1.5);
        self.shard_spacing = bs.shard_spacing.clamp(4.0, 24.0);
        self.custom_stiffness = bs.custom_stiffness.max(0.0);
        self.custom_damping = bs.custom_damping.max(0.0);
        self.hover_lift = bs.hover_lift.clamp(0.0, 14.0);
        self.show_cpu = bs.show_cpu != 0;
        self.show_ram = bs.show_ram != 0;
        self.show_gpu = bs.show_gpu != 0;
        self.temp_warn_c = bs.temp_warn_c;
        self.temp_crit_c = bs.temp_crit_c;
        self.launcher_hotkey = bs.launcher_hotkey.min(BS_HOTKEY_DISABLED);
        self.suppress_hotkey_in_game = bs.suppress_hotkey_in_game != 0;
        self.auto_hide_in_fullscreen_game = bs.auto_hide_in_fullscreen_game != 0;
        self.index_games = bs.index_games != 0;
        self.index_apps = bs.index_apps != 0;
        self.index_windows = bs.index_windows != 0;
        self.index_commands = bs.index_commands != 0;
    }
}

#[derive(Debug, Clone, Default)]
pub struct CliOptions {
    pub show_version: bool,
    pub show_help: bool,
    pub quit_running: bool,
    pub restore_taskbar: bool,
    pub try_mode: bool,
    pub position_override: Option<BarPosition>,
    pub theme_override: Option<ThemeMode>,
    pub motion_override: Option<MotionPreset>,
    pub monitor_mode_override: Option<u32>,
    pub target_monitor_override: Option<u32>,
    pub demo_ai: bool,
    pub expand_pill: bool,
    pub open_launcher: bool,
    pub initial_query: Option<String>,
    pub launcher_morph_frames: Option<u32>,
    pub pill_tab: Option<u32>,
    pub open_studio: bool,
    pub studio_tab: Option<u32>,
    pub open_edit_mode: bool,
    pub open_ai_popover: bool,
    pub open_perf_popover: bool,
    pub perf_tab: Option<u32>,
    pub open_tray_popover: bool,
    pub open_tray_customize: bool,
    pub open_controls: bool,
    pub open_power_menu: bool,
    pub run_setup: bool,
    pub setup_step: Option<usize>,
    pub open_preview: bool,
    pub open_context_menu: bool,
    pub diag_tray: bool,
    pub test_pill_event: bool,
    pub no_auto_hide: bool,
    pub no_ai: bool,
    pub no_hotkey: bool,
}

impl CliOptions {
    pub fn parse_from_env() -> Self {
        let mut opts = Self {
            // v0.04: Default mode replaces Windows taskbar (backed by bloodshard_watchdog.exe).
            // Pass --try for safe side-by-side preview mode without hiding the taskbar.
            try_mode: false,
            ..Default::default()
        };

        let args: Vec<String> = std::env::args().skip(1).collect();
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--version" | "-v" | "-V" => opts.show_version = true,
                "--help" | "-h" => opts.show_help = true,
                "--quit" | "-q" => opts.quit_running = true,
                "--restore" => opts.restore_taskbar = true,
                "--try" => opts.try_mode = true,
                "--top" => opts.position_override = Some(BarPosition::Top),
                "--bottom" => opts.position_override = Some(BarPosition::Bottom),
                "--left" => opts.position_override = Some(BarPosition::Left),
                "--right" => opts.position_override = Some(BarPosition::Right),
                "--light" => opts.theme_override = Some(ThemeMode::Light),
                "--dark" => opts.theme_override = Some(ThemeMode::Dark),
                "--snappy" => opts.motion_override = Some(MotionPreset::Snappy),
                "--smooth" => opts.motion_override = Some(MotionPreset::Smooth),
                "--calm" => opts.motion_override = Some(MotionPreset::Calm),
                "--all-monitors" => opts.monitor_mode_override = Some(BS_MONITOR_ALL),
                "--monitor" => {
                    if let Some(val) = args.get(i + 1).and_then(|s| s.parse::<u32>().ok()) {
                        opts.monitor_mode_override = Some(BS_MONITOR_SPECIFIC);
                        opts.target_monitor_override = Some(val);
                        i += 1;
                    }
                }
                "--demo-ai" => opts.demo_ai = true,
                "--expand-pill" => opts.expand_pill = true,
                "--pill-tab" => {
                    if let Some(t) = args.get(i + 1).and_then(|s| s.parse::<u32>().ok()) {
                        opts.expand_pill = true;
                        opts.pill_tab = Some(t.min(3));
                        i += 1;
                    }
                }
                "--open-launcher" => opts.open_launcher = true,
                "--launcher-morph-frames" => {
                    if let Some(f) = args.get(i + 1).and_then(|s| s.parse::<u32>().ok()) {
                        opts.open_launcher = true;
                        opts.launcher_morph_frames = Some(f.min(200));
                        i += 1;
                    }
                }
                "--query" => {
                    opts.open_launcher = true;
                    let mut parts = Vec::new();
                    while let Some(next) = args.get(i + 1) {
                        if next.starts_with("--") {
                            break;
                        }
                        parts.push(next.as_str());
                        i += 1;
                    }
                    if !parts.is_empty() {
                        opts.initial_query = Some(parts.join(" "));
                    }
                }
                arg if arg.starts_with("--query=") => {
                    opts.open_launcher = true;
                    opts.initial_query = Some(arg["--query=".len()..].to_string());
                }
                "--open-studio" => opts.open_studio = true,
                "--studio-tab" => {
                    if let Some(tab) = args.get(i + 1).and_then(|s| s.parse::<u32>().ok()) {
                        opts.open_studio = true;
                        opts.studio_tab = Some(tab.min(BS_STUDIO_TAB_COUNT - 1));
                        i += 1;
                    }
                }
                "--open-edit-mode" => opts.open_edit_mode = true,
                "--open-ai-popover" => opts.open_ai_popover = true,
                "--open-perf-popover" => opts.open_perf_popover = true,
                "--perf-tab" => {
                    if let Some(t) = args.get(i + 1).and_then(|s| s.parse::<u32>().ok()) {
                        opts.open_perf_popover = true;
                        opts.perf_tab = Some(t.min(3));
                        i += 1;
                    }
                }
                "--open-tray-popover" => opts.open_tray_popover = true,
                "--open-tray-customize" => {
                    opts.open_tray_popover = true;
                    opts.open_tray_customize = true;
                }
                "--open-controls" => opts.open_controls = true,
                "--open-power-menu" => {
                    opts.expand_pill = true;
                    opts.open_power_menu = true;
                }
                "--setup" | "--onboarding" => opts.run_setup = true,
                "--setup-step" => {
                    if let Some(s) = args.get(i + 1).and_then(|v| v.parse::<usize>().ok()) {
                        opts.run_setup = true;
                        opts.setup_step = Some(s.min(5));
                        i += 1;
                    }
                }
                "--open-preview" => opts.open_preview = true,
                "--open-context-menu" => opts.open_context_menu = true,
                "--diag-tray" => opts.diag_tray = true,
                "--test-pill-event" => opts.test_pill_event = true,
                "--no-auto-hide" => opts.no_auto_hide = true,
                "--no-ai" => opts.no_ai = true,
                "--no-hotkey" => opts.no_hotkey = true,
                _ => {}
            }
            i += 1;
        }

        opts
    }
}

pub fn app_data_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        PathBuf::from(local).join("BloodShard")
    } else {
        PathBuf::from(".").join("BloodShard")
    }
}

pub fn config_path() -> PathBuf {
    app_data_dir().join("config.toml")
}

pub fn default_ai_limits_path() -> PathBuf {
    app_data_dir().join("ai_limits.json")
}

pub struct ConfigStore {
    path: PathBuf,
    last_modified: Option<SystemTime>,
    pub config: HostConfig,
    pub cli: CliOptions,
}

impl ConfigStore {
    pub fn load_or_create(cli: CliOptions) -> Self {
        let path = config_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        let is_fresh_install = !path.exists();
        if is_fresh_install {
            let mut default_cfg = HostConfig::default();
            default_cfg.onboarding_completed = false;
            let _ = write_config_toml(&path, &default_cfg);
        }

        let mut cfg = read_config_toml(&path).unwrap_or_default();
        if is_fresh_install {
            cfg.onboarding_completed = false;
        }
        apply_cli_overrides(&mut cfg, &cli);

        let last_modified = fs::metadata(&path).and_then(|m| m.modified()).ok();

        Self {
            path,
            last_modified,
            config: cfg,
            cli,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn poll_hot_reload(&mut self) -> bool {
        let modified = match fs::metadata(&self.path).and_then(|m| m.modified()) {
            Ok(m) => Some(m),
            Err(_) => return false,
        };

        if modified != self.last_modified {
            self.last_modified = modified;
            if let Ok(mut parsed) = read_config_toml(&self.path) {
                apply_cli_overrides(&mut parsed, &self.cli);
                self.config = parsed;
                return true;
            }
        }
        false
    }

    pub fn save(&mut self) {
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if write_config_toml(&self.path, &self.config).is_ok() {
            self.last_modified = fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        }
    }
}

fn apply_cli_overrides(cfg: &mut HostConfig, cli: &CliOptions) {
    if let Some(pos) = cli.position_override {
        cfg.position = pos;
    }
    if let Some(theme) = cli.theme_override {
        cfg.theme = theme;
    }
    if let Some(motion) = cli.motion_override {
        cfg.motion = motion;
    }
    if let Some(mode) = cli.monitor_mode_override {
        cfg.monitor_mode = mode;
    }
    if let Some(mon) = cli.target_monitor_override {
        cfg.target_monitor = mon;
    }
    if cli.demo_ai {
        cfg.show_ai_limits = true;
    }
    if cli.no_ai {
        cfg.show_ai_limits = false;
    }
    if cli.no_hotkey {
        cfg.launcher_hotkey = BS_HOTKEY_DISABLED;
    }
    if cli.no_auto_hide {
        cfg.auto_hide_in_fullscreen_game = false;
    }
}

fn parse_bool(val: &str) -> Option<bool> {
    match val.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Some(true),
        "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

fn unquote(val: &str) -> String {
    let trimmed = val.trim();
    if (trimmed.starts_with('"') && trimmed.ends_with('"'))
        || (trimmed.starts_with('\'') && trimmed.ends_with('\''))
    {
        if trimmed.len() >= 2 {
            return trimmed[1..trimmed.len() - 1]
                .replace("\\\"", "\"")
                .replace("\\\\", "\\");
        }
    }
    trimmed.to_string()
}

fn parse_hex_color(val: &str) -> Option<(u8, u8, u8)> {
    let s = unquote(val);
    let hex = s.trim().strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some((r, g, b))
}

pub fn read_config_toml(path: &Path) -> Result<HostConfig, std::io::Error> {
    let text = fs::read_to_string(path)?;
    Ok(parse_config_toml_str(&text))
}

pub fn parse_config_toml_str(text: &str) -> HostConfig {
    let mut cfg = HostConfig::default();
    let mut section = String::new();

    for raw_line in text.lines() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_ascii_lowercase();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        let full_key = if section.is_empty() {
            key
        } else {
            format!("{section}.{key}")
        };

        match full_key.as_str() {
            "position" | "bar.position" => {
                if let Some(p) = BarPosition::from_str_opt(&unquote(val)) {
                    cfg.position = p;
                }
            }
            "monitor_mode" | "bar.monitor_mode" | "displays.mode" => {
                match unquote(val).to_ascii_lowercase().as_str() {
                    "primary" | "0" => cfg.monitor_mode = BS_MONITOR_PRIMARY,
                    "specific" | "1" => cfg.monitor_mode = BS_MONITOR_SPECIFIC,
                    "all" | "2" => cfg.monitor_mode = BS_MONITOR_ALL,
                    _ => {}
                }
            }
            "target_monitor" | "bar.target_monitor" | "displays.target_monitor" => {
                if let Ok(m) = val.parse::<u32>() {
                    cfg.target_monitor = m;
                }
            }
            "edge_margin" | "bar.edge_margin" | "displays.edge_margin" => {
                if let Ok(v) = val.parse::<f32>() {
                    cfg.edge_margin = v.clamp(0.0, 64.0);
                }
            }
            "horizontal_offset" | "bar.horizontal_offset" | "displays.horizontal_offset" => {
                if let Ok(v) = val.parse::<f32>() {
                    cfg.horizontal_offset = v.clamp(-400.0, 400.0);
                }
            }
            "bar_scale" | "bar.scale" | "displays.scale" => {
                if let Ok(v) = val.parse::<f32>() {
                    cfg.bar_scale = v.clamp(0.75, 1.5);
                }
            }
            "shard_spacing" | "bar.shard_spacing" | "displays.shard_spacing" => {
                if let Ok(v) = val.parse::<f32>() {
                    cfg.shard_spacing = v.clamp(4.0, 24.0);
                }
            }

            "theme" | "appearance.theme" => match unquote(val).to_ascii_lowercase().as_str() {
                "light" => cfg.theme = ThemeMode::Light,
                "dark" => cfg.theme = ThemeMode::Dark,
                _ => {}
            },
            "accent" | "appearance.accent" => {
                if let Some((r, g, b)) = parse_hex_color(val) {
                    cfg.accent_r = r;
                    cfg.accent_g = g;
                    cfg.accent_b = b;
                }
            }
            "accent_r" | "appearance.accent_r" => {
                if let Ok(v) = val.parse::<u8>() {
                    cfg.accent_r = v;
                }
            }
            "accent_g" | "appearance.accent_g" => {
                if let Ok(v) = val.parse::<u8>() {
                    cfg.accent_g = v;
                }
            }
            "accent_b" | "appearance.accent_b" => {
                if let Ok(v) = val.parse::<u8>() {
                    cfg.accent_b = v;
                }
            }
            "use_wallpaper_accent" | "appearance.use_wallpaper_accent" => {
                if let Some(b) = parse_bool(val) {
                    cfg.use_wallpaper_accent = b;
                }
            }
            "opacity" | "glass_opacity" | "appearance.opacity" | "appearance.glass_opacity" => {
                if let Ok(o) = val.parse::<f32>() {
                    cfg.opacity = o.clamp(0.35, 0.98);
                }
            }
            "wallpaper_tint_strength" | "appearance.wallpaper_tint_strength" => {
                if let Ok(v) = val.parse::<f32>() {
                    cfg.wallpaper_tint_strength = v.clamp(0.0, 1.0);
                }
            }
            "corner_radius" | "appearance.corner_radius" => {
                if let Ok(v) = val.parse::<f32>() {
                    cfg.corner_radius = v.clamp(8.0, 28.0);
                }
            }
            "border_glow" | "appearance.border_glow" => {
                if let Ok(v) = val.parse::<f32>() {
                    cfg.border_glow = v.clamp(0.0, 1.0);
                }
            }

            "motion" | "animation" | "appearance.motion" | "motion.preset" => {
                match unquote(val).to_ascii_lowercase().as_str() {
                    "snappy" => cfg.motion = MotionPreset::Snappy,
                    "smooth" => cfg.motion = MotionPreset::Smooth,
                    "calm" | "none" | "reduced" => cfg.motion = MotionPreset::Calm,
                    _ => {}
                }
            }
            "custom_stiffness" | "motion.custom_stiffness" => {
                if let Ok(v) = val.parse::<f32>() {
                    cfg.custom_stiffness = v.clamp(0.0, 1200.0);
                }
            }
            "custom_damping" | "motion.custom_damping" => {
                if let Ok(v) = val.parse::<f32>() {
                    cfg.custom_damping = v.clamp(0.0, 120.0);
                }
            }
            "hover_lift" | "motion.hover_lift" => {
                if let Ok(v) = val.parse::<f32>() {
                    cfg.hover_lift = v.clamp(0.0, 14.0);
                }
            }
            "respect_os_reduced_motion" | "motion.respect_os_reduced_motion" => {
                if let Some(b) = parse_bool(val) {
                    cfg.respect_os_reduced_motion = b;
                }
            }
            "search_morph_anim" | "motion.search_morph_anim" | "launcher.search_morph_anim" => {
                match unquote(val).to_ascii_lowercase().as_str() {
                    "morph" | "morph_from_icon" | "0" => cfg.search_morph_anim = BS_SEARCH_ANIM_MORPH,
                    "center" | "center_pop" | "1" => {
                        cfg.search_morph_anim = BS_SEARCH_ANIM_CENTER_POP
                    }
                    "instant" | "none" | "2" => cfg.search_morph_anim = BS_SEARCH_ANIM_INSTANT,
                    _ => {}
                }
            }

            "show_apps" | "shards.apps" => {
                if let Some(b) = parse_bool(val) {
                    cfg.show_apps = b;
                }
            }
            "show_pill" | "shards.pill" => {
                if let Some(b) = parse_bool(val) {
                    cfg.show_pill = b;
                }
            }
            "show_telemetry" | "shards.telemetry" => {
                if let Some(b) = parse_bool(val) {
                    cfg.show_telemetry = b;
                }
            }
            "show_ai_limits" | "shards.ai_limits" | "ai.enabled" => {
                if let Some(b) = parse_bool(val) {
                    cfg.show_ai_limits = b;
                }
            }
            "show_search_shard" | "shards.search" => {
                if let Some(b) = parse_bool(val) {
                    cfg.show_search_shard = b;
                }
            }
            "clock_24h" | "shards.clock_24h" => {
                if let Some(b) = parse_bool(val) {
                    cfg.clock_24h = b;
                }
            }
            "clock_show_seconds" | "shards.clock_show_seconds" => {
                if let Some(b) = parse_bool(val) {
                    cfg.clock_show_seconds = b;
                }
            }
            "clock_show_date" | "shards.clock_show_date" => {
                if let Some(b) = parse_bool(val) {
                    cfg.clock_show_date = b;
                }
            }
            "show_cpu" | "shards.show_cpu" => {
                if let Some(b) = parse_bool(val) {
                    cfg.show_cpu = b;
                }
            }
            "show_ram" | "shards.show_ram" => {
                if let Some(b) = parse_bool(val) {
                    cfg.show_ram = b;
                }
            }
            "show_gpu" | "shards.show_gpu" => {
                if let Some(b) = parse_bool(val) {
                    cfg.show_gpu = b;
                }
            }
            "temp_warn_c" | "shards.temp_warn_c" => {
                if let Ok(v) = val.parse::<f32>() {
                    cfg.temp_warn_c = v.clamp(45.0, 95.0);
                }
            }
            "temp_crit_c" | "shards.temp_crit_c" => {
                if let Ok(v) = val.parse::<f32>() {
                    cfg.temp_crit_c = v.clamp(55.0, 110.0);
                }
            }
            "audio_reactive_pill" | "shards.audio_reactive_pill" => {
                if let Some(b) = parse_bool(val) {
                    cfg.audio_reactive_pill = b;
                }
            }
            "thermal_pulse_glow" | "shards.thermal_pulse_glow" => {
                if let Some(b) = parse_bool(val) {
                    cfg.thermal_pulse_glow = b;
                }
            }
            "show_network_stats" | "shards.show_network_stats" => {
                if let Some(b) = parse_bool(val) {
                    cfg.show_network_stats = b;
                }
            }

            "launcher_hotkey" | "launcher.hotkey" => {
                match unquote(val).to_ascii_lowercase().as_str() {
                    "alt+space" | "alt_space" | "0" => cfg.launcher_hotkey = BS_HOTKEY_ALT_SPACE,
                    "ctrl+space" | "ctrl_space" | "1" => cfg.launcher_hotkey = BS_HOTKEY_CTRL_SPACE,
                    "win+space" | "win_space" | "2" => cfg.launcher_hotkey = BS_HOTKEY_WIN_SPACE,
                    "disabled" | "none" | "3" => cfg.launcher_hotkey = BS_HOTKEY_DISABLED,
                    _ => {}
                }
            }
            "suppress_hotkey_in_game" | "launcher.suppress_hotkey_in_game" => {
                if let Some(b) = parse_bool(val) {
                    cfg.suppress_hotkey_in_game = b;
                }
            }
            "auto_hide_in_fullscreen_game" | "launcher.auto_hide_in_fullscreen_game" => {
                if let Some(b) = parse_bool(val) {
                    cfg.auto_hide_in_fullscreen_game = b;
                }
            }
            "hide_only_game_monitor" | "launcher.hide_only_game_monitor" => {
                if let Some(b) = parse_bool(val) {
                    cfg.hide_only_game_monitor = b;
                }
            }
            "index_games" | "launcher.index_games" => {
                if let Some(b) = parse_bool(val) {
                    cfg.index_games = b;
                }
            }
            "index_apps" | "launcher.index_apps" => {
                if let Some(b) = parse_bool(val) {
                    cfg.index_apps = b;
                }
            }
            "index_windows" | "launcher.index_windows" => {
                if let Some(b) = parse_bool(val) {
                    cfg.index_windows = b;
                }
            }
            "index_commands" | "launcher.index_commands" => {
                if let Some(b) = parse_bool(val) {
                    cfg.index_commands = b;
                }
            }
            "screenshot_flyin_enabled" | "launcher.screenshot_flyin_enabled" => {
                if let Some(b) = parse_bool(val) {
                    cfg.screenshot_flyin_enabled = b;
                }
            }
            "single_monitor_prtsc" | "launcher.single_monitor_prtsc" => {
                if let Some(b) = parse_bool(val) {
                    cfg.single_monitor_prtsc = b;
                }
            }

            "auto_switch_profiles" | "profiles.auto_switch_profiles" | "edit.auto_switch_profiles" => {
                if let Some(b) = parse_bool(val) {
                    cfg.auto_switch_profiles = b;
                }
            }
            "edit_mode_snap" | "edit.snap" | "profiles.edit_mode_snap" => {
                if let Some(b) = parse_bool(val) {
                    cfg.edit_mode_snap = b;
                }
            }
            "edit_mode_snap_px" | "edit.snap_px" | "profiles.edit_mode_snap_px" => {
                if let Ok(v) = val.parse::<f32>() {
                    cfg.edit_mode_snap_px = v.clamp(4.0, 32.0);
                }
            }

            "ai_limits_source" | "ai.source" => {
                cfg.ai_limits_source = unquote(val);
            }
            "ai_limits_label" | "ai.label" => {
                let lbl = unquote(val);
                if !lbl.is_empty() {
                    cfg.ai_limits_label = lbl;
                }
            }
            "ai_poll_interval_secs" | "ai.poll_interval_secs" => {
                if let Ok(s) = val.parse::<u64>() {
                    cfg.ai_poll_interval_secs = s.clamp(5, 3600);
                }
            }
            "backdrop_blur" | "appearance.backdrop_blur" => {
                if let Some(b) = parse_bool(val) {
                    cfg.backdrop_blur = b;
                }
            }
            "replace_taskbar" | "bar.replace_taskbar" | "windows.replace_taskbar" => {
                if let Some(b) = parse_bool(val) {
                    cfg.replace_taskbar = b;
                }
            }
            "full_height_windows" | "bar.full_height_windows" | "windows.full_height_windows" => {
                if let Some(b) = parse_bool(val) {
                    cfg.full_height_windows = b;
                }
            }
            "auto_hide_bar" | "bar.auto_hide_bar" | "windows.auto_hide_bar" => {
                if let Some(b) = parse_bool(val) {
                    cfg.auto_hide_bar = b;
                }
            }
            "show_tray_shard" | "shards.tray" | "shards.show_tray" => {
                if let Some(b) = parse_bool(val) {
                    cfg.show_tray_shard = b;
                }
            }
            "replace_win_key" | "launcher.replace_win_key" | "windows.replace_win_key" => {
                if let Some(b) = parse_bool(val) {
                    cfg.replace_win_key = b;
                }
            }
            "onboarding_completed" | "windows.onboarding_completed" => {
                if let Some(b) = parse_bool(val) {
                    cfg.onboarding_completed = b;
                }
            }
            "user_greeting_name" | "appearance.user_greeting_name" | "windows.greeting_name" => {
                let name = unquote(val);
                if !name.is_empty() {
                    cfg.user_greeting_name = name;
                }
            }
            "stash_dir" | "launcher.stash_dir" => {
                cfg.stash_dir = unquote(val);
            }
            "tray_icon_style" | "shards.tray_icon_style" | "appearance.tray_icon_style" => {
                match unquote(val).to_ascii_lowercase().as_str() {
                    "dots" | "1" => cfg.tray_icon_style = TRAY_ICON_DOTS,
                    "grid" | "2" => cfg.tray_icon_style = TRAY_ICON_GRID,
                    "minimal" | "pill" | "3" => cfg.tray_icon_style = TRAY_ICON_MINIMAL,
                    _ => cfg.tray_icon_style = TRAY_ICON_CHEVRON,
                }
            }
            "power_icon_style" | "shards.power_icon_style" | "appearance.power_icon_style" => {
                match unquote(val).to_ascii_lowercase().as_str() {
                    "bolt" | "1" => cfg.power_icon_style = POWER_ICON_BOLT,
                    "ring" | "2" => cfg.power_icon_style = POWER_ICON_RING,
                    "minimal" | "3" => cfg.power_icon_style = POWER_ICON_MINIMAL,
                    _ => cfg.power_icon_style = POWER_ICON_CLASSIC,
                }
            }
            "ui_font_family" | "appearance.ui_font_family" | "appearance.font" => {
                let f = unquote(val);
                if !f.is_empty() {
                    cfg.ui_font_family = f;
                }
            }
            "button_style" | "appearance.button_style" => {
                match unquote(val).to_ascii_lowercase().as_str() {
                    "capsule" | "pill" | "1" => cfg.button_style = BTN_STYLE_CAPSULE,
                    "sharp" | "compact" | "2" => cfg.button_style = BTN_STYLE_SHARP,
                    _ => cfg.button_style = BTN_STYLE_ROUNDED,
                }
            }
            "clipboard_history_enabled" | "launcher.clipboard_history_enabled" => {
                if let Some(b) = parse_bool(val) {
                    cfg.clipboard_history_enabled = b;
                }
            }
            "clipboard_win_v_hotkey" | "launcher.clipboard_win_v_hotkey" => {
                if let Some(b) = parse_bool(val) {
                    cfg.clipboard_win_v_hotkey = b;
                }
            }
            "live_search_tools_enabled"
            | "launcher.live_search_tools_enabled"
            | "v1_tools.live_search_tools_enabled" => {
                if let Some(b) = parse_bool(val) {
                    cfg.live_search_tools_enabled = b;
                }
            }
            "show_controls_shard" | "shards.controls" | "hub.show_controls_shard" => {
                if let Some(b) = parse_bool(val) {
                    cfg.show_controls_shard = b;
                }
            }
            "controls_second_slider"
            | "shards.controls_second_slider"
            | "hub.controls_second_slider" => {
                match unquote(val).to_ascii_lowercase().as_str() {
                    "oled" | "dimmer" | "1" => cfg.controls_second_slider = CONTROLS_SLIDER2_OLED_DIMMER,
                    "brightness" | "ddc" | "2" => cfg.controls_second_slider = CONTROLS_SLIDER2_BRIGHTNESS,
                    _ => cfg.controls_second_slider = CONTROLS_SLIDER2_OFF,
                }
            }
            "pill_hub_expanded" | "shards.pill_hub_expanded" | "hub.pill_hub_expanded" => {
                if let Some(b) = parse_bool(val) {
                    cfg.pill_hub_expanded = b;
                }
            }
            "pill_show_todo_tab" | "shards.pill_show_todo_tab" | "hub.pill_show_todo_tab" => {
                if let Some(b) = parse_bool(val) {
                    cfg.pill_show_todo_tab = b;
                }
            }
            "pill_show_calendar" | "shards.pill_show_calendar" | "hub.pill_show_calendar" => {
                if let Some(b) = parse_bool(val) {
                    cfg.pill_show_calendar = b;
                }
            }
            "calendar_ics_url" | "v1_tools.calendar_ics_url" => {
                cfg.calendar_ics_url = unquote(val);
            }
            "calendar_provider" | "v1_tools.calendar_provider" => {
                match unquote(val).to_ascii_lowercase().as_str() {
                    "google" | "0" => cfg.calendar_provider = 0,
                    "outlook" | "1" => cfg.calendar_provider = 1,
                    "local" | "2" => cfg.calendar_provider = 2,
                    _ => cfg.calendar_provider = 3,
                }
            }
            k if k.starts_with("monitor_shards.m") => {
                if let Ok(idx) = k["monitor_shards.m".len()..].parse::<u32>() {
                    cfg.monitor_shards
                        .insert(idx, MonitorShardMask::from_csv(&unquote(val)));
                }
            }
            k if k.starts_with("monitor_edges.m") => {
                if let Ok(idx) = k["monitor_edges.m".len()..].parse::<u32>() {
                    if let Some(p) = BarPosition::from_str_opt(&unquote(val)) {
                        cfg.monitor_positions.insert(idx, p);
                    }
                }
            }
            _ => {}
        }
    }

    cfg
}

fn strip_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_single && !in_double => return &line[..idx],
            _ => {}
        }
    }
    line
}

pub fn write_config_toml(path: &Path, cfg: &HostConfig) -> Result<(), std::io::Error> {
    fs::write(path, serialize_config_toml_str(cfg))
}

pub fn serialize_config_toml_str(cfg: &HostConfig) -> String {
    let pos_str = cfg.position.as_str();
    let theme_str = match cfg.theme {
        ThemeMode::Dark => "dark",
        ThemeMode::Light => "light",
    };
    let motion_str = match cfg.motion {
        MotionPreset::Snappy => "snappy",
        MotionPreset::Smooth => "smooth",
        MotionPreset::Calm => "calm",
    };
    let mon_mode_str = match cfg.monitor_mode {
        BS_MONITOR_SPECIFIC => "specific",
        BS_MONITOR_ALL => "all",
        _ => "primary",
    };
    let hotkey_str = match cfg.launcher_hotkey {
        BS_HOTKEY_CTRL_SPACE => "ctrl+space",
        BS_HOTKEY_WIN_SPACE => "win+space",
        BS_HOTKEY_DISABLED => "disabled",
        _ => "alt+space",
    };
    let morph_str = match cfg.search_morph_anim {
        BS_SEARCH_ANIM_CENTER_POP => "center_pop",
        BS_SEARCH_ANIM_INSTANT => "instant",
        _ => "morph",
    };
    let accent_hex = format!("#{:02X}{:02X}{:02X}", cfg.accent_r, cfg.accent_g, cfg.accent_b);
    let escaped_source = cfg
        .ai_limits_source
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let escaped_label = cfg
        .ai_limits_label
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let escaped_greeting = cfg
        .user_greeting_name
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let escaped_stash = cfg
        .stash_dir
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let escaped_font = cfg
        .ui_font_family
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let escaped_ics = cfg
        .calendar_ics_url
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let slider2_str = match cfg.controls_second_slider {
        CONTROLS_SLIDER2_OLED_DIMMER => "oled",
        CONTROLS_SLIDER2_BRIGHTNESS => "brightness",
        _ => "off",
    };
    let cal_prov_str = match cfg.calendar_provider {
        0 => "google",
        1 => "outlook",
        2 => "local",
        _ => "both_google",
    };
    let tray_style_str = match cfg.tray_icon_style {
        TRAY_ICON_DOTS => "dots",
        TRAY_ICON_GRID => "grid",
        TRAY_ICON_MINIMAL => "minimal",
        _ => "chevron",
    };
    let power_style_str = match cfg.power_icon_style {
        POWER_ICON_BOLT => "bolt",
        POWER_ICON_RING => "ring",
        POWER_ICON_MINIMAL => "minimal",
        _ => "classic",
    };
    let btn_style_str = match cfg.button_style {
        BTN_STYLE_CAPSULE => "capsule",
        BTN_STYLE_SHARP => "sharp",
        _ => "rounded",
    };

    let mut mon_shards_block = String::new();
    if !cfg.monitor_shards.is_empty() {
        mon_shards_block.push_str("\n[monitor_shards]\n");
        for (&idx, mask) in &cfg.monitor_shards {
            mon_shards_block.push_str(&format!("m{idx} = \"{}\"\n", mask.to_csv()));
        }
    }
    if !cfg.monitor_positions.is_empty() {
        mon_shards_block.push_str("\n[monitor_edges]\n");
        for (&idx, pos) in &cfg.monitor_positions {
            mon_shards_block.push_str(&format!("m{idx} = \"{}\"\n", pos.as_str()));
        }
    }

    format!(
        r#"# BloodShard v{APP_VERSION} Configuration
# Changes are hot-reloaded automatically while BloodShard is running.

[bar]
position = "{pos_str}"                  # "bottom" or "top"
monitor_mode = "{mon_mode_str}"         # "primary", "specific", or "all"
target_monitor = {target_mon}
edge_margin = {edge_margin:.1}
horizontal_offset = {horiz_off:.1}
scale = {scale:.2}
shard_spacing = {spacing:.1}

[appearance]
theme = "{theme_str}"                   # "dark" or "light"
accent = "{accent_hex}"
use_wallpaper_accent = {wp_accent}
backdrop_blur = {backdrop_blur}         # real Windows 11 live Gaussian frosted backdrop
opacity = {opacity:.2}                  # 0.35 .. 0.98
wallpaper_tint_strength = {wp_tint:.2}  # 0.00 .. 1.00
corner_radius = {radius:.1}             # 8.0 .. 28.0
border_glow = {glow:.2}                 # 0.00 .. 1.00
ui_font_family = "{escaped_font}"
button_style = "{btn_style_str}"        # "rounded", "capsule", or "sharp"
user_greeting_name = "{escaped_greeting}"

[windows]
replace_taskbar = {replace_tb}
full_height_windows = {full_height}
auto_hide_bar = {auto_hide_bar}
replace_win_key = {replace_win_key}
onboarding_completed = {onboarding_done}

[motion]
preset = "{motion_str}"                 # "snappy", "smooth", or "calm"
custom_stiffness = {stiff:.1}           # 0 = use preset
custom_damping = {damp:.1}              # 0 = use preset
hover_lift = {lift:.1}
search_morph_anim = "{morph_str}"       # "morph", "center_pop", or "instant"
respect_os_reduced_motion = {respect_os_rm}

[shards]
search = {show_search}
apps = {show_apps}
pill = {show_pill}
telemetry = {show_telemetry}
tray = {show_tray}
tray_icon_style = "{tray_style_str}"    # "chevron", "dots", "grid", or "minimal"
power_icon_style = "{power_style_str}"  # "classic", "bolt", "ring", or "minimal"
ai_limits = {show_ai_limits}
clock_24h = {clock_24h}
clock_show_seconds = {clock_sec}
clock_show_date = {clock_date}
show_cpu = {show_cpu}
show_ram = {show_ram}
show_gpu = {show_gpu}
temp_warn_c = {t_warn:.1}
temp_crit_c = {t_crit:.1}
audio_reactive_pill = {audio_react}
thermal_pulse_glow = {thermal_pulse}
show_network_stats = {net_stats}

[launcher]
hotkey = "{hotkey_str}"                 # "alt+space", "ctrl+space", "win+space", "disabled"
suppress_hotkey_in_game = {suppress_game}
auto_hide_in_fullscreen_game = {auto_hide}
hide_only_game_monitor = {hide_only_game_mon}
index_games = {idx_games}
index_apps = {idx_apps}
index_windows = {idx_win}
index_commands = {idx_cmd}
screenshot_flyin_enabled = {flyin}
single_monitor_prtsc = {prtsc}
stash_dir = "{escaped_stash}"           # empty = %LOCALAPPDATA%\BloodShard\stash

[edit]
snap = {edit_snap}
snap_px = {edit_snap_px:.1}
auto_switch_profiles = {auto_prof}

[ai]
source = "{escaped_source}"
label = "{escaped_label}"
poll_interval_secs = {poll}

[v1_tools]
clipboard_history_enabled = {clip_en}
clipboard_win_v_hotkey = {clip_winv}
live_search_tools_enabled = {live_tools}
calendar_ics_url = "{escaped_ics}"
calendar_provider = "{cal_prov_str}"

[hub]
show_controls_shard = {show_ctrl}
controls_second_slider = "{slider2_str}"
pill_hub_expanded = {hub_exp}
pill_show_todo_tab = {show_todo}
pill_show_calendar = {show_cal}
{mon_shards_block}"#,
        target_mon = cfg.target_monitor,
        edge_margin = cfg.edge_margin,
        horiz_off = cfg.horizontal_offset,
        scale = cfg.bar_scale,
        spacing = cfg.shard_spacing,
        wp_accent = cfg.use_wallpaper_accent,
        backdrop_blur = cfg.backdrop_blur,
        opacity = cfg.opacity,
        wp_tint = cfg.wallpaper_tint_strength,
        radius = cfg.corner_radius,
        glow = cfg.border_glow,
        replace_tb = cfg.replace_taskbar,
        full_height = cfg.full_height_windows,
        auto_hide_bar = cfg.auto_hide_bar,
        replace_win_key = cfg.replace_win_key,
        onboarding_done = cfg.onboarding_completed,
        stiff = cfg.custom_stiffness,
        damp = cfg.custom_damping,
        lift = cfg.hover_lift,
        respect_os_rm = cfg.respect_os_reduced_motion,
        show_search = cfg.show_search_shard,
        show_apps = cfg.show_apps,
        show_pill = cfg.show_pill,
        show_telemetry = cfg.show_telemetry,
        show_tray = cfg.show_tray_shard,
        show_ai_limits = cfg.show_ai_limits,
        clock_24h = cfg.clock_24h,
        clock_sec = cfg.clock_show_seconds,
        clock_date = cfg.clock_show_date,
        show_cpu = cfg.show_cpu,
        show_ram = cfg.show_ram,
        show_gpu = cfg.show_gpu,
        t_warn = cfg.temp_warn_c,
        t_crit = cfg.temp_crit_c,
        audio_react = cfg.audio_reactive_pill,
        thermal_pulse = cfg.thermal_pulse_glow,
        net_stats = cfg.show_network_stats,
        suppress_game = cfg.suppress_hotkey_in_game,
        auto_hide = cfg.auto_hide_in_fullscreen_game,
        hide_only_game_mon = cfg.hide_only_game_monitor,
        idx_games = cfg.index_games,
        idx_apps = cfg.index_apps,
        idx_win = cfg.index_windows,
        idx_cmd = cfg.index_commands,
        flyin = cfg.screenshot_flyin_enabled,
        prtsc = cfg.single_monitor_prtsc,
        edit_snap = cfg.edit_mode_snap,
        edit_snap_px = cfg.edit_mode_snap_px,
        auto_prof = cfg.auto_switch_profiles,
        poll = cfg.ai_poll_interval_secs,
        clip_en = cfg.clipboard_history_enabled,
        clip_winv = cfg.clipboard_win_v_hotkey,
        live_tools = cfg.live_search_tools_enabled,
        show_ctrl = cfg.show_controls_shard,
        hub_exp = cfg.pill_hub_expanded,
        show_todo = cfg.pill_show_todo_tab,
        show_cal = cfg.pill_show_calendar,
    )
}

/// Lightweight damped harmonic oscillator matching `bloodshard_core/motion.blood`'s `Spring`
/// for smooth GPU reveal animations on host overlays (Context Menu, Window Preview Strip,
/// Bar Popovers, and the Motion Studio Live Preview).
#[derive(Debug, Clone, Copy)]
pub struct UiSpring {
    pub position: f32,
    pub velocity: f32,
    pub target: f32,
    pub stiffness: f32,
    pub damping: f32,
}

impl UiSpring {
    pub const fn new(initial: f32) -> Self {
        Self {
            position: initial,
            velocity: 0.0,
            target: initial,
            stiffness: 240.0,
            damping: 26.0,
        }
    }

    pub fn set_params(&mut self, stiffness: f32, damping: f32) {
        self.stiffness = stiffness.clamp(40.0, 1200.0);
        self.damping = damping.clamp(5.0, 100.0);
    }

    pub fn snap(&mut self, value: f32) {
        self.position = value;
        self.target = value;
        self.velocity = 0.0;
    }

    pub fn impulse(&mut self, dv: f32) {
        self.velocity += dv;
    }

    pub fn is_settled(&self) -> bool {
        (self.target - self.position).abs() <= 0.001 && self.velocity.abs() <= 0.008
    }

    pub fn step(&mut self, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        if self.is_settled() {
            self.position = self.target;
            self.velocity = 0.0;
            return;
        }
        let mut rem = dt.min(0.05);
        while rem > 0.0 {
            let h = rem.min(0.004);
            let disp = self.position - self.target;
            let accel = (-self.stiffness * disp) - (self.damping * self.velocity);
            self.velocity += accel * h;
            self.position += self.velocity * h;
            rem -= h;
        }
        if self.is_settled() {
            self.position = self.target;
            self.velocity = 0.0;
        }
    }
}
