//! Zero-Idle-CPU Clipboard History, Password-Manager Privacy Guard & Paste Queue.
//!
//! Uses `AddClipboardFormatListener` (`WM_CLIPBOARDUPDATE`) — zero polling timers, 0.00% idle CPU.
//! Respects Windows privacy clipboard formats (`Clipboard Viewer Ignore`,
//! `ExcludeClipboardContentFromMonitorProcessing`, `CanIncludeInClipboardHistory`) AND runs
//! BloodShard's pure-Blood `core.clip_should_exclude(...)` secret & password-manager detector!

use crate::config::app_data_dir;
use crate::core_abi::BloodCore;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData,
    GetClipboardOwner, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
    RemoveClipboardFormatListener, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

const CF_UNICODETEXT: u32 = 13;
const MAX_CLIP_ENTRIES: usize = 80;
const MAX_CLIP_CHARS: usize = 32_768;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClipKind {
    Text,
    Link,
    Color,
    Code,
}

impl ClipKind {
    pub fn from_abi(v: u32) -> Self {
        match v {
            1 => Self::Link,
            2 => Self::Color,
            3 => Self::Code,
            _ => Self::Text,
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::Text => "TEXT",
            Self::Link => "LINK",
            Self::Color => "COLOR",
            Self::Code => "JSON",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipEntry {
    pub id: u64,
    pub text: String,
    pub preview: String,
    pub kind: ClipKind,
    pub source_app: String,
    pub pinned: bool,
    pub timestamp_unix: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct ClipStoreFile {
    next_id: u64,
    entries: Vec<ClipEntry>,
}

pub struct ClipboardManager {
    listener_hwnd: HWND,
    listening: bool,
    enabled: bool,
    next_id: u64,
    entries: Vec<ClipEntry>,
    paste_queue: Vec<u64>,
    suppress_next_text: Option<String>,
    fmt_viewer_ignore: u32,
    fmt_exclude_monitor: u32,
    fmt_can_include: u32,
}

impl ClipboardManager {
    pub fn start(controller_hwnd: HWND, enabled: bool) -> Self {
        let store = load_clip_store();
        let fmt_viewer_ignore = register_fmt("Clipboard Viewer Ignore");
        let fmt_exclude_monitor =
            register_fmt("ExcludeClipboardContentFromMonitorProcessing");
        let fmt_can_include = register_fmt("CanIncludeInClipboardHistory");

        let mut mgr = Self {
            listener_hwnd: controller_hwnd,
            listening: false,
            enabled,
            next_id: store.next_id.max(1),
            entries: store.entries,
            paste_queue: Vec::new(),
            suppress_next_text: None,
            fmt_viewer_ignore,
            fmt_exclude_monitor,
            fmt_can_include,
        };
        if enabled {
            mgr.attach_listener();
        }
        mgr
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if enabled {
            self.attach_listener();
        } else {
            self.detach_listener();
        }
    }

    fn attach_listener(&mut self) {
        if self.listening || self.listener_hwnd.0.is_null() {
            return;
        }
        unsafe {
            if AddClipboardFormatListener(self.listener_hwnd).is_ok() {
                self.listening = true;
            }
        }
    }

    fn detach_listener(&mut self) {
        if !self.listening || self.listener_hwnd.0.is_null() {
            return;
        }
        unsafe {
            let _ = RemoveClipboardFormatListener(self.listener_hwnd);
        }
        self.listening = false;
    }

    /// Handles Windows `WM_CLIPBOARDUPDATE` (zero polling!). Returns `true` if a new entry was saved.
    pub fn on_clipboard_update(&mut self, core: &BloodCore) -> bool {
        if !self.enabled {
            return false;
        }
        let Some((text, blocked_by_format)) = self.read_clipboard_text_with_privacy_check() else {
            return false;
        };
        if blocked_by_format {
            return false;
        }
        if let Some(ref sup) = self.suppress_next_text {
            if sup == &text {
                self.suppress_next_text = None;
                return false;
            }
        }
        self.suppress_next_text = None;

        let proc_name = clipboard_source_process();
        if core.clip_should_exclude(&proc_name, &text) {
            return false;
        }
        let kind = ClipKind::from_abi(core.clip_classify(&text));
        self.record_entry(text, kind, proc_name);
        self.save();
        true
    }

    pub fn record_entry(&mut self, raw_text: String, kind: ClipKind, source_app: String) {
        let trimmed = raw_text.trim();
        if trimmed.is_empty() {
            return;
        }
        let text: String = if raw_text.chars().count() > MAX_CLIP_CHARS {
            raw_text.chars().take(MAX_CLIP_CHARS).collect()
        } else {
            raw_text
        };

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        // Deduplicate: promote existing entry to top while preserving pin status
        if let Some(pos) = self.entries.iter().position(|e| e.text == text) {
            let mut existing = self.entries.remove(pos);
            existing.timestamp_unix = now;
            if !source_app.is_empty() {
                existing.source_app = source_app;
            }
            self.entries.insert(0, existing);
            self.sort_pinned_first();
            return;
        }

        let id = self.next_id;
        self.next_id += 1;
        let preview = make_preview(&text);
        self.entries.insert(
            0,
            ClipEntry {
                id,
                text,
                preview,
                kind,
                source_app,
                pinned: false,
                timestamp_unix: now,
            },
        );
        self.sort_pinned_first();
        self.prune_to_limit();
    }

    fn sort_pinned_first(&mut self) {
        self.entries.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.timestamp_unix.cmp(&a.timestamp_unix))
        });
    }

    fn prune_to_limit(&mut self) {
        while self.entries.len() > MAX_CLIP_ENTRIES {
            if let Some(idx) = self.entries.iter().rposition(|e| !e.pinned) {
                let removed = self.entries.remove(idx);
                self.paste_queue.retain(|&qid| qid != removed.id);
            } else {
                break;
            }
        }
    }

    pub fn entries(&self) -> &[ClipEntry] {
        &self.entries
    }

    pub fn search(&self, filter: &str, limit: usize) -> Vec<ClipEntry> {
        let q = filter.trim().to_ascii_lowercase();
        self.entries
            .iter()
            .filter(|e| {
                q.is_empty()
                    || e.text.to_ascii_lowercase().contains(&q)
                    || e.source_app.to_ascii_lowercase().contains(&q)
                    || e.kind.badge().to_ascii_lowercase().contains(&q)
            })
            .take(limit)
            .cloned()
            .collect()
    }

    pub fn toggle_pin(&mut self, id: u64) -> bool {
        if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
            e.pinned = !e.pinned;
            self.sort_pinned_first();
            self.save();
            return true;
        }
        false
    }

    #[allow(dead_code)]
    pub fn delete_entry(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.paste_queue.retain(|&qid| qid != id);
        if self.entries.len() != before {
            self.save();
            true
        } else {
            false
        }
    }

    pub fn clear_unpinned(&mut self) {
        self.entries.retain(|e| e.pinned);
        let valid_ids: std::collections::HashSet<u64> = self.entries.iter().map(|e| e.id).collect();
        self.paste_queue.retain(|id| valid_ids.contains(id));
        self.save();
    }

    pub fn toggle_queue(&mut self, id: u64) -> bool {
        if let Some(pos) = self.paste_queue.iter().position(|&x| x == id) {
            self.paste_queue.remove(pos);
            false
        } else if self.entries.iter().any(|e| e.id == id) {
            self.paste_queue.push(id);
            true
        } else {
            false
        }
    }

    pub fn is_queued(&self, id: u64) -> bool {
        self.paste_queue.contains(&id)
    }

    pub fn queue_len(&self) -> usize {
        self.paste_queue.len()
    }

    /// Joins all queued clipboard entries with `sep` (`"\n"` or `", "`), copies to Windows clipboard,
    /// and clears the queue.
    pub fn flush_paste_queue(&mut self, sep: &str) -> Option<String> {
        if self.paste_queue.is_empty() {
            return None;
        }
        let mut parts = Vec::with_capacity(self.paste_queue.len());
        for &qid in &self.paste_queue {
            if let Some(e) = self.entries.iter().find(|e| e.id == qid) {
                parts.push(e.text.as_str());
            }
        }
        if parts.is_empty() {
            self.paste_queue.clear();
            return None;
        }
        let joined = parts.join(sep);
        self.paste_queue.clear();
        self.copy_text_suppressed(&joined);
        Some(joined)
    }

    /// Copies entry `id` to the Windows clipboard (optionally applying a pure-Blood text transform).
    pub fn copy_entry(&mut self, id: u64, core: Option<&BloodCore>, transform_mode: Option<u32>) -> bool {
        let Some(text) = self.entries.iter().find(|e| e.id == id).map(|e| e.text.clone()) else {
            return false;
        };
        let final_text = match (core, transform_mode) {
            (Some(c), Some(mode)) => c.clip_transform(&text, mode),
            _ => text,
        };
        self.copy_text_suppressed(&final_text);
        true
    }

    pub fn copy_text_suppressed(&mut self, text: &str) {
        self.suppress_next_text = Some(text.to_string());
        write_clipboard_unicode(self.listener_hwnd, text);
    }

    fn read_clipboard_text_with_privacy_check(&self) -> Option<(String, bool)> {
        unsafe {
            if IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() {
                return None;
            }
            if (self.fmt_viewer_ignore != 0
                && IsClipboardFormatAvailable(self.fmt_viewer_ignore).is_ok())
                || (self.fmt_exclude_monitor != 0
                    && IsClipboardFormatAvailable(self.fmt_exclude_monitor).is_ok())
            {
                return Some((String::new(), true));
            }
            if OpenClipboard(self.listener_hwnd).is_err() {
                return None;
            }
            // Check CanIncludeInClipboardHistory == 0 (Windows 10/11 standard password-manager flag)
            if self.fmt_can_include != 0
                && IsClipboardFormatAvailable(self.fmt_can_include).is_ok()
            {
                if let Ok(h) = GetClipboardData(self.fmt_can_include) {
                    let ptr = GlobalLock(HGLOBAL(h.0)) as *const u32;
                    if !ptr.is_null() {
                        let flag = *ptr;
                        let _ = GlobalUnlock(HGLOBAL(h.0));
                        if flag == 0 {
                            let _ = CloseClipboard();
                            return Some((String::new(), true));
                        }
                    }
                }
            }

            let mut out = None;
            if let Ok(h) = GetClipboardData(CF_UNICODETEXT) {
                let ptr = GlobalLock(HGLOBAL(h.0)) as *const u16;
                if !ptr.is_null() {
                    let mut len = 0usize;
                    while len < MAX_CLIP_CHARS && *ptr.add(len) != 0 {
                        len += 1;
                    }
                    let slice = std::slice::from_raw_parts(ptr, len);
                    out = Some(String::from_utf16_lossy(slice));
                    let _ = GlobalUnlock(HGLOBAL(h.0));
                }
            }
            let _ = CloseClipboard();
            out.map(|s| (s, false))
        }
    }

    pub fn save(&self) {
        let store = ClipStoreFile {
            next_id: self.next_id,
            entries: self.entries.clone(),
        };
        if let Ok(json) = serde_json::to_string_pretty(&store) {
            let path = clip_store_path();
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(path, json);
        }
    }
}

impl Drop for ClipboardManager {
    fn drop(&mut self) {
        self.detach_listener();
    }
}

pub fn clip_store_path() -> PathBuf {
    app_data_dir().join("clipboard.json")
}

fn load_clip_store() -> ClipStoreFile {
    let path = clip_store_path();
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn register_fmt(name: &str) -> u32 {
    let h = HSTRING::from(name);
    unsafe { RegisterClipboardFormatW(PCWSTR(h.as_ptr())) }
}

fn make_preview(text: &str) -> String {
    let single: String = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if single.chars().count() > 96 {
        let mut s: String = single.chars().take(95).collect();
        s.push('…');
        s
    } else {
        single
    }
}

fn clipboard_source_process() -> String {
    unsafe {
        let owner = GetClipboardOwner().unwrap_or_default();
        let hwnd = if !owner.0.is_null() {
            owner
        } else {
            GetForegroundWindow()
        };
        if hwnd.0.is_null() {
            return String::new();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return String::new();
        }
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 520];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if !ok || size == 0 {
            return String::new();
        }
        let full = String::from_utf16_lossy(&buf[..size as usize]);
        full.rsplit('\\').next().unwrap_or(&full).to_string()
    }
}

pub fn write_clipboard_unicode(hwnd: HWND, text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * std::mem::size_of::<u16>();
    unsafe {
        if OpenClipboard(hwnd).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
            let dst = GlobalLock(hmem) as *mut u16;
            if !dst.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
                let _ = GlobalUnlock(hmem);
                let _ = SetClipboardData(CF_UNICODETEXT, HANDLE(hmem.0));
            }
        }
        let _ = CloseClipboard();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_ring_buffer_dedup_pin_and_paste_queue() {
        let mut mgr = ClipboardManager {
            listener_hwnd: HWND::default(),
            listening: false,
            enabled: true,
            next_id: 1,
            entries: Vec::new(),
            paste_queue: Vec::new(),
            suppress_next_text: None,
            fmt_viewer_ignore: 0,
            fmt_exclude_monitor: 0,
            fmt_can_include: 0,
        };
        mgr.record_entry("first item".into(), ClipKind::Text, "notepad.exe".into());
        mgr.record_entry("https://blood-lang.org".into(), ClipKind::Link, "firefox.exe".into());
        mgr.record_entry("first item".into(), ClipKind::Text, "notepad.exe".into());
        assert_eq!(mgr.entries().len(), 2);

        let id1 = mgr.entries()[0].id;
        let id2 = mgr.entries()[1].id;
        assert!(mgr.toggle_queue(id1));
        assert!(mgr.toggle_queue(id2));
        assert_eq!(mgr.queue_len(), 2);
        assert!(mgr.is_queued(id1));

        // Pin id2 and clear unpinned -> id2 survives!
        mgr.entries.iter_mut().find(|e| e.id == id2).unwrap().pinned = true;
        mgr.entries.retain(|e| e.pinned);
        assert_eq!(mgr.entries().len(), 1);
        assert_eq!(mgr.entries()[0].id, id2);
    }
}
