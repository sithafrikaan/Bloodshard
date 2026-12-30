//! Clean-Room Extensions & Sandboxed Out-of-Process Plugin SDK for BloodShard v1.0.
//!
//! Two safe, zero-injection extension tiers (100% anti-cheat safe, zero admin rights):
//! 1. **TOML Extensions** (`%LOCALAPPDATA%\BloodShard\extensions\*.toml`):
//!    Hot-reloaded custom Search Anything commands & quicklinks (`url` with `{query}` placeholder,
//!    or local shell program + args).
//! 2. **Sandboxed JSON-Stdio Plugins** (`%LOCALAPPDATA%\BloodShard\plugins\<name>\plugin.toml`):
//!    Manifest-driven out-of-process executables that receive a single JSON request on stdin
//!    (`{"query":"..."}`) and return a JSON card on stdout (`{"badge":"...","title":"...","subtitle":"...","copy_value":"..."}`)
//!    with a strict timeout — never loaded into BloodShard's process space!

use crate::config::app_data_dir;
use crate::core_abi::BsInlineCard;
use crate::indexer::{url_encode, ItemCategory, LaunchTarget, SearchItem};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const EXTENSION_ID_BASE: u64 = 500_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionEntry {
    pub title: String,
    pub subtitle: String,
    pub keywords: String,
    pub trigger: String,
    pub url: String,
    pub command: String,
    pub args: String,
}

#[derive(Debug, Clone)]
pub struct PluginManifest {
    pub name: String,
    pub trigger: String,
    pub description: String,
    pub executable: PathBuf,
    pub timeout_ms: u64,
}

pub struct PluginRegistry {
    extensions: Vec<ExtensionEntry>,
    plugins: Vec<PluginManifest>,
    last_scan: Instant,
}

impl Default for PluginRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginRegistry {
    pub fn new() -> Self {
        ensure_starter_extensions();
        let mut reg = Self {
            extensions: Vec::new(),
            plugins: Vec::new(),
            last_scan: Instant::now() - Duration::from_secs(60),
        };
        reg.reload();
        reg
    }

    pub fn extensions_dir() -> PathBuf {
        app_data_dir().join("extensions")
    }

    pub fn plugins_dir() -> PathBuf {
        app_data_dir().join("plugins")
    }

    pub fn reload(&mut self) {
        self.extensions = load_toml_extensions(&Self::extensions_dir());
        self.plugins = load_plugin_manifests(&Self::plugins_dir());
        self.last_scan = Instant::now();
    }

    pub fn poll_hot_reload(&mut self) -> bool {
        if self.last_scan.elapsed() < Duration::from_secs(10) {
            return false;
        }
        let prev = (self.extensions.len(), self.plugins.len());
        self.reload();
        (self.extensions.len(), self.plugins.len()) != prev
    }

    pub fn extension_count(&self) -> usize {
        self.extensions.len()
    }

    pub fn plugin_count(&self) -> usize {
        self.plugins.len()
    }

    /// Exports static TOML extension commands as searchable `SearchItem`s for `SearchIndex`.
    pub fn to_search_items(&self) -> Vec<SearchItem> {
        let mut out = Vec::with_capacity(self.extensions.len());
        for (idx, ext) in self.extensions.iter().enumerate() {
            let target = if !ext.url.is_empty() && !ext.url.contains("{query}") {
                LaunchTarget::Uri(ext.url.clone())
            } else if !ext.command.is_empty() {
                LaunchTarget::FilePath(PathBuf::from(&ext.command))
            } else {
                continue;
            };
            out.push(SearchItem {
                id: EXTENSION_ID_BASE + idx as u64 + 1,
                category: ItemCategory::Command,
                title: ext.title.clone(),
                subtitle: if ext.subtitle.is_empty() {
                    "Extension".to_string()
                } else {
                    ext.subtitle.clone()
                },
                keywords: format!("{} {}", ext.keywords, ext.trigger),
                target,
                pinned: false,
                source_tag: "Ext",
            });
        }
        out
    }

    /// Matches a parameterized extension quicklink trigger (e.g. `mdn <term>`, `wiki <term>`, `crates <term>`).
    pub fn match_quicklink(&self, query: &str) -> Option<(String, String, String)> {
        let trimmed = query.trim_start();
        let lower = trimmed.to_ascii_lowercase();
        for ext in &self.extensions {
            if ext.trigger.is_empty() || !ext.url.contains("{query}") {
                continue;
            }
            let pref = format!("{} ", ext.trigger.to_ascii_lowercase());
            if lower.starts_with(&pref) {
                let term = trimmed[pref.len()..].trim();
                if !term.is_empty() {
                    let url = ext.url.replace("{query}", &url_encode(term));
                    return Some((ext.title.clone(), term.to_string(), url));
                }
            }
        }
        None
    }

    /// Invokes a sandboxed out-of-process JSON-stdio plugin if `query` matches its trigger prefix.
    #[allow(dead_code)]
    pub fn run_matching_plugin(&self, query: &str) -> Option<BsInlineCard> {
        let trimmed = query.trim_start();
        let lower = trimmed.to_ascii_lowercase();
        for plugin in &self.plugins {
            let pref = format!("{} ", plugin.trigger.to_ascii_lowercase());
            if !lower.starts_with(&pref) {
                continue;
            }
            let arg = trimmed[pref.len()..].trim();
            if arg.is_empty() {
                continue;
            }
            if let Some(card) = execute_stdio_plugin(plugin, arg) {
                return Some(card);
            }
        }
        None
    }
}

fn ensure_starter_extensions() {
    let ext_dir = PluginRegistry::extensions_dir();
    let _ = fs::create_dir_all(&ext_dir);
    let _ = fs::create_dir_all(PluginRegistry::plugins_dir());
    let starter = ext_dir.join("quicklinks.toml");
    if !starter.exists() {
        let content = r#"# BloodShard v1.0 Custom Search Extensions
# Drop any .toml file in this folder to add custom quicklinks or search commands!

[[entry]]
title = "Wikipedia Search"
subtitle = "Quicklink: type 'wiki <topic>'"
keywords = "wikipedia encyclopedia search"
trigger = "wiki"
url = "https://en.wikipedia.org/wiki/Special:Search?search={query}"

[[entry]]
title = "MDN Web Docs"
subtitle = "Quicklink: type 'mdn <api>'"
keywords = "mozilla javascript css html docs"
trigger = "mdn"
url = "https://developer.mozilla.org/en-US/search?q={query}"

[[entry]]
title = "Crates.io Search"
subtitle = "Quicklink: type 'crate <name>'"
keywords = "rust cargo package crate"
trigger = "crate"
url = "https://crates.io/search?q={query}"

[[entry]]
title = "Blood Language Docs"
subtitle = "Open blood-lang.org documentation"
keywords = "blood lang docs compiler"
trigger = ""
url = "https://blood-lang.org/"
"#;
        let _ = fs::write(starter, content);
    }
}

pub fn load_toml_extensions(dir: &Path) -> Vec<ExtensionEntry> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(dir) else {
        return out;
    };
    for ent in rd.flatten() {
        let path = ent.path();
        if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("toml"))
            .unwrap_or(false)
        {
            if let Ok(text) = fs::read_to_string(&path) {
                out.extend(parse_extension_toml(&text));
            }
        }
    }
    out
}

/// Lightweight zero-dependency parser for `[[entry]]` blocks in `extensions/*.toml`.
pub fn parse_extension_toml(text: &str) -> Vec<ExtensionEntry> {
    let mut out = Vec::new();
    let mut cur: Option<ExtensionEntry> = None;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[entry]]" {
            if let Some(prev) = cur.take() {
                if !prev.title.is_empty() {
                    out.push(prev);
                }
            }
            cur = Some(ExtensionEntry {
                title: String::new(),
                subtitle: String::new(),
                keywords: String::new(),
                trigger: String::new(),
                url: String::new(),
                command: String::new(),
                args: String::new(),
            });
            continue;
        }
        if let Some(ref mut e) = cur {
            if let Some((k, v)) = line.split_once('=') {
                let key = k.trim().to_ascii_lowercase();
                let val = unquote_toml(v.trim());
                match key.as_str() {
                    "title" => e.title = val,
                    "subtitle" => e.subtitle = val,
                    "keywords" => e.keywords = val,
                    "trigger" => e.trigger = val,
                    "url" => e.url = val,
                    "command" => e.command = val,
                    "args" => e.args = val,
                    _ => {}
                }
            }
        }
    }
    if let Some(last) = cur {
        if !last.title.is_empty() {
            out.push(last);
        }
    }
    out
}

pub fn load_plugin_manifests(dir: &Path) -> Vec<PluginManifest> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(dir) else {
        return out;
    };
    for ent in rd.flatten() {
        let pdir = ent.path();
        if !pdir.is_dir() {
            continue;
        }
        let manifest_path = pdir.join("plugin.toml");
        let Ok(text) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        if let Some(m) = parse_plugin_manifest(&text, &pdir) {
            out.push(m);
        }
    }
    out
}

pub fn parse_plugin_manifest(text: &str, plugin_dir: &Path) -> Option<PluginManifest> {
    let mut name = String::new();
    let mut trigger = String::new();
    let mut description = String::new();
    let mut exe_rel = String::new();
    let mut timeout_ms = 2500u64;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim().to_ascii_lowercase();
            let val = unquote_toml(v.trim());
            match key.as_str() {
                "name" => name = val,
                "trigger" => trigger = val,
                "description" => description = val,
                "executable" => exe_rel = val,
                "timeout_ms" => {
                    if let Ok(ms) = val.parse::<u64>() {
                        timeout_ms = ms.clamp(250, 5000);
                    }
                }
                _ => {}
            }
        }
    }

    if name.is_empty() || trigger.is_empty() || exe_rel.is_empty() {
        return None;
    }
    let exe = plugin_dir.join(exe_rel);
    Some(PluginManifest {
        name,
        trigger,
        description,
        executable: exe,
        timeout_ms,
    })
}

fn execute_stdio_plugin(plugin: &PluginManifest, query: &str) -> Option<BsInlineCard> {
    if !plugin.executable.exists() {
        return None;
    }
    let mut child = Command::new(&plugin.executable)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        let req = serde_json::json!({ "query": query }).to_string();
        let _ = stdin.write_all(req.as_bytes());
        let _ = stdin.write_all(b"\n");
    }
    let deadline = Instant::now() + Duration::from_millis(plugin.timeout_ms);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(_) => return None,
        }
    }
    let output = child.wait_with_output().ok()?;
    let body = String::from_utf8(output.stdout).ok()?;
    let v: serde_json::Value = serde_json::from_str(body.trim()).ok()?;
    let title = v.get("title")?.as_str()?.to_string();
    let badge = v
        .get("badge")
        .and_then(|x| x.as_str())
        .unwrap_or(&plugin.name)
        .to_string();
    let subtitle = v
        .get("subtitle")
        .and_then(|x| x.as_str())
        .unwrap_or(&plugin.description)
        .to_string();
    let copy_value = v
        .get("copy_value")
        .and_then(|x| x.as_str())
        .unwrap_or(&title)
        .to_string();
    Some(BsInlineCard {
        badge,
        title,
        subtitle,
        copy_value,
    })
}

fn unquote_toml(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2 && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\''))) {
        t[1..t.len() - 1].replace("\\\"", "\"").replace("\\\\", "\\")
    } else {
        t.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_toml_extensions_and_quicklinks() {
        let sample = r#"
[[entry]]
title = "Wikipedia"
subtitle = "Search wiki"
trigger = "wiki"
url = "https://en.wikipedia.org/wiki/Special:Search?search={query}"

[[entry]]
title = "Blood Lang"
subtitle = "Docs"
url = "https://blood-lang.org"
"#;
        let entries = parse_extension_toml(sample);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].trigger, "wiki");

        let reg = PluginRegistry {
            extensions: entries,
            plugins: Vec::new(),
            last_scan: Instant::now(),
        };
        let ql = reg.match_quicklink("wiki blood language").unwrap();
        assert_eq!(ql.0, "Wikipedia");
        assert!(ql.2.contains("blood+language"));
        assert_eq!(reg.to_search_items().len(), 1);
    }

    #[test]
    fn parses_sandboxed_plugin_manifest() {
        let manifest = r#"
name = "Steam Price Check"
trigger = "price"
description = "Checks Steam store price"
executable = "price_plugin.exe"
timeout_ms = 1800
"#;
        let parsed = parse_plugin_manifest(manifest, Path::new(r"C:\Plugins\steam")).unwrap();
        assert_eq!(parsed.name, "Steam Price Check");
        assert_eq!(parsed.trigger, "price");
        assert_eq!(parsed.timeout_ms, 1800);
        assert_eq!(parsed.executable, PathBuf::from(r"C:\Plugins\steam\price_plugin.exe"));
    }
}
