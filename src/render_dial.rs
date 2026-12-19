use crate::draw::{
    blend_rgb, downsample_2x, draw_text, fill_circle, fill_polygon, fill_rounded_rect,
    fill_semicircle_top, fit_font_size, lerp_rgba, measure_text_px, stroke_arc, stroke_circle,
    stroke_line, stroke_rounded_rect, TextAlign,
};
use crate::game_art::{blit_premultiplied, get_cached_backdrop, BackdropMode, ResolvedGameArt};
use crate::icons::{draw_badge, draw_resolved_icon, draw_symbolic_icon, BadgeKind, SymIcon};
use crate::wc_client::StereoPeak;
use std::time::Instant;
use tiny_skia::Pixmap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialStyle {
    Wave,
    Dx,
}

impl DialStyle {
    pub fn from_str(s: &str) -> Self {
        if s.eq_ignore_ascii_case("dx") {
            Self::Dx
        } else {
            Self::Wave
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeFormat {
    Percent,
    Db,
}

impl VolumeFormat {
    pub fn from_str(s: &str) -> Self {
        if s.eq_ignore_ascii_case("db") {
            Self::Db
        } else {
            Self::Percent
        }
    }
}

pub fn format_volume(vol: i32, muted: bool, fmt: VolumeFormat) -> String {
    if muted {
        return "MUTE".to_string();
    }
    match fmt {
        VolumeFormat::Percent => format!("{}%", vol.clamp(0, 100)),
        VolumeFormat::Db => {
            if vol <= 0 {
                "-inf dB".to_string()
            } else if vol >= 100 {
                "0.0 dB".to_string()
            } else {
                let db = 20.0 * ((vol.max(1) as f64) / 100.0).log10();
                format!("{db:.1} dB")
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct DialVuAnim {
    pub peak_l: f32,
    pub peak_r: f32,
    pub peak_hold: f32,
    pub peak_hold_at: Option<Instant>,
    pub last_adjust_at: Option<Instant>,
}

impl DialVuAnim {
    /// Critically damped broadcast ballistics matching WaveController's 30 FPS dial feel.
    pub fn step(&mut self, raw: StereoPeak, live_enabled: bool, muted: bool, now: Instant) {
        if live_enabled && !muted {
            let rl = raw.left.clamp(0.0, 1.0);
            let rr = raw.right.clamp(0.0, 1.0);
            if rl > self.peak_l {
                self.peak_l = (self.peak_l + (rl - self.peak_l) * 0.45).min(1.0);
            } else {
                self.peak_l = (self.peak_l + (rl - self.peak_l) * 0.20).max(0.0);
                if self.peak_l < 0.005 {
                    self.peak_l = 0.0;
                }
            }
            if rr > self.peak_r {
                self.peak_r = (self.peak_r + (rr - self.peak_r) * 0.45).min(1.0);
            } else {
                self.peak_r = (self.peak_r + (rr - self.peak_r) * 0.20).max(0.0);
                if self.peak_r < 0.005 {
                    self.peak_r = 0.0;
                }
            }
            let p = self.peak_l.max(self.peak_r);
            if p >= self.peak_hold {
                self.peak_hold = p;
                self.peak_hold_at = Some(now);
            } else if self
                .peak_hold_at
                .map(|t| now.duration_since(t).as_secs_f32() > 1.2)
                .unwrap_or(true)
            {
                self.peak_hold = (self.peak_hold - 0.03).max(p);
                if self.peak_hold < 0.005 {
                    self.peak_hold = 0.0;
                }
            }
        } else {
            if self.peak_l > 0.0 || self.peak_r > 0.0 {
                self.peak_l = (self.peak_l * 0.86 - 0.006).max(0.0);
                self.peak_r = (self.peak_r * 0.86 - 0.006).max(0.0);
            }
            if self.peak_hold > 0.0 {
                self.peak_hold = (self.peak_hold - 0.04).max(0.0);
            }
        }
    }

    pub fn is_adjusting(&self, now: Instant) -> bool {
        self.last_adjust_at
            .map(|t| now.duration_since(t).as_secs_f32() < 2.0)
            .unwrap_or(false)
    }

    pub fn is_active(&self, now: Instant) -> bool {
        self.peak_l > 0.004 || self.peak_r > 0.004 || self.peak_hold > 0.004 || self.is_adjusting(now)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct WavePalette {
    pub is_dark: bool,
    pub bg_outer: [u8; 4],
    pub card_bg: [u8; 4],
    pub card_border: [u8; 4],
    pub text_primary: [u8; 4],
    pub text_secondary: [u8; 4],
    pub track_recessed: [u8; 4],
    pub track_guide: [u8; 4],
    pub knob_body: [u8; 4],
    pub knob_border: [u8; 4],
    pub dial_knob_well: [u8; 4],
    pub dial_knob_body: [u8; 4],
    pub dial_knob_bevel: [u8; 4],
    pub accent: [u8; 4],
}

impl WavePalette {
    pub fn midnight(accent: [u8; 4]) -> Self {
        Self {
            is_dark: true,
            bg_outer: [17, 17, 20, 255],
            card_bg: [29, 29, 36, 255],
            card_border: [255, 255, 255, 22],
            text_primary: [228, 228, 231, 255],
            text_secondary: [161, 161, 170, 255],
            track_recessed: [18, 18, 24, 255],
            track_guide: [45, 45, 58, 255],
            knob_body: accent,
            knob_border: [255, 255, 255, 225],
            dial_knob_well: [22, 22, 28, 255],
            dial_knob_body: [36, 37, 46, 255],
            dial_knob_bevel: [62, 65, 80, 255],
            accent,
        }
    }

    pub fn system_dark(accent: [u8; 4]) -> Self {
        Self {
            is_dark: true,
            bg_outer: [26, 26, 30, 255],
            card_bg: [40, 40, 48, 255],
            card_border: [255, 255, 255, 26],
            text_primary: [240, 240, 245, 255],
            text_secondary: [170, 170, 180, 255],
            track_recessed: [20, 20, 26, 255],
            track_guide: [55, 55, 68, 255],
            knob_body: accent,
            knob_border: [255, 255, 255, 225],
            dial_knob_well: [26, 26, 32, 255],
            dial_knob_body: [48, 49, 58, 255],
            dial_knob_bevel: [72, 74, 88, 255],
            accent,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct HardwareTelemetry {
    pub is_online: bool,
    pub phantom_48v: bool,
}

pub struct DialRenderParams<'a> {
    pub style: DialStyle,
    pub volume_format: VolumeFormat,
    pub title: &'a str,
    pub subtitle: &'a str,
    pub icon_ident: &'a str,
    pub volume: i32,
    pub muted: bool,
    pub live_meter: bool,
    pub peak_l: f32,
    pub peak_r: f32,
    pub peak_hold: f32,
    pub is_adjusting: bool,
    pub hide_type_badge: bool,
    pub badge_kind: BadgeKind,
    pub default_badge: &'a str,
    pub hardware: Option<HardwareTelemetry>,
    pub link_supported: bool,
    pub is_linked: bool,
    pub palette: WavePalette,
    pub device_flash: Option<&'a str>,
    pub game_art: Option<&'a ResolvedGameArt>,
}

fn draw_lightning_bolt(pm: &mut Pixmap, cx: f32, cy: f32, s: f32, col: [u8; 4]) {
    let pts = [
        (cx + 1.0 * s, cy - 5.2 * s),
        (cx - 3.6 * s, cy + 0.5 * s),
        (cx - 0.5 * s, cy + 0.5 * s),
        (cx - 1.9 * s, cy + 5.2 * s),
        (cx + 3.6 * s, cy - 0.5 * s),
        (cx + 0.5 * s, cy - 0.5 * s),
    ];
    fill_polygon(pm, &pts, col);
}

fn draw_speaker_icon(pm: &mut Pixmap, cx: f32, cy: f32, s: f32, muted: bool, col: [u8; 4]) {
    fill_rounded_rect(pm, cx - 7.0 * s, cy - 3.5 * s, 3.8 * s, 7.0 * s, 0.8 * s, col);
    fill_polygon(
        pm,
        &[
            (cx - 3.5 * s, cy - 3.5 * s),
            (cx + 1.2 * s, cy - 7.0 * s),
            (cx + 1.2 * s, cy + 7.0 * s),
            (cx - 3.5 * s, cy + 3.5 * s),
        ],
        col,
    );
    if !muted {
        stroke_arc(pm, cx + 1.2 * s, cy, 4.4 * s, -52.0, 104.0, col, 1.5 * s);
        stroke_arc(pm, cx + 1.2 * s, cy, 7.2 * s, -44.0, 88.0, col, 1.5 * s);
    } else {
        stroke_line(
            pm,
            cx - 8.0 * s,
            cy - 8.0 * s,
            cx + 8.0 * s,
            cy + 8.0 * s,
            [239, 68, 68, 255],
            2.1 * s,
        );
    }
}

fn draw_default_pill(pm: &mut Pixmap, x: f32, y: f32, text: &str, s: f32, right_align: bool) -> f32 {
    let font_sz = 10.0 * s;
    let tw = measure_text_px(text, font_sz, true);
    let pad_x = 6.0 * s;
    let bw = tw + pad_x * 2.0;
    let bh = 14.0 * s;
    let bx1 = if right_align { x - bw } else { x };
    fill_rounded_rect(pm, bx1, y, bw, bh, 4.0 * s, [30, 70, 42, 255]);
    stroke_rounded_rect(pm, bx1, y, bw, bh, 4.0 * s, [74, 222, 128, 190], 1.1 * s);
    draw_text(
        pm,
        text,
        bx1 + bw * 0.5,
        y + bh * 0.76,
        font_sz,
        bw - 4.0 * s,
        true,
        TextAlign::Center,
        [74, 222, 128, 255],
        false,
    );
    bw
}

fn draw_mix_overlay_pill(
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    text: &str,
    s: f32,
    accent: [u8; 4],
    max_w: f32,
    right_align: bool,
) {
    let font_sz = 9.0 * s;
    let tw = measure_text_px(text, font_sz, true).min((max_w - 12.0 * s).max(22.0 * s));
    let bw = (tw + 12.0 * s).min(max_w);
    let bh = 14.5 * s;
    let bx = if right_align { x - bw } else { x };
    fill_rounded_rect(pm, bx, y, bw, bh, 4.5 * s, [12, 13, 20, 210]);
    stroke_rounded_rect(
        pm,
        bx,
        y,
        bw,
        bh,
        4.5 * s,
        [accent[0], accent[1], accent[2], 210],
        1.1 * s,
    );
    draw_text(
        pm,
        text,
        bx + bw * 0.5,
        y + bh * 0.74,
        font_sz,
        bw - 6.0 * s,
        true,
        TextAlign::Center,
        [244, 246, 252, 255],
        false,
    );
}

fn draw_link_button(
    pm: &mut Pixmap,
    x1: f32,
    y1: f32,
    w: f32,
    h: f32,
    s: f32,
    is_linked: bool,
    accent: [u8; 4],
) {
    let (bg, border, border_w, tint) = if is_linked {
        (
            blend_rgb(accent, [24, 26, 34, 255], 0.28),
            accent,
            1.3 * s,
            [255, 255, 255, 248],
        )
    } else {
        ([35, 37, 42, 255], [75, 80, 92, 185], 1.0 * s, [150, 156, 172, 235])
    };
    fill_rounded_rect(pm, x1, y1, w, h, 5.0 * s, bg);
    stroke_rounded_rect(pm, x1, y1, w, h, 5.0 * s, border, border_w);
    let ico = if is_linked {
        SymIcon::Link
    } else {
        SymIcon::Unlink
    };
    draw_symbolic_icon(
        pm,
        ico,
        x1 + w * 0.5,
        y1 + h * 0.5,
        (16.0 * s) as u32,
        tint,
    );
}

fn draw_48v_badge(pm: &mut Pixmap, x1: f32, y1: f32, w: f32, h: f32, s: f32, active: bool) {
    let cy = y1 + h * 0.5;
    if active {
        fill_rounded_rect(pm, x1, y1, w, h, 5.0 * s, [48, 34, 16, 255]);
        stroke_rounded_rect(pm, x1, y1, w, h, 5.0 * s, [245, 158, 11, 235], 1.3 * s);
        draw_lightning_bolt(pm, x1 + 10.5 * s, cy, s, [251, 191, 36, 255]);
        draw_text(
            pm,
            "48V",
            x1 + w * 0.63,
            cy + 4.3 * s,
            11.5 * s,
            w - 14.0 * s,
            true,
            TextAlign::Center,
            [251, 191, 36, 255],
            false,
        );
    } else {
        fill_rounded_rect(pm, x1, y1, w, h, 5.0 * s, [35, 37, 42, 255]);
        stroke_rounded_rect(pm, x1, y1, w, h, 5.0 * s, [80, 85, 96, 185], 1.0 * s);
        draw_text(
            pm,
            "48V",
            x1 + w * 0.5,
            cy + 4.3 * s,
            11.5 * s,
            w - 6.0 * s,
            true,
            TextAlign::Center,
            [162, 168, 178, 255],
            false,
        );
    }
}

pub fn render_volume_dial_2x(p: &DialRenderParams<'_>) -> Pixmap {
    match p.style {
        DialStyle::Wave => render_volume_dial_wave_2x(p),
        DialStyle::Dx => render_volume_dial_dx_2x(p),
    }
}

pub fn render_volume_dial(p: &DialRenderParams<'_>) -> Pixmap {
    downsample_2x(&render_volume_dial_2x(p))
}

fn render_volume_dial_wave_2x(p: &DialRenderParams<'_>) -> Pixmap {
    let s = 2.0f32;
    let w = 200.0 * s;
    let h = 100.0 * s;
    let mut pm = Pixmap::new(w as u32, h as u32).unwrap();
    let pal = p.palette;

    // 1. Card container (matches WaveController Midnight / System card)
    fill_rounded_rect(&mut pm, 0.0, 0.0, w, h, 0.0, pal.bg_outer);
    let card_x1 = 1.0 * s;
    let card_y1 = 1.0 * s;
    let card_w = w - 2.0 * s;
    let card_h = h - 2.0 * s;
    let border_col = if p.muted {
        [239, 68, 68, 235]
    } else {
        pal.card_border
    };
    let border_w = if p.muted { 1.8 * s } else { 1.2 * s };
    fill_rounded_rect(&mut pm, card_x1, card_y1, card_w, card_h, 10.0 * s, pal.card_bg);

    let mut has_game_art = false;
    let mut hide_title = false;
    if let Some(art) = p.game_art {
        let mode = if art.hide_title_overlay {
            BackdropMode::WaveClean
        } else {
            BackdropMode::WaveWithTitle
        };
        if let Some(bg) = get_cached_backdrop(
            art,
            card_w.round() as u32,
            card_h.round() as u32,
            10.0 * s,
            mode,
            p.muted,
        ) {
            blit_premultiplied(&mut pm, &bg, card_x1.round() as i32, card_y1.round() as i32);
            has_game_art = true;
            hide_title = art.hide_title_overlay;
        }
    }
    stroke_rounded_rect(&mut pm, card_x1, card_y1, card_w, card_h, 10.0 * s, border_col, border_w);

    // 2. Header Row: Icon + Title/Subtitle + Right Badges
    let has_sub = !p.subtitle.is_empty();
    let icon_sz = 24.0 * s;
    let icon_x = card_x1 + 9.0 * s;
    let icon_y = if has_sub {
        card_y1 + 10.0 * s
    } else {
        card_y1 + 14.0 * s
    };
    let icon_cx = icon_x + icon_sz * 0.5;
    let icon_cy = icon_y + icon_sz * 0.5;

    let sym_tint = if pal.is_dark || has_game_art {
        [244, 246, 252, 255]
    } else {
        [36, 38, 46, 255]
    };
    if !has_game_art {
        if !draw_resolved_icon(
            &mut pm,
            p.icon_ident,
            icon_cx,
            icon_cy,
            icon_sz as u32,
            sym_tint,
            pal.is_dark,
        ) {
            fill_circle(&mut pm, icon_cx, icon_cy, icon_sz * 0.5, [42, 46, 58, 255]);
            let fallback = if p.hardware.is_some() {
                SymIcon::Mic
            } else {
                SymIcon::VolumeHigh
            };
            draw_symbolic_icon(&mut pm, fallback, icon_cx, icon_cy, (15.0 * s) as u32, sym_tint);
        }
    }

    // Right column badges (48V + Link, Link + Type Badge, or Type Badge)
    let bx2 = (card_x1 + card_w) - 10.0 * s;
    let has_default = !p.default_badge.is_empty();
    let show_type_badge = !p.hide_type_badge && !has_default && !(has_game_art && hide_title);
    let mut right_reserved = 0.0f32;

    if let Some(hw) = p.hardware {
        let bw = 44.0 * s;
        let bh = 18.0 * s;
        let bx1 = bx2 - bw;
        let by1 = card_y1 + 9.0 * s;
        draw_48v_badge(&mut pm, bx1, by1, bw, bh, s, hw.phantom_48v);
        if p.link_supported {
            draw_link_button(&mut pm, bx1, by1 + bh + 4.0 * s, bw, bh, s, p.is_linked, pal.accent);
        }
        right_reserved = bw + 8.0 * s;
    } else if p.link_supported {
        let lw = 32.0 * s;
        let lh = 18.0 * s;
        let lx1 = bx2 - lw;
        let ly1 = card_y1 + 9.0 * s;
        draw_link_button(&mut pm, lx1, ly1, lw, lh, s, p.is_linked, pal.accent);
        right_reserved = lw + 8.0 * s;

        if show_type_badge {
            let b_sz = 22.0 * s;
            let tbx_cx = lx1 - 6.0 * s - b_sz * 0.5;
            let tby_cy = ly1 + lh * 0.5;
            draw_badge(&mut pm, p.badge_kind, tbx_cx, tby_cy, b_sz as u32);
            right_reserved = (bx2 - (lx1 - 6.0 * s - b_sz)) + 6.0 * s;
        }
    } else if show_type_badge {
        let b_sz = 30.0 * s;
        let bcx = bx2 - b_sz * 0.5;
        let bcy = card_y1 + 9.0 * s + b_sz * 0.5;
        draw_badge(&mut pm, p.badge_kind, bcx, bcy, b_sz as u32);
        right_reserved = b_sz + 8.0 * s;
    }

    // Title, Subtitle, & Default Output/Input Pill
    let title_x = if has_game_art {
        card_x1 + 10.0 * s
    } else {
        icon_x + icon_sz + 8.0 * s
    };
    let max_text_w = ((card_x1 + card_w) - 10.0 * s - right_reserved - title_x).max(32.0 * s);
    let title_col = if has_game_art {
        [250, 252, 255, 255]
    } else {
        pal.text_primary
    };
    let sub_base_col = if has_game_art {
        [216, 222, 234, 255]
    } else {
        pal.text_secondary
    };

    if has_game_art && hide_title {
        // Poster mode: artwork carries the official game logo; on SubMix tuck a sleek
        // right-aligned mix pill in the open top-right corner so centered logos stay unobstructed.
        if has_sub && !p.subtitle.eq_ignore_ascii_case("master") {
            let pill_txt = p.device_flash.unwrap_or(p.subtitle);
            let pill_right = if p.link_supported {
                bx2 - right_reserved
            } else {
                bx2
            };
            draw_mix_overlay_pill(&mut pm, pill_right, card_y1 + 7.5 * s, pill_txt, s, pal.accent, 88.0 * s, true);
        }
    } else if has_sub {
        draw_text(
            &mut pm,
            p.title,
            title_x,
            card_y1 + 21.5 * s,
            14.0 * s,
            max_text_w,
            true,
            TextAlign::Left,
            title_col,
            has_game_art,
        );
        let sub_disp = p.device_flash.unwrap_or(p.subtitle);
        let sub_col = if p.device_flash.is_some() {
            pal.accent
        } else {
            sub_base_col
        };
        draw_text(
            &mut pm,
            sub_disp,
            title_x,
            card_y1 + 36.5 * s,
            11.5 * s,
            max_text_w,
            p.device_flash.is_some(),
            TextAlign::Left,
            sub_col,
            has_game_art,
        );
        if has_default && !p.hide_type_badge {
            draw_default_pill(&mut pm, title_x, card_y1 + 41.5 * s, p.default_badge, s, false);
        }
    } else {
        draw_text(
            &mut pm,
            p.title,
            title_x,
            icon_cy + 5.0 * s,
            14.0 * s,
            max_text_w,
            true,
            TextAlign::Left,
            title_col,
            has_game_art,
        );
        if has_default && !p.hide_type_badge {
            draw_default_pill(&mut pm, title_x, card_y1 + 38.0 * s, p.default_badge, s, false);
        }
    }

    // 3. Bottom Row: Speaker + Twin Stereo VU Fader + Readout
    let slider_y = card_y1 + 74.0 * s;
    let spk_cx = card_x1 + 16.0 * s;
    let spk_col = if p.muted {
        [239, 68, 68, 255]
    } else if has_game_art {
        [236, 240, 248, 255]
    } else {
        pal.text_secondary
    };
    draw_speaker_icon(&mut pm, spk_cx, slider_y, s, p.muted, spk_col);

    let pct_x = (card_x1 + card_w) - 10.0 * s;
    let vol_text = format_volume(p.volume, p.muted, p.volume_format);
    let vol_col = if p.muted {
        [239, 68, 68, 255]
    } else if has_game_art {
        [252, 253, 255, 255]
    } else {
        pal.text_primary
    };
    let vol_font_sz = if p.volume_format == VolumeFormat::Db && !p.muted {
        12.5 * s
    } else {
        14.5 * s
    };
    draw_text(
        &mut pm,
        &vol_text,
        pct_x,
        slider_y + 5.0 * s,
        vol_font_sz,
        62.0 * s,
        true,
        TextAlign::Right,
        vol_col,
        has_game_art,
    );
    let readout_w = measure_text_px(&vol_text, vol_font_sz, true).min(62.0 * s);

    let track_x1 = spk_cx + 16.0 * s;
    let track_x2 = (pct_x - readout_w - 10.0 * s).max(track_x1 + 24.0 * s);
    let track_w = track_x2 - track_x1;

    let bar_h = 3.2 * s;
    let bar_gap = 3.0 * s;
    let bar_r = 1.6 * s;
    let top_y = slider_y - bar_h - bar_gap * 0.5;
    let bot_y = slider_y + bar_gap * 0.5;

    // Recessed tracks
    fill_rounded_rect(&mut pm, track_x1, top_y, track_w, bar_h, bar_r, pal.track_recessed);
    fill_rounded_rect(&mut pm, track_x1, bot_y, track_w, bar_h, bar_r, pal.track_recessed);

    // Active volume guide track up to thumb
    let vol_pct = (p.volume.clamp(0, 100) as f32) / 100.0;
    let vol_x = track_x1 + track_w * vol_pct;
    let guide_w = (vol_x - track_x1).max(0.0);
    if guide_w > 1.0 {
        let guide_col = if p.muted {
            [82, 52, 56, 255]
        } else {
            pal.track_guide
        };
        fill_rounded_rect(&mut pm, track_x1, top_y, guide_w, bar_h, bar_r, guide_col);
        fill_rounded_rect(&mut pm, track_x1, bot_y, guide_w, bar_h, bar_r, guide_col);
    }

    // Live stereo VU bars strictly bounded by volume thumb position (Zero-Bleed Contract)
    if !p.muted && p.live_meter && vol_pct > 0.0 && (p.peak_l > 0.01 || p.peak_r > 0.01) {
        let p65 = track_x1 + track_w * 0.65;
        let p85 = track_x1 + track_w * 0.85;
        let draw_channel = |pm: &mut Pixmap, y: f32, peak_val: f32| {
            let eff = peak_val.clamp(0.0, 1.0).min(vol_pct);
            let mx = (track_x1 + track_w * eff).min(vol_x);
            if mx <= track_x1 + 0.5 {
                return;
            }
            // Green zone (0-65%)
            let gx2 = mx.min(p65);
            if gx2 > track_x1 {
                fill_rounded_rect(pm, track_x1, y, gx2 - track_x1, bar_h, bar_r, [61, 179, 86, 255]);
            }
            // Yellow zone (65-85%)
            if mx > p65 {
                let yx2 = mx.min(p85);
                fill_rounded_rect(pm, p65, y, yx2 - p65, bar_h, 0.0, [242, 191, 51, 255]);
            }
            // Red zone (85-100%)
            if mx > p85 {
                fill_rounded_rect(pm, p85, y, mx - p85, bar_h, bar_r, [242, 76, 64, 255]);
            }
        };
        draw_channel(&mut pm, top_y, p.peak_l);
        draw_channel(&mut pm, bot_y, p.peak_r);
    }

    // Fader thumb knob
    let thumb_r = 6.4 * s;
    fill_circle(&mut pm, vol_x, slider_y + 1.5 * s, thumb_r, [0, 0, 0, 95]);
    let knob_col = if p.muted {
        [78, 78, 88, 255]
    } else {
        pal.knob_body
    };
    fill_circle(&mut pm, vol_x, slider_y, thumb_r, knob_col);
    stroke_circle(&mut pm, vol_x, slider_y, thumb_r, pal.knob_border, 1.2 * s);

    pm
}

fn render_volume_dial_dx_2x(p: &DialRenderParams<'_>) -> Pixmap {
    let s = 2.0f32;
    let w = 200.0 * s;
    let h = 100.0 * s;
    let mut pm = Pixmap::new(w as u32, h as u32).unwrap();
    let pal = p.palette;

    // 1. Card container
    fill_rounded_rect(&mut pm, 0.0, 0.0, w, h, 0.0, pal.bg_outer);
    let card_x1 = 1.0 * s;
    let card_y1 = 1.0 * s;
    let card_w = w - 2.0 * s;
    let card_h = h - 2.0 * s;
    fill_rounded_rect(&mut pm, card_x1, card_y1, card_w, card_h, 10.0 * s, pal.card_bg);

    let mut has_game_art = false;
    let mut hide_title = false;
    if let Some(art) = p.game_art {
        let mode = if art.hide_title_overlay {
            BackdropMode::DxClean
        } else {
            BackdropMode::DxWithTitle
        };
        if let Some(bg) = get_cached_backdrop(
            art,
            card_w.round() as u32,
            card_h.round() as u32,
            10.0 * s,
            mode,
            p.muted,
        ) {
            blit_premultiplied(&mut pm, &bg, card_x1.round() as i32, card_y1.round() as i32);
            has_game_art = true;
            hide_title = art.hide_title_overlay;
        }
    }
    if p.muted && !has_game_art {
        fill_rounded_rect(&mut pm, card_x1, card_y1, card_w, card_h, 10.0 * s, [239, 68, 68, 42]);
    }
    let dx_border_col = if p.muted {
        [239, 68, 68, 235]
    } else {
        pal.card_border
    };
    stroke_rounded_rect(
        &mut pm,
        card_x1,
        card_y1,
        card_w,
        card_h,
        10.0 * s,
        dx_border_col,
        if p.muted { 1.8 * s } else { 1.2 * s },
    );

    // 2. 9-Tick Radial Scale & Recessed Arc Track
    let cx = 70.0 * s;
    let cy = 104.0 * s;
    let r_outer = 44.0 * s;
    let r_inner = 39.0 * s;
    let r_arc = 47.5 * s;
    let arc_w = 7.0 * s;

    for (i, deg) in [210.0f32, 225.0, 240.0, 255.0, 270.0, 285.0, 300.0, 315.0, 330.0]
        .iter()
        .enumerate()
    {
        let rad = deg.to_radians();
        let (r0, r1, tw, tcol) = if i % 2 == 0 {
            (
                54.0 * s,
                63.0 * s,
                2.0 * s,
                if has_game_art {
                    [224, 228, 238, 240]
                } else if pal.is_dark {
                    [150, 154, 165, 255]
                } else {
                    [120, 124, 135, 255]
                },
            )
        } else {
            (
                56.0 * s,
                61.0 * s,
                1.4 * s,
                if has_game_art {
                    [172, 178, 190, 215]
                } else if pal.is_dark {
                    [100, 104, 115, 255]
                } else {
                    [170, 174, 185, 255]
                },
            )
        };
        stroke_line(
            &mut pm,
            cx + r0 * rad.cos(),
            cy + r0 * rad.sin(),
            cx + r1 * rad.cos(),
            cy + r1 * rad.sin(),
            tcol,
            tw,
        );
    }

    // Recessed arc track (210° -> 330°)
    stroke_arc(&mut pm, cx, cy, r_arc, 210.0, 120.0, pal.track_recessed, arc_w);

    // 3. Right-Column Telemetry / Badges / Volume Readout
    let vol_text = format_volume(p.volume, p.muted, p.volume_format);
    let vol_col = if p.muted {
        [239, 68, 68, 255]
    } else {
        [255, 255, 255, 255]
    };
    let has_default = !p.default_badge.is_empty();
    let right_bound: f32;

    if let Some(hw) = p.hardware {
        let sx = 165.0 * s;
        // Slot 1: Online/Offline pill
        let (s1_w, s1_h) = (54.0 * s, 20.0 * s);
        let s1_y = 33.0 * s;
        if hw.is_online {
            fill_rounded_rect(&mut pm, sx - s1_w * 0.5, s1_y - s1_h * 0.5, s1_w, s1_h, 5.0 * s, [24, 52, 34, 255]);
            stroke_rounded_rect(&mut pm, sx - s1_w * 0.5, s1_y - s1_h * 0.5, s1_w, s1_h, 5.0 * s, [52, 128, 68, 205], 1.2 * s);
            draw_text(&mut pm, "Online", sx, s1_y + 4.0 * s, 11.0 * s, s1_w - 6.0 * s, true, TextAlign::Center, [74, 222, 128, 255], false);
        } else {
            fill_rounded_rect(&mut pm, sx - s1_w * 0.5, s1_y - s1_h * 0.5, s1_w, s1_h, 5.0 * s, [50, 36, 18, 255]);
            stroke_rounded_rect(&mut pm, sx - s1_w * 0.5, s1_y - s1_h * 0.5, s1_w, s1_h, 5.0 * s, [180, 120, 20, 205], 1.2 * s);
            draw_text(&mut pm, "Offline", sx, s1_y + 4.0 * s, 11.0 * s, s1_w - 6.0 * s, true, TextAlign::Center, [251, 191, 36, 255], false);
        }

        // Slot 2: 48V Badge
        let (s2_w, s2_h) = (54.0 * s, 23.0 * s);
        let s2_y = 59.0 * s;
        draw_48v_badge(&mut pm, sx - s2_w * 0.5, s2_y - s2_h * 0.5, s2_w, s2_h, s, hw.phantom_48v);

        // Slot 3: Volume readout
        let v_sz = if p.volume_format == VolumeFormat::Db && !p.muted { 14.0 * s } else { 18.0 * s };
        draw_text(&mut pm, &vol_text, sx, 90.0 * s, v_sz, 64.0 * s, true, TextAlign::Center, vol_col, false);
        right_bound = 135.0 * s;
    } else {
        let v_sz = if p.volume_format == VolumeFormat::Db && !p.muted { 14.5 * s } else { 19.0 * s };
        draw_text(&mut pm, &vol_text, 164.0 * s, 86.0 * s, v_sz, 68.0 * s, true, TextAlign::Center, vol_col, has_game_art);

        if !p.hide_type_badge && !(has_game_art && hide_title) {
            if has_default {
                let bw = draw_default_pill(&mut pm, 190.0 * s, 9.0 * s, p.default_badge, s, true);
                right_bound = 186.0 * s - bw;
            } else {
                let b_sz = 30.0 * s;
                draw_badge(&mut pm, p.badge_kind, 190.0 * s - b_sz * 0.5, 9.0 * s + b_sz * 0.5, b_sz as u32);
                right_bound = 155.0 * s;
            }
        } else {
            right_bound = 190.0 * s;
        }
    }

    // 4. Top-Left Icon + Title & Subtitle
    let has_sub = !p.subtitle.is_empty();
    let icon_sz = 26.0 * s;
    let icon_cx = 12.0 * s + icon_sz * 0.5;
    let icon_cy = if has_sub { 19.0 * s } else { 17.0 * s };
    let sym_tint = [244, 246, 252, 255];
    if !has_game_art {
        if !draw_resolved_icon(
            &mut pm,
            p.icon_ident,
            icon_cx,
            icon_cy,
            icon_sz as u32,
            sym_tint,
            pal.is_dark,
        ) {
            draw_speaker_icon(&mut pm, icon_cx, icon_cy, s * 0.85, p.muted, [110, 130, 150, 255]);
        }
    }

    let left_bound = if has_game_art { 11.0 * s } else { 44.0 * s };
    let max_title_w = (right_bound - left_bound - 4.0 * s).max(28.0 * s);
    let title_sz = fit_font_size(p.title, 14.0 * s, 10.0 * s, max_title_w, true);
    if has_game_art && hide_title {
        if has_sub && !p.subtitle.eq_ignore_ascii_case("master") {
            let pill_txt = p.device_flash.unwrap_or(p.subtitle);
            draw_mix_overlay_pill(&mut pm, 190.0 * s, 8.0 * s, pill_txt, s, pal.accent, 88.0 * s, true);
        }
    } else if has_sub {
        draw_text(&mut pm, p.title, left_bound, 21.0 * s, title_sz, max_title_w, true, TextAlign::Left, [246, 248, 255, 255], has_game_art);
        let sub_disp = p.device_flash.unwrap_or(p.subtitle);
        let sub_col = if has_game_art { [216, 222, 234, 255] } else { pal.text_secondary };
        draw_text(&mut pm, sub_disp, left_bound, 34.5 * s, 10.5 * s, max_title_w, false, TextAlign::Left, sub_col, has_game_art);
    } else {
        draw_text(&mut pm, p.title, left_bound, 21.5 * s, title_sz, max_title_w, true, TextAlign::Left, [246, 248, 255, 255], has_game_art);
    }

    // 5. Inner Knob Core (Midnight Studio Slate semicircle)
    fill_semicircle_top(&mut pm, cx, cy, r_outer, pal.dial_knob_well);
    fill_semicircle_top(&mut pm, cx, cy, r_inner, pal.dial_knob_body);
    stroke_arc(&mut pm, cx, cy, r_inner, 180.0, 180.0, pal.dial_knob_bevel, 1.3 * s);

    // 6. Active Arc (2.0s white adjustment peek OR green->yellow->red live VU arc OR solid volume arc)
    let vol_pct = (p.volume.clamp(0, 100) as f32) / 100.0;
    if !p.muted {
        if p.is_adjusting {
            let sweep = 120.0 * vol_pct;
            if sweep > 0.5 {
                stroke_arc(&mut pm, cx, cy, r_arc, 210.0, sweep, [255, 255, 255, 255], arc_w);
            }
        } else if p.live_meter {
            let raw_peak = p.peak_l.max(p.peak_r);
            if raw_peak > 0.015 && vol_pct > 0.0 {
                let scaled = raw_peak.min(vol_pct);
                let total_deg = 120.0 * scaled;
                if scaled >= 0.98 {
                    stroke_arc(&mut pm, cx, cy, r_arc, 210.0, total_deg, [255, 34, 34, 255], arc_w);
                } else {
                    // Multi-segment smooth green -> yellow -> red arc gradient
                    let segs = ((total_deg / 3.0).ceil() as usize).clamp(1, 42);
                    let seg_deg = total_deg / segs as f32;
                    for i in 0..segs {
                        let a0 = 210.0 + i as f32 * seg_deg;
                        let frac = ((a0 + seg_deg * 0.5) - 210.0) / 120.0;
                        let col = if frac < 0.65 {
                            [61, 179, 86, 255]
                        } else if frac < 0.85 {
                            lerp_rgba([61, 179, 86, 255], [238, 206, 28, 255], (frac - 0.65) / 0.20)
                        } else {
                            lerp_rgba([238, 206, 28, 255], [255, 50, 18, 255], (frac - 0.85) / 0.15)
                        };
                        stroke_arc(&mut pm, cx, cy, r_arc, a0, seg_deg + 0.6, col, arc_w);
                    }
                }
            }
            if p.peak_hold > 0.04 && vol_pct > 0.0 {
                let h_angle = 210.0 + 120.0 * p.peak_hold.min(vol_pct);
                stroke_arc(&mut pm, cx, cy, r_arc, (h_angle - 1.2).max(210.0), 2.4, [255, 78, 78, 255], arc_w);
            }
        } else {
            let sweep = 120.0 * vol_pct;
            if sweep > 0.5 {
                let col = if p.hardware.map(|h| !h.is_online).unwrap_or(false) {
                    [120, 120, 128, 175]
                } else {
                    [0, 168, 255, 255]
                };
                stroke_arc(&mut pm, cx, cy, r_arc, 210.0, sweep, col, arc_w);
            }
        }
    }

    // 7. Rotating Pointer Notch
    let pt_rad = (210.0 + 120.0 * vol_pct).to_radians();
    let pt_col = if p.muted {
        [239, 68, 68, 255]
    } else if pal.is_dark {
        [255, 255, 255, 255]
    } else {
        [30, 30, 35, 255]
    };
    stroke_line(
        &mut pm,
        cx + 25.0 * s * pt_rad.cos(),
        cy + 25.0 * s * pt_rad.sin(),
        cx + 36.0 * s * pt_rad.cos(),
        cy + 36.0 * s * pt_rad.sin(),
        pt_col,
        2.5 * s,
    );

    // 8. Red Mute Perimeter Border
    if p.muted {
        stroke_rounded_rect(
            &mut pm,
            1.5 * s,
            1.5 * s,
            w - 3.0 * s,
            h - 3.0 * s,
            11.0 * s,
            [255, 59, 48, 255],
            2.0 * s,
        );
    }

    pm
}

/// Renders a 400x200 HiDPI (2x) dial card for Wave Hardware Monitor Mix (Mic <-> PC).
pub fn render_monitor_mix_dial_2x(
    connected: bool,
    hw_online: bool,
    mix_pct: i32,
    pal: WavePalette,
) -> Pixmap {
    let s = 2.0f32;
    let w = 200.0 * s;
    let h = 100.0 * s;
    let mut pm = Pixmap::new(w as u32, h as u32).unwrap();

    fill_rounded_rect(&mut pm, 0.0, 0.0, w, h, 0.0, pal.bg_outer);
    fill_rounded_rect(&mut pm, 1.0 * s, 1.0 * s, w - 2.0 * s, h - 2.0 * s, 10.0 * s, pal.card_bg);
    stroke_rounded_rect(&mut pm, 1.0 * s, 1.0 * s, w - 2.0 * s, h - 2.0 * s, 10.0 * s, pal.card_border, 1.2 * s);

    draw_symbolic_icon(&mut pm, SymIcon::WaveXlr, 24.0 * s, 23.0 * s, (22.0 * s) as u32, pal.text_primary);
    draw_text(&mut pm, "Monitor Mix", 40.0 * s, 22.0 * s, 14.0 * s, 110.0 * s, true, TextAlign::Left, pal.text_primary, false);
    let sub = if !connected {
        "WaveController Offline"
    } else if !hw_online {
        "Hardware Offline"
    } else {
        "Mic ↔ PC Balance"
    };
    draw_text(&mut pm, sub, 40.0 * s, 36.0 * s, 10.5 * s, 140.0 * s, false, TextAlign::Left, pal.text_secondary, false);

    let pct = mix_pct.clamp(0, 100);
    let readout = format!("{pct}% PC");
    draw_text(&mut pm, &readout, 189.0 * s, 22.5 * s, 12.0 * s, 56.0 * s, true, TextAlign::Right, pal.accent, false);

    // Balance bar
    let y = 70.0 * s;
    draw_symbolic_icon(&mut pm, SymIcon::Mic, 20.0 * s, y, (16.0 * s) as u32, pal.text_secondary);
    draw_symbolic_icon(&mut pm, SymIcon::Headphones, 180.0 * s, y, (16.0 * s) as u32, pal.text_secondary);

    let x1 = 36.0 * s;
    let x2 = 164.0 * s;
    let tw = x2 - x1;
    let bh = 6.0 * s;
    fill_rounded_rect(&mut pm, x1, y - bh * 0.5, tw, bh, 3.0 * s, pal.track_recessed);
    // Center tick
    let mid = x1 + tw * 0.5;
    stroke_line(&mut pm, mid, y - 6.0 * s, mid, y + 6.0 * s, [255, 255, 255, 65], 1.2 * s);

    let thumb_x = x1 + tw * (pct as f32 / 100.0);
    let (fx, fw) = if thumb_x >= mid {
        (mid, thumb_x - mid)
    } else {
        (thumb_x, mid - thumb_x)
    };
    if fw > 1.0 {
        fill_rounded_rect(&mut pm, fx, y - bh * 0.5, fw, bh, 2.5 * s, pal.accent);
    }
    fill_circle(&mut pm, thumb_x, y, 6.5 * s, pal.knob_body);
    stroke_circle(&mut pm, thumb_x, y, 6.5 * s, pal.knob_border, 1.3 * s);

    pm
}

/// Renders a 200x100 Stream Deck + dial card for Wave Hardware Monitor Mix (Mic <-> PC).
pub fn render_monitor_mix_dial(
    connected: bool,
    hw_online: bool,
    mix_pct: i32,
    pal: WavePalette,
) -> Pixmap {
    downsample_2x(&render_monitor_mix_dial_2x(connected, hw_online, mix_pct, pal))
}

/// Renders a 200x100 Stream Deck + card for Wave Hardware toggles (48V / Clipguard / Low-Cut / Low-Z).
pub fn render_hardware_dial(
    connected: bool,
    hw_online: bool,
    title: &str,
    status_label: &str,
    active: bool,
    accent: [u8; 4],
    pal: WavePalette,
    icon_ident: &str,
    device_subtitle: &str,
) -> Pixmap {
    let s = 2.0f32;
    let w = 200.0 * s;
    let h = 100.0 * s;
    let mut pm = Pixmap::new(w as u32, h as u32).unwrap();

    fill_rounded_rect(&mut pm, 0.0, 0.0, w, h, 0.0, pal.bg_outer);
    fill_rounded_rect(&mut pm, 1.0 * s, 1.0 * s, w - 2.0 * s, h - 2.0 * s, 10.0 * s, pal.card_bg);
    let border = if active && connected && hw_online {
        [accent[0], accent[1], accent[2], 220]
    } else {
        pal.card_border
    };
    stroke_rounded_rect(&mut pm, 1.0 * s, 1.0 * s, w - 2.0 * s, h - 2.0 * s, 10.0 * s, border, if active { 1.6 * s } else { 1.2 * s });

    let ic_col = if active && connected && hw_online { accent } else { pal.text_secondary };
    if !draw_resolved_icon(&mut pm, icon_ident, 28.0 * s, 32.0 * s, (26.0 * s) as u32, ic_col, true) {
        draw_symbolic_icon(&mut pm, SymIcon::WaveLogo, 28.0 * s, 32.0 * s, (26.0 * s) as u32, ic_col);
    }
    draw_text(&mut pm, title, 48.0 * s, 29.0 * s, 14.5 * s, 140.0 * s, true, TextAlign::Left, pal.text_primary, false);
    let sub_label = if !connected {
        "WaveController Offline"
    } else if !hw_online {
        "Hardware Offline"
    } else if !device_subtitle.trim().is_empty() {
        device_subtitle.trim()
    } else {
        "Elgato Wave Hardware"
    };
    draw_text(
        &mut pm,
        sub_label,
        48.0 * s,
        44.0 * s,
        10.5 * s,
        140.0 * s,
        false,
        TextAlign::Left,
        pal.text_secondary,
        false,
    );

    let (pw, ph) = (110.0 * s, 24.0 * s);
    let px = (w - pw) * 0.5;
    let py = 62.0 * s;
    let (bg, bd, tc) = if !connected || !hw_online {
        ([42, 30, 18, 255], [245, 158, 11, 210], [251, 191, 36, 255])
    } else if active {
        (blend_rgb(accent, pal.card_bg, 0.28), accent, [255, 255, 255, 255])
    } else {
        ([32, 34, 42, 255], [72, 76, 88, 190], [160, 164, 176, 255])
    };
    fill_rounded_rect(&mut pm, px, py, pw, ph, 12.0 * s, bg);
    stroke_rounded_rect(&mut pm, px, py, pw, ph, 12.0 * s, bd, 1.2 * s);
    let label = if !connected || !hw_online { "OFFLINE" } else { status_label };
    draw_text(&mut pm, label, w * 0.5, py + 16.5 * s, 12.0 * s, pw - 12.0 * s, true, TextAlign::Center, tc, false);

    downsample_2x(&pm)
}
