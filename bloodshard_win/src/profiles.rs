//! Named Profiles & Persistent Pinned Items Store (`%LOCALAPPDATA%\BloodShard\profiles.toml`)
//! for BloodShard v0.03.
//!
//! Persists:
//! - `active_profile: String`
//! - `pinned_dock: Vec<PinnedDockItem>` (ordered, supports pin / unpin / reorder)
//! - `pinned_search: Vec<PinnedSearchItem>` (Start-Menu Pinned Grid for apps, games, folders, URLs, files, commands)
//! - `profiles: Vec<NamedProfile>` (pre-seeded with Default, Work, Gaming, Minimal presets + custom profiles,
//!   including per-shard `ShardLayoutOverride` custom positions / monitor indices / fused groups)

#![allow(dead_code)]

use crate::config::{app_data_dir, BarPosition, HostConfig, MotionPreset, ThemeMode};
use crate::core_abi::{
    BS_CAT_APP, BS_CAT_COMMAND, BS_HOTKEY_ALT_SPACE, BS_HOTKEY_CTRL_SPACE, BS_HOTKEY_DISABLED,
    BS_HOTKEY_WIN_SPACE, BS_MONITOR_ALL, BS_MONITOR_PRIMARY, BS_MONITOR_SPECIFIC,
    BS_SEARCH_ANIM_CENTER_POP, BS_SEARCH_ANIM_INSTANT, BS_SEARCH_ANIM_MORPH,
};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedDockItem {
    pub id: String,
    pub title: String,
    pub target: String,
    pub icon_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedSearchItem {
    pub id: String,
    pub title: String,
    pub target: String,
    pub category: u32,
    pub subtitle: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShardLayoutOverride {
    pub shard_id: u32,
    pub monitor_index: u32,
    pub x: f32,
    pub y: f32,
    pub fused_group: i32,
    pub has_custom_pos: bool,
}

#[derive(Debug, Clone)]
pub struct NamedProfile {
    pub name: String,
    pub config: HostConfig,
    pub shard_layouts: Vec<ShardLayoutOverride>,
    pub auto_trigger: String,
}

pub struct ProfileStore {
    path: PathBuf,
    pub active_profile: String,
    pub pinned_dock: Vec<PinnedDockItem>,
    pub pinned_search: Vec<PinnedSearchItem>,
    pub profiles: Vec<NamedProfile>,
}

pub fn profiles_path() -> PathBuf {
    app_data_dir().join("profiles.toml")
}

impl ProfileStore {
    /// Loads `%LOCALAPPDATA%\BloodShard\profiles.toml`, or creates it with the 4
    /// built-in presets (`Default`, `Work`, `Gaming`, `Minimal`) and starter pins.
    pub fn load_or_create() -> Self {
        Self::load_or_create_at(profiles_path())
    }

    pub fn load_or_create_at(path: PathBuf) -> Self {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        if path.exists() {
            if let Ok(text) = fs::read_to_string(&path) {
                let mut store = parse_profiles_toml(&text, path.clone());
                store.ensure_builtin_presets();
                return store;
            }
        }

        let store = Self::with_defaults(path);
        let _ = store.save();
        store
    }

    pub fn with_defaults(path: PathBuf) -> Self {
        Self {
            path,
            active_profile: "Default".to_string(),
            pinned_dock: default_pinned_dock(),
            pinned_search: default_pinned_search(),
            profiles: builtin_profiles(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn save(&self) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let content = serialize_profiles_toml(self);
        fs::write(&self.path, content)
    }

    pub fn active_profile(&self) -> &str {
        &self.active_profile
    }

    pub fn active(&self) -> Option<&NamedProfile> {
        self.profiles
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(&self.active_profile))
            .or_else(|| self.profiles.first())
    }

    pub fn profile_names(&self) -> Vec<String> {
        self.profiles.iter().map(|p| p.name.clone()).collect()
    }

    /// Switches `active_profile` by name (case-insensitive) and returns the selected profile.
    pub fn switch_profile(&mut self, name: &str) -> Option<&NamedProfile> {
        let idx = self
            .profiles
            .iter()
            .position(|p| p.name.eq_ignore_ascii_case(name.trim()))?;
        self.active_profile = self.profiles[idx].name.clone();
        self.profiles.get(idx)
    }

    /// Updates the currently active profile's config and shard layout overrides in place.
    pub fn update_active(
        &mut self,
        config: HostConfig,
        shard_layouts: Vec<ShardLayoutOverride>,
    ) {
        let active_name = self.active_profile.clone();
        self.save_profile(&active_name, config, shard_layouts, None);
    }

    /// Saves (updates existing or inserts new) a named profile.
    pub fn save_profile(
        &mut self,
        name: &str,
        config: HostConfig,
        shard_layouts: Vec<ShardLayoutOverride>,
        auto_trigger: Option<String>,
    ) {
        let clean = name.trim();
        if clean.is_empty() {
            return;
        }
        if let Some(existing) = self
            .profiles
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(clean))
        {
            existing.config = config;
            existing.shard_layouts = shard_layouts;
            if let Some(trig) = auto_trigger {
                existing.auto_trigger = trig;
            }
        } else {
            self.profiles.push(NamedProfile {
                name: clean.to_string(),
                config,
                shard_layouts,
                auto_trigger: auto_trigger.unwrap_or_default(),
            });
        }
    }

    /// Creates a new named profile and switches to it. Returns `false` if name is empty or duplicate.
    pub fn create_profile(
        &mut self,
        name: &str,
        config: HostConfig,
        shard_layouts: Vec<ShardLayoutOverride>,
        auto_trigger: String,
    ) -> bool {
        let clean = name.trim();
        if clean.is_empty()
            || self
                .profiles
                .iter()
                .any(|p| p.name.eq_ignore_ascii_case(clean))
        {
            return false;
        }
        self.profiles.push(NamedProfile {
            name: clean.to_string(),
            config,
            shard_layouts,
            auto_trigger,
        });
        self.active_profile = clean.to_string();
        true
    }

    /// Convenience helper matching Studio's "+ Save Current as New Profile".
    /// If `name` is empty, auto-generates `"Custom 1"`, `"Custom 2"`, etc.
    pub fn save_current_as(
        &mut self,
        name: &str,
        config: HostConfig,
        shard_layouts: Vec<ShardLayoutOverride>,
    ) -> String {
        let clean = name.trim();
        let chosen = if clean.is_empty() {
            let mut n = 1usize;
            loop {
                let candidate = format!("Custom {n}");
                if !self
                    .profiles
                    .iter()
                    .any(|p| p.name.eq_ignore_ascii_case(&candidate))
                {
                    break candidate;
                }
                n += 1;
            }
        } else {
            clean.to_string()
        };

        self.save_profile(&chosen, config, shard_layouts, None);
        self.active_profile = chosen.clone();
        chosen
    }

    /// Deletes a profile by name. Built-in `"Default"` cannot be deleted.
    /// If deleting the active profile, falls back cleanly to `"Default"`.
    pub fn delete_profile(&mut self, name: &str) -> bool {
        let clean = name.trim();
        if clean.eq_ignore_ascii_case("default") {
            return false;
        }
        let Some(idx) = self
            .profiles
            .iter()
            .position(|p| p.name.eq_ignore_ascii_case(clean))
        else {
            return false;
        };
        let removed_name = self.profiles.remove(idx).name;
        if self.active_profile.eq_ignore_ascii_case(&removed_name) {
            self.active_profile = "Default".to_string();
        }
        true
    }

    // --- Dock Pinning (Ordered) ---

    pub fn pinned_dock(&self) -> &[PinnedDockItem] {
        &self.pinned_dock
    }

    pub fn is_dock_pinned(&self, id_or_target: &str) -> bool {
        let q = id_or_target.trim();
        if q.is_empty() {
            return false;
        }
        self.pinned_dock
            .iter()
            .any(|p| p.id.eq_ignore_ascii_case(q) || p.target.eq_ignore_ascii_case(q))
    }

    pub fn pin_dock(&mut self, item: PinnedDockItem) -> bool {
        if item.target.trim().is_empty() {
            return false;
        }
        if self.is_dock_pinned(&item.id) || self.is_dock_pinned(&item.target) {
            return false;
        }
        self.pinned_dock.push(item);
        true
    }

    pub fn unpin_dock(&mut self, id_or_target: &str) -> bool {
        let q = id_or_target.trim();
        let before = self.pinned_dock.len();
        self.pinned_dock
            .retain(|p| !p.id.eq_ignore_ascii_case(q) && !p.target.eq_ignore_ascii_case(q));
        self.pinned_dock.len() != before
    }

    pub fn move_dock_pin(&mut self, from: usize, to: usize) -> bool {
        let len = self.pinned_dock.len();
        if from >= len || to >= len {
            return false;
        }
        if from == to {
            return true;
        }
        let item = self.pinned_dock.remove(from);
        self.pinned_dock.insert(to, item);
        true
    }

    // --- Search Start-Menu Pinned Grid ---

    pub fn pinned_search(&self) -> &[PinnedSearchItem] {
        &self.pinned_search
    }

    pub fn is_search_pinned(&self, id_or_target: &str) -> bool {
        let q = id_or_target.trim();
        if q.is_empty() {
            return false;
        }
        self.pinned_search
            .iter()
            .any(|p| p.id.eq_ignore_ascii_case(q) || p.target.eq_ignore_ascii_case(q))
    }

    pub fn pin_search(&mut self, item: PinnedSearchItem) -> bool {
        if item.target.trim().is_empty() && item.id.trim().is_empty() {
            return false;
        }
        if self.is_search_pinned(&item.id) || self.is_search_pinned(&item.target) {
            return false;
        }
        self.pinned_search.push(item);
        true
    }

    pub fn unpin_search(&mut self, id_or_target: &str) -> bool {
        let q = id_or_target.trim();
        let before = self.pinned_search.len();
        self.pinned_search
            .retain(|p| !p.id.eq_ignore_ascii_case(q) && !p.target.eq_ignore_ascii_case(q));
        self.pinned_search.len() != before
    }

    /// Toggles an item's pinned status in the Search Start-Menu grid.
    /// Returns `true` if the item is now pinned, `false` if it was unpinned.
    pub fn toggle_search_pin(&mut self, item: PinnedSearchItem) -> bool {
        if self.is_search_pinned(&item.id) || self.is_search_pinned(&item.target) {
            self.unpin_search(&item.id);
            self.unpin_search(&item.target);
            false
        } else {
            self.pinned_search.push(item);
            true
        }
    }

    fn ensure_builtin_presets(&mut self) {
        for preset in builtin_profiles() {
            if !self
                .profiles
                .iter()
                .any(|p| p.name.eq_ignore_ascii_case(&preset.name))
            {
                self.profiles.push(preset);
            }
        }
        if !self
            .profiles
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(&self.active_profile))
        {
            self.active_profile = "Default".to_string();
        }
    }
}

fn default_pinned_dock() -> Vec<PinnedDockItem> {
    vec![
        PinnedDockItem {
            id: "dock:explorer".to_string(),
            title: "Files".to_string(),
            target: "explorer.exe".to_string(),
            icon_path: r"C:\Windows\explorer.exe".to_string(),
        },
        PinnedDockItem {
            id: "dock:terminal".to_string(),
            title: "Terminal".to_string(),
            target: "wt.exe".to_string(),
            icon_path: r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe".to_string(),
        },
        PinnedDockItem {
            id: "dock:edge".to_string(),
            title: "Edge".to_string(),
            target: "msedge.exe".to_string(),
            icon_path: r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe".to_string(),
        },
    ]
}

fn default_pinned_search() -> Vec<PinnedSearchItem> {
    vec![
        PinnedSearchItem {
            id: "search:files".to_string(),
            title: "File Explorer".to_string(),
            target: "explorer.exe".to_string(),
            category: BS_CAT_APP,
            subtitle: "Windows Files".to_string(),
        },
        PinnedSearchItem {
            id: "search:terminal".to_string(),
            title: "Windows Terminal".to_string(),
            target: "wt.exe".to_string(),
            category: BS_CAT_APP,
            subtitle: "PowerShell & CLI".to_string(),
        },
        PinnedSearchItem {
            id: "search:settings".to_string(),
            title: "Windows Settings".to_string(),
            target: "ms-settings:".to_string(),
            category: BS_CAT_APP,
            subtitle: "System & Display".to_string(),
        },
        PinnedSearchItem {
            id: "search:studio".to_string(),
            title: "BloodShard Studio".to_string(),
            target: "cmd:open_studio".to_string(),
            category: BS_CAT_COMMAND,
            subtitle: "Customize Glass & Shards".to_string(),
        },
    ]
}

fn builtin_profiles() -> Vec<NamedProfile> {
    let default_cfg = HostConfig::default();

    let mut work_cfg = HostConfig::default();
    work_cfg.motion = MotionPreset::Smooth;
    work_cfg.accent_r = 56;
    work_cfg.accent_g = 189;
    work_cfg.accent_b = 248; // Crisp cyan
    work_cfg.show_ai_limits = true;
    work_cfg.show_telemetry = true;
    work_cfg.show_search_shard = true;
    work_cfg.clock_24h = true;

    let mut gaming_cfg = HostConfig::default();
    gaming_cfg.motion = MotionPreset::Snappy;
    gaming_cfg.accent_r = 225;
    gaming_cfg.accent_g = 29;
    gaming_cfg.accent_b = 72; // Blood Crimson
    gaming_cfg.show_telemetry = true;
    gaming_cfg.show_ai_limits = false;
    gaming_cfg.suppress_hotkey_in_game = true;
    gaming_cfg.auto_hide_in_fullscreen_game = true;
    gaming_cfg.temp_warn_c = 72.0;
    gaming_cfg.temp_crit_c = 85.0;

    let mut minimal_cfg = HostConfig::default();
    minimal_cfg.motion = MotionPreset::Calm;
    minimal_cfg.show_apps = true;
    minimal_cfg.show_pill = true;
    minimal_cfg.show_telemetry = false;
    minimal_cfg.show_ai_limits = false;
    minimal_cfg.show_search_shard = false;
    minimal_cfg.opacity = 0.68;
    minimal_cfg.border_glow = 0.25;

    vec![
        NamedProfile {
            name: "Default".to_string(),
            config: default_cfg,
            shard_layouts: Vec::new(),
            auto_trigger: String::new(),
        },
        NamedProfile {
            name: "Work".to_string(),
            config: work_cfg,
            shard_layouts: Vec::new(),
            auto_trigger: "work".to_string(),
        },
        NamedProfile {
            name: "Gaming".to_string(),
            config: gaming_cfg,
            shard_layouts: Vec::new(),
            auto_trigger: "fullscreen_game".to_string(),
        },
        NamedProfile {
            name: "Minimal".to_string(),
            config: minimal_cfg,
            shard_layouts: Vec::new(),
            auto_trigger: String::new(),
        },
    ]
}

// ---------------------------------------------------------------------------
// Clean TOML Serialization & Parsing (zero external dependencies)
// ---------------------------------------------------------------------------

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "")
}

fn unquote(val: &str) -> String {
    let trimmed = val.trim();
    if (trimmed.starts_with('"') && trimmed.ends_with('"'))
        || (trimmed.starts_with('\'') && trimmed.ends_with('\''))
    {
        if trimmed.len() >= 2 {
            return trimmed[1..trimmed.len() - 1]
                .replace("\\n", "\n")
                .replace("\\\"", "\"")
                .replace("\\\\", "\\");
        }
    }
    trimmed.to_string()
}

fn parse_bool(val: &str) -> Option<bool> {
    match val.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Some(true),
        "false" | "0" | "no" => Some(false),
        _ => None,
    }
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

pub fn serialize_profiles_toml(store: &ProfileStore) -> String {
    let mut out = String::with_capacity(4096);
    out.push_str("# BloodShard v0.03 Profiles & Pinned Items Store\n");
    out.push_str(&format!("active_profile = \"{}\"\n\n", esc(&store.active_profile)));

    for item in &store.pinned_dock {
        out.push_str("[[pinned_dock]]\n");
        out.push_str(&format!("id = \"{}\"\n", esc(&item.id)));
        out.push_str(&format!("title = \"{}\"\n", esc(&item.title)));
        out.push_str(&format!("target = \"{}\"\n", esc(&item.target)));
        out.push_str(&format!("icon_path = \"{}\"\n\n", esc(&item.icon_path)));
    }

    for item in &store.pinned_search {
        out.push_str("[[pinned_search]]\n");
        out.push_str(&format!("id = \"{}\"\n", esc(&item.id)));
        out.push_str(&format!("title = \"{}\"\n", esc(&item.title)));
        out.push_str(&format!("target = \"{}\"\n", esc(&item.target)));
        out.push_str(&format!("category = {}\n", item.category));
        out.push_str(&format!("subtitle = \"{}\"\n\n", esc(&item.subtitle)));
    }

    for prof in &store.profiles {
        let c = &prof.config;
        let pos_str = c.position.as_str();
        let theme_str = match c.theme {
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
        };
        let motion_str = match c.motion {
            MotionPreset::Snappy => "snappy",
            MotionPreset::Smooth => "smooth",
            MotionPreset::Calm => "calm",
        };
        let mon_mode_str = match c.monitor_mode {
            BS_MONITOR_SPECIFIC => "specific",
            BS_MONITOR_ALL => "all",
            _ => "primary",
        };
        let hotkey_str = match c.launcher_hotkey {
            BS_HOTKEY_CTRL_SPACE => "ctrl+space",
            BS_HOTKEY_WIN_SPACE => "win+space",
            BS_HOTKEY_DISABLED => "disabled",
            _ => "alt+space",
        };
        let morph_str = match c.search_morph_anim {
            BS_SEARCH_ANIM_CENTER_POP => "center_pop",
            BS_SEARCH_ANIM_INSTANT => "instant",
            _ => "morph",
        };
        let accent_hex = format!("#{:02X}{:02X}{:02X}", c.accent_r, c.accent_g, c.accent_b);

        out.push_str("[[profile]]\n");
        out.push_str(&format!("name = \"{}\"\n", esc(&prof.name)));
        out.push_str(&format!("auto_trigger = \"{}\"\n", esc(&prof.auto_trigger)));
        out.push_str(&format!("position = \"{pos_str}\"\n"));
        out.push_str(&format!("theme = \"{theme_str}\"\n"));
        out.push_str(&format!("motion = \"{motion_str}\"\n"));
        out.push_str(&format!("accent = \"{accent_hex}\"\n"));
        out.push_str(&format!("use_wallpaper_accent = {}\n", c.use_wallpaper_accent));
        out.push_str(&format!("opacity = {:.2}\n", c.opacity));
        out.push_str(&format!(
            "wallpaper_tint_strength = {:.2}\n",
            c.wallpaper_tint_strength
        ));
        out.push_str(&format!("corner_radius = {:.1}\n", c.corner_radius));
        out.push_str(&format!("border_glow = {:.2}\n", c.border_glow));
        out.push_str(&format!("monitor_mode = \"{mon_mode_str}\"\n"));
        out.push_str(&format!("target_monitor = {}\n", c.target_monitor));
        out.push_str(&format!("edge_margin = {:.1}\n", c.edge_margin));
        out.push_str(&format!("horizontal_offset = {:.1}\n", c.horizontal_offset));
        out.push_str(&format!("bar_scale = {:.2}\n", c.bar_scale));
        out.push_str(&format!("shard_spacing = {:.1}\n", c.shard_spacing));
        out.push_str(&format!("custom_stiffness = {:.1}\n", c.custom_stiffness));
        out.push_str(&format!("custom_damping = {:.1}\n", c.custom_damping));
        out.push_str(&format!("hover_lift = {:.1}\n", c.hover_lift));
        out.push_str(&format!("show_apps = {}\n", c.show_apps));
        out.push_str(&format!("show_pill = {}\n", c.show_pill));
        out.push_str(&format!("show_telemetry = {}\n", c.show_telemetry));
        out.push_str(&format!("show_ai_limits = {}\n", c.show_ai_limits));
        out.push_str(&format!("show_search_shard = {}\n", c.show_search_shard));
        out.push_str(&format!("clock_24h = {}\n", c.clock_24h));
        out.push_str(&format!("clock_show_seconds = {}\n", c.clock_show_seconds));
        out.push_str(&format!("show_cpu = {}\n", c.show_cpu));
        out.push_str(&format!("show_ram = {}\n", c.show_ram));
        out.push_str(&format!("show_gpu = {}\n", c.show_gpu));
        out.push_str(&format!("temp_warn_c = {:.1}\n", c.temp_warn_c));
        out.push_str(&format!("temp_crit_c = {:.1}\n", c.temp_crit_c));
        out.push_str(&format!("launcher_hotkey = \"{hotkey_str}\"\n"));
        out.push_str(&format!(
            "suppress_hotkey_in_game = {}\n",
            c.suppress_hotkey_in_game
        ));
        out.push_str(&format!(
            "auto_hide_in_fullscreen_game = {}\n",
            c.auto_hide_in_fullscreen_game
        ));
        out.push_str(&format!("index_games = {}\n", c.index_games));
        out.push_str(&format!("index_apps = {}\n", c.index_apps));
        out.push_str(&format!("index_windows = {}\n", c.index_windows));
        out.push_str(&format!("index_commands = {}\n", c.index_commands));
        out.push_str(&format!("search_morph_anim = \"{morph_str}\"\n"));
        out.push_str(&format!("audio_reactive_pill = {}\n", c.audio_reactive_pill));
        out.push_str(&format!("thermal_pulse_glow = {}\n", c.thermal_pulse_glow));
        out.push_str(&format!("show_network_stats = {}\n", c.show_network_stats));
        out.push_str(&format!("auto_switch_profiles = {}\n", c.auto_switch_profiles));
        out.push_str(&format!("single_monitor_prtsc = {}\n", c.single_monitor_prtsc));
        out.push_str(&format!(
            "screenshot_flyin_enabled = {}\n",
            c.screenshot_flyin_enabled
        ));
        out.push_str(&format!("edit_mode_snap = {}\n", c.edit_mode_snap));
        out.push_str(&format!("edit_mode_snap_px = {:.1}\n", c.edit_mode_snap_px));
        out.push_str(&format!("ai_limits_source = \"{}\"\n", esc(&c.ai_limits_source)));
        out.push_str(&format!("ai_limits_label = \"{}\"\n", esc(&c.ai_limits_label)));
        out.push_str(&format!("ai_poll_interval_secs = {}\n", c.ai_poll_interval_secs));
        out.push('\n');

        for sl in &prof.shard_layouts {
            out.push_str("[[profile.shard_layout]]\n");
            out.push_str(&format!("shard_id = {}\n", sl.shard_id));
            out.push_str(&format!("monitor_index = {}\n", sl.monitor_index));
            out.push_str(&format!("x = {:.1}\n", sl.x));
            out.push_str(&format!("y = {:.1}\n", sl.y));
            out.push_str(&format!("fused_group = {}\n", sl.fused_group));
            out.push_str(&format!("has_custom_pos = {}\n\n", sl.has_custom_pos));
        }
    }

    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ParseSection {
    Root,
    PinnedDock,
    PinnedSearch,
    Profile,
    ShardLayout,
}

pub fn parse_profiles_toml(text: &str, path: PathBuf) -> ProfileStore {
    let mut store = ProfileStore {
        path,
        active_profile: "Default".to_string(),
        pinned_dock: Vec::new(),
        pinned_search: Vec::new(),
        profiles: Vec::new(),
    };

    let mut section = ParseSection::Root;

    for raw_line in text.lines() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }

        match line {
            "[[pinned_dock]]" => {
                store.pinned_dock.push(PinnedDockItem {
                    id: String::new(),
                    title: String::new(),
                    target: String::new(),
                    icon_path: String::new(),
                });
                section = ParseSection::PinnedDock;
                continue;
            }
            "[[pinned_search]]" => {
                store.pinned_search.push(PinnedSearchItem {
                    id: String::new(),
                    title: String::new(),
                    target: String::new(),
                    category: BS_CAT_APP,
                    subtitle: String::new(),
                });
                section = ParseSection::PinnedSearch;
                continue;
            }
            "[[profile]]" => {
                store.profiles.push(NamedProfile {
                    name: String::new(),
                    config: HostConfig::default(),
                    shard_layouts: Vec::new(),
                    auto_trigger: String::new(),
                });
                section = ParseSection::Profile;
                continue;
            }
            "[[profile.shard_layout]]" => {
                if let Some(prof) = store.profiles.last_mut() {
                    prof.shard_layouts.push(ShardLayoutOverride {
                        shard_id: 0,
                        monitor_index: 0,
                        x: 0.0,
                        y: 0.0,
                        fused_group: -1,
                        has_custom_pos: false,
                    });
                    section = ParseSection::ShardLayout;
                }
                continue;
            }
            _ => {}
        }

        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();

        match section {
            ParseSection::Root => {
                if key == "active_profile" {
                    let s = unquote(val);
                    if !s.is_empty() {
                        store.active_profile = s;
                    }
                }
            }
            ParseSection::PinnedDock => {
                if let Some(item) = store.pinned_dock.last_mut() {
                    match key.as_str() {
                        "id" => item.id = unquote(val),
                        "title" => item.title = unquote(val),
                        "target" => item.target = unquote(val),
                        "icon_path" => item.icon_path = unquote(val),
                        _ => {}
                    }
                }
            }
            ParseSection::PinnedSearch => {
                if let Some(item) = store.pinned_search.last_mut() {
                    match key.as_str() {
                        "id" => item.id = unquote(val),
                        "title" => item.title = unquote(val),
                        "target" => item.target = unquote(val),
                        "category" => {
                            if let Ok(cat) = val.parse::<u32>() {
                                item.category = cat;
                            }
                        }
                        "subtitle" => item.subtitle = unquote(val),
                        _ => {}
                    }
                }
            }
            ParseSection::Profile => {
                if let Some(prof) = store.profiles.last_mut() {
                    apply_profile_kv(prof, &key, val);
                }
            }
            ParseSection::ShardLayout => {
                if let Some(sl) = store
                    .profiles
                    .last_mut()
                    .and_then(|p| p.shard_layouts.last_mut())
                {
                    match key.as_str() {
                        "shard_id" => {
                            if let Ok(v) = val.parse::<u32>() {
                                sl.shard_id = v;
                            }
                        }
                        "monitor_index" => {
                            if let Ok(v) = val.parse::<u32>() {
                                sl.monitor_index = v;
                            }
                        }
                        "x" => {
                            if let Ok(v) = val.parse::<f32>() {
                                sl.x = v;
                            }
                        }
                        "y" => {
                            if let Ok(v) = val.parse::<f32>() {
                                sl.y = v;
                            }
                        }
                        "fused_group" => {
                            if let Ok(v) = val.parse::<i32>() {
                                sl.fused_group = v;
                            }
                        }
                        "has_custom_pos" | "custom_pos" => {
                            if let Some(b) = parse_bool(val) {
                                sl.has_custom_pos = b;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    // Drop any incomplete unnamed entries
    store.pinned_dock.retain(|p| !p.target.is_empty());
    store
        .pinned_search
        .retain(|p| !p.target.is_empty() || !p.id.is_empty());
    store.profiles.retain(|p| !p.name.is_empty());

    store
}

fn apply_profile_kv(prof: &mut NamedProfile, key: &str, val: &str) {
    let c = &mut prof.config;
    match key {
        "name" => prof.name = unquote(val),
        "auto_trigger" => prof.auto_trigger = unquote(val),
        "position" => match unquote(val).to_ascii_lowercase().as_str() {
            "top" => c.position = BarPosition::Top,
            "bottom" => c.position = BarPosition::Bottom,
            _ => {}
        },
        "theme" => match unquote(val).to_ascii_lowercase().as_str() {
            "light" => c.theme = ThemeMode::Light,
            "dark" => c.theme = ThemeMode::Dark,
            _ => {}
        },
        "motion" => match unquote(val).to_ascii_lowercase().as_str() {
            "snappy" => c.motion = MotionPreset::Snappy,
            "smooth" => c.motion = MotionPreset::Smooth,
            "calm" | "none" => c.motion = MotionPreset::Calm,
            _ => {}
        },
        "accent" => {
            if let Some((r, g, b)) = parse_hex_color(val) {
                c.accent_r = r;
                c.accent_g = g;
                c.accent_b = b;
            }
        }
        "use_wallpaper_accent" => {
            if let Some(b) = parse_bool(val) {
                c.use_wallpaper_accent = b;
            }
        }
        "opacity" | "glass_opacity" => {
            if let Ok(v) = val.parse::<f32>() {
                c.opacity = v.clamp(0.35, 0.98);
            }
        }
        "wallpaper_tint_strength" => {
            if let Ok(v) = val.parse::<f32>() {
                c.wallpaper_tint_strength = v.clamp(0.0, 1.0);
            }
        }
        "corner_radius" => {
            if let Ok(v) = val.parse::<f32>() {
                c.corner_radius = v.clamp(8.0, 28.0);
            }
        }
        "border_glow" => {
            if let Ok(v) = val.parse::<f32>() {
                c.border_glow = v.clamp(0.0, 1.0);
            }
        }
        "monitor_mode" => match unquote(val).to_ascii_lowercase().as_str() {
            "specific" | "1" => c.monitor_mode = BS_MONITOR_SPECIFIC,
            "all" | "2" => c.monitor_mode = BS_MONITOR_ALL,
            _ => c.monitor_mode = BS_MONITOR_PRIMARY,
        },
        "target_monitor" => {
            if let Ok(v) = val.parse::<u32>() {
                c.target_monitor = v;
            }
        }
        "edge_margin" => {
            if let Ok(v) = val.parse::<f32>() {
                c.edge_margin = v.clamp(0.0, 64.0);
            }
        }
        "horizontal_offset" => {
            if let Ok(v) = val.parse::<f32>() {
                c.horizontal_offset = v.clamp(-400.0, 400.0);
            }
        }
        "bar_scale" | "scale" => {
            if let Ok(v) = val.parse::<f32>() {
                c.bar_scale = v.clamp(0.75, 1.5);
            }
        }
        "shard_spacing" => {
            if let Ok(v) = val.parse::<f32>() {
                c.shard_spacing = v.clamp(4.0, 24.0);
            }
        }
        "custom_stiffness" => {
            if let Ok(v) = val.parse::<f32>() {
                c.custom_stiffness = v.clamp(0.0, 1200.0);
            }
        }
        "custom_damping" => {
            if let Ok(v) = val.parse::<f32>() {
                c.custom_damping = v.clamp(0.0, 120.0);
            }
        }
        "hover_lift" => {
            if let Ok(v) = val.parse::<f32>() {
                c.hover_lift = v.clamp(0.0, 14.0);
            }
        }
        "show_apps" => {
            if let Some(b) = parse_bool(val) {
                c.show_apps = b;
            }
        }
        "show_pill" => {
            if let Some(b) = parse_bool(val) {
                c.show_pill = b;
            }
        }
        "show_telemetry" => {
            if let Some(b) = parse_bool(val) {
                c.show_telemetry = b;
            }
        }
        "show_ai_limits" => {
            if let Some(b) = parse_bool(val) {
                c.show_ai_limits = b;
            }
        }
        "show_search_shard" => {
            if let Some(b) = parse_bool(val) {
                c.show_search_shard = b;
            }
        }
        "clock_24h" => {
            if let Some(b) = parse_bool(val) {
                c.clock_24h = b;
            }
        }
        "clock_show_seconds" => {
            if let Some(b) = parse_bool(val) {
                c.clock_show_seconds = b;
            }
        }
        "show_cpu" => {
            if let Some(b) = parse_bool(val) {
                c.show_cpu = b;
            }
        }
        "show_ram" => {
            if let Some(b) = parse_bool(val) {
                c.show_ram = b;
            }
        }
        "show_gpu" => {
            if let Some(b) = parse_bool(val) {
                c.show_gpu = b;
            }
        }
        "temp_warn_c" => {
            if let Ok(v) = val.parse::<f32>() {
                c.temp_warn_c = v.clamp(45.0, 95.0);
            }
        }
        "temp_crit_c" => {
            if let Ok(v) = val.parse::<f32>() {
                c.temp_crit_c = v.clamp(55.0, 110.0);
            }
        }
        "launcher_hotkey" => match unquote(val).to_ascii_lowercase().as_str() {
            "ctrl+space" | "1" => c.launcher_hotkey = BS_HOTKEY_CTRL_SPACE,
            "win+space" | "2" => c.launcher_hotkey = BS_HOTKEY_WIN_SPACE,
            "disabled" | "none" | "3" => c.launcher_hotkey = BS_HOTKEY_DISABLED,
            _ => c.launcher_hotkey = BS_HOTKEY_ALT_SPACE,
        },
        "suppress_hotkey_in_game" => {
            if let Some(b) = parse_bool(val) {
                c.suppress_hotkey_in_game = b;
            }
        }
        "auto_hide_in_fullscreen_game" => {
            if let Some(b) = parse_bool(val) {
                c.auto_hide_in_fullscreen_game = b;
            }
        }
        "index_games" => {
            if let Some(b) = parse_bool(val) {
                c.index_games = b;
            }
        }
        "index_apps" => {
            if let Some(b) = parse_bool(val) {
                c.index_apps = b;
            }
        }
        "index_windows" => {
            if let Some(b) = parse_bool(val) {
                c.index_windows = b;
            }
        }
        "index_commands" => {
            if let Some(b) = parse_bool(val) {
                c.index_commands = b;
            }
        }
        "search_morph_anim" => match unquote(val).to_ascii_lowercase().as_str() {
            "center_pop" | "center" | "1" => c.search_morph_anim = BS_SEARCH_ANIM_CENTER_POP,
            "instant" | "none" | "2" => c.search_morph_anim = BS_SEARCH_ANIM_INSTANT,
            _ => c.search_morph_anim = BS_SEARCH_ANIM_MORPH,
        },
        "audio_reactive_pill" => {
            if let Some(b) = parse_bool(val) {
                c.audio_reactive_pill = b;
            }
        }
        "thermal_pulse_glow" => {
            if let Some(b) = parse_bool(val) {
                c.thermal_pulse_glow = b;
            }
        }
        "show_network_stats" => {
            if let Some(b) = parse_bool(val) {
                c.show_network_stats = b;
            }
        }
        "auto_switch_profiles" => {
            if let Some(b) = parse_bool(val) {
                c.auto_switch_profiles = b;
            }
        }
        "single_monitor_prtsc" => {
            if let Some(b) = parse_bool(val) {
                c.single_monitor_prtsc = b;
            }
        }
        "screenshot_flyin_enabled" => {
            if let Some(b) = parse_bool(val) {
                c.screenshot_flyin_enabled = b;
            }
        }
        "edit_mode_snap" => {
            if let Some(b) = parse_bool(val) {
                c.edit_mode_snap = b;
            }
        }
        "edit_mode_snap_px" => {
            if let Ok(v) = val.parse::<f32>() {
                c.edit_mode_snap_px = v.clamp(2.0, 32.0);
            }
        }
        "ai_limits_source" => c.ai_limits_source = unquote(val),
        "ai_limits_label" => {
            let s = unquote(val);
            if !s.is_empty() {
                c.ai_limits_label = s;
            }
        }
        "ai_poll_interval_secs" => {
            if let Ok(v) = val.parse::<u64>() {
                c.ai_poll_interval_secs = v.clamp(5, 3600);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_abi::BS_CAT_GAME;

    #[test]
    fn profile_toml_roundtrip_preserves_presets_custom_profiles_and_shard_layouts() {
        let mut store = ProfileStore::with_defaults(PathBuf::from("test_profiles.toml"));
        assert_eq!(store.profile_names(), vec!["Default", "Work", "Gaming", "Minimal"]);

        let mut stream_cfg = HostConfig::default();
        stream_cfg.position = BarPosition::Top;
        stream_cfg.theme = ThemeMode::Light;
        stream_cfg.accent_r = 16;
        stream_cfg.accent_g = 185;
        stream_cfg.accent_b = 129;
        stream_cfg.opacity = 0.86;
        stream_cfg.search_morph_anim = BS_SEARCH_ANIM_CENTER_POP;
        stream_cfg.edit_mode_snap_px = 16.0;
        stream_cfg.show_network_stats = false;

        // Verify strict opt-in defaults on built-in Default profile
        let default_prof = store.active().expect("Default active");
        assert!(!default_prof.config.auto_switch_profiles);
        assert!(!default_prof.config.single_monitor_prtsc);

        let layouts = vec![
            ShardLayoutOverride {
                shard_id: 2,
                monitor_index: 1,
                x: 120.5,
                y: 44.0,
                fused_group: 0,
                has_custom_pos: true,
            },
            ShardLayoutOverride {
                shard_id: 3,
                monitor_index: 1,
                x: 340.0,
                y: 44.0,
                fused_group: 0,
                has_custom_pos: true,
            },
        ];

        assert!(store.create_profile(
            "Streaming",
            stream_cfg,
            layouts.clone(),
            "obs64.exe".to_string()
        ));
        assert_eq!(store.active_profile(), "Streaming");

        let toml_text = serialize_profiles_toml(&store);
        let parsed = parse_profiles_toml(&toml_text, PathBuf::from("test_profiles.toml"));

        assert_eq!(parsed.active_profile(), "Streaming");
        assert_eq!(parsed.profiles.len(), 5);

        let stream = parsed
            .profiles
            .iter()
            .find(|p| p.name == "Streaming")
            .expect("Streaming profile present");
        assert_eq!(stream.config.position, BarPosition::Top);
        assert_eq!(stream.config.theme, ThemeMode::Light);
        assert_eq!(
            (stream.config.accent_r, stream.config.accent_g, stream.config.accent_b),
            (16, 185, 129)
        );
        assert!((stream.config.opacity - 0.86).abs() < 0.01);
        assert_eq!(stream.config.search_morph_anim, BS_SEARCH_ANIM_CENTER_POP);
        assert!((stream.config.edit_mode_snap_px - 16.0).abs() < 0.01);
        assert!(!stream.config.show_network_stats);
        assert!(!stream.config.auto_switch_profiles);
        assert!(!stream.config.single_monitor_prtsc);
        assert_eq!(stream.auto_trigger, "obs64.exe");
        assert_eq!(stream.shard_layouts, layouts);
    }

    #[test]
    fn dock_pinning_reordering_and_unpinning() {
        let mut store = ProfileStore::with_defaults(PathBuf::from("test_dock.toml"));
        assert_eq!(store.pinned_dock().len(), 3);
        assert!(store.is_dock_pinned("explorer.exe"));

        let discord = PinnedDockItem {
            id: "dock:discord".to_string(),
            title: "Discord".to_string(),
            target: r"C:\Users\me\AppData\Local\Discord\Update.exe".to_string(),
            icon_path: r"C:\Users\me\AppData\Local\Discord\app.ico".to_string(),
        };
        assert!(store.pin_dock(discord.clone()));
        // Duplicate pin rejected
        assert!(!store.pin_dock(discord));
        assert_eq!(store.pinned_dock().len(), 4);
        assert_eq!(store.pinned_dock()[3].title, "Discord");

        // Move Discord from index 3 -> index 1
        assert!(store.move_dock_pin(3, 1));
        assert_eq!(store.pinned_dock()[1].title, "Discord");
        assert_eq!(store.pinned_dock()[0].title, "Files");
        assert_eq!(store.pinned_dock()[2].title, "Terminal");

        // Out-of-bounds move fails cleanly
        assert!(!store.move_dock_pin(0, 99));

        // Unpin Discord
        assert!(store.unpin_dock("dock:discord"));
        assert!(!store.is_dock_pinned("dock:discord"));
        assert_eq!(store.pinned_dock().len(), 3);
    }

    #[test]
    fn search_pinning_toggle_and_profile_delete_protects_default() {
        let mut store = ProfileStore::with_defaults(PathBuf::from("test_search.toml"));

        let game = PinnedSearchItem {
            id: "steam:1245620".to_string(),
            title: "ELDEN RING".to_string(),
            target: "steam://rungameid/1245620".to_string(),
            category: BS_CAT_GAME,
            subtitle: "Steam Game".to_string(),
        };
        assert!(store.toggle_search_pin(game.clone()));
        assert!(store.is_search_pinned("steam://rungameid/1245620"));

        // Second toggle unpins
        assert!(!store.toggle_search_pin(game));
        assert!(!store.is_search_pinned("steam:1245620"));

        // Built-in Default profile cannot be deleted
        assert!(!store.delete_profile("Default"));

        // Custom profile can be created, switched, and deleted (falling back to Default)
        let custom_name = store.save_current_as("", HostConfig::default(), Vec::new());
        assert_eq!(custom_name, "Custom 1");
        assert_eq!(store.active_profile(), "Custom 1");
        assert!(store.delete_profile("Custom 1"));
        assert_eq!(store.active_profile(), "Default");
    }
}
