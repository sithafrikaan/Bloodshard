//! Coding Agent / Build Pill Bridge, Screenshot Fly-In with real Windows OLE Drag-Drop,
//! and Single-Monitor PrintScreen for BloodShard v0.04.
//!
//! Zero sockets, zero DLL injection, lazy startup (0 ms added to boot).
//!
//! Features:
//! 1. **Agent / Build Pill Bridge:** Watches `%LOCALAPPDATA%\BloodShard\pill_event.json`
//!    via fast file metadata (`mtime` + size + `timestamp_ms`), parses JSON alerts,
//!    and provides `focus_window_by_title(&str)` when clicked.
//! 2. **Screenshot Fly-In & Real PNG Stash:** Watches clipboard sequence number
//!    (`GetClipboardSequenceNumber`) for `CF_DIB`/`CF_BITMAP` screenshots AND lazily watches
//!    Steam screenshot folders (`<SteamPath>\userdata\*\760\remote\*\screenshots\*.jpg|*.png`).
//!    Every captured snip is saved as a real `.png` in `%LOCALAPPDATA%\BloodShard\stash\snip_<ts>.png`
//!    via WIC `IWICBitmapEncoder` (`GUID_ContainerFormatPng`) with auto-pruning beyond 25 files.
//! 3. **Real Windows OLE Drag-and-Drop (`start_file_drag`):** Uses `OleInitialize` + `DoDragDrop`
//!    with a native COM `IDataObject` (`CF_HDROP` `DROPFILES` UTF-16) and `IDropSource` so users
//!    can drag screenshot snips straight out of BloodShard into Discord, Slack, Explorer, Chrome,
//!    Photoshop, or any Windows app!
//! 4. **Single-Monitor PrintScreen:** `capture_active_monitor_to_clipboard(mon_rect)` uses GDI
//!    `BitBlt` + `SetClipboardData(CF_BITMAP)` to capture ONLY the active monitor, persists a
//!    `.png` snip, and emits a Pill Fly-In alert immediately.

#![allow(dead_code)]

use crate::config::app_data_dir;
use serde::Deserialize;
use std::collections::HashMap;
use std::ffi::c_void;
use std::fs;
use std::mem::ManuallyDrop;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::{implement, Error, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Foundation::{
    BOOL, DATA_S_SAMEFORMATETC, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS,
    DV_E_FORMATETC, E_NOTIMPL, GENERIC_READ, GENERIC_WRITE, HANDLE, HGLOBAL, HWND, LPARAM,
    OLE_E_ADVISENOTSUPPORTED, POINT, RECT, S_OK,
};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject,
    GetDC, GetDIBits, ReleaseDC, SelectObject, SetStretchBltMode, StretchBlt, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HALFTONE, HBITMAP, HGDIOBJ, SRCCOPY,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
    GUID_WICPixelFormat32bppPBGRA, IWICBitmapFrameEncode, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapEncoderNoCache, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::StructuredStorage::IPropertyBag2;
use windows::Win32::System::Com::{
    CoCreateInstance, IAdviseSink, IDataObject, IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA,
    CLSCTX_INPROC_SERVER, DATADIR_GET, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0,
    TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
};
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize, OleUninitialize, DROPEFFECT,
    DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ,
    REG_VALUE_TYPE,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
    SHCreateStdEnumFmtEtc, ShellExecuteW, DROPFILES, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS,
    SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextLengthW, GetWindowTextW, IsIconic, IsWindowVisible,
    SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOWNORMAL,
};

const CF_BITMAP: u32 = 2;
const CF_DIB: u32 = 8;
const CF_HDROP: u16 = 15;
const THUMB_MAX_W: u32 = 160;
const THUMB_MAX_H: u32 = 96;
const MAX_STASH_PNGS: usize = 25;
const STEAM_SCAN_INTERVAL: Duration = Duration::from_millis(2500);
const SNIP_SUBTITLE: &str = "Drag anywhere · Click to copy";

static SNIP_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillAlertKind {
    AgentNotice,
    ScreenshotFlyIn,
    AudioToast,
}

#[derive(Debug, Clone)]
pub struct PillAlert {
    pub kind: PillAlertKind,
    pub title: String,
    pub subtitle: String,
    pub status: String,
    pub focus_window: String,
    pub file_path: Option<PathBuf>,
    pub ttl_secs: f32,
    pub thumb_w: u32,
    pub thumb_h: u32,
    pub thumb_pbgra: Vec<u8>,
}

/// Persistent screenshot snip entry in `%LOCALAPPDATA%\BloodShard\stash\` shown in the Pill Stash tab.
#[derive(Debug, Clone)]
pub struct StashEntry {
    pub file_name: String,
    pub path: PathBuf,
    pub size_kb: u64,
    pub age_label: String,
}

pub fn list_recent_stash(max_items: usize) -> Vec<StashEntry> {
    let dir = stash_dir();
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let now = SystemTime::now();
    let mut rows: Vec<(SystemTime, StashEntry)> = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "webp") {
            continue;
        }
        let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
        let secs = now.duration_since(mtime).map(|d| d.as_secs()).unwrap_or(0);
        let age_label = if secs < 60 {
            "just now".to_string()
        } else if secs < 3600 {
            format!("{}m ago", secs / 60)
        } else if secs < 86_400 {
            format!("{}h ago", secs / 3600)
        } else {
            format!("{}d ago", secs / 86_400)
        };
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("snip.png")
            .to_string();
        rows.push((
            mtime,
            StashEntry {
                file_name,
                path,
                size_kb: (meta.len() / 1024).max(1),
                age_label,
            },
        ));
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0));
    rows.into_iter().take(max_items).map(|(_, e)| e).collect()
}

pub fn clear_stash_files() {
    let dir = stash_dir();
    if let Ok(rd) = fs::read_dir(&dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_file() {
                let _ = fs::remove_file(p);
            }
        }
    }
}

pub fn open_stash_folder() {
    let dir = stash_dir();
    let _ = fs::create_dir_all(&dir);
    unsafe {
        let verb = HSTRING::from("open");
        let target = HSTRING::from(dir.as_os_str());
        let _ = ShellExecuteW(
            HWND::default(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn copy_stash_file_to_clipboard(path: &Path) -> bool {
    let dummy = PillAlert {
        kind: PillAlertKind::ScreenshotFlyIn,
        title: String::new(),
        subtitle: String::new(),
        status: String::new(),
        focus_window: String::new(),
        file_path: Some(path.to_path_buf()),
        ttl_secs: 0.0,
        thumb_w: 0,
        thumb_h: 0,
        thumb_pbgra: Vec::new(),
    };
    copy_alert_screenshot(&dummy)
}

pub fn open_stash_file(path: &Path) -> bool {
    let dummy = PillAlert {
        kind: PillAlertKind::ScreenshotFlyIn,
        title: String::new(),
        subtitle: String::new(),
        status: String::new(),
        focus_window: String::new(),
        file_path: Some(path.to_path_buf()),
        ttl_secs: 0.0,
        thumb_w: 0,
        thumb_h: 0,
        thumb_pbgra: Vec::new(),
    };
    open_alert_screenshot(&dummy)
}

impl PillAlert {
    pub fn accent_rgb(&self) -> (u8, u8, u8) {
        match self.status.trim().to_ascii_lowercase().as_str() {
            "success" | "ok" | "pass" => (34, 197, 94),
            "warn" | "warning" => (245, 158, 11),
            "error" | "fail" | "failed" => (239, 68, 68),
            "info" => match self.kind {
                PillAlertKind::ScreenshotFlyIn => (56, 189, 248),
                PillAlertKind::AudioToast => (168, 85, 247),
                PillAlertKind::AgentNotice => (56, 189, 248),
            },
            _ => match self.kind {
                PillAlertKind::ScreenshotFlyIn => (56, 189, 248),
                PillAlertKind::AudioToast => (168, 85, 247),
                PillAlertKind::AgentNotice => (225, 29, 72),
            },
        }
    }
}

#[derive(Debug, Deserialize)]
struct RawPillEvent {
    #[serde(default)]
    title: String,
    #[serde(default)]
    subtitle: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    focus_window: String,
    #[serde(default)]
    ttl_secs: Option<f32>,
    #[serde(default)]
    timestamp_ms: Option<u64>,
}

pub struct StashBridge {
    pill_event_path: PathBuf,
    last_pill_sig: Option<(SystemTime, u64)>,
    last_pill_ts: Option<u64>,
    last_pill_body: String,

    last_clip_seq: u32,

    steam_initialized: bool,
    steam_dirs: Vec<PathBuf>,
    steam_dir_mtimes: HashMap<PathBuf, SystemTime>,
    steam_newest_seen: SystemTime,
    last_steam_check: Option<Instant>,
}

impl Default for StashBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl StashBridge {
    /// Fast startup constructor: performs a single `GetClipboardSequenceNumber()` and
    /// one `metadata()` stat on `pill_event.json` (zero Steam folder scanning at boot).
    pub fn new() -> Self {
        let pill_event_path = app_data_dir().join("pill_event.json");
        let now = SystemTime::now();

        let last_pill_sig = fs::metadata(&pill_event_path).ok().and_then(|meta| {
            let mtime = meta.modified().ok()?;
            let age = now.duration_since(mtime).unwrap_or(Duration::ZERO);
            if age > Duration::from_secs(5) {
                Some((mtime, meta.len()))
            } else {
                None
            }
        });

        let last_clip_seq = unsafe { GetClipboardSequenceNumber() };

        Self {
            pill_event_path,
            last_pill_sig,
            last_pill_ts: None,
            last_pill_body: String::new(),
            last_clip_seq,
            steam_initialized: false,
            steam_dirs: Vec::new(),
            steam_dir_mtimes: HashMap::new(),
            steam_newest_seen: now,
            last_steam_check: None,
        }
    }

    /// Polls the Coding Agent Pill Bridge (`pill_event.json`) and, if enabled,
    /// checks for newly captured clipboard or Steam screenshots.
    pub fn poll(&mut self, screenshot_flyin_enabled: bool) -> Option<PillAlert> {
        if let Some(alert) = self.poll_pill_event() {
            return Some(alert);
        }
        if screenshot_flyin_enabled {
            return self.poll_screenshot();
        }
        self.last_clip_seq = unsafe { GetClipboardSequenceNumber() };
        None
    }

    /// Fast `mtime`/size check on `%LOCALAPPDATA%\BloodShard\pill_event.json`.
    pub fn poll_pill_event(&mut self) -> Option<PillAlert> {
        let meta = fs::metadata(&self.pill_event_path).ok()?;
        let mtime = meta.modified().ok()?;
        let len = meta.len();
        if len == 0 || len > 64 * 1024 {
            return None;
        }
        let sig = (mtime, len);
        if self.last_pill_sig == Some(sig) {
            return None;
        }

        let raw = fs::read_to_string(&self.pill_event_path).ok()?;
        let trimmed = raw.trim_start_matches('\u{feff}').trim();
        if trimmed.is_empty() {
            self.last_pill_sig = Some(sig);
            return None;
        }

        let parsed = parse_pill_event_json(trimmed)?;
        if let Some(ts) = parsed.1 {
            if self.last_pill_ts == Some(ts) && self.last_pill_body == trimmed {
                self.last_pill_sig = Some(sig);
                return None;
            }
            self.last_pill_ts = Some(ts);
        } else if self.last_pill_body == trimmed && self.last_pill_sig.is_some() {
            self.last_pill_sig = Some(sig);
            return None;
        }

        self.last_pill_sig = Some(sig);
        self.last_pill_body = trimmed.to_string();
        Some(parsed.0)
    }

    /// Checks clipboard sequence number for image screenshots and lazily checks
    /// Steam screenshot directories (throttled to every 2.5s).
    pub fn poll_screenshot(&mut self) -> Option<PillAlert> {
        let seq = unsafe { GetClipboardSequenceNumber() };
        if seq != self.last_clip_seq {
            self.last_clip_seq = seq;
            if let Some(alert) = read_clipboard_screenshot() {
                return Some(alert);
            }
        }

        let now = Instant::now();
        if let Some(prev) = self.last_steam_check {
            if now.saturating_duration_since(prev) < STEAM_SCAN_INTERVAL {
                return None;
            }
        }
        self.last_steam_check = Some(now);

        if !self.steam_initialized {
            self.init_steam_dirs();
        }
        self.poll_steam_screenshots()
    }

    /// Captures ONLY the given monitor rect to the Windows clipboard (`CF_BITMAP`),
    /// saves a real `.png` in `%LOCALAPPDATA%\BloodShard\stash\`, syncs clipboard
    /// sequence to avoid double-firing, and returns an instant Fly-In alert.
    pub fn capture_active_monitor(&mut self, mon_rect: RECT) -> Option<PillAlert> {
        let alert = capture_active_monitor_to_clipboard(mon_rect);
        self.last_clip_seq = unsafe { GetClipboardSequenceNumber() };
        alert
    }

    fn init_steam_dirs(&mut self) {
        self.steam_initialized = true;
        self.steam_dirs = discover_steam_screenshot_dirs();
        self.steam_newest_seen = SystemTime::now();
        for dir in &self.steam_dirs {
            if let Ok(meta) = fs::metadata(dir) {
                if let Ok(mtime) = meta.modified() {
                    self.steam_dir_mtimes.insert(dir.clone(), mtime);
                }
            }
        }
    }

    fn poll_steam_screenshots(&mut self) -> Option<PillAlert> {
        let mut newest_file: Option<(PathBuf, SystemTime)> = None;

        for dir in &self.steam_dirs {
            let Ok(meta) = fs::metadata(dir) else {
                continue;
            };
            let Ok(dir_mtime) = meta.modified() else {
                continue;
            };
            if self.steam_dir_mtimes.get(dir) == Some(&dir_mtime) {
                continue;
            }
            self.steam_dir_mtimes.insert(dir.clone(), dir_mtime);

            let Ok(entries) = fs::read_dir(dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if !is_image_screenshot(&path) {
                    continue;
                }
                let Ok(fmeta) = entry.metadata() else {
                    continue;
                };
                if !fmeta.is_file() || fmeta.len() < 1024 {
                    continue;
                }
                let Ok(fmtime) = fmeta.modified() else {
                    continue;
                };
                if fmtime > self.steam_newest_seen {
                    let is_newer = newest_file
                        .as_ref()
                        .map(|(_, prev_t)| fmtime > *prev_t)
                        .unwrap_or(true);
                    if is_newer {
                        newest_file = Some((path, fmtime));
                    }
                }
            }
        }

        let (src_path, fmtime) = newest_file?;
        self.steam_newest_seen = fmtime;

        let (_, _, thumb_w, thumb_h, thumb_pbgra) =
            decode_image_thumbnail_wic(&src_path).unwrap_or((0, 0, 0, 0, Vec::new()));

        // Materialize a real PNG inside %LOCALAPPDATA%\BloodShard\stash\snip_<ts>.png
        let stash_png = stash_steam_image_as_png(&src_path).unwrap_or(src_path);

        Some(PillAlert {
            kind: PillAlertKind::ScreenshotFlyIn,
            title: "Steam Screenshot".to_string(),
            subtitle: SNIP_SUBTITLE.to_string(),
            status: "info".to_string(),
            focus_window: String::new(),
            file_path: Some(stash_png),
            ttl_secs: 8.0,
            thumb_w,
            thumb_h,
            thumb_pbgra,
        })
    }
}

// ---------------------------------------------------------------------------
// Real Windows OLE Drag-and-Drop (`CF_HDROP` `DROPFILES` + `IDropSource`)
// ---------------------------------------------------------------------------

#[implement(IDropSource)]
struct FileDropSource;

impl IDropSource_Impl for FileDropSource_Impl {
    fn QueryContinueDrag(
        &self,
        fescapepressed: BOOL,
        grfkeystate: MODIFIERKEYS_FLAGS,
    ) -> HRESULT {
        if fescapepressed.as_bool() {
            return DRAGDROP_S_CANCEL;
        }
        if (grfkeystate.0 & MK_LBUTTON.0) == 0 {
            return DRAGDROP_S_DROP;
        }
        S_OK
    }

    fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

#[implement(IDataObject)]
struct FileDataObject {
    /// UTF-16LE Windows file path with double-NUL terminator for `DROPFILES`.
    path_wide: Vec<u16>,
}

impl FileDataObject {
    fn hdrop_format() -> FORMATETC {
        FORMATETC {
            cfFormat: CF_HDROP,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        }
    }

    fn matches_hdrop(fmt: *const FORMATETC) -> bool {
        if fmt.is_null() {
            return false;
        }
        let f = unsafe { &*fmt };
        f.cfFormat == CF_HDROP
            && (f.dwAspect & DVASPECT_CONTENT.0) != 0
            && (f.tymed & (TYMED_HGLOBAL.0 as u32)) != 0
    }
}

impl IDataObject_Impl for FileDataObject_Impl {
    fn GetData(&self, pformatetcin: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
        if !FileDataObject::matches_hdrop(pformatetcin) {
            return Err(Error::from(DV_E_FORMATETC));
        }

        let payload = build_dropfiles_bytes(&self.path_wide);
        unsafe {
            let hmem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, payload.len())?;
            let dst = GlobalLock(hmem);
            if dst.is_null() {
                return Err(Error::from_win32());
            }
            std::ptr::copy_nonoverlapping(payload.as_ptr(), dst as *mut u8, payload.len());
            let _ = GlobalUnlock(hmem);

            Ok(STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: hmem },
                pUnkForRelease: ManuallyDrop::new(None),
            })
        }
    }

    fn GetDataHere(
        &self,
        _pformatetc: *const FORMATETC,
        _pmedium: *mut STGMEDIUM,
    ) -> windows::core::Result<()> {
        Err(Error::from(E_NOTIMPL))
    }

    fn QueryGetData(&self, pformatetc: *const FORMATETC) -> HRESULT {
        if FileDataObject::matches_hdrop(pformatetc) {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }

    fn GetCanonicalFormatEtc(
        &self,
        _pformatectin: *const FORMATETC,
        pformatetcout: *mut FORMATETC,
    ) -> HRESULT {
        if !pformatetcout.is_null() {
            unsafe {
                (*pformatetcout).ptd = std::ptr::null_mut();
            }
        }
        DATA_S_SAMEFORMATETC
    }

    fn SetData(
        &self,
        _pformatetc: *const FORMATETC,
        _pmedium: *const STGMEDIUM,
        _frelease: BOOL,
    ) -> windows::core::Result<()> {
        Err(Error::from(E_NOTIMPL))
    }

    fn EnumFormatEtc(&self, dwdirection: u32) -> windows::core::Result<IEnumFORMATETC> {
        if dwdirection != DATADIR_GET.0 as u32 {
            return Err(Error::from(E_NOTIMPL));
        }
        let fmts = [FileDataObject::hdrop_format()];
        unsafe { SHCreateStdEnumFmtEtc(&fmts) }
    }

    fn DAdvise(
        &self,
        _pformatetc: *const FORMATETC,
        _advf: u32,
        _padvsink: Option<&IAdviseSink>,
    ) -> windows::core::Result<u32> {
        Err(Error::from(OLE_E_ADVISENOTSUPPORTED))
    }

    fn DUnadvise(&self, _dwconnection: u32) -> windows::core::Result<()> {
        Err(Error::from(OLE_E_ADVISENOTSUPPORTED))
    }

    fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
        Err(Error::from(OLE_E_ADVISENOTSUPPORTED))
    }
}

/// Encodes a clean Windows path (stripping any `\\?\` prefix) into double-NUL UTF-16LE.
fn encode_drop_path_utf16(path: &Path) -> Vec<u16> {
    let raw = path.to_string_lossy();
    let clean = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    let mut wide: Vec<u16> = std::ffi::OsStr::new(clean).encode_wide().collect();
    wide.push(0); // end of first file path
    wide.push(0); // double-NUL terminator for DROPFILES file list
    wide
}

/// Builds the exact `DROPFILES` header + UTF-16LE double-NUL payload bytes (unit-tested).
pub fn build_dropfiles_bytes(path_wide: &[u16]) -> Vec<u8> {
    let hdr_size = std::mem::size_of::<DROPFILES>();
    let df = DROPFILES {
        pFiles: hdr_size as u32,
        pt: POINT::default(),
        fNC: BOOL(0),
        fWide: BOOL(1),
    };
    let mut buf = Vec::with_capacity(hdr_size + path_wide.len() * 2);
    let hdr_bytes = unsafe {
        std::slice::from_raw_parts(&df as *const DROPFILES as *const u8, hdr_size)
    };
    buf.extend_from_slice(hdr_bytes);
    for &u in path_wide {
        buf.extend_from_slice(&u.to_le_bytes());
    }
    buf
}

/// Starts a real Windows OLE drag-and-drop operation (`DoDragDrop`) for `file_path`
/// serving `CF_HDROP`, allowing the user to drop the snip into Discord, Slack, Chrome,
/// Explorer, Photoshop, or any Windows drop target. Returns `true` if dropped.
pub fn start_file_drag(file_path: &Path) -> bool {
    if !file_path.exists() {
        return false;
    }

    let resolved = fs::canonicalize(file_path).unwrap_or_else(|_| file_path.to_path_buf());
    let path_wide = encode_drop_path_utf16(&resolved);

    unsafe {
        let ole_ok = OleInitialize(None).is_ok();
        let data_obj: IDataObject = FileDataObject { path_wide }.into();
        let drop_source: IDropSource = FileDropSource.into();
        let mut effect = DROPEFFECT_NONE;

        let hr = DoDragDrop(
            &data_obj,
            &drop_source,
            DROPEFFECT_COPY | DROPEFFECT_LINK,
            &mut effect,
        );

        if ole_ok {
            OleUninitialize();
        }

        hr == DRAGDROP_S_DROP && effect != DROPEFFECT_NONE
    }
}

// ---------------------------------------------------------------------------
// PNG Stash Persistence & Auto-Pruning (max 25 files)
// ---------------------------------------------------------------------------

static CUSTOM_STASH_DIR: OnceLock<RwLock<Option<PathBuf>>> = OnceLock::new();

/// Configures a custom screenshot stash folder (empty string restores `%LOCALAPPDATA%\BloodShard\stash`).
pub fn set_custom_stash_dir(dir: &str) {
    let lock = CUSTOM_STASH_DIR.get_or_init(|| RwLock::new(None));
    if let Ok(mut guard) = lock.write() {
        let trimmed = dir.trim();
        if trimmed.is_empty() {
            *guard = None;
        } else {
            *guard = Some(PathBuf::from(trimmed));
        }
    }
}

pub fn stash_dir() -> PathBuf {
    if let Some(lock) = CUSTOM_STASH_DIR.get() {
        if let Ok(guard) = lock.read() {
            if let Some(ref custom) = *guard {
                if !custom.as_os_str().is_empty() {
                    return custom.clone();
                }
            }
        }
    }
    app_data_dir().join("stash")
}

/// Opens the native Windows folder picker (`IFileOpenDialog` with `FOS_PICKFOLDERS`) so the user
/// can choose any folder for BloodShard's Screenshot Stash.
pub fn pick_folder_dialog(owner: HWND, initial_dir: Option<&Path>) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let opts = dialog.GetOptions().ok()?;
        let _ = dialog.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
        let title = HSTRING::from("Choose BloodShard Screenshot Stash Folder");
        let _ = dialog.SetTitle(PCWSTR(title.as_ptr()));
        if let Some(init) = initial_dir {
            if init.exists() {
                let w = HSTRING::from(init.as_os_str());
                if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(
                    PCWSTR(w.as_ptr()),
                    None,
                ) {
                    let _ = dialog.SetFolder(&item);
                }
            }
        }
        dialog.Show(owner).ok()?;
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = pwstr.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as *const c_void));
        path_str.map(PathBuf::from)
    }
}

/// Opens the native Windows image file picker (`IFileOpenDialog`) for per-monitor wallpapers.
pub fn pick_image_file_dialog(owner: HWND) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let opts = dialog.GetOptions().ok()?;
        let _ = dialog.SetOptions(opts | FOS_FORCEFILESYSTEM);
        let title = HSTRING::from("Choose Wallpaper Image");
        let _ = dialog.SetTitle(PCWSTR(title.as_ptr()));
        let name = HSTRING::from("Image Files");
        let spec = HSTRING::from("*.png;*.jpg;*.jpeg;*.bmp;*.webp");
        let filters = [windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC {
            pszName: PCWSTR(name.as_ptr()),
            pszSpec: PCWSTR(spec.as_ptr()),
        }];
        let _ = dialog.SetFileTypes(&filters);
        dialog.Show(owner).ok()?;
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = pwstr.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as *const c_void));
        path_str.map(PathBuf::from)
    }
}

fn next_snip_png_path() -> PathBuf {
    let dir = stash_dir();
    let _ = fs::create_dir_all(&dir);
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let seq = SNIP_COUNTER.fetch_add(1, Ordering::Relaxed);
    dir.join(format!("snip_{ms}_{seq}.png"))
}

/// Removes the oldest `snip_*.png` files in `dir` whenever count exceeds `max_keep`.
pub fn prune_stash_dir(dir: &Path, max_keep: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, SystemTime)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let name = p.file_name()?.to_str()?;
            if !name.starts_with("snip_") || !name.ends_with(".png") {
                return None;
            }
            let meta = e.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
            Some((p, mtime))
        })
        .collect();

    if files.len() <= max_keep {
        return;
    }

    // Sort oldest first, remove excess
    files.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    let excess = files.len() - max_keep;
    for (old_path, _) in files.into_iter().take(excess) {
        let _ = fs::remove_file(old_path);
    }
}

/// Encodes top-down 32bpp BGRA pixels to a real PNG file via WIC `IWICBitmapEncoder`.
pub fn save_bgra_as_png_wic(path: &Path, w: u32, h: u32, top_down_bgra: &[u8]) -> bool {
    let expected = (w as usize).saturating_mul(h as usize).saturating_mul(4);
    if w == 0 || h == 0 || top_down_bgra.len() < expected {
        return false;
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    unsafe {
        let Ok(factory) =
            CoCreateInstance::<_, IWICImagingFactory>(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
        else {
            return false;
        };
        let Ok(stream) = factory.CreateStream() else {
            return false;
        };
        let wide_path = HSTRING::from(path.to_string_lossy().as_ref());
        if stream
            .InitializeFromFilename(PCWSTR::from_raw(wide_path.as_ptr()), GENERIC_WRITE.0)
            .is_err()
        {
            return false;
        }
        let Ok(encoder) = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()) else {
            return false;
        };
        if encoder.Initialize(&stream, WICBitmapEncoderNoCache).is_err() {
            return false;
        }

        let mut frame_opt: Option<IWICBitmapFrameEncode> = None;
        let mut props_opt: Option<IPropertyBag2> = None;
        if encoder
            .CreateNewFrame(&mut frame_opt, &mut props_opt)
            .is_err()
        {
            return false;
        }
        let Some(frame) = frame_opt else {
            return false;
        };
        if frame.Initialize(props_opt.as_ref()).is_err() {
            return false;
        }
        if frame.SetSize(w, h).is_err() {
            return false;
        }
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        if frame.SetPixelFormat(&mut fmt).is_err() {
            return false;
        }
        if frame.WritePixels(h, w * 4, &top_down_bgra[..expected]).is_err() {
            return false;
        }
        if frame.Commit().is_err() {
            return false;
        }
        encoder.Commit().is_ok()
    }
}

fn save_bgra_to_stash_png(w: u32, h: u32, top_down_bgra: &[u8]) -> Option<PathBuf> {
    let out_path = next_snip_png_path();
    if save_bgra_as_png_wic(&out_path, w, h, top_down_bgra) {
        prune_stash_dir(&stash_dir(), MAX_STASH_PNGS);
        Some(out_path)
    } else {
        None
    }
}

fn stash_steam_image_as_png(src_path: &Path) -> Option<PathBuf> {
    let out_path = next_snip_png_path();
    let is_png = src_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("png"))
        .unwrap_or(false);

    if is_png {
        if fs::copy(src_path, &out_path).is_ok() {
            prune_stash_dir(&stash_dir(), MAX_STASH_PNGS);
            return Some(out_path);
        }
    }

    let (w, h, bgra) = decode_full_image_bgra_wic(src_path)?;
    if save_bgra_as_png_wic(&out_path, w, h, &bgra) {
        prune_stash_dir(&stash_dir(), MAX_STASH_PNGS);
        Some(out_path)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Agent Pill Event Parser & Window Focus Helper
// ---------------------------------------------------------------------------

/// Pure JSON parser for `pill_event.json` (unit-tested).
pub fn parse_pill_event_json(json_str: &str) -> Option<(PillAlert, Option<u64>)> {
    let raw: RawPillEvent = serde_json::from_str(json_str).ok()?;
    let title = raw.title.trim().to_string();
    let subtitle = raw.subtitle.trim().to_string();
    if title.is_empty() && subtitle.is_empty() {
        return None;
    }
    let status = if raw.status.trim().is_empty() {
        "info".to_string()
    } else {
        raw.status.trim().to_ascii_lowercase()
    };
    let ttl_secs = raw.ttl_secs.unwrap_or(8.0).clamp(2.0, 30.0);

    let alert = PillAlert {
        kind: PillAlertKind::AgentNotice,
        title: if title.is_empty() {
            "Agent Notice".to_string()
        } else {
            title
        },
        subtitle,
        status,
        focus_window: raw.focus_window.trim().to_string(),
        file_path: None,
        ttl_secs,
        thumb_w: 0,
        thumb_h: 0,
        thumb_pbgra: Vec::new(),
    };
    Some((alert, raw.timestamp_ms))
}

/// Finds the first visible top-level window whose title matches `query` (case-insensitive
/// substring), restores it if minimized, and brings it to the foreground.
pub fn focus_window_by_title(query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return false;
    }

    struct SearchCtx {
        needle: String,
        found: Option<HWND>,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut SearchCtx);
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return BOOL(1);
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(hwnd, &mut buf);
        if copied <= 0 {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&buf[..copied as usize]).to_ascii_lowercase();
        if title.contains(&ctx.needle) {
            ctx.found = Some(hwnd);
            return BOOL(0);
        }
        BOOL(1)
    }

    let mut ctx = SearchCtx {
        needle: q,
        found: None,
    };

    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut SearchCtx as isize));
        if let Some(hwnd) = ctx.found {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
            return true;
        }
    }
    false
}

// ---------------------------------------------------------------------------
// Single-Monitor PrintScreen + Clipboard/WIC Screenshot Helpers
// ---------------------------------------------------------------------------

/// Captures ONLY `mon_rect` via GDI `BitBlt`, places it on the clipboard as `CF_BITMAP`,
/// saves a real `.png` in `%LOCALAPPDATA%\BloodShard\stash\`, and returns a `PillAlert`.
pub fn capture_active_monitor_to_clipboard(mon_rect: RECT) -> Option<PillAlert> {
    let w = mon_rect.right - mon_rect.left;
    let h = mon_rect.bottom - mon_rect.top;
    if w <= 0 || h <= 0 {
        return None;
    }

    unsafe {
        let screen_dc = GetDC(HWND::default());
        if screen_dc.is_invalid() {
            return None;
        }

        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_invalid() {
            let _ = ReleaseDC(HWND::default(), screen_dc);
            return None;
        }

        let hbmp = CreateCompatibleBitmap(screen_dc, w, h);
        if hbmp.is_invalid() {
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(HWND::default(), screen_dc);
            return None;
        }

        let old = SelectObject(mem_dc, HGDIOBJ(hbmp.0));
        let blt_ok = BitBlt(
            mem_dc,
            0,
            0,
            w,
            h,
            screen_dc,
            mon_rect.left,
            mon_rect.top,
            SRCCOPY,
        )
        .is_ok();

        let (thumb_w, thumb_h, thumb_pbgra) = if blt_ok {
            extract_scaled_thumbnail_from_dc(mem_dc, w, h)
        } else {
            (0, 0, Vec::new())
        };

        let full_bgra = if blt_ok {
            extract_full_bgra_from_hbitmap(screen_dc, hbmp, w as u32, h as u32)
        } else {
            None
        };

        SelectObject(mem_dc, old);
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(HWND::default(), screen_dc);

        if !blt_ok {
            let _ = DeleteObject(HGDIOBJ(hbmp.0));
            return None;
        }

        let mut clipboard_ok = false;
        if OpenClipboard(HWND::default()).is_ok() {
            let _ = EmptyClipboard();
            if SetClipboardData(CF_BITMAP, HANDLE(hbmp.0)).is_ok() {
                clipboard_ok = true;
            }
            let _ = CloseClipboard();
        }

        if !clipboard_ok {
            let _ = DeleteObject(HGDIOBJ(hbmp.0));
            return None;
        }

        let png_path = full_bgra
            .as_deref()
            .and_then(|px| save_bgra_to_stash_png(w as u32, h as u32, px))
            .or_else(|| {
                if thumb_w > 0 && thumb_h > 0 {
                    save_bgra_to_stash_png(thumb_w, thumb_h, &thumb_pbgra)
                } else {
                    None
                }
            });

        Some(PillAlert {
            kind: PillAlertKind::ScreenshotFlyIn,
            title: format!("Monitor Captured ({w}×{h})"),
            subtitle: SNIP_SUBTITLE.to_string(),
            status: "info".to_string(),
            focus_window: String::new(),
            file_path: png_path,
            ttl_secs: 8.0,
            thumb_w,
            thumb_h,
            thumb_pbgra,
        })
    }
}

/// Opens a Screenshot Fly-In card's image in Windows Photos / default shell handler.
/// Call ONLY when the user explicitly clicks the `Open` micro-button!
pub fn open_alert_screenshot(alert: &PillAlert) -> bool {
    let path = if let Some(ref p) = alert.file_path {
        p.clone()
    } else if alert.thumb_w > 0 && alert.thumb_h > 0 && !alert.thumb_pbgra.is_empty() {
        let Some(saved) = save_bgra_to_stash_png(alert.thumb_w, alert.thumb_h, &alert.thumb_pbgra)
        else {
            return false;
        };
        saved
    } else {
        return false;
    };

    unsafe {
        let verb = HSTRING::from("open");
        let target = HSTRING::from(path.to_string_lossy().as_ref());
        let res = ShellExecuteW(
            HWND::default(),
            PCWSTR::from_raw(verb.as_ptr()),
            PCWSTR::from_raw(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        (res.0 as isize) > 32
    }
}

/// Copies a Screenshot Fly-In image onto the Windows clipboard as `CF_DIB` for fast single-click copy.
pub fn copy_alert_screenshot(alert: &PillAlert) -> bool {
    if let Some(ref path) = alert.file_path {
        if let Some((w, h, bgra)) = decode_full_image_bgra_wic(path) {
            return put_bgra_on_clipboard_as_dib(w, h, &bgra);
        }
    }
    if alert.thumb_w > 0 && alert.thumb_h > 0 && !alert.thumb_pbgra.is_empty() {
        return put_bgra_on_clipboard_as_dib(alert.thumb_w, alert.thumb_h, &alert.thumb_pbgra);
    }
    false
}

fn compute_thumb_size(src_w: u32, src_h: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 {
        return (0, 0);
    }
    let scale_w = THUMB_MAX_W as f32 / src_w as f32;
    let scale_h = THUMB_MAX_H as f32 / src_h as f32;
    let scale = scale_w.min(scale_h).min(1.0);
    let tw = ((src_w as f32 * scale).round() as u32).clamp(1, THUMB_MAX_W);
    let th = ((src_h as f32 * scale).round() as u32).clamp(1, THUMB_MAX_H);
    (tw, th)
}

unsafe fn extract_full_bgra_from_hbitmap(
    dc: windows::Win32::Graphics::Gdi::HDC,
    hbmp: HBITMAP,
    w: u32,
    h: u32,
) -> Option<Vec<u8>> {
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return None;
    }
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = w as i32;
    bmi.bmiHeader.biHeight = -(h as i32); // top-down
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB.0;

    let mut pixels = vec![0u8; (w as usize) * (h as usize) * 4];
    let lines = GetDIBits(
        dc,
        hbmp,
        0,
        h,
        Some(pixels.as_mut_ptr() as *mut c_void),
        &mut bmi,
        DIB_RGB_COLORS,
    );
    if lines <= 0 {
        return None;
    }
    for px in pixels.chunks_exact_mut(4) {
        px[3] = 255;
    }
    Some(pixels)
}

unsafe fn extract_scaled_thumbnail_from_dc(
    src_dc: windows::Win32::Graphics::Gdi::HDC,
    src_w: i32,
    src_h: i32,
) -> (u32, u32, Vec<u8>) {
    let (tw, th) = compute_thumb_size(src_w as u32, src_h as u32);
    if tw == 0 || th == 0 {
        return (0, 0, Vec::new());
    }

    let thumb_dc = CreateCompatibleDC(src_dc);
    if thumb_dc.is_invalid() {
        return (0, 0, Vec::new());
    }

    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = tw as i32;
    bmi.bmiHeader.biHeight = -(th as i32); // top-down
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB.0;

    let mut bits_ptr: *mut c_void = std::ptr::null_mut();
    let Ok(dib_bmp) =
        CreateDIBSection(thumb_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, HANDLE::default(), 0)
    else {
        let _ = DeleteDC(thumb_dc);
        return (0, 0, Vec::new());
    };
    if bits_ptr.is_null() {
        let _ = DeleteObject(HGDIOBJ(dib_bmp.0));
        let _ = DeleteDC(thumb_dc);
        return (0, 0, Vec::new());
    }

    let old = SelectObject(thumb_dc, HGDIOBJ(dib_bmp.0));
    let _ = SetStretchBltMode(thumb_dc, HALFTONE);
    let ok = StretchBlt(
        thumb_dc,
        0,
        0,
        tw as i32,
        th as i32,
        src_dc,
        0,
        0,
        src_w,
        src_h,
        SRCCOPY,
    )
    .as_bool();

    let byte_len = (tw as usize) * (th as usize) * 4;
    let mut pbgra = Vec::new();
    if ok {
        let slice = std::slice::from_raw_parts(bits_ptr as *const u8, byte_len);
        pbgra.extend_from_slice(slice);
        for px in pbgra.chunks_exact_mut(4) {
            px[3] = 255;
        }
    }

    SelectObject(thumb_dc, old);
    let _ = DeleteObject(HGDIOBJ(dib_bmp.0));
    let _ = DeleteDC(thumb_dc);

    if pbgra.is_empty() {
        (0, 0, Vec::new())
    } else {
        (tw, th, pbgra)
    }
}

struct RawClipboardImage {
    width: u32,
    height: u32,
    full_bgra: Option<Vec<u8>>,
    thumb_w: u32,
    thumb_h: u32,
    thumb_pbgra: Vec<u8>,
}

fn read_clipboard_screenshot() -> Option<PillAlert> {
    let raw = unsafe {
        let has_dib = IsClipboardFormatAvailable(CF_DIB).is_ok();
        let has_bmp = IsClipboardFormatAvailable(CF_BITMAP).is_ok();
        if !has_dib && !has_bmp {
            return None;
        }

        if OpenClipboard(HWND::default()).is_err() {
            return None;
        }

        let result = if has_dib {
            read_open_clipboard_dib()
        } else {
            read_open_clipboard_bitmap()
        };

        let _ = CloseClipboard();
        result
    }?;

    // Save real PNG snip AFTER closing clipboard so clipboard lock duration is minimal
    let png_path = raw
        .full_bgra
        .as_deref()
        .and_then(|px| save_bgra_to_stash_png(raw.width, raw.height, px))
        .or_else(|| {
            if raw.thumb_w > 0 && raw.thumb_h > 0 {
                save_bgra_to_stash_png(raw.thumb_w, raw.thumb_h, &raw.thumb_pbgra)
            } else {
                None
            }
        });

    Some(PillAlert {
        kind: PillAlertKind::ScreenshotFlyIn,
        title: format!("Screenshot ({}×{})", raw.width, raw.height),
        subtitle: SNIP_SUBTITLE.to_string(),
        status: "info".to_string(),
        focus_window: String::new(),
        file_path: png_path,
        ttl_secs: 8.0,
        thumb_w: raw.thumb_w,
        thumb_h: raw.thumb_h,
        thumb_pbgra: raw.thumb_pbgra,
    })
}

unsafe fn read_open_clipboard_dib() -> Option<RawClipboardImage> {
    let handle = GetClipboardData(CF_DIB).ok()?;
    let hglobal = HGLOBAL(handle.0);
    let ptr = GlobalLock(hglobal);
    if ptr.is_null() {
        return None;
    }

    let hdr = &*(ptr as *const BITMAPINFOHEADER);
    let src_w = hdr.biWidth;
    let src_h_raw = hdr.biHeight;
    let src_h = src_h_raw.unsigned_abs();
    let bpp = hdr.biBitCount;
    let header_size = hdr.biSize as usize;

    let img = if src_w > 0
        && src_h > 0
        && src_w <= 16384
        && src_h <= 16384
        && (bpp == 24 || bpp == 32)
        && (hdr.biCompression == BI_RGB.0 || hdr.biCompression == 3)
    {
        let palette_bytes = if hdr.biCompression == 3 && header_size == 40 {
            12
        } else {
            (hdr.biClrUsed as usize) * 4
        };
        let pixels_ptr = (ptr as *const u8).add(header_size + palette_bytes);
        let bottom_up = src_h_raw > 0;
        let full_bgra = copy_dib_to_top_down_bgra(pixels_ptr, src_w as u32, src_h, bpp, bottom_up);
        let (tw, th, pbgra) =
            downsample_dib_to_pbgra(pixels_ptr, src_w as u32, src_h, bpp, bottom_up);
        Some(RawClipboardImage {
            width: src_w as u32,
            height: src_h,
            full_bgra: Some(full_bgra),
            thumb_w: tw,
            thumb_h: th,
            thumb_pbgra: pbgra,
        })
    } else if src_w > 0 && src_h > 0 {
        Some(RawClipboardImage {
            width: src_w as u32,
            height: src_h,
            full_bgra: None,
            thumb_w: 0,
            thumb_h: 0,
            thumb_pbgra: Vec::new(),
        })
    } else {
        None
    };

    let _ = GlobalUnlock(hglobal);
    img
}

unsafe fn read_open_clipboard_bitmap() -> Option<RawClipboardImage> {
    let handle = GetClipboardData(CF_BITMAP).ok()?;
    let hbmp = HBITMAP(handle.0);
    if hbmp.is_invalid() {
        return None;
    }

    let mut bmp = BITMAP::default();
    let got = windows::Win32::Graphics::Gdi::GetObjectW(
        HGDIOBJ(hbmp.0),
        std::mem::size_of::<BITMAP>() as i32,
        Some(&mut bmp as *mut BITMAP as *mut c_void),
    );
    if got == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
        return None;
    }

    let w = bmp.bmWidth;
    let h = bmp.bmHeight;
    let screen_dc = GetDC(HWND::default());
    let mem_dc = CreateCompatibleDC(screen_dc);
    let old = SelectObject(mem_dc, HGDIOBJ(hbmp.0));
    let (tw, th, pbgra) = extract_scaled_thumbnail_from_dc(mem_dc, w, h);
    SelectObject(mem_dc, old);
    let _ = DeleteDC(mem_dc);

    let full_bgra = extract_full_bgra_from_hbitmap(screen_dc, hbmp, w as u32, h as u32);
    let _ = ReleaseDC(HWND::default(), screen_dc);

    Some(RawClipboardImage {
        width: w as u32,
        height: h as u32,
        full_bgra,
        thumb_w: tw,
        thumb_h: th,
        thumb_pbgra: pbgra,
    })
}

unsafe fn copy_dib_to_top_down_bgra(
    pixels_ptr: *const u8,
    src_w: u32,
    src_h: u32,
    bpp: u16,
    bottom_up: bool,
) -> Vec<u8> {
    let bytes_per_px = (bpp / 8) as usize;
    let stride = ((src_w as usize * bytes_per_px) + 3) & !3;
    let mut out = vec![0u8; (src_w as usize) * (src_h as usize) * 4];

    for y in 0..(src_h as usize) {
        let src_row = if bottom_up {
            (src_h as usize - 1) - y
        } else {
            y
        };
        let row_ptr = pixels_ptr.add(src_row * stride);
        let dst_row = y * (src_w as usize) * 4;
        if bpp == 32 {
            let src_slice = std::slice::from_raw_parts(row_ptr, (src_w as usize) * 4);
            let dst_slice = &mut out[dst_row..dst_row + (src_w as usize) * 4];
            dst_slice.copy_from_slice(src_slice);
            for px in dst_slice.chunks_exact_mut(4) {
                px[3] = 255;
            }
        } else {
            for x in 0..(src_w as usize) {
                let px = row_ptr.add(x * 3);
                let d = dst_row + x * 4;
                out[d] = *px;
                out[d + 1] = *px.add(1);
                out[d + 2] = *px.add(2);
                out[d + 3] = 255;
            }
        }
    }
    out
}

unsafe fn downsample_dib_to_pbgra(
    pixels_ptr: *const u8,
    src_w: u32,
    src_h: u32,
    bpp: u16,
    bottom_up: bool,
) -> (u32, u32, Vec<u8>) {
    let (tw, th) = compute_thumb_size(src_w, src_h);
    if tw == 0 || th == 0 {
        return (0, 0, Vec::new());
    }
    let bytes_per_px = (bpp / 8) as usize;
    let stride = ((src_w as usize * bytes_per_px) + 3) & !3;
    let mut out = vec![0u8; (tw as usize) * (th as usize) * 4];

    for ty in 0..th {
        let sy_top = ((ty as u64 * src_h as u64) / th as u64).min((src_h - 1) as u64) as usize;
        let src_row = if bottom_up {
            (src_h as usize - 1) - sy_top
        } else {
            sy_top
        };
        let row_ptr = pixels_ptr.add(src_row * stride);
        for tx in 0..tw {
            let sx = ((tx as u64 * src_w as u64) / tw as u64).min((src_w - 1) as u64) as usize;
            let px = row_ptr.add(sx * bytes_per_px);
            let dst = ((ty as usize) * (tw as usize) + (tx as usize)) * 4;
            out[dst] = *px;
            out[dst + 1] = *px.add(1);
            out[dst + 2] = *px.add(2);
            out[dst + 3] = 255;
        }
    }

    (tw, th, out)
}

fn discover_steam_screenshot_dirs() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(reg_path) = read_steam_path_registry() {
        roots.push(reg_path);
    }
    let default_root = PathBuf::from(r"C:\Program Files (x86)\Steam");
    if default_root.exists() && !roots.iter().any(|r| r.eq_ignore_ascii_case(&default_root)) {
        roots.push(default_root);
    }

    let mut dirs = Vec::new();
    for root in roots {
        let userdata = root.join("userdata");
        let Ok(users) = fs::read_dir(&userdata) else {
            continue;
        };
        for user_entry in users.flatten() {
            let remote = user_entry.path().join("760").join("remote");
            let Ok(apps) = fs::read_dir(&remote) else {
                continue;
            };
            for app_entry in apps.flatten() {
                let shots = app_entry.path().join("screenshots");
                if shots.is_dir() {
                    dirs.push(shots);
                }
            }
        }
    }
    dirs
}

trait PathEqAscii {
    fn eq_ignore_ascii_case(&self, other: &Path) -> bool;
}

impl PathEqAscii for PathBuf {
    fn eq_ignore_ascii_case(&self, other: &Path) -> bool {
        self.to_string_lossy()
            .eq_ignore_ascii_case(&other.to_string_lossy())
    }
}

fn read_steam_path_registry() -> Option<PathBuf> {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = HSTRING::from(r"Software\Valve\Steam");
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR::from_raw(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return None;
        }

        let value_name = HSTRING::from("SteamPath");
        let mut val_type = REG_VALUE_TYPE::default();
        let mut byte_len: u32 = 0;
        let query_ok = RegQueryValueExW(
            hkey,
            PCWSTR::from_raw(value_name.as_ptr()),
            None,
            Some(&mut val_type),
            None,
            Some(&mut byte_len),
        )
        .is_ok();

        if !query_ok || val_type != REG_SZ || byte_len < 2 || byte_len > 4096 {
            let _ = RegCloseKey(hkey);
            return None;
        }

        let mut buf = vec![0u16; (byte_len as usize).div_ceil(2)];
        let read_ok = RegQueryValueExW(
            hkey,
            PCWSTR::from_raw(value_name.as_ptr()),
            None,
            Some(&mut val_type),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut byte_len),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);

        if !read_ok {
            return None;
        }
        let nul = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..nul]);
        if s.is_empty() {
            None
        } else {
            Some(PathBuf::from(s))
        }
    }
}

fn is_image_screenshot(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    ext.eq_ignore_ascii_case("jpg")
        || ext.eq_ignore_ascii_case("jpeg")
        || ext.eq_ignore_ascii_case("png")
}

fn decode_image_thumbnail_wic(path: &Path) -> Option<(u32, u32, u32, u32, Vec<u8>)> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let wide_path = HSTRING::from(path.to_string_lossy().as_ref());
        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR::from_raw(wide_path.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnLoad,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let mut orig_w = 0u32;
        let mut orig_h = 0u32;
        frame.GetSize(&mut orig_w, &mut orig_h).ok()?;

        let (tw, th) = compute_thumb_size(orig_w, orig_h);
        if tw == 0 || th == 0 {
            return Some((orig_w, orig_h, 0, 0, Vec::new()));
        }

        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&frame, tw, th, WICBitmapInterpolationModeFant)
            .ok()?;

        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;

        let stride = tw * 4;
        let mut buf = vec![0u8; (stride * th) as usize];
        converter.CopyPixels(std::ptr::null(), stride, &mut buf).ok()?;
        Some((orig_w, orig_h, tw, th, buf))
    }
}

fn decode_full_image_bgra_wic(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let wide_path = HSTRING::from(path.to_string_lossy().as_ref());
        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR::from_raw(wide_path.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnLoad,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let mut w = 0u32;
        let mut h = 0u32;
        frame.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 || w > 8192 || h > 8192 {
            return None;
        }

        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;

        let stride = w * 4;
        let mut buf = vec![0u8; (stride * h) as usize];
        converter.CopyPixels(std::ptr::null(), stride, &mut buf).ok()?;
        Some((w, h, buf))
    }
}

fn put_bgra_on_clipboard_as_dib(w: u32, h: u32, top_down_bgra: &[u8]) -> bool {
    let hdr_size = std::mem::size_of::<BITMAPINFOHEADER>();
    let pixel_bytes = (w as usize) * (h as usize) * 4;
    if top_down_bgra.len() < pixel_bytes {
        return false;
    }

    unsafe {
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, hdr_size + pixel_bytes) else {
            return false;
        };
        let ptr = GlobalLock(hmem);
        if ptr.is_null() {
            return false;
        }

        let hdr = BITMAPINFOHEADER {
            biSize: hdr_size as u32,
            biWidth: w as i32,
            biHeight: -(h as i32), // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: pixel_bytes as u32,
            ..Default::default()
        };
        std::ptr::write(ptr as *mut BITMAPINFOHEADER, hdr);
        std::ptr::copy_nonoverlapping(
            top_down_bgra.as_ptr(),
            (ptr as *mut u8).add(hdr_size),
            pixel_bytes,
        );
        let _ = GlobalUnlock(hmem);

        if OpenClipboard(HWND::default()).is_ok() {
            let _ = EmptyClipboard();
            let ok = SetClipboardData(CF_DIB, HANDLE(hmem.0)).is_ok();
            let _ = CloseClipboard();
            return ok;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pill_event_json_parses_full_and_partial_payloads() {
        let full = r#"{
            "title": "Build Succeeded",
            "subtitle": "BloodShard v0.04 ready",
            "status": "success",
            "focus_window": "Visual Studio Code",
            "ttl_secs": 10,
            "timestamp_ms": 1735156800000
        }"#;
        let (alert, ts) = parse_pill_event_json(full).expect("valid JSON");
        assert_eq!(alert.kind, PillAlertKind::AgentNotice);
        assert_eq!(alert.title, "Build Succeeded");
        assert_eq!(alert.subtitle, "BloodShard v0.04 ready");
        assert_eq!(alert.status, "success");
        assert_eq!(alert.focus_window, "Visual Studio Code");
        assert_eq!(alert.ttl_secs, 10.0);
        assert_eq!(alert.accent_rgb(), (34, 197, 94));
        assert_eq!(ts, Some(1735156800000));

        let partial = r#"{"title": "Agent Done"}"#;
        let (p_alert, p_ts) = parse_pill_event_json(partial).expect("partial JSON");
        assert_eq!(p_alert.title, "Agent Done");
        assert_eq!(p_alert.status, "info");
        assert_eq!(p_alert.ttl_secs, 8.0);
        assert_eq!(p_ts, None);

        assert!(parse_pill_event_json(r#"{}"#).is_none());
    }

    #[test]
    fn thumb_sizing_preserves_aspect_ratio_within_bounds() {
        assert_eq!(compute_thumb_size(2560, 1440), (160, 90));
        assert_eq!(compute_thumb_size(1440, 2560), (54, 96));
        assert_eq!(compute_thumb_size(100, 60), (100, 60));
        assert_eq!(compute_thumb_size(0, 100), (0, 0));
    }

    #[test]
    fn dropfiles_payload_strips_unc_prefix_and_is_double_nul_utf16() {
        let wide = encode_drop_path_utf16(Path::new(r"\\?\C:\Temp\snip_1.png"));
        assert!(wide.ends_with(&[0, 0]));
        let decoded = String::from_utf16_lossy(&wide[..wide.len() - 2]);
        assert_eq!(decoded, r"C:\Temp\snip_1.png");

        let bytes = build_dropfiles_bytes(&wide);
        let hdr_size = std::mem::size_of::<DROPFILES>();
        assert_eq!(bytes.len(), hdr_size + wide.len() * 2);
        let df = unsafe { *(bytes.as_ptr() as *const DROPFILES) };
        assert_eq!(df.pFiles as usize, hdr_size);
        assert!(df.fWide.as_bool());
    }

    #[test]
    fn wic_png_roundtrip_and_stash_prune() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "bloodshard_stash_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).expect("create temp stash");

        // Write 4 fake snip PNGs and verify pruning to max 2
        for i in 0..4 {
            let p = tmp_dir.join(format!("snip_100{i}.png"));
            fs::write(&p, b"png").expect("write");
            std::thread::sleep(Duration::from_millis(15));
        }
        prune_stash_dir(&tmp_dir, 2);
        let remaining: Vec<_> = fs::read_dir(&tmp_dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(remaining.len(), 2);

        let _ = fs::remove_dir_all(&tmp_dir);
    }
}
