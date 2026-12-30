//! BloodShard v1.1 Frosted-Glass UI Renderers:
//! - Dedicated `Controls` Shard (Quick Settings bar capsule) + Smooth-inspired Control Center Flyout
//! - Upgraded Taller Central Pill "Expanded Command Hub" with live GSMTC Album Artwork Hero,
//!   Sound Suite | Stash | To-Do tabs, and Docked 7-Day Week Strip & Google Calendar Schedule!

use crate::calendar_hub::{week_strip_dates, CalDate};
use crate::compositor::TextFormats;
use crate::config::{
    BarPosition, ThemeMode, APP_VERSION, CONTROLS_SLIDER2_BRIGHTNESS,
    CONTROLS_SLIDER2_OLED_DIMMER, POWER_ICON_BOLT, POWER_ICON_MINIMAL, POWER_ICON_RING,
};
use crate::core_abi::{BsColor, BsPalette, BsPillRender, BsRect, BsShardRender, BsSurfaceBounds};
use crate::quick_settings::{NetConnKind, QuickSettingsSnapshot};
use crate::renderer::{
    button_radius_for, draw_glass_shard, draw_text, rect_contains, to_d2d, to_rect, to_rounded,
    truncate_chars, BarHitMap, FrameContext, HomeHitAction, HomePanelTab, SliderHit,
};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap1, ID2D1DeviceContext, ID2D1RenderTarget, ID2D1SolidColorBrush,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_ELLIPSE,
};

pub const BS_SHARD_CONTROLS: u32 = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillInputFocus {
    None,
    CalendarQuickAdd,
    TodoQuickAdd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerMenuAction {
    Lock,
    Sleep,
    SignOut,
    Restart,
    ShutDown,
    QuitBloodShard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlsSliderKind {
    MasterVolume,
    OledDimmerOpacity,
    MonitorBrightness,
}

#[derive(Debug, Clone)]
pub enum ControlsHitAction {
    OpenNetwork,
    OpenBluetooth,
    ToggleAudioList,
    SwitchAudioDevice(String),
    CyclePowerPlan,
    ToggleMasterMute,
    ToggleTheme,
    ToggleOledDimmer,
    CaptureSnip,
    ColorPicker,
    OpenNightLight,
    ToggleMicMute,
    ToggleSoloComms,
    OpenDisplayCast,
    LockPc,
    OpenStudio,
    SleepPc,
}

#[derive(Debug, Clone)]
pub struct ControlsSliderHit {
    pub rect: BsRect,
    pub kind: ControlsSliderKind,
}

/// Computes the Controls Quick-Settings flyout rect unfolding smoothly out of the Controls shard.
pub fn compute_controls_popover_rect(
    bounds: &BsSurfaceBounds,
    controls_rect: &BsRect,
    has_second_slider: bool,
    audio_list_open: bool,
    audio_dev_count: usize,
    pos: BarPosition,
    open_t: f32,
) -> BsRect {
    let t = open_t.clamp(0.0, 1.0);
    let extra_audio = if audio_list_open {
        (audio_dev_count.clamp(1, 4) as f32) * 28.0 + 14.0
    } else {
        0.0
    };
    let extra_slider2 = if has_second_slider { 42.0 } else { 0.0 };
    let target_w = 342.0f32.min((bounds.surface_width - 16.0).max(280.0));
    let target_h = (350.0 + extra_slider2 + extra_audio)
        .min((bounds.surface_height - bounds.bar_height - 16.0).max(260.0));

    let gap = 10.0 * t;
    if pos.is_vertical() {
        let max_w = target_w.min((bounds.surface_width - controls_rect.w - 28.0).max(260.0));
        let max_h = target_h.min((bounds.surface_height - 16.0).max(240.0));
        let cur_w = controls_rect.w.min(max_w) + (max_w - controls_rect.w.min(max_w)) * t;
        let cur_h = controls_rect.h.min(max_h) + (max_h - controls_rect.h.min(max_h)) * t;
        let x = match pos {
            BarPosition::Left => (controls_rect.x + controls_rect.w + gap)
                .min((bounds.surface_width - cur_w - 6.0).max(6.0)),
            _ => (controls_rect.x - gap - cur_w).max(6.0),
        };
        let cy = controls_rect.y + controls_rect.h * 0.5;
        let y = (cy - cur_h * 0.5).clamp(8.0, (bounds.surface_height - cur_h - 8.0).max(8.0));
        return BsRect {
            x,
            y,
            w: cur_w,
            h: cur_h,
            radius: 18.0,
        };
    }

    let start_w = controls_rect.w.clamp(68.0, target_w);
    let start_h = 40.0f32.min(target_h);
    let w = start_w + (target_w - start_w) * t;
    let h = start_h + (target_h - start_h) * t;
    // Right-align the Controls flyout cleanly with the Controls shard's right edge so it never hangs
    // awkwardly past the end of the floating bar (just like native Control Center!).
    let right_anchor = controls_rect.x + controls_rect.w;
    let x = (right_anchor - w).clamp(10.0, (bounds.surface_width - w - 10.0).max(10.0));
    let y = match pos {
        BarPosition::Top => (controls_rect.y + controls_rect.h + gap)
            .min((bounds.surface_height - h - 6.0).max(6.0)),
        _ => (controls_rect.y - gap - h).max(8.0),
    };
    BsRect {
        x,
        y,
        w,
        h,
        radius: 18.0,
    }
}

/// Draws crisp vector icons (Network + Volume + Quick Sliders) inside the Controls bar shard.
#[allow(clippy::too_many_arguments)]
pub unsafe fn draw_controls_shard_contents(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    palette: &BsPalette,
    rect: &BsRect,
    qs: &QuickSettingsSnapshot,
    vol_muted: bool,
    is_open: bool,
    is_vertical: bool,
    alpha: f32,
) -> windows::core::Result<()> {
    let fg = if is_open {
        palette.accent
    } else {
        palette.text_primary
    };
    let fg_c = to_d2d(fg, alpha);
    let acc_c = to_d2d(palette.accent, alpha);
    let crit_c = to_d2d(palette.crit_color, alpha);

    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;

    let (p1, p2, p3) = if is_vertical {
        ((cx, cy - 16.0), (cx, cy), (cx, cy + 16.0))
    } else {
        ((cx - 24.0, cy), (cx, cy), (cx + 24.0, cy))
    };

    // 1. Network glyph (Ethernet plug or Wi-Fi arcs)
    let net_c = match qs.net_kind {
        NetConnKind::Offline => crit_c,
        _ => {
            if is_open {
                acc_c
            } else {
                fg_c
            }
        }
    };
    solid_brush.SetColor(&net_c);
    match qs.net_kind {
        NetConnKind::Wifi => {
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: p1.0,
                        y: p1.1 + 4.5,
                    },
                    radiusX: 1.8,
                    radiusY: 1.8,
                },
                solid_brush,
            );
            for (r, dy) in [(4.5f32, 1.5f32), (8.0f32, -1.5f32)] {
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: p1.0 - r * 0.72,
                        y: p1.1 + dy,
                    },
                    D2D_POINT_2F {
                        x: p1.0,
                        y: p1.1 + dy - 2.3,
                    },
                    solid_brush,
                    1.5,
                    None,
                );
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: p1.0,
                        y: p1.1 + dy - 2.3,
                    },
                    D2D_POINT_2F {
                        x: p1.0 + r * 0.72,
                        y: p1.1 + dy,
                    },
                    solid_brush,
                    1.5,
                    None,
                );
            }
        }
        _ => {
            // Crisp Ethernet / LAN port icon
            let box_r = BsRect {
                x: p1.0 - 6.5,
                y: p1.1 - 5.0,
                w: 13.0,
                h: 9.0,
                radius: 2.2,
            };
            ctx.DrawRoundedRectangle(&to_rounded(box_r), solid_brush, 1.4, None);
            ctx.DrawLine(
                D2D_POINT_2F {
                    x: p1.0,
                    y: p1.1 + 4.0,
                },
                D2D_POINT_2F {
                    x: p1.0,
                    y: p1.1 + 7.2,
                },
                solid_brush,
                1.5,
                None,
            );
            ctx.DrawLine(
                D2D_POINT_2F {
                    x: p1.0 - 4.5,
                    y: p1.1 + 7.2,
                },
                D2D_POINT_2F {
                    x: p1.0 + 4.5,
                    y: p1.1 + 7.2,
                },
                solid_brush,
                1.5,
                None,
            );
        }
    }

    // 2. Speaker / Volume glyph
    solid_brush.SetColor(&if vol_muted { crit_c } else { fg_c });
    let spk = BsRect {
        x: p2.0 - 6.0,
        y: p2.1 - 3.0,
        w: 4.5,
        h: 6.0,
        radius: 1.0,
    };
    ctx.FillRoundedRectangle(&to_rounded(spk), solid_brush);
    ctx.DrawLine(
        D2D_POINT_2F {
            x: p2.0 - 1.5,
            y: p2.1 - 3.0,
        },
        D2D_POINT_2F {
            x: p2.0 + 2.5,
            y: p2.1 - 6.0,
        },
        solid_brush,
        1.5,
        None,
    );
    ctx.DrawLine(
        D2D_POINT_2F {
            x: p2.0 + 2.5,
            y: p2.1 - 6.0,
        },
        D2D_POINT_2F {
            x: p2.0 + 2.5,
            y: p2.1 + 6.0,
        },
        solid_brush,
        1.5,
        None,
    );
    ctx.DrawLine(
        D2D_POINT_2F {
            x: p2.0 - 1.5,
            y: p2.1 + 3.0,
        },
        D2D_POINT_2F {
            x: p2.0 + 2.5,
            y: p2.1 + 6.0,
        },
        solid_brush,
        1.5,
        None,
    );
    if vol_muted {
        ctx.DrawLine(
            D2D_POINT_2F {
                x: p2.0 + 5.0,
                y: p2.1 - 3.0,
            },
            D2D_POINT_2F {
                x: p2.0 + 9.0,
                y: p2.1 + 3.0,
            },
            solid_brush,
            1.6,
            None,
        );
        ctx.DrawLine(
            D2D_POINT_2F {
                x: p2.0 + 9.0,
                y: p2.1 - 3.0,
            },
            D2D_POINT_2F {
                x: p2.0 + 5.0,
                y: p2.1 + 3.0,
            },
            solid_brush,
            1.6,
            None,
        );
    } else {
        ctx.DrawLine(
            D2D_POINT_2F {
                x: p2.0 + 5.5,
                y: p2.1 - 3.2,
            },
            D2D_POINT_2F {
                x: p2.0 + 5.5,
                y: p2.1 + 3.2,
            },
            solid_brush,
            1.5,
            None,
        );
        ctx.DrawLine(
            D2D_POINT_2F {
                x: p2.0 + 8.5,
                y: p2.1 - 5.2,
            },
            D2D_POINT_2F {
                x: p2.0 + 8.5,
                y: p2.1 + 5.2,
            },
            solid_brush,
            1.5,
            None,
        );
    }

    // 3. Control-center dual toggle sliders glyph
    solid_brush.SetColor(&if is_open { acc_c } else { fg_c });
    for (dy, knob_dx) in [(-3.5f32, 3.0f32), (3.5f32, -3.0f32)] {
        ctx.DrawLine(
            D2D_POINT_2F {
                x: p3.0 - 6.5,
                y: p3.1 + dy,
            },
            D2D_POINT_2F {
                x: p3.0 + 6.5,
                y: p3.1 + dy,
            },
            solid_brush,
            1.5,
            None,
        );
        ctx.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: p3.0 + knob_dx,
                    y: p3.1 + dy,
                },
                radiusX: 2.3,
                radiusY: 2.3,
            },
            solid_brush,
        );
    }

    Ok(())
}

/// Renders the Smooth-inspired Frosted-Glass Quick Settings Control Center Flyout!
#[allow(clippy::too_many_arguments)]
pub unsafe fn draw_controls_flyout(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    fonts: &TextFormats,
    palette: &BsPalette,
    r: &BsRect,
    fctx: &FrameContext<'_>,
    alpha: f32,
    glow_strength: f32,
    hit_map: &mut BarHitMap,
) -> windows::core::Result<()> {
    let shard = BsShardRender {
        rect: *r,
        fill: palette.panel_fill,
        border: palette.glass_border,
        opacity: alpha,
        elevation: 0.95,
        hover_t: 0.0,
        visible: 1,
        hovered: 0,
        active: 1,
        _pad0: 0,
    };
    draw_glass_shard(ctx, solid_brush, palette, &shard, alpha, true, glow_strength)?;

    if fctx.controls_pop_t < 0.25 {
        return Ok(());
    }
    let ca = ((fctx.controls_pop_t - 0.25) / 0.75 * alpha).clamp(0.0, 1.0);
    let hover = fctx.hover_dip;
    let btn_style = fctx.cfg.button_style;

    let text_pri = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, ca), None)?;
    let text_sec = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, ca), None)?;
    let white_br = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: ca,
        },
        None,
    )?;

    let pad = 12.0;
    let inner_x = r.x + pad;
    let inner_w = r.w - pad * 2.0;
    let mut y = r.y + pad;

    // 1. 2×2 Hero Control Tiles (Network | Bluetooth / Sound Output | Power Plan)
    let gap = 8.0;
    let tile_w = (inner_w - gap) * 0.5;
    let tile_h = 52.0;
    let qs = fctx.quick_settings;

    let active_dev = fctx
        .audio
        .devices
        .iter()
        .find(|d| d.is_default)
        .map(|d| d.name.as_str())
        .unwrap_or("Default Output");

    let net_title = match qs.net_kind {
        NetConnKind::Wifi => "Wi-Fi",
        NetConnKind::Ethernet => "Ethernet",
        NetConnKind::Offline => "Offline",
    };

    let net_sub = if qs.net_kind == NetConnKind::Ethernet
        && qs.net_label.to_ascii_lowercase().starts_with("ethernet")
    {
        format!("{} · Linked", qs.net_detail)
    } else {
        format!("{} · {}", truncate_chars(&qs.net_label, 9), qs.net_detail)
    };

    let hero_tiles: [(&str, &str, String, bool, ControlsHitAction); 4] = [
        (
            "NET",
            net_title,
            net_sub,
            qs.net_kind != NetConnKind::Offline,
            ControlsHitAction::OpenNetwork,
        ),
        (
            "BT",
            "Bluetooth",
            if qs.bt_available {
                "Ready · Settings".to_string()
            } else {
                "Open Settings".to_string()
            },
            qs.bt_available,
            ControlsHitAction::OpenBluetooth,
        ),
        (
            "SND",
            if fctx.controls_audio_list_open {
                "Sound ▾"
            } else {
                "Sound ▸"
            },
            truncate_chars(active_dev, 16),
            true,
            ControlsHitAction::ToggleAudioList,
        ),
        (
            "PWR",
            "Power Plan",
            qs.power_plan.label().to_string(),
            matches!(
                qs.power_plan,
                crate::quick_settings::PowerPlanKind::HighPerformance
                    | crate::quick_settings::PowerPlanKind::UltimatePerformance
            ),
            ControlsHitAction::CyclePowerPlan,
        ),
    ];

    for (idx, (badge, title, sub, active, act)) in hero_tiles.into_iter().enumerate() {
        let col = idx % 2;
        let row = idx / 2;
        let tr = BsRect {
            x: inner_x + (col as f32) * (tile_w + gap),
            y: y + (row as f32) * (tile_h + gap),
            w: tile_w,
            h: tile_h,
            radius: button_radius_for(btn_style, 13.0, tile_h),
        };
        let hov = hover.map(|(hx, hy)| rect_contains(tr, hx, hy)).unwrap_or(false);
        let bg = if hov {
            BsColor {
                r: palette.accent.r,
                g: palette.accent.g,
                b: palette.accent.b,
                a: 0.24,
            }
        } else {
            BsColor {
                r: palette.text_primary.r,
                g: palette.text_primary.g,
                b: palette.text_primary.b,
                a: 0.08,
            }
        };
        solid_brush.SetColor(&to_d2d(bg, ca));
        ctx.FillRoundedRectangle(&to_rounded(tr), solid_brush);
        solid_brush.SetColor(&to_d2d(
            if hov { palette.accent } else { palette.glass_border },
            ca * if hov { 0.72 } else { 0.34 },
        ));
        ctx.DrawRoundedRectangle(&to_rounded(tr), solid_brush, 0.9, None);

        // Circular accent badge on left
        let bcx = tr.x + 21.0;
        let bcy = tr.y + tr.h * 0.5;
        solid_brush.SetColor(&to_d2d(
            if active {
                palette.accent
            } else {
                palette.text_primary
            },
            ca * if active { 0.88 } else { 0.14 },
        ));
        ctx.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: bcx, y: bcy },
                radiusX: 14.0,
                radiusY: 14.0,
            },
            solid_brush,
        );
        draw_text(
            ctx,
            &fonts.badge_small,
            badge,
            D2D_RECT_F {
                left: bcx - 14.0,
                top: bcy - 10.0,
                right: bcx + 14.0,
                bottom: bcy + 10.0,
            },
            if active { &white_br } else { &text_pri },
        );

        draw_text(
            ctx,
            &fonts.button_lbl,
            title,
            D2D_RECT_F {
                left: tr.x + 41.0,
                top: tr.y + 8.0,
                right: tr.x + tr.w - 8.0,
                bottom: tr.y + 26.0,
            },
            &text_pri,
        );
        draw_text(
            ctx,
            &fonts.metric_lbl,
            &sub,
            D2D_RECT_F {
                left: tr.x + 41.0,
                top: tr.y + 26.0,
                right: tr.x + tr.w - 8.0,
                bottom: tr.y + 44.0,
            },
            &text_sec,
        );
        hit_map.controls_buttons.push((tr, act));
    }
    y += tile_h * 2.0 + gap + 10.0;

    // Optional inline 1-Click Audio Device Switcher (expands when clicking the Sound hero tile!)
    if fctx.controls_audio_list_open {
        let dev_count = fctx.audio.devices.len().min(4);
        let box_h = (dev_count.max(1) as f32) * 28.0 + 8.0;
        let box_r = BsRect {
            x: inner_x,
            y,
            w: inner_w,
            h: box_h,
            radius: 11.0,
        };
        solid_brush.SetColor(&to_d2d(palette.text_primary, ca * 0.05));
        ctx.FillRoundedRectangle(&to_rounded(box_r), solid_brush);
        let mut dy = y + 4.0;
        for dev in fctx.audio.devices.iter().take(4) {
            let dr = BsRect {
                x: inner_x + 4.0,
                y: dy,
                w: inner_w - 8.0,
                h: 24.0,
                radius: 7.5,
            };
            let hov = hover.map(|(hx, hy)| rect_contains(dr, hx, hy)).unwrap_or(false);
            if dev.is_default || hov {
                solid_brush.SetColor(&to_d2d(
                    palette.accent,
                    ca * if dev.is_default { 0.80 } else { 0.28 },
                ));
                ctx.FillRoundedRectangle(&to_rounded(dr), solid_brush);
            }
            let lbl = if dev.is_default {
                format!("● {}", truncate_chars(&dev.name, 34))
            } else {
                format!("○ {}", truncate_chars(&dev.name, 34))
            };
            draw_text(
                ctx,
                &fonts.metric_lbl,
                &lbl,
                D2D_RECT_F {
                    left: dr.x + 8.0,
                    top: dr.y,
                    right: dr.x + dr.w - 8.0,
                    bottom: dr.y + dr.h,
                },
                if dev.is_default { &white_br } else { &text_pri },
            );
            hit_map
                .controls_buttons
                .push((dr, ControlsHitAction::SwitchAudioDevice(dev.id.clone())));
            dy += 28.0;
        }
        y += box_h + 8.0;
    }

    // 2. Wide Tactile Master Volume Pill Slider (Smooth-style filled capsule track!)
    let mut draw_wide_slider = |sy: f32,
                                icon_lbl: &str,
                                pct_val: f32,
                                kind: ControlsSliderKind,
                                mute_act: Option<ControlsHitAction>|
     -> windows::core::Result<f32> {
        let track_r = BsRect {
            x: inner_x,
            y: sy,
            w: inner_w,
            h: 34.0,
            radius: 17.0,
        };
        solid_brush.SetColor(&to_d2d(palette.text_primary, ca * 0.09));
        ctx.FillRoundedRectangle(&to_rounded(track_r), solid_brush);

        let frac = pct_val.clamp(0.0, 1.0);
        let fill_w = (36.0 + (track_r.w - 36.0) * frac).clamp(36.0, track_r.w);
        let fill_r = BsRect {
            x: track_r.x,
            y: track_r.y,
            w: fill_w,
            h: track_r.h,
            radius: 17.0,
        };
        solid_brush.SetColor(&to_d2d(palette.accent, ca * 0.86));
        ctx.FillRoundedRectangle(&to_rounded(fill_r), solid_brush);

        let icon_r = BsRect {
            x: track_r.x + 2.0,
            y: track_r.y + 2.0,
            w: 32.0,
            h: 30.0,
            radius: 15.0,
        };
        draw_text(ctx, &fonts.badge_small, icon_lbl, to_rect(icon_r), &white_br);
        if let Some(ma) = mute_act {
            hit_map.controls_buttons.push((icon_r, ma));
        }

        draw_text(
            ctx,
            &fonts.badge_small,
            &format!("{:.0}%", frac * 100.0),
            D2D_RECT_F {
                left: track_r.x + track_r.w - 46.0,
                top: track_r.y,
                right: track_r.x + track_r.w - 10.0,
                bottom: track_r.y + track_r.h,
            },
            if frac > 0.82 { &white_br } else { &text_pri },
        );

        let drag_r = BsRect {
            x: track_r.x + 34.0,
            y: track_r.y,
            w: (track_r.w - 34.0).max(40.0),
            h: track_r.h,
            radius: 17.0,
        };
        hit_map.controls_sliders.push(ControlsSliderHit {
            rect: drag_r,
            kind,
        });
        Ok(sy + 42.0)
    };

    let vol_frac = if fctx.audio.master_muted {
        0.0
    } else {
        fctx.audio.master_vol
    };
    y = draw_wide_slider(
        y,
        if fctx.audio.master_muted { "MUTE" } else { "VOL" },
        vol_frac,
        ControlsSliderKind::MasterVolume,
        Some(ControlsHitAction::ToggleMasterMute),
    )?;

    if fctx.cfg.controls_second_slider == CONTROLS_SLIDER2_OLED_DIMMER {
        let dim_frac = (fctx.oled_dimmer_opacity_pct as f32 / 100.0).clamp(0.15, 0.85);
        y = draw_wide_slider(
            y,
            "DIM",
            dim_frac,
            ControlsSliderKind::OledDimmerOpacity,
            None,
        )?;
    } else if fctx.cfg.controls_second_slider == CONTROLS_SLIDER2_BRIGHTNESS {
        let br_frac = (qs.brightness_pct.unwrap_or(75) as f32 / 100.0).clamp(0.0, 1.0);
        y = draw_wide_slider(
            y,
            "BRI",
            br_frac,
            ControlsSliderKind::MonitorBrightness,
            None,
        )?;
    }

    // 3. 4×2 Quick Action Tile Grid
    let q_gap = 7.0;
    let q_w = (inner_w - q_gap * 3.0) / 4.0;
    let q_h = 52.0;
    let is_dark = matches!(fctx.cfg.theme, ThemeMode::Dark);

    let quick_tiles: [(&str, &str, bool, bool, ControlsHitAction); 8] = [
        (
            "◐",
            if is_dark { "Dark" } else { "Light" },
            is_dark,
            false,
            ControlsHitAction::ToggleTheme,
        ),
        (
            "☾",
            "OLED Dim",
            fctx.oled_dimmer_enabled,
            false,
            ControlsHitAction::ToggleOledDimmer,
        ),
        (
            "✂",
            "Snip",
            false,
            false,
            ControlsHitAction::CaptureSnip,
        ),
        (
            "◉",
            "Color",
            false,
            false,
            ControlsHitAction::ColorPicker,
        ),
        (
            "☀",
            "Night",
            false,
            false,
            ControlsHitAction::OpenNightLight,
        ),
        (
            "🎙",
            if fctx.audio.mic_muted { "Muted" } else { "Mic" },
            fctx.audio.mic_muted,
            fctx.audio.mic_muted,
            ControlsHitAction::ToggleMicMute,
        ),
        (
            "◎",
            "Solo",
            fctx.audio.solo_comms_active,
            false,
            ControlsHitAction::ToggleSoloComms,
        ),
        (
            "◫",
            "Cast",
            false,
            false,
            ControlsHitAction::OpenDisplayCast,
        ),
    ];

    for (idx, (icon, lbl, active, danger, act)) in quick_tiles.into_iter().enumerate() {
        let col = idx % 4;
        let row = idx / 4;
        let qr = BsRect {
            x: inner_x + (col as f32) * (q_w + q_gap),
            y: y + (row as f32) * (q_h + q_gap),
            w: q_w,
            h: q_h,
            radius: button_radius_for(btn_style, 11.0, q_h),
        };
        let hov = hover.map(|(hx, hy)| rect_contains(qr, hx, hy)).unwrap_or(false);
        let fill_col = if danger {
            BsColor {
                r: palette.crit_color.r,
                g: palette.crit_color.g,
                b: palette.crit_color.b,
                a: if hov { 0.94 } else { 0.80 },
            }
        } else if active {
            BsColor {
                r: palette.accent.r,
                g: palette.accent.g,
                b: palette.accent.b,
                a: if hov { 0.92 } else { 0.78 },
            }
        } else if hov {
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
        solid_brush.SetColor(&to_d2d(fill_col, ca));
        ctx.FillRoundedRectangle(&to_rounded(qr), solid_brush);
        let fg = if active || danger { &white_br } else { &text_pri };
        draw_text(
            ctx,
            &fonts.clock,
            icon,
            D2D_RECT_F {
                left: qr.x,
                top: qr.y + 6.0,
                right: qr.x + qr.w,
                bottom: qr.y + 28.0,
            },
            fg,
        );
        draw_text(
            ctx,
            &fonts.badge_small,
            lbl,
            D2D_RECT_F {
                left: qr.x + 2.0,
                top: qr.y + 28.0,
                right: qr.x + qr.w - 2.0,
                bottom: qr.y + qr.h - 4.0,
            },
            fg,
        );
        hit_map.controls_buttons.push((qr, act));
    }
    y += q_h * 2.0 + q_gap + 10.0;

    // 4. Footer Utility Row: Rig Temp/CPU + Lock | Studio | Sleep
    solid_brush.SetColor(&to_d2d(palette.glass_border, ca * 0.30));
    ctx.DrawLine(
        D2D_POINT_2F { x: inner_x, y },
        D2D_POINT_2F {
            x: inner_x + inner_w,
            y,
        },
        solid_brush,
        0.8,
        None,
    );
    let fy = y + 6.0;
    let rig_txt = if fctx.telemetry_raw.has_gpu && fctx.telemetry_raw.gpu_temp_c > 0.0 {
        format!(
            "GPU {:.0}°C · CPU {:.0}%",
            fctx.telemetry_raw.gpu_temp_c, fctx.telemetry_raw.cpu_percent
        )
    } else {
        format!(
            "CPU {:.0}% · RAM {:.0}%",
            fctx.telemetry_raw.cpu_percent, fctx.telemetry_raw.ram_percent
        )
    };
    draw_text(
        ctx,
        &fonts.metric_lbl,
        &rig_txt,
        D2D_RECT_F {
            left: inner_x + 4.0,
            top: fy,
            right: inner_x + inner_w - 134.0,
            bottom: fy + 24.0,
        },
        &text_sec,
    );

    let mut fx = inner_x + inner_w - 38.0;
    for (lbl, act) in [
        ("Sleep", ControlsHitAction::SleepPc),
        ("Studio", ControlsHitAction::OpenStudio),
        ("Lock", ControlsHitAction::LockPc),
    ] {
        let bw = if lbl == "Studio" { 48.0 } else { 40.0 };
        let br = BsRect {
            x: fx - (bw - 38.0),
            y: fy,
            w: bw,
            h: 24.0,
            radius: 8.0,
        };
        let hov = hover.map(|(hx, hy)| rect_contains(br, hx, hy)).unwrap_or(false);
        solid_brush.SetColor(&to_d2d(
            if hov { palette.accent } else { palette.text_primary },
            ca * if hov { 0.30 } else { 0.09 },
        ));
        ctx.FillRoundedRectangle(&to_rounded(br), solid_brush);
        draw_text(ctx, &fonts.badge_small, lbl, to_rect(br), &text_pri);
        hit_map.controls_buttons.push((br, act));
        fx -= bw + 5.0;
    }

    Ok(())
}

/// Renders the BloodShard v1.1 Taller "Expanded Command Hub" inside the Central Pill!
/// Header + Live Album-Art Now Playing Hero (zero Timer!) + Sound Suite | Stash | To-Do tabs
/// + Docked 7-Day Week Strip & Google Calendar Schedule Preview + inline Quick-Add!
#[allow(clippy::too_many_arguments)]
pub unsafe fn draw_expanded_command_hub(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    fonts: &TextFormats,
    palette: &BsPalette,
    r: &BsRect,
    pill: &BsPillRender,
    fctx: &FrameContext<'_>,
    media_art_bmp: Option<&ID2D1Bitmap1>,
    alpha: f32,
    glow_strength: f32,
    hit_map: &mut BarHitMap,
) -> windows::core::Result<()> {
    let panel_shard = BsShardRender {
        rect: *r,
        fill: palette.panel_fill,
        border: palette.glass_border,
        opacity: alpha,
        elevation: 0.92,
        hover_t: 0.0,
        visible: 1,
        hovered: 0,
        active: 1,
        _pad0: 0,
    };
    draw_glass_shard(ctx, solid_brush, palette, &panel_shard, alpha, true, glow_strength)?;

    if pill.open_t < 0.30 {
        return Ok(());
    }
    let ca = ((pill.open_t - 0.30) / 0.70 * alpha).clamp(0.0, 1.0);
    let hover = fctx.hover_dip;
    let btn_style = fctx.cfg.button_style;

    let text_pri = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, ca), None)?;
    let text_sec = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, ca), None)?;
    let accent_br = ctx.CreateSolidColorBrush(&to_d2d(palette.accent, ca), None)?;
    let white_br = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: ca,
        },
        None,
    )?;

    let pad = 14.0;
    let left_x = r.x + pad;
    let inner_w = r.w - pad * 2.0;

    // Top accent bar
    ctx.FillRoundedRectangle(
        &to_rounded(BsRect {
            x: left_x,
            y: r.y + 6.0,
            w: 30.0,
            h: 2.5,
            radius: 1.25,
        }),
        &accent_br,
    );

    // ── 1. HEADER: Custom Greeting + Full Date | Big Clock + Quick Buttons ──
    let greeting = if pill.hour < 12 {
        "Good morning"
    } else if pill.hour < 18 {
        "Good afternoon"
    } else {
        "Good evening"
    };
    let name_disp = truncate_chars(&fctx.cfg.user_greeting_name, 16);
    draw_text(
        ctx,
        &fonts.panel_title,
        &format!("{greeting}, {name_disp}"),
        D2D_RECT_F {
            left: left_x,
            top: r.y + 11.0,
            right: left_x + 250.0,
            bottom: r.y + 31.0,
        },
        &text_pri,
    );

    let today = CalDate::from_ymd(
        fctx.local_date.0 as i32,
        fctx.local_date.1 as u32,
        fctx.local_date.2 as u32,
    );
    let date_sub = format!(
        "{}, {} {} {}",
        today.dow_short(),
        today.day,
        today.month_full_name(),
        today.year
    );
    draw_text(
        ctx,
        &fonts.metric_lbl,
        &date_sub,
        D2D_RECT_F {
            left: left_x,
            top: r.y + 30.0,
            right: left_x + 240.0,
            bottom: r.y + 46.0,
        },
        &text_sec,
    );

    let clock_str = format!("{:02}:{:02}", pill.hour, pill.minute);
    draw_text(
        ctx,
        &fonts.clock,
        &clock_str,
        D2D_RECT_F {
            left: r.x + r.w - 178.0,
            top: r.y + 11.0,
            right: r.x + r.w - 110.0,
            bottom: r.y + 38.0,
        },
        &text_pri,
    );

    // Quick header icon buttons: Studio | Edit | Mic
    let draw_chip = |br: BsRect,
                     lbl: &str,
                     fill_acc: Option<BsColor>,
                     act: HomeHitAction,
                     hit_map: &mut BarHitMap|
     -> windows::core::Result<()> {
        let hov = hover.map(|(hx, hy)| rect_contains(br, hx, hy)).unwrap_or(false);
        let bg = if let Some(ac) = fill_acc {
            BsColor {
                r: ac.r,
                g: ac.g,
                b: ac.b,
                a: if hov { 0.94 } else { 0.80 },
            }
        } else if hov {
            BsColor {
                r: palette.accent.r,
                g: palette.accent.g,
                b: palette.accent.b,
                a: 0.28,
            }
        } else {
            BsColor {
                r: palette.text_primary.r,
                g: palette.text_primary.g,
                b: palette.text_primary.b,
                a: 0.09,
            }
        };
        solid_brush.SetColor(&to_d2d(bg, ca));
        ctx.FillRoundedRectangle(&to_rounded(br), solid_brush);
        draw_text(
            ctx,
            &fonts.badge_small,
            lbl,
            to_rect(br),
            if fill_acc.is_some() { &white_br } else { &text_pri },
        );
        hit_map.home_buttons.push((br, act));
        Ok(())
    };

    let studio_r = BsRect {
        x: r.x + r.w - 58.0,
        y: r.y + 14.0,
        w: 44.0,
        h: 22.0,
        radius: 8.0,
    };
    draw_chip(studio_r, "Studio", None, HomeHitAction::OpenStudio, hit_map)?;

    let mic_r = BsRect {
        x: studio_r.x - 46.0,
        y: r.y + 14.0,
        w: 40.0,
        h: 22.0,
        radius: 8.0,
    };
    let mic_col = if fctx.audio.mic_muted {
        Some(palette.crit_color)
    } else {
        Some(BsColor {
            r: 0.08,
            g: 0.64,
            b: 0.42,
            a: 1.0,
        })
    };
    draw_chip(
        mic_r,
        if fctx.audio.mic_muted { "Mute" } else { "Mic" },
        mic_col,
        HomeHitAction::ToggleMicMute,
        hit_map,
    )?;

    // ── 2. EXPANDED "NOW PLAYING" HERO CARD (Real Album Art + Progress + Controls, NO Timer!) ──
    let np_y = r.y + 52.0;
    let np_h = 84.0;
    let np_r = BsRect {
        x: left_x,
        y: np_y,
        w: inner_w,
        h: np_h,
        radius: 14.0,
    };
    solid_brush.SetColor(&to_d2d(palette.text_primary, ca * 0.07));
    ctx.FillRoundedRectangle(&to_rounded(np_r), solid_brush);
    solid_brush.SetColor(&to_d2d(palette.glass_border, ca * 0.30));
    ctx.DrawRoundedRectangle(&to_rounded(np_r), solid_brush, 0.85, None);

    let art_sz = 64.0;
    let art_r = BsRect {
        x: np_r.x + 10.0,
        y: np_r.y + 10.0,
        w: art_sz,
        h: art_sz,
        radius: 10.0,
    };
    if let Some(bmp) = media_art_bmp {
        ID2D1RenderTarget::DrawBitmap(
            ctx,
            bmp,
            Some(&to_rect(art_r)),
            ca,
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            None,
        );
        solid_brush.SetColor(&to_d2d(palette.glass_border, ca * 0.50));
        ctx.DrawRoundedRectangle(&to_rounded(art_r), solid_brush, 1.0, None);
    } else {
        solid_brush.SetColor(&to_d2d(palette.accent, ca * 0.22));
        ctx.FillRoundedRectangle(&to_rounded(art_r), solid_brush);
        draw_text(ctx, &fonts.clock, "♪", to_rect(art_r), &text_pri);
    }

    let info_x = art_r.x + art_r.w + 12.0;
    let info_w = (np_r.x + np_r.w - info_x - 10.0).max(120.0);
    let track_title = if !fctx.media.title.is_empty() {
        truncate_chars(&fctx.media.title, 34)
    } else {
        "Nothing Playing".to_string()
    };
    let track_artist = if !fctx.media.artist.is_empty() {
        truncate_chars(&fctx.media.artist, 36)
    } else {
        "Play music, YouTube, Spotify or Twitch".to_string()
    };
    draw_text(
        ctx,
        &fonts.panel_title,
        &track_title,
        D2D_RECT_F {
            left: info_x,
            top: np_r.y + 8.0,
            right: info_x + info_w,
            bottom: np_r.y + 27.0,
        },
        &text_pri,
    );
    draw_text(
        ctx,
        &fonts.metric_lbl,
        &track_artist,
        D2D_RECT_F {
            left: info_x,
            top: np_r.y + 26.0,
            right: info_x + info_w,
            bottom: np_r.y + 42.0,
        },
        &text_sec,
    );

    // Progress bar + elapsed/total time
    let prog_y = np_r.y + 46.0;
    let has_dur = fctx.media.duration_secs > 1.0;
    let frac = if has_dur {
        (fctx.media.position_secs / fctx.media.duration_secs).clamp(0.0, 1.0)
    } else if fctx.media.is_playing {
        0.5
    } else {
        0.0
    };
    let prog_track = BsRect {
        x: info_x,
        y: prog_y,
        w: info_w,
        h: 4.0,
        radius: 2.0,
    };
    solid_brush.SetColor(&to_d2d(palette.text_primary, ca * 0.14));
    ctx.FillRoundedRectangle(&to_rounded(prog_track), solid_brush);
    if frac > 0.01 {
        let prog_fill = BsRect {
            x: info_x,
            y: prog_y,
            w: (info_w * frac).max(6.0),
            h: 4.0,
            radius: 2.0,
        };
        ctx.FillRoundedRectangle(&to_rounded(prog_fill), &accent_br);
    }

    // Time labels + centered Transport controls (⏮ | ▶/⏸ | ⏭)
    let ctrl_y = np_r.y + 54.0;
    if has_dur {
        draw_text(
            ctx,
            &fonts.badge_small,
            &format_mmss(fctx.media.position_secs),
            D2D_RECT_F {
                left: info_x,
                top: ctrl_y + 2.0,
                right: info_x + 48.0,
                bottom: ctrl_y + 20.0,
            },
            &text_sec,
        );
        draw_text(
            ctx,
            &fonts.badge_small,
            &format_mmss(fctx.media.duration_secs),
            D2D_RECT_F {
                left: info_x + info_w - 48.0,
                top: ctrl_y + 2.0,
                right: info_x + info_w,
                bottom: ctrl_y + 20.0,
            },
            &text_sec,
        );
    }
    let ctrl_cx = info_x + info_w * 0.5;
    let prev_r = BsRect {
        x: ctrl_cx - 56.0,
        y: ctrl_y,
        w: 32.0,
        h: 22.0,
        radius: 11.0,
    };
    let play_r = BsRect {
        x: ctrl_cx - 18.0,
        y: ctrl_y - 1.0,
        w: 36.0,
        h: 24.0,
        radius: 12.0,
    };
    let next_r = BsRect {
        x: ctrl_cx + 24.0,
        y: ctrl_y,
        w: 32.0,
        h: 22.0,
        radius: 11.0,
    };
    draw_chip(prev_r, "⏮", None, HomeHitAction::MediaPrev, hit_map)?;
    draw_chip(
        play_r,
        if fctx.media.is_playing { "⏸" } else { "▶" },
        Some(palette.accent),
        HomeHitAction::MediaPlayPause,
        hit_map,
    )?;
    draw_chip(next_r, "⏭", None, HomeHitAction::MediaNext, hit_map)?;

    // ── 3. MIDDLE TAB BAR: Sound Suite | Stash | To-Do (optional!) ──
    let tab_y = np_y + np_h + 10.0;
    let tab_h = 26.0;
    let show_todo = fctx.cfg.pill_show_todo_tab;
    let stash_lbl = if fctx.stash_items.is_empty() {
        "Stash".to_string()
    } else {
        format!("Stash ({})", fctx.stash_items.len())
    };
    let todo_open = fctx.calendar_hub.open_todo_count();
    let todo_lbl = if todo_open == 0 {
        "To-Do".to_string()
    } else {
        format!("To-Do ({todo_open})")
    };

    let mut tabs: Vec<(HomePanelTab, String)> = vec![
        (HomePanelTab::SoundSuite, "Sound Suite".to_string()),
        (HomePanelTab::Stash, stash_lbl),
    ];
    if show_todo {
        tabs.push((HomePanelTab::Todo, todo_lbl));
    }
    let tab_gap = 6.0;
    let tab_w = (inner_w - tab_gap * ((tabs.len() - 1) as f32)) / (tabs.len() as f32);
    let active_tab = if !show_todo && fctx.home_tab == HomePanelTab::Todo {
        HomePanelTab::SoundSuite
    } else if fctx.home_tab == HomePanelTab::Calendar {
        HomePanelTab::SoundSuite
    } else {
        fctx.home_tab
    };

    for (ti, (tab_id, lbl)) in tabs.iter().enumerate() {
        let tr = BsRect {
            x: left_x + (ti as f32) * (tab_w + tab_gap),
            y: tab_y,
            w: tab_w,
            h: tab_h,
            radius: button_radius_for(btn_style, 10.0, tab_h),
        };
        let is_act = active_tab == *tab_id;
        draw_chip(
            tr,
            lbl,
            if is_act { Some(palette.accent) } else { None },
            HomeHitAction::SelectTab(*tab_id),
            hit_map,
        )?;
    }

    // Reserve space at bottom for the Dedicated Footer Row (Power menu + open real estate!)
    // AND shift the Docked 7-Day Calendar & Quick-Add cleanly ABOVE the footer!
    let footer_h = 38.0f32;
    let footer_top = r.y + r.h - footer_h;
    let cal_h = if fctx.cfg.pill_show_calendar {
        172.0
    } else {
        0.0
    };
    let body_top = tab_y + tab_h + 8.0;
    let body_bot = (footer_top - cal_h - 6.0).max(body_top + 96.0);

    // ── 4. MIDDLE TAB CONTENT (Sound Suite | Stash | To-Do) ──
    match active_tab {
        HomePanelTab::SoundSuite | HomePanelTab::Calendar => {
            let mid_x = left_x + inner_w * 0.45;
            solid_brush.SetColor(&to_d2d(palette.glass_border, ca * 0.28));
            ctx.DrawLine(
                D2D_POINT_2F {
                    x: mid_x,
                    y: body_top + 2.0,
                },
                D2D_POINT_2F {
                    x: mid_x,
                    y: body_bot - 4.0,
                },
                solid_brush,
                0.9,
                None,
            );

            // Left column: 1-Click Audio Output Switcher + Solo/Fit/Profiles
            let lw = mid_x - left_x - 10.0;
            draw_text(
                ctx,
                &fonts.badge_small,
                "AUDIO OUTPUT (1-CLICK)",
                D2D_RECT_F {
                    left: left_x,
                    top: body_top,
                    right: left_x + lw,
                    bottom: body_top + 14.0,
                },
                &text_sec,
            );
            let mut dy = body_top + 17.0;
            for dev in fctx.audio.devices.iter().take(3) {
                if dy + 22.0 > body_bot - 48.0 {
                    break;
                }
                let dr = BsRect {
                    x: left_x,
                    y: dy,
                    w: lw,
                    h: 22.0,
                    radius: button_radius_for(btn_style, 7.0, 22.0),
                };
                let lbl = if dev.is_default {
                    format!("● {}", truncate_chars(&dev.name, 20))
                } else {
                    truncate_chars(&dev.name, 22)
                };
                draw_chip(
                    dr,
                    &lbl,
                    if dev.is_default {
                        Some(palette.accent)
                    } else {
                        None
                    },
                    HomeHitAction::SwitchAudioDevice(dev.id.clone()),
                    hit_map,
                )?;
                dy += 25.0;
            }

            // Solo Comms + Fit Clear + Edit Bar compact row
            let qa_y = (body_bot - 46.0).max(dy + 2.0);
            let third_w = (lw - 8.0) / 3.0;
            draw_chip(
                BsRect {
                    x: left_x,
                    y: qa_y,
                    w: third_w,
                    h: 20.0,
                    radius: 7.0,
                },
                if fctx.audio.solo_comms_active {
                    "Solo*"
                } else {
                    "Solo"
                },
                if fctx.audio.solo_comms_active {
                    Some(palette.accent)
                } else {
                    None
                },
                HomeHitAction::ToggleSoloComms,
                hit_map,
            )?;
            draw_chip(
                BsRect {
                    x: left_x + third_w + 4.0,
                    y: qa_y,
                    w: third_w,
                    h: 20.0,
                    radius: 7.0,
                },
                "Fit",
                None,
                HomeHitAction::FitActiveWindowClear,
                hit_map,
            )?;
            draw_chip(
                BsRect {
                    x: left_x + (third_w + 4.0) * 2.0,
                    y: qa_y,
                    w: third_w,
                    h: 20.0,
                    radius: 7.0,
                },
                "Edit",
                None,
                HomeHitAction::ToggleEditMode,
                hit_map,
            )?;

            // Named Profile switcher pills at bottom of left column
            let pr_y = qa_y + 24.0;
            let p_cnt = fctx.profile_names.len().min(4).max(1);
            let pw = (lw - ((p_cnt - 1) as f32) * 3.0) / (p_cnt as f32);
            for (pi, pname) in fctx.profile_names.iter().take(4).enumerate() {
                let pr = BsRect {
                    x: left_x + (pi as f32) * (pw + 3.0),
                    y: pr_y,
                    w: pw,
                    h: 19.0,
                    radius: 6.5,
                };
                let active_p = pname.eq_ignore_ascii_case(fctx.active_profile);
                draw_chip(
                    pr,
                    &truncate_chars(pname, 7),
                    if active_p { Some(palette.accent) } else { None },
                    HomeHitAction::SwitchProfile(pname.clone()),
                    hit_map,
                )?;
            }

            // Right column: Per-App Volume Mixer (Master + live apps)
            let rx = mid_x + 10.0;
            let rw = (r.x + r.w - pad - rx).max(120.0);
            draw_text(
                ctx,
                &fonts.badge_small,
                "PER-APP VOLUME MIXER",
                D2D_RECT_F {
                    left: rx,
                    top: body_top,
                    right: rx + rw,
                    bottom: body_top + 14.0,
                },
                &text_sec,
            );
            let mut my = body_top + 18.0;
            let mut mixer_rows: Vec<(Option<u32>, String, f32, bool)> = vec![(
                None,
                "Master".to_string(),
                fctx.audio.master_vol,
                fctx.audio.master_muted,
            )];
            for s in fctx.audio.sessions.iter().take(4) {
                mixer_rows.push((Some(s.pid), s.name.clone(), s.volume, s.muted));
            }
            for (pid_opt, name, vol, muted) in mixer_rows {
                if my + 24.0 > body_bot {
                    break;
                }
                let mbtn = BsRect {
                    x: rx,
                    y: my + 2.0,
                    w: 20.0,
                    h: 20.0,
                    radius: 6.0,
                };
                draw_chip(
                    mbtn,
                    if muted { "×" } else { "♪" },
                    if muted { Some(palette.crit_color) } else { None },
                    HomeHitAction::ToggleSessionMute(pid_opt),
                    hit_map,
                )?;
                draw_text(
                    ctx,
                    &fonts.metric_lbl,
                    &truncate_chars(&name, 10),
                    D2D_RECT_F {
                        left: rx + 24.0,
                        top: my + 2.0,
                        right: rx + 92.0,
                        bottom: my + 22.0,
                    },
                    &text_pri,
                );
                let sl_x = rx + 92.0;
                let sl_w = (rw - 134.0).max(44.0);
                let sl_r = BsRect {
                    x: sl_x,
                    y: my + 5.0,
                    w: sl_w,
                    h: 14.0,
                    radius: 7.0,
                };
                let trk_y = my + 10.0;
                solid_brush.SetColor(&to_d2d(palette.text_primary, ca * 0.14));
                ctx.FillRoundedRectangle(
                    &to_rounded(BsRect {
                        x: sl_x,
                        y: trk_y,
                        w: sl_w,
                        h: 4.0,
                        radius: 2.0,
                    }),
                    solid_brush,
                );
                let f = if muted { 0.0 } else { vol.clamp(0.0, 1.0) };
                ctx.FillRoundedRectangle(
                    &to_rounded(BsRect {
                        x: sl_x,
                        y: trk_y,
                        w: (sl_w * f).max(4.0),
                        h: 4.0,
                        radius: 2.0,
                    }),
                    &accent_br,
                );
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: sl_x + sl_w * f,
                            y: trk_y + 2.0,
                        },
                        radiusX: 5.0,
                        radiusY: 5.0,
                    },
                    &white_br,
                );
                draw_text(
                    ctx,
                    &fonts.badge_small,
                    &format!("{:.0}%", f * 100.0),
                    D2D_RECT_F {
                        left: sl_x + sl_w + 4.0,
                        top: my + 2.0,
                        right: rx + rw,
                        bottom: my + 22.0,
                    },
                    &text_sec,
                );
                hit_map.home_sliders.push(SliderHit {
                    rect: sl_r,
                    pid: pid_opt,
                });
                my += 27.0;
            }
        }
        HomePanelTab::Stash => {
            // Dedicated Stash & Clipboard History tab
            draw_chip(
                BsRect {
                    x: left_x,
                    y: body_top,
                    w: 126.0,
                    h: 22.0,
                    radius: 7.5,
                },
                "📋 Clipboard (>clip)",
                Some(palette.accent),
                HomeHitAction::OpenClipboardSearch,
                hit_map,
            )?;
            draw_chip(
                BsRect {
                    x: r.x + r.w - pad - 108.0,
                    y: body_top,
                    w: 54.0,
                    h: 22.0,
                    radius: 7.5,
                },
                "Folder",
                None,
                HomeHitAction::OpenStashFolder,
                hit_map,
            )?;
            draw_chip(
                BsRect {
                    x: r.x + r.w - pad - 48.0,
                    y: body_top,
                    w: 48.0,
                    h: 22.0,
                    radius: 7.5,
                },
                "Clear",
                None,
                HomeHitAction::ClearStash,
                hit_map,
            )?;

            if fctx.stash_items.is_empty() {
                draw_text(
                    ctx,
                    &fonts.panel_body,
                    "No recent snips yet — press Win+Shift+S or PrtSc to stash & drag anywhere!",
                    D2D_RECT_F {
                        left: left_x + 6.0,
                        top: body_top + 48.0,
                        right: left_x + inner_w - 6.0,
                        bottom: body_top + 96.0,
                    },
                    &text_sec,
                );
            } else {
                let mut sy = body_top + 28.0;
                for entry in fctx.stash_items.iter().take(4) {
                    if sy + 26.0 > body_bot {
                        break;
                    }
                    let row_r = BsRect {
                        x: left_x,
                        y: sy,
                        w: inner_w,
                        h: 26.0,
                        radius: 8.0,
                    };
                    let open_r = BsRect {
                        x: row_r.x + row_r.w - 48.0,
                        y: sy + 3.0,
                        w: 44.0,
                        h: 20.0,
                        radius: 6.5,
                    };
                    let hov = hover
                        .map(|(hx, hy)| rect_contains(row_r, hx, hy))
                        .unwrap_or(false);
                    solid_brush.SetColor(&to_d2d(
                        if hov { palette.accent } else { palette.text_primary },
                        ca * if hov { 0.18 } else { 0.06 },
                    ));
                    ctx.FillRoundedRectangle(&to_rounded(row_r), solid_brush);
                    draw_text(
                        ctx,
                        &fonts.panel_body,
                        &truncate_chars(&entry.file_name, 28),
                        D2D_RECT_F {
                            left: row_r.x + 10.0,
                            top: sy + 2.0,
                            right: row_r.x + row_r.w - 150.0,
                            bottom: sy + 24.0,
                        },
                        &text_pri,
                    );
                    draw_text(
                        ctx,
                        &fonts.metric_lbl,
                        &format!("{} KB · {}", entry.size_kb, entry.age_label),
                        D2D_RECT_F {
                            left: row_r.x + row_r.w - 148.0,
                            top: sy + 2.0,
                            right: open_r.x - 6.0,
                            bottom: sy + 24.0,
                        },
                        &text_sec,
                    );
                    let drag_r = BsRect {
                        x: row_r.x,
                        y: row_r.y,
                        w: (open_r.x - row_r.x - 4.0).max(40.0),
                        h: row_r.h,
                        radius: row_r.radius,
                    };
                    hit_map.stash_drag_rows.push((drag_r, entry.path.clone()));
                    hit_map
                        .home_buttons
                        .push((drag_r, HomeHitAction::CopyStashItem(entry.path.clone())));
                    draw_chip(
                        open_r,
                        "Open",
                        None,
                        HomeHitAction::OpenStashItem(entry.path.clone()),
                        hit_map,
                    )?;
                    sy += 30.0;
                }
            }
        }
        HomePanelTab::Todo => {
            // Lightweight Persistent To-Do Checklist + inline "+ Add task" input
            let todos = fctx.calendar_hub.todos();
            let input_h = 28.0;
            let list_bot = body_bot - input_h - 6.0;
            if todos.is_empty() {
                draw_text(
                    ctx,
                    &fonts.panel_body,
                    "All clear! Click below to jot down a quick task or reminder.",
                    D2D_RECT_F {
                        left: left_x + 6.0,
                        top: body_top + 28.0,
                        right: left_x + inner_w - 6.0,
                        bottom: body_top + 60.0,
                    },
                    &text_sec,
                );
            } else {
                let mut ty = body_top;
                for item in todos.iter().take(4) {
                    if ty + 26.0 > list_bot {
                        break;
                    }
                    let row_r = BsRect {
                        x: left_x,
                        y: ty,
                        w: inner_w,
                        h: 26.0,
                        radius: 8.0,
                    };
                    solid_brush.SetColor(&to_d2d(palette.text_primary, ca * 0.06));
                    ctx.FillRoundedRectangle(&to_rounded(row_r), solid_brush);

                    let chk_r = BsRect {
                        x: row_r.x + 6.0,
                        y: ty + 4.0,
                        w: 18.0,
                        h: 18.0,
                        radius: 5.5,
                    };
                    draw_chip(
                        chk_r,
                        if item.done { "✓" } else { "" },
                        if item.done { Some(palette.accent) } else { None },
                        HomeHitAction::ToggleTodo(item.id),
                        hit_map,
                    )?;
                    let del_r = BsRect {
                        x: row_r.x + row_r.w - 24.0,
                        y: ty + 4.0,
                        w: 18.0,
                        h: 18.0,
                        radius: 5.5,
                    };
                    draw_chip(del_r, "×", None, HomeHitAction::DeleteTodo(item.id), hit_map)?;

                    draw_text(
                        ctx,
                        &fonts.panel_body,
                        &truncate_chars(&item.text, 44),
                        D2D_RECT_F {
                            left: chk_r.x + chk_r.w + 8.0,
                            top: ty + 2.0,
                            right: del_r.x - 6.0,
                            bottom: ty + 24.0,
                        },
                        if item.done { &text_sec } else { &text_pri },
                    );
                    ty += 29.0;
                }
            }

            // Inline "+ Add task..." box
            let todo_focused = fctx.pill_input_focus == PillInputFocus::TodoQuickAdd;
            let in_r = BsRect {
                x: left_x,
                y: body_bot - input_h,
                w: inner_w - 58.0,
                h: input_h,
                radius: 9.0,
            };
            solid_brush.SetColor(&to_d2d(
                palette.text_primary,
                ca * if todo_focused { 0.12 } else { 0.06 },
            ));
            ctx.FillRoundedRectangle(&to_rounded(in_r), solid_brush);
            if todo_focused {
                solid_brush.SetColor(&to_d2d(palette.accent, ca * 0.85));
                ctx.DrawRoundedRectangle(&to_rounded(in_r), solid_brush, 1.1, None);
            }
            let disp = if todo_focused {
                format!("{}|", fctx.pill_input_text)
            } else {
                "+ Add a task... (click & type)".to_string()
            };
            draw_text(
                ctx,
                &fonts.metric_lbl,
                &disp,
                D2D_RECT_F {
                    left: in_r.x + 10.0,
                    top: in_r.y,
                    right: in_r.x + in_r.w - 8.0,
                    bottom: in_r.y + in_r.h,
                },
                if todo_focused { &text_pri } else { &text_sec },
            );
            hit_map
                .home_buttons
                .push((in_r, HomeHitAction::FocusTodoInput));
            draw_chip(
                BsRect {
                    x: in_r.x + in_r.w + 6.0,
                    y: in_r.y,
                    w: 52.0,
                    h: input_h,
                    radius: 9.0,
                },
                "Add",
                Some(palette.accent),
                HomeHitAction::SubmitTodoInput,
                hit_map,
            )?;
        }
    }

    // ── 5. DOCKED 7-DAY WEEK STRIP & SCHEDULE PREVIEW (Always Visible When Enabled!) ──
    if fctx.cfg.pill_show_calendar {
        let cal_top = body_bot + 6.0;
        solid_brush.SetColor(&to_d2d(palette.glass_border, ca * 0.30));
        ctx.DrawLine(
            D2D_POINT_2F {
                x: left_x,
                y: cal_top,
            },
            D2D_POINT_2F {
                x: left_x + inner_w,
                y: cal_top,
            },
            solid_brush,
            0.9,
            None,
        );

        let week_days = week_strip_dates(today, fctx.cal_week_offset);
        let sel_date = fctx.cal_selected_date;
        let hdr_y = cal_top + 6.0;

        draw_text(
            ctx,
            &fonts.button_lbl,
            &format!("{} {}", sel_date.month_full_name(), sel_date.year),
            D2D_RECT_F {
                left: left_x,
                top: hdr_y,
                right: left_x + 150.0,
                bottom: hdr_y + 20.0,
            },
            &text_pri,
        );

        // Sync status badge + Week < Today > + ↻ Sync
        let sync_lbl = if fctx.calendar_hub.has_ics_feed() {
            fctx.calendar_hub.last_sync_status.as_str()
        } else {
            "Google Cal Quick-Add"
        };
        draw_text(
            ctx,
            &fonts.badge_small,
            sync_lbl,
            D2D_RECT_F {
                left: left_x + 148.0,
                top: hdr_y + 1.0,
                right: left_x + inner_w - 118.0,
                bottom: hdr_y + 19.0,
            },
            &text_sec,
        );

        let mut wx = left_x + inner_w - 22.0;
        draw_chip(
            BsRect {
                x: wx,
                y: hdr_y,
                w: 22.0,
                h: 20.0,
                radius: 6.5,
            },
            ">",
            None,
            HomeHitAction::CalWeekStep(1),
            hit_map,
        )?;
        wx -= 46.0;
        draw_chip(
            BsRect {
                x: wx,
                y: hdr_y,
                w: 42.0,
                h: 20.0,
                radius: 6.5,
            },
            "Today",
            if fctx.cal_week_offset == 0 && sel_date == today {
                Some(palette.accent)
            } else {
                None
            },
            HomeHitAction::CalJumpToday,
            hit_map,
        )?;
        wx -= 26.0;
        draw_chip(
            BsRect {
                x: wx,
                y: hdr_y,
                w: 22.0,
                h: 20.0,
                radius: 6.5,
            },
            "<",
            None,
            HomeHitAction::CalWeekStep(-1),
            hit_map,
        )?;
        if fctx.calendar_hub.has_ics_feed() {
            wx -= 26.0;
            draw_chip(
                BsRect {
                    x: wx,
                    y: hdr_y,
                    w: 22.0,
                    h: 20.0,
                    radius: 6.5,
                },
                "↻",
                None,
                HomeHitAction::CalSyncNow,
                hit_map,
            )?;
        }

        // 7-Day Interactive Strip (Mon..Sun with event dots!)
        let strip_y = hdr_y + 23.0;
        let cell_w = inner_w / 7.0;
        for (i, d) in week_days.iter().enumerate() {
            let cx = left_x + (i as f32) * cell_w;
            let is_sel = *d == sel_date;
            let is_today = *d == today;
            let ev_cnt = fctx.calendar_hub.event_count_for_date(*d);

            let cell_r = BsRect {
                x: cx + 2.0,
                y: strip_y,
                w: cell_w - 4.0,
                h: 42.0,
                radius: 10.0,
            };
            let hov = hover
                .map(|(hx, hy)| rect_contains(cell_r, hx, hy))
                .unwrap_or(false);
            if is_sel || hov {
                solid_brush.SetColor(&to_d2d(
                    palette.accent,
                    ca * if is_sel { 0.86 } else { 0.22 },
                ));
                ctx.FillRoundedRectangle(&to_rounded(cell_r), solid_brush);
            } else if is_today {
                solid_brush.SetColor(&to_d2d(palette.accent, ca * 0.24));
                ctx.DrawRoundedRectangle(&to_rounded(cell_r), solid_brush, 1.0, None);
            }

            draw_text(
                ctx,
                &fonts.badge_small,
                d.dow_short(),
                D2D_RECT_F {
                    left: cell_r.x,
                    top: strip_y + 2.0,
                    right: cell_r.x + cell_r.w,
                    bottom: strip_y + 16.0,
                },
                if is_sel { &white_br } else { &text_sec },
            );
            draw_text(
                ctx,
                &fonts.button_lbl,
                &format!("{}", d.day),
                D2D_RECT_F {
                    left: cell_r.x,
                    top: strip_y + 15.0,
                    right: cell_r.x + cell_r.w,
                    bottom: strip_y + 33.0,
                },
                if is_sel { &white_br } else { &text_pri },
            );

            // Event indicator dots
            if ev_cnt > 0 {
                let dots = ev_cnt.min(3);
                let d_span = ((dots - 1) as f32) * 5.0;
                let d_start = cell_r.x + cell_r.w * 0.5 - d_span * 0.5;
                solid_brush.SetColor(&if is_sel {
                    D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: ca,
                    }
                } else {
                    to_d2d(palette.accent, ca)
                });
                for di in 0..dots {
                    ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: d_start + (di as f32) * 5.0,
                                y: strip_y + 36.5,
                            },
                            radiusX: 1.8,
                            radiusY: 1.8,
                        },
                        solid_brush,
                    );
                }
            }

            hit_map
                .home_buttons
                .push((cell_r, HomeHitAction::CalSelectDate(*d)));
        }

        // Live Schedule Preview (up to 2 crisp rows for selected day)
        let ev_y = strip_y + 46.0;
        let day_events = fctx.calendar_hub.events_for_date(sel_date);
        if day_events.is_empty() {
            draw_text(
                ctx,
                &fonts.metric_lbl,
                &format!(
                    "No events for {} {} {} — type below or click + GCal to add one",
                    sel_date.dow_short(),
                    sel_date.day,
                    sel_date.month_name()
                ),
                D2D_RECT_F {
                    left: left_x + 4.0,
                    top: ev_y + 6.0,
                    right: left_x + inner_w - 4.0,
                    bottom: ev_y + 38.0,
                },
                &text_sec,
            );
        } else {
            let mut ey = ev_y;
            for ev in day_events.iter().take(2) {
                let er = BsRect {
                    x: left_x,
                    y: ey,
                    w: inner_w,
                    h: 22.0,
                    radius: 7.0,
                };
                solid_brush.SetColor(&to_d2d(palette.text_primary, ca * 0.065));
                ctx.FillRoundedRectangle(&to_rounded(er), solid_brush);
                // Accent left bar
                solid_brush.SetColor(&to_d2d(palette.accent, ca * 0.90));
                ctx.FillRoundedRectangle(
                    &to_rounded(BsRect {
                        x: er.x + 3.0,
                        y: er.y + 4.0,
                        w: 2.5,
                        h: er.h - 8.0,
                        radius: 1.25,
                    }),
                    solid_brush,
                );
                draw_text(
                    ctx,
                    &fonts.badge_small,
                    &ev.time_label(),
                    D2D_RECT_F {
                        left: er.x + 9.0,
                        top: ey,
                        right: er.x + 54.0,
                        bottom: ey + 22.0,
                    },
                    &text_sec,
                );
                let desc = if ev.location.is_empty() {
                    truncate_chars(&ev.title, 36)
                } else {
                    format!(
                        "{} · {}",
                        truncate_chars(&ev.title, 24),
                        truncate_chars(&ev.location, 14)
                    )
                };
                draw_text(
                    ctx,
                    &fonts.metric_lbl,
                    &desc,
                    D2D_RECT_F {
                        left: er.x + 56.0,
                        top: ey,
                        right: er.x + er.w - 28.0,
                        bottom: ey + 22.0,
                    },
                    &text_pri,
                );
                if !ev.from_ics {
                    draw_chip(
                        BsRect {
                            x: er.x + er.w - 22.0,
                            y: ey + 2.0,
                            w: 18.0,
                            h: 18.0,
                            radius: 5.5,
                        },
                        "×",
                        None,
                        HomeHitAction::CalDeleteLocalEvent(ev.id),
                        hit_map,
                    )?;
                }
                ey += 25.0;
            }
        }

        // Quick-Add Bar shifted UP inside the Calendar section (above the bottom Power footer!)
        let qa_y = footer_top - 32.0;
        let cal_focused = fctx.pill_input_focus == PillInputFocus::CalendarQuickAdd;
        let add_btn_w = 68.0;
        let in_r = BsRect {
            x: left_x,
            y: qa_y,
            w: inner_w - add_btn_w - 6.0,
            h: 26.0,
            radius: 9.0,
        };
        solid_brush.SetColor(&to_d2d(
            palette.text_primary,
            ca * if cal_focused { 0.12 } else { 0.065 },
        ));
        ctx.FillRoundedRectangle(&to_rounded(in_r), solid_brush);
        if cal_focused {
            solid_brush.SetColor(&to_d2d(palette.accent, ca * 0.85));
            ctx.DrawRoundedRectangle(&to_rounded(in_r), solid_brush, 1.1, None);
        }
        let ph = if cal_focused {
            format!("{}|", fctx.pill_input_text)
        } else {
            format!(
                "+ Add to {} {} {}: e.g. Raid night 20:00",
                sel_date.dow_short(),
                sel_date.day,
                sel_date.month_name()
            )
        };
        draw_text(
            ctx,
            &fonts.metric_lbl,
            &ph,
            D2D_RECT_F {
                left: in_r.x + 10.0,
                top: in_r.y,
                right: in_r.x + in_r.w - 8.0,
                bottom: in_r.y + in_r.h,
            },
            if cal_focused { &text_pri } else { &text_sec },
        );
        hit_map
            .home_buttons
            .push((in_r, HomeHitAction::FocusCalendarInput));

        let add_lbl = match fctx.cfg.calendar_provider {
            1 => "+ Outlook",
            2 => "+ Save",
            _ => "+ GCal",
        };
        draw_chip(
            BsRect {
                x: in_r.x + in_r.w + 6.0,
                y: qa_y,
                w: add_btn_w,
                h: 26.0,
                radius: 9.0,
            },
            add_lbl,
            Some(palette.accent),
            HomeHitAction::SubmitCalendarInput,
            hit_map,
        )?;
    }

    // ── 5. DEDICATED BOTTOM FOOTER ROW (Open real estate on left + Animated Power Menu button on bottom-right!) ──
    solid_brush.SetColor(&to_d2d(palette.glass_border, ca * 0.28));
    ctx.DrawLine(
        D2D_POINT_2F {
            x: left_x,
            y: footer_top,
        },
        D2D_POINT_2F {
            x: left_x + inner_w,
            y: footer_top,
        },
        solid_brush,
        0.9,
        None,
    );

    let fy = footer_top + 6.0;
    let footer_hint_br = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, ca * 0.55), None)?;
    draw_text(
        ctx,
        &fonts.metric_lbl,
        &format!("BloodShard v{APP_VERSION}"),
        D2D_RECT_F {
            left: left_x + 2.0,
            top: fy,
            right: left_x + 140.0,
            bottom: fy + 26.0,
        },
        &footer_hint_br,
    );

    let pwr_btn = BsRect {
        x: r.x + r.w - pad - 32.0,
        y: fy,
        w: 32.0,
        h: 26.0,
        radius: button_radius_for(btn_style, 9.5, 26.0),
    };
    draw_power_trigger_button(
        ctx,
        solid_brush,
        palette,
        &pwr_btn,
        fctx.cfg.power_icon_style,
        fctx.power_menu_open,
        fctx.power_menu_t,
        hover,
        ca,
        hit_map,
    )?;

    // ── 6. ANIMATED FROSTED-GLASS POWER MENU POPOVER (blooms smoothly up from bottom-right Power button!) ──
    if fctx.power_menu_t > 0.01 {
        draw_power_menu_popover(
            ctx,
            solid_brush,
            fonts,
            palette,
            &pwr_btn,
            fctx,
            ca,
            glow_strength,
            hit_map,
        )?;
    }

    Ok(())
}

/// Renders the bottom-right Power trigger button with animated glow & selectable icon style.
#[allow(clippy::too_many_arguments)]
pub unsafe fn draw_power_trigger_button(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    palette: &BsPalette,
    btn: &BsRect,
    icon_style: u32,
    is_open: bool,
    open_t: f32,
    hover: Option<(f32, f32)>,
    alpha: f32,
    hit_map: &mut BarHitMap,
) -> windows::core::Result<()> {
    let hov = hover.map(|(hx, hy)| rect_contains(*btn, hx, hy)).unwrap_or(false);
    let active_t = open_t.clamp(0.0, 1.0);

    if active_t > 0.02 || hov {
        let glow_a = (active_t * 0.34 + if hov { 0.18 } else { 0.0 }).min(0.45);
        solid_brush.SetColor(&to_d2d(palette.accent_glow, alpha * glow_a));
        let halo = BsRect {
            x: btn.x - 2.5,
            y: btn.y - 2.5,
            w: btn.w + 5.0,
            h: btn.h + 5.0,
            radius: btn.radius + 2.5,
        };
        ctx.FillRoundedRectangle(&to_rounded(halo), solid_brush);
    }

    let bg = if is_open || active_t > 0.4 {
        BsColor {
            r: palette.accent.r,
            g: palette.accent.g,
            b: palette.accent.b,
            a: 0.88,
        }
    } else if hov {
        BsColor {
            r: palette.accent.r,
            g: palette.accent.g,
            b: palette.accent.b,
            a: 0.28,
        }
    } else {
        BsColor {
            r: palette.text_primary.r,
            g: palette.text_primary.g,
            b: palette.text_primary.b,
            a: 0.10,
        }
    };
    solid_brush.SetColor(&to_d2d(bg, alpha));
    ctx.FillRoundedRectangle(&to_rounded(*btn), solid_brush);

    solid_brush.SetColor(&to_d2d(
        if is_open || hov {
            palette.accent
        } else {
            palette.glass_border
        },
        alpha * if is_open || hov { 0.85 } else { 0.36 },
    ));
    ctx.DrawRoundedRectangle(&to_rounded(*btn), solid_brush, 0.9, None);

    let fg = if is_open || active_t > 0.4 {
        D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: alpha,
        }
    } else if hov {
        to_d2d(palette.accent, alpha)
    } else {
        to_d2d(palette.text_primary, alpha * 0.92)
    };
    draw_power_icon_glyph(
        ctx,
        solid_brush,
        icon_style,
        btn.x + btn.w * 0.5,
        btn.y + btn.h * 0.5,
        fg,
        active_t,
    )?;

    hit_map
        .home_buttons
        .push((*btn, HomeHitAction::TogglePowerMenu));
    Ok(())
}

/// Draws a crisp hardware-antialiased Direct2D vector Power icon in 4 customizable styles:
/// `Classic` (IEC arc + stem), `Bolt` (lightning), `Ring` (glowing standby ring), `Minimal` (frame + dot).
pub unsafe fn draw_power_icon_glyph(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    style: u32,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
    open_t: f32,
) -> windows::core::Result<()> {
    solid_brush.SetColor(&color);
    let pulse = 1.0 + 0.08 * open_t;

    match style {
        POWER_ICON_BOLT => {
            let s = pulse;
            let pts = [
                (cx + 1.4 * s, cy - 6.6 * s),
                (cx - 4.4 * s, cy + 0.6 * s),
                (cx + 0.4 * s, cy + 0.6 * s),
                (cx - 1.4 * s, cy + 6.6 * s),
                (cx + 4.4 * s, cy - 0.6 * s),
                (cx - 0.4 * s, cy - 0.6 * s),
            ];
            for i in 0..pts.len() {
                let a = pts[i];
                let b = pts[(i + 1) % pts.len()];
                ctx.DrawLine(
                    D2D_POINT_2F { x: a.0, y: a.1 },
                    D2D_POINT_2F { x: b.0, y: b.1 },
                    solid_brush,
                    1.55,
                    None,
                );
            }
        }
        POWER_ICON_RING => {
            let r_out = 6.2 * pulse;
            let r_in = (2.2 + 0.8 * open_t).min(3.2);
            ctx.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: r_out,
                    radiusY: r_out,
                },
                solid_brush,
                1.65,
                None,
            );
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: r_in,
                    radiusY: r_in,
                },
                solid_brush,
            );
        }
        POWER_ICON_MINIMAL => {
            let half = 5.6 * pulse;
            let box_r = BsRect {
                x: cx - half,
                y: cy - half,
                w: half * 2.0,
                h: half * 2.0,
                radius: 3.4,
            };
            ctx.DrawRoundedRectangle(&to_rounded(box_r), solid_brush, 1.5, None);
            ctx.DrawLine(
                D2D_POINT_2F { x: cx, y: cy - 3.0 },
                D2D_POINT_2F { x: cx, y: cy + 0.8 },
                solid_brush,
                1.65,
                None,
            );
            ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy + 2.8 },
                    radiusX: 1.15,
                    radiusY: 1.15,
                },
                solid_brush,
            );
        }
        _ => {
            // Classic IEC Power symbol: smooth 280° open arc + vertical top stem
            let rad = 5.6 * pulse;
            let start_deg = -48.0f32;
            let end_deg = 228.0f32;
            let segs = 20usize;
            for i in 0..segs {
                let a0 = (start_deg + (end_deg - start_deg) * (i as f32 / segs as f32)).to_radians();
                let a1 = (start_deg + (end_deg - start_deg) * ((i + 1) as f32 / segs as f32)).to_radians();
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: cx + a0.cos() * rad,
                        y: cy + 0.6 + a0.sin() * rad,
                    },
                    D2D_POINT_2F {
                        x: cx + a1.cos() * rad,
                        y: cy + 0.6 + a1.sin() * rad,
                    },
                    solid_brush,
                    1.65,
                    None,
                );
            }
            ctx.DrawLine(
                D2D_POINT_2F {
                    x: cx,
                    y: cy - 6.6 * pulse,
                },
                D2D_POINT_2F {
                    x: cx,
                    y: cy - 0.6,
                },
                solid_brush,
                1.75,
                None,
            );
        }
    }
    Ok(())
}

/// Renders the 180Hz spring-animated Frosted-Glass Power Menu blooming smoothly upward
/// out of the bottom-right Power trigger button, with 2-click safety confirmation on Restart/Shut Down.
#[allow(clippy::too_many_arguments)]
pub unsafe fn draw_power_menu_popover(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    fonts: &TextFormats,
    palette: &BsPalette,
    anchor_btn: &BsRect,
    fctx: &FrameContext<'_>,
    parent_alpha: f32,
    glow_strength: f32,
    hit_map: &mut BarHitMap,
) -> windows::core::Result<()> {
    let t = fctx.power_menu_t.clamp(0.0, 1.0);
    let target_w = 204.0f32;
    let target_h = 206.0f32;
    let cur_w = anchor_btn.w + (target_w - anchor_btn.w) * t;
    let cur_h = anchor_btn.h + (target_h - anchor_btn.h) * t;
    let gap = 8.0 * t;

    let pop_r = BsRect {
        x: anchor_btn.x + anchor_btn.w - cur_w,
        y: anchor_btn.y - gap - cur_h,
        w: cur_w,
        h: cur_h,
        radius: 15.0,
    };
    hit_map.power_menu_rect = Some(pop_r);

    let alpha = (parent_alpha * t).clamp(0.0, 1.0);

    // Soft elevated drop shadow so the Power Menu lifts crisply off the Hub surface
    solid_brush.SetColor(&D2D1_COLOR_F {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: alpha * 0.44,
    });
    ctx.FillRoundedRectangle(
        &to_rounded(BsRect {
            x: pop_r.x - 2.0,
            y: pop_r.y + 4.0,
            w: pop_r.w + 4.0,
            h: pop_r.h + 4.0,
            radius: pop_r.radius + 2.0,
        }),
        solid_brush,
    );

    // Rich opaque-frosted card backdrop so underlying Calendar text never bleeds through
    let mut fill = palette.panel_fill;
    fill.a = fill.a.max(0.95);
    let shard = BsShardRender {
        rect: pop_r,
        fill,
        border: palette.accent,
        opacity: alpha,
        elevation: 1.0,
        hover_t: 0.0,
        visible: 1,
        hovered: 0,
        active: 1,
        _pad0: 0,
    };
    draw_glass_shard(
        ctx,
        solid_brush,
        palette,
        &shard,
        alpha,
        true,
        (glow_strength + 0.25).min(1.0),
    )?;

    if t < 0.35 {
        return Ok(());
    }
    let ca = ((t - 0.35) / 0.65 * parent_alpha).clamp(0.0, 1.0);
    let hover = fctx.hover_dip;
    let text_pri = ctx.CreateSolidColorBrush(&to_d2d(palette.text_primary, ca), None)?;
    let text_sec = ctx.CreateSolidColorBrush(&to_d2d(palette.text_secondary, ca), None)?;
    let white_br = ctx.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: ca,
        },
        None,
    )?;

    let pad = 8.0;
    let row_w = pop_r.w - pad * 2.0;
    let row_h = 28.0;
    let mut ry = pop_r.y + pad;

    let rows: [(PowerMenuAction, &str, bool); 5] = [
        (PowerMenuAction::Lock, "Lock", false),
        (PowerMenuAction::Sleep, "Sleep", false),
        (PowerMenuAction::SignOut, "Sign Out", false),
        (PowerMenuAction::Restart, "Restart", true),
        (PowerMenuAction::ShutDown, "Shut Down", true),
    ];

    for (act, base_lbl, is_danger_confirm) in rows {
        let rr = BsRect {
            x: pop_r.x + pad,
            y: ry,
            w: row_w,
            h: row_h,
            radius: 9.0,
        };
        let hov = hover.map(|(hx, hy)| rect_contains(rr, hx, hy)).unwrap_or(false);
        let armed = fctx.power_confirm == Some(act);

        let (bg_col, fg_is_white, icon_col) = if armed {
            let col = if act == PowerMenuAction::ShutDown {
                palette.crit_color
            } else {
                palette.warn_color
            };
            (
                Some(BsColor {
                    r: col.r,
                    g: col.g,
                    b: col.b,
                    a: 0.90,
                }),
                true,
                D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: ca,
                },
            )
        } else if hov {
            let col = if act == PowerMenuAction::ShutDown {
                palette.crit_color
            } else if is_danger_confirm {
                palette.warn_color
            } else {
                palette.accent
            };
            (
                Some(BsColor {
                    r: col.r,
                    g: col.g,
                    b: col.b,
                    a: 0.24,
                }),
                false,
                to_d2d(col, ca),
            )
        } else {
            let col = if act == PowerMenuAction::ShutDown {
                palette.crit_color
            } else {
                palette.text_secondary
            };
            (None, false, to_d2d(col, ca * 0.92))
        };

        if let Some(bg) = bg_col {
            solid_brush.SetColor(&to_d2d(bg, ca));
            ctx.FillRoundedRectangle(&to_rounded(rr), solid_brush);
        }

        // Crisp mini vector icon for each power action
        draw_power_row_icon(ctx, solid_brush, act, rr.x + 16.0, rr.y + rr.h * 0.5, icon_col)?;

        let lbl = if armed {
            match act {
                PowerMenuAction::Restart => "Confirm Restart?",
                PowerMenuAction::ShutDown => "Confirm Shut Down?",
                _ => base_lbl,
            }
        } else {
            base_lbl
        };
        draw_text(
            ctx,
            &fonts.panel_body,
            lbl,
            D2D_RECT_F {
                left: rr.x + 32.0,
                top: rr.y,
                right: rr.x + rr.w - 8.0,
                bottom: rr.y + rr.h,
            },
            if fg_is_white { &white_br } else { &text_pri },
        );

        hit_map
            .power_menu_buttons
            .push((rr, HomeHitAction::PowerAction(act)));
        ry += row_h + 2.0;
    }

    // Subtle divider before Quit BloodShard
    ry += 2.0;
    solid_brush.SetColor(&to_d2d(palette.glass_border, ca * 0.30));
    ctx.DrawLine(
        D2D_POINT_2F {
            x: pop_r.x + 12.0,
            y: ry,
        },
        D2D_POINT_2F {
            x: pop_r.x + pop_r.w - 12.0,
            y: ry,
        },
        solid_brush,
        0.8,
        None,
    );
    ry += 5.0;

    let quit_r = BsRect {
        x: pop_r.x + pad,
        y: ry,
        w: row_w,
        h: row_h,
        radius: 9.0,
    };
    let q_hov = hover
        .map(|(hx, hy)| rect_contains(quit_r, hx, hy))
        .unwrap_or(false);
    if q_hov {
        solid_brush.SetColor(&to_d2d(palette.crit_color, ca * 0.24));
        ctx.FillRoundedRectangle(&to_rounded(quit_r), solid_brush);
    }
    draw_power_row_icon(
        ctx,
        solid_brush,
        PowerMenuAction::QuitBloodShard,
        quit_r.x + 16.0,
        quit_r.y + quit_r.h * 0.5,
        to_d2d(
            if q_hov {
                palette.crit_color
            } else {
                palette.text_secondary
            },
            ca,
        ),
    )?;
    draw_text(
        ctx,
        &fonts.panel_body,
        "Quit BloodShard",
        D2D_RECT_F {
            left: quit_r.x + 32.0,
            top: quit_r.y,
            right: quit_r.x + quit_r.w - 8.0,
            bottom: quit_r.y + quit_r.h,
        },
        if q_hov { &text_pri } else { &text_sec },
    );
    hit_map.power_menu_buttons.push((
        quit_r,
        HomeHitAction::PowerAction(PowerMenuAction::QuitBloodShard),
    ));

    Ok(())
}

unsafe fn draw_power_row_icon(
    ctx: &ID2D1DeviceContext,
    solid_brush: &ID2D1SolidColorBrush,
    act: PowerMenuAction,
    cx: f32,
    cy: f32,
    col: D2D1_COLOR_F,
) -> windows::core::Result<()> {
    solid_brush.SetColor(&col);
    match act {
        PowerMenuAction::Lock => {
            // Shackle + lock body
            ctx.DrawRoundedRectangle(
                &to_rounded(BsRect {
                    x: cx - 3.2,
                    y: cy - 5.5,
                    w: 6.4,
                    h: 5.5,
                    radius: 3.0,
                }),
                solid_brush,
                1.4,
                None,
            );
            ctx.FillRoundedRectangle(
                &to_rounded(BsRect {
                    x: cx - 4.8,
                    y: cy - 1.2,
                    w: 9.6,
                    h: 6.6,
                    radius: 2.0,
                }),
                solid_brush,
            );
        }
        PowerMenuAction::Sleep => {
            // Sleek crescent moon arc
            let rad = 5.2f32;
            for i in 0..14usize {
                let a0 = (45.0f32 + 230.0 * (i as f32 / 14.0)).to_radians();
                let a1 = (45.0f32 + 230.0 * ((i + 1) as f32 / 14.0)).to_radians();
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: cx + a0.cos() * rad,
                        y: cy + a0.sin() * rad,
                    },
                    D2D_POINT_2F {
                        x: cx + a1.cos() * rad,
                        y: cy + a1.sin() * rad,
                    },
                    solid_brush,
                    1.55,
                    None,
                );
            }
            ctx.DrawLine(
                D2D_POINT_2F { x: cx + 2.8, y: cy - 3.6 },
                D2D_POINT_2F { x: cx + 1.0, y: cy + 0.5 },
                solid_brush,
                1.4,
                None,
            );
            ctx.DrawLine(
                D2D_POINT_2F { x: cx + 1.0, y: cy + 0.5 },
                D2D_POINT_2F { x: cx + 3.6, y: cy + 3.6 },
                solid_brush,
                1.4,
                None,
            );
        }
        PowerMenuAction::SignOut => {
            // Door bracket + right arrow
            ctx.DrawLine(
                D2D_POINT_2F { x: cx - 4.5, y: cy - 5.0 },
                D2D_POINT_2F { x: cx - 4.5, y: cy + 5.0 },
                solid_brush,
                1.5,
                None,
            );
            ctx.DrawLine(
                D2D_POINT_2F { x: cx - 4.5, y: cy - 5.0 },
                D2D_POINT_2F { x: cx - 0.5, y: cy - 5.0 },
                solid_brush,
                1.5,
                None,
            );
            ctx.DrawLine(
                D2D_POINT_2F { x: cx - 4.5, y: cy + 5.0 },
                D2D_POINT_2F { x: cx - 0.5, y: cy + 5.0 },
                solid_brush,
                1.5,
                None,
            );
            ctx.DrawLine(
                D2D_POINT_2F { x: cx - 1.0, y: cy },
                D2D_POINT_2F { x: cx + 5.2, y: cy },
                solid_brush,
                1.5,
                None,
            );
            ctx.DrawLine(
                D2D_POINT_2F { x: cx + 2.4, y: cy - 2.8 },
                D2D_POINT_2F { x: cx + 5.2, y: cy },
                solid_brush,
                1.5,
                None,
            );
            ctx.DrawLine(
                D2D_POINT_2F { x: cx + 2.4, y: cy + 2.8 },
                D2D_POINT_2F { x: cx + 5.2, y: cy },
                solid_brush,
                1.5,
                None,
            );
        }
        PowerMenuAction::Restart => {
            // Circular arrow
            let rad = 5.0f32;
            for i in 0..16usize {
                let a0 = (-35.0f32 + 295.0 * (i as f32 / 16.0)).to_radians();
                let a1 = (-35.0f32 + 295.0 * ((i + 1) as f32 / 16.0)).to_radians();
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: cx + a0.cos() * rad,
                        y: cy + a0.sin() * rad,
                    },
                    D2D_POINT_2F {
                        x: cx + a1.cos() * rad,
                        y: cy + a1.sin() * rad,
                    },
                    solid_brush,
                    1.5,
                    None,
                );
            }
            ctx.DrawLine(
                D2D_POINT_2F { x: cx + 4.0, y: cy - 5.2 },
                D2D_POINT_2F { x: cx + 4.2, y: cy - 1.8 },
                solid_brush,
                1.5,
                None,
            );
            ctx.DrawLine(
                D2D_POINT_2F { x: cx + 1.0, y: cy - 2.0 },
                D2D_POINT_2F { x: cx + 4.2, y: cy - 1.8 },
                solid_brush,
                1.5,
                None,
            );
        }
        PowerMenuAction::ShutDown => {
            draw_power_icon_glyph(ctx, solid_brush, 0, cx, cy, col, 0.0)?;
        }
        PowerMenuAction::QuitBloodShard => {
            ctx.DrawLine(
                D2D_POINT_2F { x: cx - 3.8, y: cy - 3.8 },
                D2D_POINT_2F { x: cx + 3.8, y: cy + 3.8 },
                solid_brush,
                1.6,
                None,
            );
            ctx.DrawLine(
                D2D_POINT_2F { x: cx + 3.8, y: cy - 3.8 },
                D2D_POINT_2F { x: cx - 3.8, y: cy + 3.8 },
                solid_brush,
                1.6,
                None,
            );
        }
    }
    Ok(())
}

fn format_mmss(secs: f32) -> String {
    let total = secs.max(0.0).round() as u32;
    let m = total / 60;
    let s = total % 60;
    format!("{m}:{s:02}")
}
