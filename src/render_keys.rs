use crate::draw::{
    blend_rgb, downsample_2x, draw_active_accent_wash, draw_text, fill_circle, fill_linear_gradient,
    fill_rounded_rect, fit_font_size, measure_text_px, stroke_arc, stroke_line, stroke_polyline,
    stroke_rounded_rect, TextAlign,
};
use crate::icons::{draw_resolved_icon, draw_symbolic_icon, BadgeKind, SymIcon};
use crate::render_dial::{
    format_volume, render_hardware_dial, render_monitor_mix_dial, render_volume_dial,
    DialRenderParams, DialStyle, HardwareTelemetry, VolumeFormat, WavePalette,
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

/// Renders a clean 144x144 transparent-background LCD key for ChannelMaster / SubMix / MixMaster.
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
) -> Pixmap {
    let mut pm = Pixmap::new(144, 144).unwrap();

    if !connected {
        let ic = if is_mic { SymIcon::Mic } else { SymIcon::VolumeHigh };
        draw_symbolic_icon(&mut pm, ic, 72.0, 52.0, 54, [96, 102, 118, 210]);
        draw_text(&mut pm, title, 72.0, 104.0, 13.5, 128.0, true, TextAlign::Center, [180, 186, 202, 255], true);
        draw_text(&mut pm, "Offline", 72.0, 124.0, 11.5, 126.0, false, TextAlign::Center, [120, 126, 142, 255], true);
        return pm;
    }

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

    let title_sz = fit_font_size(title, 14.0, 11.0, 128.0, true);
    draw_text(&mut pm, title, 72.0, 104.0, title_sz, 128.0, true, TextAlign::Center, [246, 248, 255, 255], true);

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
    } else {
        [156, 170, 192, 255]
    };
    draw_text(&mut pm, &sub_str, 72.0, 125.0, 11.5, 128.0, muted, TextAlign::Center, sub_col, true);

    pm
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
    draw_symbolic_icon(&mut pm, SymIcon::WaveXlr, 72.0, 50.0, 56, ic_col);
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

    // 1. assets/icon.png (256x256 Ballista Store Icon)
    {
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
        // Subtle glow halo
        fill_circle(&mut icon, 128.0, 114.0, 74.0, [145, 70, 255, 42]);
        fill_circle(&mut icon, 128.0, 114.0, 50.0, [56, 189, 248, 36]);
        // Crisp luminous waveform logo
        draw_symbolic_icon(&mut icon, SymIcon::WaveLogo, 128.0, 108.0, 134, [240, 232, 255, 255]);
        // Mini 3-channel VU mixer bars at bottom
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
        icon.save_png(assets_dir.join("icon.png")).map_err(|e| e.to_string())?;
    }

    // Build reusable showcase dials
    let d_xlr = render_volume_dial(&DialRenderParams {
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
    });
    let d_spotify = render_volume_dial(&DialRenderParams {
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
    });
    let d_personal = render_volume_dial(&DialRenderParams {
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
    });
    let d_mon = render_monitor_mix_dial(true, true, 62, WavePalette::midnight(blue));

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
    });
    let d_hw = render_hardware_dial(true, true, "Clipguard", "ACTIVE", true, amber, WavePalette::midnight(amber));
    let d_fx = render_fx_dial(true, "Wave XLR", true, purple);

    // 2. assets/thumbnail.png (512x288 Ballista Store Thumbnail)
    {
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

        // Four featured dials (Wave & DX showcase)
        blit_pixmap(&mut thumb, &d_xlr, 46, 80);
        blit_pixmap(&mut thumb, &d_spotify, 266, 80);
        blit_pixmap(&mut thumb, &d_dx_xlr, 46, 186);
        blit_pixmap(&mut thumb, &d_personal, 266, 186);
        thumb.save_png(assets_dir.join("thumbnail.png")).map_err(|e| e.to_string())?;
    }

    // 3. store/screenshots/01-wave-dials.png (848x180 full 4-dial Stream Deck + strip)
    {
        let mut s1 = Pixmap::new(848, 180).unwrap();
        fill_rounded_rect(&mut s1, 0.0, 0.0, 848.0, 180.0, 0.0, [14, 14, 18, 255]);
        draw_text(&mut s1, "WaveController · Stream Deck + Wave Dials (30 FPS Stereo VU & Touch Controls)", 24.0, 32.0, 15.0, 800.0, true, TextAlign::Left, [234, 238, 248, 255], false);
        fill_rounded_rect(&mut s1, 18.0, 50.0, 812.0, 112.0, 14.0, [8, 8, 11, 255]);
        stroke_rounded_rect(&mut s1, 18.0, 50.0, 812.0, 112.0, 14.0, [48, 50, 64, 255], 1.5);
        blit_pixmap(&mut s1, &d_xlr, 24, 56);
        blit_pixmap(&mut s1, &d_spotify, 224, 56);
        blit_pixmap(&mut s1, &d_personal, 424, 56);
        blit_pixmap(&mut s1, &d_mon, 624, 56);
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
            render_fader_key(true, "Wave XLR", "Master", "elgato-wave-xlr-symbolic", 82, false, VolumeFormat::Percent, "toggle", true, purple),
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
