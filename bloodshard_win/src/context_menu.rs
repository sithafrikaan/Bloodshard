//! Skinned BloodShard Frosted-Glass Context Menu for v0.07.
//!
//! Replaces the legacy white/grey Win32 `TrackPopupMenu` on right-click of the bar or any
//! App Dock icon with a native 26 px Windows 11 Gaussian-blurred frosted-glass menu matching
//! BloodShard's exact theme, accent glow, UI font, and button style.

#![allow(dead_code)]

use crate::apps::AppEntry;
use crate::compositor::{BackdropRegion, GraphicsCore, WindowSurface};
use crate::config::{BarPosition, HostConfig, UiSpring};
use crate::core_abi::{BloodCore, BsColor, BsRect};
use crate::monitors::MonitorInfo;
use crate::renderer::{
    button_radius_for, draw_text, rect_contains, to_d2d, to_rect, to_rounded, truncate_chars,
};
use std::collections::VecDeque;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1RenderTarget, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, PostMessageW,
    RegisterClassW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    GWL_USERDATA, HWND_TOPMOST, SW_HIDE, SW_SHOWNORMAL, WA_INACTIVE, WM_ACTIVATE,
    WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WNDCLASSW, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const CTX_MENU_CLASS: &str = "BloodShardContextMenu";
const WM_MOUSELEAVE: u32 = 0x02A3;

const MENU_W: f32 = 236.0;
const PAD: f32 = 7.0;
const HEADER_H: f32 = 32.0;
const ITEM_H: f32 = 28.0;
const SEP_H: f32 = 9.0;

#[derive(Debug, Clone)]
pub enum ContextMenuAction {
    DockPinToggle(AppEntry),
    DockMoveLeft(usize),
    DockMoveRight(usize),
    DockNewInstance(AppEntry),
    DockFitClearOfBar(AppEntry),
    DockCloseAll(AppEntry),
    OpenSearch(usize),
    OpenStudio,
    ToggleEditMode,
    ToggleTheme,
    OpenConfig,
    Quit,
}

#[derive(Debug, Clone)]
pub enum MenuEntry {
    Item {
        label: String,
        hint: String,
        danger: bool,
        action: ContextMenuAction,
    },
    Separator,
}

struct MenuWndState {
    host_hwnd: HWND,
    notify_msg: u32,
    dpi: f32,
    hovered_idx: Option<usize>,
    tracking_mouse: bool,
    item_rects: Vec<(usize, BsRect)>,
    items: Vec<MenuEntry>,
    selected_action: VecDeque<ContextMenuAction>,
    dismiss_requested: bool,
}

impl MenuWndState {
    fn wake_host(&self) {
        if !self.host_hwnd.0.is_null() {
            unsafe {
                let _ = PostMessageW(self.host_hwnd, self.notify_msg, WPARAM(0), LPARAM(0));
            }
        }
    }

    fn selectable_indices(&self) -> Vec<usize> {
        self.items
            .iter()
            .enumerate()
            .filter_map(|(i, e)| matches!(e, MenuEntry::Item { .. }).then_some(i))
            .collect()
    }
}

pub struct GlassContextMenu {
    hwnd: HWND,
    surface: WindowSurface,
    state: Box<MenuWndState>,
    visible: bool,
    header_app: Option<AppEntry>,
    surf_h_dip: f32,
    open_spring: UiSpring,
    bar_pos: BarPosition,
}

impl GlassContextMenu {
    pub fn new(
        gfx: &GraphicsCore,
        host_hwnd: HWND,
        notify_msg: u32,
    ) -> windows::core::Result<Self> {
        let hinstance = unsafe { GetModuleHandleW(None)? };
        let cls = HSTRING::from(CTX_MENU_CLASS);
        unsafe {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(menu_wnd_proc),
                hInstance: hinstance.into(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            });
        }

        let ex_style = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP;
        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                -3000,
                -3000,
                MENU_W as i32,
                220,
                HWND::default(),
                None,
                hinstance,
                None,
            )?
        };

        let surface = gfx.create_surface(hwnd, MENU_W as u32, 220, 96.0)?;
        let mut state = Box::new(MenuWndState {
            host_hwnd,
            notify_msg,
            dpi: 96.0,
            hovered_idx: None,
            tracking_mouse: false,
            item_rects: Vec::new(),
            items: Vec::new(),
            selected_action: VecDeque::new(),
            dismiss_requested: false,
        });
        unsafe {
            SetWindowLongPtrW(
                hwnd,
                GWL_USERDATA,
                (&mut *state as *mut MenuWndState) as isize,
            );
        }

        Ok(Self {
            hwnd,
            surface,
            state,
            visible: false,
            header_app: None,
            surf_h_dip: 220.0,
            open_spring: UiSpring::new(0.0),
            bar_pos: BarPosition::Bottom,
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
    }

    pub fn close(&mut self) {
        self.visible = false;
        self.open_spring.snap(0.0);
        self.header_app = None;
        self.state.hovered_idx = None;
        self.state.dismiss_requested = false;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn drain_actions(&mut self) -> Vec<ContextMenuAction> {
        if self.state.dismiss_requested {
            self.close();
        }
        let acts: Vec<ContextMenuAction> = self.state.selected_action.drain(..).collect();
        if !acts.is_empty() {
            self.close();
        }
        acts
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_at(
        &mut self,
        gfx: &GraphicsCore,
        core: &BloodCore,
        cfg: &HostConfig,
        mon: &MonitorInfo,
        bar_pos: BarPosition,
        cursor_px: POINT,
        anchor_bar_edge_px: i32,
        header_app: Option<AppEntry>,
        items: Vec<MenuEntry>,
    ) {
        self.header_app = header_app;
        self.state.items = items;
        self.state.hovered_idx = None;
        self.state.dismiss_requested = false;
        self.state.selected_action.clear();
        self.state.dpi = mon.dpi;

        let mut h = PAD * 2.0;
        if self.header_app.is_some() {
            h += HEADER_H + 5.0;
        }
        for item in &self.state.items {
            match item {
                MenuEntry::Item { .. } => h += ITEM_H,
                MenuEntry::Separator => h += SEP_H,
            }
        }
        self.surf_h_dip = h.max(60.0);

        let scale = mon.dpi_scale();
        let w_px = (MENU_W * scale).round() as i32;
        let h_px = (self.surf_h_dip * scale).round() as i32;
        let gap_px = (10.0 * scale).round() as i32;

        // Position cleanly outward from the bar edge (above Bottom, below Top, right of Left, left of Right!)
        let (x_px, y_px) = match bar_pos {
            BarPosition::Bottom => (
                (cursor_px.x - w_px / 2).clamp(
                    mon.rc_work.left + 8,
                    (mon.rc_work.right - w_px - 8).max(mon.rc_work.left + 8),
                ),
                (anchor_bar_edge_px - gap_px - h_px).max(mon.rc_work.top + 8),
            ),
            BarPosition::Top => (
                (cursor_px.x - w_px / 2).clamp(
                    mon.rc_work.left + 8,
                    (mon.rc_work.right - w_px - 8).max(mon.rc_work.left + 8),
                ),
                (anchor_bar_edge_px + gap_px)
                    .min((mon.rc_work.bottom - h_px - 8).max(mon.rc_work.top + 8)),
            ),
            BarPosition::Left => (
                (anchor_bar_edge_px + gap_px)
                    .min((mon.rc_work.right - w_px - 8).max(mon.rc_work.left + 8)),
                (cursor_px.y - h_px / 2).clamp(
                    mon.rc_work.top + 8,
                    (mon.rc_work.bottom - h_px - 8).max(mon.rc_work.top + 8),
                ),
            ),
            BarPosition::Right => (
                (anchor_bar_edge_px - gap_px - w_px).max(mon.rc_work.left + 8),
                (cursor_px.y - h_px / 2).clamp(
                    mon.rc_work.top + 8,
                    (mon.rc_work.bottom - h_px - 8).max(mon.rc_work.top + 8),
                ),
            ),
        };

        self.visible = true;
        self.bar_pos = bar_pos;
        let (k, c) = cfg.effective_spring_params();
        self.open_spring.set_params(k, c);
        self.open_spring.snap(0.0);
        self.open_spring.target = 1.0;
        self.open_spring.impulse(1.8);
        self.open_spring.step(1.0 / 120.0);

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x_px,
                y_px,
                w_px,
                h_px,
                windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
            );
        }
        let _ = self.surface.resize(w_px as u32, h_px as u32, mon.dpi);
        let _ = self.render(gfx, core, cfg);
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
        }
    }

    pub fn snap_open_for_cli(&mut self, gfx: &GraphicsCore, core: &BloodCore, cfg: &HostConfig) {
        self.open_spring.snap(1.0);
        let _ = self.render(gfx, core, cfg);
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
        let mut palette = core.get_palette();
        let w = MENU_W;
        let h = self.surf_h_dip;
        let t_raw = self.open_spring.position.clamp(0.0, 1.0);
        let alpha = (t_raw * 1.45).clamp(0.0, 1.0);
        let content_alpha = ((t_raw - 0.14) / 0.86).clamp(0.0, 1.0);

        // Smooth GPU spring unfold directly outward from the bar edge (same feel as Central Pill!)
        let outer = match self.bar_pos {
            BarPosition::Bottom => {
                let vh = (h * (0.22 + 0.78 * t_raw)).clamp(24.0, h);
                BsRect { x: 0.0, y: h - vh, w, h: vh, radius: 14.0 }
            }
            BarPosition::Top => {
                let vh = (h * (0.22 + 0.78 * t_raw)).clamp(24.0, h);
                BsRect { x: 0.0, y: 0.0, w, h: vh, radius: 14.0 }
            }
            BarPosition::Left => {
                let vw = (w * (0.28 + 0.72 * t_raw)).clamp(36.0, w);
                BsRect { x: 0.0, y: 0.0, w: vw, h, radius: 14.0 }
            }
            BarPosition::Right => {
                let vw = (w * (0.28 + 0.72 * t_raw)).clamp(36.0, w);
                BsRect { x: w - vw, y: 0.0, w: vw, h, radius: 14.0 }
            }
        };
        let slide_y = (1.0 - t_raw) * match self.bar_pos {
            BarPosition::Bottom => 10.0,
            BarPosition::Top => -10.0,
            _ => 0.0,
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
                (palette.panel_fill.a * if is_light { 0.78 } else { 0.62 }).clamp(0.42, 0.78);
        } else {
            self.surface.set_backdrop_regions(&[]);
        }

        let header_bmp = self
            .header_app
            .as_ref()
            .and_then(|app| self.surface.get_or_load_icon(app));
        let glow = cfg.border_glow.clamp(0.0, 1.0);
        let btn_style = cfg.button_style;
        let hovered = self.state.hovered_idx;
        let mut new_rects = Vec::new();

        unsafe {
            let ctx = &self.surface.d2d_ctx;
            ctx.BeginDraw();
            ctx.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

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
            let sep_br = ctx.CreateSolidColorBrush(&to_d2d(palette.glass_border, content_alpha * 0.36), None)?;

            let mut y = PAD + slide_y;

            // Optional frosted App Header row
            if let Some(ref app) = self.header_app {
                let mut tx = PAD + 6.0;
                if let Some(ref bmp) = header_bmp {
                    ID2D1RenderTarget::DrawBitmap(
                        ctx,
                        bmp,
                        Some(&D2D_RECT_F {
                            left: PAD + 6.0,
                            top: y + 6.0,
                            right: PAD + 24.0,
                            bottom: y + 24.0,
                        }),
                        1.0,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                    tx = PAD + 30.0;
                }
                draw_text(
                    ctx,
                    &gfx.fonts.panel_title,
                    &truncate_chars(&app.short_name, 16),
                    D2D_RECT_F {
                        left: tx,
                        top: y + 4.0,
                        right: w - PAD - 56.0,
                        bottom: y + HEADER_H - 4.0,
                    },
                    &text_pri,
                );
                if app.windows.len() > 1 {
                    let badge = format!("{} wins", app.windows.len());
                    draw_text(
                        ctx,
                        &gfx.fonts.metric_lbl,
                        &badge,
                        D2D_RECT_F {
                            left: w - PAD - 56.0,
                            top: y + 6.0,
                            right: w - PAD - 6.0,
                            bottom: y + HEADER_H - 6.0,
                        },
                        &text_sec,
                    );
                }
                y += HEADER_H;
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: PAD + 6.0,
                        y: y + 2.0,
                    },
                    D2D_POINT_2F {
                        x: w - PAD - 6.0,
                        y: y + 2.0,
                    },
                    &sep_br,
                    0.8,
                    None,
                );
                y += 5.0;
            }

            for (idx, entry) in self.state.items.iter().enumerate() {
                match entry {
                    MenuEntry::Separator => {
                        ctx.DrawLine(
                            D2D_POINT_2F {
                                x: PAD + 6.0,
                                y: y + SEP_H * 0.5,
                            },
                            D2D_POINT_2F {
                                x: w - PAD - 6.0,
                                y: y + SEP_H * 0.5,
                            },
                            &sep_br,
                            0.8,
                            None,
                        );
                        y += SEP_H;
                    }
                    MenuEntry::Item {
                        label,
                        hint,
                        danger,
                        ..
                    } => {
                        let row_r = BsRect {
                            x: PAD,
                            y,
                            w: w - PAD * 2.0,
                            h: ITEM_H,
                            radius: button_radius_for(btn_style, 8.0, ITEM_H),
                        };
                        let is_hov = hovered == Some(idx);
                        if is_hov {
                            let hcol = if *danger {
                                palette.crit_color
                            } else {
                                palette.accent
                            };
                            let hbg = ctx.CreateSolidColorBrush(&to_d2d(hcol, 0.86), None)?;
                            ctx.FillRoundedRectangle(&to_rounded(row_r), &hbg);
                        }

                        let lbl_br = if is_hov {
                            &white
                        } else if *danger {
                            &text_pri
                        } else {
                            &text_pri
                        };
                        let right_lim = if hint.is_empty() {
                            row_r.x + row_r.w - 10.0
                        } else {
                            row_r.x + row_r.w - 64.0
                        };
                        draw_text(
                            ctx,
                            &gfx.fonts.panel_body,
                            label,
                            D2D_RECT_F {
                                left: row_r.x + 10.0,
                                top: row_r.y,
                                right: right_lim,
                                bottom: row_r.y + row_r.h,
                            },
                            lbl_br,
                        );
                        if !hint.is_empty() {
                            draw_text(
                                ctx,
                                &gfx.fonts.metric_lbl,
                                hint,
                                D2D_RECT_F {
                                    left: right_lim,
                                    top: row_r.y,
                                    right: row_r.x + row_r.w - 8.0,
                                    bottom: row_r.y + row_r.h,
                                },
                                if is_hov { &white } else { &text_sec },
                            );
                        }
                        new_rects.push((idx, row_r));
                        y += ITEM_H;
                    }
                }
            }

            ctx.PopAxisAlignedClip();
            ctx.EndDraw(None, None)?;
        }

        self.state.item_rects = new_rects;
        self.surface.present()
    }
}

impl Drop for GlassContextMenu {
    fn drop(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWL_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

unsafe extern "system" fn menu_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWL_USERDATA) as *mut MenuWndState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;

    match msg {
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                st.dismiss_requested = true;
                st.wake_host();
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
            let scale = (st.dpi / 96.0).max(0.5);
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            let next = st
                .item_rects
                .iter()
                .find(|(_, r)| rect_contains(*r, x, y))
                .map(|(idx, _)| *idx);
            if next != st.hovered_idx {
                st.hovered_idx = next;
                st.wake_host();
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            st.tracking_mouse = false;
            if st.hovered_idx.is_some() {
                st.hovered_idx = None;
                st.wake_host();
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let scale = (st.dpi / 96.0).max(0.5);
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
            if let Some((idx, _)) = st.item_rects.iter().find(|(_, r)| rect_contains(*r, x, y)) {
                if let Some(MenuEntry::Item { action, .. }) = st.items.get(*idx) {
                    st.selected_action.push_back(action.clone());
                    st.wake_host();
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            match wparam.0 as u16 {
                x if x == VK_ESCAPE.0 => {
                    st.dismiss_requested = true;
                    st.wake_host();
                }
                x if x == VK_DOWN.0 => {
                    let sel = st.selectable_indices();
                    if !sel.is_empty() {
                        let next_pos = st
                            .hovered_idx
                            .and_then(|cur| sel.iter().position(|&v| v == cur))
                            .map(|p| (p + 1) % sel.len())
                            .unwrap_or(0);
                        st.hovered_idx = Some(sel[next_pos]);
                        st.wake_host();
                    }
                }
                x if x == VK_UP.0 => {
                    let sel = st.selectable_indices();
                    if !sel.is_empty() {
                        let next_pos = st
                            .hovered_idx
                            .and_then(|cur| sel.iter().position(|&v| v == cur))
                            .map(|p| (p + sel.len() - 1) % sel.len())
                            .unwrap_or(sel.len() - 1);
                        st.hovered_idx = Some(sel[next_pos]);
                        st.wake_host();
                    }
                }
                x if x == VK_RETURN.0 => {
                    if let Some(idx) = st.hovered_idx {
                        if let Some(MenuEntry::Item { action, .. }) = st.items.get(idx) {
                            st.selected_action.push_back(action.clone());
                            st.wake_host();
                        }
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
