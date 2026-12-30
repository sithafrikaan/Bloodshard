//! Live Display Topology, Monitor Profiles, Virtual Splits, Wallpaper & Trigger Config Store.
//!
//! Native Rust Win32 replacement for UltraDisplayConfigurator's display management,
//! paired with pure-Blood `display_engine.blood` zone/snap/crop/trigger math.

use crate::config::app_data_dir;
use crate::core_abi::{
    BS_SPLIT_HORIZ_TOP_BOTTOM, BS_SPLIT_NONE, BS_SPLIT_QUAD_2X2, BS_SPLIT_ULTRAWIDE_25_50_25,
    BS_SPLIT_VERT_3_COL, BS_SPLIT_VERT_50_50, BS_SPLIT_VERT_70_30, BS_WP_FIT_FILL,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Graphics::Gdi::{
    ChangeDisplaySettingsExW, EnumDisplayDevicesW, EnumDisplaySettingsExW, CDS_NORESET,
    CDS_SET_PRIMARY, CDS_UPDATEREGISTRY, DEVMODEW, DISP_CHANGE_SUCCESSFUL, DISPLAY_DEVICEW,
    DISPLAY_DEVICE_ACTIVE, DISPLAY_DEVICE_PRIMARY_DEVICE, DM_DISPLAYFREQUENCY,
    DM_DISPLAYORIENTATION, DM_PELSWIDTH, DM_PELSHEIGHT, DM_POSITION, ENUM_CURRENT_SETTINGS,
    ENUM_DISPLAY_SETTINGS_FLAGS,
};

#[allow(dead_code)]
pub fn split_preset_label(preset: u32) -> &'static str {
    match preset {
        BS_SPLIT_VERT_50_50 => "2 Cols 50/50",
        BS_SPLIT_VERT_70_30 => "2 Cols 70/30",
        BS_SPLIT_VERT_3_COL => "3 Columns",
        BS_SPLIT_ULTRAWIDE_25_50_25 => "25/50/25 Focus",
        BS_SPLIT_HORIZ_TOP_BOTTOM => "Top / Bottom",
        BS_SPLIT_QUAD_2X2 => "Quad 2×2",
        _ => "Off",
    }
}

#[allow(dead_code)]
pub fn wallpaper_fit_label(fit: u32) -> &'static str {
    match fit {
        1 => "Fit",
        2 => "Stretch",
        3 => "Center",
        4 => "Tile",
        5 => "Span All",
        _ => "Fill",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WallpaperDeliveryMode {
    #[default]
    HybridPreRendered,
    NativeComDirect,
    StitchedSpan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WallpaperSourceKind {
    #[default]
    SingleImage,
    FolderSlideshow,
    SolidColor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WallpaperFilter {
    #[default]
    None,
    Grayscale,
    Sepia,
    NightDim,
    HighContrast,
}

#[allow(dead_code)]
impl WallpaperFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Grayscale => "Grayscale",
            Self::Sepia => "Sepia",
            Self::NightDim => "Night Dim",
            Self::HighContrast => "High Contrast",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::None => Self::Grayscale,
            Self::Grayscale => Self::Sepia,
            Self::Sepia => Self::NightDim,
            Self::NightDim => Self::HighContrast,
            Self::HighContrast => Self::None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WallpaperSplitLayout {
    #[default]
    Single,
    VerticalStack,
    HorizontalStrip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WallpaperSeamStyle {
    #[default]
    Flush,
    ObsidianGap,
    CinematicBlend,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WallpaperPanelSlot {
    pub source_kind: WallpaperSourceKind,
    pub image_path: String,
    pub folder_path: String,
    pub fit_mode: u32,
    pub bezel_x: i32,
    pub bezel_y: i32,
    pub scale_pct: i32,
    pub brightness: i32,
    pub contrast: i32,
    pub filter: WallpaperFilter,
    pub solid_hex: String,
}

impl Default for WallpaperPanelSlot {
    fn default() -> Self {
        Self {
            source_kind: WallpaperSourceKind::SingleImage,
            image_path: String::new(),
            folder_path: String::new(),
            fit_mode: BS_WP_FIT_FILL,
            bezel_x: 0,
            bezel_y: 0,
            scale_pct: 100,
            brightness: 0,
            contrast: 0,
            filter: WallpaperFilter::None,
            solid_hex: "#0D1117".to_string(),
        }
    }
}

fn default_panel_count() -> u8 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitorWallpaperSpec {
    pub monitor_key: String,
    pub device_name: String,
    pub monitor_index: u32,
    pub source_kind: WallpaperSourceKind,
    pub image_path: String,
    pub folder_path: String,
    pub slideshow_minutes: u32,
    pub shuffle: bool,
    pub fit_mode: u32,
    pub bezel_x: i32,
    pub bezel_y: i32,
    pub scale_pct: i32,
    pub brightness: i32,
    pub contrast: i32,
    pub filter: WallpaperFilter,
    pub solid_hex: String,
    /// Multi-panel collage layout (`Single`, `VerticalStack`, or `HorizontalStrip`).
    pub split_layout: WallpaperSplitLayout,
    /// Number of independent wallpaper panels on this monitor (`1..=5`).
    #[serde(default = "default_panel_count")]
    pub panel_count: u8,
    /// Seam transition between adjacent panels (`Flush`, `ObsidianGap`, or `CinematicBlend`).
    pub seam_style: WallpaperSeamStyle,
    /// Extra slots for panels 2..=5 (slot index 0 is stored in the top-level fields above for full backwards compatibility).
    pub extra_panels: Vec<WallpaperPanelSlot>,
}

impl Default for MonitorWallpaperSpec {
    fn default() -> Self {
        Self {
            monitor_key: String::new(),
            device_name: String::new(),
            monitor_index: 0,
            source_kind: WallpaperSourceKind::SingleImage,
            image_path: String::new(),
            folder_path: String::new(),
            slideshow_minutes: 30,
            shuffle: true,
            fit_mode: BS_WP_FIT_FILL,
            bezel_x: 0,
            bezel_y: 0,
            scale_pct: 100,
            brightness: 0,
            contrast: 0,
            filter: WallpaperFilter::None,
            solid_hex: "#0D1117".to_string(),
            split_layout: WallpaperSplitLayout::Single,
            panel_count: 1,
            seam_style: WallpaperSeamStyle::Flush,
            extra_panels: Vec::new(),
        }
    }
}

impl MonitorWallpaperSpec {
    pub fn effective_panel_count(&self) -> usize {
        if self.split_layout == WallpaperSplitLayout::Single {
            1
        } else {
            (self.panel_count as usize).clamp(1, 5)
        }
    }

    pub fn set_panel_count(&mut self, count: u8, is_portrait: bool) {
        let clamped = count.clamp(1, 5);
        self.panel_count = clamped;
        if clamped <= 1 {
            self.split_layout = WallpaperSplitLayout::Single;
        } else if self.split_layout == WallpaperSplitLayout::Single {
            self.split_layout = if is_portrait {
                WallpaperSplitLayout::VerticalStack
            } else {
                WallpaperSplitLayout::HorizontalStrip
            };
        }
        while self.extra_panels.len() + 1 < clamped as usize {
            self.extra_panels.push(WallpaperPanelSlot::default());
        }
    }

    pub fn get_panel_slot(&self, slot_idx: usize) -> WallpaperPanelSlot {
        if slot_idx == 0 {
            WallpaperPanelSlot {
                source_kind: self.source_kind,
                image_path: self.image_path.clone(),
                folder_path: self.folder_path.clone(),
                fit_mode: self.fit_mode,
                bezel_x: self.bezel_x,
                bezel_y: self.bezel_y,
                scale_pct: self.scale_pct,
                brightness: self.brightness,
                contrast: self.contrast,
                filter: self.filter,
                solid_hex: self.solid_hex.clone(),
            }
        } else {
            self.extra_panels
                .get(slot_idx - 1)
                .cloned()
                .unwrap_or_default()
        }
    }

    pub fn set_panel_slot(&mut self, slot_idx: usize, slot: WallpaperPanelSlot) {
        if slot_idx == 0 {
            self.source_kind = slot.source_kind;
            self.image_path = slot.image_path;
            self.folder_path = slot.folder_path;
            self.fit_mode = slot.fit_mode;
            self.bezel_x = slot.bezel_x;
            self.bezel_y = slot.bezel_y;
            self.scale_pct = slot.scale_pct;
            self.brightness = slot.brightness;
            self.contrast = slot.contrast;
            self.filter = slot.filter;
            self.solid_hex = slot.solid_hex;
        } else {
            let need = slot_idx;
            while self.extra_panels.len() < need {
                self.extra_panels.push(WallpaperPanelSlot::default());
            }
            self.extra_panels[slot_idx - 1] = slot;
        }
    }

    pub fn any_panel_configured(&self) -> bool {
        let n = self.effective_panel_count();
        for i in 0..n {
            let s = self.get_panel_slot(i);
            if s.source_kind == WallpaperSourceKind::SolidColor
                || (!s.image_path.is_empty() && std::path::Path::new(&s.image_path).is_file())
            {
                return true;
            }
        }
        false
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WallpaperProfile {
    pub name: String,
    pub delivery_mode: WallpaperDeliveryMode,
    pub background_hex: String,
    pub monitors: Vec<MonitorWallpaperSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedDisplayEntry {
    pub device_name: String,
    pub friendly_name: String,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub pos_x: i32,
    pub pos_y: i32,
    pub orientation: u32, // 0=0, 1=90, 2=180, 3=270
    pub is_primary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedMonitorProfile {
    pub name: String,
    pub linked_wallpaper_profile: Option<String>,
    pub displays: Vec<SavedDisplayEntry>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct MonitorSplitSpec {
    pub preset: u32,
    pub padding_px: i32,
}

impl Default for MonitorSplitSpec {
    fn default() -> Self {
        Self {
            preset: BS_SPLIT_NONE,
            padding_px: 8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum FadeMode {
    #[default]
    NonPrimary,
    FollowCursor,
    Selected,
}

#[allow(dead_code)]
impl FadeMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::NonPrimary => "Non-Primary",
            Self::FollowCursor => "Follow Cursor",
            Self::Selected => "Selected",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorFadeConfig {
    pub enabled: bool,
    pub mode: FadeMode,
    pub opacity_pct: u8,
    pub dimmed_devices: Vec<String>,
}

impl Default for MonitorFadeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: FadeMode::NonPrimary,
            opacity_pct: 55,
            dimmed_devices: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowSnapConfig {
    pub enabled: bool,
    pub snap_dist_px: i32,
    pub snap_monitor_edges: bool,
    pub snap_virtual_splits: bool,
    pub hold_shift_bypass: bool,
}

impl Default for WindowSnapConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            snap_dist_px: 18,
            snap_monitor_edges: true,
            snap_virtual_splits: true,
            hold_shift_bypass: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedWindowEntry {
    pub process_name: String,
    pub title_hint: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub is_maximized: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowPositionProfile {
    pub name: String,
    pub windows: Vec<SavedWindowEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TriggerAction {
    #[default]
    MoveToZone,
    MoveToMonitor,
    MaximizeOnMonitor,
    CenterOnMonitor,
    AlwaysOnTop,
    Transparency85,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowTriggerRule {
    pub name: String,
    pub enabled: bool,
    pub process_filter: String,
    pub title_filter: String,
    pub action: TriggerAction,
    pub target_monitor_index: u32,
    pub target_zone_index: u32,
}

/// Complete persistent Display, Wallpaper, Snapping, Fading & Trigger state for BloodShard v1.0.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplaySuiteConfig {
    pub delivery_mode: WallpaperDeliveryMode,
    pub anti_reset_guard: bool,
    pub desktop_bg_hex: String,
    pub monitor_wallpapers: Vec<MonitorWallpaperSpec>,
    pub wallpaper_profiles: Vec<WallpaperProfile>,
    pub monitor_profiles: Vec<SavedMonitorProfile>,
    pub active_monitor_profile: String,
    pub virtual_splits: BTreeMap<u32, MonitorSplitSpec>,
    pub window_snap: WindowSnapConfig,
    pub monitor_fade: MonitorFadeConfig,
    pub window_profiles: Vec<WindowPositionProfile>,
    pub triggers: Vec<WindowTriggerRule>,
}

impl Default for DisplaySuiteConfig {
    fn default() -> Self {
        Self {
            delivery_mode: WallpaperDeliveryMode::HybridPreRendered,
            anti_reset_guard: true,
            desktop_bg_hex: "#0D1117".to_string(),
            monitor_wallpapers: Vec::new(),
            wallpaper_profiles: Vec::new(),
            monitor_profiles: Vec::new(),
            active_monitor_profile: String::new(),
            virtual_splits: BTreeMap::new(),
            window_snap: WindowSnapConfig::default(),
            monitor_fade: MonitorFadeConfig::default(),
            window_profiles: Vec::new(),
            triggers: Vec::new(),
        }
    }
}

impl DisplaySuiteConfig {
    pub fn path() -> PathBuf {
        app_data_dir().join("display_suite.json")
    }

    pub fn load_or_default() -> Self {
        let p = Self::path();
        if let Ok(text) = fs::read_to_string(&p) {
            if let Ok(parsed) = serde_json::from_str::<Self>(&text) {
                return parsed;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        let p = Self::path();
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(p, json);
        }
    }

    pub fn split_for_monitor(&self, mon_idx: u32) -> MonitorSplitSpec {
        self.virtual_splits
            .get(&mon_idx)
            .copied()
            .unwrap_or_default()
    }

    pub fn set_split_for_monitor(&mut self, mon_idx: u32, preset: u32, padding_px: i32) {
        self.virtual_splits.insert(
            mon_idx,
            MonitorSplitSpec {
                preset: preset.min(BS_SPLIT_QUAD_2X2),
                padding_px: padding_px.clamp(0, 48),
            },
        );
    }

    pub fn wallpaper_for_monitor_mut(
        &mut self,
        mon_idx: u32,
        device_name: &str,
        monitor_key: &str,
    ) -> &mut MonitorWallpaperSpec {
        if let Some(pos) = self.monitor_wallpapers.iter().position(|w| {
            (!monitor_key.is_empty() && w.monitor_key.eq_ignore_ascii_case(monitor_key))
                || (!device_name.is_empty() && w.device_name.eq_ignore_ascii_case(device_name))
                || w.monitor_index == mon_idx
        }) {
            let w = &mut self.monitor_wallpapers[pos];
            if !monitor_key.is_empty() {
                w.monitor_key = monitor_key.to_string();
            }
            if !device_name.is_empty() {
                w.device_name = device_name.to_string();
            }
            w.monitor_index = mon_idx;
            return &mut self.monitor_wallpapers[pos];
        }
        self.monitor_wallpapers.push(MonitorWallpaperSpec {
            monitor_key: if !monitor_key.is_empty() {
                monitor_key.to_string()
            } else {
                device_name.to_string()
            },
            device_name: device_name.to_string(),
            monitor_index: mon_idx,
            ..Default::default()
        });
        self.monitor_wallpapers.last_mut().unwrap()
    }
}

/// Live queried Win32 display mode & topology entry.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct LiveDisplayMode {
    pub device_name: String,
    pub friendly_name: String,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub pos_x: i32,
    pub pos_y: i32,
    pub orientation: u32,
    pub is_primary: bool,
    pub supported_rates_hz: Vec<u32>,
}

/// Enumerates all active physical displays via `EnumDisplayDevicesW` + `EnumDisplaySettingsExW`.
pub fn query_live_display_modes() -> Vec<LiveDisplayMode> {
    let mut out = Vec::new();
    unsafe {
        let mut dev_idx = 0u32;
        loop {
            let mut dd = DISPLAY_DEVICEW {
                cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
                ..Default::default()
            };
            if !EnumDisplayDevicesW(PCWSTR::null(), dev_idx, &mut dd, 0).as_bool() {
                break;
            }
            dev_idx += 1;
            if (dd.StateFlags & DISPLAY_DEVICE_ACTIVE) == 0 {
                continue;
            }
            let dev_name = utf16_cstr(&dd.DeviceName);
            let is_primary = (dd.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE) != 0;

            let mut friendly = utf16_cstr(&dd.DeviceString);
            let dev_h = HSTRING::from(&dev_name);
            let mut mon_dd = DISPLAY_DEVICEW {
                cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
                ..Default::default()
            };
            if EnumDisplayDevicesW(PCWSTR(dev_h.as_ptr()), 0, &mut mon_dd, 0).as_bool() {
                let mf = utf16_cstr(&mon_dd.DeviceString);
                if !mf.is_empty() {
                    friendly = mf;
                }
            }

            let mut dm = DEVMODEW {
                dmSize: std::mem::size_of::<DEVMODEW>() as u16,
                ..Default::default()
            };
            if !EnumDisplaySettingsExW(
                PCWSTR(dev_h.as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut dm,
                ENUM_DISPLAY_SETTINGS_FLAGS(0),
            )
            .as_bool()
            {
                continue;
            }

            let (pos_x, pos_y, orientation) = (
                dm.Anonymous1.Anonymous2.dmPosition.x,
                dm.Anonymous1.Anonymous2.dmPosition.y,
                dm.Anonymous1.Anonymous2.dmDisplayOrientation.0,
            );
            let cur_w = dm.dmPelsWidth;
            let cur_h = dm.dmPelsHeight;
            let cur_hz = dm.dmDisplayFrequency;

            // Collect available refresh rates for the current resolution
            let mut rates = Vec::new();
            let mut mode_idx = 0u32;
            loop {
                let mut cand = DEVMODEW {
                    dmSize: std::mem::size_of::<DEVMODEW>() as u16,
                    ..Default::default()
                };
                if !EnumDisplaySettingsExW(
                    PCWSTR(dev_h.as_ptr()),
                    windows::Win32::Graphics::Gdi::ENUM_DISPLAY_SETTINGS_MODE(mode_idx),
                    &mut cand,
                    ENUM_DISPLAY_SETTINGS_FLAGS(0),
                )
                .as_bool()
                {
                    break;
                }
                mode_idx += 1;
                if cand.dmPelsWidth == cur_w
                    && cand.dmPelsHeight == cur_h
                    && cand.dmDisplayFrequency >= 30
                    && !rates.contains(&cand.dmDisplayFrequency)
                {
                    rates.push(cand.dmDisplayFrequency);
                }
            }
            rates.sort_unstable();

            out.push(LiveDisplayMode {
                device_name: dev_name,
                friendly_name: friendly,
                width: cur_w,
                height: cur_h,
                refresh_hz: cur_hz,
                pos_x,
                pos_y,
                orientation,
                is_primary,
                supported_rates_hz: rates,
            });
        }
    }
    out
}

/// Captures the current live multi-monitor layout into a `SavedMonitorProfile`.
pub fn capture_current_monitor_profile(
    name: &str,
    linked_wallpaper_profile: Option<String>,
) -> SavedMonitorProfile {
    let displays = query_live_display_modes()
        .into_iter()
        .map(|d| SavedDisplayEntry {
            device_name: d.device_name,
            friendly_name: d.friendly_name,
            width: d.width,
            height: d.height,
            refresh_hz: d.refresh_hz,
            pos_x: d.pos_x,
            pos_y: d.pos_y,
            orientation: d.orientation,
            is_primary: d.is_primary,
        })
        .collect();
    SavedMonitorProfile {
        name: name.to_string(),
        linked_wallpaper_profile,
        displays,
    }
}

/// Atomically applies a single monitor's refresh rate, resolution, orientation, or position.
#[allow(dead_code)]
pub fn apply_single_display_entry(entry: &SavedDisplayEntry) -> bool {
    apply_display_entries(std::slice::from_ref(entry))
}

/// Atomically applies a multi-monitor topology profile via `ChangeDisplaySettingsExW`.
pub fn apply_display_entries(entries: &[SavedDisplayEntry]) -> bool {
    if entries.is_empty() {
        return false;
    }
    let mut staged = 0usize;
    unsafe {
        for entry in entries {
            let dev_h = HSTRING::from(&entry.device_name);
            let mut dm = DEVMODEW {
                dmSize: std::mem::size_of::<DEVMODEW>() as u16,
                ..Default::default()
            };
            if !EnumDisplaySettingsExW(
                PCWSTR(dev_h.as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut dm,
                ENUM_DISPLAY_SETTINGS_FLAGS(0),
            )
            .as_bool()
            {
                continue;
            }
            dm.dmPelsWidth = entry.width;
            dm.dmPelsHeight = entry.height;
            dm.dmDisplayFrequency = entry.refresh_hz;
            dm.Anonymous1.Anonymous2.dmPosition.x = entry.pos_x;
            dm.Anonymous1.Anonymous2.dmPosition.y = entry.pos_y;
            dm.Anonymous1.Anonymous2.dmDisplayOrientation =
                windows::Win32::Graphics::Gdi::DEVMODE_DISPLAY_ORIENTATION(entry.orientation % 4);
            dm.dmFields = DM_PELSWIDTH
                | DM_PELSHEIGHT
                | DM_DISPLAYFREQUENCY
                | DM_POSITION
                | DM_DISPLAYORIENTATION;

            let mut flags = CDS_UPDATEREGISTRY | CDS_NORESET;
            if entry.is_primary {
                flags |= CDS_SET_PRIMARY;
            }
            let res = ChangeDisplaySettingsExW(
                PCWSTR(dev_h.as_ptr()),
                Some(&dm),
                None,
                flags,
                None,
            );
            if res == DISP_CHANGE_SUCCESSFUL {
                staged += 1;
            }
        }
        if staged == 0 {
            return false;
        }
        let commit = ChangeDisplaySettingsExW(
            PCWSTR::null(),
            None,
            None,
            windows::Win32::Graphics::Gdi::CDS_TYPE(0),
            None,
        );
        commit == DISP_CHANGE_SUCCESSFUL
    }
}

fn utf16_cstr(slice: &[u16]) -> String {
    let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..len]).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_suite_config_json_roundtrip() {
        let mut cfg = DisplaySuiteConfig::default();
        cfg.set_split_for_monitor(1, BS_SPLIT_HORIZ_TOP_BOTTOM, 10);
        cfg.monitor_fade.enabled = true;
        cfg.monitor_fade.opacity_pct = 62;
        cfg.triggers.push(WindowTriggerRule {
            name: "Discord Side Bottom".to_string(),
            enabled: true,
            process_filter: "discord".to_string(),
            title_filter: String::new(),
            action: TriggerAction::MoveToZone,
            target_monitor_index: 1,
            target_zone_index: 1,
        });
        let json = serde_json::to_string_pretty(&cfg).unwrap();
        let parsed: DisplaySuiteConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.split_for_monitor(1).preset, BS_SPLIT_HORIZ_TOP_BOTTOM);
        assert_eq!(parsed.split_for_monitor(1).padding_px, 10);
        assert!(parsed.monitor_fade.enabled);
        assert_eq!(parsed.monitor_fade.opacity_pct, 62);
        assert_eq!(parsed.triggers.len(), 1);
        assert_eq!(parsed.triggers[0].process_filter, "discord");
    }
}
