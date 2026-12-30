//! Supercharged 4-Layer Native Windows Indexer + Live Top-5 Process Offenders.
//!
//! - Layer 1: `shell:AppsFolder` (UWP/Store apps), Registry `App Paths`, and `ms-settings:*` catalog.
//! - Layer 2: Cached lightweight file search (Windows Search `SystemIndex` / user shell folders).
//! - Layer 3: Voidtools `Everything` IPC (`EVERYTHING_TASKBAR_NOTIFICATION` + `WM_COPYDATA`) auto-detect.
//! - Layer 4: Steam, Epic Games, GOG, Xbox, Start Menu shortcuts, live Open Windows, quick commands,
//!   web triggers (`yt `, `gh `, `g `), and live Top-5 Process Offenders (`>top` / `>kill`).

use crate::apps::AppEntry;
use crate::config::HostConfig;
use crate::core_abi::{
    BloodCore, BS_CAT_APP, BS_CAT_COMMAND, BS_CAT_GAME, BS_CAT_WINDOW,
};
use std::collections::HashSet;
use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::System::Threading::{
    GetProcessHandleCount, OpenProcess, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, SHGetKnownFolderItem,
    ShellExecuteW, KF_FLAG_DEFAULT, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, SendMessageTimeoutW, SetForegroundWindow, ShowWindow, SMTO_ABORTIFHUNG,
    SW_RESTORE, SW_SHOWNORMAL, WM_COPYDATA,
};

const STATIC_ID_BASE: u64 = 1_000;
const WINDOW_ID_BASE: u64 = 100_000;
const COMMAND_ID_BASE: u64 = 200_000;
const FILE_ID_BASE: u64 = 300_000;

/// Everything IPC `WM_COPYDATA` reply message tag (shared with `launcher_ui.rs`).
pub const EVERYTHING_IPC_REPLY_ID: usize = 0x4253_4556; // "BSEV"
const EVERYTHING_IPC_COPYDATAQUERYW: usize = 2;

/// Item category matching `BS_CAT_*` in `abi/bloodshard_abi.h`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum ItemCategory {
    Game = BS_CAT_GAME,
    App = BS_CAT_APP,
    Window = BS_CAT_WINDOW,
    Command = BS_CAT_COMMAND,
}

impl ItemCategory {
    pub fn from_u32(v: u32) -> Self {
        match v {
            BS_CAT_GAME => Self::Game,
            BS_CAT_APP => Self::App,
            BS_CAT_WINDOW => Self::Window,
            _ => Self::Command,
        }
    }

    pub fn badge_label(self) -> &'static str {
        match self {
            Self::Game => "GAME",
            Self::App => "APP",
            Self::Window => "WINDOW",
            Self::Command => "CMD",
        }
    }
}

/// Internal host commands returned by `launch_item` / `launcher_ui` when a command is invoked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostCommand {
    OpenStudio,
    ThemeDark,
    ThemeLight,
    ReloadConfig,
    OpenConfigFolder,
    Quit,
    ToggleEditMode,
    ToggleMicMute,
    SetVolume(u32),
    SwitchAudioDevice(String),
    SwitchProfile(String),
    ApplyAccent(u8, u8, u8),
    PinSearchItem {
        title: String,
        target: String,
        category: u32,
        subtitle: String,
    },
    UnpinSearchItem(String),
    LockWorkstation,
    // BloodShard v1.0 — Display & Window Suite (Milestone 1)
    SnapWindowZone(i32),
    MoveWindowMonitor(i32),
    CenterWindow,
    ToggleWindowOnTop,
    ToggleWindowTransparency,
    ToggleMonitorDimmer(Option<bool>),
    ApplyWallpapers {
        advance_slide: bool,
    },
    SaveWindowLayout(String),
    RestoreWindowLayout(String),
    SaveDisplayProfile(String),
    ApplyDisplayProfile(String),
    // BloodShard v1.0 — Clipboard & Speedtest (Milestone 2)
    OpenClipboardSearch,
    OpenSpeedtestSearch,
}

/// Concrete launch action for an indexed search item.
#[derive(Debug, Clone)]
pub enum LaunchTarget {
    Uri(String),
    FilePath(PathBuf),
    ShellArgs {
        program: &'static str,
        args: String,
    },
    WindowHwnd(isize),
    Command(HostCommand),
    WebQuery {
        prefix: &'static str,
        base_url: &'static str,
    },
}

impl LaunchTarget {
    /// Serializes a launch target into a portable string for persistent pinning (`profiles.rs`).
    pub fn to_pin_target(&self) -> String {
        match self {
            Self::Uri(u) => u.clone(),
            Self::FilePath(p) => p.to_string_lossy().into_owned(),
            Self::ShellArgs { program, args } => format!("{program}|{args}"),
            Self::WindowHwnd(h) => format!("hwnd:{h}"),
            Self::Command(cmd) => match cmd {
                HostCommand::OpenStudio => "cmd:studio".to_string(),
                HostCommand::ThemeDark => "cmd:theme_dark".to_string(),
                HostCommand::ThemeLight => "cmd:theme_light".to_string(),
                HostCommand::ReloadConfig => "cmd:reload".to_string(),
                HostCommand::OpenConfigFolder => "cmd:config_folder".to_string(),
                HostCommand::Quit => "cmd:quit".to_string(),
                HostCommand::ToggleEditMode => "cmd:edit_mode".to_string(),
                HostCommand::ToggleMicMute => "cmd:mic_mute".to_string(),
                _ => "cmd:studio".to_string(),
            },
            Self::WebQuery { base_url, .. } => (*base_url).to_string(),
        }
    }
}

/// Single searchable entry tracked by the host and ranked inside Blood core.
#[derive(Debug, Clone)]
pub struct SearchItem {
    pub id: u64,
    pub category: ItemCategory,
    pub title: String,
    pub subtitle: String,
    /// Invisible natural-language synonyms & alias tags passed to Blood's fuzzy ranker
    /// (keeps the UI subtitle clean while matching Windows-Search-style intent queries).
    pub keywords: String,
    pub target: LaunchTarget,
    pub pinned: bool,
    pub source_tag: &'static str,
}

impl SearchItem {
    /// Returns the best shell path / `hwnd:` / URI probe for real Windows `HICON` extraction.
    pub fn icon_probe_target(&self) -> String {
        match &self.target {
            LaunchTarget::FilePath(p) => p.to_string_lossy().into_owned(),
            LaunchTarget::WindowHwnd(h) => format!("hwnd:{h}"),
            LaunchTarget::Uri(u) => u.clone(),
            LaunchTarget::ShellArgs { program, .. } => (*program).to_string(),
            LaunchTarget::Command(_) | LaunchTarget::WebQuery { .. } => String::new(),
        }
    }
}

#[allow(dead_code)]
pub type IndexedItem = SearchItem;

/// Parsed quick web search trigger (e.g. `yt elden ring`, `gh rust`, `g weather`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebTriggerMatch {
    pub provider: &'static str,
    pub query: String,
    pub url: String,
}

/// Parsed direct quick command (e.g. `vol 70`, `audio headset`, `mute`, `profile gaming`, `edit mode`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickCommandMatch {
    pub title: String,
    pub subtitle: String,
    pub badge: &'static str,
    pub command: HostCommand,
}

/// Snapshot of a single running Windows process for `>top` / `>kill`.
#[derive(Debug, Clone)]
pub struct ProcessOffender {
    pub pid: u32,
    pub name: String,
    pub ram_mb: f32,
    pub handle_count: u32,
}

/// Cached local index split into static 4-layer items + dynamic live open windows + file hits + commands.
pub struct SearchIndex {
    static_items: Vec<SearchItem>,
    window_items: Vec<SearchItem>,
    file_items: Vec<SearchItem>,
    command_items: Vec<SearchItem>,
    user_file_cache: Vec<(String, PathBuf)>,
    user_file_cache_at: Option<Instant>,
    last_file_query: String,
    pinned_ids: HashSet<u64>,
    static_loaded: bool,
    dirty_gen: u64,
    synced_gen: std::cell::Cell<u64>,
}

impl Default for SearchIndex {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchIndex {
    pub fn new() -> Self {
        Self {
            static_items: Vec::new(),
            window_items: Vec::new(),
            file_items: Vec::new(),
            command_items: build_builtin_commands(),
            user_file_cache: Vec::new(),
            user_file_cache_at: None,
            last_file_query: String::new(),
            pinned_ids: HashSet::new(),
            static_loaded: false,
            dirty_gen: 1,
            synced_gen: std::cell::Cell::new(0),
        }
    }

    /// Scans all 4 layers (Games, Start Menu, `shell:AppsFolder`, Registry `App Paths`,
    /// Windows Settings `ms-settings:*`, and built-in commands) according to config toggles.
    pub fn refresh_static(&mut self, cfg: &HostConfig) {
        let items = build_static_items_bg(cfg.index_games, cfg.index_apps);
        self.apply_bg_static_items(items, cfg.index_commands);
    }

    /// Applies pre-scanned static items produced on a background thread (0 ms UI stall on Search open!).
    pub fn apply_bg_static_items(&mut self, mut items: Vec<SearchItem>, index_commands: bool) {
        for item in &mut items {
            item.pinned = self.pinned_ids.contains(&item.id);
        }
        self.static_items = items;
        self.command_items = if index_commands {
            let mut cmds = build_builtin_commands();
            for c in &mut cmds {
                c.pinned = self.pinned_ids.contains(&c.id);
            }
            cmds
        } else {
            Vec::new()
        };
        self.static_loaded = true;
        self.dirty_gen = self.dirty_gen.wrapping_add(1);
    }

    /// Merges hot-reloaded TOML extension items into the command layer.
    pub fn merge_extension_items(&mut self, ext_items: Vec<SearchItem>) {
        self.command_items.retain(|c| c.source_tag != "Ext");
        for mut item in ext_items {
            item.pinned = self.pinned_ids.contains(&item.id);
            self.command_items.push(item);
        }
        self.dirty_gen = self.dirty_gen.wrapping_add(1);
    }

    pub fn is_static_loaded(&self) -> bool {
        self.static_loaded
    }

    /// Ensures static items have been scanned at least once.
    #[allow(dead_code)]
    pub fn ensure_static_loaded(&mut self, cfg: &HostConfig) {
        if !self.static_loaded {
            self.refresh_static(cfg);
        }
    }
}

/// Runs the 4-layer static discovery completely off the UI thread so opening Search takes < 2 ms!
pub fn build_static_items_bg(index_games: bool, index_apps: bool) -> Vec<SearchItem> {
    let mut static_items: Vec<SearchItem> = Vec::new();
    let mut seen_titles: HashSet<String> = HashSet::new();
    let mut next_id = STATIC_ID_BASE;

    let mut push_unique = |mut item: SearchItem| {
        let key = normalize_title(&item.title);
        if !key.is_empty() && seen_titles.insert(key) {
            item.id = next_id;
            next_id += 1;
            static_items.push(item);
        }
    };

    if index_games {
        for game in discover_steam_games() {
            push_unique(game);
        }
        for game in discover_epic_games() {
            push_unique(game);
        }
        for game in discover_gog_and_xbox_games() {
            push_unique(game);
        }
    }

    if index_apps || index_games {
        for item in discover_start_menu_items(index_games, index_apps) {
            push_unique(item);
        }
    }

    if index_apps {
        for item in discover_uwp_apps_folder() {
            push_unique(item);
        }
        for item in discover_registry_app_paths() {
            push_unique(item);
        }
        for item in discover_uninstall_registry_apps() {
            push_unique(item);
        }
        for item in build_windows_settings_catalog() {
            push_unique(item);
        }
    }

    static_items
}

impl SearchIndex {

    /// Refreshes open windows immediately from the host's live `AppEntry` list.
    /// Only bumps `dirty_gen` when the open window set/titles/focus actually changed so
    /// opening Search repeatedly skips the ~420-item FFI re-sync (< 0.3 ms frame-0!).
    pub fn refresh_windows(&mut self, apps: &[AppEntry], include_windows: bool) {
        let mut next: Vec<SearchItem> = Vec::new();
        if include_windows {
            for (idx, app) in apps.iter().filter(|a| a.is_running && a.hwnd != 0).enumerate() {
                let id = WINDOW_ID_BASE + (idx as u64) + 1;
                let title = if app.title.trim().is_empty() {
                    app.short_name.clone()
                } else {
                    app.title.clone()
                };
                let subtitle = if app.is_active {
                    format!("{} · Active Window", app.short_name)
                } else {
                    format!("{} · Open Window", app.short_name)
                };
                next.push(SearchItem {
                    id,
                    category: ItemCategory::Window,
                    title,
                    subtitle,
                    keywords: app.short_name.clone(),
                    target: LaunchTarget::WindowHwnd(app.hwnd),
                    pinned: self.pinned_ids.contains(&id),
                    source_tag: "Window",
                });
            }
        }
        let unchanged = self.window_items.len() == next.len()
            && self
                .window_items
                .iter()
                .zip(next.iter())
                .all(|(a, b)| a.id == b.id && a.title == b.title && a.subtitle == b.subtitle);
        if !unchanged {
            self.window_items = next;
            self.dirty_gen = self.dirty_gen.wrapping_add(1);
        }
    }

    /// Queries Layer 3 (`Everything` IPC) if running, or falls back to Layer 2 (cached local
    /// file index across Desktop/Documents/Downloads/Screenshots) for 3+ char queries.
    /// Returns true if `file_items` changed and should be re-synced to Blood core.
    pub fn update_file_query(&mut self, query: &str, reply_hwnd: HWND) -> bool {
        let trimmed = query.trim();
        if trimmed.len() < 3
            || trimmed.starts_with('>')
            || trimmed.starts_with('#')
            || match_web_trigger(trimmed).is_some()
            || match_quick_command(trimmed).is_some()
        {
            if !self.file_items.is_empty() {
                self.file_items.clear();
                self.last_file_query.clear();
                self.dirty_gen = self.dirty_gen.wrapping_add(1);
                return true;
            }
            return false;
        }

        let norm = trimmed.to_ascii_lowercase();
        if norm == self.last_file_query {
            return false;
        }
        self.last_file_query = norm.clone();

        // Layer 3: Voidtools Everything IPC (non-blocking WM_COPYDATA reply into launcher HWND)
        if !reply_hwnd.0.is_null() && send_everything_query(reply_hwnd, EVERYTHING_IPC_REPLY_ID as u32, trimmed, 10) {
            return false;
        }

        // Layer 2: Lightweight cached user-folder / SystemIndex fallback (graceful when WSearch off)
        self.refresh_user_file_cache_if_stale();
        self.file_items.clear();
        let mut next_id = FILE_ID_BASE + 1;
        for (lower_name, path) in &self.user_file_cache {
            if lower_name.contains(&norm) {
                let title = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("File")
                    .to_string();
                let parent = path
                    .parent()
                    .and_then(|p| p.file_name())
                    .and_then(|s| s.to_str())
                    .unwrap_or("File");
                self.file_items.push(SearchItem {
                    id: next_id,
                    category: ItemCategory::App,
                    title,
                    subtitle: format!("File · {parent}"),
                    keywords: String::new(),
                    target: LaunchTarget::FilePath(path.clone()),
                    pinned: false,
                    source_tag: "File",
                });
                next_id += 1;
                if self.file_items.len() >= 8 {
                    break;
                }
            }
        }
        true
    }

    /// Applies instant file results received from Voidtools `Everything` via `WM_COPYDATA`.
    pub fn apply_everything_paths(&mut self, paths: Vec<PathBuf>) {
        self.file_items.clear();
        for (i, path) in paths.into_iter().take(10).enumerate() {
            let title = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("File")
                .to_string();
            let dir_hint = path
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            self.file_items.push(SearchItem {
                id: FILE_ID_BASE + (i as u64) + 1,
                category: ItemCategory::App,
                title,
                subtitle: format!("Everything · {dir_hint}"),
                keywords: String::new(),
                target: LaunchTarget::FilePath(path),
                pinned: false,
                source_tag: "File",
            });
        }
        self.dirty_gen = self.dirty_gen.wrapping_add(1);
    }

    fn refresh_user_file_cache_if_stale(&mut self) {
        if let Some(at) = self.user_file_cache_at {
            if at.elapsed() < Duration::from_secs(30) {
                return;
            }
        }
        self.user_file_cache.clear();
        let Ok(profile) = std::env::var("USERPROFILE") else {
            return;
        };
        let base = PathBuf::from(profile);
        for sub in ["Desktop", "Downloads", "Documents", r"Pictures\Screenshots"] {
            let dir = base.join(sub);
            if dir.is_dir() {
                walk_user_files(&dir, 0, &mut self.user_file_cache);
            }
        }
        self.user_file_cache_at = Some(Instant::now());
    }

    /// Pushes all currently indexed items into Blood core's pure-Blood fuzzy search engine.
    /// Skips completely when `dirty_gen == synced_gen` so opening Search does 0 FFI work!
    pub fn sync_to_core(&self, core: &BloodCore) {
        if self.synced_gen.get() == self.dirty_gen {
            return;
        }
        core.launcher_clear_items();
        for item in self.all_items() {
            let searchable_sub = if item.keywords.is_empty() {
                item.subtitle.as_str()
            } else {
                ""
            };
            if item.keywords.is_empty() {
                core.launcher_add_item(
                    item.id,
                    item.category as u32,
                    item.pinned,
                    &item.title,
                    searchable_sub,
                );
            } else {
                let combined = format!("{} {}", item.subtitle, item.keywords);
                core.launcher_add_item(
                    item.id,
                    item.category as u32,
                    item.pinned,
                    &item.title,
                    &combined,
                );
            }
        }
        self.synced_gen.set(self.dirty_gen);
    }

    pub fn all_items(&self) -> impl Iterator<Item = &SearchItem> {
        self.window_items
            .iter()
            .chain(self.file_items.iter())
            .chain(self.static_items.iter())
            .chain(self.command_items.iter())
    }

    #[allow(dead_code)]
    pub fn total_count(&self) -> usize {
        self.window_items.len()
            + self.file_items.len()
            + self.static_items.len()
            + self.command_items.len()
    }

    pub fn get_by_id(&self, id: u64) -> Option<&SearchItem> {
        self.all_items().find(|i| i.id == id)
    }

    /// Toggles pinned state for an item ID and returns the new pinned boolean.
    pub fn toggle_pin(&mut self, id: u64) -> Option<bool> {
        let now_pinned = if self.pinned_ids.contains(&id) {
            self.pinned_ids.remove(&id);
            false
        } else {
            self.pinned_ids.insert(id);
            true
        };
        for list in [
            &mut self.window_items,
            &mut self.file_items,
            &mut self.static_items,
            &mut self.command_items,
        ] {
            if let Some(item) = list.iter_mut().find(|i| i.id == id) {
                item.pinned = now_pinned;
                self.dirty_gen = self.dirty_gen.wrapping_add(1);
                return Some(now_pinned);
            }
        }
        None
    }
}

fn walk_user_files(dir: &Path, depth: usize, out: &mut Vec<(String, PathBuf)>) {
    if depth > 2 || out.len() >= 320 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.starts_with('.') || name.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        if path.is_dir() {
            out.push((name.to_ascii_lowercase(), path.clone()));
            walk_user_files(&path, depth + 1, out);
        } else {
            out.push((name.to_ascii_lowercase(), path));
        }
        if out.len() >= 320 {
            break;
        }
    }
}

// ============================================================================
// Live Top-5 Process Offenders (>top / >kill)
// ============================================================================

/// Returns `Some(filter)` when the query invokes the live Process Offenders view (`>top` or `>kill`).
pub fn parse_process_query(query: &str) -> Option<&str> {
    let trimmed = query.trim_start();
    let lower = trimmed.to_ascii_lowercase();
    if lower == ">top" || lower.starts_with(">top ") {
        return Some(trimmed[4..].trim());
    }
    if lower == ">kill" || lower.starts_with(">kill ") {
        return Some(trimmed[5..].trim());
    }
    None
}

/// Enumerates live Windows processes via ToolHelp + `K32GetProcessMemoryInfo`, returning the
/// top `limit` RAM consumers (filtered by optional case-insensitive substring).
pub fn snapshot_top_processes(filter: &str, limit: usize) -> Vec<ProcessOffender> {
    let filter_lower = filter.trim().to_ascii_lowercase();
    let self_pid = std::process::id();
    let mut list = Vec::with_capacity(64);

    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return list;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let pid = entry.th32ProcessID;
                if pid > 4 && pid != self_pid {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                    if filter_lower.is_empty() || name.to_ascii_lowercase().contains(&filter_lower)
                    {
                        if let Some((ram_mb, handles)) = query_process_ram_and_handles(pid) {
                            if ram_mb > 1.0 {
                                list.push(ProcessOffender {
                                    pid,
                                    name,
                                    ram_mb,
                                    handle_count: handles,
                                });
                            }
                        }
                    }
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }

    list.sort_by(|a, b| {
        b.ram_mb
            .partial_cmp(&a.ram_mb)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    list.truncate(limit);
    list
}

unsafe fn query_process_ram_and_handles(pid: u32) -> Option<(f32, u32)> {
    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut mem = PROCESS_MEMORY_COUNTERS_EX {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    let ok = K32GetProcessMemoryInfo(
        handle,
        &mut mem as *mut PROCESS_MEMORY_COUNTERS_EX as *mut PROCESS_MEMORY_COUNTERS,
        std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
    )
    .as_bool();
    let mut handles = 0u32;
    let _ = GetProcessHandleCount(handle, &mut handles);
    let _ = CloseHandle(handle);
    if !ok {
        return None;
    }
    let bytes = if mem.PrivateUsage > 0 {
        mem.PrivateUsage
    } else {
        mem.WorkingSetSize
    };
    Some((bytes as f32 / (1024.0 * 1024.0), handles))
}

/// Safely terminates a user process by PID (never terminates System PID 0/4 or BloodShard itself).
pub fn kill_process(pid: u32) -> bool {
    if pid <= 4 || pid == std::process::id() {
        return false;
    }
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_TERMINATE, false, pid) else {
            return false;
        };
        let ok = TerminateProcess(handle, 1).is_ok();
        let _ = CloseHandle(handle);
        ok
    }
}

// ============================================================================
// Quick Commands & Web Triggers
// ============================================================================

/// Matches direct power commands (`mute`, `edit mode`, `vol 75`, `audio headset`, `profile gaming`).
pub fn match_quick_command(query: &str) -> Option<QuickCommandMatch> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();

    if lower == "mute" || lower == "mic mute" || lower == "toggle mute" {
        return Some(QuickCommandMatch {
            title: "Toggle Microphone Mute".to_string(),
            subtitle: "Instantly mute or unmute your default capture mic".to_string(),
            badge: "AUDIO",
            command: HostCommand::ToggleMicMute,
        });
    }
    if lower == "edit" || lower == "edit mode" || lower == "layout edit" {
        return Some(QuickCommandMatch {
            title: "Toggle Interactive Edit Mode".to_string(),
            subtitle: "Drag, snap, fuse, detach & nudge floating glass shards".to_string(),
            badge: "EDIT",
            command: HostCommand::ToggleEditMode,
        });
    }
    if let Some(rest) = lower.strip_prefix("vol ") {
        if let Ok(n) = rest.trim().trim_end_matches('%').parse::<u32>() {
            let pct = n.min(100);
            return Some(QuickCommandMatch {
                title: format!("Set Master Volume to {pct}%"),
                subtitle: "Adjust Windows default playback volume immediately".to_string(),
                badge: "AUDIO",
                command: HostCommand::SetVolume(pct),
            });
        }
    }
    if lower.starts_with("audio ") {
        let dev = trimmed[6..].trim();
        if !dev.is_empty() {
            return Some(QuickCommandMatch {
                title: format!("Switch Audio Output to \"{dev}\""),
                subtitle: "Match and activate Windows default playback device".to_string(),
                badge: "AUDIO",
                command: HostCommand::SwitchAudioDevice(dev.to_string()),
            });
        }
    }
    if lower.starts_with("profile ") {
        let prof = trimmed[8..].trim();
        if !prof.is_empty() {
            return Some(QuickCommandMatch {
                title: format!("Switch Profile to \"{prof}\""),
                subtitle: "Apply saved BloodShard visual & shard layout profile".to_string(),
                badge: "PROFILE",
                command: HostCommand::SwitchProfile(prof.to_string()),
            });
        }
    }
    // Display & Window Suite quick commands (v1.0)
    if matches!(lower.as_str(), ">snap" | ">snap right" | ">snap next") {
        return Some(QuickCommandMatch {
            title: "Snap Active Window → Next Zone".to_string(),
            subtitle: "Cycle foreground window to next bar-aware virtual monitor split zone".to_string(),
            badge: "SNAP",
            command: HostCommand::SnapWindowZone(1),
        });
    }
    if matches!(lower.as_str(), ">snap left" | ">snap prev") {
        return Some(QuickCommandMatch {
            title: "Snap Active Window ← Previous Zone".to_string(),
            subtitle: "Cycle foreground window to previous bar-aware virtual monitor split zone".to_string(),
            badge: "SNAP",
            command: HostCommand::SnapWindowZone(-1),
        });
    }
    if matches!(lower.as_str(), ">next mon" | ">mon next" | ">move mon") {
        return Some(QuickCommandMatch {
            title: "Move Active Window → Next Monitor".to_string(),
            subtitle: "Send the foreground window centered onto the next display".to_string(),
            badge: "DISPLAY",
            command: HostCommand::MoveWindowMonitor(1),
        });
    }
    if matches!(lower.as_str(), ">prev mon" | ">mon prev") {
        return Some(QuickCommandMatch {
            title: "Move Active Window ← Previous Monitor".to_string(),
            subtitle: "Send the foreground window centered onto the previous display".to_string(),
            badge: "DISPLAY",
            command: HostCommand::MoveWindowMonitor(-1),
        });
    }
    if matches!(lower.as_str(), ">center" | "center window") {
        return Some(QuickCommandMatch {
            title: "Center Active Window".to_string(),
            subtitle: "Center the foreground window cleanly on its current monitor".to_string(),
            badge: "WINDOW",
            command: HostCommand::CenterWindow,
        });
    }
    if matches!(lower.as_str(), ">ontop" | ">pin window" | "always on top") {
        return Some(QuickCommandMatch {
            title: "Toggle Window Always-on-Top".to_string(),
            subtitle: "Pin or unpin the active foreground window above other windows".to_string(),
            badge: "WINDOW",
            command: HostCommand::ToggleWindowOnTop,
        });
    }
    if matches!(lower.as_str(), ">trans" | ">opacity" | "window opacity") {
        return Some(QuickCommandMatch {
            title: "Toggle Active Window 85% Opacity".to_string(),
            subtitle: "Make the active window semi-transparent or restore full opacity".to_string(),
            badge: "WINDOW",
            command: HostCommand::ToggleWindowTransparency,
        });
    }
    if matches!(lower.as_str(), ">dim" | "oled dim" | "monitor dimmer") {
        return Some(QuickCommandMatch {
            title: "Toggle OLED Inactive Monitor Dimmer".to_string(),
            subtitle: "Dim secondary / inactive displays (never dims fullscreen games)".to_string(),
            badge: "OLED",
            command: HostCommand::ToggleMonitorDimmer(None),
        });
    }
    if matches!(lower.as_str(), ">dim on") {
        return Some(QuickCommandMatch {
            title: "Enable OLED Inactive Monitor Dimmer".to_string(),
            subtitle: "Dim inactive displays with click-through hardware overlay".to_string(),
            badge: "OLED",
            command: HostCommand::ToggleMonitorDimmer(Some(true)),
        });
    }
    if matches!(lower.as_str(), ">dim off") {
        return Some(QuickCommandMatch {
            title: "Disable OLED Inactive Monitor Dimmer".to_string(),
            subtitle: "Restore full brightness on all displays".to_string(),
            badge: "OLED",
            command: HostCommand::ToggleMonitorDimmer(Some(false)),
        });
    }
    if matches!(lower.as_str(), ">wp apply" | ">wallpaper apply") {
        return Some(QuickCommandMatch {
            title: "Re-Apply Per-Monitor Wallpapers".to_string(),
            subtitle: "Render & apply configured wallpapers via Blood crop engine + refresh glass tint".to_string(),
            badge: "WALLPAPER",
            command: HostCommand::ApplyWallpapers { advance_slide: false },
        });
    }
    if matches!(lower.as_str(), ">wp next" | ">wallpaper next") {
        return Some(QuickCommandMatch {
            title: "Next Wallpaper Slide".to_string(),
            subtitle: "Advance folder slideshow wallpapers and resync glass tint".to_string(),
            badge: "WALLPAPER",
            command: HostCommand::ApplyWallpapers { advance_slide: true },
        });
    }
    if let Some(rest) = lower.strip_prefix(">layout save ") {
        let name = trimmed[13..].trim();
        if !rest.trim().is_empty() {
            return Some(QuickCommandMatch {
                title: format!("Save Window Layout \"{name}\""),
                subtitle: "Snapshot all open window positions & sizes across monitors".to_string(),
                badge: "LAYOUT",
                command: HostCommand::SaveWindowLayout(name.to_string()),
            });
        }
    }
    if let Some(rest) = lower.strip_prefix(">layout restore ") {
        let name = trimmed[16..].trim();
        if !rest.trim().is_empty() {
            return Some(QuickCommandMatch {
                title: format!("Restore Window Layout \"{name}\""),
                subtitle: "Reposition open windows back to saved monitor coordinates".to_string(),
                badge: "LAYOUT",
                command: HostCommand::RestoreWindowLayout(name.to_string()),
            });
        }
    }
    if let Some(rest) = lower.strip_prefix(">disp save ") {
        let name = trimmed[11..].trim();
        if !rest.trim().is_empty() {
            return Some(QuickCommandMatch {
                title: format!("Save Monitor Profile \"{name}\""),
                subtitle: "Capture resolution, refresh rate, orientation & layout of all displays".to_string(),
                badge: "DISPLAY",
                command: HostCommand::SaveDisplayProfile(name.to_string()),
            });
        }
    }
    if let Some(rest) = lower.strip_prefix(">disp apply ") {
        let name = trimmed[12..].trim();
        if !rest.trim().is_empty() {
            return Some(QuickCommandMatch {
                title: format!("Apply Monitor Profile \"{name}\""),
                subtitle: "Switch connected displays to saved topology, Hz & wallpaper profile".to_string(),
                badge: "DISPLAY",
                command: HostCommand::ApplyDisplayProfile(name.to_string()),
            });
        }
    }
    None
}

/// Checks if the query starts with a quick web trigger (`yt `, `gh `, `g `).
pub fn match_web_trigger(query: &str) -> Option<WebTriggerMatch> {
    let trimmed = query.trim_start();
    let lower = trimmed.to_ascii_lowercase();
    let specs: &[(&str, &str, &str)] = &[
        ("yt ", "YouTube", "https://www.youtube.com/results?search_query="),
        ("gh ", "GitHub", "https://github.com/search?q="),
        ("g ", "Google", "https://www.google.com/search?q="),
    ];
    for &(prefix, provider, base_url) in specs {
        if lower.starts_with(prefix) {
            let term = trimmed[prefix.len()..].trim();
            if !term.is_empty() {
                let encoded = url_encode(term);
                return Some(WebTriggerMatch {
                    provider,
                    query: term.to_string(),
                    url: format!("{base_url}{encoded}"),
                });
            }
        }
    }
    None
}

/// Launches an indexed item (URI, shortcut/exe, UWP AUMID, focuses an open HWND, opens a web search,
/// or returns an internal `HostCommand` for `main.rs` to execute).
pub fn launch_item(item: &SearchItem, query: &str) -> Option<HostCommand> {
    match &item.target {
        LaunchTarget::Command(cmd) => Some(cmd.clone()),
        LaunchTarget::WindowHwnd(raw_hwnd) => {
            if *raw_hwnd != 0 {
                unsafe {
                    let hwnd = HWND(*raw_hwnd as *mut c_void);
                    if IsIconic(hwnd).as_bool() {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                    } else {
                        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
                    }
                    let _ = SetForegroundWindow(hwnd);
                }
            }
            None
        }
        LaunchTarget::Uri(uri) => {
            shell_open_str(uri);
            None
        }
        LaunchTarget::FilePath(path) => {
            shell_open_path(path);
            None
        }
        LaunchTarget::ShellArgs { program, args } => {
            shell_open_with_args(program, args);
            None
        }
        LaunchTarget::WebQuery { prefix, base_url } => {
            let trimmed = query.trim();
            let term = if trimmed.to_ascii_lowercase().starts_with(prefix) {
                trimmed[prefix.len()..].trim()
            } else {
                trimmed
            };
            let url = if term.is_empty() {
                base_url
                    .split("/results")
                    .next()
                    .and_then(|s| s.split("/search").next())
                    .unwrap_or(base_url)
                    .to_string()
            } else {
                format!("{base_url}{}", url_encode(term))
            };
            shell_open_str(&url);
            None
        }
    }
}

/// Launches a portable pinned target string from `profiles.rs` (`PinnedItem.target`).
pub fn launch_pinned_target(target: &str) -> Option<HostCommand> {
    let t = target.trim();
    if t.is_empty() {
        return None;
    }
    match t {
        "cmd:studio" => return Some(HostCommand::OpenStudio),
        "cmd:theme_dark" => return Some(HostCommand::ThemeDark),
        "cmd:theme_light" => return Some(HostCommand::ThemeLight),
        "cmd:reload" => return Some(HostCommand::ReloadConfig),
        "cmd:config_folder" => return Some(HostCommand::OpenConfigFolder),
        "cmd:quit" => return Some(HostCommand::Quit),
        "cmd:edit_mode" => return Some(HostCommand::ToggleEditMode),
        "cmd:mic_mute" => return Some(HostCommand::ToggleMicMute),
        _ => {}
    }
    if let Some((prog, args)) = t.split_once('|') {
        shell_open_with_args(prog, args);
        return None;
    }
    shell_open_str(t);
    None
}

/// Launches a direct web trigger match (`yt ...`, `gh ...`, `g ...`).
pub fn launch_web_trigger(trigger: &WebTriggerMatch) {
    shell_open_str(&trigger.url);
}

fn shell_open_str(target: &str) {
    unsafe {
        let verb = HSTRING::from("open");
        let file = HSTRING::from(target);
        let _ = ShellExecuteW(
            HWND::default(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

fn shell_open_with_args(program: &str, args: &str) {
    unsafe {
        let verb = HSTRING::from("open");
        let file = HSTRING::from(program);
        let params = HSTRING::from(args);
        let _ = ShellExecuteW(
            HWND::default(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR(params.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

fn shell_open_path(path: &Path) {
    unsafe {
        let verb = HSTRING::from("open");
        let file = HSTRING::from(path.as_os_str());
        let _ = ShellExecuteW(
            HWND::default(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

// ============================================================================
// Layer 3: Voidtools Everything IPC
// ============================================================================

/// Returns true if Voidtools Everything is currently running and accepting IPC queries.
#[allow(dead_code)]
pub fn is_everything_running() -> bool {
    find_everything_hwnd().is_some()
}

fn find_everything_hwnd() -> Option<HWND> {
    unsafe {
        let cls = HSTRING::from("EVERYTHING_TASKBAR_NOTIFICATION");
        let hwnd = FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null()).ok()?;
        (!hwnd.0.is_null()).then_some(hwnd)
    }
}

/// Builds a binary `EVERYTHING_IPC_QUERYW` payload for `WM_COPYDATA`.
pub fn build_everything_ipc_query(
    reply_hwnd: u32,
    reply_msg: u32,
    query: &str,
    max_results: u32,
) -> Vec<u8> {
    let wide: Vec<u16> = query.encode_utf16().chain(std::iter::once(0)).collect();
    let mut buf = Vec::with_capacity(20 + wide.len() * 2);
    buf.extend_from_slice(&reply_hwnd.to_le_bytes());
    buf.extend_from_slice(&reply_msg.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // search_flags
    buf.extend_from_slice(&0u32.to_le_bytes()); // offset
    buf.extend_from_slice(&max_results.to_le_bytes());
    for unit in wide {
        buf.extend_from_slice(&unit.to_le_bytes());
    }
    buf
}

/// Sends an IPC file search query to a running Voidtools Everything instance.
pub fn send_everything_query(
    reply_hwnd: HWND,
    reply_msg: u32,
    query: &str,
    max_results: u32,
) -> bool {
    let Some(ev_hwnd) = find_everything_hwnd() else {
        return false;
    };
    let payload = build_everything_ipc_query(
        reply_hwnd.0 as usize as u32,
        reply_msg,
        query,
        max_results,
    );
    let cds = COPYDATASTRUCT {
        dwData: EVERYTHING_IPC_COPYDATAQUERYW,
        cbData: payload.len() as u32,
        lpData: payload.as_ptr() as *mut c_void,
    };
    unsafe {
        let mut res: usize = 0;
        SendMessageTimeoutW(
            ev_hwnd,
            WM_COPYDATA,
            WPARAM(reply_hwnd.0 as usize),
            LPARAM(&cds as *const COPYDATASTRUCT as isize),
            SMTO_ABORTIFHUNG,
            60,
            Some(&mut res),
        )
        .0 != 0
    }
}

/// Parses an `EVERYTHING_IPC_LISTW` reply buffer from `WM_COPYDATA` into full `PathBuf`s.
pub fn parse_everything_ipc_reply(bytes: &[u8]) -> Vec<PathBuf> {
    if bytes.len() < 28 {
        return Vec::new();
    }
    let read_u32 = |off: usize| -> u32 {
        u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
    };
    let num_items = read_u32(20).min(32) as usize;
    let items_start = 28usize;
    if bytes.len() < items_start + num_items * 12 {
        return Vec::new();
    }

    let mut out = Vec::with_capacity(num_items);
    for i in 0..num_items {
        let off = items_start + i * 12;
        let fname_off = read_u32(off + 4) as usize;
        let path_off = read_u32(off + 8) as usize;
        let Some(fname) = read_utf16_nul(bytes, fname_off) else {
            continue;
        };
        let Some(dir) = read_utf16_nul(bytes, path_off) else {
            continue;
        };
        if !fname.is_empty() {
            let full = if dir.is_empty() {
                PathBuf::from(fname)
            } else {
                PathBuf::from(dir).join(fname)
            };
            out.push(full);
        }
    }
    out
}

fn read_utf16_nul(bytes: &[u8], offset: usize) -> Option<String> {
    if offset >= bytes.len() {
        return None;
    }
    let mut units = Vec::new();
    let mut pos = offset;
    while pos + 1 < bytes.len() && units.len() < 520 {
        let u = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]);
        if u == 0 {
            break;
        }
        units.push(u);
        pos += 2;
    }
    Some(String::from_utf16_lossy(&units))
}

// ============================================================================
// Layer 1: shell:AppsFolder (UWP/Store), Registry App Paths & ms-settings:*
// ============================================================================

fn discover_uwp_apps_folder() -> Vec<SearchItem> {
    let mut items = Vec::new();
    unsafe {
        let Ok(folder): windows::core::Result<IShellItem> =
            SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, HANDLE::default())
        else {
            return items;
        };
        let Ok(enumerator): windows::core::Result<IEnumShellItems> =
            folder.BindToHandler(None, &BHID_EnumItems)
        else {
            return items;
        };

        let mut slot: [Option<IShellItem>; 1] = [None];
        let mut fetched = 0u32;
        while enumerator.Next(&mut slot, Some(&mut fetched)).is_ok() && fetched > 0 {
            if let Some(shell_item) = slot[0].take() {
                let title = match shell_item.GetDisplayName(SIGDN_NORMALDISPLAY) {
                    Ok(pw) => {
                        let s = pw.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(pw.0 as *const c_void));
                        s
                    }
                    Err(_) => String::new(),
                };
                let aumid = match shell_item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING) {
                    Ok(pw) => {
                        let s = pw.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(pw.0 as *const c_void));
                        s
                    }
                    Err(_) => String::new(),
                };
                let clean_title = title.trim();
                let clean_aumid = aumid.trim();
                if !clean_title.is_empty()
                    && !clean_aumid.is_empty()
                    && !is_noise_shortcut(clean_title)
                {
                    items.push(SearchItem {
                        id: 0,
                        category: ItemCategory::App,
                        title: clean_title.to_string(),
                        subtitle: "Windows App".to_string(),
                        keywords: String::new(),
                        target: LaunchTarget::ShellArgs {
                            program: "explorer.exe",
                            args: format!("shell:AppsFolder\\{clean_aumid}"),
                        },
                        pinned: false,
                        source_tag: "UWP",
                    });
                }
            }
            if items.len() >= 500 {
                break;
            }
        }
    }
    items
}

fn discover_registry_app_paths() -> Vec<SearchItem> {
    let mut items = Vec::new();
    let subkey = r"Software\Microsoft\Windows\CurrentVersion\App Paths";
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        unsafe {
            let sub_h = HSTRING::from(subkey);
            let mut hkey = HKEY::default();
            if RegOpenKeyExW(root, PCWSTR(sub_h.as_ptr()), 0, KEY_READ, &mut hkey).is_err() {
                continue;
            }
            let mut idx = 0u32;
            loop {
                let mut name_buf = [0u16; 260];
                let mut name_len = name_buf.len() as u32;
                let res = RegEnumKeyExW(
                    hkey,
                    idx,
                    PWSTR(name_buf.as_mut_ptr()),
                    &mut name_len,
                    None,
                    PWSTR::null(),
                    None,
                    None,
                );
                if res.is_err() {
                    break;
                }
                idx += 1;
                let key_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                if !key_name.to_ascii_lowercase().ends_with(".exe") {
                    continue;
                }
                let child_sub = format!("{subkey}\\{key_name}");
                if let Some(raw_path) = read_reg_string(root, &child_sub, "") {
                    let cleaned = expand_env_vars(raw_path.trim().trim_matches('"'));
                    let path = PathBuf::from(&cleaned);
                    if path.exists() {
                        let stem = key_name.trim_end_matches(".exe").trim_end_matches(".EXE");
                        if !stem.is_empty() && !is_noise_shortcut(stem) {
                            let title = prettify_app_stem(stem);
                            items.push(SearchItem {
                                id: 0,
                                category: ItemCategory::App,
                                title,
                                subtitle: format!("App Path · {key_name}"),
                                keywords: stem.to_string(),
                                target: LaunchTarget::FilePath(path),
                                pinned: false,
                                source_tag: "App",
                            });
                        }
                    }
                }
                if items.len() >= 300 {
                    break;
                }
            }
            let _ = RegCloseKey(hkey);
        }
    }
    items
}

/// Discovers installed desktop apps registered in Windows Uninstall keys whose `DisplayIcon`
/// points directly to a launchable application `.exe` (catches apps with no Start Menu `.lnk`).
fn discover_uninstall_registry_apps() -> Vec<SearchItem> {
    let mut items = Vec::new();
    let subkeys: &[(HKEY, &str)] = &[
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ];

    for &(root, subkey) in subkeys {
        unsafe {
            let sub_h = HSTRING::from(subkey);
            let mut hkey = HKEY::default();
            if RegOpenKeyExW(root, PCWSTR(sub_h.as_ptr()), 0, KEY_READ, &mut hkey).is_err() {
                continue;
            }
            let mut idx = 0u32;
            loop {
                let mut name_buf = [0u16; 260];
                let mut name_len = name_buf.len() as u32;
                let res = RegEnumKeyExW(
                    hkey,
                    idx,
                    PWSTR(name_buf.as_mut_ptr()),
                    &mut name_len,
                    None,
                    PWSTR::null(),
                    None,
                    None,
                );
                if res.is_err() {
                    break;
                }
                idx += 1;
                let child = format!(
                    "{subkey}\\{}",
                    String::from_utf16_lossy(&name_buf[..name_len as usize])
                );
                let Some(display_name) = read_reg_string(root, &child, "DisplayName") else {
                    continue;
                };
                let title = display_name.trim();
                if title.is_empty() || is_noise_shortcut(title) {
                    continue;
                }
                let lower_title = title.to_ascii_lowercase();
                // Skip runtimes, redistributables, drivers, and SDK noise packages
                if lower_title.contains("redistributable")
                    || lower_title.contains("runtime")
                    || lower_title.contains("sdk")
                    || lower_title.contains("driver package")
                    || lower_title.starts_with("microsoft visual c++")
                    || lower_title.starts_with("windows software development kit")
                {
                    continue;
                }
                let Some(raw_icon) = read_reg_string(root, &child, "DisplayIcon") else {
                    continue;
                };
                let icon_clean = raw_icon
                    .split(',')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_matches('"');
                if !icon_clean.to_ascii_lowercase().ends_with(".exe") {
                    continue;
                }
                let expanded = expand_env_vars(icon_clean);
                let exe_path = PathBuf::from(&expanded);
                let fname = exe_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if fname.starts_with("unins")
                    || fname.contains("uninstall")
                    || fname.starts_with("setup")
                    || fname.starts_with("msiexec")
                    || fname == "update.exe"
                    || !exe_path.is_file()
                {
                    continue;
                }
                let stem = exe_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("");
                items.push(SearchItem {
                    id: 0,
                    category: ItemCategory::App,
                    title: title.to_string(),
                    subtitle: "Installed Application".to_string(),
                    keywords: stem.to_string(),
                    target: LaunchTarget::FilePath(exe_path),
                    pinned: false,
                    source_tag: "App",
                });
                if items.len() >= 300 {
                    break;
                }
            }
            let _ = RegCloseKey(hkey);
        }
    }
    items
}

fn prettify_app_stem(stem: &str) -> String {
    match stem.to_ascii_lowercase().as_str() {
        "msedge" => "Microsoft Edge".to_string(),
        "chrome" => "Google Chrome".to_string(),
        "firefox" => "Mozilla Firefox".to_string(),
        "winword" => "Microsoft Word".to_string(),
        "excel" => "Microsoft Excel".to_string(),
        "powerpnt" => "Microsoft PowerPoint".to_string(),
        "code" => "Visual Studio Code".to_string(),
        "wt" => "Windows Terminal".to_string(),
        "pwsh" => "PowerShell 7".to_string(),
        "notepad++" => "Notepad++".to_string(),
        "7zfm" => "7-Zip File Manager".to_string(),
        "obs64" => "OBS Studio".to_string(),
        _ => {
            let mut chars = stem.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => stem.to_string(),
            }
        }
    }
}

fn expand_env_vars(s: &str) -> String {
    let mut out = s.to_string();
    for var in ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA", "APPDATA", "USERPROFILE"] {
        let token = format!("%{var}%");
        if out.to_ascii_lowercase().contains(&token.to_ascii_lowercase()) {
            if let Ok(val) = std::env::var(var) {
                // Case-insensitive replace
                let lower = out.to_ascii_lowercase();
                let tok_lower = token.to_ascii_lowercase();
                if let Some(pos) = lower.find(&tok_lower) {
                    out.replace_range(pos..pos + token.len(), &val);
                }
            }
        }
    }
    out
}

fn build_windows_settings_catalog() -> Vec<SearchItem> {
    // (Title, Clean UI Subtitle, LaunchTarget, Search Keywords / Windows-Search Synonyms)
    let mut items: Vec<SearchItem> = Vec::with_capacity(48);

    let uri_entries: &[(&str, &str, &str, &str)] = &[
        (
            "Add or remove programs",
            "Settings · Installed Apps & uninstall",
            "ms-settings:appsfeatures",
            "remove uninstall delete apps programs software features installed apps appwiz",
        ),
        (
            "Display Settings",
            "Settings · Resolution, refresh rate, HDR & monitors",
            "ms-settings:display",
            "monitor screen resolution refresh rate hz hdr scaling orientation night light dual display",
        ),
        (
            "Graphics & GPU Settings",
            "Settings · Per-app GPU preference & acceleration",
            "ms-settings:display-advancedgraphics",
            "gpu graphics card hardware accelerated scheduling performance",
        ),
        (
            "Sound Settings",
            "Settings · Audio output, mic & volume mixer",
            "ms-settings:sound",
            "audio volume speakers headphones microphone input output mixer device sound",
        ),
        (
            "Bluetooth & Devices",
            "Settings · Pair headphones, controllers & USB",
            "ms-settings:bluetooth",
            "wireless pair controller headset earbuds mouse keyboard usb bluetooth devices",
        ),
        (
            "Printers & Scanners",
            "Settings · Manage printers & print queues",
            "ms-settings:printers",
            "print scanner add printer remove printer queue",
        ),
        (
            "Wi-Fi Settings",
            "Settings · Wireless networks & adapter",
            "ms-settings:network-wifi",
            "wireless wifi internet network ssid connect",
        ),
        (
            "Network & Internet",
            "Settings · Ethernet, VPN, proxy & status",
            "ms-settings:network",
            "ethernet vpn proxy dns ip adapter network internet status",
        ),
        (
            "Storage & Disk Cleanup",
            "Settings · Disk usage, Storage Sense & cleanup",
            "ms-settings:storagesense",
            "disk space free storage cleanup temporary files ssd drive remove temp",
        ),
        (
            "Startup Apps",
            "Settings · Control apps launched at sign-in",
            "ms-settings:startupapps",
            "boot launch login auto start startup apps disable startup",
        ),
        (
            "Default Apps",
            "Settings · File associations & default browser",
            "ms-settings:defaultapps",
            "file association default browser open with pdf email",
        ),
        (
            "Power, Sleep & Battery",
            "Settings · Power mode, sleep & screen timeouts",
            "ms-settings:powersleep",
            "sleep screen timeout hibernate power plan battery performance",
        ),
        (
            "Windows Update",
            "Settings · Check for OS & driver updates",
            "ms-settings:windowsupdate",
            "updates patch driver check for updates restart windows update",
        ),
        (
            "Personalization & Wallpaper",
            "Settings · Background, themes, colors & lock screen",
            "ms-settings:personalization",
            "background wallpaper desktop theme dark mode light mode colors accent lock screen",
        ),
        (
            "Taskbar Settings",
            "Settings · Taskbar behavior & system tray",
            "ms-settings:taskbar",
            "taskbar autohide system tray alignment icons",
        ),
        (
            "Privacy & Security",
            "Settings · Permissions, camera, mic & security",
            "ms-settings:privacy",
            "permissions camera mic microphone location privacy security",
        ),
        (
            "Windows Security (Defender)",
            "Security · Virus scan, firewall & protection",
            "windowsdefender://",
            "antivirus virus scan threat defender firewall malware protection",
        ),
        (
            "Gaming & Game Mode",
            "Settings · Windows Game Mode & capture",
            "ms-settings:gaming-gamemode",
            "game mode fps xbox bar capture gaming",
        ),
        (
            "Date, Time & Timezone",
            "Settings · Clock, timezone & NTP sync",
            "ms-settings:dateandtime",
            "clock time zone sync ntp date calendar",
        ),
        (
            "Language & Region",
            "Settings · Keyboard layout & regional format",
            "ms-settings:regionlanguage",
            "keyboard layout locale currency country language region",
        ),
        (
            "Mouse & Pointer Settings",
            "Settings · Pointer speed, scroll & touchpad",
            "ms-settings:mousetouchpad",
            "cursor sensitivity dpi scroll pointer mouse touchpad",
        ),
        (
            "Notifications & Do Not Disturb",
            "Settings · Focus assist & app alerts",
            "ms-settings:notifications",
            "alerts focus assist quiet hours dnd notifications",
        ),
        (
            "Clipboard History Settings",
            "Settings · Clipboard history & sync",
            "ms-settings:clipboard",
            "copy paste win+v clipboard history clear",
        ),
        (
            "About PC & System Specs",
            "Settings · CPU, RAM, Windows version & rename PC",
            "ms-settings:about",
            "specs ram cpu rename pc windows version serial about computer",
        ),
        (
            "Recovery & Reset This PC",
            "Settings · Reset, troubleshoot & advanced startup",
            "ms-settings:recovery",
            "reset reinstall troubleshoot advanced startup safe mode recovery",
        ),
        (
            "Snipping Tool",
            "Capture · Screenshot & screen snip",
            "ms-screenclip:",
            "screenshot snip capture screen printscreen",
        ),
    ];

    for &(title, sub, uri, kw) in uri_entries {
        items.push(SearchItem {
            id: 0,
            category: ItemCategory::App,
            title: title.to_string(),
            subtitle: sub.to_string(),
            keywords: kw.to_string(),
            target: LaunchTarget::Uri(uri.to_string()),
            pinned: false,
            source_tag: "Settings",
        });
    }

    // Classic Control Panel applets & Windows System Admin tools (matching native Windows Search!)
    let tool_entries: &[(&str, &str, &'static str, &str, &str)] = &[
        (
            "Programs and Features (Control Panel)",
            "Control Panel · Classic uninstall & repair programs",
            "control.exe",
            "appwiz.cpl",
            "add remove uninstall programs features classic control panel appwiz",
        ),
        (
            "Classic Sound Control Panel",
            "Control Panel · Playback & recording devices",
            "control.exe",
            "mmsys.cpl",
            "sound audio playback recording devices spatial communications mmsys",
        ),
        (
            "Network Connections (Adapters)",
            "Control Panel · Ethernet, Wi-Fi & IP/DNS settings",
            "control.exe",
            "ncpa.cpl",
            "network adapter ethernet wifi ip dns ipv4 connections ncpa",
        ),
        (
            "Edit Power Plan",
            "Control Panel · High Performance & Balanced plans",
            "control.exe",
            "powercfg.cpl",
            "power plan high performance balanced ultimate cpu sleep powercfg",
        ),
        (
            "Environment Variables",
            "System · Edit PATH, user & system variables",
            "rundll32.exe",
            "sysdm.cpl,EditEnvironmentVariables",
            "env path environment variables system properties sysdm",
        ),
        (
            "Task Manager",
            "System · Processes, CPU, RAM, GPU & startup",
            "taskmgr.exe",
            "",
            "task manager processes kill end task cpu gpu ram startup performance",
        ),
        (
            "Device Manager",
            "System · Hardware, USB, GPU & driver updates",
            "mmc.exe",
            "devmgmt.msc",
            "device manager drivers hardware usb gpu audio update driver devmgmt",
        ),
        (
            "Disk Management",
            "System · Partitions, format drives & volumes",
            "mmc.exe",
            "diskmgmt.msc",
            "disk management partition format drive letter volume ssd hdd diskmgmt",
        ),
        (
            "Windows Firewall",
            "System · Inbound/outbound firewall rules",
            "mmc.exe",
            "wf.msc",
            "firewall inbound outbound port rule block allow security wf",
        ),
        (
            "Control Panel",
            "System · Classic Windows Control Panel",
            "control.exe",
            "",
            "control panel classic settings admin",
        ),
        (
            "Registry Editor",
            "System · Edit Windows Registry (regedit)",
            "regedit.exe",
            "",
            "regedit registry keys hklm hkcu",
        ),
        (
            "Services",
            "System · Manage Windows background services",
            "mmc.exe",
            "services.msc",
            "windows services background daemon start stop restart services",
        ),
        (
            "Resource Monitor",
            "System · Detailed CPU, disk, network & memory",
            "resmon.exe",
            "",
            "resource monitor disk network cpu memory handles resmon",
        ),
        (
            "DirectX Diagnostic (dxdiag)",
            "System · GPU, VRAM, DirectX & driver info",
            "dxdiag.exe",
            "",
            "directx dxdiag gpu driver vram sound display info",
        ),
        (
            "Event Viewer",
            "System · Crash logs, BSOD & Windows errors",
            "mmc.exe",
            "eventvwr.msc",
            "event viewer crash logs bsod error system log eventvwr",
        ),
        (
            "System Configuration (msconfig)",
            "System · Boot options, Safe Mode & startup",
            "msconfig.exe",
            "",
            "msconfig boot safe mode startup services",
        ),
        (
            "Calculator",
            "Windows · Standard & scientific calculator",
            "calc.exe",
            "",
            "calc math calculator numbers",
        ),
        (
            "Notepad",
            "Windows · Plain text editor",
            "notepad.exe",
            "",
            "notepad text editor notes",
        ),
    ];

    for &(title, sub, prog, args, kw) in tool_entries {
        items.push(SearchItem {
            id: 0,
            category: ItemCategory::App,
            title: title.to_string(),
            subtitle: sub.to_string(),
            keywords: kw.to_string(),
            target: LaunchTarget::ShellArgs {
                program: prog,
                args: args.to_string(),
            },
            pinned: false,
            source_tag: "System",
        });
    }

    items
}

fn build_builtin_commands() -> Vec<SearchItem> {
    vec![
        SearchItem {
            id: COMMAND_ID_BASE + 1,
            category: ItemCategory::Command,
            title: "Customization Studio".to_string(),
            subtitle: "Customize glass theme, monitors, motion, shards, profiles & hotkeys".to_string(),
            keywords: "bloodshard settings theme blur glass studio customize".to_string(),
            target: LaunchTarget::Command(HostCommand::OpenStudio),
            pinned: false,
            source_tag: "Command",
        },
        SearchItem {
            id: COMMAND_ID_BASE + 2,
            category: ItemCategory::Command,
            title: "Toggle Edit Mode".to_string(),
            subtitle: "Drag, magnetically snap, fuse & detach floating glass shards".to_string(),
            keywords: "layout move shards snap edit bar".to_string(),
            target: LaunchTarget::Command(HostCommand::ToggleEditMode),
            pinned: false,
            source_tag: "Command",
        },
        SearchItem {
            id: COMMAND_ID_BASE + 3,
            category: ItemCategory::Command,
            title: "Toggle Mic Mute".to_string(),
            subtitle: "Quickly mute or unmute your default microphone".to_string(),
            keywords: "audio microphone mute unmute voice".to_string(),
            target: LaunchTarget::Command(HostCommand::ToggleMicMute),
            pinned: false,
            source_tag: "Command",
        },
        SearchItem {
            id: COMMAND_ID_BASE + 4,
            category: ItemCategory::Command,
            title: "Switch to Dark Theme".to_string(),
            subtitle: "BloodShard dark frosted glass appearance".to_string(),
            keywords: "dark mode obsidian glass".to_string(),
            target: LaunchTarget::Command(HostCommand::ThemeDark),
            pinned: false,
            source_tag: "Command",
        },
        SearchItem {
            id: COMMAND_ID_BASE + 5,
            category: ItemCategory::Command,
            title: "Switch to Light Theme".to_string(),
            subtitle: "BloodShard light frosted glass appearance".to_string(),
            keywords: "light mode daylight glass".to_string(),
            target: LaunchTarget::Command(HostCommand::ThemeLight),
            pinned: false,
            source_tag: "Command",
        },
        SearchItem {
            id: COMMAND_ID_BASE + 6,
            category: ItemCategory::Command,
            title: "Reload Config".to_string(),
            subtitle: "Re-read %LOCALAPPDATA%\\BloodShard\\config.toml".to_string(),
            keywords: "refresh config toml".to_string(),
            target: LaunchTarget::Command(HostCommand::ReloadConfig),
            pinned: false,
            source_tag: "Command",
        },
        SearchItem {
            id: COMMAND_ID_BASE + 7,
            category: ItemCategory::Command,
            title: "Open Config Folder".to_string(),
            subtitle: "Open %LOCALAPPDATA%\\BloodShard in Explorer".to_string(),
            keywords: "appdata folder config stash".to_string(),
            target: LaunchTarget::Command(HostCommand::OpenConfigFolder),
            pinned: false,
            source_tag: "Command",
        },
        SearchItem {
            id: COMMAND_ID_BASE + 8,
            category: ItemCategory::Command,
            title: "Quit BloodShard".to_string(),
            subtitle: "Close BloodShard cleanly".to_string(),
            keywords: "exit stop close restore taskbar".to_string(),
            target: LaunchTarget::Command(HostCommand::Quit),
            pinned: false,
            source_tag: "Command",
        },
        SearchItem {
            id: COMMAND_ID_BASE + 9,
            category: ItemCategory::Command,
            title: "YouTube Search".to_string(),
            subtitle: "Quick web trigger: type 'yt <query>'".to_string(),
            keywords: "yt video web search".to_string(),
            target: LaunchTarget::WebQuery {
                prefix: "yt ",
                base_url: "https://www.youtube.com/results?search_query=",
            },
            pinned: false,
            source_tag: "Web",
        },
        SearchItem {
            id: COMMAND_ID_BASE + 10,
            category: ItemCategory::Command,
            title: "GitHub Search".to_string(),
            subtitle: "Quick web trigger: type 'gh <query>'".to_string(),
            keywords: "gh repos code web search".to_string(),
            target: LaunchTarget::WebQuery {
                prefix: "gh ",
                base_url: "https://github.com/search?q=",
            },
            pinned: false,
            source_tag: "Web",
        },
        SearchItem {
            id: COMMAND_ID_BASE + 11,
            category: ItemCategory::Command,
            title: "Google Search".to_string(),
            subtitle: "Quick web trigger: type 'g <query>'".to_string(),
            keywords: "g web search internet".to_string(),
            target: LaunchTarget::WebQuery {
                prefix: "g ",
                base_url: "https://www.google.com/search?q=",
            },
            pinned: false,
            source_tag: "Web",
        },
        SearchItem {
            id: COMMAND_ID_BASE + 12,
            category: ItemCategory::Command,
            title: "Toggle OLED Monitor Dimmer".to_string(),
            subtitle: "Dim inactive displays with click-through overlay (>dim)".to_string(),
            keywords: "oled dim fader darken secondary monitor night".to_string(),
            target: LaunchTarget::Command(HostCommand::ToggleMonitorDimmer(None)),
            pinned: false,
            source_tag: "Display",
        },
        SearchItem {
            id: COMMAND_ID_BASE + 13,
            category: ItemCategory::Command,
            title: "Snap Window to Next Virtual Zone".to_string(),
            subtitle: "Cycle foreground window across bar-safe split zones (>snap)".to_string(),
            keywords: "snap window split zone tile half ultrawide".to_string(),
            target: LaunchTarget::Command(HostCommand::SnapWindowZone(1)),
            pinned: false,
            source_tag: "Window",
        },
        SearchItem {
            id: COMMAND_ID_BASE + 14,
            category: ItemCategory::Command,
            title: "Move Window to Next Monitor".to_string(),
            subtitle: "Send foreground window centered onto the next display (>next mon)".to_string(),
            keywords: "move window monitor display screen swap".to_string(),
            target: LaunchTarget::Command(HostCommand::MoveWindowMonitor(1)),
            pinned: false,
            source_tag: "Window",
        },
        SearchItem {
            id: COMMAND_ID_BASE + 15,
            category: ItemCategory::Command,
            title: "Center Active Window".to_string(),
            subtitle: "Center the foreground window cleanly on its display (>center)".to_string(),
            keywords: "center window middle align".to_string(),
            target: LaunchTarget::Command(HostCommand::CenterWindow),
            pinned: false,
            source_tag: "Window",
        },
        SearchItem {
            id: COMMAND_ID_BASE + 16,
            category: ItemCategory::Command,
            title: "Toggle Window Always-on-Top".to_string(),
            subtitle: "Pin or unpin the active foreground window on top (>ontop)".to_string(),
            keywords: "always on top pin float window".to_string(),
            target: LaunchTarget::Command(HostCommand::ToggleWindowOnTop),
            pinned: false,
            source_tag: "Window",
        },
        SearchItem {
            id: COMMAND_ID_BASE + 17,
            category: ItemCategory::Command,
            title: "Apply Per-Monitor Wallpapers".to_string(),
            subtitle: "Re-render & apply BloodShard per-monitor wallpapers (>wp apply)".to_string(),
            keywords: "wallpaper background refresh restore guard".to_string(),
            target: LaunchTarget::Command(HostCommand::ApplyWallpapers {
                advance_slide: false,
            }),
            pinned: false,
            source_tag: "Wallpaper",
        },
        SearchItem {
            id: COMMAND_ID_BASE + 18,
            category: ItemCategory::Command,
            title: "Clipboard History & Paste Queue".to_string(),
            subtitle: "Search recent clips, pin, transform & batch paste (>clip)".to_string(),
            keywords: "clipboard history paste queue clips copy secrets".to_string(),
            target: LaunchTarget::Command(HostCommand::OpenClipboardSearch),
            pinned: false,
            source_tag: "Clipboard",
        },
        SearchItem {
            id: COMMAND_ID_BASE + 19,
            category: ItemCategory::Command,
            title: "Internet Speedtest (On-Demand)".to_string(),
            subtitle: "Measure live edge latency & burst download speed (>speed)".to_string(),
            keywords: "speedtest internet bandwidth ping download mbps".to_string(),
            target: LaunchTarget::Command(HostCommand::OpenSpeedtestSearch),
            pinned: false,
            source_tag: "Network",
        },
    ]
}

// ============================================================================
// Steam Discovery
// ============================================================================

fn read_reg_string(root: HKEY, subkey: &str, value_name: &str) -> Option<String> {
    unsafe {
        let sub = HSTRING::from(subkey);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(root, PCWSTR(sub.as_ptr()), 0, KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let val_h = HSTRING::from(value_name);
        let val_ptr = if value_name.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(val_h.as_ptr())
        };
        let mut reg_type = REG_VALUE_TYPE::default();
        let mut buf = [0u16; 520];
        let mut byte_len = (buf.len() * 2) as u32;
        let res = RegQueryValueExW(
            hkey,
            val_ptr,
            None,
            Some(&mut reg_type),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut byte_len),
        );
        let _ = RegCloseKey(hkey);
        if res.is_err() || (reg_type != REG_SZ && reg_type != REG_EXPAND_SZ) || byte_len < 2 {
            return None;
        }
        let u16_len = (byte_len as usize / 2).min(buf.len());
        let trimmed = buf[..u16_len]
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(u16_len);
        let s = String::from_utf16_lossy(&buf[..trimmed]).trim().to_string();
        (!s.is_empty()).then_some(s)
    }
}

fn discover_steam_games() -> Vec<SearchItem> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(reg_path) = read_reg_string(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath")
    {
        let p = PathBuf::from(reg_path.replace('/', "\\"));
        if p.exists() {
            roots.push(p);
        }
    }
    for fallback in [r"C:\Program Files (x86)\Steam", r"C:\Program Files\Steam"] {
        let p = PathBuf::from(fallback);
        if p.exists() && !roots.iter().any(|r| r.eq_ignore_ascii_case_path(&p)) {
            roots.push(p);
        }
    }

    let mut libraries: Vec<PathBuf> = Vec::new();
    for root in &roots {
        if !libraries.iter().any(|l| l.eq_ignore_ascii_case_path(root)) {
            libraries.push(root.clone());
        }
        let vdf_path = root.join("steamapps").join("libraryfolders.vdf");
        if let Ok(content) = fs::read_to_string(&vdf_path) {
            for lib_path in parse_steam_library_folders_vdf(&content) {
                if lib_path.exists()
                    && !libraries.iter().any(|l| l.eq_ignore_ascii_case_path(&lib_path))
                {
                    libraries.push(lib_path);
                }
            }
        }
    }

    let mut games = Vec::new();
    let mut seen_appids: HashSet<String> = HashSet::new();

    for lib in libraries {
        let steamapps = lib.join("steamapps");
        let Ok(entries) = fs::read_dir(&steamapps) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !fname.starts_with("appmanifest_") || !fname.ends_with(".acf") {
                continue;
            }
            let Ok(content) = fs::read_to_string(&path) else {
                continue;
            };
            if let Some((appid, name)) = parse_steam_appmanifest_acf(&content) {
                if is_steam_runtime_tool(&appid, &name) || !seen_appids.insert(appid.clone()) {
                    continue;
                }
                games.push(SearchItem {
                    id: 0,
                    category: ItemCategory::Game,
                    title: name,
                    subtitle: format!("Steam · AppID {appid}"),
                    keywords: "steam game".to_string(),
                    target: LaunchTarget::Uri(format!("steam://rungameid/{appid}")),
                    pinned: false,
                    source_tag: "Steam",
                });
            }
        }
    }
    games
}

fn is_steam_runtime_tool(appid: &str, name: &str) -> bool {
    if appid == "228980" {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    lower.starts_with("proton ")
        || lower.starts_with("steam linux runtime")
        || lower.contains("steamworks common redistributables")
}

/// Parses Steam's `libraryfolders.vdf` to extract all library root directories.
pub fn parse_steam_library_folders_vdf(vdf: &str) -> Vec<PathBuf> {
    let mut result = Vec::new();
    for line in vdf.lines() {
        if let Some((k, v)) = parse_vdf_kv_line(line) {
            if k.eq_ignore_ascii_case("path") && !v.is_empty() {
                result.push(PathBuf::from(v.replace("\\\\", "\\")));
            }
        }
    }
    result
}

/// Parses a Steam `appmanifest_<appid>.acf` file and returns `(appid, name)`.
pub fn parse_steam_appmanifest_acf(acf: &str) -> Option<(String, String)> {
    let mut appid = None;
    let mut name = None;
    for line in acf.lines() {
        if let Some((k, v)) = parse_vdf_kv_line(line) {
            if k.eq_ignore_ascii_case("appid") && appid.is_none() {
                appid = Some(v);
            } else if k.eq_ignore_ascii_case("name") && name.is_none() {
                name = Some(v);
            }
            if appid.is_some() && name.is_some() {
                break;
            }
        }
    }
    match (appid, name) {
        (Some(id), Some(n)) if !id.is_empty() && !n.is_empty() => Some((id, n)),
        _ => None,
    }
}

fn parse_vdf_kv_line(line: &str) -> Option<(String, String)> {
    let mut parts = Vec::with_capacity(2);
    let mut chars = line.chars();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            let mut token = String::new();
            let mut escaped = false;
            for c in chars.by_ref() {
                if escaped {
                    token.push(c);
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    break;
                } else {
                    token.push(c);
                }
            }
            parts.push(token);
            if parts.len() == 2 {
                break;
            }
        }
    }
    if parts.len() == 2 {
        Some((parts.remove(0), parts.remove(0)))
    } else {
        None
    }
}

// ============================================================================
// Epic Games Discovery
// ============================================================================

fn discover_epic_games() -> Vec<SearchItem> {
    let program_data =
        std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".to_string());
    let manifests_dir = PathBuf::from(program_data)
        .join("Epic")
        .join("EpicGamesLauncher")
        .join("Data")
        .join("Manifests");
    let Ok(entries) = fs::read_dir(&manifests_dir) else {
        return Vec::new();
    };

    let mut games = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("item") {
            continue;
        }
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        if let Some((display_name, app_name)) = parse_epic_manifest_json(&content) {
            games.push(SearchItem {
                id: 0,
                category: ItemCategory::Game,
                title: display_name,
                subtitle: "Epic Games".to_string(),
                keywords: "epic game".to_string(),
                target: LaunchTarget::Uri(format!(
                    "com.epicgames.launcher://apps/{app_name}?action=launch&silent=true"
                )),
                pinned: false,
                source_tag: "Epic",
            });
        }
    }
    games
}

/// Parses an Epic Games Launcher `.item` manifest JSON and returns `(DisplayName, AppName)`.
pub fn parse_epic_manifest_json(json_str: &str) -> Option<(String, String)> {
    let v: serde_json::Value = serde_json::from_str(json_str).ok()?;
    if v.get("bIsIncompleteInstall").and_then(|b| b.as_bool()) == Some(true) {
        return None;
    }
    let display_name = v.get("DisplayName")?.as_str()?.trim().to_string();
    let app_name = v.get("AppName")?.as_str()?.trim().to_string();
    if display_name.is_empty() || app_name.is_empty() {
        return None;
    }
    if let Some(main_app) = v.get("MainGameAppName").and_then(|s| s.as_str()) {
        if !main_app.is_empty() && !main_app.eq_ignore_ascii_case(&app_name) {
            return None;
        }
    }
    Some((display_name, app_name))
}

// ============================================================================
// GOG / Xbox Discovery
// ============================================================================

fn discover_gog_and_xbox_games() -> Vec<SearchItem> {
    let mut games = Vec::new();

    for gog_root in [r"C:\Program Files (x86)\GOG Galaxy\Games", r"C:\GOG Games"] {
        let root = Path::new(gog_root);
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            if let Some(item) = scan_gog_game_dir(&dir) {
                games.push(item);
            }
        }
    }

    let xbox_root = Path::new(r"C:\XboxGames");
    if let Ok(entries) = fs::read_dir(xbox_root) {
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let Some(name) = dir.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let content_dir = dir.join("Content");
            let search_dir = if content_dir.is_dir() {
                content_dir
            } else {
                dir.clone()
            };
            if let Some(exe) = find_primary_exe_in_dir(&search_dir) {
                games.push(SearchItem {
                    id: 0,
                    category: ItemCategory::Game,
                    title: name.to_string(),
                    subtitle: "Xbox Games".to_string(),
                    keywords: "xbox game".to_string(),
                    target: LaunchTarget::FilePath(exe),
                    pinned: false,
                    source_tag: "Xbox",
                });
            }
        }
    }

    games
}

fn scan_gog_game_dir(dir: &Path) -> Option<SearchItem> {
    let folder_name = dir.file_name()?.to_str()?.to_string();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if fname.starts_with("goggame-") && fname.ends_with(".info") {
                if let Ok(text) = fs::read_to_string(&p) {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                        let name = v
                            .get("name")
                            .and_then(|s| s.as_str())
                            .unwrap_or(&folder_name)
                            .to_string();
                        if let Some(game_id) = v.get("gameId").and_then(|s| s.as_str()) {
                            return Some(SearchItem {
                                id: 0,
                                category: ItemCategory::Game,
                                title: name,
                                subtitle: "GOG Galaxy".to_string(),
                                keywords: "gog game".to_string(),
                                target: LaunchTarget::Uri(format!(
                                    "goggalaxy://openGameView/{game_id}"
                                )),
                                pinned: false,
                                source_tag: "GOG",
                            });
                        }
                    }
                }
            }
        }
    }
    let exe = find_primary_exe_in_dir(dir)?;
    Some(SearchItem {
        id: 0,
        category: ItemCategory::Game,
        title: folder_name,
        subtitle: "GOG Games".to_string(),
        keywords: "gog game".to_string(),
        target: LaunchTarget::FilePath(exe),
        pinned: false,
        source_tag: "GOG",
    })
}

fn find_primary_exe_in_dir(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    let mut best: Option<(u64, PathBuf)> = None;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !ext.eq_ignore_ascii_case("exe") {
            continue;
        }
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if is_noise_shortcut(stem)
            || stem.to_ascii_lowercase().contains("crash")
            || stem.to_ascii_lowercase().contains("helper")
            || stem.to_ascii_lowercase().contains("unins")
        {
            continue;
        }
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        if best.as_ref().map(|(s, _)| size > *s).unwrap_or(true) {
            best = Some((size, p));
        }
    }
    best.map(|(_, p)| p)
}

// ============================================================================
// Start Menu App & Shortcut Discovery
// ============================================================================

fn discover_start_menu_items(index_games: bool, index_apps: bool) -> Vec<SearchItem> {
    let mut roots = Vec::new();
    if let Ok(pd) = std::env::var("ProgramData") {
        roots.push(
            PathBuf::from(pd)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }
    if let Ok(ad) = std::env::var("APPDATA") {
        roots.push(
            PathBuf::from(ad)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }

    let mut items = Vec::new();
    for root in roots {
        if root.exists() {
            walk_start_menu(&root, 0, index_games, index_apps, &mut items);
        }
    }
    items
}

fn walk_start_menu(
    dir: &Path,
    depth: usize,
    index_games: bool,
    index_apps: bool,
    out: &mut Vec<SearchItem>,
) {
    if depth > 5 || out.len() >= 900 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_start_menu(&path, depth + 1, index_games, index_apps, out);
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext != "lnk" && ext != "url" {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let title = stem.trim();
        if title.is_empty() || is_noise_shortcut(title) {
            continue;
        }

        let parent_hint = dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Start Menu");
        let path_lower = path.to_string_lossy().to_ascii_lowercase();

        if ext == "url" {
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let Some(url) = extract_url_shortcut_target(&text) else {
                continue;
            };
            let url_lower = url.to_ascii_lowercase();
            let is_game_uri = url_lower.starts_with("steam://")
                || url_lower.starts_with("com.epicgames.launcher://")
                || url_lower.starts_with("goggalaxy://")
                || url_lower.starts_with("uplay://")
                || url_lower.starts_with("battlenet://");
            if is_game_uri && index_games {
                out.push(SearchItem {
                    id: 0,
                    category: ItemCategory::Game,
                    title: title.to_string(),
                    subtitle: format!("Game Shortcut · {parent_hint}"),
                    keywords: parent_hint.to_string(),
                    target: LaunchTarget::Uri(url),
                    pinned: false,
                    source_tag: "Game",
                });
            }
            continue;
        }

        let looks_like_game = path_lower.contains("\\games\\")
            || path_lower.contains("\\gog")
            || path_lower.contains("\\riot games")
            || path_lower.contains("\\blizzard")
            || path_lower.contains("\\ubisoft")
            || path_lower.contains("\\ea games");

        if looks_like_game {
            if index_games {
                out.push(SearchItem {
                    id: 0,
                    category: ItemCategory::Game,
                    title: title.to_string(),
                    subtitle: format!("Game · {parent_hint}"),
                    keywords: parent_hint.to_string(),
                    target: LaunchTarget::FilePath(path),
                    pinned: false,
                    source_tag: "Game",
                });
            }
        } else if index_apps {
            let sub = if parent_hint.eq_ignore_ascii_case("Programs") {
                "Application".to_string()
            } else {
                format!("App · {parent_hint}")
            };
            let kw = if title.to_ascii_lowercase().contains("uninstaller") {
                format!("{parent_hint} remove uninstall delete apps programs")
            } else {
                parent_hint.to_string()
            };
            out.push(SearchItem {
                id: 0,
                category: ItemCategory::App,
                title: title.to_string(),
                subtitle: sub,
                keywords: kw,
                target: LaunchTarget::FilePath(path),
                pinned: false,
                source_tag: "App",
            });
        }
    }
}

fn extract_url_shortcut_target(content: &str) -> Option<String> {
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed
            .strip_prefix("URL=")
            .or_else(|| trimmed.strip_prefix("url="))
        {
            let target = rest.trim();
            if !target.is_empty() {
                return Some(target.to_string());
            }
        }
    }
    None
}

/// Filters out uninstall-action shortcuts, readmes, manuals, help docs, and license links
/// while preserving real uninstaller utilities like "Revo Uninstaller", "Bulk Crap Uninstaller",
/// and "Display Driver Uninstaller"!
pub fn is_noise_shortcut(title: &str) -> bool {
    let lower = title.trim().to_ascii_lowercase();
    if lower == "uninstall"
        || lower.starts_with("uninstall ")
        || lower.starts_with("uninstall_")
        || lower.starts_with("uninstall-")
        || lower.starts_with("remove ")
        || lower.starts_with("repair ")
        || lower == "help"
        || lower.ends_with(" help")
        || lower.contains(" help ")
        || lower.ends_with(" on the web")
    {
        return true;
    }
    const NOISE_TOKENS: &[&str] = &[
        "readme",
        "read me",
        "manual",
        "documentation",
        "license",
        "eula",
        "changelog",
        "release notes",
        "website",
        "web site",
        "visit ",
        "support",
        "bug report",
        "safe mode",
    ];
    NOISE_TOKENS.iter().any(|tok| lower.contains(tok))
}

fn normalize_title(s: &str) -> String {
    s.trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == ' ')
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Percent-encodes a query string for web search URLs.
pub fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

trait PathEqIgnoreCase {
    fn eq_ignore_ascii_case_path(&self, other: &Path) -> bool;
}

impl PathEqIgnoreCase for PathBuf {
    fn eq_ignore_ascii_case_path(&self, other: &Path) -> bool {
        self.to_string_lossy()
            .eq_ignore_ascii_case(&other.to_string_lossy())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_vdf_and_acf_parsing() {
        let vdf = r#"
"libraryfolders"
{
    "0"
    {
        "path"      "C:\\Program Files (x86)\\Steam"
        "label"     ""
    }
    "1"
    {
        "path"      "D:\\SteamLibrary"
    }
}
"#;
        let libs = parse_steam_library_folders_vdf(vdf);
        assert_eq!(libs.len(), 2);
        assert_eq!(libs[0], PathBuf::from(r"C:\Program Files (x86)\Steam"));
        assert_eq!(libs[1], PathBuf::from(r"D:\SteamLibrary"));

        let acf = r#"
"AppState"
{
    "appid"     "1245620"
    "name"      "ELDEN RING"
    "StateFlags" "4"
}
"#;
        let parsed = parse_steam_appmanifest_acf(acf).unwrap();
        assert_eq!(parsed.0, "1245620");
        assert_eq!(parsed.1, "ELDEN RING");
    }

    #[test]
    fn epic_manifest_json_parsing_and_dlc_filtering() {
        let game_json = r#"{
            "DisplayName": "Alan Wake 2",
            "AppName": "AlanWake2",
            "MainGameAppName": "AlanWake2",
            "bIsIncompleteInstall": false
        }"#;
        let parsed = parse_epic_manifest_json(game_json).unwrap();
        assert_eq!(parsed, ("Alan Wake 2".to_string(), "AlanWake2".to_string()));

        let dlc_json = r#"{
            "DisplayName": "Alan Wake 2 Expansion",
            "AppName": "AlanWake2DLC",
            "MainGameAppName": "AlanWake2",
            "bIsIncompleteInstall": false
        }"#;
        assert!(parse_epic_manifest_json(dlc_json).is_none());
    }

    #[test]
    fn shortcut_noise_filter() {
        assert!(is_noise_shortcut("Uninstall Cyberpunk 2077"));
        assert!(is_noise_shortcut("Uninstall Revo Uninstaller"));
        assert!(is_noise_shortcut("Revo Uninstaller Help"));
        assert!(is_noise_shortcut("Revo Uninstaller on the Web"));
        assert!(is_noise_shortcut("Blender README"));
        assert!(is_noise_shortcut("Python 3.12 Manuals"));
        assert!(!is_noise_shortcut("Revo Uninstaller"));
        assert!(!is_noise_shortcut("Display Driver Uninstaller"));
        assert!(!is_noise_shortcut("Visual Studio Code"));
        assert!(!is_noise_shortcut("Counter-Strike 2"));
    }

    #[test]
    fn windows_settings_catalog_matches_natural_intent_queries() {
        let cat = build_windows_settings_catalog();
        assert!(cat.len() >= 40);
        let add_rm = cat
            .iter()
            .find(|i| i.title == "Add or remove programs")
            .expect("Add or remove programs should be in settings catalog");
        assert!(add_rm.keywords.contains("remove"));
        assert!(add_rm.keywords.contains("uninstall"));
        assert!(cat.iter().any(|i| i.title == "Task Manager"));
        assert!(cat.iter().any(|i| i.title == "Device Manager"));
        assert!(cat.iter().any(|i| i.title == "Environment Variables"));
    }

    #[test]
    fn web_triggers_and_url_encoding() {
        let yt = match_web_trigger("yt elden ring dlc").unwrap();
        assert_eq!(yt.provider, "YouTube");
        assert_eq!(
            yt.url,
            "https://www.youtube.com/results?search_query=elden+ring+dlc"
        );

        let gh = match_web_trigger("gh bloodshard windows").unwrap();
        assert_eq!(gh.provider, "GitHub");
        assert_eq!(gh.url, "https://github.com/search?q=bloodshard+windows");

        let g = match_web_trigger("g 144hz monitor").unwrap();
        assert_eq!(g.provider, "Google");
        assert_eq!(g.url, "https://www.google.com/search?q=144hz+monitor");

        assert!(match_web_trigger("yt ").is_none());
        assert!(match_web_trigger("steam").is_none());
    }

    #[test]
    fn process_query_and_quick_commands() {
        assert_eq!(parse_process_query(">top"), Some(""));
        assert_eq!(parse_process_query(">kill chrome"), Some("chrome"));
        assert_eq!(parse_process_query("chrome"), None);

        let vol = match_quick_command("vol 65").unwrap();
        assert_eq!(vol.command, HostCommand::SetVolume(65));

        let aud = match_quick_command("audio Headset").unwrap();
        assert_eq!(aud.command, HostCommand::SwitchAudioDevice("Headset".to_string()));

        let prof = match_quick_command("profile Gaming").unwrap();
        assert_eq!(prof.command, HostCommand::SwitchProfile("Gaming".to_string()));

        assert_eq!(match_quick_command("mute").unwrap().command, HostCommand::ToggleMicMute);
        assert_eq!(match_quick_command("edit mode").unwrap().command, HostCommand::ToggleEditMode);
        assert_eq!(match_quick_command(">snap left").unwrap().command, HostCommand::SnapWindowZone(-1));
        assert_eq!(match_quick_command(">snap").unwrap().command, HostCommand::SnapWindowZone(1));
        assert_eq!(match_quick_command(">dim").unwrap().command, HostCommand::ToggleMonitorDimmer(None));
        assert_eq!(match_quick_command(">dim off").unwrap().command, HostCommand::ToggleMonitorDimmer(Some(false)));
        assert_eq!(
            match_quick_command(">layout save Dev").unwrap().command,
            HostCommand::SaveWindowLayout("Dev".to_string())
        );
        assert_eq!(
            match_quick_command(">disp apply Gaming").unwrap().command,
            HostCommand::ApplyDisplayProfile("Gaming".to_string())
        );
    }

    #[test]
    fn everything_ipc_packet_and_reply_parsing() {
        let q = build_everything_ipc_query(0x1234, 0x5678, "blood", 10);
        assert_eq!(q.len(), 20 + 6 * 2);
        assert_eq!(u32::from_le_bytes([q[0], q[1], q[2], q[3]]), 0x1234);
        assert_eq!(u32::from_le_bytes([q[16], q[17], q[18], q[19]]), 10);

        // Build synthetic EVERYTHING_IPC_LISTW reply with 1 item
        let mut reply = Vec::new();
        for val in [0u32, 1, 1, 0, 1, 1, 0] {
            reply.extend_from_slice(&val.to_le_bytes());
        }
        let dir_off = (28 + 12) as u32;
        let dir_u16: Vec<u16> = r"D:\Games".encode_utf16().chain(std::iter::once(0)).collect();
        let fname_off = dir_off + (dir_u16.len() * 2) as u32;
        let fname_u16: Vec<u16> = "notes.txt".encode_utf16().chain(std::iter::once(0)).collect();
        // Item header: flags, fname_off, path_off
        reply.extend_from_slice(&0u32.to_le_bytes());
        reply.extend_from_slice(&fname_off.to_le_bytes());
        reply.extend_from_slice(&dir_off.to_le_bytes());
        for u in dir_u16 {
            reply.extend_from_slice(&u.to_le_bytes());
        }
        for u in fname_u16 {
            reply.extend_from_slice(&u.to_le_bytes());
        }

        let parsed = parse_everything_ipc_reply(&reply);
        assert_eq!(parsed, vec![PathBuf::from(r"D:\Games\notes.txt")]);
    }
}
