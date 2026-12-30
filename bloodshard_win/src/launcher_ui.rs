//! Native DirectComposition + Direct2D frosted-glass "Search Anything" overlay (v0.04).
//!
//! Features:
//! - Anchored directly above (or below) the Search glass shard on the bar (~12px gap, rcWork-safe)
//! - Butter-smooth 120fps GPU morph animation inside a SINGLE fixed DirectComposition HWND
//!   (ZERO `SetWindowPos` or swapchain resize during open/close morph!)
//! - Smooth fold-back close animation (`Esc` / click-outside) + `HTTRANSPARENT` click-through margins
//! - Smooth-inspired inset search bar pill, Start-Menu Pinned Grid with DirectWrite ellipsis trimming,
//!   `>top`/`>kill` Top-5 Process Offenders RAM bar graph, Live `#RRGGBB` Color Swatch card,
//!   Instant Calculator hero card, Quick Commands, Web Triggers, and Everything IPC (`WM_COPYDATA`).

use crate::clipboard_mgr::ClipEntry;
use crate::compositor::{BackdropRegion, GraphicsCore, WindowSurface};
use crate::core_abi::{
    BloodCore, BsColor, BsColorPreview, BsInlineCard, BsLauncherHit, BsLauncherState, BsPalette,
    BsRect, BS_CAT_ALL, BS_CAT_APP, BS_CAT_COMMAND, BS_CAT_GAME, BS_CAT_WINDOW,
    BS_MAX_LAUNCHER_RESULTS,
};
use crate::indexer::{
    kill_process, launch_item, launch_pinned_target, launch_web_trigger, match_quick_command,
    match_web_trigger, parse_everything_ipc_reply, parse_process_query, snapshot_top_processes,
    HostCommand, ItemCategory, ProcessOffender, QuickCommandMatch, SearchIndex,
    EVERYTHING_IPC_REPLY_ID,
};
use crate::monitors::MonitorInfo;
use crate::profiles::PinnedSearchItem;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap1, ID2D1DeviceContext, ID2D1RenderTarget, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_WEIGHT_BOLD, DWRITE_HIT_TEST_METRICS,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_TEXT_RANGE, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER,
};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
    COPYDATASTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL,
    VK_DOWN, VK_ESCAPE, VK_P, VK_RETURN, VK_SHIFT, VK_TAB, VK_UP, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, KillTimer, PostMessageW,
    RegisterClassW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    GWL_USERDATA, HTCLIENT, HTTRANSPARENT, HWND_TOPMOST, SWP_NOACTIVATE, SW_HIDE, SW_SHOWNORMAL,
    WM_ACTIVATE, WM_CHAR, WM_COPYDATA, WM_DPICHANGED, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCHITTEST, WM_TIMER, WNDCLASSW, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const LAUNCHER_CLASS: &str = "BloodShardLauncher";
const LAUNCHER_TITLE: &str = "BloodShard Search";
const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_CARET_ID: usize = 101;
const CF_UNICODETEXT: u32 = 13;

// Expanded glass card geometry (logical DIPs)
const CARD_W: f32 = 620.0;
const CARD_H: f32 = 492.0;
const CARD_RADIUS: f32 = 20.0;
const SHADOW_PAD: f32 = 24.0;
const ANCHOR_GAP: f32 = 10.0;

const INPUT_BAR_PAD_TOP: f32 = 14.0;
const INPUT_BAR_H: f32 = 44.0;
const INPUT_SECTION_H: f32 = INPUT_BAR_PAD_TOP + INPUT_BAR_H + 10.0; // 68 DIPs
const CHIPS_H: f32 = 38.0;
const CALC_H: f32 = 74.0;
const COLOR_H: f32 = 88.0;
const WEB_ROW_H: f32 = 50.0;
const RESULT_ROW_H: f32 = 48.0;
const FOOTER_H: f32 = 42.0;

const CATEGORY_CHIPS: &[(i32, &str)] = &[
    (BS_CAT_ALL, "All"),
    (BS_CAT_GAME as i32, "Games"),
    (BS_CAT_APP as i32, "Apps"),
    (BS_CAT_WINDOW as i32, "Windows"),
    (BS_CAT_COMMAND as i32, "Commands"),
];

/// Clipboard actions emitted from Search Anything's `>clip` mode back to `AppState`.
#[derive(Debug, Clone)]
pub enum ClipUiAction {
    Copy { id: u64, transform_mode: Option<u32> },
    TogglePin(u64),
    ToggleQueue(u64),
    FlushQueue,
    ClearUnpinned,
}

/// Returns `Some(filter)` when the Search query invokes Clipboard History mode (`>clip` or `clip `).
pub fn parse_clip_query(query: &str) -> Option<&str> {
    let t = query.trim_start();
    let lower = t.to_ascii_lowercase();
    if lower == ">clip" || lower == ">clipboard" {
        return Some("");
    }
    if lower.starts_with(">clip ") {
        return Some(t[6..].trim());
    }
    if lower.starts_with(">clipboard ") {
        return Some(t[11..].trim());
    }
    if lower == "clip" || lower == "clipboard" {
        return Some("");
    }
    if lower.starts_with("clip ") {
        return Some(t[5..].trim());
    }
    None
}

#[derive(Debug, Clone)]
enum InputAction {
    QueryChanged,
    CategoryCycle(i32),
    CategorySet(i32),
    MoveSelection(i32),
    SetSelection(u32),
    ActivateSelected,
    ActivateRank(usize),
    ActivatePin(usize),
    UnpinTile(usize),
    KillProcessIdx(usize),
    ApplyColorAccent,
    CopyColorHex,
    CopyInlineCard,
    ClipActivate(usize),
    ClipPin(usize),
    ClipQueue(usize),
    ClipTransform(usize),
    ClipFlushQueue,
    ClipClearUnpinned,
    ActivateQuickCommand,
    ActivateWebTrigger,
    CopyCalc,
    TogglePinSelected,
    OpenStudio,
    LockWorkstation,
    EverythingResults(Vec<PathBuf>),
    Dismiss,
    Repaint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HoverTarget {
    None,
    ClearBtn,
    Chip(usize),
    CalcCard,
    InlineCard,
    ColorApplyBtn,
    ColorCopyBtn,
    QuickCmdRow,
    WebRow,
    PinTile(usize),
    PinUnpin(usize),
    ProcessRow(usize),
    ProcessKillBtn(usize),
    ClipRow(usize),
    ClipPin(usize),
    ClipQueue(usize),
    ClipTransform(usize),
    ClipFlushQueue,
    ClipClearUnpinned,
    ResultRow(usize),
    FooterStudio,
    FooterLock,
}

struct HitLayout {
    clear_rect: BsRect,
    chip_rects: [BsRect; 5],
    calc_rect: Option<BsRect>,
    inline_card_rect: Option<BsRect>,
    color_apply_rect: Option<BsRect>,
    color_copy_rect: Option<BsRect>,
    quick_cmd_rect: Option<BsRect>,
    web_rect: Option<BsRect>,
    pin_rects: Vec<(usize, BsRect, BsRect)>,
    proc_rects: Vec<(usize, BsRect, BsRect)>,
    clip_rects: Vec<(usize, BsRect, BsRect, BsRect, BsRect)>,
    clip_flush_rect: Option<BsRect>,
    clip_clear_rect: Option<BsRect>,
    row_rects: Vec<(usize, BsRect)>,
    footer_studio_rect: BsRect,
    footer_lock_rect: BsRect,
}

impl Default for HitLayout {
    fn default() -> Self {
        Self {
            clear_rect: BsRect::default(),
            chip_rects: [BsRect::default(); 5],
            calc_rect: None,
            inline_card_rect: None,
            color_apply_rect: None,
            color_copy_rect: None,
            quick_cmd_rect: None,
            web_rect: None,
            pin_rects: Vec::new(),
            proc_rects: Vec::new(),
            clip_rects: Vec::new(),
            clip_flush_rect: None,
            clip_clear_rect: None,
            row_rects: Vec::new(),
            footer_studio_rect: BsRect::default(),
            footer_lock_rect: BsRect::default(),
        }
    }
}

struct LauncherWndState {
    host_hwnd: HWND,
    notify_msg: u32,
    dpi: f32,
    query: String,
    scroll_offset: usize,
    hover: HoverTarget,
    layout: HitLayout,
    actions: VecDeque<InputAction>,
    opened_at: Instant,
    caret_reset_at: Instant,
    copied_until: Option<Instant>,
    status_flash: Option<(String, Instant)>,
    tracking_mouse: bool,
    is_visible: bool,
    pinned_items: Vec<PinnedSearchItem>,
    top_processes: Vec<ProcessOffender>,
    top_proc_selected: usize,
    last_proc_filter: String,
    last_proc_refresh: Option<Instant>,
    live_card: Option<BsInlineCard>,
    active_inline_card: Option<BsInlineCard>,
    clip_entries: Vec<(ClipEntry, bool)>,
    clip_queue_len: usize,
    clip_selected: usize,
    pending_clip_action: Option<ClipUiAction>,
    uuid_nonce: u64,
    /// Fixed canvas-local target rect of the expanded Search glass card (set once on `open`).
    target_card_local_dip: BsRect,
    /// Last drawn morph card rect in canvas-local DIPs (used for `WM_NCHITTEST` click-through).
    drawn_card_local_dip: BsRect,
    /// True if bar sits at bottom (content slides subtly upward as morph expands).
    morph_upward: bool,
    has_origin: bool,
    user_name: String,
    backdrop_blur: bool,
}

impl LauncherWndState {
    fn push_action(&mut self, act: InputAction) {
        self.actions.push_back(act);
        if !self.host_hwnd.0.is_null() {
            unsafe {
                let _ = PostMessageW(self.host_hwnd, self.notify_msg, WPARAM(0), LPARAM(0));
            }
        }
    }

    fn hit_test_dip(&self, x: f32, y: f32) -> HoverTarget {
        if !self.query.is_empty() && rect_contains(self.layout.clear_rect, x, y) {
            return HoverTarget::ClearBtn;
        }
        for (i, r) in self.layout.chip_rects.iter().enumerate() {
            if rect_contains(*r, x, y) {
                return HoverTarget::Chip(i);
            }
        }
        if let Some(r) = self.layout.color_apply_rect {
            if rect_contains(r, x, y) {
                return HoverTarget::ColorApplyBtn;
            }
        }
        if let Some(r) = self.layout.color_copy_rect {
            if rect_contains(r, x, y) {
                return HoverTarget::ColorCopyBtn;
            }
        }
        if let Some(r) = self.layout.calc_rect {
            if rect_contains(r, x, y) {
                return HoverTarget::CalcCard;
            }
        }
        if let Some(r) = self.layout.inline_card_rect {
            if rect_contains(r, x, y) {
                return HoverTarget::InlineCard;
            }
        }
        if let Some(r) = self.layout.clip_flush_rect {
            if rect_contains(r, x, y) {
                return HoverTarget::ClipFlushQueue;
            }
        }
        if let Some(r) = self.layout.clip_clear_rect {
            if rect_contains(r, x, y) {
                return HoverTarget::ClipClearUnpinned;
            }
        }
        for &(idx, row_r, pin_r, q_r, tr_r) in &self.layout.clip_rects {
            if rect_contains(pin_r, x, y) {
                return HoverTarget::ClipPin(idx);
            }
            if rect_contains(q_r, x, y) {
                return HoverTarget::ClipQueue(idx);
            }
            if rect_contains(tr_r, x, y) {
                return HoverTarget::ClipTransform(idx);
            }
            if rect_contains(row_r, x, y) {
                return HoverTarget::ClipRow(idx);
            }
        }
        if let Some(r) = self.layout.quick_cmd_rect {
            if rect_contains(r, x, y) {
                return HoverTarget::QuickCmdRow;
            }
        }
        if let Some(r) = self.layout.web_rect {
            if rect_contains(r, x, y) {
                return HoverTarget::WebRow;
            }
        }
        for &(idx, tile_r, unpin_r) in &self.layout.pin_rects {
            if rect_contains(unpin_r, x, y) {
                return HoverTarget::PinUnpin(idx);
            }
            if rect_contains(tile_r, x, y) {
                return HoverTarget::PinTile(idx);
            }
        }
        for &(idx, row_r, kill_r) in &self.layout.proc_rects {
            if rect_contains(kill_r, x, y) {
                return HoverTarget::ProcessKillBtn(idx);
            }
            if rect_contains(row_r, x, y) {
                return HoverTarget::ProcessRow(idx);
            }
        }
        for &(rank_idx, r) in &self.layout.row_rects {
            if rect_contains(r, x, y) {
                return HoverTarget::ResultRow(rank_idx);
            }
        }
        if rect_contains(self.layout.footer_studio_rect, x, y) {
            return HoverTarget::FooterStudio;
        }
        if rect_contains(self.layout.footer_lock_rect, x, y) {
            return HoverTarget::FooterLock;
        }
        HoverTarget::None
    }
}

/// Floating frosted-glass "Search Anything" window anchored directly above/below the Search shard
/// and morphing smoothly inside a single fixed DirectComposition HWND (zero `SetWindowPos` jank!).
pub struct LauncherWindow {
    hwnd: HWND,
    surface: WindowSurface,
    state: Box<LauncherWndState>,
    open_target: bool,
    closed_at: Option<Instant>,
    cached_pin_keys: Vec<String>,
    cached_pin_icons: Vec<Option<ID2D1Bitmap1>>,
    cached_hit_ids: Vec<u64>,
    cached_hit_icons: Vec<Option<ID2D1Bitmap1>>,
}

impl LauncherWindow {
    pub fn new(
        gfx: &GraphicsCore,
        host_hwnd: HWND,
        notify_msg: u32,
    ) -> windows::core::Result<Self> {
        let hinstance = unsafe { GetModuleHandleW(None)? };
        let cls = HSTRING::from(LAUNCHER_CLASS);
        let title = HSTRING::from(LAUNCHER_TITLE);

        let wc = WNDCLASSW {
            lpfnWndProc: Some(launcher_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(cls.as_ptr()),
            ..Default::default()
        };
        unsafe {
            RegisterClassW(&wc);
        }

        let init_w = (CARD_W + SHADOW_PAD * 2.0) as i32;
        let init_h = (CARD_H + SHADOW_PAD * 2.0) as i32;
        let ex_style = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP;
        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                PCWSTR(cls.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                -2000,
                -2000,
                init_w,
                init_h,
                HWND::default(),
                None,
                hinstance,
                None,
            )?
        };

        let surface = gfx.create_surface(hwnd, init_w as u32, init_h as u32, 96.0)?;

        let mut state = Box::new(LauncherWndState {
            host_hwnd,
            notify_msg,
            dpi: 96.0,
            query: String::new(),
            scroll_offset: 0,
            hover: HoverTarget::None,
            layout: HitLayout::default(),
            actions: VecDeque::new(),
            opened_at: Instant::now(),
            caret_reset_at: Instant::now(),
            copied_until: None,
            status_flash: None,
            tracking_mouse: false,
            is_visible: false,
            pinned_items: Vec::new(),
            top_processes: Vec::new(),
            top_proc_selected: 0,
            last_proc_filter: String::new(),
            last_proc_refresh: None,
            live_card: None,
            active_inline_card: None,
            clip_entries: Vec::new(),
            clip_queue_len: 0,
            clip_selected: 0,
            pending_clip_action: None,
            uuid_nonce: 1,
            target_card_local_dip: BsRect {
                x: SHADOW_PAD,
                y: SHADOW_PAD,
                w: CARD_W,
                h: CARD_H,
                radius: CARD_RADIUS,
            },
            drawn_card_local_dip: BsRect::default(),
            morph_upward: true,
            has_origin: false,
            user_name: crate::config::default_user_greeting_name(),
            backdrop_blur: true,
        });

        unsafe {
            SetWindowLongPtrW(
                hwnd,
                GWL_USERDATA,
                (&mut *state as *mut LauncherWndState) as isize,
            );
        }

        Ok(Self {
            hwnd,
            surface,
            state,
            open_target: false,
            closed_at: None,
            cached_pin_keys: Vec::new(),
            cached_pin_icons: Vec::new(),
            cached_hit_ids: Vec::new(),
            cached_hit_icons: Vec::new(),
        })
    }

    pub fn hwnd(&self) -> Option<HWND> {
        (!self.hwnd.0.is_null()).then_some(self.hwnd)
    }

    /// True while the launcher is open OR still smoothly folding closed into the Search shard.
    pub fn is_open(&self) -> bool {
        self.open_target || self.state.is_visible
    }

    /// True only while the launcher is actively targeted open (false once closing begins).
    pub fn is_open_target(&self) -> bool {
        self.open_target
    }

    /// True if the launcher was dismissed within `window` (prevents click-on-Search-icon bounce).
    pub fn was_just_closed(&self, window: Duration) -> bool {
        self.closed_at
            .map(|t| t.elapsed() < window)
            .unwrap_or(false)
    }

    pub fn current_query(&self) -> &str {
        &self.state.query
    }

    /// True while the launcher's open or close morph spring is still in motion (keeps 120fps timer alive).
    pub fn is_animating(&self, core: &BloodCore) -> bool {
        if !self.state.is_visible && !self.open_target {
            return false;
        }
        let st = core.launcher_get_state();
        if st.open != 0 {
            st.open_progress < 0.996
        } else {
            st.open_progress > 0.015
        }
    }

    /// Updates the Start-Menu Pinned Grid items displayed when the search query is empty.
    pub fn set_pinned_items(&mut self, pins: &[PinnedSearchItem]) {
        self.state.pinned_items = pins.to_vec();
    }

    /// Syncs user display name and real-time backdrop blur toggle from `HostConfig`.
    pub fn set_appearance(&mut self, user_name: &str, backdrop_blur: bool) {
        if !user_name.trim().is_empty() {
            self.state.user_name = user_name.trim().to_string();
        }
        self.state.backdrop_blur = backdrop_blur;
    }

    /// Prepares the launcher anchored directly above (or below) `origin_rect_screen_dip` inside a
    /// single fixed-size DirectComposition canvas WITHOUT showing stale pixels first.
    /// Caller should render frame 0 (`sync_and_render`), then call `reveal()`!
    pub fn open(
        &mut self,
        mon: &MonitorInfo,
        origin_rect_screen_dip: Option<BsRect>,
        center_pop: bool,
        core: &BloodCore,
        index: &mut SearchIndex,
    ) {
        self.open_target = true;
        self.closed_at = None;
        self.state.is_visible = true;
        self.state.opened_at = Instant::now();
        self.state.caret_reset_at = Instant::now();
        self.state.scroll_offset = 0;
        self.state.hover = HoverTarget::None;
        self.state.copied_until = None;
        self.state.status_flash = None;
        self.state.query.clear();
        self.state.actions.clear();
        self.state.top_processes.clear();
        self.state.top_proc_selected = 0;
        self.state.last_proc_refresh = None;

        self.configure_fixed_morph_canvas(mon, origin_rect_screen_dip, center_pop, core);

        index.sync_to_core(core);
        core.launcher_set_category_filter(BS_CAT_ALL);
        core.launcher_set_query("");
        core.launcher_set_open(true);
    }

    /// Shows and focuses the launcher HWND AFTER frame 0 has been drawn to the swapchain so the
    /// user sees the glass card emerge smoothly out of the Search pill from the very first frame.
    pub fn reveal(&mut self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
            SetTimer(self.hwnd, TIMER_CARET_ID, 520, None);
        }
    }

    /// Initiates smooth close morph back into the Search icon (HWND stays visible until settled <= 0.015).
    pub fn close(&mut self, core: &BloodCore) {
        if self.open_target || self.state.is_visible {
            self.closed_at = Some(Instant::now());
        }
        self.open_target = false;
        core.launcher_set_open(false);
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_CARET_ID);
        }
    }

    /// Sets the live query programmatically (useful for CLI demos / verifier screenshots).
    pub fn set_query(&mut self, q: &str, core: &BloodCore) {
        self.state.query = q.to_string();
        self.state.scroll_offset = 0;
        self.state.caret_reset_at = Instant::now();
        self.state.top_proc_selected = 0;
        core.launcher_set_query(q);
        if let Some(filter) = parse_process_query(q) {
            self.state.top_processes = snapshot_top_processes(filter, 5);
            self.state.last_proc_filter = filter.to_string();
            self.state.last_proc_refresh = Some(Instant::now());
        }
    }

    /// Computes the anchored panel rect (directly above or below the Search shard, clamped safely
    /// within `mon.rc_work` horizontal bounds for side panels) and positions ONE fixed transparent
    /// DirectComposition HWND covering the union of origin + target + shadow margin.
    fn configure_fixed_morph_canvas(
        &mut self,
        mon: &MonitorInfo,
        origin_rect_screen_dip: Option<BsRect>,
        center_pop: bool,
        core: &BloodCore,
    ) {
        self.state.dpi = mon.dpi;
        let scale = mon.dpi_scale();

        let work_l = mon.rc_work.left as f32 / scale;
        let work_t = mon.rc_work.top as f32 / scale;
        let work_r = mon.rc_work.right as f32 / scale;
        let work_b = mon.rc_work.bottom as f32 / scale;
        let mon_t = mon.rc_monitor.top as f32 / scale;
        let mon_b = mon.rc_monitor.bottom as f32 / scale;
        let mon_mid_y = (mon_t + mon_b) * 0.5;

        let min_x = work_l + 12.0;
        let max_x = (work_r - CARD_W - 12.0).max(min_x);

        let (target_x, target_y, eff_origin, morph_upward) = if center_pop {
            // Center Pop mode: float cleanly in the upper-center of the active monitor!
            let tx = (work_l + (work_r - work_l - CARD_W) * 0.5).clamp(min_x, max_x);
            let ty = (work_t + ((work_b - work_t - CARD_H) * 0.34).max(18.0))
                .min((work_b - CARD_H - 18.0).max(work_t + 10.0));
            let center_orig = BsRect {
                x: tx,
                y: ty,
                w: CARD_W,
                h: CARD_H,
                radius: CARD_RADIUS,
            };
            (tx, ty, Some(center_orig), true)
        } else if let Some(orig) = origin_rect_screen_dip {
            let bar_is_top = (orig.y + orig.h * 0.5) < mon_mid_y;
            // Horizontally anchor cleanly to the Search shard's left edge, clamped inside rc_work
            let tx = orig.x.clamp(min_x, max_x);
            let ty = if !bar_is_top {
                // Bottom bar: sit cleanly 12 DIPs directly above the Search glass shard!
                (orig.y - ANCHOR_GAP - CARD_H).max(work_t + 10.0)
            } else {
                // Top bar: sit cleanly 12 DIPs directly below the Search glass shard!
                (orig.y + orig.h + ANCHOR_GAP).min((mon_b - CARD_H - 10.0).max(work_t + 10.0))
            };
            (tx, ty, Some(orig), !bar_is_top)
        } else {
            // Fallback when Search shard is hidden: anchor neatly above the bottom bar zone
            let tx = (work_l + (work_r - work_l - CARD_W) * 0.5).clamp(min_x, max_x);
            let ty = (work_b - 68.0 - CARD_H).max(work_t + 10.0);
            let synth_orig = BsRect {
                x: tx + CARD_W * 0.5 - 24.0,
                y: ty + CARD_H + ANCHOR_GAP,
                w: 48.0,
                h: 44.0,
                radius: 16.0,
            };
            (tx, ty, Some(synth_orig), true)
        };

        // Fixed bounding canvas covering both target panel & origin shard + shadow padding
        let (u_l, u_t, u_r, u_b) = if let Some(orig) = eff_origin {
            (
                target_x.min(orig.x),
                target_y.min(orig.y),
                (target_x + CARD_W).max(orig.x + orig.w),
                (target_y + CARD_H).max(orig.y + orig.h),
            )
        } else {
            (target_x, target_y, target_x + CARD_W, target_y + CARD_H)
        };

        let canvas_x = u_l - SHADOW_PAD;
        let canvas_y = u_t - SHADOW_PAD;
        let canvas_w = ((u_r - u_l) + SHADOW_PAD * 2.0).max(CARD_W + SHADOW_PAD * 2.0);
        let canvas_h = ((u_b - u_t) + SHADOW_PAD * 2.0).max(CARD_H + SHADOW_PAD * 2.0);

        self.state.target_card_local_dip = BsRect {
            x: target_x - canvas_x,
            y: target_y - canvas_y,
            w: CARD_W,
            h: CARD_H,
            radius: CARD_RADIUS,
        };
        self.state.drawn_card_local_dip = self.state.target_card_local_dip;
        self.state.morph_upward = morph_upward;

        if let Some(orig) = eff_origin {
            // Pass canvas-local origin rect so Blood's morph rect is directly in canvas-local DIPs!
            core.launcher_set_origin_rect(
                orig.x - canvas_x,
                orig.y - canvas_y,
                orig.w,
                orig.h,
            );
            self.state.has_origin = true;
        } else {
            self.state.has_origin = false;
        }

        let win_x_px = (canvas_x * scale).round() as i32;
        let win_y_px = (canvas_y * scale).round() as i32;
        let win_w_px = (canvas_w * scale).round().max(1.0) as i32;
        let win_h_px = (canvas_h * scale).round().max(1.0) as i32;

        // ONE SetWindowPos on open (hidden until frame 0 renders!) — NEVER called again mid-morph!
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                win_x_px,
                win_y_px,
                win_w_px,
                win_h_px,
                SWP_NOACTIVATE,
            );
        }
        let _ = self.surface.resize(win_w_px as u32, win_h_px as u32, mon.dpi);
    }

    /// Processes queued keyboard/mouse/IPC input against Blood core, launches selected items,
    /// and renders the GPU-morphed frosted-glass frame (zero `SetWindowPos` calls!).
    pub fn sync_and_render(
        &mut self,
        gfx: &GraphicsCore,
        core: &BloodCore,
        index: &mut SearchIndex,
    ) -> Option<HostCommand> {
        let mut host_cmd: Option<HostCommand> = None;

        while let Some(action) = self.state.actions.pop_front() {
            match action {
                InputAction::QueryChanged => {
                    self.state.scroll_offset = 0;
                    self.state.top_proc_selected = 0;
                    self.state.clip_selected = 0;
                    self.state.uuid_nonce = self.state.uuid_nonce.wrapping_add(1);
                    core.launcher_set_query(&self.state.query);
                    if index.update_file_query(&self.state.query, self.hwnd) {
                        index.sync_to_core(core);
                        core.launcher_set_query(&self.state.query);
                    }
                    if let Some(filter) = parse_process_query(&self.state.query) {
                        self.state.top_processes = snapshot_top_processes(filter, 5);
                        self.state.last_proc_filter = filter.to_string();
                        self.state.last_proc_refresh = Some(Instant::now());
                    }
                }
                InputAction::EverythingResults(paths) => {
                    index.apply_everything_paths(paths);
                    index.sync_to_core(core);
                    core.launcher_set_query(&self.state.query);
                }
                InputAction::CategoryCycle(dir) => {
                    let st = core.launcher_get_state();
                    let cur_idx = CATEGORY_CHIPS
                        .iter()
                        .position(|(cat, _)| *cat == st.category_filter)
                        .unwrap_or(0) as i32;
                    let len = CATEGORY_CHIPS.len() as i32;
                    let next_idx = ((cur_idx + dir) % len + len) % len;
                    let next_cat = CATEGORY_CHIPS[next_idx as usize].0;
                    self.state.scroll_offset = 0;
                    core.launcher_set_category_filter(next_cat);
                }
                InputAction::CategorySet(cat) => {
                    self.state.scroll_offset = 0;
                    core.launcher_set_category_filter(cat);
                }
                InputAction::MoveSelection(delta) => {
                    if parse_clip_query(&self.state.query).is_some()
                        && !self.state.clip_entries.is_empty()
                    {
                        let len = self.state.clip_entries.len() as i32;
                        let cur = self.state.clip_selected as i32;
                        self.state.clip_selected = (((cur + delta) % len + len) % len) as usize;
                    } else if parse_process_query(&self.state.query).is_some()
                        && !self.state.top_processes.is_empty()
                    {
                        let len = self.state.top_processes.len() as i32;
                        let cur = self.state.top_proc_selected as i32;
                        self.state.top_proc_selected = (((cur + delta) % len + len) % len) as usize;
                    } else {
                        core.launcher_move_selection(delta);
                    }
                }
                InputAction::SetSelection(idx) => {
                    core.launcher_set_selection(idx);
                }
                InputAction::KillProcessIdx(idx) => {
                    if let Some(proc) = self.state.top_processes.get(idx).cloned() {
                        if kill_process(proc.pid) {
                            self.state.status_flash = Some((
                                format!("Terminated {} (PID {})", proc.name, proc.pid),
                                Instant::now() + Duration::from_millis(1800),
                            ));
                            let filter = self.state.last_proc_filter.clone();
                            self.state.top_processes = snapshot_top_processes(&filter, 5);
                            self.state.top_proc_selected = self
                                .state
                                .top_proc_selected
                                .min(self.state.top_processes.len().saturating_sub(1));
                            self.state.last_proc_refresh = Some(Instant::now());
                        }
                    }
                }
                InputAction::ApplyColorAccent => {
                    if let Some(col) = core.launcher_get_color_preview() {
                        host_cmd = Some(HostCommand::ApplyAccent(col.r, col.g, col.b));
                        self.state.status_flash = Some((
                            format!("Applied #{:02X}{:02X}{:02X} Accent!", col.r, col.g, col.b),
                            Instant::now() + Duration::from_millis(1400),
                        ));
                    }
                }
                InputAction::CopyColorHex => {
                    if let Some(col) = core.launcher_get_color_preview() {
                        let hex = format!("#{:02X}{:02X}{:02X}", col.r, col.g, col.b);
                        copy_text_to_clipboard(self.hwnd, &hex);
                        self.state.copied_until = Some(Instant::now() + Duration::from_millis(1200));
                    }
                }
                InputAction::CopyInlineCard => {
                    if let Some(ref card) = self.state.active_inline_card {
                        if !card.copy_value.is_empty() {
                            copy_text_to_clipboard(self.hwnd, &card.copy_value);
                            self.state.copied_until =
                                Some(Instant::now() + Duration::from_millis(1200));
                            self.state.status_flash = Some((
                                format!("Copied {} result", card.badge),
                                Instant::now() + Duration::from_millis(1300),
                            ));
                        }
                    }
                }
                InputAction::ClipActivate(idx) => {
                    if let Some((entry, _)) = self.state.clip_entries.get(idx) {
                        self.state.pending_clip_action = Some(ClipUiAction::Copy {
                            id: entry.id,
                            transform_mode: None,
                        });
                        self.state.copied_until =
                            Some(Instant::now() + Duration::from_millis(1100));
                        self.close(core);
                    }
                }
                InputAction::ClipPin(idx) => {
                    if let Some((entry, _)) = self.state.clip_entries.get(idx) {
                        self.state.pending_clip_action = Some(ClipUiAction::TogglePin(entry.id));
                    }
                }
                InputAction::ClipQueue(idx) => {
                    if let Some((entry, _)) = self.state.clip_entries.get(idx) {
                        self.state.pending_clip_action = Some(ClipUiAction::ToggleQueue(entry.id));
                    }
                }
                InputAction::ClipTransform(idx) => {
                    if let Some((entry, _)) = self.state.clip_entries.get(idx) {
                        let mode = if entry.kind == crate::clipboard_mgr::ClipKind::Code {
                            4u32 // JSON Pretty
                        } else {
                            0u32 // UPPERCASE
                        };
                        self.state.pending_clip_action = Some(ClipUiAction::Copy {
                            id: entry.id,
                            transform_mode: Some(mode),
                        });
                        self.state.status_flash = Some((
                            if mode == 4 {
                                "Copied Pretty JSON".to_string()
                            } else {
                                "Copied UPPERCASE".to_string()
                            },
                            Instant::now() + Duration::from_millis(1200),
                        ));
                    }
                }
                InputAction::ClipFlushQueue => {
                    self.state.pending_clip_action = Some(ClipUiAction::FlushQueue);
                    self.state.status_flash = Some((
                        "Paste Queue copied to clipboard!".to_string(),
                        Instant::now() + Duration::from_millis(1400),
                    ));
                    self.close(core);
                }
                InputAction::ClipClearUnpinned => {
                    self.state.pending_clip_action = Some(ClipUiAction::ClearUnpinned);
                }
                InputAction::ActivateQuickCommand => {
                    if let Some(qc) = match_quick_command(&self.state.query) {
                        host_cmd = Some(qc.command);
                        self.close(core);
                    }
                }
                InputAction::ActivateWebTrigger => {
                    if let Some(web) = match_web_trigger(&self.state.query) {
                        launch_web_trigger(&web);
                        self.close(core);
                    }
                }
                InputAction::CopyCalc => {
                    if let Some(calc_text) = core.launcher_get_calc_preview() {
                        copy_text_to_clipboard(self.hwnd, &calc_text);
                        self.state.copied_until = Some(Instant::now() + Duration::from_millis(1200));
                    }
                }
                InputAction::ActivatePin(idx) => {
                    if let Some(pin) = self.state.pinned_items.get(idx).cloned() {
                        host_cmd = launch_pinned_target(&pin.target);
                        self.close(core);
                    }
                }
                InputAction::UnpinTile(idx) => {
                    if let Some(pin) = self.state.pinned_items.get(idx).cloned() {
                        self.state.pinned_items.remove(idx);
                        host_cmd = Some(HostCommand::UnpinSearchItem(pin.id));
                    }
                }
                InputAction::ActivateSelected => {
                    if parse_clip_query(&self.state.query).is_some() {
                        if let Some((entry, _)) =
                            self.state.clip_entries.get(self.state.clip_selected)
                        {
                            self.state.pending_clip_action = Some(ClipUiAction::Copy {
                                id: entry.id,
                                transform_mode: None,
                            });
                            self.close(core);
                        }
                    } else if parse_process_query(&self.state.query).is_some() {
                        if let Some(proc) = self
                            .state
                            .top_processes
                            .get(self.state.top_proc_selected)
                            .cloned()
                        {
                            if kill_process(proc.pid) {
                                self.state.status_flash = Some((
                                    format!("Terminated {} (PID {})", proc.name, proc.pid),
                                    Instant::now() + Duration::from_millis(1800),
                                ));
                                let filter = self.state.last_proc_filter.clone();
                                self.state.top_processes = snapshot_top_processes(&filter, 5);
                                self.state.last_proc_refresh = Some(Instant::now());
                            }
                        }
                    } else if let Some(ref card) = self.state.active_inline_card {
                        if !card.copy_value.is_empty() {
                            copy_text_to_clipboard(self.hwnd, &card.copy_value);
                            self.state.copied_until =
                                Some(Instant::now() + Duration::from_millis(1200));
                            self.state.status_flash = Some((
                                format!("Copied {} result", card.badge),
                                Instant::now() + Duration::from_millis(1300),
                            ));
                        }
                    } else if let Some(qc) = match_quick_command(&self.state.query) {
                        host_cmd = Some(qc.command);
                        self.close(core);
                    } else if let Some(web) = match_web_trigger(&self.state.query) {
                        launch_web_trigger(&web);
                        self.close(core);
                    } else {
                        let color = core.launcher_get_color_preview();
                        let st = core.launcher_get_state();
                        if let Some(col) = color.filter(|_| st.result_count == 0) {
                            host_cmd = Some(HostCommand::ApplyAccent(col.r, col.g, col.b));
                            self.state.status_flash = Some((
                                format!("Applied #{:02X}{:02X}{:02X} Accent!", col.r, col.g, col.b),
                                Instant::now() + Duration::from_millis(1400),
                            ));
                        } else if st.result_count > 0 {
                            if let Some(hit) = core.launcher_get_result(st.selected_index) {
                                if let Some(item) = index.get_by_id(hit.item_id) {
                                    core.launcher_record_launch(item.id);
                                    host_cmd = launch_item(item, &self.state.query);
                                    self.close(core);
                                }
                            }
                        } else if st.has_calc_result != 0 {
                            if let Some(calc_text) = core.launcher_get_calc_preview() {
                                copy_text_to_clipboard(self.hwnd, &calc_text);
                                self.state.copied_until =
                                    Some(Instant::now() + Duration::from_millis(1200));
                            }
                        }
                    }
                }
                InputAction::ActivateRank(rank_idx) => {
                    if let Some(hit) = core.launcher_get_result(rank_idx as u32) {
                        if let Some(item) = index.get_by_id(hit.item_id) {
                            core.launcher_record_launch(item.id);
                            host_cmd = launch_item(item, &self.state.query);
                            self.close(core);
                        }
                    }
                }
                InputAction::TogglePinSelected => {
                    let st = core.launcher_get_state();
                    if st.result_count > 0 {
                        if let Some(hit) = core.launcher_get_result(st.selected_index) {
                            let target_info = index.get_by_id(hit.item_id).map(|item| {
                                (
                                    item.title.clone(),
                                    item.target.to_pin_target(),
                                    item.category as u32,
                                    item.subtitle.clone(),
                                )
                            });
                            if let Some(now_pinned) = index.toggle_pin(hit.item_id) {
                                index.sync_to_core(core);
                                core.launcher_set_query(&self.state.query);
                                if let Some((title, target, category, subtitle)) = target_info {
                                    if now_pinned {
                                        host_cmd = Some(HostCommand::PinSearchItem {
                                            title,
                                            target,
                                            category,
                                            subtitle,
                                        });
                                    } else {
                                        host_cmd = Some(HostCommand::UnpinSearchItem(target));
                                    }
                                }
                            }
                        }
                    }
                }
                InputAction::OpenStudio => {
                    host_cmd = Some(HostCommand::OpenStudio);
                    self.close(core);
                }
                InputAction::LockWorkstation => {
                    host_cmd = Some(HostCommand::LockWorkstation);
                    self.close(core);
                }
                InputAction::Dismiss => {
                    self.close(core);
                }
                InputAction::Repaint => {}
            }
        }

        let st = core.launcher_get_state();
        if st.open == 0 && st.open_progress <= 0.015 {
            if self.state.is_visible {
                self.state.is_visible = false;
                self.state.drawn_card_local_dip = BsRect::default();
                self.surface.set_backdrop_regions(&[]);
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                    let _ = KillTimer(self.hwnd, TIMER_CARET_ID);
                }
            }
            return host_cmd;
        }

        if !self.state.is_visible {
            return host_cmd;
        }

        if let Some(filter) = parse_process_query(&self.state.query) {
            let stale = self
                .state
                .last_proc_refresh
                .map(|t| t.elapsed() >= Duration::from_millis(900))
                .unwrap_or(true);
            if stale || filter != self.state.last_proc_filter {
                self.state.top_processes = snapshot_top_processes(filter, 5);
                self.state.last_proc_filter = filter.to_string();
                self.state.last_proc_refresh = Some(Instant::now());
            }
        }

        let palette = core.get_palette();
        let calc_preview = if st.has_calc_result != 0 {
            core.launcher_get_calc_preview().unwrap_or_default()
        } else {
            String::new()
        };
        let color_preview = core.launcher_get_color_preview().unwrap_or_default();

        // Pure-Blood Instant Answers + DevTools + Async Live Tools card evaluation
        let inline_card = evaluate_inline_card(
            core,
            &self.state.query,
            self.state.uuid_nonce,
            self.state.live_card.as_ref(),
        );
        self.state.active_inline_card = inline_card.clone();

        let mut hits = Vec::with_capacity(st.result_count as usize);
        for i in 0..st.result_count.min(BS_MAX_LAUNCHER_RESULTS) {
            if let Some(h) = core.launcher_get_result(i) {
                hits.push(h);
            }
        }

        let show_pins = self.state.query.is_empty()
            && st.category_filter == BS_CAT_ALL
            && !self.state.pinned_items.is_empty();
        let pin_rows = if show_pins {
            self.state.pinned_items.len().min(8).div_ceil(4)
        } else {
            0
        };
        let max_visible_rows = compute_visible_row_slots(
            !calc_preview.is_empty(),
            color_preview.valid != 0,
            match_quick_command(&self.state.query).is_some(),
            match_web_trigger(&self.state.query).is_some(),
            pin_rows,
        );
        let sel = st.selected_index as usize;
        if sel < self.state.scroll_offset {
            self.state.scroll_offset = sel;
        } else if max_visible_rows > 0 && sel >= self.state.scroll_offset + max_visible_rows {
            self.state.scroll_offset = sel + 1 - max_visible_rows;
        }

        // Pure GPU morph rect in canvas-local DIPs (ZERO SetWindowPos!)
        let target = self.state.target_card_local_dip;
        let (morph_rect, morph_radius, morph_alpha) = if self.state.has_origin {
            core.launcher_get_morph_rect(target.x, target.y, target.w, target.h)
        } else {
            let p = st.open_progress.clamp(0.0, 1.0);
            let slide = (1.0 - p) * if self.state.morph_upward { 14.0 } else { -14.0 };
            (
                BsRect {
                    x: target.x,
                    y: target.y + slide,
                    w: target.w,
                    h: target.h,
                    radius: CARD_RADIUS,
                },
                CARD_RADIUS,
                p,
            )
        };

        let local_card = BsRect {
            x: morph_rect.x,
            y: morph_rect.y,
            w: morph_rect.w.max(24.0),
            h: morph_rect.h.max(24.0),
            radius: morph_radius.clamp(8.0, 28.0),
        };
        self.state.drawn_card_local_dip = local_card;

        let _ = self.render_frame(
            gfx,
            &palette,
            &st,
            local_card,
            morph_alpha.clamp(0.0, 1.0),
            &calc_preview,
            color_preview,
            inline_card.as_ref(),
            &hits,
            index,
        );

        host_cmd
    }

    /// Feeds live tool cards (FX/Weather/Dictionary/Translator/Speedtest) and Clipboard History snapshot.
    pub fn set_v1_tools_state(
        &mut self,
        live_card: Option<BsInlineCard>,
        clip_entries: Vec<(ClipEntry, bool)>,
        clip_queue_len: usize,
    ) {
        self.state.live_card = live_card;
        self.state.clip_entries = clip_entries;
        self.state.clip_queue_len = clip_queue_len;
        if self.state.clip_selected >= self.state.clip_entries.len() {
            self.state.clip_selected = self.state.clip_entries.len().saturating_sub(1);
        }
    }

    pub fn drain_clip_action(&mut self) -> Option<ClipUiAction> {
        self.state.pending_clip_action.take()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_frame(
        &mut self,
        gfx: &GraphicsCore,
        palette: &BsPalette,
        st: &BsLauncherState,
        card: BsRect,
        alpha: f32,
        calc_preview: &str,
        color_preview: BsColorPreview,
        inline_card: Option<&BsInlineCard>,
        hits: &[BsLauncherHit],
        index: &SearchIndex,
    ) -> windows::core::Result<()> {
        let clip_mode = parse_clip_query(&self.state.query);
        let proc_mode = parse_process_query(&self.state.query);
        let quick_cmd = match_quick_command(&self.state.query);
        let web_match = match_web_trigger(&self.state.query);
        let mut layout = HitLayout::default();

        // Smooth inner content fade-in + gentle slide while morphing
        let p = st.open_progress.clamp(0.0, 1.0);
        let content_alpha = (alpha * ((p - 0.16) / 0.84).clamp(0.0, 1.0)).clamp(0.0, 1.0);
        let slide_y = (1.0 - p) * if self.state.morph_upward { 8.0 } else { -8.0 };

        // Lay out inner contents cleanly at the card's logical anchor width so text never reflows mid-morph
        let inner = BsRect {
            x: card.x,
            y: card.y + slide_y,
            w: CARD_W,
            h: CARD_H,
            radius: card.radius,
        };

        let live_blur = self.state.backdrop_blur && self.surface.has_live_blur();
        if live_blur && alpha > 0.01 && card.w > 10.0 && card.h > 10.0 {
            self.surface.set_backdrop_regions(&[BackdropRegion {
                x: card.x,
                y: card.y,
                w: card.w,
                h: card.h,
                radius: card.radius,
                opacity: alpha,
            }]);
        } else {
            self.surface.set_backdrop_regions(&[]);
        }

        // Reuse resolved icon bitmaps across 180Hz morph frames (zero HashMap/String churn!)
        let pin_count = self.state.pinned_items.len().min(8);
        let pins_unchanged = self.cached_pin_keys.len() == pin_count
            && self
                .cached_pin_keys
                .iter()
                .zip(self.state.pinned_items.iter().take(pin_count))
                .all(|(k, p)| k == &p.target);
        if !pins_unchanged {
            self.cached_pin_keys.clear();
            self.cached_pin_icons.clear();
            for i in 0..pin_count {
                let target = self.state.pinned_items[i].target.clone();
                self.cached_pin_icons
                    .push(self.surface.get_or_load_path_icon(&target));
                self.cached_pin_keys.push(target);
            }
        }
        let hits_unchanged = self.cached_hit_ids.len() == hits.len()
            && self
                .cached_hit_ids
                .iter()
                .zip(hits.iter())
                .all(|(&id, h)| id == h.item_id);
        if !hits_unchanged {
            self.cached_hit_ids.clear();
            self.cached_hit_icons.clear();
            for hit in hits {
                let bmp = index
                    .get_by_id(hit.item_id)
                    .map(|it| it.icon_probe_target())
                    .filter(|p| !p.is_empty())
                    .and_then(|p| self.surface.get_or_load_path_icon(&p));
                self.cached_hit_ids.push(hit.item_id);
                self.cached_hit_icons.push(bmp);
            }
        }
        let pin_icons = &self.cached_pin_icons;
        let hit_icons = &self.cached_hit_icons;

        unsafe {
            let ctx = &self.surface.d2d_ctx;
            ctx.BeginDraw();
            ctx.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            if alpha > 0.01 {
                // 1. GPU-animated frosted glass container morphing smoothly out of the Search shard
                draw_launcher_glass_shell(ctx, palette, card, alpha, live_blur)?;

                if content_alpha > 0.02 && card.w > 120.0 && card.h > 70.0 {
                    // Zero-allocation axis-aligned clip inset inside card corners (eliminates
                    // offscreen GPU PushLayer render-target allocation & blit on every 180Hz frame!)
                    let clip_r = D2D_RECT_F {
                        left: card.x + 2.0,
                        top: card.y + 2.0,
                        right: (card.x + card.w - 2.0).max(card.x + 2.0),
                        bottom: (card.y + card.h - 2.0).max(card.y + 2.0),
                    };
                    ctx.PushAxisAlignedClip(&clip_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

                    let text_pri = ctx
                        .CreateSolidColorBrush(&to_d2d(palette.text_primary, content_alpha), None)?;
                    let text_sec = ctx.CreateSolidColorBrush(
                        &to_d2d(palette.text_secondary, content_alpha),
                        None,
                    )?;
                    let accent_br =
                        ctx.CreateSolidColorBrush(&to_d2d(palette.accent, content_alpha), None)?;

                    // 2. Smooth-style Inset Translucent Search Pill at Top of Card
                    let bar_r = BsRect {
                        x: inner.x + 18.0,
                        y: inner.y + INPUT_BAR_PAD_TOP,
                        w: inner.w - 36.0,
                        h: INPUT_BAR_H,
                        radius: 12.0,
                    };
                    let bar_bg = ctx.CreateSolidColorBrush(
                        &to_d2d(palette.text_primary, content_alpha * 0.075),
                        None,
                    )?;
                    ctx.FillRoundedRectangle(&to_rounded(bar_r), &bar_bg);
                    let bar_rim = ctx.CreateSolidColorBrush(
                        &to_d2d(palette.glass_border, content_alpha * 0.48),
                        None,
                    )?;
                    ctx.DrawRoundedRectangle(&to_rounded(bar_r), &bar_rim, 0.9, None);

                    draw_search_glyph(
                        ctx,
                        bar_r.x + 19.0,
                        bar_r.y + bar_r.h * 0.5,
                        &accent_br,
                    )?;

                    let text_left = bar_r.x + 40.0;
                    let text_right = bar_r.x + bar_r.w - 50.0;
                    let input_rect = D2D_RECT_F {
                        left: text_left,
                        top: bar_r.y + 2.0,
                        right: text_right,
                        bottom: bar_r.y + bar_r.h - 2.0,
                    };

                    if self.state.query.is_empty() {
                        let placeholder_br = ctx.CreateSolidColorBrush(
                            &to_d2d(palette.text_secondary, content_alpha * 0.72),
                            None,
                        )?;
                        draw_text_ellipsis(
                            ctx,
                            &gfx.dwrite,
                            &gfx.fonts.search_input,
                            "Search apps, games, files, #hex, >top, math, or commands...",
                            input_rect,
                            &placeholder_br,
                        );
                    } else {
                        draw_text(
                            ctx,
                            &gfx.fonts.search_input,
                            &self.state.query,
                            input_rect,
                            &text_pri,
                        );
                    }

                    // Blinking Blood-crimson caret measured via DirectWrite
                    let caret_ms = self.state.caret_reset_at.elapsed().as_millis();
                    if (caret_ms / 520) % 2 == 0 {
                        let caret_x = measure_caret_x(
                            &gfx.dwrite,
                            &gfx.fonts.search_input,
                            &self.state.query,
                            text_right - text_left,
                            bar_r.h - 4.0,
                        );
                        let cx = (text_left + caret_x + 1.0).min(text_right);
                        let caret_rect = BsRect {
                            x: cx,
                            y: bar_r.y + 10.0,
                            w: 2.2,
                            h: bar_r.h - 20.0,
                            radius: 1.1,
                        };
                        ctx.FillRoundedRectangle(&to_rounded(caret_rect), &accent_br);
                    }

                    // Clear (`×`) or `ESC` hint pill inside search bar
                    let clear_r = BsRect {
                        x: bar_r.x + bar_r.w - 44.0,
                        y: bar_r.y + (bar_r.h - 24.0) * 0.5,
                        w: 36.0,
                        h: 24.0,
                        radius: 7.0,
                    };
                    layout.clear_rect = clear_r;
                    if !self.state.query.is_empty() {
                        let hovered = self.state.hover == HoverTarget::ClearBtn;
                        let bg = ctx.CreateSolidColorBrush(
                            &to_d2d(
                                palette.text_primary,
                                content_alpha * if hovered { 0.22 } else { 0.11 },
                            ),
                            None,
                        )?;
                        ctx.FillRoundedRectangle(&to_rounded(clear_r), &bg);
                        draw_text(ctx, &gfx.fonts.button_lbl, "×", to_rect(clear_r), &text_pri);
                    } else {
                        let pill_bg = ctx.CreateSolidColorBrush(
                            &to_d2d(palette.text_primary, content_alpha * 0.08),
                            None,
                        )?;
                        ctx.FillRoundedRectangle(&to_rounded(clear_r), &pill_bg);
                        draw_text(
                            ctx,
                            &gfx.fonts.badge_small,
                            "ESC",
                            to_rect(clear_r),
                            &text_sec,
                        );
                    }

                    // 3. Interactive Category Filter Chips Row
                    let chips_y = inner.y + INPUT_SECTION_H + 2.0;
                    let mut chip_x = inner.x + 18.0;
                    for (i, &(cat_id, label)) in CATEGORY_CHIPS.iter().enumerate() {
                        let chip_w = (label.len() as f32 * 7.6 + 24.0).max(50.0);
                        let chip_r = BsRect {
                            x: chip_x,
                            y: chips_y,
                            w: chip_w,
                            h: 25.0,
                            radius: 12.5,
                        };
                        layout.chip_rects[i] = chip_r;

                        let active = st.category_filter == cat_id && proc_mode.is_none();
                        let hovered = self.state.hover == HoverTarget::Chip(i);

                        let bg_col = if active {
                            BsColor {
                                r: palette.accent.r,
                                g: palette.accent.g,
                                b: palette.accent.b,
                                a: 0.88,
                            }
                        } else if hovered {
                            BsColor {
                                r: palette.text_primary.r,
                                g: palette.text_primary.g,
                                b: palette.text_primary.b,
                                a: 0.18,
                            }
                        } else {
                            BsColor {
                                r: palette.text_primary.r,
                                g: palette.text_primary.g,
                                b: palette.text_primary.b,
                                a: 0.08,
                            }
                        };
                        let bg_br =
                            ctx.CreateSolidColorBrush(&to_d2d(bg_col, content_alpha), None)?;
                        ctx.FillRoundedRectangle(&to_rounded(chip_r), &bg_br);

                        if !active {
                            let rim = ctx.CreateSolidColorBrush(
                                &to_d2d(palette.glass_border, content_alpha * 0.65),
                                None,
                            )?;
                            ctx.DrawRoundedRectangle(&to_rounded(chip_r), &rim, 0.8, None);
                        }

                        let lbl_br = if active {
                            ctx.CreateSolidColorBrush(
                                &D2D1_COLOR_F {
                                    r: 1.0,
                                    g: 1.0,
                                    b: 1.0,
                                    a: content_alpha,
                                },
                                None,
                            )?
                        } else {
                            text_sec.clone()
                        };
                        draw_text(ctx, &gfx.fonts.button_lbl, label, to_rect(chip_r), &lbl_br);
                        chip_x += chip_w + 8.0;
                    }

                    let flash_msg = self
                        .state
                        .status_flash
                        .as_ref()
                        .and_then(|(m, until)| (Instant::now() < *until).then_some(m.as_str()));
                    let count_label = if let Some(msg) = flash_msg {
                        msg.to_string()
                    } else if proc_mode.is_some() {
                        format!("{} offenders", self.state.top_processes.len())
                    } else if self.state.query.is_empty() {
                        format!("{} indexed", st.total_items)
                    } else {
                        format!(
                            "{} match{}",
                            hits.len(),
                            if hits.len() == 1 { "" } else { "es" }
                        )
                    };
                    let count_r = D2D_RECT_F {
                        left: chip_x + 4.0,
                        top: chips_y,
                        right: inner.x + inner.w - 18.0,
                        bottom: chips_y + 25.0,
                    };
                    let count_br = if flash_msg.is_some() {
                        &accent_br
                    } else {
                        &text_sec
                    };
                    draw_text(ctx, &gfx.fonts.metric_val, &count_label, count_r, count_br);

                    // 4. Content Stack
                    let mut cur_y = inner.y + INPUT_SECTION_H + CHIPS_H;
                    let content_x = inner.x + 18.0;
                    let content_w = inner.w - 36.0;
                    let content_bottom = inner.y + inner.h - FOOTER_H - 8.0;

                    if let Some(filter) = clip_mode {
                        draw_clipboard_panel(
                            ctx,
                            gfx,
                            palette,
                            content_x,
                            cur_y,
                            content_w,
                            content_bottom - cur_y,
                            filter,
                            &self.state.clip_entries,
                            self.state.clip_queue_len,
                            self.state.clip_selected,
                            self.state.hover,
                            content_alpha,
                            &mut layout.clip_rects,
                            &mut layout.clip_flush_rect,
                            &mut layout.clip_clear_rect,
                        )?;
                    } else if let Some(filter) = proc_mode {
                        draw_process_offenders_panel(
                            ctx,
                            gfx,
                            palette,
                            content_x,
                            cur_y,
                            content_w,
                            content_bottom - cur_y,
                            filter,
                            &self.state.top_processes,
                            self.state.top_proc_selected,
                            self.state.hover,
                            content_alpha,
                            &mut layout.proc_rects,
                        )?;
                    } else {
                        if color_preview.valid != 0 {
                            let col_r = BsRect {
                                x: content_x,
                                y: cur_y,
                                w: content_w,
                                h: COLOR_H,
                                radius: 14.0,
                            };
                            let just_copied = self
                                .state
                                .copied_until
                                .map(|t| Instant::now() < t)
                                .unwrap_or(false);
                            let (apply_r, copy_r) = draw_color_swatch_card(
                                ctx,
                                gfx,
                                palette,
                                col_r,
                                color_preview,
                                self.state.hover,
                                just_copied,
                                content_alpha,
                            )?;
                            layout.color_apply_rect = Some(apply_r);
                            layout.color_copy_rect = Some(copy_r);
                            cur_y += COLOR_H + 8.0;
                        }

                        if let Some(ic) = inline_card {
                            let ic_r = BsRect {
                                x: content_x,
                                y: cur_y,
                                w: content_w,
                                h: CALC_H,
                                radius: 14.0,
                            };
                            layout.inline_card_rect = Some(ic_r);
                            let hovered = self.state.hover == HoverTarget::InlineCard;
                            let just_copied = self
                                .state
                                .copied_until
                                .map(|t| Instant::now() < t)
                                .unwrap_or(false);
                            draw_inline_card(
                                ctx,
                                gfx,
                                palette,
                                ic_r,
                                ic,
                                hovered,
                                just_copied,
                                content_alpha,
                            )?;
                            cur_y += CALC_H + 8.0;
                        }

                        if !calc_preview.is_empty() && inline_card.is_none() {
                            let calc_r = BsRect {
                                x: content_x,
                                y: cur_y,
                                w: content_w,
                                h: CALC_H,
                                radius: 14.0,
                            };
                            layout.calc_rect = Some(calc_r);
                            let hovered = self.state.hover == HoverTarget::CalcCard;
                            let just_copied = self
                                .state
                                .copied_until
                                .map(|t| Instant::now() < t)
                                .unwrap_or(false);

                            draw_calc_hero_card(
                                ctx,
                                gfx,
                                palette,
                                calc_r,
                                &self.state.query,
                                calc_preview,
                                hovered,
                                just_copied,
                                content_alpha,
                            )?;
                            cur_y += CALC_H + 8.0;
                        }

                        if let Some(ref qc) = quick_cmd {
                            let qc_r = BsRect {
                                x: content_x,
                                y: cur_y,
                                w: content_w,
                                h: WEB_ROW_H,
                                radius: 12.0,
                            };
                            layout.quick_cmd_rect = Some(qc_r);
                            let hovered = self.state.hover == HoverTarget::QuickCmdRow;
                            draw_quick_cmd_row(ctx, gfx, palette, qc_r, qc, hovered, content_alpha)?;
                            cur_y += WEB_ROW_H + 6.0;
                        }

                        if let Some(ref web) = web_match {
                            let web_r = BsRect {
                                x: content_x,
                                y: cur_y,
                                w: content_w,
                                h: WEB_ROW_H,
                                radius: 12.0,
                            };
                            layout.web_rect = Some(web_r);
                            let hovered = self.state.hover == HoverTarget::WebRow;
                            draw_web_trigger_row(
                                ctx,
                                gfx,
                                palette,
                                web_r,
                                web.provider,
                                &web.query,
                                hovered,
                                content_alpha,
                            )?;
                            cur_y += WEB_ROW_H + 6.0;
                        }

                        let show_pins = self.state.query.is_empty()
                            && st.category_filter == BS_CAT_ALL
                            && !self.state.pinned_items.is_empty();
                        if show_pins {
                            cur_y = draw_pinned_grid(
                                ctx,
                                gfx,
                                palette,
                                content_x,
                                cur_y,
                                content_w,
                                &self.state.pinned_items,
                                &pin_icons,
                                self.state.hover,
                                content_alpha,
                                &mut layout.pin_rects,
                            )?;
                            cur_y += 6.0;
                        }

                        if hits.is_empty()
                            && calc_preview.is_empty()
                            && inline_card.is_none()
                            && color_preview.valid == 0
                            && quick_cmd.is_none()
                            && web_match.is_none()
                            && !show_pins
                        {
                            let empty_r = D2D_RECT_F {
                                left: content_x,
                                top: cur_y + 32.0,
                                right: content_x + content_w,
                                bottom: cur_y + 88.0,
                            };
                            draw_text(
                                ctx,
                                &gfx.fonts.panel_body,
                                "No matches — try '>top', '#E11D48', '144 fps to ms', 'vol 70', or 'yt <query>'",
                                empty_r,
                                &text_sec,
                            );
                        } else {
                            if show_pins && !hits.is_empty() && cur_y + 22.0 < content_bottom {
                                draw_text(
                                    ctx,
                                    &gfx.fonts.metric_lbl,
                                    "RECENT & OPEN",
                                    D2D_RECT_F {
                                        left: content_x + 4.0,
                                        top: cur_y,
                                        right: content_x + 180.0,
                                        bottom: cur_y + 18.0,
                                    },
                                    &text_sec,
                                );
                                cur_y += 20.0;
                            }

                            for (vis_idx, hit) in
                                hits.iter().enumerate().skip(self.state.scroll_offset)
                            {
                                if cur_y + RESULT_ROW_H > content_bottom {
                                    break;
                                }
                                let row_r = BsRect {
                                    x: content_x,
                                    y: cur_y,
                                    w: content_w,
                                    h: RESULT_ROW_H - 4.0,
                                    radius: 11.0,
                                };
                                layout.row_rects.push((vis_idx, row_r));

                                let selected = vis_idx as u32 == st.selected_index
                                    && web_match.is_none()
                                    && quick_cmd.is_none();
                                let hovered = self.state.hover == HoverTarget::ResultRow(vis_idx);
                                if let Some(item) = index.get_by_id(hit.item_id) {
                                    let icon_bmp = hit_icons.get(vis_idx).and_then(|b| b.as_ref());
                                    draw_result_row(
                                        ctx,
                                        gfx,
                                        palette,
                                        row_r,
                                        item,
                                        hit,
                                        icon_bmp,
                                        selected,
                                        hovered,
                                        content_alpha,
                                    )?;
                                }
                                cur_y += RESULT_ROW_H;
                            }
                        }
                    }

                    // 5. Smooth-Inspired User + Quick Action Footer Bar
                    let foot_y = inner.y + inner.h - FOOTER_H;
                    let foot_div = ctx.CreateSolidColorBrush(
                        &to_d2d(palette.glass_border, content_alpha * 0.42),
                        None,
                    )?;
                    ctx.DrawLine(
                        D2D_POINT_2F {
                            x: inner.x + 18.0,
                            y: foot_y,
                        },
                        D2D_POINT_2F {
                            x: inner.x + inner.w - 18.0,
                            y: foot_y,
                        },
                        &foot_div,
                        1.0,
                        None,
                    );

                    // User avatar + display name on left
                    let av_cx = inner.x + 30.0;
                    let av_cy = foot_y + FOOTER_H * 0.5;
                    let av_bg = ctx.CreateSolidColorBrush(
                        &to_d2d(palette.accent, content_alpha * 0.85),
                        None,
                    )?;
                    ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: av_cx, y: av_cy },
                            radiusX: 11.0,
                            radiusY: 11.0,
                        },
                        &av_bg,
                    );
                    let white_br = ctx.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: content_alpha,
                        },
                        None,
                    )?;
                    let initial = self
                        .state
                        .user_name
                        .chars()
                        .next()
                        .unwrap_or('B')
                        .to_ascii_uppercase()
                        .to_string();
                    draw_text(
                        ctx,
                        &gfx.fonts.badge_small,
                        &initial,
                        D2D_RECT_F {
                            left: av_cx - 11.0,
                            top: av_cy - 11.0,
                            right: av_cx + 11.0,
                            bottom: av_cy + 11.0,
                        },
                        &white_br,
                    );
                    draw_text(
                        ctx,
                        &gfx.fonts.panel_body,
                        &self.state.user_name,
                        D2D_RECT_F {
                            left: inner.x + 48.0,
                            top: foot_y + 2.0,
                            right: inner.x + 175.0,
                            bottom: inner.y + inner.h - 2.0,
                        },
                        &text_pri,
                    );

                    let hint_r = D2D_RECT_F {
                        left: inner.x + 176.0,
                        top: foot_y + 2.0,
                        right: inner.x + inner.w - 156.0,
                        bottom: inner.y + inner.h - 2.0,
                    };
                    let hint_text = if proc_mode.is_some() {
                        "↑↓ Select · Enter Kill · Esc Close"
                    } else {
                        "Tab Filter · Ctrl+P Pin · >top · #hex"
                    };
                    draw_text(ctx, &gfx.fonts.metric_lbl, hint_text, hint_r, &text_sec);

                    // Right-side quick buttons: Studio & Lock
                    let lock_r = BsRect {
                        x: inner.x + inner.w - 72.0,
                        y: foot_y + (FOOTER_H - 24.0) * 0.5,
                        w: 54.0,
                        h: 24.0,
                        radius: 8.0,
                    };
                    let studio_r = BsRect {
                        x: lock_r.x - 74.0,
                        y: foot_y + (FOOTER_H - 24.0) * 0.5,
                        w: 68.0,
                        h: 24.0,
                        radius: 8.0,
                    };
                    layout.footer_studio_rect = studio_r;
                    layout.footer_lock_rect = lock_r;

                    let st_hov = self.state.hover == HoverTarget::FooterStudio;
                    let st_bg = ctx.CreateSolidColorBrush(
                        &to_d2d(
                            if st_hov { palette.accent } else { palette.text_primary },
                            content_alpha * if st_hov { 0.30 } else { 0.09 },
                        ),
                        None,
                    )?;
                    ctx.FillRoundedRectangle(&to_rounded(studio_r), &st_bg);
                    draw_text(ctx, &gfx.fonts.badge_small, "✦ Studio", to_rect(studio_r), &text_pri);

                    let lk_hov = self.state.hover == HoverTarget::FooterLock;
                    let lk_bg = ctx.CreateSolidColorBrush(
                        &to_d2d(
                            if lk_hov { palette.accent } else { palette.text_primary },
                            content_alpha * if lk_hov { 0.30 } else { 0.09 },
                        ),
                        None,
                    )?;
                    ctx.FillRoundedRectangle(&to_rounded(lock_r), &lk_bg);
                    draw_text(ctx, &gfx.fonts.badge_small, "Lock", to_rect(lock_r), &text_sec);

                    ctx.PopAxisAlignedClip();
                }
            }

            ctx.EndDraw(None, None)?;
        }

        self.state.layout = layout;
        self.surface.present()
    }
}

impl Drop for LauncherWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_CARET_ID);
            SetWindowLongPtrW(self.hwnd, GWL_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn compute_visible_row_slots(
    has_calc: bool,
    has_color: bool,
    has_quick: bool,
    has_web: bool,
    pin_rows: usize,
) -> usize {
    let mut avail = CARD_H - INPUT_SECTION_H - CHIPS_H - FOOTER_H - 8.0;
    if has_color {
        avail -= COLOR_H + 8.0;
    }
    if has_calc {
        avail -= CALC_H + 8.0;
    }
    if has_quick {
        avail -= WEB_ROW_H + 6.0;
    }
    if has_web {
        avail -= WEB_ROW_H + 6.0;
    }
    if pin_rows > 0 {
        avail -= 24.0 + (pin_rows as f32) * 70.0 + 26.0;
    }
    (avail / RESULT_ROW_H).floor().max(0.0) as usize
}

// ============================================================================
// Direct2D Rendering Helpers
// ============================================================================

#[allow(clippy::too_many_arguments)]
unsafe fn draw_pinned_grid(
    ctx: &ID2D1DeviceContext,
    gfx: &GraphicsCore,
    palette: &BsPalette,
    x: f32,
    y: f32,
    w: f32,
    pins: &[PinnedSearchItem],
    pin_icons: &[Option<ID2D1Bitmap1>],
    hover: HoverTarget,
    alpha: f32,
    out_rects: &mut Vec<(usize, BsRect, BsRect)>,
) -> windows::core::Result<f32> {
    let text_pri = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let text_sec = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;
    let white = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: alpha,
        },
        None,
    )?;

    draw_text(
        ctx,
        &gfx.fonts.metric_lbl,
        "PINNED",
        D2D_RECT_F {
            left: x + 4.0,
            top: y,
            right: x + 220.0,
            bottom: y + 18.0,
        },
        &text_sec,
    );
    draw_text(
        ctx,
        &gfx.fonts.metric_val,
        "Click to launch · Ctrl+P to pin",
        D2D_RECT_F {
            left: x + w - 230.0,
            top: y,
            right: x + w - 4.0,
            bottom: y + 18.0,
        },
        &text_sec,
    );

    let grid_top = y + 22.0;
    let cols = 4usize;
    let gap = 10.0;
    let tile_w = (w - gap * ((cols - 1) as f32)) / (cols as f32);
    let tile_h = 60.0;

    let count = pins.len().min(8);
    for (idx, pin) in pins.iter().take(count).enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let tx = x + (col as f32) * (tile_w + gap);
        let ty = grid_top + (row as f32) * (tile_h + 8.0);
        let tile = BsRect {
            x: tx,
            y: ty,
            w: tile_w,
            h: tile_h,
            radius: 12.0,
        };
        let unpin_r = BsRect {
            x: tx + tile_w - 22.0,
            y: ty + 5.0,
            w: 17.0,
            h: 17.0,
            radius: 5.5,
        };
        out_rects.push((idx, tile, unpin_r));

        let hovered = hover == HoverTarget::PinTile(idx) || hover == HoverTarget::PinUnpin(idx);
        let bg = ctx.CreateSolidColorBrush(
            &to_d2d(
                if hovered {
                    palette.accent
                } else {
                    palette.text_primary
                },
                alpha * if hovered { 0.19 } else { 0.065 },
            ),
            None,
        )?;
        ctx.FillRoundedRectangle(&to_rounded(tile), &bg);

        let rim = ctx.CreateSolidColorBrush(
            &to_d2d(
                if hovered {
                    palette.accent
                } else {
                    palette.glass_border
                },
                alpha * if hovered { 0.72 } else { 0.36 },
            ),
            None,
        )?;
        ctx.DrawRoundedRectangle(&to_rounded(tile), &rim, 0.9, None);

        let cat = ItemCategory::from_u32(pin.category);
        if let Some(bmp) = pin_icons.get(idx).and_then(|b| b.as_ref()) {
            let icon_sz = 26.0;
            let ix = tx + 9.0;
            let iy = ty + (tile_h - icon_sz) * 0.5;
            ctx.DrawBitmap(
                bmp,
                Some(&D2D_RECT_F {
                    left: ix,
                    top: iy,
                    right: ix + icon_sz,
                    bottom: iy + icon_sz,
                }),
                alpha,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                None,
            );
        } else {
            let accent_c = category_color(cat);
            let orb_cx = tx + 21.0;
            let orb_cy = ty + tile_h * 0.5;
            let orb_br = ctx.CreateSolidColorBrush(&to_d2d(accent_c, alpha * 0.85), None)?;
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: orb_cx,
                        y: orb_cy,
                    },
                    radiusX: 12.0,
                    radiusY: 12.0,
                },
                &orb_br,
            );
            let initial = pin
                .title
                .chars()
                .find(|c| c.is_alphanumeric())
                .unwrap_or('★')
                .to_ascii_uppercase()
                .to_string();
            draw_text(
                ctx,
                &gfx.fonts.badge_small,
                &initial,
                D2D_RECT_F {
                    left: orb_cx - 12.0,
                    top: orb_cy - 12.0,
                    right: orb_cx + 12.0,
                    bottom: orb_cy + 12.0,
                },
                &white,
            );
        }

        let title_right = if hovered {
            tx + tile_w - 25.0
        } else {
            tx + tile_w - 8.0
        };
        draw_text_ellipsis(
            ctx,
            &gfx.dwrite,
            &gfx.fonts.panel_body,
            &pin.title,
            D2D_RECT_F {
                left: tx + 41.0,
                top: ty + 10.0,
                right: title_right,
                bottom: ty + 31.0,
            },
            &text_pri,
        );
        let sub = if pin.subtitle.is_empty() {
            cat.badge_label()
        } else {
            pin.subtitle.as_str()
        };
        draw_text_ellipsis(
            ctx,
            &gfx.dwrite,
            &gfx.fonts.metric_lbl,
            sub,
            D2D_RECT_F {
                left: tx + 38.0,
                top: ty + 32.0,
                right: tx + tile_w - 8.0,
                bottom: ty + tile_h - 6.0,
            },
            &text_sec,
        );

        if hovered {
            let unpin_hov = hover == HoverTarget::PinUnpin(idx);
            let ub = ctx.CreateSolidColorBrush(
                &to_d2d(
                    if unpin_hov {
                        palette.crit_color
                    } else {
                        palette.text_primary
                    },
                    alpha * if unpin_hov { 0.85 } else { 0.16 },
                ),
                None,
            )?;
            ctx.FillRoundedRectangle(&to_rounded(unpin_r), &ub);
            draw_text(ctx, &gfx.fonts.badge_small, "×", to_rect(unpin_r), &white);
        }
    }

    let rows = count.div_ceil(cols);
    Ok(grid_top + (rows as f32) * (tile_h + 8.0))
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_process_offenders_panel(
    ctx: &ID2D1DeviceContext,
    gfx: &GraphicsCore,
    palette: &BsPalette,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    filter: &str,
    procs: &[ProcessOffender],
    selected_idx: usize,
    hover: HoverTarget,
    alpha: f32,
    out_rects: &mut Vec<(usize, BsRect, BsRect)>,
) -> windows::core::Result<()> {
    let text_pri = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let text_sec = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;
    let accent_br = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha), None)?;
    let white = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: alpha,
        },
        None,
    )?;

    ctx.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F {
                x: x + 10.0,
                y: y + 12.0,
            },
            radiusX: 4.5,
            radiusY: 4.5,
        },
        &accent_br,
    );
    let title = if filter.is_empty() {
        "TOP 5 PROCESS OFFENDERS · LIVE RAM USAGE".to_string()
    } else {
        format!("PROCESS OFFENDERS MATCHING \"{}\"", filter)
    };
    draw_text(
        ctx,
        &gfx.fonts.studio_section,
        &title,
        D2D_RECT_F {
            left: x + 22.0,
            top: y,
            right: x + w - 130.0,
            bottom: y + 24.0,
        },
        &text_pri,
    );
    draw_text(
        ctx,
        &gfx.fonts.metric_val,
        "Private Working Set",
        D2D_RECT_F {
            left: x + w - 150.0,
            top: y,
            right: x + w - 4.0,
            bottom: y + 24.0,
        },
        &text_sec,
    );

    if procs.is_empty() {
        draw_text(
            ctx,
            &gfx.fonts.panel_body,
            "No matching user processes found.",
            D2D_RECT_F {
                left: x + 12.0,
                top: y + 48.0,
                right: x + w - 12.0,
                bottom: y + 84.0,
            },
            &text_sec,
        );
        return Ok(());
    }

    let max_ram = procs.iter().map(|p| p.ram_mb).fold(64.0f32, f32::max);
    let track_br =
        ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha * 0.12), None)?;

    let mut cur_y = y + 32.0;
    let row_h = 60.0;
    for (idx, proc) in procs.iter().enumerate() {
        if cur_y + row_h > y + h {
            break;
        }
        let row_r = BsRect {
            x,
            y: cur_y,
            w,
            h: row_h - 6.0,
            radius: 12.0,
        };
        let kill_r = BsRect {
            x: x + w - 74.0,
            y: cur_y + 8.0,
            w: 62.0,
            h: 24.0,
            radius: 7.0,
        };
        out_rects.push((idx, row_r, kill_r));

        let selected = idx == selected_idx;
        let hovered =
            hover == HoverTarget::ProcessRow(idx) || hover == HoverTarget::ProcessKillBtn(idx);

        let bg = ctx.CreateSolidColorBrush(
            &to_d2d(
                if selected {
                    palette.accent
                } else {
                    palette.text_primary
                },
                alpha
                    * if selected {
                        0.18
                    } else if hovered {
                        0.10
                    } else {
                        0.05
                    },
            ),
            None,
        )?;
        ctx.FillRoundedRectangle(&to_rounded(row_r), &bg);

        if selected {
            let rim = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha * 0.60), None)?;
            ctx.DrawRoundedRectangle(&to_rounded(row_r), &rim, 1.0, None);
            let bar = BsRect {
                x: row_r.x + 2.5,
                y: row_r.y + 8.0,
                w: 3.0,
                h: row_r.h - 16.0,
                radius: 1.5,
            };
            ctx.FillRoundedRectangle(&to_rounded(bar), &accent_br);
        }

        let rank_r = BsRect {
            x: row_r.x + 12.0,
            y: row_r.y + 8.0,
            w: 28.0,
            h: 22.0,
            radius: 7.0,
        };
        let rank_col = if idx == 0 {
            palette.crit_color
        } else if idx == 1 {
            palette.warn_color
        } else {
            palette.accent
        };
        let rank_bg = ctx.CreateSolidColorBrush(&to_d2d(rank_col, alpha * 0.25), None)?;
        ctx.FillRoundedRectangle(&to_rounded(rank_r), &rank_bg);
        let rank_txt = ctx.CreateSolidColorBrush(&to_d2d(rank_col, alpha), None)?;
        draw_text(
            ctx,
            &gfx.fonts.badge_small,
            &format!("#{}", idx + 1),
            to_rect(rank_r),
            &rank_txt,
        );

        draw_text_ellipsis(
            ctx,
            &gfx.dwrite,
            &gfx.fonts.result_title,
            &proc.name,
            D2D_RECT_F {
                left: row_r.x + 48.0,
                top: row_r.y + 6.0,
                right: row_r.x + 242.0,
                bottom: row_r.y + 28.0,
            },
            &text_pri,
        );
        draw_text(
            ctx,
            &gfx.fonts.metric_lbl,
            &format!("PID {} · {} handles", proc.pid, proc.handle_count),
            D2D_RECT_F {
                left: row_r.x + 248.0,
                top: row_r.y + 7.0,
                right: row_r.x + row_r.w - 160.0,
                bottom: row_r.y + 27.0,
            },
            &text_sec,
        );

        let ram_str = if proc.ram_mb >= 1024.0 {
            format!("{:.2} GB", proc.ram_mb / 1024.0)
        } else {
            format!("{:.0} MB", proc.ram_mb)
        };
        draw_text(
            ctx,
            &gfx.fonts.metric_val,
            &ram_str,
            D2D_RECT_F {
                left: row_r.x + row_r.w - 165.0,
                top: row_r.y + 7.0,
                right: row_r.x + row_r.w - 84.0,
                bottom: row_r.y + 27.0,
            },
            &text_pri,
        );

        let kill_hov = hover == HoverTarget::ProcessKillBtn(idx);
        let kill_bg = ctx.CreateSolidColorBrush(
            &to_d2d(
                palette.crit_color,
                alpha
                    * if kill_hov {
                        0.95
                    } else if selected {
                        0.78
                    } else {
                        0.42
                    },
            ),
            None,
        )?;
        ctx.FillRoundedRectangle(&to_rounded(kill_r), &kill_bg);
        draw_text(ctx, &gfx.fonts.badge_small, "Kill", to_rect(kill_r), &white);

        let bar_x = row_r.x + 14.0;
        let bar_w = row_r.w - 28.0;
        let bar_y = row_r.y + row_r.h - 14.0;
        let track = BsRect {
            x: bar_x,
            y: bar_y,
            w: bar_w,
            h: 6.5,
            radius: 3.25,
        };
        ctx.FillRoundedRectangle(&to_rounded(track), &track_br);

        let frac = (proc.ram_mb / max_ram).clamp(0.04, 1.0);
        let bar_col = if frac > 0.72 {
            palette.crit_color
        } else if frac > 0.40 {
            palette.warn_color
        } else {
            palette.ok_color
        };
        let fill = BsRect {
            x: bar_x,
            y: bar_y,
            w: (bar_w * frac).max(8.0),
            h: 6.5,
            radius: 3.25,
        };
        let fill_br = ctx.CreateSolidColorBrush(&to_d2d(bar_col, alpha * 0.92), None)?;
        ctx.FillRoundedRectangle(&to_rounded(fill), &fill_br);

        cur_y += row_h;
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_color_swatch_card(
    ctx: &ID2D1DeviceContext,
    gfx: &GraphicsCore,
    palette: &BsPalette,
    r: BsRect,
    col: BsColorPreview,
    hover: HoverTarget,
    just_copied: bool,
    alpha: f32,
) -> windows::core::Result<(BsRect, BsRect)> {
    let preview = BsColor {
        r: col.r as f32 / 255.0,
        g: col.g as f32 / 255.0,
        b: col.b as f32 / 255.0,
        a: 1.0,
    };

    let bg = ctx.CreateSolidColorBrush(&to_d2d(preview, alpha * 0.16), None)?;
    ctx.FillRoundedRectangle(&to_rounded(r), &bg);
    let rim = ctx.CreateSolidColorBrush(&to_d2d(preview, alpha * 0.72), None)?;
    ctx.DrawRoundedRectangle(&to_rounded(r), &rim, 1.2, None);

    let sw = BsRect {
        x: r.x + 14.0,
        y: r.y + 15.0,
        w: 58.0,
        h: 58.0,
        radius: 13.0,
    };
    let halo = BsRect {
        x: sw.x - 3.0,
        y: sw.y - 3.0,
        w: sw.w + 6.0,
        h: sw.h + 6.0,
        radius: sw.radius + 3.0,
    };
    let halo_br = ctx.CreateSolidColorBrush(&to_d2d(preview, alpha * 0.35), None)?;
    ctx.FillRoundedRectangle(&to_rounded(halo), &halo_br);
    let sw_br = ctx.CreateSolidColorBrush(&to_d2d(preview, alpha), None)?;
    ctx.FillRoundedRectangle(&to_rounded(sw), &sw_br);
    let white = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: alpha * 0.85,
        },
        None,
    )?;
    ctx.DrawRoundedRectangle(&to_rounded(sw), &white, 1.4, None);

    let pri = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let sec = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;

    let hex_str = format!("#{:02X}{:02X}{:02X}", col.r, col.g, col.b);
    draw_text(
        ctx,
        &gfx.fonts.calc_hero,
        &hex_str,
        D2D_RECT_F {
            left: r.x + 86.0,
            top: r.y + 12.0,
            right: r.x + r.w - 196.0,
            bottom: r.y + 48.0,
        },
        &pri,
    );

    let detail = format!(
        "RGB({}, {}, {})  ·  HSL({:.0}°, {:.0}%, {:.0}%)",
        col.r,
        col.g,
        col.b,
        col.h,
        col.s * 100.0,
        col.l * 100.0
    );
    draw_text(
        ctx,
        &gfx.fonts.result_sub,
        &detail,
        D2D_RECT_F {
            left: r.x + 86.0,
            top: r.y + 50.0,
            right: r.x + r.w - 196.0,
            bottom: r.y + r.h - 10.0,
        },
        &sec,
    );

    let apply_r = BsRect {
        x: r.x + r.w - 186.0,
        y: r.y + 14.0,
        w: 172.0,
        h: 30.0,
        radius: 9.0,
    };
    let copy_r = BsRect {
        x: r.x + r.w - 186.0,
        y: r.y + 50.0,
        w: 172.0,
        h: 24.0,
        radius: 8.0,
    };

    let apply_hov = hover == HoverTarget::ColorApplyBtn;
    let apply_bg = ctx.CreateSolidColorBrush(
        &to_d2d(preview, alpha * if apply_hov { 0.98 } else { 0.85 }),
        None,
    )?;
    ctx.FillRoundedRectangle(&to_rounded(apply_r), &apply_bg);

    let luma = 0.299 * preview.r + 0.587 * preview.g + 0.114 * preview.b;
    let apply_txt = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: if luma > 0.62 { 0.08 } else { 1.0 },
            g: if luma > 0.62 { 0.08 } else { 1.0 },
            b: if luma > 0.62 { 0.10 } else { 1.0 },
            a: alpha,
        },
        None,
    )?;
    draw_text(
        ctx,
        &gfx.fonts.button_lbl,
        "✦ Apply as Accent",
        to_rect(apply_r),
        &apply_txt,
    );

    let copy_hov = hover == HoverTarget::ColorCopyBtn;
    let copy_bg = ctx.CreateSolidColorBrush(
        &to_d2d(
            if just_copied {
                palette.ok_color
            } else {
                palette.text_primary
            },
            alpha
                * if just_copied {
                    0.85
                } else if copy_hov {
                    0.20
                } else {
                    0.10
                },
        ),
        None,
    )?;
    ctx.FillRoundedRectangle(&to_rounded(copy_r), &copy_bg);
    draw_text(
        ctx,
        &gfx.fonts.badge_small,
        if just_copied { "COPIED HEX!" } else { "Copy HEX" },
        to_rect(copy_r),
        if just_copied { &white } else { &pri },
    );

    Ok((apply_r, copy_r))
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_quick_cmd_row(
    ctx: &ID2D1DeviceContext,
    gfx: &GraphicsCore,
    palette: &BsPalette,
    r: BsRect,
    qc: &QuickCommandMatch,
    hovered: bool,
    alpha: f32,
) -> windows::core::Result<()> {
    let bg = ctx.CreateSolidColorBrush(
        &to_d2d(palette.accent, alpha * if hovered { 0.28 } else { 0.20 }),
        None,
    )?;
    ctx.FillRoundedRectangle(&to_rounded(r), &bg);

    let bar = BsRect {
        x: r.x + 2.5,
        y: r.y + 8.0,
        w: 3.0,
        h: r.h - 16.0,
        radius: 1.5,
    };
    let acc = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha), None)?;
    ctx.FillRoundedRectangle(&to_rounded(bar), &acc);

    let badge_r = BsRect {
        x: r.x + 14.0,
        y: r.y + (r.h - 22.0) * 0.5,
        w: 62.0,
        h: 22.0,
        radius: 7.0,
    };
    let badge_bg = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha * 0.88), None)?;
    ctx.FillRoundedRectangle(&to_rounded(badge_r), &badge_bg);
    let white = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: alpha,
        },
        None,
    )?;
    draw_text(ctx, &gfx.fonts.badge_small, qc.badge, to_rect(badge_r), &white);

    let pri = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let sec = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;
    draw_text(
        ctx,
        &gfx.fonts.result_title,
        &qc.title,
        D2D_RECT_F {
            left: r.x + 86.0,
            top: r.y + 4.0,
            right: r.x + r.w - 84.0,
            bottom: r.y + 26.0,
        },
        &pri,
    );
    draw_text(
        ctx,
        &gfx.fonts.result_sub,
        &qc.subtitle,
        D2D_RECT_F {
            left: r.x + 86.0,
            top: r.y + 25.0,
            right: r.x + r.w - 84.0,
            bottom: r.y + r.h - 4.0,
        },
        &sec,
    );
    draw_text(
        ctx,
        &gfx.fonts.badge_small,
        "Enter ↵",
        D2D_RECT_F {
            left: r.x + r.w - 78.0,
            top: r.y + 4.0,
            right: r.x + r.w - 12.0,
            bottom: r.y + r.h - 4.0,
        },
        &sec,
    );
    Ok(())
}

unsafe fn draw_launcher_glass_shell(
    ctx: &ID2D1DeviceContext,
    palette: &BsPalette,
    r: BsRect,
    alpha: f32,
    live_blur: bool,
) -> windows::core::Result<()> {
    for (spread, y_off, strength) in [
        (14.0, 11.0, 0.08),
        (9.0, 7.0, 0.14),
        (4.5, 3.5, 0.22),
        (1.5, 1.2, 0.26),
    ] {
        let sr = BsRect {
            x: r.x - spread,
            y: r.y - spread * 0.35 + y_off,
            w: r.w + spread * 2.0,
            h: r.h + spread * 1.35,
            radius: r.radius + spread * 0.45,
        };
        let br = ctx.CreateSolidColorBrush(&to_d2d(palette.shadow, alpha * strength), None)?;
        ctx.FillRoundedRectangle(&to_rounded(sr), &br);
    }

    let glow_r = BsRect {
        x: r.x - 2.0,
        y: r.y - 2.0,
        w: r.w + 4.0,
        h: r.h + 4.0,
        radius: r.radius + 2.0,
    };
    let glow_br = ctx.CreateSolidColorBrush(&to_d2d(palette.accent_glow, alpha * 0.22), None)?;
    ctx.FillRoundedRectangle(&to_rounded(glow_r), &glow_br);

    let base = palette.panel_fill;
    let is_light = base.r > 0.5 && base.g > 0.5 && base.b > 0.5;
    let base_a = if live_blur {
        if is_light {
            (base.a * 0.72).clamp(0.48, 0.72)
        } else {
            (base.a * 0.56).clamp(0.36, 0.58)
        }
    } else {
        base.a.max(0.86).min(0.96)
    };
    let top_col = BsColor {
        r: (base.r + 0.06).min(1.0),
        g: (base.g + 0.06).min(1.0),
        b: (base.b + 0.08).min(1.0),
        a: (base_a * 1.04).min(0.97),
    };
    let mid_col = BsColor {
        r: base.r,
        g: base.g,
        b: base.b,
        a: base_a,
    };
    let bot_col = BsColor {
        r: (base.r * 0.89).max(0.0),
        g: (base.g * 0.89).max(0.0),
        b: (base.b * 0.92).max(0.0),
        a: (base_a * 1.06).min(0.97),
    };
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: to_d2d(top_col, alpha),
        },
        D2D1_GRADIENT_STOP {
            position: 0.42,
            color: to_d2d(mid_col, alpha),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: to_d2d(bot_col, alpha),
        },
    ];
    let stop_col = ID2D1RenderTarget::CreateGradientStopCollection(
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
        &stop_col,
    )?;
    ctx.FillRoundedRectangle(&to_rounded(r), &grad);

    let spec_br = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: (0.26 * alpha).clamp(0.0, 1.0),
        },
        None,
    )?;
    let inset = r.radius.min(r.w * 0.35);
    ctx.DrawLine(
        D2D_POINT_2F {
            x: r.x + inset,
            y: r.y + 1.0,
        },
        D2D_POINT_2F {
            x: r.x + r.w - inset,
            y: r.y + 1.0,
        },
        &spec_br,
        1.0,
        None,
    );

    let rim_col = BsColor {
        r: palette.glass_border.r * 0.62 + palette.accent.r * 0.38,
        g: palette.glass_border.g * 0.62 + palette.accent.g * 0.38,
        b: palette.glass_border.b * 0.62 + palette.accent.b * 0.38,
        a: palette.glass_border.a.max(0.52).min(0.90),
    };
    let rim_br = ctx.CreateSolidColorBrush(&to_d2d(rim_col, alpha), None)?;
    let border_r = BsRect {
        x: r.x + 0.5,
        y: r.y + 0.5,
        w: (r.w - 1.0).max(0.0),
        h: (r.h - 1.0).max(0.0),
        radius: (r.radius - 0.5).max(0.0),
    };
    ctx.DrawRoundedRectangle(&to_rounded(border_r), &rim_br, 1.1, None);
    Ok(())
}

unsafe fn draw_search_glyph(
    ctx: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
) -> windows::core::Result<()> {
    ctx.DrawEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F {
                x: cx - 1.5,
                y: cy - 1.5,
            },
            radiusX: 6.5,
            radiusY: 6.5,
        },
        brush,
        1.9,
        None,
    );
    ctx.DrawLine(
        D2D_POINT_2F {
            x: cx + 3.2,
            y: cy + 3.2,
        },
        D2D_POINT_2F {
            x: cx + 8.0,
            y: cy + 8.0,
        },
        brush,
        2.1,
        None,
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_calc_hero_card(
    ctx: &ID2D1DeviceContext,
    gfx: &GraphicsCore,
    palette: &BsPalette,
    r: BsRect,
    expr: &str,
    answer: &str,
    hovered: bool,
    just_copied: bool,
    alpha: f32,
) -> windows::core::Result<()> {
    let bg_a = if hovered { 0.26 } else { 0.19 };
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: to_d2d(
                BsColor {
                    r: palette.accent.r,
                    g: palette.accent.g,
                    b: palette.accent.b,
                    a: bg_a,
                },
                alpha,
            ),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: to_d2d(
                BsColor {
                    r: palette.accent_glow.r * 0.7,
                    g: palette.accent_glow.g * 0.7,
                    b: palette.accent_glow.b * 0.7,
                    a: bg_a * 0.55,
                },
                alpha,
            ),
        },
    ];
    let col = ID2D1RenderTarget::CreateGradientStopCollection(
        ctx,
        &stops,
        D2D1_GAMMA_2_2,
        D2D1_EXTEND_MODE_CLAMP,
    )?;
    let bg_br = ctx.CreateLinearGradientBrush(
        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F { x: r.x, y: r.y },
            endPoint: D2D_POINT_2F {
                x: r.x + r.w,
                y: r.y + r.h,
            },
        },
        None,
        &col,
    )?;
    ctx.FillRoundedRectangle(&to_rounded(r), &bg_br);

    let rim = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha * 0.65), None)?;
    ctx.DrawRoundedRectangle(&to_rounded(r), &rim, 1.1, None);

    let eq_cx = r.x + 30.0;
    let eq_cy = r.y + r.h * 0.5;
    let accent_br = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha * 0.92), None)?;
    ctx.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: eq_cx, y: eq_cy },
            radiusX: 16.0,
            radiusY: 16.0,
        },
        &accent_br,
    );
    let white = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: alpha,
        },
        None,
    )?;
    draw_text(
        ctx,
        &gfx.fonts.clock,
        "=",
        D2D_RECT_F {
            left: eq_cx - 16.0,
            top: eq_cy - 16.0,
            right: eq_cx + 16.0,
            bottom: eq_cy + 16.0,
        },
        &white,
    );

    let text_pri = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let text_sec = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;
    draw_text(
        ctx,
        &gfx.fonts.calc_hero,
        answer,
        D2D_RECT_F {
            left: r.x + 58.0,
            top: r.y + 8.0,
            right: r.x + r.w - 132.0,
            bottom: r.y + 44.0,
        },
        &text_pri,
    );
    draw_text(
        ctx,
        &gfx.fonts.result_sub,
        &format!("= {}", expr.trim()),
        D2D_RECT_F {
            left: r.x + 58.0,
            top: r.y + 44.0,
            right: r.x + r.w - 132.0,
            bottom: r.y + r.h - 6.0,
        },
        &text_sec,
    );

    let badge_r = BsRect {
        x: r.x + r.w - 118.0,
        y: r.y + 14.0,
        w: 102.0,
        h: 22.0,
        radius: 11.0,
    };
    let badge_col = if just_copied {
        palette.ok_color
    } else {
        palette.accent
    };
    let badge_bg = ctx.CreateSolidColorBrush(&to_d2d(badge_col, alpha * 0.85), None)?;
    ctx.FillRoundedRectangle(&to_rounded(badge_r), &badge_bg);
    draw_text(
        ctx,
        &gfx.fonts.badge_small,
        if just_copied { "COPIED!" } else { "INSTANT CALC" },
        to_rect(badge_r),
        &white,
    );

    draw_text(
        ctx,
        &gfx.fonts.metric_val,
        "Click to copy",
        D2D_RECT_F {
            left: r.x + r.w - 120.0,
            top: r.y + 42.0,
            right: r.x + r.w - 16.0,
            bottom: r.y + r.h - 8.0,
        },
        &text_sec,
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_web_trigger_row(
    ctx: &ID2D1DeviceContext,
    gfx: &GraphicsCore,
    palette: &BsPalette,
    r: BsRect,
    provider: &str,
    term: &str,
    hovered: bool,
    alpha: f32,
) -> windows::core::Result<()> {
    let bg = ctx.CreateSolidColorBrush(
        &to_d2d(palette.accent, alpha * if hovered { 0.28 } else { 0.20 }),
        None,
    )?;
    ctx.FillRoundedRectangle(&to_rounded(r), &bg);

    let bar = BsRect {
        x: r.x + 2.0,
        y: r.y + 8.0,
        w: 3.2,
        h: r.h - 16.0,
        radius: 1.6,
    };
    let acc = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha), None)?;
    ctx.FillRoundedRectangle(&to_rounded(bar), &acc);

    let badge_r = BsRect {
        x: r.x + 14.0,
        y: r.y + (r.h - 22.0) * 0.5,
        w: 54.0,
        h: 22.0,
        radius: 7.0,
    };
    let badge_bg = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha * 0.85), None)?;
    ctx.FillRoundedRectangle(&to_rounded(badge_r), &badge_bg);
    let white = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: alpha,
        },
        None,
    )?;
    draw_text(ctx, &gfx.fonts.badge_small, "WEB", to_rect(badge_r), &white);

    let pri = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let sec = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;
    draw_text_ellipsis(
        ctx,
        &gfx.dwrite,
        &gfx.fonts.result_title,
        &format!("Search {provider} for \"{term}\""),
        D2D_RECT_F {
            left: r.x + 80.0,
            top: r.y + 4.0,
            right: r.x + r.w - 80.0,
            bottom: r.y + r.h - 4.0,
        },
        &pri,
    );
    draw_text(
        ctx,
        &gfx.fonts.badge_small,
        "Enter ↵",
        D2D_RECT_F {
            left: r.x + r.w - 76.0,
            top: r.y + 4.0,
            right: r.x + r.w - 12.0,
            bottom: r.y + r.h - 4.0,
        },
        &sec,
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_result_row(
    ctx: &ID2D1DeviceContext,
    gfx: &GraphicsCore,
    palette: &BsPalette,
    r: BsRect,
    item: &crate::indexer::SearchItem,
    hit: &BsLauncherHit,
    icon_bmp: Option<&ID2D1Bitmap1>,
    selected: bool,
    hovered: bool,
    alpha: f32,
) -> windows::core::Result<()> {
    if selected || hovered {
        let bg_col = if selected {
            BsColor {
                r: palette.accent.r,
                g: palette.accent.g,
                b: palette.accent.b,
                a: 0.20,
            }
        } else {
            BsColor {
                r: palette.text_primary.r,
                g: palette.text_primary.g,
                b: palette.text_primary.b,
                a: 0.10,
            }
        };
        let bg_br = ctx.CreateSolidColorBrush(&to_d2d(bg_col, alpha), None)?;
        ctx.FillRoundedRectangle(&to_rounded(r), &bg_br);

        if selected {
            let rim = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha * 0.55), None)?;
            ctx.DrawRoundedRectangle(&to_rounded(r), &rim, 1.0, None);

            let ind = BsRect {
                x: r.x + 2.5,
                y: r.y + 8.0,
                w: 3.0,
                h: r.h - 16.0,
                radius: 1.5,
            };
            let ind_br = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha), None)?;
            ctx.FillRoundedRectangle(&to_rounded(ind), &ind_br);
        }
    }

    let cat = ItemCategory::from_u32(hit.category as u32);
    let badge_col = category_color(cat);
    let badge_label = match item.source_tag {
        "Steam" => "STEAM",
        "Epic" => "EPIC",
        "GOG" => "GOG",
        "Xbox" => "XBOX",
        "Settings" => "SET",
        "UWP" => "UWP",
        "File" => "FILE",
        _ => cat.badge_label(),
    };

    // Real crisp Windows HICON icon on the left (fallback to category pill if none)
    let text_x = if let Some(bmp) = icon_bmp {
        let icon_sz = 26.0;
        let ix = r.x + 14.0;
        let iy = r.y + (r.h - icon_sz) * 0.5;
        ctx.DrawBitmap(
            bmp,
            Some(&D2D_RECT_F {
                left: ix,
                top: iy,
                right: ix + icon_sz,
                bottom: iy + icon_sz,
            }),
            alpha,
            D2D1_INTERPOLATION_MODE_LINEAR,
            None,
            None,
        );
        if !selected {
            let tag_r = BsRect {
                x: r.x + r.w - 66.0,
                y: r.y + (r.h - 20.0) * 0.5,
                w: 54.0,
                h: 20.0,
                radius: 6.5,
            };
            let badge_bg = ctx.CreateSolidColorBrush(&to_d2d(badge_col, alpha * 0.20), None)?;
            ctx.FillRoundedRectangle(&to_rounded(tag_r), &badge_bg);
            let badge_txt = ctx.CreateSolidColorBrush(&to_d2d(badge_col, alpha * 0.92), None)?;
            draw_text(ctx, &gfx.fonts.badge_small, badge_label, to_rect(tag_r), &badge_txt);
        }
        r.x + 50.0
    } else {
        let badge_r = BsRect {
            x: r.x + 14.0,
            y: r.y + (r.h - 22.0) * 0.5,
            w: 58.0,
            h: 22.0,
            radius: 7.0,
        };
        let badge_bg = ctx.CreateSolidColorBrush(&to_d2d(badge_col, alpha * 0.26), None)?;
        ctx.FillRoundedRectangle(&to_rounded(badge_r), &badge_bg);
        let badge_rim = ctx.CreateSolidColorBrush(&to_d2d(badge_col, alpha * 0.75), None)?;
        ctx.DrawRoundedRectangle(&to_rounded(badge_r), &badge_rim, 0.9, None);
        let badge_txt = ctx.CreateSolidColorBrush(&to_d2d(badge_col, alpha), None)?;
        draw_text(
            ctx,
            &gfx.fonts.badge_small,
            badge_label,
            to_rect(badge_r),
            &badge_txt,
        );
        r.x + 82.0
    };

    let right_reserve = if selected { 126.0 } else { 76.0 };
    let text_w = (r.x + r.w - text_x - right_reserve).max(80.0);

    let pri_br = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let sec_br = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;
    let hi_br = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha), None)?;

    let display_title = if hit.pinned != 0 {
        format!("★ {}", item.title)
    } else {
        item.title.clone()
    };
    let mask_shift = if hit.pinned != 0 { 2u32 } else { 0u32 };

    draw_highlighted_title(
        ctx,
        &gfx.dwrite,
        &gfx.fonts.result_title,
        &display_title,
        hit.title_match_mask,
        mask_shift,
        text_x,
        r.y + 4.0,
        text_w,
        22.0,
        &pri_br,
        &hi_br,
    );

    draw_text_ellipsis(
        ctx,
        &gfx.dwrite,
        &gfx.fonts.result_sub,
        &item.subtitle,
        D2D_RECT_F {
            left: text_x,
            top: r.y + 24.0,
            right: text_x + text_w,
            bottom: r.y + r.h - 3.0,
        },
        &sec_br,
    );

    if selected {
        let pin_r = BsRect {
            x: r.x + r.w - 118.0,
            y: r.y + (r.h - 22.0) * 0.5,
            w: 50.0,
            h: 22.0,
            radius: 6.0,
        };
        let key_bg = ctx.CreateSolidColorBrush(
            &to_d2d(palette.text_primary, alpha * 0.10),
            None,
        )?;
        ctx.FillRoundedRectangle(&to_rounded(pin_r), &key_bg);
        draw_text(ctx, &gfx.fonts.badge_small, "Ctrl+P", to_rect(pin_r), &sec_br);

        let enter_r = BsRect {
            x: r.x + r.w - 62.0,
            y: r.y + (r.h - 22.0) * 0.5,
            w: 50.0,
            h: 22.0,
            radius: 6.0,
        };
        let enter_bg = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha * 0.85), None)?;
        ctx.FillRoundedRectangle(&to_rounded(enter_r), &enter_bg);
        let white = ctx.CreateSolidColorBrush(
            &D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: alpha,
            },
            None,
        )?;
        draw_text(ctx, &gfx.fonts.badge_small, "Enter", to_rect(enter_r), &white);
    }

    Ok(())
}

fn category_color(cat: ItemCategory) -> BsColor {
    match cat {
        ItemCategory::Game => BsColor {
            r: 0.96,
            g: 0.25,
            b: 0.37,
            a: 0.88,
        },
        ItemCategory::App => BsColor {
            r: 0.22,
            g: 0.74,
            b: 0.97,
            a: 0.86,
        },
        ItemCategory::Window => BsColor {
            r: 0.20,
            g: 0.83,
            b: 0.60,
            a: 0.86,
        },
        ItemCategory::Command => BsColor {
            r: 0.65,
            g: 0.55,
            b: 0.98,
            a: 0.88,
        },
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_highlighted_title(
    ctx: &ID2D1DeviceContext,
    dwrite: &IDWriteFactory,
    fmt: &IDWriteTextFormat,
    text: &str,
    match_mask: u64,
    utf16_offset: u32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    base_brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
    accent_brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
) {
    let wide = HSTRING::from(text);
    if let Ok(layout) = dwrite.CreateTextLayout(wide.as_wide(), fmt, w.max(1.0), h.max(1.0)) {
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        let sign = dwrite.CreateEllipsisTrimmingSign(fmt).ok();
        let _ = layout.SetTrimming(&trimming, sign.as_ref());

        if match_mask != 0 {
            let total_u16 = wide.as_wide().len() as u32;
            for bit in 0..64u32 {
                if (match_mask & (1u64 << bit)) != 0 {
                    let pos = bit + utf16_offset;
                    if pos < total_u16 {
                        let range = DWRITE_TEXT_RANGE {
                            startPosition: pos,
                            length: 1,
                        };
                        let _ = layout.SetDrawingEffect(accent_brush, range);
                        let _ = layout.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, range);
                    }
                }
            }
        }
        ctx.DrawTextLayout(
            D2D_POINT_2F { x, y },
            &layout,
            base_brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
        );
    }
}

unsafe fn measure_caret_x(
    dwrite: &IDWriteFactory,
    fmt: &IDWriteTextFormat,
    text: &str,
    max_w: f32,
    max_h: f32,
) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let wide = HSTRING::from(text);
    let len = wide.as_wide().len() as u32;
    let Ok(layout) = dwrite.CreateTextLayout(wide.as_wide(), fmt, max_w.max(1.0), max_h.max(1.0))
    else {
        return (text.chars().count() as f32) * 9.0;
    };
    let mut pt_x = 0.0f32;
    let mut pt_y = 0.0f32;
    let mut metrics = DWRITE_HIT_TEST_METRICS::default();
    if layout
        .HitTestTextPosition(len, false, &mut pt_x, &mut pt_y, &mut metrics)
        .is_ok()
    {
        pt_x
    } else {
        0.0
    }
}

// ============================================================================
// Clipboard Helpers
// ============================================================================

fn read_clipboard_text(hwnd: HWND) -> Option<String> {
    unsafe {
        if OpenClipboard(hwnd).is_err() {
            return None;
        }
        let result = (|| {
            let h = GetClipboardData(CF_UNICODETEXT).ok()?;
            let ptr = GlobalLock(HGLOBAL(h.0)) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while len < 512 && *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let s = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(HGLOBAL(h.0));
            Some(s)
        })();
        let _ = CloseClipboard();
        result
    }
}

fn copy_text_to_clipboard(hwnd: HWND, text: &str) {
    unsafe {
        if OpenClipboard(hwnd).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = wide.len() * std::mem::size_of::<u16>();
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

// ============================================================================
// Win32 Window Procedure (with HTTRANSPARENT click-through outside glass card)
// ============================================================================

unsafe extern "system" fn launcher_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWL_USERDATA) as *mut LauncherWndState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;

    match msg {
        WM_NCHITTEST => {
            let mut pt = POINT {
                x: (lparam.0 & 0xFFFF) as i16 as i32,
                y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            let _ = ScreenToClient(hwnd, &mut pt);
            let scale = (st.dpi / 96.0).max(0.5);
            let x = pt.x as f32 / scale;
            let y = pt.y as f32 / scale;
            if rect_contains(st.drawn_card_local_dip, x, y) {
                LRESULT(HTCLIENT as isize)
            } else {
                LRESULT(HTTRANSPARENT as isize)
            }
        }
        WM_COPYDATA => {
            let cds = lparam.0 as *const COPYDATASTRUCT;
            if !cds.is_null() && (*cds).dwData == EVERYTHING_IPC_REPLY_ID {
                let len = (*cds).cbData as usize;
                if !(*cds).lpData.is_null() && len >= 28 {
                    let slice = std::slice::from_raw_parts((*cds).lpData as *const u8, len);
                    let paths = parse_everything_ipc_reply(slice);
                    st.push_action(InputAction::EverythingResults(paths));
                }
                return LRESULT(1);
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            let active = (wparam.0 & 0xFFFF) as u32;
            if active == 0 && st.is_visible && st.opened_at.elapsed().as_millis() > 180 {
                st.push_action(InputAction::Dismiss);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_CARET_ID && st.is_visible {
                st.push_action(InputAction::Repaint);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;

            if vk == VK_ESCAPE.0 {
                st.push_action(InputAction::Dismiss);
                return LRESULT(0);
            }
            if vk == VK_RETURN.0 {
                st.push_action(InputAction::ActivateSelected);
                return LRESULT(0);
            }
            if vk == VK_UP.0 {
                st.push_action(InputAction::MoveSelection(-1));
                return LRESULT(0);
            }
            if vk == VK_DOWN.0 {
                st.push_action(InputAction::MoveSelection(1));
                return LRESULT(0);
            }
            if vk == VK_TAB.0 {
                st.push_action(InputAction::CategoryCycle(if shift { -1 } else { 1 }));
                return LRESULT(0);
            }
            if vk == VK_BACK.0 {
                if ctrl {
                    let trimmed = st.query.trim_end();
                    let cut = trimmed.rfind(' ').unwrap_or(0);
                    st.query.truncate(cut);
                } else {
                    st.query.pop();
                }
                st.caret_reset_at = Instant::now();
                st.push_action(InputAction::QueryChanged);
                return LRESULT(0);
            }
            if ctrl && vk == VK_V.0 {
                if let Some(clip) = read_clipboard_text(hwnd) {
                    let clean: String = clip
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(96)
                        .collect();
                    if !clean.is_empty() {
                        st.query.push_str(&clean);
                        st.caret_reset_at = Instant::now();
                        st.push_action(InputAction::QueryChanged);
                    }
                }
                return LRESULT(0);
            }
            if ctrl && vk == VK_P.0 {
                st.push_action(InputAction::TogglePinSelected);
                return LRESULT(0);
            }
            LRESULT(0)
        }
        WM_CHAR => {
            let code = wparam.0 as u32;
            if code >= 0x20 {
                if let Some(ch) = char::from_u32(code) {
                    if st.query.chars().count() < 120 {
                        st.query.push(ch);
                        st.caret_reset_at = Instant::now();
                        st.push_action(InputAction::QueryChanged);
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if !st.tracking_mouse {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
                st.tracking_mouse = true;
            }
            let (x, y) = lparam_to_dip(lparam, st.dpi);
            let new_hover = st.hit_test_dip(x, y);
            if new_hover != st.hover {
                st.hover = new_hover;
                match new_hover {
                    HoverTarget::ResultRow(rank_idx) => {
                        st.push_action(InputAction::SetSelection(rank_idx as u32));
                    }
                    HoverTarget::ProcessRow(idx) | HoverTarget::ProcessKillBtn(idx) => {
                        st.top_proc_selected = idx;
                        st.push_action(InputAction::Repaint);
                    }
                    _ => st.push_action(InputAction::Repaint),
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            st.tracking_mouse = false;
            if st.hover != HoverTarget::None {
                st.hover = HoverTarget::None;
                st.push_action(InputAction::Repaint);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = lparam_to_dip(lparam, st.dpi);
            match st.hit_test_dip(x, y) {
                HoverTarget::ClearBtn => {
                    st.query.clear();
                    st.caret_reset_at = Instant::now();
                    st.push_action(InputAction::QueryChanged);
                }
                HoverTarget::Chip(i) => {
                    if let Some(&(cat, _)) = CATEGORY_CHIPS.get(i) {
                        st.push_action(InputAction::CategorySet(cat));
                    }
                }
                HoverTarget::ColorApplyBtn => {
                    st.push_action(InputAction::ApplyColorAccent);
                }
                HoverTarget::ColorCopyBtn => {
                    st.push_action(InputAction::CopyColorHex);
                }
                HoverTarget::CalcCard => {
                    st.push_action(InputAction::CopyCalc);
                }
                HoverTarget::InlineCard => {
                    st.push_action(InputAction::CopyInlineCard);
                }
                HoverTarget::ClipRow(idx) => {
                    st.push_action(InputAction::ClipActivate(idx));
                }
                HoverTarget::ClipPin(idx) => {
                    st.push_action(InputAction::ClipPin(idx));
                }
                HoverTarget::ClipQueue(idx) => {
                    st.push_action(InputAction::ClipQueue(idx));
                }
                HoverTarget::ClipTransform(idx) => {
                    st.push_action(InputAction::ClipTransform(idx));
                }
                HoverTarget::ClipFlushQueue => {
                    st.push_action(InputAction::ClipFlushQueue);
                }
                HoverTarget::ClipClearUnpinned => {
                    st.push_action(InputAction::ClipClearUnpinned);
                }
                HoverTarget::QuickCmdRow => {
                    st.push_action(InputAction::ActivateQuickCommand);
                }
                HoverTarget::WebRow => {
                    st.push_action(InputAction::ActivateWebTrigger);
                }
                HoverTarget::PinTile(idx) => {
                    st.push_action(InputAction::ActivatePin(idx));
                }
                HoverTarget::PinUnpin(idx) => {
                    st.push_action(InputAction::UnpinTile(idx));
                }
                HoverTarget::ProcessKillBtn(idx) => {
                    st.push_action(InputAction::KillProcessIdx(idx));
                }
                HoverTarget::ProcessRow(idx) => {
                    st.top_proc_selected = idx;
                    st.push_action(InputAction::Repaint);
                }
                HoverTarget::ResultRow(rank_idx) => {
                    st.push_action(InputAction::ActivateRank(rank_idx));
                }
                HoverTarget::FooterStudio => {
                    st.push_action(InputAction::OpenStudio);
                }
                HoverTarget::FooterLock => {
                    st.push_action(InputAction::LockWorkstation);
                }
                HoverTarget::None => {
                    if !rect_contains(st.drawn_card_local_dip, x, y) {
                        st.push_action(InputAction::Dismiss);
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            if delta > 0 {
                st.push_action(InputAction::MoveSelection(-1));
            } else if delta < 0 {
                st.push_action(InputAction::MoveSelection(1));
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as f32;
            if new_dpi >= 48.0 {
                st.dpi = new_dpi;
                st.push_action(InputAction::Repaint);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[inline]
fn lparam_to_dip(lparam: LPARAM, dpi: f32) -> (f32, f32) {
    let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
    let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    let scale = (dpi / 96.0).max(0.5);
    (x_px / scale, y_px / scale)
}

#[inline]
fn rect_contains(r: BsRect, x: f32, y: f32) -> bool {
    r.w > 0.0 && r.h > 0.0 && x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h
}

#[inline]
fn to_d2d(c: BsColor, alpha_mul: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c.r.clamp(0.0, 1.0),
        g: c.g.clamp(0.0, 1.0),
        b: c.b.clamp(0.0, 1.0),
        a: (c.a * alpha_mul).clamp(0.0, 1.0),
    }
}

#[inline]
fn to_rect(r: BsRect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.x + r.w,
        bottom: r.y + r.h,
    }
}

#[inline]
fn to_rounded(r: BsRect) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: to_rect(r),
        radiusX: r.radius,
        radiusY: r.radius,
    }
}

unsafe fn draw_text_ellipsis(
    ctx: &ID2D1DeviceContext,
    dwrite: &IDWriteFactory,
    fmt: &IDWriteTextFormat,
    text: &str,
    rect: D2D_RECT_F,
    brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
) {
    let wide = HSTRING::from(text);
    let w = (rect.right - rect.left).max(1.0);
    let h = (rect.bottom - rect.top).max(1.0);
    if let Ok(layout) = dwrite.CreateTextLayout(wide.as_wide(), fmt, w, h) {
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        let sign = dwrite.CreateEllipsisTrimmingSign(fmt).ok();
        let _ = layout.SetTrimming(&trimming, sign.as_ref());
        ctx.DrawTextLayout(
            D2D_POINT_2F {
                x: rect.left,
                y: rect.top,
            },
            &layout,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
        );
    } else {
        draw_text(ctx, fmt, text, rect, brush);
    }
}

unsafe fn draw_text(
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

fn evaluate_inline_card(
    core: &BloodCore,
    query: &str,
    nonce: u64,
    live_card: Option<&BsInlineCard>,
) -> Option<BsInlineCard> {
    let trimmed = query.trim();
    if trimmed.len() < 2 {
        return None;
    }

    // 1. Pure-Blood DevTools Mini-Suite (UUID v4, Base64, URL codec, SHA-256, Unix TS, JSON, Hex/Dec)
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    let ent_hi = splitmix64(nanos ^ (nonce.wrapping_mul(0xBF58_476D_1CE4_E5B9)));
    let ent_lo = splitmix64(ent_hi ^ (std::process::id() as u64).wrapping_mul(0x94D0_49BB_1331_11EB));
    if let Some(dev) = core.eval_devtool(trimmed, now_unix, ent_hi, ent_lo) {
        return Some(dev);
    }

    // 2. Pure-Blood Instant Answers (World Timezones, Date Math, Units, OKLCH)
    let (y, m, d, h, mi) = utc_ymdhm_now();
    if let Some(ans) = core.eval_answer(trimmed, y, m, d, h, mi) {
        return Some(ans);
    }

    // 3. On-Demand Async Live Web Tools (FX, Weather, Dictionary, Translator, Speedtest)
    live_card.cloned()
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn utc_ymdhm_now() -> (i32, i32, i32, i32, i32) {
    let st = unsafe { windows::Win32::System::SystemInformation::GetSystemTime() };
    (
        st.wYear as i32,
        st.wMonth as i32,
        st.wDay as i32,
        st.wHour as i32,
        st.wMinute as i32,
    )
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_inline_card(
    ctx: &ID2D1DeviceContext,
    gfx: &GraphicsCore,
    palette: &BsPalette,
    r: BsRect,
    card: &BsInlineCard,
    hovered: bool,
    just_copied: bool,
    alpha: f32,
) -> windows::core::Result<()> {
    let bg_a = if hovered { 0.24 } else { 0.16 };
    let bg = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha * bg_a), None)?;
    ctx.FillRoundedRectangle(&to_rounded(r), &bg);

    let rim = ctx.CreateSolidColorBrush(
        &to_d2d(palette.accent, alpha * if hovered { 0.90 } else { 0.62 }),
        None,
    )?;
    ctx.DrawRoundedRectangle(&to_rounded(r), &rim, 1.2, None);

    // Colored category badge pill on left
    let badge_w = ((card.badge.len() as f32) * 7.2 + 18.0).clamp(58.0, 108.0);
    let badge_r = BsRect {
        x: r.x + 14.0,
        y: r.y + 12.0,
        w: badge_w,
        h: 20.0,
        radius: 6.0,
    };
    let badge_bg = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha * 0.92), None)?;
    ctx.FillRoundedRectangle(&to_rounded(badge_r), &badge_bg);
    let white = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: alpha,
        },
        None,
    )?;
    draw_text(ctx, &gfx.fonts.badge_small, &card.badge, to_rect(badge_r), &white);

    let pri = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let sec = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;

    // Right copy status pill
    let copy_w = 96.0;
    let copy_r = BsRect {
        x: r.x + r.w - copy_w - 14.0,
        y: r.y + (r.h - 28.0) * 0.5,
        w: copy_w,
        h: 28.0,
        radius: 8.0,
    };
    if !card.copy_value.is_empty() {
        let copy_bg = ctx.CreateSolidColorBrush(
            &to_d2d(
                if just_copied {
                    palette.ok_color
                } else {
                    palette.text_primary
                },
                alpha * if just_copied { 0.85 } else { 0.14 },
            ),
            None,
        )?;
        ctx.FillRoundedRectangle(&to_rounded(copy_r), &copy_bg);
        let lbl = if just_copied { "✓ Copied" } else { "Enter · Copy" };
        draw_text(ctx, &gfx.fonts.badge_small, lbl, to_rect(copy_r), &pri);
    }

    // Primary answer title + subtitle with DirectWrite ellipsis
    let text_right = copy_r.x - 10.0;
    draw_text_ellipsis(
        ctx,
        &gfx.dwrite,
        &gfx.fonts.result_title,
        &card.title,
        D2D_RECT_F {
            left: r.x + 14.0 + badge_w + 10.0,
            top: r.y + 10.0,
            right: text_right,
            bottom: r.y + 38.0,
        },
        &pri,
    );
    draw_text_ellipsis(
        ctx,
        &gfx.dwrite,
        &gfx.fonts.result_sub,
        &card.subtitle,
        D2D_RECT_F {
            left: r.x + 14.0,
            top: r.y + 42.0,
            right: text_right,
            bottom: r.y + r.h - 8.0,
        },
        &sec,
    );

    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_clipboard_panel(
    ctx: &ID2D1DeviceContext,
    gfx: &GraphicsCore,
    palette: &BsPalette,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    filter: &str,
    entries: &[(ClipEntry, bool)],
    queue_len: usize,
    selected: usize,
    hover: HoverTarget,
    alpha: f32,
    out_rows: &mut Vec<(usize, BsRect, BsRect, BsRect, BsRect)>,
    out_flush: &mut Option<BsRect>,
    out_clear: &mut Option<BsRect>,
) -> windows::core::Result<()> {
    let pri = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, alpha), None)?;
    let sec = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, alpha), None)?;
    let acc = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, alpha), None)?;

    let header = if filter.is_empty() {
        format!("CLIPBOARD HISTORY ({}) · Password Managers Auto-Excluded", entries.len())
    } else {
        format!("CLIPBOARD FILTER \"{filter}\" ({} matches)", entries.len())
    };
    draw_text_ellipsis(
        ctx,
        &gfx.dwrite,
        &gfx.fonts.metric_lbl,
        &header,
        D2D_RECT_F {
            left: x + 4.0,
            top: y + 4.0,
            right: x + w - 180.0,
            bottom: y + 24.0,
        },
        &sec,
    );

    // Clear Unpinned button
    let clear_r = BsRect {
        x: x + w - 60.0,
        y: y + 1.0,
        w: 58.0,
        h: 22.0,
        radius: 7.0,
    };
    *out_clear = Some(clear_r);
    let clr_hov = hover == HoverTarget::ClipClearUnpinned;
    let clr_bg = ctx.CreateSolidColorBrush(
        &to_d2d(palette.text_primary, alpha * if clr_hov { 0.20 } else { 0.10 }),
        None,
    )?;
    ctx.FillRoundedRectangle(&to_rounded(clear_r), &clr_bg);
    draw_text(ctx, &gfx.fonts.badge_small, "Clear", to_rect(clear_r), &sec);

    // Paste Queue Flush button (shown whenever >= 1 item is queued!)
    if queue_len > 0 {
        let flush_r = BsRect {
            x: clear_r.x - 118.0,
            y: y + 1.0,
            w: 112.0,
            h: 22.0,
            radius: 7.0,
        };
        *out_flush = Some(flush_r);
        let fl_hov = hover == HoverTarget::ClipFlushQueue;
        let fl_bg = ctx.CreateSolidColorBrush(
            &to_d2d(palette.accent, alpha * if fl_hov { 0.96 } else { 0.80 }),
            None,
        )?;
        ctx.FillRoundedRectangle(&to_rounded(flush_r), &fl_bg);
        let white = ctx.CreateSolidColorBrush(
            &D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: alpha,
            },
            None,
        )?;
        let lbl = format!("Paste Queue ({queue_len})");
        draw_text(ctx, &gfx.fonts.badge_small, &lbl, to_rect(flush_r), &white);
    }

    if entries.is_empty() {
        draw_text(
            ctx,
            &gfx.fonts.panel_body,
            "Clipboard history is empty — copy any text, link, #hex, or JSON to see it here!",
            D2D_RECT_F {
                left: x + 4.0,
                top: y + 40.0,
                right: x + w - 4.0,
                bottom: y + 96.0,
            },
            &sec,
        );
        return Ok(());
    }

    let mut cur_y = y + 28.0;
    let row_h = 46.0;
    for (idx, (entry, is_queued)) in entries.iter().enumerate() {
        if cur_y + row_h > y + h {
            break;
        }
        let row_r = BsRect {
            x,
            y: cur_y,
            w,
            h: row_h - 4.0,
            radius: 10.0,
        };
        let is_sel = idx == selected;
        let is_hov = matches!(
            hover,
            HoverTarget::ClipRow(i)
                | HoverTarget::ClipPin(i)
                | HoverTarget::ClipQueue(i)
                | HoverTarget::ClipTransform(i)
                if i == idx
        );
        let bg_col = if is_sel {
            palette.accent
        } else {
            palette.text_primary
        };
        let bg_a = if is_sel {
            0.22
        } else if is_hov {
            0.10
        } else {
            0.05
        };
        let bg = ctx.CreateSolidColorBrush(&to_d2d(bg_col, alpha * bg_a), None)?;
        ctx.FillRoundedRectangle(&to_rounded(row_r), &bg);
        if is_sel {
            ctx.DrawRoundedRectangle(&to_rounded(row_r), &acc, 1.0, None);
        }

        // Kind badge
        let badge_r = BsRect {
            x: row_r.x + 10.0,
            y: row_r.y + 11.0,
            w: 46.0,
            h: 20.0,
            radius: 5.0,
        };
        let badge_bg = ctx.CreateSolidColorBrush(
            &to_d2d(
                if entry.pinned {
                    palette.accent
                } else {
                    palette.text_primary
                },
                alpha * if entry.pinned { 0.85 } else { 0.14 },
            ),
            None,
        )?;
        ctx.FillRoundedRectangle(&to_rounded(badge_r), &badge_bg);
        draw_text(
            ctx,
            &gfx.fonts.badge_small,
            entry.kind.badge(),
            to_rect(badge_r),
            &pri,
        );

        // Action buttons on right: [Pin] [+Q] [Aa/{ }]
        let tr_r = BsRect {
            x: row_r.x + row_r.w - 42.0,
            y: row_r.y + 9.0,
            w: 34.0,
            h: 24.0,
            radius: 6.0,
        };
        let q_r = BsRect {
            x: tr_r.x - 40.0,
            y: row_r.y + 9.0,
            w: 34.0,
            h: 24.0,
            radius: 6.0,
        };
        let pin_r = BsRect {
            x: q_r.x - 40.0,
            y: row_r.y + 9.0,
            w: 34.0,
            h: 24.0,
            radius: 6.0,
        };
        out_rows.push((idx, row_r, pin_r, q_r, tr_r));

        let pin_bg = ctx.CreateSolidColorBrush(
            &to_d2d(
                if entry.pinned {
                    palette.accent
                } else {
                    palette.text_primary
                },
                alpha
                    * if hover == HoverTarget::ClipPin(idx) {
                        0.45
                    } else if entry.pinned {
                        0.30
                    } else {
                        0.09
                    },
            ),
            None,
        )?;
        ctx.FillRoundedRectangle(&to_rounded(pin_r), &pin_bg);
        draw_text(
            ctx,
            &gfx.fonts.badge_small,
            if entry.pinned { "★" } else { "☆" },
            to_rect(pin_r),
            &pri,
        );

        let q_bg = ctx.CreateSolidColorBrush(
            &to_d2d(
                if *is_queued {
                    palette.ok_color
                } else {
                    palette.text_primary
                },
                alpha
                    * if hover == HoverTarget::ClipQueue(idx) {
                        0.45
                    } else if *is_queued {
                        0.35
                    } else {
                        0.09
                    },
            ),
            None,
        )?;
        ctx.FillRoundedRectangle(&to_rounded(q_r), &q_bg);
        draw_text(
            ctx,
            &gfx.fonts.badge_small,
            if *is_queued { "✓Q" } else { "+Q" },
            to_rect(q_r),
            &pri,
        );

        let tr_bg = ctx.CreateSolidColorBrush(
            &to_d2d(
                palette.text_primary,
                alpha * if hover == HoverTarget::ClipTransform(idx) { 0.25 } else { 0.09 },
            ),
            None,
        )?;
        ctx.FillRoundedRectangle(&to_rounded(tr_r), &tr_bg);
        let tr_lbl = if entry.kind == crate::clipboard_mgr::ClipKind::Code {
            "{ }"
        } else {
            "AA"
        };
        draw_text(ctx, &gfx.fonts.badge_small, tr_lbl, to_rect(tr_r), &sec);

        // Preview text & source app
        let text_left = badge_r.x + badge_r.w + 10.0;
        let text_right = pin_r.x - 8.0;
        draw_text_ellipsis(
            ctx,
            &gfx.dwrite,
            &gfx.fonts.result_title,
            &entry.preview,
            D2D_RECT_F {
                left: text_left,
                top: row_r.y + 4.0,
                right: text_right,
                bottom: row_r.y + 24.0,
            },
            &pri,
        );
        let sub = if entry.source_app.is_empty() {
            "Click or Enter to copy".to_string()
        } else {
            format!("From {} · Enter to copy", entry.source_app)
        };
        draw_text_ellipsis(
            ctx,
            &gfx.dwrite,
            &gfx.fonts.result_sub,
            &sub,
            D2D_RECT_F {
                left: text_left,
                top: row_r.y + 23.0,
                right: text_right,
                bottom: row_r.y + row_r.h - 2.0,
            },
            &sec,
        );

        cur_y += row_h;
    }

    Ok(())
}
