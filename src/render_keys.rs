use crate::draw::{
    blend_rgb, clear_circle, downsample_2x, draw_active_accent_wash, draw_text, fill_circle,
    fill_linear_gradient, fill_rect_masked, fill_rounded_rect, fit_font_size, lerp_rgba,
    measure_text_px, rounded_rect_path, stroke_arc, stroke_circle, stroke_line, stroke_polyline,
    stroke_rounded_rect, TextAlign,
};
use crate::game_art::{
    blit_premultiplied, find_local_steam_art, get_cached_backdrop, BackdropMode, ResolvedGameArt,
};
use crate::icons::{draw_resolved_icon, draw_symbolic_icon, BadgeKind, SymIcon};
use crate::render_dial::{
    format_volume, render_hardware_dial, render_monitor_mix_dial_2x, render_volume_dial,
    render_volume_dial_2x, DialRenderParams, DialStyle, HardwareTelemetry, VolumeFormat,
    WavePalette,
};
use std::path::Path;
use tiny_skia::Pixmap;

pub fn effect_metadata(effect_id: &str, raw_name: &str) -> (String, String) {
    match effect_id {
        "dsp_highpass" => return ("High-Pass".into(), "HPF".into()),
        "dsp_noise_suppression" => return ("AI Denoise".into(), "AI".into()),
        "dsp_noise_gate" => return ("Noise Gate".into(), "GATE".into()),
        "dsp_equalizer" => return ("Vocal EQ".into(), "EQ".into()),
        "dsp_compressor" => return ("Compressor".into(), "COMP".into()),
        "dsp_deesser" => return ("De-Esser".into(), "DE-ESS".into()),
        "dsp_limiter" => return ("Peak Limiter".into(), "LIMIT".into()),
        _ => {}
    }

    let source = if raw_name.trim().is_empty() {
        effect_id
    } else {
        raw_name
    };
    let clean = smart_shorten_effect_name(source, effect_id);
    let ref_low = format!("{effect_id} {source} {clean}").to_ascii_lowercase();
    let code = if ref_low.contains("reverb")
        || ref_low.contains("hall")
        || ref_low.contains("plate")
        || ref_low.contains("room")
    {
        "REV".to_string()
    } else if ref_low.contains("delay") || ref_low.contains("echo") {
        "DLY".to_string()
    } else if ref_low.contains("gate") {
        "GATE".to_string()
    } else if ref_low.contains("denoise") || ref_low.contains("rnnoise") || ref_low.contains("suppress") {
        "AI".to_string()
    } else if ref_low.contains("equal") || ref_low.contains("eq") {
        "EQ".to_string()
    } else if ref_low.contains("comp") {
        "COMP".to_string()
    } else if ref_low.contains("limit") {
        "LIMIT".to_string()
    } else if ref_low.contains("deess") {
        "DE-ESS".to_string()
    } else {
        let words: Vec<&str> = clean.split_whitespace().collect();
        if words.len() >= 2 {
            words
                .iter()
                .take(3)
                .filter_map(|w| w.chars().next())
                .collect::<String>()
                .to_ascii_uppercase()
        } else {
            clean.chars().take(4).collect::<String>().to_ascii_uppercase()
        }
    };
    (clean, code)
}

pub fn smart_shorten_effect_name(name: &str, fx_id: &str) -> String {
    let mut s = name.trim().to_string();
    let sl = s.to_ascii_lowercase();
    let idl = fx_id.to_ascii_lowercase();

    if idl.contains("dragonfly") || sl.contains("dragonfly") {
        if idl.contains("hall") || sl.contains("hall") {
            return "Hall Reverb".into();
        }
        if idl.contains("plate") || sl.contains("plate") {
            return "Plate Reverb".into();
        }
        if idl.contains("room") || sl.contains("room") {
            return "Room Reverb".into();
        }
        if idl.contains("early") || sl.contains("early") {
            return "Early Reflect".into();
        }
        return "Reverb".into();
    }
    if idl.contains("rnnoise") || sl.contains("rnnoise") {
        return "AI Denoise".into();
    }

    if sl.contains("http") || sl.contains("github") || sl.contains("urn:") || s.contains('/') {
        let tail = s
            .rsplit('/')
            .next()
            .unwrap_or(&s)
            .rsplit(':')
            .next()
            .unwrap_or(&s)
            .replace(['_', '-'], " ");
        s = tail.trim().to_string();
        for p in ["lv2 ", "vst3 ", "ladspa "] {
            if s.to_ascii_lowercase().starts_with(p) {
                s = s[p.len()..].trim().to_string();
            }
        }
    }

    // Strip trailing "(Category)" parentheses
    if let Some(idx) = s.find('(') {
        let trimmed = s[..idx].trim();
        if !trimmed.is_empty() {
            s = trimmed.to_string();
        }
    }

    for prefix in [
        "Dragonfly ",
        "LSP ",
        "Calf ",
        "MDA ",
        "TAP ",
        "Steve Harris ",
        "x42 ",
        "Bespoke ",
        "Broadcast ",
        "Parametric ",
    ] {
        if s.len() > prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
            let rem = s[prefix.len()..].trim();
            if rem.len() >= 3 {
                s = rem.to_string();
                break;
            }
        }
    }
    s
}

/// Renders a clean 144x144 LCD key for ChannelMaster / SubMix / MixMaster.
/// When `game_art` is provided, renders rounded game artwork with a readability scrim
/// mirroring WaveController's `hide_title_overlay` setting.
#[allow(clippy::too_many_arguments)]
pub fn render_fader_key(
    connected: bool,
    title: &str,
    subtitle: &str,
    icon_ident: &str,
    volume: i32,
    muted: bool,
    fmt: VolumeFormat,
    key_mode: &str,
    is_mic: bool,
    accent: [u8; 4],
    game_art: Option<&ResolvedGameArt>,
) -> Pixmap {
    let mut pm = Pixmap::new(144, 144).unwrap();

    if !connected {
        let ic = if is_mic { SymIcon::Mic } else { SymIcon::VolumeHigh };
        draw_symbolic_icon(&mut pm, ic, 72.0, 52.0, 54, [96, 102, 118, 210]);
        draw_text(&mut pm, title, 72.0, 104.0, 13.5, 128.0, true, TextAlign::Center, [180, 186, 202, 255], true);
        draw_text(&mut pm, "Offline", 72.0, 124.0, 11.5, 126.0, false, TextAlign::Center, [120, 126, 142, 255], true);
        return pm;
    }

    let mut has_game_art = false;
    let mut hide_title = false;
    if let Some(art) = game_art {
        let mode = if art.hide_title_overlay {
            BackdropMode::KeyClean
        } else {
            BackdropMode::KeyWithTitle
        };
        if let Some(bg) = get_cached_backdrop(art, 140, 140, 16.0, mode, muted) {
            blit_premultiplied(&mut pm, &bg, 2, 2);
            let bd = if muted {
                [239, 68, 68, 235]
            } else {
                [255, 255, 255, 36]
            };
            stroke_rounded_rect(&mut pm, 2.0, 2.0, 140.0, 140.0, 16.0, bd, if muted { 2.0 } else { 1.2 });
            has_game_art = true;
            hide_title = art.hide_title_overlay;
        }
    }

    if !has_game_art {
        if muted {
            draw_active_accent_wash(&mut pm, [239, 68, 68, 255], 0.32);
        } else if key_mode == "link" || key_mode == "cycle_device" {
            draw_active_accent_wash(&mut pm, accent, 0.24);
        }

        let tint = if muted {
            [248, 113, 113, 255]
        } else {
            [244, 248, 255, 255]
        };
        if muted {
            let m_ic = if is_mic {
                SymIcon::MicMuted
            } else {
                SymIcon::VolumeMuted
            };
            draw_symbolic_icon(&mut pm, m_ic, 72.0, 50.0, 56, tint);
        } else if !draw_resolved_icon(&mut pm, icon_ident, 72.0, 50.0, 52, [74, 222, 128, 255], true) {
            let ic = if is_mic { SymIcon::Mic } else { SymIcon::VolumeHigh };
            draw_symbolic_icon(&mut pm, ic, 72.0, 50.0, 56, [74, 222, 128, 255]);
        }
    } else if muted {
        draw_symbolic_icon(&mut pm, SymIcon::VolumeMuted, 122.0, 22.0, 22, [248, 113, 113, 255]);
    }

    if !(has_game_art && hide_title) {
        let title_sz = fit_font_size(title, 14.0, 11.0, 128.0, true);
        draw_text(&mut pm, title, 72.0, 104.0, title_sz, 128.0, true, TextAlign::Center, [246, 248, 255, 255], true);
    }

    let sub_str = if muted {
        "MUTED".to_string()
    } else {
        let v = format_volume(volume, false, fmt);
        match key_mode {
            "ptm" => format!("PTM · {v}"),
            "ptt" => format!("PTT · {v}"),
            "link" => format!("Link · {v}"),
            "cycle_device" => {
                if !subtitle.is_empty() {
                    subtitle.to_string()
                } else {
                    "Switch Output".to_string()
                }
            }
            _ => {
                if !subtitle.is_empty() && subtitle != "Master" && subtitle != "Output" && subtitle != "Input" {
                    format!("{subtitle} · {v}")
                } else {
                    v
                }
            }
        }
    };
    let sub_col = if muted {
        [248, 113, 113, 255]
    } else if has_game_art {
        [236, 240, 248, 255]
    } else {
        [156, 170, 192, 255]
    };
    let sub_sz = if has_game_art && hide_title { 13.0 } else { 11.5 };
    draw_text(&mut pm, &sub_str, 72.0, 125.0, sub_sz, 128.0, muted || (has_game_art && hide_title), TextAlign::Center, sub_col, true);

    pm
}

pub struct VerticalSliderKeyParams<'a> {
    pub connected: bool,
    pub is_top: bool,
    pub title: &'a str,
    pub volume: i32,
    pub muted: bool,
    pub fmt: VolumeFormat,
    pub live_meter: bool,
    pub peak: f32,
    pub peak_hold: f32,
    pub slider_color: [u8; 4],
    pub show_label: bool,
    pub game_art: Option<&'a ResolvedGameArt>,
}

fn vu_gradient_rgba(frac: f32) -> [u8; 4] {
    let green = [61, 179, 86, 255];
    let yellow = [238, 206, 28, 255];
    let red = [255, 50, 18, 255];
    if frac < 0.65 {
        green
    } else if frac < 0.85 {
        lerp_rgba(green, yellow, (frac - 0.65) / 0.20)
    } else {
        lerp_rgba(yellow, red, (frac - 0.85) / 0.15)
    }
}

/// Renders either the Top (`+`) or Bottom (`-`) 144×144 LCD key of an auto-stitched `1×2`
/// vertical volume slider + live VU meter (2× supersampled) onto a **transparent RGBA canvas**
/// so custom Stream Deck page wallpapers shine cleanly underneath (unless Game Art is active).
pub fn render_vertical_slider_key(p: &VerticalSliderKeyParams<'_>) -> Pixmap {
    let s = 2.0f32;
    let w = 144.0 * s;
    let h = 144.0 * s;
    // Start strictly transparent (0, 0, 0, 0) so custom page wallpapers shine through
    let mut pm = Pixmap::new(w as u32, h as u32).unwrap();

    let bezel_gap = h * 0.13;
    let vh = 2.0 * h + bezel_gap;
    let y_shift = if p.is_top { 0.0 } else { h + bezel_gap };

    // Optional stitched full-height Game Art backdrop spanning both Top & Bottom keys
    let mut has_game_art = false;
    let mut hide_title = false;
    if p.connected {
        if let Some(art) = p.game_art {
            let vh_u32 = vh.round() as u32;
            if let Some(bg) =
                get_cached_backdrop(art, w as u32, vh_u32, 0.0, BackdropMode::SliderVertical, p.muted)
            {
                blit_premultiplied(&mut pm, &bg, 0, -(y_shift.round() as i32));
                has_game_art = true;
                hide_title = art.hide_title_overlay;
            }
        }
    }

    // Translucent crimson mute tint over transparent so custom deck wallpaper remains visible
    if !has_game_art && p.connected && p.muted {
        fill_rounded_rect(&mut pm, 0.0, 0.0, w, h, 0.0, [239, 68, 68, 52]);
    }

    let active_rgb = if !p.connected {
        [96, 102, 118, 210]
    } else if p.muted {
        [239, 68, 68, 255]
    } else if p.live_meter {
        [255, 255, 255, 255]
    } else {
        [p.slider_color[0], p.slider_color[1], p.slider_color[2], 255]
    };

    let vol_frac = if p.connected {
        (p.volume.clamp(0, 100) as f32) / 100.0
    } else {
        0.5
    };

    let cx = w * 0.5;
    let track_w = w * 0.155;
    let track_r = track_w * 0.5;
    let thumb_r = if p.show_label || !p.connected {
        w * 0.122
    } else {
        w * 0.132
    };
    let stroke_w = (w * 0.042).max(2.1 * s);
    let thumb_outer = thumb_r + stroke_w * 0.5;

    let pad_top = if p.show_label || !p.connected {
        h * 0.24 + thumb_outer
    } else {
        h * 0.06 + thumb_outer
    };
    let pad_bot = if p.show_label || !p.connected {
        h * 0.25 + thumb_outer
    } else {
        h * 0.06 + thumb_outer
    };
    let top_y = pad_top;
    let bot_y = (vh - pad_bot).max(top_y + 16.0 * s);
    let track_len = bot_y - top_y;
    let thumb_y = bot_y - track_len * vol_frac;

    // Local coordinates shifted into this key's 288x288 viewport
    let track_x = cx - track_w * 0.5;
    let local_top_y = top_y - y_shift;
    let local_bot_y = bot_y - y_shift;
    let local_thumb_y = thumb_y - y_shift;

    // Draw the pill track, VU fill, and hollow thumb on an isolated transparent layer so
    // BlendMode::Clear punches a true transparent cutout inside the circular thumb ring
    // without erasing the underlying muted tint or Game Art backdrop.
    let mut slider_layer = Pixmap::new(w as u32, h as u32).unwrap();

    // Subtle dark pill interior when composited over Game Art so the fader & VU stay crisp
    if has_game_art {
        fill_rounded_rect(
            &mut slider_layer,
            track_x,
            local_top_y,
            track_w,
            track_len,
            track_r,
            [8, 10, 16, 175],
        );
    }

    // 1. Clipped active fill & live VU inside the pill silhouette
    if p.connected {
        let fill_h = (local_bot_y - local_thumb_y).max(0.0);
        if fill_h > 0.5 {
            if let Some(pill_path) =
                rounded_rect_path(track_x, local_top_y, track_w, track_len, track_r)
            {
                let mut mask = tiny_skia::Mask::new(w as u32, h as u32);
                if let Some(ref mut m) = mask {
                    m.fill_path(
                        &pill_path,
                        tiny_skia::FillRule::Winding,
                        true,
                        tiny_skia::Transform::identity(),
                    );
                }
                let mask_ref = mask.as_ref();

                if p.muted {
                    fill_rect_masked(
                        &mut slider_layer,
                        track_x,
                        local_thumb_y,
                        track_w,
                        fill_h,
                        [239, 68, 68, 255],
                        mask_ref,
                    );
                } else if p.live_meter {
                    // Subtle guide fill up to thumb
                    fill_rect_masked(
                        &mut slider_layer,
                        track_x,
                        local_thumb_y,
                        track_w,
                        fill_h,
                        [255, 255, 255, 62],
                        mask_ref,
                    );

                    // Live green -> yellow -> red VU gradient rising from bottom to min(peak, vol_frac)
                    let eff = p.peak.clamp(0.0, 1.0).min(vol_frac);
                    if eff > 0.01 {
                        let vu_h = track_len * eff;
                        let segs = ((vu_h / (4.0 * s)).ceil() as usize).clamp(1, 56);
                        let sh = vu_h / segs as f32;
                        for i in 0..segs {
                            let frac = ((i as f32) + 0.5) / segs as f32 * eff;
                            let col = vu_gradient_rgba(frac);
                            let sy = local_bot_y - (i as f32 + 1.0) * sh;
                            fill_rect_masked(
                                &mut slider_layer,
                                track_x,
                                sy,
                                track_w,
                                sh + 1.2,
                                col,
                                mask_ref,
                            );
                        }
                    }

                    // Crisp red peak-hold tick
                    if p.peak_hold > 0.03 {
                        let hy = local_bot_y - track_len * p.peak_hold.clamp(0.0, 1.0).min(vol_frac);
                        fill_rect_masked(
                            &mut slider_layer,
                            track_x,
                            hy - 1.5 * s,
                            track_w,
                            3.0 * s,
                            [255, 78, 78, 255],
                            mask_ref,
                        );
                    }
                } else {
                    // Solid fill in Slider Color (auto Mix/Ballista accent or custom color)
                    fill_rect_masked(
                        &mut slider_layer,
                        track_x,
                        local_thumb_y,
                        track_w,
                        fill_h,
                        active_rgb,
                        mask_ref,
                    );
                }
            }
        }
    }

    // 2. Hollow pill outline (sleek minimalist silhouette)
    let outline_alpha = if !p.connected {
        165
    } else if p.muted {
        217
    } else {
        235
    };
    stroke_rounded_rect(
        &mut slider_layer,
        track_x,
        local_top_y,
        track_w,
        track_len,
        track_r,
        [active_rgb[0], active_rgb[1], active_rgb[2], outline_alpha],
        (w * 0.032).max(1.8 * s),
    );

    // 3. Circular hollow-ring fader thumb with true transparent interior cutout
    clear_circle(&mut slider_layer, cx, local_thumb_y, thumb_r + stroke_w * 0.5);
    stroke_circle(&mut slider_layer, cx, local_thumb_y, thumb_r, active_rgb, stroke_w);

    // Composite slider graphics cleanly onto the transparent / Game Art key canvas
    blit_premultiplied(&mut pm, &slider_layer, 0, 0);

    // 4. Optional micro-labels (or Offline indicator)
    if !p.connected {
        if p.is_top {
            let sz = fit_font_size(p.title, 27.0, 20.0, w * 0.88, true);
            draw_text(&mut pm, p.title, cx, h * 0.145, sz, w * 0.88, true, TextAlign::Center, [180, 186, 202, 235], true);
        } else {
            draw_text(&mut pm, "Offline", cx, h * 0.915, 25.0, w * 0.88, true, TextAlign::Center, [120, 126, 142, 235], true);
        }
    } else if p.show_label {
        if p.is_top && !(has_game_art && hide_title) {
            let sz = fit_font_size(p.title, 28.0, 20.0, w * 0.88, true);
            draw_text(
                &mut pm,
                p.title,
                cx,
                h * 0.145,
                sz,
                w * 0.88,
                true,
                TextAlign::Center,
                [230, 235, 246, 245],
                true,
            );
        }
        if !p.is_top {
            let txt = format_volume(p.volume, p.muted, p.fmt);
            let col = if p.muted {
                [239, 68, 68, 255]
            } else {
                [238, 242, 250, 248]
            };
            let sz = fit_font_size(&txt, 31.0, 21.0, w * 0.88, true);
            draw_text(
                &mut pm,
                &txt,
                cx,
                h * 0.92,
                sz,
                w * 0.88,
                true,
                TextAlign::Center,
                col,
                true,
            );
        }
    }

    downsample_2x(&pm)
}

/// Renders the studio 144x144 dual-state glowing `FX` badge key matching WaveController's FX rack.
pub fn render_fx_key(connected: bool, title: &str, enabled: bool, accent: [u8; 4]) -> Pixmap {
    let s = 2.0f32;
    let sz = 144.0 * s;
    let mut pm = Pixmap::new(sz as u32, sz as u32).unwrap();

    // Outer Studio card
    let pad = 4.0 * s;
    fill_rounded_rect(&mut pm, pad, pad, sz - pad * 2.0, sz - pad * 2.0, 18.0 * s, [18, 18, 22, 255]);
    stroke_rounded_rect(&mut pm, pad, pad, sz - pad * 2.0, sz - pad * 2.0, 18.0 * s, [38, 38, 48, 255], 2.0 * s);

    // Top Title
    let title_sz = fit_font_size(title, 13.0 * s, 9.5 * s, sz - 24.0 * s, true);
    draw_text(&mut pm, title, sz * 0.5, 25.0 * s, title_sz, sz - 24.0 * s, true, TextAlign::Center, [226, 230, 238, 255], false);

    // Center FX Plate
    let cx = sz * 0.5;
    let cy = sz * 0.5 + 1.0 * s;
    let bw = 68.0 * s;
    let bh = 44.0 * s;
    let bx1 = cx - bw * 0.5;
    let by1 = cy - bh * 0.5;
    let [gr, gg, gb, _] = accent;

    let text_col = if !connected {
        fill_rounded_rect(&mut pm, bx1, by1, bw, bh, 7.0 * s, [26, 26, 30, 255]);
        stroke_rounded_rect(&mut pm, bx1, by1, bw, bh, 7.0 * s, [50, 50, 60, 255], 1.2 * s);
        [102, 102, 114, 255]
    } else if enabled {
        // Multi-layer glow
        fill_rounded_rect(&mut pm, bx1 - 6.0 * s, by1 - 6.0 * s, bw + 12.0 * s, bh + 12.0 * s, 12.0 * s, [gr, gg, gb, 32]);
        fill_rounded_rect(&mut pm, bx1 - 3.0 * s, by1 - 3.0 * s, bw + 6.0 * s, bh + 6.0 * s, 9.5 * s, [gr, gg, gb, 58]);
        let fill = [
            ((gr as f32 * 0.36) as u8).max(18),
            ((gg as f32 * 0.36) as u8).max(16),
            ((gb as f32 * 0.36) as u8).max(20),
            255,
        ];
        let border = [
            ((gr as f32 * 1.15).min(255.0)) as u8,
            ((gg as f32 * 1.15).min(255.0)) as u8,
            ((gb as f32 * 1.15).min(255.0)) as u8,
            255,
        ];
        fill_rounded_rect(&mut pm, bx1, by1, bw, bh, 7.0 * s, fill);
        stroke_rounded_rect(&mut pm, bx1, by1, bw, bh, 7.0 * s, border, 2.0 * s);
        [
            ((gr as f32 * 0.45 + 140.0).min(255.0)) as u8,
            ((gg as f32 * 0.45 + 140.0).min(255.0)) as u8,
            ((gb as f32 * 0.45 + 140.0).min(255.0)) as u8,
            255,
        ]
    } else {
        fill_rounded_rect(&mut pm, bx1, by1, bw, bh, 7.0 * s, [34, 34, 40, 255]);
        stroke_rounded_rect(&mut pm, bx1, by1, bw, bh, 7.0 * s, [62, 62, 74, 255], 1.2 * s);
        [132, 132, 145, 255]
    };

    draw_text(&mut pm, "FX", cx, cy + 9.5 * s, 26.0 * s, bw - 8.0 * s, true, TextAlign::Center, text_col, false);

    // Bottom Status Pill
    let (pill_text, p_bg, p_bd, p_tc) = if !connected {
        ("OFFLINE", [45, 30, 15, 255], [255, 149, 0, 255], [255, 175, 50, 255])
    } else if enabled {
        (
            "FX ON",
            [
                ((gr as f32 * 0.28) as u8).max(16),
                ((gg as f32 * 0.28) as u8).max(16),
                ((gb as f32 * 0.28) as u8).max(18),
                255,
            ],
            [
                ((gr as f32 * 1.10).min(255.0)) as u8,
                ((gg as f32 * 1.10).min(255.0)) as u8,
                ((gb as f32 * 1.10).min(255.0)) as u8,
                255,
            ],
            text_col,
        )
    } else {
        ("BYPASS", [28, 28, 34, 255], [66, 66, 78, 255], [142, 142, 154, 255])
    };
    let pw = measure_text_px(pill_text, 11.0 * s, true) + 18.0 * s;
    let ph = 20.0 * s;
    let px1 = (sz - pw) * 0.5;
    let py1 = sz - 31.0 * s;
    fill_rounded_rect(&mut pm, px1, py1, pw, ph, 10.0 * s, p_bg);
    stroke_rounded_rect(&mut pm, px1, py1, pw, ph, 10.0 * s, p_bd, 1.1 * s);
    draw_text(&mut pm, pill_text, sz * 0.5, py1 + 14.2 * s, 11.0 * s, pw - 8.0 * s, true, TextAlign::Center, p_tc, false);

    downsample_2x(&pm)
}

pub fn render_fx_dial(connected: bool, title: &str, enabled: bool, accent: [u8; 4]) -> Pixmap {
    let s = 2.0f32;
    let (w, h) = (200.0 * s, 100.0 * s);
    let mut pm = Pixmap::new(w as u32, h as u32).unwrap();
    fill_rounded_rect(&mut pm, 0.0, 0.0, w, h, 0.0, [17, 17, 20, 255]);
    fill_rounded_rect(&mut pm, 1.0 * s, 1.0 * s, w - 2.0 * s, h - 2.0 * s, 10.0 * s, [29, 29, 36, 255]);
    let bd = if connected && enabled { accent } else { [255, 255, 255, 22] };
    stroke_rounded_rect(&mut pm, 1.0 * s, 1.0 * s, w - 2.0 * s, h - 2.0 * s, 10.0 * s, bd, if enabled { 1.6 * s } else { 1.2 * s });

    // Left glowing FX plate
    let (bx, by, bw, bh) = (14.0 * s, 26.0 * s, 62.0 * s, 48.0 * s);
    let [gr, gg, gb, _] = accent;
    let tc = if connected && enabled {
        fill_rounded_rect(&mut pm, bx - 3.0 * s, by - 3.0 * s, bw + 6.0 * s, bh + 6.0 * s, 10.0 * s, [gr, gg, gb, 52]);
        fill_rounded_rect(&mut pm, bx, by, bw, bh, 8.0 * s, blend_rgb(accent, [22, 22, 28, 255], 0.34));
        stroke_rounded_rect(&mut pm, bx, by, bw, bh, 8.0 * s, accent, 1.8 * s);
        [235, 220, 255, 255]
    } else {
        fill_rounded_rect(&mut pm, bx, by, bw, bh, 8.0 * s, [36, 36, 44, 255]);
        stroke_rounded_rect(&mut pm, bx, by, bw, bh, 8.0 * s, [68, 68, 82, 255], 1.2 * s);
        [140, 142, 155, 255]
    };
    draw_text(&mut pm, "FX", bx + bw * 0.5, by + 33.0 * s, 24.0 * s, bw - 8.0 * s, true, TextAlign::Center, tc, false);

    draw_text(&mut pm, title, 88.0 * s, 38.0 * s, 14.5 * s, 102.0 * s, true, TextAlign::Left, [232, 234, 242, 255], false);
    draw_text(&mut pm, "DSP FX Rack", 88.0 * s, 53.0 * s, 11.0 * s, 102.0 * s, false, TextAlign::Left, [158, 162, 174, 255], false);

    let (pill, pbg, pbd, ptc) = if !connected {
        ("OFFLINE", [45, 30, 15, 255], [255, 149, 0, 255], [255, 175, 50, 255])
    } else if enabled {
        ("FX ON", blend_rgb(accent, [22, 22, 28, 255], 0.3), accent, [235, 220, 255, 255])
    } else {
        ("BYPASS", [32, 34, 40, 255], [70, 72, 84, 255], [150, 152, 165, 255])
    };
    let (pw, ph) = (78.0 * s, 20.0 * s);
    fill_rounded_rect(&mut pm, 88.0 * s, 63.0 * s, pw, ph, 10.0 * s, pbg);
    stroke_rounded_rect(&mut pm, 88.0 * s, 63.0 * s, pw, ph, 10.0 * s, pbd, 1.1 * s);
    draw_text(&mut pm, pill, 88.0 * s + pw * 0.5, 63.0 * s + 14.0 * s, 10.5 * s, pw - 8.0 * s, true, TextAlign::Center, ptc, false);

    downsample_2x(&pm)
}

fn draw_dsp_glyph(pm: &mut Pixmap, fx_key: &str, cx: f32, cy: f32, active: bool, s: f32, accent: [u8; 4]) {
    let [gr, gg, gb, _] = accent;
    let col = if active {
        [
            ((gr as f32 * 0.45 + 140.0).min(255.0)) as u8,
            ((gg as f32 * 0.45 + 140.0).min(255.0)) as u8,
            ((gb as f32 * 0.45 + 140.0).min(255.0)) as u8,
            255,
        ]
    } else {
        [135, 135, 148, 240]
    };
    let dim_col = if active {
        [gr, gg, gb, 140]
    } else {
        [75, 75, 85, 140]
    };
    let w = 2.0 * s;

    match fx_key {
        "dsp_highpass" => {
            stroke_polyline(
                pm,
                &[
                    (cx - 16.0 * s, cy + 6.0 * s),
                    (cx - 7.0 * s, cy + 6.0 * s),
                    (cx - 1.0 * s, cy + 2.0 * s),
                    (cx + 6.0 * s, cy - 6.0 * s),
                    (cx + 16.0 * s, cy - 6.0 * s),
                ],
                col,
                w,
            );
            fill_circle(pm, cx + 6.0 * s, cy - 6.0 * s, 2.2 * s, col);
        }
        "dsp_noise_suppression" => {
            let pts: Vec<(f32, f32)> = (-15..=15)
                .map(|i| {
                    let x = cx + i as f32 * s;
                    let y = cy + ((i as f32) * 0.34).sin() * 4.2 * s;
                    (x, y)
                })
                .collect();
            stroke_polyline(pm, &pts, col, w);
            fill_circle(pm, cx - 7.5 * s, cy - 5.5 * s, 1.8 * s, col);
            fill_circle(pm, cx + 9.5 * s, cy + 5.5 * s, 1.8 * s, col);
            fill_circle(pm, cx + 11.5 * s, cy - 4.5 * s, 1.8 * s, col);
        }
        "dsp_noise_gate" => {
            stroke_line(pm, cx - 16.0 * s, cy, cx + 16.0 * s, cy, dim_col, 1.1 * s);
            stroke_polyline(
                pm,
                &[
                    (cx - 16.0 * s, cy + 6.0 * s),
                    (cx - 2.0 * s, cy + 6.0 * s),
                    (cx - 2.0 * s, cy - 6.0 * s),
                    (cx + 16.0 * s, cy - 6.0 * s),
                ],
                col,
                w,
            );
        }
        "dsp_equalizer" => {
            let pts: Vec<(f32, f32)> = (-16..=16)
                .map(|i| {
                    let nf = i as f32;
                    let y_mid = (-((nf / 4.8).powi(2))).exp() * 7.2 * s;
                    let y_shelf = (nf / 16.0) * 2.0 * s;
                    (cx + nf * s, cy - (y_mid + y_shelf) + 2.0 * s)
                })
                .collect();
            stroke_polyline(pm, &pts, col, w);
            fill_circle(pm, cx, cy - 5.2 * s, 2.2 * s, col);
        }
        "dsp_compressor" => {
            stroke_line(pm, cx - 1.0 * s, cy - 1.0 * s, cx + 10.0 * s, cy - 10.0 * s, dim_col, 1.1 * s);
            stroke_polyline(
                pm,
                &[
                    (cx - 15.0 * s, cy + 6.0 * s),
                    (cx - 1.0 * s, cy - 1.0 * s),
                    (cx + 15.0 * s, cy - 5.0 * s),
                ],
                col,
                w,
            );
            fill_circle(pm, cx - 1.0 * s, cy - 1.0 * s, 2.1 * s, col);
        }
        "dsp_deesser" => {
            stroke_line(pm, cx, cy - 4.0 * s, cx + 15.0 * s, cy - 4.0 * s, dim_col, 1.1 * s);
            let pts: Vec<(f32, f32)> = (-16..=16)
                .map(|i| {
                    let nf = i as f32;
                    let amp = if nf > 0.0 { 2.5 * s } else { 5.5 * s };
                    (cx + nf * s, cy - (nf * 0.42).sin() * amp)
                })
                .collect();
            stroke_polyline(pm, &pts, col, w);
        }
        "dsp_limiter" => {
            stroke_line(pm, cx - 16.0 * s, cy - 6.0 * s, cx + 16.0 * s, cy - 6.0 * s, col, w + 0.8 * s);
            stroke_polyline(
                pm,
                &[
                    (cx - 15.0 * s, cy + 6.0 * s),
                    (cx - 7.0 * s, cy - 6.0 * s),
                    (cx + 7.0 * s, cy - 6.0 * s),
                    (cx + 15.0 * s, cy + 6.0 * s),
                ],
                col,
                w,
            );
        }
        _ => {
            // Spatial / Reverb concentric arcs
            for r in [4.5f32, 8.5, 12.5] {
                stroke_arc(pm, cx, cy + 3.0 * s, r * s, 215.0, 110.0, col, w * 0.9);
            }
            fill_circle(pm, cx, cy + 5.0 * s, 2.2 * s, col);
        }
    }
}

/// Renders the studio 144x144 individual DSP/LV2 effect key (Style A Badge or Style B Technical Glyph).
#[allow(clippy::too_many_arguments)]
pub fn render_effect_key(
    connected: bool,
    title: &str,
    effect_id: &str,
    badge_code: &str,
    hybrid_glyph: bool,
    enabled: bool,
    glow_accent: [u8; 4],
) -> Pixmap {
    let s = 2.0f32;
    let sz = 144.0 * s;
    let mut pm = Pixmap::new(sz as u32, sz as u32).unwrap();

    let pad = 4.0 * s;
    fill_rounded_rect(&mut pm, pad, pad, sz - pad * 2.0, sz - pad * 2.0, 18.0 * s, [18, 18, 22, 255]);
    stroke_rounded_rect(&mut pm, pad, pad, sz - pad * 2.0, sz - pad * 2.0, 18.0 * s, [38, 38, 48, 255], 2.0 * s);

    let title_sz = fit_font_size(title, 12.5 * s, 9.0 * s, sz - 24.0 * s, true);
    draw_text(&mut pm, title, sz * 0.5, 24.0 * s, title_sz, sz - 24.0 * s, true, TextAlign::Center, [226, 230, 238, 255], false);

    let cx = sz * 0.5;
    let cy = sz * 0.5 + 1.0 * s;
    let bw = 72.0 * s;
    let bh = 45.0 * s;
    let bx1 = cx - bw * 0.5;
    let by1 = cy - bh * 0.5;
    let [gr, gg, gb, _] = glow_accent;

    let text_col = if !connected {
        fill_rounded_rect(&mut pm, bx1, by1, bw, bh, 7.0 * s, [26, 26, 30, 255]);
        stroke_rounded_rect(&mut pm, bx1, by1, bw, bh, 7.0 * s, [50, 50, 60, 255], 1.2 * s);
        [102, 102, 114, 255]
    } else if enabled {
        fill_rounded_rect(&mut pm, bx1 - 6.0 * s, by1 - 6.0 * s, bw + 12.0 * s, bh + 12.0 * s, 13.0 * s, [gr, gg, gb, 30]);
        fill_rounded_rect(&mut pm, bx1 - 3.0 * s, by1 - 3.0 * s, bw + 6.0 * s, bh + 6.0 * s, 10.0 * s, [gr, gg, gb, 60]);
        let fill = [
            ((gr as f32 * 0.35) as u8).max(16),
            ((gg as f32 * 0.35) as u8).max(16),
            ((gb as f32 * 0.35) as u8).max(18),
            255,
        ];
        let border = [
            ((gr as f32 * 1.15).min(255.0)) as u8,
            ((gg as f32 * 1.15).min(255.0)) as u8,
            ((gb as f32 * 1.15).min(255.0)) as u8,
            255,
        ];
        fill_rounded_rect(&mut pm, bx1, by1, bw, bh, 7.0 * s, fill);
        stroke_rounded_rect(&mut pm, bx1, by1, bw, bh, 7.0 * s, border, 2.0 * s);
        [
            ((gr as f32 * 0.45 + 140.0).min(255.0)) as u8,
            ((gg as f32 * 0.45 + 140.0).min(255.0)) as u8,
            ((gb as f32 * 0.45 + 140.0).min(255.0)) as u8,
            255,
        ]
    } else {
        fill_rounded_rect(&mut pm, bx1, by1, bw, bh, 7.0 * s, [34, 34, 40, 255]);
        stroke_rounded_rect(&mut pm, bx1, by1, bw, bh, 7.0 * s, [62, 62, 74, 255], 1.2 * s);
        [132, 132, 145, 255]
    };

    if hybrid_glyph {
        draw_dsp_glyph(&mut pm, effect_id, cx, cy - 6.0 * s, connected && enabled, s, glow_accent);
        draw_text(&mut pm, badge_code, cx, cy + 16.0 * s, 10.0 * s, bw - 8.0 * s, true, TextAlign::Center, text_col, false);
    } else {
        let code_sz = if badge_code.len() <= 3 {
            21.0 * s
        } else if badge_code.len() <= 4 {
            17.0 * s
        } else {
            13.5 * s
        };
        draw_text(&mut pm, badge_code, cx, cy + code_sz * 0.36, code_sz, bw - 8.0 * s, true, TextAlign::Center, text_col, false);
    }

    let (pill_text, p_bg, p_bd, p_tc) = if !connected {
        ("OFFLINE", [45, 30, 15, 255], [255, 149, 0, 255], [255, 175, 50, 255])
    } else if enabled {
        (
            "ON",
            [
                ((gr as f32 * 0.28) as u8).max(16),
                ((gg as f32 * 0.28) as u8).max(16),
                ((gb as f32 * 0.28) as u8).max(18),
                255,
            ],
            [
                ((gr as f32 * 1.15).min(255.0)) as u8,
                ((gg as f32 * 1.15).min(255.0)) as u8,
                ((gb as f32 * 1.15).min(255.0)) as u8,
                255,
            ],
            text_col,
        )
    } else {
        ("BYPASS", [28, 28, 34, 255], [66, 66, 78, 255], [142, 142, 154, 255])
    };
    let pw = measure_text_px(pill_text, 11.0 * s, true) + 18.0 * s;
    let ph = 20.0 * s;
    let px1 = (sz - pw) * 0.5;
    let py1 = sz - 31.0 * s;
    fill_rounded_rect(&mut pm, px1, py1, pw, ph, 10.0 * s, p_bg);
    stroke_rounded_rect(&mut pm, px1, py1, pw, ph, 10.0 * s, p_bd, 1.1 * s);
    draw_text(&mut pm, pill_text, sz * 0.5, py1 + 14.2 * s, 11.0 * s, pw - 8.0 * s, true, TextAlign::Center, p_tc, false);

    downsample_2x(&pm)
}

#[allow(clippy::too_many_arguments)]
pub fn render_effect_dial(
    connected: bool,
    title: &str,
    effect_id: &str,
    badge_code: &str,
    hybrid_glyph: bool,
    enabled: bool,
    glow_accent: [u8; 4],
) -> Pixmap {
    let s = 2.0f32;
    let (w, h) = (200.0 * s, 100.0 * s);
    let mut pm = Pixmap::new(w as u32, h as u32).unwrap();
    fill_rounded_rect(&mut pm, 0.0, 0.0, w, h, 0.0, [17, 17, 20, 255]);
    fill_rounded_rect(&mut pm, 1.0 * s, 1.0 * s, w - 2.0 * s, h - 2.0 * s, 10.0 * s, [29, 29, 36, 255]);
    let bd = if connected && enabled { glow_accent } else { [255, 255, 255, 22] };
    stroke_rounded_rect(&mut pm, 1.0 * s, 1.0 * s, w - 2.0 * s, h - 2.0 * s, 10.0 * s, bd, if enabled { 1.6 * s } else { 1.2 * s });

    let (bx, by, bw, bh) = (12.0 * s, 24.0 * s, 68.0 * s, 52.0 * s);
    let [gr, gg, gb, _] = glow_accent;
    let tc = if connected && enabled {
        fill_rounded_rect(&mut pm, bx - 3.0 * s, by - 3.0 * s, bw + 6.0 * s, bh + 6.0 * s, 10.0 * s, [gr, gg, gb, 52]);
        fill_rounded_rect(&mut pm, bx, by, bw, bh, 8.0 * s, blend_rgb(glow_accent, [20, 20, 26, 255], 0.34));
        stroke_rounded_rect(&mut pm, bx, by, bw, bh, 8.0 * s, glow_accent, 1.8 * s);
        [
            ((gr as f32 * 0.45 + 140.0).min(255.0)) as u8,
            ((gg as f32 * 0.45 + 140.0).min(255.0)) as u8,
            ((gb as f32 * 0.45 + 140.0).min(255.0)) as u8,
            255,
        ]
    } else {
        fill_rounded_rect(&mut pm, bx, by, bw, bh, 8.0 * s, [36, 36, 44, 255]);
        stroke_rounded_rect(&mut pm, bx, by, bw, bh, 8.0 * s, [68, 68, 82, 255], 1.2 * s);
        [140, 142, 155, 255]
    };
    let bcx = bx + bw * 0.5;
    let bcy = by + bh * 0.5;
    if hybrid_glyph {
        draw_dsp_glyph(&mut pm, effect_id, bcx, bcy - 6.0 * s, connected && enabled, s, glow_accent);
        draw_text(&mut pm, badge_code, bcx, bcy + 16.0 * s, 9.5 * s, bw - 8.0 * s, true, TextAlign::Center, tc, false);
    } else {
        let code_sz = if badge_code.len() <= 3 { 19.0 * s } else if badge_code.len() <= 4 { 15.5 * s } else { 12.5 * s };
        draw_text(&mut pm, badge_code, bcx, bcy + code_sz * 0.36, code_sz, bw - 8.0 * s, true, TextAlign::Center, tc, false);
    }

    draw_text(&mut pm, title, 90.0 * s, 38.0 * s, 14.0 * s, 100.0 * s, true, TextAlign::Left, [232, 234, 242, 255], false);
    draw_text(&mut pm, "Audio Effect", 90.0 * s, 53.0 * s, 10.5 * s, 100.0 * s, false, TextAlign::Left, [158, 162, 174, 255], false);

    let (pill, pbg, pbd, ptc) = if !connected {
        ("OFFLINE", [45, 30, 15, 255], [255, 149, 0, 255], [255, 175, 50, 255])
    } else if enabled {
        ("ACTIVE", blend_rgb(glow_accent, [20, 20, 26, 255], 0.3), glow_accent, tc)
    } else {
        ("BYPASS", [32, 34, 40, 255], [70, 72, 84, 255], [150, 152, 165, 255])
    };
    let (pw, ph) = (78.0 * s, 20.0 * s);
    fill_rounded_rect(&mut pm, 90.0 * s, 63.0 * s, pw, ph, 10.0 * s, pbg);
    stroke_rounded_rect(&mut pm, 90.0 * s, 63.0 * s, pw, ph, 10.0 * s, pbd, 1.1 * s);
    draw_text(&mut pm, pill, 90.0 * s + pw * 0.5, 63.0 * s + 14.0 * s, 10.5 * s, pw - 8.0 * s, true, TextAlign::Center, ptc, false);

    downsample_2x(&pm)
}

pub fn render_monitor_mix_key(connected: bool, hw_online: bool, pct: i32, accent: [u8; 4]) -> Pixmap {
    let mut pm = Pixmap::new(144, 144).unwrap();
    if connected && hw_online {
        draw_active_accent_wash(&mut pm, accent, 0.24);
    }
    let ic_col = if connected && hw_online {
        [244, 248, 255, 255]
    } else {
        [102, 108, 124, 210]
    };
    draw_symbolic_icon(&mut pm, SymIcon::AudioCard, 72.0, 50.0, 54, ic_col);
    draw_text(&mut pm, "Monitor Mix", 72.0, 104.0, 13.5, 128.0, true, TextAlign::Center, [244, 248, 255, 255], true);
    let sub = if !connected || !hw_online {
        "Offline".to_string()
    } else {
        format!("{}% PC", pct.clamp(0, 100))
    };
    draw_text(&mut pm, &sub, 72.0, 125.0, 12.0, 126.0, true, TextAlign::Center, accent, true);
    pm
}

pub fn render_hardware_key(
    connected: bool,
    hw_online: bool,
    title: &str,
    status_label: &str,
    active: bool,
    accent: [u8; 4],
    icon_ident: &str,
) -> Pixmap {
    let mut pm = Pixmap::new(144, 144).unwrap();
    let online = connected && hw_online;
    if online && active {
        draw_active_accent_wash(&mut pm, accent, 0.34);
    }
    let ic_col = if !online {
        [96, 102, 118, 200]
    } else if active {
        accent
    } else {
        [220, 226, 238, 240]
    };
    if !draw_resolved_icon(&mut pm, icon_ident, 72.0, 50.0, 56, ic_col, true) {
        draw_symbolic_icon(&mut pm, SymIcon::WaveLogo, 72.0, 50.0, 56, ic_col);
    }
    let t_sz = fit_font_size(title, 13.5, 10.5, 128.0, true);
    draw_text(&mut pm, title, 72.0, 104.0, t_sz, 128.0, true, TextAlign::Center, [246, 248, 255, 255], true);
    let sub = if !online { "Offline" } else { status_label };
    let sub_col = if !online {
        [124, 130, 146, 255]
    } else if active {
        accent
    } else {
        [152, 164, 184, 255]
    };
    draw_text(&mut pm, sub, 72.0, 125.0, 11.5, 126.0, active, TextAlign::Center, sub_col, true);
    pm
}

pub fn render_compact_mode_key(connected: bool, is_compact: bool, accent: [u8; 4]) -> Pixmap {
    let mut pm = Pixmap::new(144, 144).unwrap();
    if connected && is_compact {
        draw_active_accent_wash(&mut pm, accent, 0.32);
    }
    let ic_col = if !connected {
        [96, 102, 118, 200]
    } else if is_compact {
        accent
    } else {
        [232, 238, 248, 245]
    };
    draw_symbolic_icon(&mut pm, SymIcon::CompactDual, 72.0, 50.0, 56, ic_col);
    draw_text(&mut pm, "Compact Mode", 72.0, 104.0, 13.0, 128.0, true, TextAlign::Center, [246, 248, 255, 255], true);
    let sub = if !connected {
        "Offline"
    } else if is_compact {
        "COMPACT"
    } else {
        "FULL VIEW"
    };
    let sub_col = if !connected {
        [124, 130, 146, 255]
    } else if is_compact {
        accent
    } else {
        [152, 164, 184, 255]
    };
    draw_text(&mut pm, sub, 72.0, 125.0, 11.5, 126.0, is_compact, TextAlign::Center, sub_col, true);
    pm
}

// --- Store Artwork & Showcase Screenshots (`--generate-assets`) ---

fn blit_pixmap(dst: &mut Pixmap, src: &Pixmap, x0: i32, y0: i32) {
    let dw = dst.width() as i32;
    let dh = dst.height() as i32;
    let sw = src.width() as i32;
    let sh = src.height() as i32;
    let sdata = src.data();
    let ddata = dst.data_mut();
    for sy in 0..sh {
        let dy = y0 + sy;
        if dy < 0 || dy >= dh {
            continue;
        }
        for sx in 0..sw {
            let dx = x0 + sx;
            if dx < 0 || dx >= dw {
                continue;
            }
            let si = ((sy * sw + sx) * 4) as usize;
            let sa = sdata[si + 3];
            if sa == 0 {
                continue;
            }
            let di = ((dy * dw + dx) * 4) as usize;
            if sa == 255 {
                ddata[di..di + 4].copy_from_slice(&sdata[si..si + 4]);
            } else {
                let a = sa as f32 / 255.0;
                let inv = 1.0 - a;
                let new_a = (sa as f32 + ddata[di + 3] as f32 * inv).round().clamp(0.0, 255.0) as u8;
                ddata[di] = (sdata[si] as f32 + ddata[di] as f32 * inv).round().clamp(0.0, new_a as f32) as u8;
                ddata[di + 1] = (sdata[si + 1] as f32 + ddata[di + 1] as f32 * inv).round().clamp(0.0, new_a as f32) as u8;
                ddata[di + 2] = (sdata[si + 2] as f32 + ddata[di + 2] as f32 * inv).round().clamp(0.0, new_a as f32) as u8;
                ddata[di + 3] = new_a;
            }
        }
    }
}

pub fn generate_store_assets(root: &Path) -> Result<(), String> {
    let assets_dir = root.join("assets");
    let shots_dir = root.join("store").join("screenshots");
    std::fs::create_dir_all(&assets_dir).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&shots_dir).map_err(|e| e.to_string())?;

    let purple = [145, 70, 255, 255];
    let green = [61, 179, 86, 255];
    let blue = [53, 132, 228, 255];
    let amber = [245, 158, 11, 255];

    // 1. assets/icon.png — preserve handcrafted official WaveController icon if present
    let icon_path = assets_dir.join("icon.png");
    if !icon_path.is_file() {
        let mut icon = Pixmap::new(256, 256).unwrap();
        fill_linear_gradient(
            &mut icon,
            2.0,
            2.0,
            252.0,
            252.0,
            48.0,
            (0.0, 0.0),
            (256.0, 256.0),
            &[
                (0.0, [26, 20, 44, 255]),
                (0.55, [19, 19, 28, 255]),
                (1.0, [14, 26, 36, 255]),
            ],
        );
        stroke_rounded_rect(&mut icon, 4.0, 4.0, 248.0, 248.0, 46.0, [145, 70, 255, 165], 4.0);
        fill_circle(&mut icon, 128.0, 114.0, 74.0, [145, 70, 255, 42]);
        fill_circle(&mut icon, 128.0, 114.0, 50.0, [56, 189, 248, 36]);
        draw_symbolic_icon(&mut icon, SymIcon::WaveLogo, 128.0, 108.0, 134, [240, 232, 255, 255]);
        let bars = [
            (46.0f32, 174.0f32, 42.0f32, [61, 179, 86, 255]),
            (107.0, 174.0, 42.0, [145, 70, 255, 255]),
            (168.0, 174.0, 42.0, [56, 189, 248, 255]),
        ];
        for (bx, by, bw, col) in bars {
            fill_rounded_rect(&mut icon, bx, by, bw, 10.0, 5.0, [34, 36, 48, 255]);
            fill_rounded_rect(&mut icon, bx, by, bw * 0.72, 10.0, 5.0, col);
            fill_circle(&mut icon, bx + bw * 0.72, by + 5.0, 7.0, [255, 255, 255, 255]);
        }
        draw_text(&mut icon, "WAVECONTROLLER", 128.0, 224.0, 17.0, 224.0, true, TextAlign::Center, [232, 236, 248, 255], true);
        icon.save_png(&icon_path).map_err(|e| e.to_string())?;
    }

    // Build reusable showcase dials (HiDPI 2x for 16:9 Screenshot 1, 1x for Screenshot 2)
    let p_xlr = DialRenderParams {
        style: DialStyle::Wave,
        volume_format: VolumeFormat::Percent,
        title: "Wave XLR",
        subtitle: "Master",
        icon_ident: "elgato-wave-xlr-symbolic",
        volume: 82,
        muted: false,
        live_meter: true,
        peak_l: 0.68,
        peak_r: 0.64,
        peak_hold: 0.76,
        is_adjusting: false,
        hide_type_badge: false,
        badge_kind: BadgeKind::Channel,
        default_badge: "",
        hardware: Some(HardwareTelemetry {
            is_online: true,
            phantom_48v: true,
        }),
        link_supported: true,
        is_linked: true,
        palette: WavePalette::midnight(purple),
        device_flash: None,
        game_art: None,
    };
    let p_spotify = DialRenderParams {
        style: DialStyle::Wave,
        volume_format: VolumeFormat::Percent,
        title: "Spotify",
        subtitle: "Personal Mix",
        icon_ident: "spotify",
        volume: 74,
        muted: false,
        live_meter: true,
        peak_l: 0.71,
        peak_r: 0.66,
        peak_hold: 0.74,
        is_adjusting: false,
        hide_type_badge: false,
        badge_kind: BadgeKind::Output,
        default_badge: "",
        hardware: None,
        link_supported: false,
        is_linked: false,
        palette: WavePalette::midnight(green),
        device_flash: None,
        game_art: None,
    };
    let p_personal = DialRenderParams {
        style: DialStyle::Wave,
        volume_format: VolumeFormat::Percent,
        title: "Personal Mix",
        subtitle: "Output",
        icon_ident: "audio-headphones-symbolic",
        volume: 90,
        muted: false,
        live_meter: true,
        peak_l: 0.80,
        peak_r: 0.78,
        peak_hold: 0.86,
        is_adjusting: false,
        hide_type_badge: false,
        badge_kind: BadgeKind::Output,
        default_badge: "Default Output",
        hardware: None,
        link_supported: false,
        is_linked: false,
        palette: WavePalette::midnight(green),
        device_flash: None,
        game_art: None,
    };
    let d_xlr_2x = render_volume_dial_2x(&p_xlr);
    let d_spotify_2x = render_volume_dial_2x(&p_spotify);
    let d_personal_2x = render_volume_dial_2x(&p_personal);
    let d_mon_2x = render_monitor_mix_dial_2x(true, true, 62, WavePalette::midnight(blue));

    let d_xlr = render_volume_dial(&p_xlr);
    let d_spotify = render_volume_dial(&p_spotify);
    let d_personal = render_volume_dial(&p_personal);

    let d_dx_xlr = render_volume_dial(&DialRenderParams {
        style: DialStyle::Dx,
        volume_format: VolumeFormat::Db,
        title: "Wave XLR",
        subtitle: "Master",
        icon_ident: "elgato-wave-xlr-symbolic",
        volume: 78,
        muted: false,
        live_meter: true,
        peak_l: 0.72,
        peak_r: 0.70,
        peak_hold: 0.76,
        is_adjusting: false,
        hide_type_badge: false,
        badge_kind: BadgeKind::Channel,
        default_badge: "",
        hardware: Some(HardwareTelemetry {
            is_online: true,
            phantom_48v: true,
        }),
        link_supported: true,
        is_linked: true,
        palette: WavePalette::midnight(purple),
        device_flash: None,
        game_art: None,
    });
    let d_dx_mute = render_volume_dial(&DialRenderParams {
        style: DialStyle::Dx,
        volume_format: VolumeFormat::Percent,
        title: "Discord",
        subtitle: "Chat Mix",
        icon_ident: "discord",
        volume: 65,
        muted: true,
        live_meter: true,
        peak_l: 0.0,
        peak_r: 0.0,
        peak_hold: 0.0,
        is_adjusting: false,
        hide_type_badge: false,
        badge_kind: BadgeKind::Source,
        default_badge: "",
        hardware: None,
        link_supported: false,
        is_linked: false,
        palette: WavePalette::midnight(blue),
        device_flash: None,
        game_art: None,
    });
    let d_hw = render_hardware_dial(true, true, "Clipguard", "ACTIVE", true, amber, WavePalette::midnight(amber), "elgato-wave-xlr-symbolic", "Wave XLR");
    let d_fx = render_fx_dial(true, "Wave XLR", true, purple);

    // 2. assets/thumbnail.png — preserve handcrafted official hero banner if present
    let thumb_path = assets_dir.join("thumbnail.png");
    if !thumb_path.is_file() {
        let mut thumb = Pixmap::new(512, 288).unwrap();
        fill_linear_gradient(
            &mut thumb,
            0.0,
            0.0,
            512.0,
            288.0,
            0.0,
            (0.0, 0.0),
            (512.0, 288.0),
            &[
                (0.0, [20, 17, 34, 255]),
                (0.6, [15, 16, 22, 255]),
                (1.0, [13, 21, 28, 255]),
            ],
        );
        draw_symbolic_icon(&mut thumb, SymIcon::WaveLogo, 44.0, 40.0, 38, purple);
        draw_text(&mut thumb, "WaveController", 72.0, 42.0, 24.0, 320.0, true, TextAlign::Left, [244, 246, 255, 255], true);
        draw_text(&mut thumb, "Native Rust Audio Mixer & Elgato Wave Suite", 72.0, 62.0, 12.5, 420.0, false, TextAlign::Left, [164, 172, 192, 255], false);
        blit_pixmap(&mut thumb, &d_xlr, 46, 80);
        blit_pixmap(&mut thumb, &d_spotify, 266, 80);
        blit_pixmap(&mut thumb, &d_dx_xlr, 46, 186);
        blit_pixmap(&mut thumb, &d_personal, 266, 186);
        thumb.save_png(&thumb_path).map_err(|e| e.to_string())?;
    }

    // 3. store/screenshots/01-wave-dials.png (900x506 16:9 HiDPI 2x2 showcase grid)
    {
        let mut s1 = Pixmap::new(900, 506).unwrap();
        fill_linear_gradient(
            &mut s1,
            0.0,
            0.0,
            900.0,
            506.0,
            0.0,
            (0.0, 0.0),
            (900.0, 506.0),
            &[
                (0.0, [18, 16, 28, 255]),
                (0.55, [13, 14, 19, 255]),
                (1.0, [12, 16, 22, 255]),
            ],
        );
        draw_text(
            &mut s1,
            "WaveController · Stream Deck + Wave Dials (30 FPS Stereo VU & Touch Controls)",
            38.0,
            40.0,
            18.0,
            824.0,
            true,
            TextAlign::Left,
            [238, 242, 252, 255],
            false,
        );
        fill_rounded_rect(&mut s1, 28.0, 58.0, 844.0, 426.0, 18.0, [8, 8, 12, 255]);
        stroke_rounded_rect(&mut s1, 28.0, 58.0, 844.0, 426.0, 18.0, [52, 54, 70, 255], 1.8);

        // 2x2 HiDPI (400x200 each) with crisp 14px gutter
        blit_pixmap(&mut s1, &d_xlr_2x, 42, 70);
        blit_pixmap(&mut s1, &d_spotify_2x, 458, 70);
        blit_pixmap(&mut s1, &d_personal_2x, 42, 276);
        blit_pixmap(&mut s1, &d_mon_2x, 458, 276);
        s1.save_png(shots_dir.join("01-wave-dials.png")).map_err(|e| e.to_string())?;
    }

    // 4. store/screenshots/02-dx-dials-and-keys.png (848x340 DX dials + 5 studio LCD keys)
    {
        let mut s2 = Pixmap::new(848, 340).unwrap();
        fill_rounded_rect(&mut s2, 0.0, 0.0, 848.0, 340.0, 0.0, [14, 14, 18, 255]);
        draw_text(&mut s2, "DX Radial Dials, DSP FX Rack & Technical Effect Glyph LCD Keys", 24.0, 32.0, 15.0, 800.0, true, TextAlign::Left, [234, 238, 248, 255], false);
        blit_pixmap(&mut s2, &d_dx_xlr, 24, 48);
        blit_pixmap(&mut s2, &d_dx_mute, 224, 48);
        blit_pixmap(&mut s2, &d_fx, 424, 48);
        blit_pixmap(&mut s2, &d_hw, 624, 48);

        let keys = [
            render_fader_key(true, "Wave XLR", "Master", "elgato-wave-xlr-symbolic", 82, false, VolumeFormat::Percent, "toggle", true, purple, None),
            render_fx_key(true, "Wave XLR", true, purple),
            render_effect_key(true, "AI Denoise", "dsp_noise_suppression", "AI", true, true, [56, 189, 248, 255]),
            render_effect_key(true, "Vocal EQ", "dsp_equalizer", "EQ", true, true, purple),
            render_compact_mode_key(true, true, green),
        ];
        for (i, k) in keys.iter().enumerate() {
            let kx = 24 + (i as i32) * 164;
            let ky = 172;
            fill_rounded_rect(&mut s2, kx as f32 - 2.0, ky as f32 - 2.0, 148.0, 148.0, 18.0, [0, 0, 0, 255]);
            stroke_rounded_rect(&mut s2, kx as f32 - 2.0, ky as f32 - 2.0, 148.0, 148.0, 18.0, [48, 50, 64, 255], 1.5);
            blit_pixmap(&mut s2, k, kx, ky);
        }
        s2.save_png(shots_dir.join("02-dx-dials-and-keys.png")).map_err(|e| e.to_string())?;
    }

    Ok(())
}

fn scale_pixmap(src: &Pixmap, dst_w: u32, dst_h: u32) -> Pixmap {
    let mut unpre = image::RgbaImage::new(src.width(), src.height());
    let sdata = src.data();
    for y in 0..src.height() {
        for x in 0..src.width() {
            let i = ((y * src.width() + x) * 4) as usize;
            let a = sdata[i + 3];
            let (r, g, b) = if a == 0 {
                (0, 0, 0)
            } else if a == 255 {
                (sdata[i], sdata[i + 1], sdata[i + 2])
            } else {
                let f = 255.0 / a as f32;
                (
                    (sdata[i] as f32 * f).round().clamp(0.0, 255.0) as u8,
                    (sdata[i + 1] as f32 * f).round().clamp(0.0, 255.0) as u8,
                    (sdata[i + 2] as f32 * f).round().clamp(0.0, 255.0) as u8,
                )
            };
            unpre.put_pixel(x, y, image::Rgba([r, g, b, a]));
        }
    }
    let resized = image::imageops::resize(&unpre, dst_w, dst_h, image::imageops::FilterType::Lanczos3);
    let mut out = Pixmap::new(dst_w, dst_h).unwrap();
    let ddata = out.data_mut();
    for y in 0..dst_h {
        for x in 0..dst_w {
            let p = resized.get_pixel(x, y);
            let af = p[3] as f32 / 255.0;
            let i = ((y * dst_w + x) * 4) as usize;
            ddata[i] = (p[0] as f32 * af).round().clamp(0.0, p[3] as f32) as u8;
            ddata[i + 1] = (p[1] as f32 * af).round().clamp(0.0, p[3] as f32) as u8;
            ddata[i + 2] = (p[2] as f32 * af).round().clamp(0.0, p[3] as f32) as u8;
            ddata[i + 3] = p[3];
        }
    }
    out
}

fn load_rounded_panel_image(path: &Path, dst_w: u32, dst_h: u32, radius: f32) -> Result<Pixmap, String> {
    let img = image::open(path).map_err(|e| e.to_string())?.to_rgba8();
    let resized = image::imageops::resize(&img, dst_w, dst_h, image::imageops::FilterType::Lanczos3);
    let mut pm = Pixmap::new(dst_w, dst_h).ok_or_else(|| "pixmap alloc failed".to_string())?;
    let data = pm.data_mut();
    let (wf, hf) = (dst_w as f32, dst_h as f32);
    for y in 0..dst_h {
        for x in 0..dst_w {
            let hw = wf * 0.5;
            let hh = hf * 0.5;
            let px = (x as f32 + 0.5 - hw).abs() - (hw - radius);
            let py = (y as f32 + 0.5 - hh).abs() - (hh - radius);
            let d = (px.max(0.0).hypot(py.max(0.0))) + px.max(py).min(0.0) - radius;
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov <= 0.002 {
                continue;
            }
            let p = resized.get_pixel(x, y);
            let a = (p[3] as f32 / 255.0) * cov;
            let a_u8 = (a * 255.0).round().clamp(0.0, 255.0) as u8;
            let i = ((y * dst_w + x) * 4) as usize;
            data[i] = (p[0] as f32 * a).round().clamp(0.0, a_u8 as f32) as u8;
            data[i + 1] = (p[1] as f32 * a).round().clamp(0.0, a_u8 as f32) as u8;
            data[i + 2] = (p[2] as f32 * a).round().clamp(0.0, a_u8 as f32) as u8;
            data[i + 3] = a_u8;
        }
    }
    Ok(pm)
}

/// Generates Screenshot 3 (`1280x720`, 16:9) showcasing WaveController's game channels
/// automatically mirrored onto Ballista Stream Deck + dials and LCD keys.
pub fn generate_game_art_screenshot(wc_panel_path: &Path, out_path: &Path) -> Result<(), String> {
    let steam_art = |appid: &str, hide_title: bool| -> Option<ResolvedGameArt> {
        let prefs: &[&str] = if hide_title {
            &["library_header.jpg", "library_header.png", "header.jpg", "library_hero.jpg"]
        } else {
            &["library_hero.jpg", "library_hero.png", "library_header.jpg", "header.jpg"]
        };
        let p = find_local_steam_art(appid, prefs)?;
        Some(ResolvedGameArt {
            path: p,
            mtime_secs: 0,
            hide_title_overlay: hide_title,
        })
    };

    let art_clair = steam_art("1903340", true);
    let art_halo = steam_art("2806050", false);
    let art_prag = steam_art("3357650", false);
    let art_ow = steam_art("2357570", false);

    let purple = [145, 70, 255, 255];
    let cyan = [56, 189, 248, 255];
    let green = [61, 179, 86, 255];

    let d_clair = render_volume_dial_2x(&DialRenderParams {
        style: DialStyle::Wave,
        volume_format: VolumeFormat::Percent,
        title: "Clair Obscur: Expedition 33",
        subtitle: "Master",
        icon_ident: "input-gaming-symbolic",
        volume: 86,
        muted: false,
        live_meter: true,
        peak_l: 0.78,
        peak_r: 0.72,
        peak_hold: 0.82,
        is_adjusting: false,
        hide_type_badge: false,
        badge_kind: BadgeKind::Channel,
        default_badge: "",
        hardware: None,
        link_supported: true,
        is_linked: true,
        palette: WavePalette::midnight(purple),
        device_flash: None,
        game_art: art_clair.as_ref(),
    });
    let d_halo = render_volume_dial_2x(&DialRenderParams {
        style: DialStyle::Wave,
        volume_format: VolumeFormat::Percent,
        title: "Halo: Campaign Evolved",
        subtitle: "Master",
        icon_ident: "input-gaming-symbolic",
        volume: 92,
        muted: false,
        live_meter: true,
        peak_l: 0.71,
        peak_r: 0.67,
        peak_hold: 0.76,
        is_adjusting: false,
        hide_type_badge: false,
        badge_kind: BadgeKind::Channel,
        default_badge: "",
        hardware: None,
        link_supported: true,
        is_linked: true,
        palette: WavePalette::midnight(purple),
        device_flash: None,
        game_art: art_halo.as_ref(),
    });
    let d_prag = render_volume_dial_2x(&DialRenderParams {
        style: DialStyle::Dx,
        volume_format: VolumeFormat::Db,
        title: "PRAGMATA",
        subtitle: "Master",
        icon_ident: "input-gaming-symbolic",
        volume: 82,
        muted: false,
        live_meter: true,
        peak_l: 0.74,
        peak_r: 0.70,
        peak_hold: 0.78,
        is_adjusting: false,
        hide_type_badge: false,
        badge_kind: BadgeKind::Channel,
        default_badge: "",
        hardware: None,
        link_supported: false,
        is_linked: false,
        palette: WavePalette::midnight(purple),
        device_flash: None,
        game_art: art_prag.as_ref(),
    });
    let d_ow = render_volume_dial_2x(&DialRenderParams {
        style: DialStyle::Wave,
        volume_format: VolumeFormat::Percent,
        title: "Overwatch®",
        subtitle: "Game Mix",
        icon_ident: "input-gaming-symbolic",
        volume: 80,
        muted: false,
        live_meter: true,
        peak_l: 0.75,
        peak_r: 0.69,
        peak_hold: 0.79,
        is_adjusting: false,
        hide_type_badge: false,
        badge_kind: BadgeKind::Output,
        default_badge: "",
        hardware: None,
        link_supported: false,
        is_linked: false,
        palette: WavePalette::midnight(cyan),
        device_flash: None,
        game_art: art_ow.as_ref(),
    });

    let mut canvas = Pixmap::new(1280, 720).unwrap();
    fill_linear_gradient(
        &mut canvas,
        0.0,
        0.0,
        1280.0,
        720.0,
        0.0,
        (0.0, 0.0),
        (1280.0, 720.0),
        &[
            (0.0, [22, 16, 36, 255]),
            (0.50, [14, 15, 21, 255]),
            (1.0, [12, 18, 26, 255]),
        ],
    );

    // Header text
    draw_text(
        &mut canvas,
        "Mirrored Game Channel Artwork",
        36.0,
        46.0,
        28.0,
        1208.0,
        true,
        TextAlign::Left,
        [244, 246, 255, 255],
        true,
    );
    draw_text(
        &mut canvas,
        "Game channels automatically reflect their WaveController game art on dials & keys when enabled",
        36.0,
        72.0,
        15.5,
        1208.0,
        false,
        TextAlign::Left,
        [172, 178, 198, 255],
        false,
    );

    // Left panel: WaveController Mixer game channels
    fill_rounded_rect(&mut canvas, 32.0, 94.0, 566.0, 372.0, 16.0, [13, 14, 20, 255]);
    stroke_rounded_rect(&mut canvas, 32.0, 94.0, 566.0, 372.0, 16.0, [68, 56, 98, 220], 1.5);
    draw_text(
        &mut canvas,
        "WAVECONTROLLER MIXER",
        50.0,
        120.0,
        12.5,
        360.0,
        true,
        TextAlign::Left,
        [182, 142, 255, 255],
        false,
    );
    let wc_panel = load_rounded_panel_image(wc_panel_path, 538, 300, 10.0)?;
    blit_premultiplied(&mut canvas, &wc_panel, 46, 138);

    // Center sync arrow badge
    fill_circle(&mut canvas, 626.0, 280.0, 20.0, [145, 70, 255, 45]);
    fill_circle(&mut canvas, 626.0, 280.0, 15.0, [34, 24, 58, 255]);
    stroke_rounded_rect(&mut canvas, 611.0, 265.0, 30.0, 30.0, 15.0, [145, 70, 255, 220], 1.5);
    stroke_line(&mut canvas, 618.5, 280.0, 633.0, 280.0, [244, 246, 255, 255], 2.2);
    stroke_polyline(
        &mut canvas,
        &[(628.0, 274.5), (633.5, 280.0), (628.0, 285.5)],
        [244, 246, 255, 255],
        2.2,
    );

    // Right panel: 2x2 Ballista Stream Deck + Dials
    fill_rounded_rect(&mut canvas, 654.0, 94.0, 594.0, 372.0, 16.0, [13, 14, 20, 255]);
    stroke_rounded_rect(&mut canvas, 654.0, 94.0, 594.0, 372.0, 16.0, [52, 62, 86, 220], 1.5);
    draw_text(
        &mut canvas,
        "BALLISTA STREAM DECK + DIALS",
        674.0,
        120.0,
        12.5,
        420.0,
        true,
        TextAlign::Left,
        [118, 208, 255, 255],
        false,
    );

    let dial_slots = [
        (scale_pixmap(&d_clair, 274, 137), 672, 138),
        (scale_pixmap(&d_halo, 274, 137), 960, 138),
        (scale_pixmap(&d_prag, 274, 137), 672, 292),
        (scale_pixmap(&d_ow, 274, 137), 960, 292),
    ];
    for (d, x, y) in &dial_slots {
        blit_pixmap(&mut canvas, d, *x, *y);
    }

    // Bottom panel: 4 matching 144x144 Stream Deck LCD Keys
    fill_rounded_rect(&mut canvas, 32.0, 486.0, 1216.0, 202.0, 16.0, [13, 14, 20, 255]);
    stroke_rounded_rect(&mut canvas, 32.0, 486.0, 1216.0, 202.0, 16.0, [52, 56, 74, 220], 1.5);

    fill_rounded_rect(&mut canvas, 58.0, 514.0, 86.0, 22.0, 11.0, [42, 28, 72, 255]);
    stroke_rounded_rect(&mut canvas, 58.0, 514.0, 86.0, 22.0, 11.0, [145, 70, 255, 210], 1.2);
    draw_text(&mut canvas, "LCD KEYS", 101.0, 529.0, 11.0, 76.0, true, TextAlign::Center, [224, 204, 255, 255], false);

    draw_text(&mut canvas, "Stream Deck Keys Included", 58.0, 568.0, 21.0, 410.0, true, TextAlign::Left, [242, 246, 255, 255], false);
    draw_text(&mut canvas, "Same game artwork adapts automatically", 58.0, 596.0, 14.0, 410.0, false, TextAlign::Left, [168, 176, 196, 255], false);
    draw_text(&mut canvas, "for Stream Deck XL, MK.2, Mini & Neo.", 58.0, 617.0, 14.0, 410.0, false, TextAlign::Left, [168, 176, 196, 255], false);
    draw_text(&mut canvas, "Zero extra setup · mirrors Hide Title Overlay live", 58.0, 652.0, 12.5, 410.0, true, TextAlign::Left, [145, 218, 166, 255], false);

    let keys = [
        render_fader_key(true, "Clair Obscur: Expedition 33", "Master", "input-gaming-symbolic", 86, false, VolumeFormat::Percent, "toggle", false, purple, art_clair.as_ref()),
        render_fader_key(true, "Halo: Campaign Evolved", "Master", "input-gaming-symbolic", 92, false, VolumeFormat::Percent, "toggle", false, purple, art_halo.as_ref()),
        render_fader_key(true, "PRAGMATA", "Personal Mix", "input-gaming-symbolic", 82, false, VolumeFormat::Percent, "toggle", false, green, art_prag.as_ref()),
        render_fader_key(true, "Overwatch®", "Game Mix", "input-gaming-symbolic", 80, false, VolumeFormat::Percent, "toggle", false, cyan, art_ow.as_ref()),
    ];
    for (i, k) in keys.iter().enumerate() {
        let kx = 504 + (i as i32) * 182;
        let ky = 515;
        fill_rounded_rect(&mut canvas, kx as f32 - 3.0, ky as f32 - 3.0, 150.0, 150.0, 18.0, [0, 0, 0, 255]);
        stroke_rounded_rect(&mut canvas, kx as f32 - 3.0, ky as f32 - 3.0, 150.0, 150.0, 18.0, [58, 62, 80, 255], 1.5);
        blit_pixmap(&mut canvas, k, kx, ky);
    }

    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    canvas.save_png(out_path).map_err(|e| e.to_string())
}

/// Generates a visual verification sheet showcasing side-by-side `1×2` vertical sliders
/// (Live VU Minimalist, Live VU + Labels, Stitched Portrait Game Art + VU, Custom Color, Muted).
pub fn generate_vertical_slider_preview(out_path: &Path) -> Result<(), String> {
    let mut canvas = Pixmap::new(1280, 620).ok_or("Pixmap alloc failed")?;
    fill_linear_gradient(
        &mut canvas,
        0.0,
        0.0,
        1280.0,
        620.0,
        0.0,
        (0.0, 0.0),
        (1280.0, 620.0),
        &[(0.0, [11, 12, 18, 255]), (1.0, [19, 22, 34, 255])],
    );

    draw_text(
        &mut canvas,
        "WaveController · Self-Aware 1×2 Vertical Volume Sliders & Live VU",
        40.0,
        48.0,
        24.0,
        1200.0,
        true,
        TextAlign::Left,
        [244, 246, 255, 255],
        false,
    );
    draw_text(
        &mut canvas,
        "Auto-stitches matching adjacent Channel, Sub-Mix & Master Mix keys per column — zero conflict side-by-side on Stream Deck XL",
        40.0,
        74.0,
        14.0,
        1200.0,
        false,
        TextAlign::Left,
        [156, 168, 194, 255],
        false,
    );

    let game_art = ["1903340", "1240440", "2357570", "1091500", "292030"]
        .iter()
        .find_map(|aid| {
            find_local_steam_art(
                aid,
                &[
                    "library_600x900_2x.jpg",
                    "library_600x900.jpg",
                    "library_capsule.jpg",
                    "library_header.jpg",
                    "header.jpg",
                ],
            )
        })
        .map(|path| ResolvedGameArt {
            path,
            mtime_secs: 1,
            hide_title_overlay: true,
        });

    let cols: &[(&str, &str, VerticalSliderKeyParams<'_>, VerticalSliderKeyParams<'_>)] = &[
        (
            "Col 1 · Live VU",
            "Minimalist (Default)",
            VerticalSliderKeyParams {
                connected: true,
                is_top: true,
                title: "Wave XLR",
                volume: 92,
                muted: false,
                fmt: VolumeFormat::Percent,
                live_meter: true,
                peak: 0.72,
                peak_hold: 0.84,
                slider_color: [145, 70, 255, 255],
                show_label: false,
                game_art: None,
            },
            VerticalSliderKeyParams {
                connected: true,
                is_top: false,
                title: "Wave XLR",
                volume: 92,
                muted: false,
                fmt: VolumeFormat::Percent,
                live_meter: true,
                peak: 0.72,
                peak_hold: 0.84,
                slider_color: [145, 70, 255, 255],
                show_label: false,
                game_art: None,
            },
        ),
        (
            "Col 2 · Labels + VU",
            "Channel / Sub-Mix",
            VerticalSliderKeyParams {
                connected: true,
                is_top: true,
                title: "Spotify",
                volume: 68,
                muted: false,
                fmt: VolumeFormat::Percent,
                live_meter: true,
                peak: 0.62,
                peak_hold: 0.67,
                slider_color: [61, 179, 86, 255],
                show_label: true,
                game_art: None,
            },
            VerticalSliderKeyParams {
                connected: true,
                is_top: false,
                title: "Spotify",
                volume: 68,
                muted: false,
                fmt: VolumeFormat::Percent,
                live_meter: true,
                peak: 0.62,
                peak_hold: 0.67,
                slider_color: [61, 179, 86, 255],
                show_label: true,
                game_art: None,
            },
        ),
        (
            "Col 3 · Game Art",
            "Stitched Portrait Cover",
            VerticalSliderKeyParams {
                connected: true,
                is_top: true,
                title: "Game Audio",
                volume: 90,
                muted: false,
                fmt: VolumeFormat::Percent,
                live_meter: true,
                peak: 0.84,
                peak_hold: 0.89,
                slider_color: [145, 70, 255, 255],
                show_label: true,
                game_art: game_art.as_ref(),
            },
            VerticalSliderKeyParams {
                connected: true,
                is_top: false,
                title: "Game Audio",
                volume: 90,
                muted: false,
                fmt: VolumeFormat::Percent,
                live_meter: true,
                peak: 0.84,
                peak_hold: 0.89,
                slider_color: [145, 70, 255, 255],
                show_label: true,
                game_art: game_art.as_ref(),
            },
        ),
        (
            "Col 4 · Solid Color",
            "VU Off · Mix Accent",
            VerticalSliderKeyParams {
                connected: true,
                is_top: true,
                title: "Personal Mix",
                volume: 75,
                muted: false,
                fmt: VolumeFormat::Db,
                live_meter: false,
                peak: 0.0,
                peak_hold: 0.0,
                slider_color: [145, 70, 255, 255],
                show_label: true,
                game_art: None,
            },
            VerticalSliderKeyParams {
                connected: true,
                is_top: false,
                title: "Personal Mix",
                volume: 75,
                muted: false,
                fmt: VolumeFormat::Db,
                live_meter: false,
                peak: 0.0,
                peak_hold: 0.0,
                slider_color: [145, 70, 255, 255],
                show_label: true,
                game_art: None,
            },
        ),
        (
            "Col 5 · Muted",
            "Long-Press Mute",
            VerticalSliderKeyParams {
                connected: true,
                is_top: true,
                title: "Discord",
                volume: 55,
                muted: true,
                fmt: VolumeFormat::Percent,
                live_meter: true,
                peak: 0.0,
                peak_hold: 0.0,
                slider_color: [145, 70, 255, 255],
                show_label: true,
                game_art: None,
            },
            VerticalSliderKeyParams {
                connected: true,
                is_top: false,
                title: "Discord",
                volume: 55,
                muted: true,
                fmt: VolumeFormat::Percent,
                live_meter: true,
                peak: 0.0,
                peak_hold: 0.0,
                slider_color: [145, 70, 255, 255],
                show_label: true,
                game_art: None,
            },
        ),
    ];

    let start_x = 84;
    let col_step = 236;
    let top_y = 132;
    let bot_y = 296;

    for (i, (heading, sub, top_p, bot_p)) in cols.iter().enumerate() {
        let kx = start_x + (i as i32) * col_step;
        let card_x = kx as f32 - 20.0;
        fill_rounded_rect(&mut canvas, card_x, 108.0, 184.0, 444.0, 20.0, [15, 17, 25, 255]);
        stroke_rounded_rect(&mut canvas, card_x, 108.0, 184.0, 444.0, 20.0, [46, 52, 72, 220], 1.5);

        let top_pm = render_vertical_slider_key(top_p);
        let bot_pm = render_vertical_slider_key(bot_p);

        for (pm_key, ky) in [(&top_pm, top_y), (&bot_pm, bot_y)] {
            // Simulate a custom Stream Deck grid page wallpaper behind each transparent key
            fill_rounded_rect(&mut canvas, kx as f32 - 4.0, ky as f32 - 4.0, 152.0, 152.0, 16.0, [14, 15, 22, 255]);
            for g in 1..6 {
                let gx = kx as f32 + g as f32 * 24.0;
                let gy = ky as f32 + g as f32 * 24.0;
                stroke_line(&mut canvas, gx, ky as f32 + 4.0, gx, ky as f32 + 140.0, [58, 64, 82, 130], 2.0);
                stroke_line(&mut canvas, kx as f32 + 4.0, gy, kx as f32 + 140.0, gy, [58, 64, 82, 130], 2.0);
            }
            stroke_rounded_rect(&mut canvas, kx as f32 - 4.0, ky as f32 - 4.0, 152.0, 152.0, 16.0, [64, 70, 92, 230], 1.5);
            blit_premultiplied(&mut canvas, pm_key, kx, ky);
        }

        draw_text(
            &mut canvas,
            heading,
            kx as f32 + 72.0,
            492.0,
            15.0,
            172.0,
            true,
            TextAlign::Center,
            [240, 244, 255, 255],
            false,
        );
        draw_text(
            &mut canvas,
            sub,
            kx as f32 + 72.0,
            516.0,
            12.5,
            172.0,
            false,
            TextAlign::Center,
            [148, 160, 188, 255],
            false,
        );
    }

    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    canvas.save_png(out_path).map_err(|e| e.to_string())
}
