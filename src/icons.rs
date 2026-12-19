use crate::draw::blit_rgba_centered;
use image::imageops::FilterType;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use tiny_skia::Pixmap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SymIcon {
    WaveLogo,
    WaveXlr,
    WaveXlrMk2,
    XlrDockMk2,
    Wave3,
    WaveFx,
    WaveEffect,
    Mic,
    MicMuted,
    VolumeHigh,
    VolumeMuted,
    Headphones,
    Speakers,
    AudioCard,
    Display,
    Gaming,
    CameraWeb,
    Multimedia,
    Sliders,
    Link,
    Unlink,
    CompactDual,
    Gear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BadgeKind {
    Channel,
    Output,
    Source,
}

fn svg_source(icon: SymIcon) -> &'static str {
    match icon {
        SymIcon::WaveLogo => include_str!("../assets/wavecontroller-symbolic.svg"),
        SymIcon::WaveXlr => include_str!("../assets/elgato-wave-xlr-symbolic.svg"),
        SymIcon::WaveXlrMk2 => include_str!("../assets/elgato-wave-xlr-mk2-symbolic.svg"),
        SymIcon::XlrDockMk2 => include_str!("../assets/elgato-xlr-dock-mk2-symbolic.svg"),
        SymIcon::Wave3 => include_str!("../assets/elgato-wave-3-symbolic.svg"),
        SymIcon::WaveFx => include_str!("../assets/wave-fx-symbolic.svg"),
        SymIcon::WaveEffect => include_str!("../assets/wave-effect-symbolic.svg"),
        SymIcon::Mic => include_str!("../assets/icons/audio-input-microphone-symbolic.svg"),
        SymIcon::MicMuted => {
            include_str!("../assets/icons/microphone-sensitivity-muted-symbolic.svg")
        }
        SymIcon::VolumeHigh => include_str!("../assets/icons/audio-volume-high-symbolic.svg"),
        SymIcon::VolumeMuted => include_str!("../assets/icons/audio-volume-muted-symbolic.svg"),
        SymIcon::Headphones => include_str!("../assets/icons/audio-headphones-symbolic.svg"),
        SymIcon::Speakers => include_str!("../assets/icons/audio-speakers-symbolic.svg"),
        SymIcon::AudioCard => include_str!("../assets/icons/audio-card-symbolic.svg"),
        SymIcon::Display => include_str!("../assets/icons/video-display-symbolic.svg"),
        SymIcon::Gaming => include_str!("../assets/icons/input-gaming-symbolic.svg"),
        SymIcon::CameraWeb => include_str!("../assets/icons/camera-web-symbolic.svg"),
        SymIcon::Multimedia => include_str!("../assets/icons/applications-multimedia-symbolic.svg"),
        SymIcon::Sliders => include_str!("../assets/icons/preferences-other-symbolic.svg"),
        SymIcon::Link => include_str!("../assets/icons/insert-link-symbolic.svg"),
        SymIcon::Unlink => include_str!("../assets/icons/mail-attachment-symbolic.svg"),
        SymIcon::CompactDual => include_str!("../assets/icons/view-dual-symbolic.svg"),
        SymIcon::Gear => include_str!("../assets/icons/emblem-system-symbolic.svg"),
    }
}

fn alpha_cache() -> &'static Mutex<HashMap<(SymIcon, u32), Arc<Vec<u8>>>> {
    static CACHE: OnceLock<Mutex<HashMap<(SymIcon, u32), Arc<Vec<u8>>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn rasterize_svg_alpha(svg: &str, size_px: u32) -> Option<Vec<u8>> {
    let px = size_px.clamp(8, 256);
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_str(svg, &opt).ok()?;
    let sz = tree.size();
    let sx = px as f32 / sz.width().max(1.0);
    let sy = px as f32 / sz.height().max(1.0);
    let scale = sx.min(sy);
    let ox = (px as f32 - sz.width() * scale) * 0.5;
    let oy = (px as f32 - sz.height() * scale) * 0.5;

    let mut tmp = resvg::tiny_skia::Pixmap::new(px, px)?;
    let tf = resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(ox, oy);
    resvg::render(&tree, tf, &mut tmp.as_mut());
    Some(tmp.data().chunks_exact(4).map(|c| c[3]).collect())
}

pub fn rasterize_sym_mask(icon: SymIcon, size_px: u32) -> Option<Arc<Vec<u8>>> {
    let px = size_px.clamp(8, 256);
    if let Ok(guard) = alpha_cache().lock() {
        if let Some(cached) = guard.get(&(icon, px)) {
            return Some(cached.clone());
        }
    }
    let mask = rasterize_svg_alpha(svg_source(icon), px)?;
    let arc = Arc::new(mask);
    if let Ok(mut guard) = alpha_cache().lock() {
        guard.insert((icon, px), arc.clone());
    }
    Some(arc)
}

fn composite_mask(pm: &mut Pixmap, mask: &[u8], s: i32, cx: f32, cy: f32, rgba: [u8; 4]) {
    if rgba[3] == 0 {
        return;
    }
    let pw = pm.width() as i32;
    let ph = pm.height() as i32;
    let x0 = (cx - s as f32 * 0.5).round() as i32;
    let y0 = (cy - s as f32 * 0.5).round() as i32;

    let sr = rgba[0] as f32;
    let sg = rgba[1] as f32;
    let sb = rgba[2] as f32;
    let sa_mul = rgba[3] as f32 / 255.0;
    let dst = pm.data_mut();

    for my in 0..s {
        let dy = y0 + my;
        if dy < 0 || dy >= ph {
            continue;
        }
        let m_row = (my * s) as usize;
        let d_row = (dy * pw) as usize;
        for mx in 0..s {
            let ma = mask[m_row + mx as usize];
            if ma == 0 {
                continue;
            }
            let dx = x0 + mx;
            if dx < 0 || dx >= pw {
                continue;
            }
            let alpha = (ma as f32 / 255.0) * sa_mul;
            let inv = 1.0 - alpha;
            let idx = (d_row + dx as usize) * 4;
            let new_a = (255.0 * alpha + dst[idx + 3] as f32 * inv)
                .round()
                .clamp(0.0, 255.0) as u8;
            dst[idx] = (sr * alpha + dst[idx] as f32 * inv)
                .round()
                .clamp(0.0, new_a as f32) as u8;
            dst[idx + 1] = (sg * alpha + dst[idx + 1] as f32 * inv)
                .round()
                .clamp(0.0, new_a as f32) as u8;
            dst[idx + 2] = (sb * alpha + dst[idx + 2] as f32 * inv)
                .round()
                .clamp(0.0, new_a as f32) as u8;
            dst[idx + 3] = new_a;
        }
    }
}

pub fn draw_symbolic_icon(
    pm: &mut Pixmap,
    icon: SymIcon,
    cx: f32,
    cy: f32,
    size_px: u32,
    rgba: [u8; 4],
) {
    draw_symbolic_icon_shadowed(pm, icon, cx, cy, size_px, rgba, true);
}

pub fn draw_symbolic_icon_shadowed(
    pm: &mut Pixmap,
    icon: SymIcon,
    cx: f32,
    cy: f32,
    size_px: u32,
    rgba: [u8; 4],
    shadow: bool,
) {
    if rgba[3] == 0 {
        return;
    }
    let Some(mask) = rasterize_sym_mask(icon, size_px) else {
        return;
    };
    let s = size_px.clamp(8, 256) as i32;
    if shadow {
        let shadow_a = ((rgba[3] as f32) * 0.44).round().clamp(0.0, 255.0) as u8;
        if shadow_a > 6 {
            composite_mask(pm, &mask, s, cx + 0.8, cy + 1.4, [0, 0, 0, shadow_a]);
        }
    }
    composite_mask(pm, &mask, s, cx, cy, rgba);
}

// --- Embedded WaveController Channel / Source / Output Type Badges ---

fn badge_bytes(kind: BadgeKind) -> &'static [u8] {
    match kind {
        BadgeKind::Channel => include_bytes!("../assets/badges/badge-channel.png"),
        BadgeKind::Output => include_bytes!("../assets/badges/badge-output.png"),
        BadgeKind::Source => include_bytes!("../assets/badges/badge-source.png"),
    }
}

type CachedImage = Arc<(u32, u32, Vec<u8>)>;

fn badge_cache() -> &'static Mutex<HashMap<(BadgeKind, u32), CachedImage>> {
    static CACHE: OnceLock<Mutex<HashMap<(BadgeKind, u32), CachedImage>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn draw_badge(pm: &mut Pixmap, kind: BadgeKind, cx: f32, cy: f32, size_px: u32) {
    let px = size_px.clamp(12, 128);
    let cached = {
        let guard = badge_cache().lock().unwrap();
        guard.get(&(kind, px)).cloned()
    };
    let img_arc = if let Some(c) = cached {
        c
    } else {
        let Ok(dec) = image::load_from_memory(badge_bytes(kind)) else {
            return;
        };
        let resized = dec.resize_exact(px, px, FilterType::Lanczos3).to_rgba8();
        let arc = Arc::new((resized.width(), resized.height(), resized.into_raw()));
        badge_cache().lock().unwrap().insert((kind, px), arc.clone());
        arc
    };
    blit_rgba_centered(pm, &img_arc.2, img_arc.0, img_arc.1, cx, cy);
}

// --- Pure-Rust XDG Icon & Path Resolver (Zero GTK Dependency) ---

pub fn map_named_symbolic(ident: &str) -> Option<SymIcon> {
    let low = ident.trim().to_ascii_lowercase();
    match low.as_str() {
        "elgato-wave-xlr-symbolic" | "elgato-wave-xlr" | "wave-xlr" => Some(SymIcon::WaveXlr),
        "elgato-wave-xlr-mk2-symbolic" | "elgato-wave-xlr-mk2" | "wave-xlr-mk2" => {
            Some(SymIcon::WaveXlrMk2)
        }
        "elgato-xlr-dock-mk2-symbolic" | "elgato-xlr-dock-symbolic" | "xlr-dock-mk2" => {
            Some(SymIcon::XlrDockMk2)
        }
        "elgato-wave-3-symbolic" | "elgato-wave-mic-symbolic" | "elgato-wave-3" => {
            Some(SymIcon::Wave3)
        }
        "wavecontroller-tray-symbolic" | "wavecontroller-symbolic" => Some(SymIcon::WaveLogo),
        "audio-input-microphone-symbolic" | "audio-input-microphone" | "microphone" => {
            Some(SymIcon::Mic)
        }
        "microphone-sensitivity-muted-symbolic" | "audio-input-microphone-muted-symbolic" => {
            Some(SymIcon::MicMuted)
        }
        "audio-headphones-symbolic" | "audio-headphones" | "audio-headset-symbolic"
        | "audio-headset" | "personal-symbolic" => Some(SymIcon::Headphones),
        "audio-speakers-symbolic" | "audio-speakers" => Some(SymIcon::Speakers),
        "audio-volume-high-symbolic" | "audio-volume-high" | "audio-x-generic-symbolic" => {
            Some(SymIcon::VolumeHigh)
        }
        "audio-volume-muted-symbolic" | "audio-volume-muted" => Some(SymIcon::VolumeMuted),
        "video-display-symbolic" | "video-display" | "computer-symbolic" | "computer" => {
            Some(SymIcon::Display)
        }
        "audio-card-symbolic" | "audio-card" => Some(SymIcon::AudioCard),
        "input-gaming-symbolic" | "input-gaming" => Some(SymIcon::Gaming),
        "camera-web-symbolic" | "camera-web" => Some(SymIcon::CameraWeb),
        "applications-multimedia-symbolic" | "applications-multimedia" => Some(SymIcon::Multimedia),
        "preferences-other-symbolic" | "preferences-system-symbolic" => Some(SymIcon::Sliders),
        "emblem-system-symbolic" => Some(SymIcon::Gear),
        "wave-fx-symbolic" => Some(SymIcon::WaveFx),
        "wave-effect-symbolic" => Some(SymIcon::WaveEffect),
        "insert-link-symbolic" => Some(SymIcon::Link),
        "mail-attachment-symbolic" => Some(SymIcon::Unlink),
        "view-dual-symbolic" => Some(SymIcon::CompactDual),
        _ => None,
    }
}

fn xdg_icon_cache() -> &'static Mutex<HashMap<(String, u32, bool), Option<CachedImage>>> {
    static CACHE: OnceLock<Mutex<HashMap<(String, u32, bool), Option<CachedImage>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn find_xdg_icon_file(name: &str) -> Option<PathBuf> {
    let direct = Path::new(name);
    if direct.is_file() {
        return Some(direct.to_path_buf());
    }

    let clean = name.trim();
    if clean.is_empty() {
        return None;
    }

    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        let h = PathBuf::from(home);
        roots.push(h.join(".local/share/icons"));
        roots.push(h.join(".local/share/flatpak/exports/share/icons"));
        roots.push(h.join(".icons"));
    }
    roots.push(PathBuf::from("/var/lib/flatpak/exports/share/icons"));
    roots.push(PathBuf::from("/usr/share/icons"));
    roots.push(PathBuf::from("/usr/local/share/icons"));

    let themes = ["hicolor", "Papirus", "Papirus-Dark", "Adwaita", "breeze", "Yaru"];
    let subdirs = [
        "scalable/apps",
        "128x128/apps",
        "256x256/apps",
        "64x64/apps",
        "48x48/apps",
        "scalable/devices",
        "symbolic/apps",
        "symbolic/devices",
        "symbolic/status",
    ];
    let aliases: Vec<&str> = match clean.to_ascii_lowercase().as_str() {
        "spotify" => vec!["spotify-client", "spotify", "com.spotify.Client"],
        "discord" => vec!["discord", "com.discordapp.Discord", "vesktop"],
        "firefox" => vec!["firefox", "org.mozilla.firefox"],
        "chrome" | "chromium" => vec!["google-chrome", "chromium", "chromium-browser"],
        "steam" => vec!["steam", "com.valvesoftware.Steam"],
        "vlc" => vec!["vlc", "org.videolan.VLC"],
        "obs" => vec!["com.obsproject.Studio", "obs"],
        _ => vec![clean],
    };

    for root in &roots {
        if !root.is_dir() {
            continue;
        }
        for theme in &themes {
            let tdir = root.join(theme);
            if !tdir.is_dir() {
                continue;
            }
            for sub in &subdirs {
                let sdir = tdir.join(sub);
                if !sdir.is_dir() {
                    continue;
                }
                for alias in &aliases {
                    for ext in ["svg", "png"] {
                        let p = sdir.join(format!("{alias}.{ext}"));
                        if p.is_file() {
                            return Some(p);
                        }
                    }
                }
            }
        }
    }

    // Flatpixmaps fallback
    for dir in ["/usr/share/pixmaps", "/usr/local/share/pixmaps"] {
        let d = Path::new(dir);
        if !d.is_dir() {
            continue;
        }
        for alias in &aliases {
            for ext in ["svg", "png"] {
                let p = d.join(format!("{alias}.{ext}"));
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }

    None
}

fn load_icon_rgba_from_file(path: &Path, target_px: u32, recolor_mono_white: bool) -> Option<CachedImage> {
    let px = target_px.clamp(12, 128);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let (w, h, mut raw) = if ext == "svg" {
        let data = std::fs::read(path).ok()?;
        let opt = resvg::usvg::Options::default();
        let tree = resvg::usvg::Tree::from_data(&data, &opt).ok()?;
        let sz = tree.size();
        let scale = (px as f32 / sz.width().max(1.0)).min(px as f32 / sz.height().max(1.0));
        let dw = (sz.width() * scale).round().max(1.0) as u32;
        let dh = (sz.height() * scale).round().max(1.0) as u32;
        let mut tmp = resvg::tiny_skia::Pixmap::new(dw, dh)?;
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(scale, scale),
            &mut tmp.as_mut(),
        );
        // Unpremultiply to straight RGBA
        let mut out = Vec::with_capacity((dw * dh * 4) as usize);
        for p in tmp.data().chunks_exact(4) {
            let a = p[3];
            if a == 0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
            } else if a == 255 {
                out.extend_from_slice(p);
            } else {
                let a32 = a as u32;
                let half = a32 / 2;
                out.push((((p[0] as u32) * 255 + half) / a32).min(255) as u8);
                out.push((((p[1] as u32) * 255 + half) / a32).min(255) as u8);
                out.push((((p[2] as u32) * 255 + half) / a32).min(255) as u8);
                out.push(a);
            }
        }
        (dw, dh, out)
    } else {
        let img = image::open(path).ok()?;
        let resized = img.resize(px, px, FilterType::Lanczos3).to_rgba8();
        (resized.width(), resized.height(), resized.into_raw())
    };

    // High-contrast monochrome auto-recolor (matching WaveControllerBaseAction.py)
    if recolor_mono_white {
        let mut max_diff = 0u8;
        for p in raw.chunks_exact(4) {
            if p[3] > 24 {
                max_diff = max_diff.max(p[0].abs_diff(p[1])).max(p[1].abs_diff(p[2]));
                if max_diff >= 24 {
                    break;
                }
            }
        }
        if max_diff < 24 {
            for p in raw.chunks_exact_mut(4) {
                if p[3] > 0 {
                    p[0] = 255;
                    p[1] = 255;
                    p[2] = 255;
                }
            }
        }
    }

    Some(Arc::new((w, h, raw)))
}

/// Draws a channel/mix/app icon identifier centered at `(cx, cy)`.
/// Returns `true` if an icon was resolved and drawn.
pub fn draw_resolved_icon(
    pm: &mut Pixmap,
    ident: &str,
    cx: f32,
    cy: f32,
    size_px: u32,
    symbolic_tint: [u8; 4],
    recolor_mono_white: bool,
) -> bool {
    if ident.trim().is_empty() {
        return false;
    }
    if let Some(sym) = map_named_symbolic(ident) {
        draw_symbolic_icon(pm, sym, cx, cy, size_px, symbolic_tint);
        return true;
    }

    let key = (ident.to_string(), size_px, recolor_mono_white);
    let cached = {
        let guard = xdg_icon_cache().lock().unwrap();
        guard.get(&key).cloned()
    };
    let resolved = if let Some(entry) = cached {
        entry
    } else {
        let loaded = find_xdg_icon_file(ident)
            .and_then(|p| load_icon_rgba_from_file(&p, size_px, recolor_mono_white));
        let mut guard = xdg_icon_cache().lock().unwrap();
        if guard.len() > 256 {
            guard.clear();
        }
        guard.insert(key, loaded.clone());
        loaded
    };

    if let Some(img) = resolved {
        blit_rgba_centered(pm, &img.2, img.0, img.1, cx, cy);
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_embedded_symbolic_svgs_rasterize_cleanly() {
        let all = [
            SymIcon::WaveLogo,
            SymIcon::WaveXlr,
            SymIcon::WaveXlrMk2,
            SymIcon::XlrDockMk2,
            SymIcon::Wave3,
            SymIcon::WaveFx,
            SymIcon::WaveEffect,
            SymIcon::Mic,
            SymIcon::MicMuted,
            SymIcon::VolumeHigh,
            SymIcon::VolumeMuted,
            SymIcon::Headphones,
            SymIcon::Speakers,
            SymIcon::AudioCard,
            SymIcon::Display,
            SymIcon::Gaming,
            SymIcon::CameraWeb,
            SymIcon::Multimedia,
            SymIcon::Sliders,
            SymIcon::Link,
            SymIcon::Unlink,
            SymIcon::CompactDual,
            SymIcon::Gear,
        ];
        for icon in all {
            let mask = rasterize_sym_mask(icon, 64).expect("icon should rasterize");
            assert_eq!(mask.len(), 64 * 64);
            assert!(
                mask.iter().any(|&a| a > 100),
                "icon {:?} rendered completely transparent",
                icon
            );
        }
    }

    #[test]
    fn all_embedded_badges_decode_and_draw() {
        let mut pm = Pixmap::new(64, 64).unwrap();
        for kind in [BadgeKind::Channel, BadgeKind::Output, BadgeKind::Source] {
            draw_badge(&mut pm, kind, 32.0, 32.0, 30);
        }
        assert!(pm.data().chunks_exact(4).any(|p| p[3] > 200));
    }
}
