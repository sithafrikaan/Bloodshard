//! Live DWM Frosted-Glass App Dock Hover Window Preview Strip for BloodShard v0.07.
//!
//! Hovering any running App Dock icon smoothly displays a luminous frosted-glass strip right
//! above the icon showing **every open window** of that app (e.g. multiple File Explorer or
//! Firefox windows!) with:
//! - Hardware-composited live Windows DWM thumbnails (`DwmRegisterThumbnail` / `DwmUpdateThumbnailProperties`, 0% CPU!)
//! - Graceful frosted-icon fallback for minimized (`IsIconic`) or elevated windows
//! - Per-window title, active-window accent glow, click-to-focus/restore, and inline `×` close button!

#![allow(dead_code)]

use crate::apps::AppEntry;
use crate::compositor::{BackdropRegion, GraphicsCore, WindowSurface};
use crate::config::{BarPosition, HostConfig, UiSpring};
use crate::core_abi::{BloodCore, BsColor, BsRect};
use crate::monitors::MonitorInfo;
use crate::renderer::{button_radius_for, draw_text, rect_contains, to_d2d, to_rect, to_rounded, truncate_chars};
use std::collections::VecDeque;
use std::ffi::c_void;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1RenderTarget, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
};
use windows::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
    DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, IsWindow, PostMessageW,
    RegisterClassW, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_USERDATA, HWND_TOPMOST,
    SWP_NOACTIVATE, SW_HIDE, WM_LBUTTONUP, WM_MOUSEMOVE, WNDCLASSW,
    WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const PREVIEW_CLASS: &str = "BloodShardPreview";
const WM_MOUSELEAVE: u32 = 0x02A3;

const CARD_W: f32 = 216.0;
const CARD_H: f32 = 148.0;
const CARD_GAP: f32 = 8.0;
const OUTER_PAD: f32 = 10.0;
const HEADER_H: f32 = 28.0;
const MAX_PREVIEW_CARDS: usize = 5;

#[derive(Debug, Clone)]
pub enum PreviewEvent {
    FocusWindow(isize),
    CloseWindow(isize),
    MouseLeft,
}

#[derive(Debug, Clone)]
struct CardHit {
    hwnd: isize,
    card_rect: BsRect,
    close_rect: BsRect,
    thumb_rect: BsRect,
}

struct RegisteredThumb {
    src_hwnd: isize,
    handle: isize,
}

struct PreviewWndState {
    host_hwnd: HWND,
    notify_msg: u32,
    dpi: f32,
    hover_dip: Option<(f32, f32)>,
    tracking_mouse: bool,
    mouse_inside: bool,
    cards: Vec<CardHit>,
    events: VecDeque<PreviewEvent>,
}

impl PreviewWndState {
    fn wake_host(&self) {
        if !self.host_hwnd.0.is_null() {
            unsafe {
                let _ = PostMessageW(self.host_hwnd, self.notify_msg, WPARAM(0), LPARAM(0));
            }
        }
    }
}

pub struct WindowPreviewPopup {
    hwnd: HWND,
    surface: WindowSurface,
    state: Box<PreviewWndState>,
    visible: bool,
    current_app: Option<AppEntry>,
    thumbs: Vec<RegisteredThumb>,
    surf_w_dip: f32,
    surf_h_dip: f32,
    anchor_bar_idx: usize,
    anchor_icon_x_px: i32,
    anchor_bar_edge_y_px: i32,
    anchor_mon: Option<MonitorInfo>,
    last_bar_pos: BarPosition,
    open_spring: UiSpring,
}

impl WindowPreviewPopup {
    pub fn new(
        gfx: &GraphicsCore,
        host_hwnd: HWND,
        notify_msg: u32,
    ) -> windows::core::Result<Self> {
        let hinstance = unsafe { GetModuleHandleW(None)? };
        let cls = HSTRING::from(PREVIEW_CLASS);
        unsafe {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(preview_wnd_proc),
                hInstance: hinstance.into(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            });
        }

        let ex_style =
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE;
        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                -3000,
                -3000,
                240,
                172,
                HWND::default(),
                None,
                hinstance,
                None,
            )?
        };

        let surface = gfx.create_surface(hwnd, 240, 172, 96.0)?;
        let mut state = Box::new(PreviewWndState {
            host_hwnd,
            notify_msg,
            dpi: 96.0,
            hover_dip: None,
            tracking_mouse: false,
            mouse_inside: false,
            cards: Vec::new(),
            events: VecDeque::new(),
        });
        unsafe {
            SetWindowLongPtrW(
                hwnd,
                GWL_USERDATA,
                (&mut *state as *mut PreviewWndState) as isize,
            );
        }

        Ok(Self {
            hwnd,
            surface,
            state,
            visible: false,
            current_app: None,
            thumbs: Vec::new(),
            surf_w_dip: 240.0,
            surf_h_dip: 172.0,
            anchor_bar_idx: 0,
            anchor_icon_x_px: 0,
            anchor_bar_edge_y_px: 0,
            anchor_mon: None,
            last_bar_pos: BarPosition::Bottom,
            open_spring: UiSpring::new(0.0),
        })
    }

    pub fn hwnd(&self) -> Option<HWND> {
        (!self.hwnd.0.is_null()).then_some(self.hwnd)
    }

    pub fn is_open(&self) -> bool {
        self.visible
    }

    pub fn is_animating(&self) -> bool {
        self.visible && !self.open_spring.is_settled()
    }

    pub fn tick_and_render(
        &mut self,
        dt: f32,
        gfx: &GraphicsCore,
        core: &BloodCore,
        cfg: &HostConfig,
    ) {
        if !self.visible {
            return;
        }
        let (k, c) = cfg.effective_spring_params();
        self.open_spring.set_params(k, c);
        self.open_spring.step(dt);
        let _ = self.render(gfx, core, cfg);
        self.update_thumbnail_opacity();
    }

    pub fn snap_open_for_cli(&mut self, gfx: &GraphicsCore, core: &BloodCore, cfg: &HostConfig) {
        self.open_spring.snap(1.0);
        let _ = self.render(gfx, core, cfg);
        self.update_thumbnail_opacity();
    }

    fn update_thumbnail_opacity(&self) {
        let op = ((self.open_spring.position.clamp(0.0, 1.0) * 1.15).clamp(0.0, 1.0) * 255.0)
            .round() as u8;
        for th in &self.thumbs {
            if th.handle != 0 {
                let props = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_OPACITY,
                    opacity: op,
                    ..Default::default()
                };
                unsafe {
                    let _ = DwmUpdateThumbnailProperties(th.handle, &props);
                }
            }
        }
    }

    pub fn is_mouse_inside(&self) -> bool {
        self.visible && self.state.mouse_inside
    }

    pub fn current_app_id(&self) -> Option<u32> {
        self.current_app.as_ref().map(|a| a.id)
    }

    pub fn drain_events(&mut self) -> Vec<PreviewEvent> {
        self.state.events.drain(..).collect()
    }

    pub fn close(&mut self) {
        self.clear_thumbnails();
        self.visible = false;
        self.open_spring.snap(0.0);
        self.current_app = None;
        self.state.mouse_inside = false;
        self.state.hover_dip = None;
        self.state.cards.clear();
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    fn clear_thumbnails(&mut self) {
        for th in self.thumbs.drain(..) {
            if th.handle != 0 {
                unsafe {
                    let _ = DwmUnregisterThumbnail(th.handle);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show_for_app(
        &mut self,
        gfx: &GraphicsCore,
        core: &BloodCore,
        cfg: &HostConfig,
        mon: &MonitorInfo,
        bar_pos: BarPosition,
        bar_idx: usize,
        anchor_primary_px: i32,
        anchor_edge_px: i32,
        app: AppEntry,
    ) {
        if !app.is_running || app.windows.is_empty() {
            self.close();
            return;
        }
        self.anchor_bar_idx = bar_idx;
        self.anchor_icon_x_px = anchor_primary_px;
        self.anchor_bar_edge_y_px = anchor_edge_px;
        self.anchor_mon = Some(mon.clone());
        self.last_bar_pos = bar_pos;

        let count = app.windows.len().min(MAX_PREVIEW_CARDS);
        let scale = mon.dpi_scale();
        self.state.dpi = mon.dpi;

        let max_w_dip = ((mon.work_width_dip() - 88.0).max(CARD_W + OUTER_PAD * 2.0)).min(1140.0);
        let ideal_w = OUTER_PAD * 2.0 + (count as f32) * CARD_W + ((count.saturating_sub(1)) as f32) * CARD_GAP;
        let surf_w_dip = ideal_w.min(max_w_dip);
        let surf_h_dip = OUTER_PAD * 2.0 + CARD_H;
        self.surf_w_dip = surf_w_dip;
        self.surf_h_dip = surf_h_dip;

        let w_px = (surf_w_dip * scale).round().max(1.0) as i32;
        let h_px = (surf_h_dip * scale).round().max(1.0) as i32;

        let gap_px = (8.0 * scale).round() as i32;
        let (x_px, y_px) = match bar_pos {
            BarPosition::Bottom => (
                (anchor_primary_px - w_px / 2).clamp(
                    mon.rc_work.left + 8,
                    (mon.rc_work.right - w_px - 8).max(mon.rc_work.left + 8),
                ),
                (anchor_edge_px - gap_px - h_px).max(mon.rc_work.top + 8),
            ),
            BarPosition::Top => (
                (anchor_primary_px - w_px / 2).clamp(
                    mon.rc_work.left + 8,
                    (mon.rc_work.right - w_px - 8).max(mon.rc_work.left + 8),
                ),
                (anchor_edge_px + gap_px)
                    .min((mon.rc_work.bottom - h_px - 8).max(mon.rc_work.top + 8)),
            ),
            BarPosition::Left => (
                (anchor_edge_px + gap_px)
                    .min((mon.rc_work.right - w_px - 8).max(mon.rc_work.left + 8)),
                (anchor_primary_px - h_px / 2).clamp(
                    mon.rc_work.top + 8,
                    (mon.rc_work.bottom - h_px - 8).max(mon.rc_work.top + 8),
                ),
            ),
            BarPosition::Right => (
                (anchor_edge_px - gap_px - w_px).max(mon.rc_work.left + 8),
                (anchor_primary_px - h_px / 2).clamp(
                    mon.rc_work.top + 8,
                    (mon.rc_work.bottom - h_px - 8).max(mon.rc_work.top + 8),
                ),
            ),
        };

        let was_visible = self.visible;
        self.current_app = Some(app);
        self.visible = true;
        let (k, c) = cfg.effective_spring_params();
        self.open_spring.set_params(k, c);
        if !was_visible {
            self.open_spring.snap(0.0);
            self.open_spring.target = 1.0;
            self.open_spring.impulse(1.6);
            self.open_spring.step(1.0 / 120.0);
        } else {
            self.open_spring.target = 1.0;
        }

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x_px,
                y_px,
                w_px,
                h_px,
                SWP_NOACTIVATE,
            );
        }
        let _ = self.surface.resize(w_px as u32, h_px as u32, mon.dpi);
        let _ = self.render(gfx, core, cfg);
        self.sync_dwm_thumbnails();
        unsafe {
            let _ = ShowWindow(
                self.hwnd,
                windows::Win32::UI::WindowsAndMessaging::SW_SHOWNOACTIVATE,
            );
        }
    }

    pub fn render(
        &mut self,
        gfx: &GraphicsCore,
        core: &BloodCore,
        cfg: &HostConfig,
    ) -> windows::core::Result<()> {
        if !self.visible {
            return Ok(());
        }
        let Some(app) = self.current_app.clone() else {
            return Ok(());
        };
        if app.windows.is_empty() {
            self.close();
            return Ok(());
        }

        let mut palette = core.get_palette();
        let w = self.surf_w_dip;
        let h = self.surf_h_dip;
        let t_raw = self.open_spring.position.clamp(0.0, 1.0);
        let alpha = (t_raw * 1.45).clamp(0.0, 1.0);
        let content_alpha = ((t_raw - 0.14) / 0.86).clamp(0.0, 1.0);

        let outer = match self.last_bar_pos {
            BarPosition::Bottom => {
                let vh = (h * (0.28 + 0.72 * t_raw)).clamp(28.0, h);
                BsRect { x: 0.0, y: h - vh, w, h: vh, radius: 16.0 }
            }
            BarPosition::Top => {
                let vh = (h * (0.28 + 0.72 * t_raw)).clamp(28.0, h);
                BsRect { x: 0.0, y: 0.0, w, h: vh, radius: 16.0 }
            }
            BarPosition::Left => {
                let vw = (w * (0.30 + 0.70 * t_raw)).clamp(48.0, w);
                BsRect { x: 0.0, y: 0.0, w: vw, h, radius: 16.0 }
            }
            BarPosition::Right => {
                let vw = (w * (0.30 + 0.70 * t_raw)).clamp(48.0, w);
                BsRect { x: w - vw, y: 0.0, w: vw, h, radius: 16.0 }
            }
        };

        let live_blur = cfg.backdrop_blur && self.surface.has_live_blur();
        if live_blur && alpha > 0.02 {
            self.surface.set_backdrop_regions(&[BackdropRegion {
                x: outer.x,
                y: outer.y,
                w: outer.w,
                h: outer.h,
                radius: outer.radius,
                opacity: alpha,
            }]);
            let is_light = palette.panel_fill.r > 0.5 && palette.panel_fill.g > 0.5;
            palette.panel_fill.a =
                (palette.panel_fill.a * if is_light { 0.74 } else { 0.58 }).clamp(0.38, 0.74);
        } else {
            self.surface.set_backdrop_regions(&[]);
        }

        let icon_bmp = self.surface.get_or_load_icon(&app);
        let count = app.windows.len().min(MAX_PREVIEW_CARDS);
        let avail_w = w - OUTER_PAD * 2.0 - ((count.saturating_sub(1)) as f32) * CARD_GAP;
        let card_w = (avail_w / (count as f32)).min(CARD_W).max(140.0);
        let hover = self.state.hover_dip;
        let glow = cfg.border_glow.clamp(0.0, 1.0);
        let btn_style = cfg.button_style;

        let mut new_cards = Vec::with_capacity(count);

        unsafe {
            let ctx = &self.surface.d2d_ctx;
            ctx.BeginDraw();
            ctx.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            // Outer frosted glass shell
            let top_c = BsColor {
                r: (palette.panel_fill.r + 0.06).min(1.0),
                g: (palette.panel_fill.g + 0.06).min(1.0),
                b: (palette.panel_fill.b + 0.07).min(1.0),
                a: palette.panel_fill.a,
            };
            let stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: to_d2d(top_c, alpha),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: to_d2d(palette.panel_fill, alpha),
                },
            ];
            let scol = ID2D1RenderTarget::CreateGradientStopCollection(
                ctx,
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let bg_br = ctx.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: outer.x, y: outer.y },
                    endPoint: D2D_POINT_2F { x: outer.x, y: outer.y + outer.h },
                },
                None,
                &scol,
            )?;
            ctx.FillRoundedRectangle(&to_rounded(outer), &bg_br);

            let rim_br = ctx.CreateSolidColorBrush(
                &to_d2d(palette.accent, alpha * (0.35 + glow * 0.40).clamp(0.25, 0.85)),
                None,
            )?;
            ctx.DrawRoundedRectangle(
                &to_rounded(BsRect {
                    x: outer.x + 0.5,
                    y: outer.y + 0.5,
                    w: (outer.w - 1.0).max(1.0),
                    h: (outer.h - 1.0).max(1.0),
                    radius: (outer.radius - 0.5).max(1.0),
                }),
                &rim_br,
                1.0,
                None,
            );

            ctx.PushAxisAlignedClip(&to_rect(outer), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

            let text_pri = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, content_alpha), None)?;
            let text_sec = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, content_alpha), None)?;
            let white = ctx.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: content_alpha,
                },
                None,
            )?;

            for (idx, win) in app.windows.iter().take(count).enumerate() {
                let cx = OUTER_PAD + (idx as f32) * (card_w + CARD_GAP);
                let cy = OUTER_PAD;
                let card_r = BsRect {
                    x: cx,
                    y: cy,
                    w: card_w,
                    h: CARD_H,
                    radius: button_radius_for(btn_style, 11.0, 26.0),
                };
                let close_r = BsRect {
                    x: card_r.x + card_r.w - 23.0,
                    y: card_r.y + 4.5,
                    w: 19.0,
                    h: 19.0,
                    radius: button_radius_for(btn_style, 6.0, 19.0),
                };
                let thumb_r = BsRect {
                    x: card_r.x + 6.0,
                    y: card_r.y + HEADER_H,
                    w: card_r.w - 12.0,
                    h: card_r.h - HEADER_H - 6.0,
                    radius: 8.0,
                };

                let card_hov = hover
                    .map(|(hx, hy)| rect_contains(card_r, hx, hy))
                    .unwrap_or(false);
                let close_hov = hover
                    .map(|(hx, hy)| rect_contains(close_r, hx, hy))
                    .unwrap_or(false);

                let cbg = ctx.CreateSolidColorBrush(
                    &to_d2d(
                        if card_hov || win.is_active {
                            palette.accent
                        } else {
                            palette.text_primary
                        },
                        if card_hov {
                            0.18
                        } else if win.is_active {
                            0.11
                        } else {
                            0.05
                        },
                    ),
                    None,
                )?;
                ctx.FillRoundedRectangle(&to_rounded(card_r), &cbg);

                let crim = ctx.CreateSolidColorBrush(
                    &to_d2d(
                        if card_hov || win.is_active {
                            palette.accent
                        } else {
                            palette.glass_border
                        },
                        if card_hov {
                            0.90
                        } else if win.is_active {
                            0.62
                        } else {
                            0.35
                        },
                    ),
                    None,
                )?;
                ctx.DrawRoundedRectangle(&to_rounded(card_r), &crim, if card_hov { 1.2 } else { 0.85 }, None);

                // Card header: App icon + window title + active dot + inline × close
                let mut title_x = card_r.x + 8.0;
                if let Some(ref bmp) = icon_bmp {
                    ID2D1RenderTarget::DrawBitmap(
                        ctx,
                        bmp,
                        Some(&D2D_RECT_F {
                            left: card_r.x + 7.0,
                            top: card_r.y + 6.0,
                            right: card_r.x + 23.0,
                            bottom: card_r.y + 22.0,
                        }),
                        1.0,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                    title_x = card_r.x + 27.0;
                }
                if win.is_active {
                    let dot_br = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, 1.0), None)?;
                    ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: title_x + 3.0,
                                y: card_r.y + 14.0,
                            },
                            radiusX: 2.8,
                            radiusY: 2.8,
                        },
                        &dot_br,
                    );
                    title_x += 9.0;
                }

                let title_disp = if win.title.is_empty() {
                    app.short_name.clone()
                } else {
                    truncate_chars(&win.title, 22)
                };
                draw_text(
                    ctx,
                    &gfx.fonts.metric_lbl,
                    &title_disp,
                    D2D_RECT_F {
                        left: title_x,
                        top: card_r.y + 3.0,
                        right: close_r.x - 4.0,
                        bottom: card_r.y + HEADER_H - 2.0,
                    },
                    &text_pri,
                );

                let close_bg = ctx.CreateSolidColorBrush(
                    &to_d2d(
                        if close_hov {
                            palette.crit_color
                        } else {
                            palette.text_primary
                        },
                        if close_hov { 0.90 } else { 0.10 },
                    ),
                    None,
                )?;
                ctx.FillRoundedRectangle(&to_rounded(close_r), &close_bg);
                draw_text(
                    ctx,
                    &gfx.fonts.badge_small,
                    "×",
                    to_rect(close_r),
                    if close_hov { &white } else { &text_sec },
                );

                // Thumbnail stage backing (live DWM thumbnail composites right over this rect!)
                let stage_bg = ctx.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.04,
                        g: 0.05,
                        b: 0.07,
                        a: 0.55,
                    },
                    None,
                )?;
                ctx.FillRoundedRectangle(&to_rounded(thumb_r), &stage_bg);

                // Minimized fallback visual inside stage
                if win.is_minimized {
                    if let Some(ref bmp) = icon_bmp {
                        let isz = 32.0;
                        let ix = thumb_r.x + (thumb_r.w - isz) * 0.5;
                        let iy = thumb_r.y + (thumb_r.h - isz) * 0.5 - 8.0;
                        ID2D1RenderTarget::DrawBitmap(
                            ctx,
                            bmp,
                            Some(&D2D_RECT_F {
                                left: ix,
                                top: iy,
                                right: ix + isz,
                                bottom: iy + isz,
                            }),
                            0.92,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    }
                    draw_text(
                        ctx,
                        &gfx.fonts.badge_small,
                        "Minimized · Click to restore",
                        D2D_RECT_F {
                            left: thumb_r.x + 6.0,
                            top: thumb_r.y + thumb_r.h - 24.0,
                            right: thumb_r.x + thumb_r.w - 6.0,
                            bottom: thumb_r.y + thumb_r.h - 4.0,
                        },
                        &text_sec,
                    );
                }

                new_cards.push(CardHit {
                    hwnd: win.hwnd,
                    card_rect: card_r,
                    close_rect: close_r,
                    thumb_rect: thumb_r,
                });
            }

            ctx.PopAxisAlignedClip();
            ctx.EndDraw(None, None)?;
        }

        self.state.cards = new_cards;
        self.surface.present()
    }

    /// Registers / updates live hardware-composited Windows DWM thumbnails for every non-minimized card.
    pub fn sync_dwm_thumbnails(&mut self) {
        self.clear_thumbnails();
        if !self.visible {
            return;
        }
        let Some(ref app) = self.current_app else {
            return;
        };
        let scale = (self.state.dpi / 96.0).max(0.5);

        for (card, win) in self.state.cards.iter().zip(app.windows.iter()) {
            if win.is_minimized || win.hwnd == 0 {
                continue;
            }
            let src_hwnd = HWND(win.hwnd as *mut c_void);
            unsafe {
                if !IsWindow(src_hwnd).as_bool() {
                    continue;
                }
                let Ok(thumb_id) = DwmRegisterThumbnail(self.hwnd, src_hwnd) else {
                    continue;
                };

                // Preserve source window aspect ratio cleanly inside the thumbnail stage!
                let dst_l = (card.thumb_rect.x * scale).round() as i32;
                let dst_t = (card.thumb_rect.y * scale).round() as i32;
                let dst_r = ((card.thumb_rect.x + card.thumb_rect.w) * scale).round() as i32;
                let dst_b = ((card.thumb_rect.y + card.thumb_rect.h) * scale).round() as i32;
                let avail_w = (dst_r - dst_l).max(1) as f32;
                let avail_h = (dst_b - dst_t).max(1) as f32;

                let src_sz: SIZE = DwmQueryThumbnailSourceSize(thumb_id).unwrap_or(SIZE {
                    cx: avail_w as i32,
                    cy: avail_h as i32,
                });
                let fitted = if src_sz.cx > 0 && src_sz.cy > 0 {
                    let sw = src_sz.cx as f32;
                    let sh = src_sz.cy as f32;
                    let fit = (avail_w / sw).min(avail_h / sh);
                    let fw = (sw * fit).round() as i32;
                    let fh = (sh * fit).round() as i32;
                    let ox = dst_l + ((dst_r - dst_l - fw) / 2);
                    let oy = dst_t + ((dst_b - dst_t - fh) / 2);
                    RECT {
                        left: ox,
                        top: oy,
                        right: ox + fw.max(1),
                        bottom: oy + fh.max(1),
                    }
                } else {
                    RECT {
                        left: dst_l,
                        top: dst_t,
                        right: dst_r,
                        bottom: dst_b,
                    }
                };

                let init_op = ((self.open_spring.position.clamp(0.0, 1.0) * 1.15).clamp(0.0, 1.0)
                    * 255.0)
                    .round() as u8;
                let props = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_RECTDESTINATION
                        | DWM_TNP_VISIBLE
                        | DWM_TNP_OPACITY
                        | DWM_TNP_SOURCECLIENTAREAONLY,
                    rcDestination: fitted,
                    rcSource: RECT::default(),
                    opacity: init_op,
                    fVisible: BOOL(1),
                    fSourceClientAreaOnly: BOOL(0),
                };
                if DwmUpdateThumbnailProperties(thumb_id, &props).is_ok() {
                    self.thumbs.push(RegisteredThumb {
                        src_hwnd: win.hwnd,
                        handle: thumb_id,
                    });
                } else {
                    let _ = DwmUnregisterThumbnail(thumb_id);
                }
            }
        }
    }
}

impl Drop for WindowPreviewPopup {
    fn drop(&mut self) {
        self.clear_thumbnails();
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWL_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

unsafe extern "system" fn preview_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWL_USERDATA) as *mut PreviewWndState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;

    match msg {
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
            st.mouse_inside = true;
            let scale = (st.dpi / 96.0).max(0.5);
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            st.hover_dip = Some((x, y));
            st.wake_host();
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            st.tracking_mouse = false;
            st.mouse_inside = false;
            st.hover_dip = None;
            st.events.push_back(PreviewEvent::MouseLeft);
            st.wake_host();
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let scale = (st.dpi / 96.0).max(0.5);
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            for card in &st.cards {
                if rect_contains(card.close_rect, x, y) {
                    st.events.push_back(PreviewEvent::CloseWindow(card.hwnd));
                    st.wake_host();
                    return LRESULT(0);
                }
                if rect_contains(card.card_rect, x, y) {
                    st.events.push_back(PreviewEvent::FocusWindow(card.hwnd));
                    st.wake_host();
                    return LRESULT(0);
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
