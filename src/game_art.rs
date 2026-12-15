use crate::wc_client::WcChannel;
use image::imageops::FilterType;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::UNIX_EPOCH;
use tiny_skia::Pixmap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedGameArt {
    pub path: PathBuf,
    pub mtime_secs: u64,
    pub hide_title_overlay: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BackdropMode {
    WaveClean,
    WaveWithTitle,
    DxClean,
    DxWithTitle,
    KeyClean,
    KeyWithTitle,
    SliderVertical,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CacheKey {
    path: PathBuf,
    mtime_secs: u64,
    w: u32,
    h: u32,
    radius_x10: u32,
    mode: BackdropMode,
    muted: bool,
}

fn backdrop_cache() -> &'static Mutex<HashMap<CacheKey, Arc<Pixmap>>> {
    static CACHE: OnceLock<Mutex<HashMap<CacheKey, Arc<Pixmap>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn file_mtime_secs(path: &Path) -> u64 {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn image_aspect_ratio(path: &Path) -> Option<f32> {
    let (w, h) = image::image_dimensions(path).ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    Some(w as f32 / h as f32)
}

fn sanitize_sgdb_token(tok: &str) -> String {
    let low = tok.trim().to_ascii_lowercase();
    let mut out = String::with_capacity(low.len());
    let mut prev_us = false;
    for ch in low.chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-' {
            out.push(ch);
            prev_us = false;
        } else if !prev_us {
            out.push('_');
            prev_us = true;
        }
    }
    out
}

fn find_sgdb_raw_banner(steam_app_id: Option<&str>, game_name: &str) -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    let banners_dir = PathBuf::from(home).join(".config/WaveController/banners");
    if !banners_dir.is_dir() {
        return None;
    }
    let mut tokens: Vec<&str> = Vec::new();
    if let Some(aid) = steam_app_id {
        if !aid.trim().is_empty() {
            tokens.push(aid.trim());
        }
    }
    if !game_name.trim().is_empty() {
        tokens.push(game_name.trim());
    }
    for tok in tokens {
        let safe = sanitize_sgdb_token(tok);
        let p = banners_dir.join(format!("sgdb_raw_{safe}.png"));
        if let Ok(meta) = std::fs::metadata(&p) {
            if meta.is_file() && meta.len() > 512 {
                return Some(p);
            }
        }
    }
    None
}

/// Scans Steam's local `appcache/librarycache/<appid>/` (both root and hashed subdirs)
/// returning the highest-priority existing image matching `preferred_names`.
pub fn find_local_steam_art(steam_app_id: &str, preferred_names: &[&str]) -> Option<PathBuf> {
    let aid = steam_app_id.trim();
    if aid.is_empty() || !aid.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let home = std::env::var("HOME").ok()?;
    let h = PathBuf::from(home);
    let steam_roots = [
        h.join(".local/share/Steam"),
        h.join(".steam/steam"),
        h.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
    ];

    for sr in &steam_roots {
        let cache_dir = sr.join("appcache/librarycache").join(aid);
        if !cache_dir.is_dir() {
            continue;
        }
        let mut found: HashMap<String, PathBuf> = HashMap::new();
        if let Ok(rd) = std::fs::read_dir(&cache_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_file() {
                    if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                        let low = name.to_ascii_lowercase();
                        if preferred_names.contains(&low.as_str()) {
                            found.entry(low).or_insert(p);
                        }
                    }
                } else if p.is_dir() {
                    if let Ok(sub_rd) = std::fs::read_dir(&p) {
                        for sub in sub_rd.flatten() {
                            let sp = sub.path();
                            if sp.is_file() {
                                if let Some(name) = sp.file_name().and_then(|n| n.to_str()) {
                                    let low = name.to_ascii_lowercase();
                                    if preferred_names.contains(&low.as_str()) {
                                        found.entry(low).or_insert(sp);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        for &pref in preferred_names {
            if let Some(p) = found.get(pref) {
                return Some(p.clone());
            }
        }
    }
    None
}

/// Resolves portrait-first local game artwork for a stitched `1×2` vertical volume slider.
/// Prioritizes Steam portrait covers (`library_600x900` / `library_capsule`) so tall `1:2.13`
/// faders display crisp full-bleed cover art, falling back cleanly to headers/heroes/SGDB/custom.
pub fn resolve_game_art_vertical_slider(
    ch: &WcChannel,
    global_enable_game_banners: bool,
) -> Option<ResolvedGameArt> {
    if !ch.is_banner_enabled(global_enable_game_banners) {
        return None;
    }

    let hide_title = ch.hide_title_overlay;
    let steam_aid = ch.effective_steam_app_id();

    // 1. Prefer vertical Steam portrait cover art (600x900 / capsule) for tall 1x2 sliders
    if let Some(ref aid) = steam_aid {
        let portrait_prefs: &[&str] = &[
            "library_600x900_2x.jpg",
            "library_600x900_2x.png",
            "library_600x900.jpg",
            "library_600x900.png",
            "library_capsule.jpg",
            "library_capsule.png",
        ];
        if let Some(p) = find_local_steam_art(aid, portrait_prefs) {
            return Some(ResolvedGameArt {
                mtime_secs: file_mtime_secs(&p),
                path: p,
                hide_title_overlay: hide_title,
            });
        }
    }

    // 2. Fallback to standard game art resolution (custom banner, SGDB, Steam header/hero)
    resolve_game_art(ch, global_enable_game_banners, true)
}

/// Resolves the best local game artwork for a channel, mirroring WaveController's
/// `enable_game_banners`, per-channel `banner_enabled`, `custom_banner_path`,
/// `use_sgdb`, `steam_app_id`, and `hide_title_overlay` configuration.
pub fn resolve_game_art(
    ch: &WcChannel,
    global_enable_game_banners: bool,
    is_key: bool,
) -> Option<ResolvedGameArt> {
    if !ch.is_banner_enabled(global_enable_game_banners) {
        return None;
    }

    let hide_title = ch.hide_title_overlay;
    let steam_aid = ch.effective_steam_app_id();
    let mut ultrawide_fallback: Option<PathBuf> = None;

    // 1. Custom banner path: use directly if its aspect ratio is card-friendly (<= 4.0:1).
    //    If it's an ultra-wide desktop row ribbon (e.g. 534x56 = 9.5:1), prefer native 2:1 / 3:1
    //    Steam/SGDB card art first so the dial isn't severely cropped or stretched.
    let custom = ch.custom_banner_path.trim();
    if !custom.is_empty() {
        let cp = PathBuf::from(custom);
        if cp.is_file() {
            let aspect = image_aspect_ratio(&cp).unwrap_or(2.0);
            if aspect <= 4.0 {
                return Some(ResolvedGameArt {
                    mtime_secs: file_mtime_secs(&cp),
                    path: cp,
                    hide_title_overlay: hide_title,
                });
            } else {
                ultrawide_fallback = Some(cp);
            }
        }
    }

    // 2. SteamGridDB downloaded raw artwork (mirrors WaveController channel_card.py priority)
    let sgdb_raw = find_sgdb_raw_banner(steam_aid.as_deref(), &ch.name);
    let sgdb_active = match ch.use_sgdb {
        Some(true) => true,
        Some(false) => false,
        None => sgdb_raw.is_some(),
    };
    if sgdb_active {
        if let Some(p) = sgdb_raw {
            if image_aspect_ratio(&p).unwrap_or(2.0) <= 4.0 {
                return Some(ResolvedGameArt {
                    mtime_secs: file_mtime_secs(&p),
                    path: p,
                    hide_title_overlay: hide_title,
                });
            } else if ultrawide_fallback.is_none() {
                ultrawide_fallback = Some(p);
            }
        }
    }

    // 3. Local Steam librarycache artwork matching hide_title_overlay intent:
    //    - hide_title_overlay == true  -> Official Header (2.14:1 with baked-in game logo!)
    //    - hide_title_overlay == false -> Textless Hero (3.10:1 clean backdrop behind title!)
    if let Some(ref aid) = steam_aid {
        let prefs: &[&str] = if is_key {
            if hide_title {
                &[
                    "library_header.jpg",
                    "library_header.png",
                    "header.jpg",
                    "header.png",
                    "library_capsule.jpg",
                    "library_capsule.png",
                    "library_hero.jpg",
                    "library_hero.png",
                ]
            } else {
                &[
                    "library_hero.jpg",
                    "library_hero.png",
                    "library_capsule.jpg",
                    "library_capsule.png",
                    "library_header.jpg",
                    "library_header.png",
                    "header.jpg",
                    "header.png",
                ]
            }
        } else if hide_title {
            &[
                "library_header.jpg",
                "library_header.png",
                "header.jpg",
                "header.png",
                "library_hero.jpg",
                "library_hero.png",
                "library_capsule.jpg",
                "library_capsule.png",
            ]
        } else {
            &[
                "library_hero.jpg",
                "library_hero.png",
                "library_header.jpg",
                "library_header.png",
                "header.jpg",
                "header.png",
                "library_capsule.jpg",
                "library_capsule.png",
            ]
        };

        if let Some(p) = find_local_steam_art(aid, prefs) {
            return Some(ResolvedGameArt {
                mtime_secs: file_mtime_secs(&p),
                path: p,
                hide_title_overlay: hide_title,
            });
        }
    }

    // 4. Non-Steam game fallback: render ultra-wide custom banner cleanly in upper band
    ultrawide_fallback.map(|p| ResolvedGameArt {
        mtime_secs: file_mtime_secs(&p),
        path: p,
        hide_title_overlay: hide_title,
    })
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(0.0001)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Signed distance to a rounded rectangle centered in `[0..w, 0..h]` with corner radius `r`.
/// Negative inside, positive outside.
fn rounded_rect_sdf(x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let hw = w * 0.5;
    let hh = h * 0.5;
    let px = (x - hw).abs() - (hw - r);
    let py = (y - hh).abs() - (hh - r);
    let ox = px.max(0.0);
    let oy = py.max(0.0);
    (ox * ox + oy * oy).sqrt() + px.max(py).min(0.0) - r
}

/// Builds (or fetches from cache) a pre-baked premultiplied RGBA backdrop `Pixmap`
/// of size `w x h` with rounded corners (`radius`) and readability scrims baked in.
pub fn get_cached_backdrop(
    art: &ResolvedGameArt,
    w: u32,
    h: u32,
    radius: f32,
    mode: BackdropMode,
    muted: bool,
) -> Option<Arc<Pixmap>> {
    let key = CacheKey {
        path: art.path.clone(),
        mtime_secs: art.mtime_secs,
        w,
        h,
        radius_x10: (radius * 10.0).round() as u32,
        mode,
        muted,
    };
    if let Ok(guard) = backdrop_cache().lock() {
        if let Some(hit) = guard.get(&key) {
            return Some(hit.clone());
        }
    }

    let built = Arc::new(build_backdrop(&art.path, w, h, radius, mode, muted)?);
    if let Ok(mut guard) = backdrop_cache().lock() {
        if guard.len() > 64 {
            guard.clear();
        }
        guard.insert(key, built.clone());
    }
    Some(built)
}

fn build_backdrop(
    path: &Path,
    w: u32,
    h: u32,
    radius: f32,
    mode: BackdropMode,
    muted: bool,
) -> Option<Pixmap> {
    let img = image::open(path).ok()?.to_rgba8();
    let (sw, sh) = img.dimensions();
    if sw == 0 || sh == 0 || w == 0 || h == 0 {
        return None;
    }

    let src_ratio = sw as f32 / sh as f32;
    let dst_ratio = w as f32 / h as f32;

    // Prepare raw RGB canvas of size (w, h)
    let mut rgb_buf: Vec<[u8; 3]> = vec![[22, 22, 28]; (w * h) as usize];

    if src_ratio > 4.0 {
        // Ultra-wide ribbon fallback (e.g. non-Steam custom desktop banner):
        // Fit cleanly across the upper 60% without distortion, fading softly into card base.
        let band_h = ((h as f32 * 0.60).round() as u32).max(1);
        let scaled_h = ((w as f32 / src_ratio).round() as u32).clamp(1, band_h);
        let resized = image::imageops::resize(&img, w, scaled_h, FilterType::Lanczos3);
        let y_off = ((band_h - scaled_h) / 2).min(h.saturating_sub(scaled_h));
        for y in 0..scaled_h {
            let dy = y_off + y;
            if dy >= h {
                continue;
            }
            for x in 0..w {
                let p = resized.get_pixel(x, y);
                let a = p[3] as f32 / 255.0;
                let base = rgb_buf[(dy * w + x) as usize];
                rgb_buf[(dy * w + x) as usize] = [
                    (p[0] as f32 * a + base[0] as f32 * (1.0 - a)).round() as u8,
                    (p[1] as f32 * a + base[1] as f32 * (1.0 - a)).round() as u8,
                    (p[2] as f32 * a + base[2] as f32 * (1.0 - a)).round() as u8,
                ];
            }
        }
    } else {
        // Cover-crop with upper-biased vertical focus (0.28) so game logos & faces sit
        // cleanly above the bottom VU fader shelf.
        let (cx, cy, cw, ch) = if src_ratio > dst_ratio {
            let crop_w = ((sh as f32 * dst_ratio).round() as u32).clamp(1, sw);
            let left = (sw - crop_w) / 2;
            (left, 0, crop_w, sh)
        } else {
            let crop_h = ((sw as f32 / dst_ratio).round() as u32).clamp(1, sh);
            let top = (((sh - crop_h) as f32 * 0.28).round() as u32).min(sh - crop_h);
            (0, top, sw, crop_h)
        };
        let cropped = image::imageops::crop_imm(&img, cx, cy, cw, ch).to_image();
        let resized = image::imageops::resize(&cropped, w, h, FilterType::Lanczos3);
        for y in 0..h {
            for x in 0..w {
                let p = resized.get_pixel(x, y);
                let a = p[3] as f32 / 255.0;
                rgb_buf[(y * w + x) as usize] = [
                    (p[0] as f32 * a + 18.0 * (1.0 - a)).round() as u8,
                    (p[1] as f32 * a + 18.0 * (1.0 - a)).round() as u8,
                    (p[2] as f32 * a + 24.0 * (1.0 - a)).round() as u8,
                ];
            }
        }
    }

    let mut pm = Pixmap::new(w, h)?;
    let data = pm.data_mut();
    let wf = w as f32;
    let hf = h as f32;

    for y in 0..h {
        let ny = (y as f32 + 0.5) / hf;
        for x in 0..w {
            let nx = (x as f32 + 0.5) / wf;
            let cov = if radius > 0.5 {
                let d = rounded_rect_sdf(x as f32 + 0.5, y as f32 + 0.5, wf, hf, radius);
                (0.5 - d).clamp(0.0, 1.0)
            } else {
                1.0
            };
            if cov <= 0.002 {
                continue;
            }

            let [mut r, mut g, mut b] = rgb_buf[(y * w + x) as usize];

            // Compute dark readability scrim alpha [0.0..1.0]
            let scrim = match mode {
                BackdropMode::WaveClean => {
                    // Preserve upper poster vibrancy; smooth dark shelf behind bottom VU bar + knob
                    let bottom = smoothstep(0.46, 0.86, ny) * 0.86;
                    let top_edge = (1.0 - smoothstep(0.0, 0.14, ny)) * 0.14;
                    bottom.max(top_edge)
                }
                BackdropMode::WaveWithTitle => {
                    // Readable top-left title vignette + bottom VU bar shelf
                    let top_left = (1.0 - smoothstep(0.0, 0.54, ny))
                        * (1.0 - smoothstep(0.45, 0.98, nx))
                        * 0.62;
                    let bottom = smoothstep(0.46, 0.86, ny) * 0.88;
                    (0.20 + top_left).max(bottom).min(0.90)
                }
                BackdropMode::DxClean => {
                    // Radial dark pocket around lower rotary dial + right dB readout
                    let dx = (nx - 0.42) / 0.44;
                    let dy = (ny - 0.88) / 0.52;
                    let rad = (1.0 - (dx * dx + dy * dy).sqrt().clamp(0.0, 1.0)) * 0.78;
                    let right_bot = smoothstep(0.55, 0.90, ny) * 0.76;
                    rad.max(right_bot).max(0.14).min(0.88)
                }
                BackdropMode::DxWithTitle => {
                    let top_left = (1.0 - smoothstep(0.0, 0.48, ny)) * 0.56;
                    let dx = (nx - 0.42) / 0.46;
                    let dy = (ny - 0.88) / 0.54;
                    let rad = (1.0 - (dx * dx + dy * dy).sqrt().clamp(0.0, 1.0)) * 0.80;
                    let right_bot = smoothstep(0.55, 0.90, ny) * 0.80;
                    (0.22 + top_left).max(rad).max(right_bot).min(0.90)
                }
                BackdropMode::KeyClean => {
                    // Full-key poster art with crisp bottom status shelf
                    smoothstep(0.56, 0.88, ny) * 0.86
                }
                BackdropMode::KeyWithTitle => {
                    // Poster art fading into dark lower half for title + volume
                    (0.14 + smoothstep(0.44, 0.82, ny) * 0.80).min(0.92)
                }
                BackdropMode::SliderVertical => {
                    // Tall 1x2 vertical slider scrim: keep cover artwork vibrant along flanks while
                    // darkening a soft vertical center pocket behind the pill fader + label bands.
                    let dx_center = (nx - 0.5).abs();
                    let center_pocket = (1.0 - smoothstep(0.12, 0.44, dx_center)) * 0.62;
                    let top_band = (1.0 - smoothstep(0.0, 0.14, ny)) * 0.54;
                    let bot_band = smoothstep(0.86, 1.0, ny) * 0.58;
                    (0.26 + center_pocket).max(top_band).max(bot_band).min(0.84)
                }
            };

            let inv_s = 1.0 - scrim;
            r = (r as f32 * inv_s + 14.0 * scrim).round() as u8;
            g = (g as f32 * inv_s + 14.0 * scrim).round() as u8;
            b = (b as f32 * inv_s + 20.0 * scrim).round() as u8;

            if muted {
                // Desaturate slightly and apply crimson mute wash so muted state stays unmistakable
                let lum = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
                let dr = r as f32 * 0.45 + lum * 0.55;
                let dg = g as f32 * 0.45 + lum * 0.55;
                let db = b as f32 * 0.45 + lum * 0.55;
                let ma = 0.62f32;
                r = (dr * (1.0 - ma) + 84.0 * ma).round() as u8;
                g = (dg * (1.0 - ma) + 18.0 * ma).round() as u8;
                b = (db * (1.0 - ma) + 24.0 * ma).round() as u8;
            }

            // Premultiply by anti-aliased rounded-corner coverage
            let alpha_u8 = (cov * 255.0).round().clamp(0.0, 255.0) as u8;
            let idx = ((y * w + x) * 4) as usize;
            data[idx] = (r as f32 * cov).round().clamp(0.0, alpha_u8 as f32) as u8;
            data[idx + 1] = (g as f32 * cov).round().clamp(0.0, alpha_u8 as f32) as u8;
            data[idx + 2] = (b as f32 * cov).round().clamp(0.0, alpha_u8 as f32) as u8;
            data[idx + 3] = alpha_u8;
        }
    }

    Some(pm)
}

/// Alpha-composites a premultiplied `src` pixmap onto `dst` at `(x0, y0)`.
pub fn blit_premultiplied(dst: &mut Pixmap, src: &Pixmap, x0: i32, y0: i32) {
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
        let srow = (sy * sw) as usize;
        let drow = (dy * dw) as usize;
        for sx in 0..sw {
            let dx = x0 + sx;
            if dx < 0 || dx >= dw {
                continue;
            }
            let si = (srow + sx as usize) * 4;
            let sa = sdata[si + 3];
            if sa == 0 {
                continue;
            }
            let di = (drow + dx as usize) * 4;
            if sa == 255 {
                ddata[di..di + 4].copy_from_slice(&sdata[si..si + 4]);
            } else {
                let a = sa as f32 / 255.0;
                let inv = 1.0 - a;
                let new_a = (sa as f32 + ddata[di + 3] as f32 * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                ddata[di] = (sdata[si] as f32 + ddata[di] as f32 * inv)
                    .round()
                    .clamp(0.0, new_a as f32) as u8;
                ddata[di + 1] = (sdata[si + 1] as f32 + ddata[di + 1] as f32 * inv)
                    .round()
                    .clamp(0.0, new_a as f32) as u8;
                ddata[di + 2] = (sdata[si + 2] as f32 + ddata[di + 2] as f32 * inv)
                    .round()
                    .clamp(0.0, new_a as f32) as u8;
                ddata[di + 3] = new_a;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banner_enabled_mirrors_wavecontroller_precedence() {
        let mut ch = WcChannel {
            id: "halo".into(),
            name: "Halo".into(),
            ch_type: "app".into(),
            category: "game".into(),
            steam_app_id: "2806050".into(),
            ..Default::default()
        };
        assert!(!ch.is_banner_enabled(false));
        assert!(ch.is_banner_enabled(true));

        // Explicit per-channel override beats global toggle
        ch.banner_enabled = Some(false);
        assert!(!ch.is_banner_enabled(true));
        ch.banner_enabled = Some(true);
        assert!(ch.is_banner_enabled(false));

        // Non-game or virtual channels never show game banners
        let non_game = WcChannel {
            id: "spotify".into(),
            name: "Spotify".into(),
            ch_type: "app".into(),
            ..Default::default()
        };
        assert!(!non_game.is_banner_enabled(true));
    }

    #[test]
    fn backdrop_builds_and_caches_with_rounded_alpha_corners() {
        let tmp = std::env::temp_dir().join("wc_test_game_art.png");
        let img = image::RgbaImage::from_fn(460, 215, |x, y| {
            image::Rgba([(x % 255) as u8, (y % 255) as u8, 180, 255])
        });
        img.save(&tmp).expect("save temp art");
        let art = ResolvedGameArt {
            path: tmp.clone(),
            mtime_secs: file_mtime_secs(&tmp),
            hide_title_overlay: true,
        };
        let pm = get_cached_backdrop(&art, 396, 196, 20.0, BackdropMode::WaveClean, false)
            .expect("backdrop built");
        assert_eq!((pm.width(), pm.height()), (396, 196));
        assert_eq!(pm.data()[3], 0, "Top-left corner clipped outside rounded rect");
        assert_eq!(
            pm.data()[((98 * 396 + 198) * 4) + 3],
            255,
            "Center pixel fully opaque"
        );
        let _ = std::fs::remove_file(&tmp);
    }
}
