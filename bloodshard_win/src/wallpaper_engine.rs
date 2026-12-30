//! Per-Monitor Wallpaper Engine & Anti-Reset Guard (COM `IDesktopWallpaper` + WIC Pre-Render).
//!
//! Powered by pure-Blood `core.wallpaper_compute_rect(...)` crop/fit geometry so portrait +
//! landscape multi-monitor rigs render razor-sharp wallpapers with filters, bezel offsets,
//! slideshows, and instant live sync with BloodShard's frosted glass tint.

use crate::config::app_data_dir;
use crate::core_abi::{BloodCore, BS_WP_FIT_SPAN, BS_WP_FIT_TILE};
use crate::display_config::{
    DisplaySuiteConfig, MonitorWallpaperSpec, WallpaperDeliveryMode, WallpaperFilter,
    WallpaperPanelSlot, WallpaperSeamStyle, WallpaperSourceKind, WallpaperSplitLayout,
};
use crate::monitors::MonitorInfo;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
    IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, CLSCTX_INPROC_SERVER,
};
use windows::Win32::UI::Shell::{
    DesktopWallpaper, IDesktopWallpaper, DESKTOP_WALLPAPER_POSITION, DWPOS_FILL, DWPOS_SPAN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_SETDESKWALLPAPER,
};

pub struct WallpaperEngine {
    slot_b: bool,
    pub last_status: String,
    pub guard_restores: u32,
    last_slide_tick: Instant,
    pending_guard_restore_at: Option<Instant>,
}

impl Default for WallpaperEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl WallpaperEngine {
    pub fn new() -> Self {
        Self {
            slot_b: false,
            last_status: "Ready".to_string(),
            guard_restores: 0,
            last_slide_tick: Instant::now(),
            pending_guard_restore_at: None,
        }
    }

    pub fn cache_dir() -> PathBuf {
        let dir = app_data_dir().join("WallpaperCache");
        let _ = fs::create_dir_all(&dir);
        dir
    }

    /// Schedules a debounced Anti-Reset Guard restore (e.g. 1.2s after `WM_DISPLAYCHANGE` or unlock).
    pub fn schedule_guard_restore(&mut self, suite: &DisplaySuiteConfig) {
        if suite.anti_reset_guard && !suite.monitor_wallpapers.is_empty() {
            self.pending_guard_restore_at = Some(Instant::now() + Duration::from_millis(1200));
        }
    }

    /// Called on the 1 Hz slow tick — executes scheduled Anti-Reset Guard restores or due slideshows.
    /// Returns `true` if wallpapers were re-applied (host should refresh glass tint!).
    pub fn poll_tick(
        &mut self,
        core: &BloodCore,
        monitors: &[MonitorInfo],
        suite: &mut DisplaySuiteConfig,
    ) -> bool {
        if let Some(due) = self.pending_guard_restore_at {
            if Instant::now() >= due {
                self.pending_guard_restore_at = None;
                return self.apply_all(core, monitors, suite, true, false);
            }
        }
        // Check slideshow interval once per 15 seconds (zero overhead when no slideshow configured)
        if self.last_slide_tick.elapsed() >= Duration::from_secs(15) {
            self.last_slide_tick = Instant::now();
            let has_slide = suite
                .monitor_wallpapers
                .iter()
                .any(|w| w.source_kind == WallpaperSourceKind::FolderSlideshow && !w.folder_path.is_empty());
            if has_slide {
                return self.apply_all(core, monitors, suite, false, false);
            }
        }
        false
    }

    /// Queries Windows `IDesktopWallpaper` COM monitor IDs & their rectangles.
    pub fn query_com_monitors() -> Vec<(String, RECT, String)> {
        let mut out = Vec::new();
        unsafe {
            let Ok(wp): windows::core::Result<IDesktopWallpaper> =
                CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)
            else {
                return out;
            };
            let Ok(count) = wp.GetMonitorDevicePathCount() else {
                return out;
            };
            for i in 0..count {
                let Ok(pw) = wp.GetMonitorDevicePathAt(i) else {
                    continue;
                };
                let id_str = pw.to_string().unwrap_or_default();
                CoTaskMemFree(Some(pw.0 as *const std::ffi::c_void));
                if id_str.is_empty() {
                    continue;
                }
                let id_h = HSTRING::from(&id_str);
                let rect = wp.GetMonitorRECT(PCWSTR(id_h.as_ptr())).unwrap_or_default();
                let cur_wp = wp
                    .GetWallpaper(PCWSTR(id_h.as_ptr()))
                    .ok()
                    .map(|p| {
                        let s = p.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(p.0 as *const std::ffi::c_void));
                        s
                    })
                    .unwrap_or_default();
                out.push((id_str, rect, cur_wp));
            }
        }
        out
    }

    /// Applies configured per-monitor wallpapers via COM `IDesktopWallpaper` + Blood geometry math.
    pub fn apply_all(
        &mut self,
        core: &BloodCore,
        monitors: &[MonitorInfo],
        suite: &mut DisplaySuiteConfig,
        is_guard_restore: bool,
        advance_slideshow: bool,
    ) -> bool {
        if monitors.is_empty() || suite.monitor_wallpapers.is_empty() {
            return false;
        }
        let com_mons = Self::query_com_monitors();
        self.slot_b = !self.slot_b;
        let slot = if self.slot_b { "B" } else { "A" };
        let bg_rgb = parse_hex_rgb(&suite.desktop_bg_hex).unwrap_or((13, 17, 23));

        // Advance folder slideshows across ALL active panels (1..=5) if requested or missing image
        for mon in monitors {
            let com_id = match_com_monitor_id(&com_mons, mon.rc_monitor, mon.index).unwrap_or_default();
            let spec = suite.wallpaper_for_monitor_mut(mon.index, &mon.device_name, &com_id);
            let n = spec.effective_panel_count();
            for s_idx in 0..n {
                let mut slot = spec.get_panel_slot(s_idx);
                if slot.source_kind == WallpaperSourceKind::FolderSlideshow
                    && (advance_slideshow
                        || slot.image_path.is_empty()
                        || !Path::new(&slot.image_path).is_file())
                {
                    if let Some(next_path) =
                        pick_next_folder_image(&slot.folder_path, &slot.image_path, spec.shuffle)
                    {
                        slot.image_path = next_path;
                        spec.set_panel_slot(s_idx, slot);
                    }
                }
            }
        }

        let any_span = suite.delivery_mode == WallpaperDeliveryMode::StitchedSpan
            || suite
                .monitor_wallpapers
                .iter()
                .any(|w| w.fit_mode == BS_WP_FIT_SPAN);

        if any_span {
            if let Some(stitched_path) = self.render_stitched_desktop(core, monitors, suite, bg_rgb, slot) {
                unsafe {
                    if let Ok(wp) = CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_ALL) {
                        let _ = wp.SetPosition(DWPOS_SPAN);
                    }
                    let path_h = HSTRING::from(stitched_path.to_string_lossy().as_ref());
                    let _ = SystemParametersInfoW(
                        SPI_SETDESKWALLPAPER,
                        0,
                        Some(path_h.as_ptr() as *mut std::ffi::c_void),
                        SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
                    );
                }
                self.record_status(is_guard_restore, "Applied stitched virtual desktop wallpaper.");
                return true;
            }
            return false;
        }

        let Ok(wp_com): windows::core::Result<IDesktopWallpaper> =
            (unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) })
        else {
            self.last_status = "IDesktopWallpaper COM unavailable".to_string();
            return false;
        };

        unsafe {
            let colorref = (bg_rgb.0 as u32) | ((bg_rgb.1 as u32) << 8) | ((bg_rgb.2 as u32) << 16);
            let _ = wp_com.SetBackgroundColor(windows::Win32::Foundation::COLORREF(colorref));
            let _ = wp_com.SetPosition(DESKTOP_WALLPAPER_POSITION(DWPOS_FILL.0));
        }

        let mut applied = 0usize;
        let mut last_err = String::new();
        for mon in monitors {
            let Some(com_id) = match_com_monitor_id(&com_mons, mon.rc_monitor, mon.index) else {
                last_err = format!("Monitor {} COM ID not found", mon.index + 1);
                continue;
            };
            let spec = suite
                .wallpaper_for_monitor_mut(mon.index, &mon.device_name, &com_id)
                .clone();

            if !spec.any_panel_configured() {
                continue;
            }

            let is_collage = spec.effective_panel_count() > 1;
            let has_file = !spec.image_path.is_empty() && Path::new(&spec.image_path).is_file();
            let needs_prerender = is_collage
                || suite.delivery_mode == WallpaperDeliveryMode::HybridPreRendered
                || spec.source_kind == WallpaperSourceKind::SolidColor
                || spec.fit_mode != 0
                || spec.bezel_x != 0
                || spec.bezel_y != 0
                || spec.scale_pct != 100
                || spec.brightness != 0
                || spec.contrast != 0
                || spec.filter != WallpaperFilter::None;

            let target_file = if !needs_prerender && has_file {
                PathBuf::from(&spec.image_path)
            } else {
                let mw = (mon.rc_monitor.right - mon.rc_monitor.left).max(1) as u32;
                let mh = (mon.rc_monitor.bottom - mon.rc_monitor.top).max(1) as u32;
                let out_path = Self::cache_dir().join(format!("mon_{}_{slot}.png", mon.index));
                if !render_monitor_wallpaper_png(core, &spec, mw, mh, bg_rgb, &out_path) {
                    last_err = format!("Failed to render PNG for Display {}", mon.index + 1);
                    continue;
                }
                out_path
            };

            unsafe {
                let id_h = HSTRING::from(&com_id);
                let file_h = HSTRING::from(target_file.to_string_lossy().as_ref());
                match wp_com.SetWallpaper(PCWSTR(id_h.as_ptr()), PCWSTR(file_h.as_ptr())) {
                    Ok(()) => {
                        applied += 1;
                    }
                    Err(e) => {
                        last_err = format!("SetWallpaper D{} failed: {}", mon.index + 1, e);
                    }
                }
            }
        }

        if applied > 0 {
            self.record_status(
                is_guard_restore,
                &if is_guard_restore {
                    format!("Anti-Reset Guard restored {applied} monitor wallpaper(s).")
                } else {
                    format!("Applied wallpapers to {applied} monitor(s).")
                },
            );
            true
        } else {
            if !last_err.is_empty() {
                self.last_status = last_err;
            } else {
                self.last_status = "Pick an image or folder for a monitor first".to_string();
            }
            false
        }
    }

    fn render_stitched_desktop(
        &self,
        core: &BloodCore,
        monitors: &[MonitorInfo],
        suite: &mut DisplaySuiteConfig,
        bg_rgb: (u8, u8, u8),
        slot: &str,
    ) -> Option<PathBuf> {
        let min_x = monitors.iter().map(|m| m.rc_monitor.left).min()?;
        let min_y = monitors.iter().map(|m| m.rc_monitor.top).min()?;
        let max_x = monitors.iter().map(|m| m.rc_monitor.right).max()?;
        let max_y = monitors.iter().map(|m| m.rc_monitor.bottom).max()?;
        let vw = (max_x - min_x).clamp(1, 10240) as u32;
        let vh = (max_y - min_y).clamp(1, 6144) as u32;

        let mut canvas = vec![0u8; (vw as usize) * (vh as usize) * 4];
        fill_bgra(&mut canvas, bg_rgb);

        for mon in monitors {
            let spec = suite
                .wallpaper_for_monitor_mut(mon.index, &mon.device_name, "")
                .clone();
            let mw = (mon.rc_monitor.right - mon.rc_monitor.left).max(1) as u32;
            let mh = (mon.rc_monitor.bottom - mon.rc_monitor.top).max(1) as u32;
            if let Some(mon_buf) = render_monitor_bgra(core, &spec, mw, mh, bg_rgb) {
                let ox = (mon.rc_monitor.left - min_x).max(0) as u32;
                let oy = (mon.rc_monitor.top - min_y).max(0) as u32;
                for y in 0..mh.min(vh.saturating_sub(oy)) {
                    let src_row = (y * mw * 4) as usize;
                    let dst_row = (((oy + y) * vw + ox) * 4) as usize;
                    let copy_w = mw.min(vw.saturating_sub(ox)) as usize * 4;
                    canvas[dst_row..dst_row + copy_w]
                        .copy_from_slice(&mon_buf[src_row..src_row + copy_w]);
                }
            }
        }

        let out_path = Self::cache_dir().join(format!("stitched_{slot}.png"));
        if encode_bgra_to_png(&canvas, vw, vh, &out_path) {
            Some(out_path)
        } else {
            None
        }
    }

    fn record_status(&mut self, is_guard: bool, msg: &str) {
        if is_guard {
            self.guard_restores += 1;
        }
        self.last_status = msg.to_string();
    }
}

fn match_com_monitor_id(
    com_mons: &[(String, RECT, String)],
    rc: RECT,
    mon_idx: u32,
) -> Option<String> {
    if let Some((id, _, _)) = com_mons.iter().find(|(_, r, _)| {
        r.left == rc.left && r.top == rc.top && r.right == rc.right && r.bottom == rc.bottom
    }) {
        return Some(id.clone());
    }
    // Fallback: match by nearest center point (handles minor DPI/work-area mismatches)
    let cx = (rc.left + rc.right) as i64 / 2;
    let cy = (rc.top + rc.bottom) as i64 / 2;
    com_mons
        .iter()
        .min_by_key(|(_, r, _)| {
            let rx = (r.left + r.right) as i64 / 2;
            let ry = (r.top + r.bottom) as i64 / 2;
            (rx - cx).abs() + (ry - cy).abs()
        })
        .or_else(|| com_mons.get(mon_idx as usize))
        .map(|(id, _, _)| id.clone())
}

fn pick_next_folder_image(folder: &str, current: &str, shuffle: bool) -> Option<String> {
    let entries = fs::read_dir(folder).ok()?;
    let mut imgs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && matches!(
                    p.extension()
                        .and_then(|e| e.to_str())
                        .map(|s| s.to_ascii_lowercase())
                        .as_deref(),
                    Some("jpg" | "jpeg" | "png" | "bmp" | "webp")
                )
        })
        .collect();
    if imgs.is_empty() {
        return None;
    }
    imgs.sort();
    if imgs.len() == 1 {
        return Some(imgs[0].to_string_lossy().into_owned());
    }
    if shuffle {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos() as usize)
            .unwrap_or(0);
        let mut idx = nanos % imgs.len();
        if imgs[idx].to_string_lossy().eq_ignore_ascii_case(current) {
            idx = (idx + 1) % imgs.len();
        }
        return Some(imgs[idx].to_string_lossy().into_owned());
    }
    let cur_idx = imgs
        .iter()
        .position(|p| p.to_string_lossy().eq_ignore_ascii_case(current))
        .unwrap_or(imgs.len() - 1);
    Some(imgs[(cur_idx + 1) % imgs.len()].to_string_lossy().into_owned())
}

fn parse_hex_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let h = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
    if h.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()?;
    let g = u8::from_str_radix(&h[2..4], 16).ok()?;
    let b = u8::from_str_radix(&h[4..6], 16).ok()?;
    Some((r, g, b))
}

fn fill_bgra(buf: &mut [u8], rgb: (u8, u8, u8)) {
    for px in buf.chunks_exact_mut(4) {
        px[0] = rgb.2;
        px[1] = rgb.1;
        px[2] = rgb.0;
        px[3] = 255;
    }
}

fn render_monitor_wallpaper_png(
    core: &BloodCore,
    spec: &MonitorWallpaperSpec,
    dst_w: u32,
    dst_h: u32,
    bg_rgb: (u8, u8, u8),
    out_path: &Path,
) -> bool {
    let Some(bgra) = render_monitor_bgra(core, spec, dst_w, dst_h, bg_rgb) else {
        return false;
    };
    encode_bgra_to_png(&bgra, dst_w, dst_h, out_path)
}

/// Decodes an image downscaled (max dimension 640px) for ultra-fast 60fps Studio preview rendering.
pub fn decode_preview_source(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let (w, h, full) = decode_image_to_bgra(path)?;
    let max_dim = 640u32;
    if w <= max_dim && h <= max_dim {
        return Some((w, h, full));
    }
    let scale = (max_dim as f32 / w.max(h) as f32).min(1.0);
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    let mut small = vec![0u8; (nw as usize) * (nh as usize) * 4];
    for y in 0..nh {
        let sy = ((y as u64 * h as u64) / nh as u64).min(h as u64 - 1) as usize;
        for x in 0..nw {
            let sx = ((x as u64 * w as u64) / nw as u64).min(w as u64 - 1) as usize;
            let si = (sy * w as usize + sx) * 4;
            let di = (y as usize * nw as usize + x as usize) * 4;
            small[di..di + 4].copy_from_slice(&full[si..si + 4]);
        }
    }
    Some((nw, nh, small))
}

/// Computes the exact pixel bounds `(x0, y0, x1, y1)` of panel `slot_idx` (`0..count`)
/// inside a `(dst_w, dst_h)` canvas for the given layout & seam style.
pub fn compute_panel_slot_rect(
    slot_idx: usize,
    count: usize,
    dst_w: u32,
    dst_h: u32,
    layout: WallpaperSplitLayout,
    gap_px: u32,
) -> (u32, u32, u32, u32) {
    let n = count.clamp(1, 5);
    let i = slot_idx.min(n - 1);
    if n == 1 || layout == WallpaperSplitLayout::Single {
        return (0, 0, dst_w, dst_h);
    }
    let total_gap = gap_px.saturating_mul((n - 1) as u32);
    match layout {
        WallpaperSplitLayout::VerticalStack => {
            let usable_h = dst_h.saturating_sub(total_gap).max(n as u32);
            let y0 = ((i as u64 * usable_h as u64) / n as u64) as u32 + (i as u32) * gap_px;
            let y1 = if i + 1 == n {
                dst_h
            } else {
                (((i + 1) as u64 * usable_h as u64) / n as u64) as u32 + (i as u32) * gap_px
            };
            (0, y0.min(dst_h), dst_w, y1.min(dst_h))
        }
        WallpaperSplitLayout::HorizontalStrip => {
            let usable_w = dst_w.saturating_sub(total_gap).max(n as u32);
            let x0 = ((i as u64 * usable_w as u64) / n as u64) as u32 + (i as u32) * gap_px;
            let x1 = if i + 1 == n {
                dst_w
            } else {
                (((i + 1) as u64 * usable_w as u64) / n as u64) as u32 + (i as u32) * gap_px
            };
            (x0.min(dst_w), 0, x1.min(dst_w), dst_h)
        }
        WallpaperSplitLayout::Single => (0, 0, dst_w, dst_h),
    }
}

/// Renders a live multi-panel preview BGRA buffer matching the EXACT pure-Blood `wallpaper_compute_rect`
/// crop, pan offset (`bezel_x`, `bezel_y`), zoom, filter, brightness, contrast, AND seam style
/// (`Flush` / `ObsidianGap` / `CinematicBlend`) that `apply_all` outputs!
#[allow(clippy::too_many_arguments)]
pub fn render_collage_preview(
    core: &BloodCore,
    spec: &MonitorWallpaperSpec,
    slot_sources: &[Option<(u32, u32, Vec<u8>)>],
    mon_w: u32,
    mon_h: u32,
    preview_w: u32,
    preview_h: u32,
    bg_hex: &str,
) -> Vec<u8> {
    let bg_rgb = parse_hex_rgb(bg_hex).unwrap_or((13, 17, 23));
    composite_monitor_collage(
        core,
        spec,
        |idx| slot_sources.get(idx).and_then(|o| o.as_ref()).map(|(w, h, b)| (*w, *h, b.as_slice())),
        mon_w,
        mon_h,
        preview_w,
        preview_h,
        bg_rgb,
        false, // ultra-fast preview sampling
    )
}

#[allow(clippy::too_many_arguments)]
fn composite_monitor_collage<'a, F>(
    core: &BloodCore,
    spec: &MonitorWallpaperSpec,
    get_src: F,
    mon_w: u32,
    mon_h: u32,
    dst_w: u32,
    dst_h: u32,
    bg_rgb: (u8, u8, u8),
    high_quality_bilinear: bool,
) -> Vec<u8>
where
    F: Fn(usize) -> Option<(u32, u32, &'a [u8])>,
{
    let mut dst = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
    fill_bgra(&mut dst, bg_rgb);

    let count = spec.effective_panel_count();
    let layout = spec.split_layout;
    let is_preview = !high_quality_bilinear;
    let gap_px = match spec.seam_style {
        WallpaperSeamStyle::ObsidianGap if count > 1 => {
            if is_preview { 2 } else { 6 }
        }
        _ => 0,
    };
    let blend_half = match spec.seam_style {
        WallpaperSeamStyle::CinematicBlend if count > 1 => {
            if is_preview { 12i32 } else { 48i32 }
        }
        _ => 0,
    };

    for idx in 0..count {
        let slot = spec.get_panel_slot(idx);
        let (rx0, ry0, rx1, ry1) =
            compute_panel_slot_rect(idx, count, dst_w, dst_h, layout, gap_px);
        let slot_w = rx1.saturating_sub(rx0).max(1);
        let slot_h = ry1.saturating_sub(ry0).max(1);

        // Expand draw rect across adjacent seams when CinematicBlend is active so we can smoothly crossfade!
        let (ex0, ey0, ex1, ey1) = if blend_half > 0 {
            match layout {
                WallpaperSplitLayout::VerticalStack => (
                    rx0,
                    if idx > 0 { (ry0 as i32 - blend_half).max(0) as u32 } else { ry0 },
                    rx1,
                    if idx + 1 < count { (ry1 as i32 + blend_half).min(dst_h as i32) as u32 } else { ry1 },
                ),
                WallpaperSplitLayout::HorizontalStrip => (
                    if idx > 0 { (rx0 as i32 - blend_half).max(0) as u32 } else { rx0 },
                    ry0,
                    if idx + 1 < count { (rx1 as i32 + blend_half).min(dst_w as i32) as u32 } else { rx1 },
                    ry1,
                ),
                WallpaperSplitLayout::Single => (rx0, ry0, rx1, ry1),
            }
        } else {
            (rx0, ry0, rx1, ry1)
        };

        let ew = ex1.saturating_sub(ex0).max(1);
        let eh = ey1.saturating_sub(ey0).max(1);

        // Render this slot into a local buffer sized to (ew, eh)
        let mut panel_buf = vec![0u8; (ew as usize) * (eh as usize) * 4];
        let solid = parse_hex_rgb(&slot.solid_hex).unwrap_or(bg_rgb);
        fill_bgra(
            &mut panel_buf,
            if slot.source_kind == WallpaperSourceKind::SolidColor {
                solid
            } else {
                bg_rgb
            },
        );

        if slot.source_kind != WallpaperSourceKind::SolidColor {
            if let Some((src_w, src_h, src)) = get_src(idx) {
                if src_w > 0 && src_h > 0 && !src.is_empty() {
                    let scaled_bx =
                        ((slot.bezel_x as f64) * (dst_w as f64) / (mon_w.max(1) as f64)).round() as i32;
                    let scaled_by =
                        ((slot.bezel_y as f64) * (dst_h as f64) / (mon_h.max(1) as f64)).round() as i32;

                    // Compute pure-Blood crop geometry centered in the slot, then offset into expanded buffer
                    let mut draw_r = core.wallpaper_compute_rect(
                        src_w as i32,
                        src_h as i32,
                        slot_w as i32,
                        slot_h as i32,
                        slot.fit_mode,
                        slot.scale_pct,
                        scaled_bx,
                        scaled_by,
                    );
                    let shift_x = rx0 as i32 - ex0 as i32;
                    let shift_y = ry0 as i32 - ey0 as i32;
                    draw_r.left += shift_x;
                    draw_r.right += shift_x;
                    draw_r.top += shift_y;
                    draw_r.bottom += shift_y;

                    blit_filtered_bgra(
                        src,
                        src_w,
                        src_h,
                        &mut panel_buf,
                        ew,
                        eh,
                        draw_r,
                        &slot,
                        high_quality_bilinear,
                    );
                }
            }
        }

        // Composite panel_buf onto dst with optional Hermite S-curve Cinematic Blend at leading seam!
        let lead_blend_span = if blend_half > 0 && idx > 0 {
            (blend_half * 2) as f32
        } else {
            0.0
        };

        for ly in 0..eh {
            let gy = ey0 + ly;
            if gy >= dst_h {
                break;
            }
            let row_alpha = if lead_blend_span > 0.0 && layout == WallpaperSplitLayout::VerticalStack
            {
                let d = ly as f32;
                if d < lead_blend_span {
                    let t = (d / lead_blend_span).clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t) // Smooth Hermite S-curve
                } else {
                    1.0
                }
            } else {
                1.0
            };

            let src_row = (ly as usize) * (ew as usize) * 4;
            let dst_row = (gy as usize) * (dst_w as usize) * 4;
            for lx in 0..ew {
                let gx = ex0 + lx;
                if gx >= dst_w {
                    break;
                }
                let a = if lead_blend_span > 0.0
                    && layout == WallpaperSplitLayout::HorizontalStrip
                {
                    let d = lx as f32;
                    if d < lead_blend_span {
                        let t = (d / lead_blend_span).clamp(0.0, 1.0);
                        t * t * (3.0 - 2.0 * t)
                    } else {
                        1.0
                    }
                } else {
                    row_alpha
                };

                let si = src_row + (lx as usize) * 4;
                let di = dst_row + (gx as usize) * 4;
                if a >= 0.999 {
                    dst[di..di + 4].copy_from_slice(&panel_buf[si..si + 4]);
                } else if a > 0.001 {
                    let inv = 1.0 - a;
                    dst[di] = (panel_buf[si] as f32 * a + dst[di] as f32 * inv).clamp(0.0, 255.0) as u8;
                    dst[di + 1] =
                        (panel_buf[si + 1] as f32 * a + dst[di + 1] as f32 * inv).clamp(0.0, 255.0) as u8;
                    dst[di + 2] =
                        (panel_buf[si + 2] as f32 * a + dst[di + 2] as f32 * inv).clamp(0.0, 255.0) as u8;
                    dst[di + 3] = 255;
                }
            }
        }
    }

    dst
}

#[allow(clippy::too_many_arguments)]
fn blit_filtered_bgra(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    draw_r: crate::core_abi::BsPixelRect,
    slot: &WallpaperPanelSlot,
    bilinear: bool,
) {
    let draw_w = (draw_r.right - draw_r.left).max(1);
    let draw_h = (draw_r.bottom - draw_r.top).max(1);

    let y0 = if slot.fit_mode == BS_WP_FIT_TILE { 0 } else { draw_r.top.max(0) };
    let y1 = if slot.fit_mode == BS_WP_FIT_TILE { dst_h as i32 } else { draw_r.bottom.min(dst_h as i32) };
    let x0 = if slot.fit_mode == BS_WP_FIT_TILE { 0 } else { draw_r.left.max(0) };
    let x1 = if slot.fit_mode == BS_WP_FIT_TILE { dst_w as i32 } else { draw_r.right.min(dst_w as i32) };

    let bright = slot.brightness.clamp(-60, 60) as f32 * 2.0;
    let contrast = (100.0 + slot.contrast.clamp(-60, 60) as f32) / 100.0;
    let has_adjust =
        slot.brightness != 0 || slot.contrast != 0 || slot.filter != WallpaperFilter::None;

    let sw_max = (src_w as i32 - 1).max(0);
    let sh_max = (src_h as i32 - 1).max(0);
    let sw_us = src_w as usize;

    for dy in y0..y1 {
        let sy_rel = if slot.fit_mode == BS_WP_FIT_TILE {
            (dy - draw_r.top).rem_euclid(draw_h)
        } else {
            dy - draw_r.top
        };
        let dst_row = (dy as usize) * (dst_w as usize) * 4;

        let (sy0, sy1, fy) = if bilinear {
            let fy_full = ((sy_rel as f32 + 0.5) * (src_h as f32) / (draw_h as f32) - 0.5)
                .clamp(0.0, sh_max as f32);
            let y_i = fy_full.floor() as i32;
            (
                y_i.clamp(0, sh_max) as usize,
                (y_i + 1).clamp(0, sh_max) as usize,
                fy_full - y_i as f32,
            )
        } else {
            let y_i =
                ((sy_rel as i64 * src_h as i64) / draw_h as i64).clamp(0, sh_max as i64) as usize;
            (y_i, y_i, 0.0)
        };
        let row0 = sy0 * sw_us * 4;
        let row1 = sy1 * sw_us * 4;

        for dx in x0..x1 {
            let sx_rel = if slot.fit_mode == BS_WP_FIT_TILE {
                (dx - draw_r.left).rem_euclid(draw_w)
            } else {
                dx - draw_r.left
            };

            let (mut b, mut g, mut r) = if bilinear {
                let fx_full = ((sx_rel as f32 + 0.5) * (src_w as f32) / (draw_w as f32) - 0.5)
                    .clamp(0.0, sw_max as f32);
                let x_i = fx_full.floor() as i32;
                let sx0 = x_i.clamp(0, sw_max) as usize;
                let sx1 = (x_i + 1).clamp(0, sw_max) as usize;
                let fx = fx_full - x_i as f32;
                let inv_fx = 1.0 - fx;
                let inv_fy = 1.0 - fy;
                let w00 = inv_fx * inv_fy;
                let w10 = fx * inv_fy;
                let w01 = inv_fx * fy;
                let w11 = fx * fy;
                let i00 = row0 + sx0 * 4;
                let i10 = row0 + sx1 * 4;
                let i01 = row1 + sx0 * 4;
                let i11 = row1 + sx1 * 4;
                let bv = src[i00] as f32 * w00
                    + src[i10] as f32 * w10
                    + src[i01] as f32 * w01
                    + src[i11] as f32 * w11;
                let gv = src[i00 + 1] as f32 * w00
                    + src[i10 + 1] as f32 * w10
                    + src[i01 + 1] as f32 * w01
                    + src[i11 + 1] as f32 * w11;
                let rv = src[i00 + 2] as f32 * w00
                    + src[i10 + 2] as f32 * w10
                    + src[i01 + 2] as f32 * w01
                    + src[i11 + 2] as f32 * w11;
                (bv, gv, rv)
            } else {
                let sx = ((sx_rel as i64 * src_w as i64) / draw_w as i64).clamp(0, sw_max as i64)
                    as usize;
                let si = row0 + sx * 4;
                (src[si] as f32, src[si + 1] as f32, src[si + 2] as f32)
            };

            if has_adjust {
                r = (r - 128.0) * contrast + 128.0 + bright;
                g = (g - 128.0) * contrast + 128.0 + bright;
                b = (b - 128.0) * contrast + 128.0 + bright;
                match slot.filter {
                    WallpaperFilter::None => {}
                    WallpaperFilter::Grayscale => {
                        let luma = 0.299 * r + 0.587 * g + 0.114 * b;
                        r = luma;
                        g = luma;
                        b = luma;
                    }
                    WallpaperFilter::Sepia => {
                        let nr = 0.393 * r + 0.769 * g + 0.189 * b;
                        let ng = 0.349 * r + 0.686 * g + 0.168 * b;
                        let nb = 0.272 * r + 0.534 * g + 0.131 * b;
                        r = nr;
                        g = ng;
                        b = nb;
                    }
                    WallpaperFilter::NightDim => {
                        r *= 0.62;
                        g *= 0.56;
                        b *= 0.46;
                    }
                    WallpaperFilter::HighContrast => {
                        r = (r - 128.0) * 1.28 + 128.0;
                        g = (g - 128.0) * 1.28 + 128.0;
                        b = (b - 128.0) * 1.28 + 128.0;
                    }
                }
            }

            let di = dst_row + (dx as usize) * 4;
            dst[di] = b.clamp(0.0, 255.0) as u8;
            dst[di + 1] = g.clamp(0.0, 255.0) as u8;
            dst[di + 2] = r.clamp(0.0, 255.0) as u8;
            dst[di + 3] = 255;
        }
    }
}

fn render_monitor_bgra(
    core: &BloodCore,
    spec: &MonitorWallpaperSpec,
    dst_w: u32,
    dst_h: u32,
    bg_rgb: (u8, u8, u8),
) -> Option<Vec<u8>> {
    let count = spec.effective_panel_count();
    let mut decoded: Vec<Option<(u32, u32, Vec<u8>)>> = Vec::with_capacity(count);
    let mut any_valid = false;
    for idx in 0..count {
        let slot = spec.get_panel_slot(idx);
        if slot.source_kind == WallpaperSourceKind::SolidColor {
            any_valid = true;
            decoded.push(None);
        } else if !slot.image_path.is_empty() {
            let img = decode_image_to_bgra(Path::new(&slot.image_path));
            if img.is_some() {
                any_valid = true;
            }
            decoded.push(img);
        } else {
            decoded.push(None);
        }
    }
    if !any_valid {
        return None;
    }

    Some(composite_monitor_collage(
        core,
        spec,
        |idx| {
            decoded
                .get(idx)
                .and_then(|o| o.as_ref())
                .map(|(w, h, b)| (*w, *h, b.as_slice()))
        },
        dst_w,
        dst_h,
        dst_w,
        dst_h,
        bg_rgb,
        true, // crisp bilinear downscaling for full-res wallpaper output!
    ))
}

fn decode_image_to_bgra(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    if !path.is_file() {
        return None;
    }
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let path_h = HSTRING::from(path.to_string_lossy().as_ref());
        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(path_h.as_ptr()),
                None,
                windows::Win32::Foundation::GENERIC_READ,
                WICDecodeMetadataCacheOnLoad,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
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
        let mut w = 0u32;
        let mut h = 0u32;
        converter.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 || w > 12000 || h > 12000 {
            return None;
        }
        let stride = w * 4;
        let mut buf = vec![0u8; (stride as usize) * (h as usize)];
        converter.CopyPixels(std::ptr::null(), stride, &mut buf).ok()?;
        Some((w, h, buf))
    }
}

fn encode_bgra_to_png(bgra: &[u8], w: u32, h: u32, out_path: &Path) -> bool {
    unsafe {
        let Ok(factory): windows::core::Result<IWICImagingFactory> =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
        else {
            return false;
        };
        let Ok(stream) = factory.CreateStream() else {
            return false;
        };
        let path_h = HSTRING::from(out_path.to_string_lossy().as_ref());
        // CRITICAL: IWICStream::InitializeFromFilename takes Win32 GENERIC_WRITE (0x40000000),
        // NOT COM STGM_WRITE|STGM_CREATE (which fails with E_INVALIDARG)!
        if stream
            .InitializeFromFilename(
                PCWSTR(path_h.as_ptr()),
                windows::Win32::Foundation::GENERIC_WRITE.0,
            )
            .is_err()
        {
            return false;
        }
        let Ok(encoder) = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()) else {
            return false;
        };
        if encoder
            .Initialize(
                &stream,
                windows::Win32::Graphics::Imaging::WICBitmapEncoderNoCache,
            )
            .is_err()
        {
            return false;
        }
        let mut frame_opt = None;
        if encoder
            .CreateNewFrame(&mut frame_opt, std::ptr::null_mut())
            .is_err()
        {
            return false;
        }
        let Some(frame) = frame_opt else {
            return false;
        };
        if frame.Initialize(None).is_err() {
            return false;
        }
        if frame.SetSize(w, h).is_err() {
            return false;
        }
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        if frame.SetPixelFormat(&mut fmt).is_err() {
            return false;
        }
        let stride = w * 4;
        if frame.WritePixels(h, stride, bgra).is_err() {
            return false;
        }
        frame.Commit().is_ok() && encoder.Commit().is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wic_png_encode_and_decode_roundtrip() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            );
        }
        let dir = std::env::temp_dir();
        let path = dir.join("bloodshard_wp_test_roundtrip.png");
        let w = 16u32;
        let h = 12u32;
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        fill_bgra(&mut bgra, (225, 29, 72));
        assert!(encode_bgra_to_png(&bgra, w, h, &path));
        let decoded = decode_image_to_bgra(&path).expect("decoded png");
        assert_eq!(decoded.0, w);
        assert_eq!(decoded.1, h);
        assert_eq!(decoded.2[0], 72); // B
        assert_eq!(decoded.2[1], 29); // G
        assert_eq!(decoded.2[2], 225); // R
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn panel_slot_rects_cover_1_to_5_panels_cleanly() {
        // 2-panel vertical stack on 1440x2560 portrait with 6px Obsidian gap
        let top = compute_panel_slot_rect(0, 2, 1440, 2560, WallpaperSplitLayout::VerticalStack, 6);
        let bot = compute_panel_slot_rect(1, 2, 1440, 2560, WallpaperSplitLayout::VerticalStack, 6);
        assert_eq!(top.0, 0);
        assert_eq!(top.2, 1440);
        assert_eq!(bot.1 - top.3, 6);
        assert_eq!(bot.3, 2560);

        // 5-panel horizontal strip on 5120x1440 super-ultrawide (Flush)
        let mut prev_x1 = 0;
        for i in 0..5 {
            let r = compute_panel_slot_rect(i, 5, 5120, 1440, WallpaperSplitLayout::HorizontalStrip, 0);
            assert_eq!(r.0, prev_x1);
            assert_eq!(r.1, 0);
            assert_eq!(r.3, 1440);
            assert!(r.2 > r.0);
            prev_x1 = r.2;
        }
        assert_eq!(prev_x1, 5120);
    }
}
