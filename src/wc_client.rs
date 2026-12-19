use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant, SystemTime};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::{mpsc, Notify};

#[derive(Debug, Clone, Default)]
pub struct StereoPeak {
    pub left: f32,
    pub right: f32,
}

#[cfg(test)]
impl StereoPeak {
    pub fn max(&self) -> f32 {
        self.left.max(self.right)
    }
}

#[derive(Debug, Clone, Default)]
pub struct WcChannel {
    pub id: String,
    pub name: String,
    pub ch_type: String,
    pub icon: String,
    pub fx_enabled: bool,
    pub linked: bool,
    pub is_default: bool,
    pub category: String,
    pub steam_app_id: String,
    pub custom_banner_path: String,
    pub use_sgdb: Option<bool>,
    pub banner_enabled: Option<bool>,
    pub hide_title_overlay: bool,
}

impl WcChannel {
    pub fn display_name(&self) -> String {
        let n = if self.name.is_empty() {
            capitalize(&self.id)
        } else {
            self.name.clone()
        };
        n.strip_prefix("Elgato ").unwrap_or(&n).to_string()
    }

    pub fn is_source(&self) -> bool {
        let t = self.ch_type.to_ascii_lowercase();
        let id = self.id.to_ascii_lowercase();
        t == "source"
            || t == "hardware"
            || id == "mic"
            || id == "microphone"
            || id.contains("wave_xlr")
            || id.contains("wave_3")
            || id.contains("wave_1")
            || id.contains("wave_neo")
            || id.contains("capture")
    }

    pub fn is_wave_hardware(&self) -> bool {
        let id = self.id.to_ascii_lowercase();
        let name = self.name.to_ascii_lowercase();
        let icon = self.icon.to_ascii_lowercase();
        id == "mic"
            || id == "microphone"
            || id.contains("wave_xlr")
            || id.contains("elgato_wave")
            || id.contains("xlr")
            || id.contains("wave")
            || icon == "elgato-wave-xlr-symbolic"
            || icon == "elgato-wave-xlr-mk2-symbolic"
            || icon == "elgato-xlr-dock-mk2-symbolic"
            || icon == "elgato-wave-3-symbolic"
            || icon == "elgato-wave-mic-symbolic"
            || (self.is_source() && (name.contains("wave") || name.contains("elgato")))
    }

    pub fn is_game_channel(&self) -> bool {
        if self.is_source() {
            return false;
        }
        let t = self.ch_type.to_ascii_lowercase();
        if t == "virtual" || t == "group" {
            return false;
        }
        self.category.eq_ignore_ascii_case("game")
            || !self.steam_app_id.trim().is_empty()
            || self.icon.starts_with("steam_icon_")
            || !self.custom_banner_path.trim().is_empty()
    }

    pub fn effective_steam_app_id(&self) -> Option<String> {
        let aid = self.steam_app_id.trim();
        if !aid.is_empty() && aid.chars().all(|c| c.is_ascii_digit()) {
            return Some(aid.to_string());
        }
        if let Some(rest) = self.icon.strip_prefix("steam_icon_") {
            let trimmed = rest.trim();
            if !trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_digit()) {
                return Some(trimmed.to_string());
            }
        }
        None
    }

    /// Mirrors WaveController's `ChannelCard._is_banner_enabled()` 1:1.
    pub fn is_banner_enabled(&self, global_enable_game_banners: bool) -> bool {
        if !self.is_game_channel() {
            return false;
        }
        if let Some(explicit) = self.banner_enabled {
            return explicit;
        }
        if !self.custom_banner_path.trim().is_empty() {
            return true;
        }
        global_enable_game_banners
    }
}

#[derive(Debug, Clone, Default)]
pub struct WcMix {
    pub id: String,
    pub name: String,
    pub mix_type: String,
    pub icon: String,
    pub color: String,
    pub target_device: String,
    pub is_default: bool,
}

impl WcMix {
    pub fn display_name(&self) -> String {
        if self.name.is_empty() || self.name.eq_ignore_ascii_case(&self.id) {
            title_from_id(&self.id)
        } else if self.name.contains('_') {
            title_from_id(&self.name)
        } else {
            self.name.clone()
        }
    }

    pub fn is_source_mix(&self) -> bool {
        let t = self.mix_type.to_ascii_lowercase();
        if t == "source" || t == "input" || t == "virtual_source" || t == "mic" {
            return true;
        }
        if t == "sink" || t == "output" {
            return false;
        }
        let id = self.id.to_ascii_lowercase();
        id.contains("source")
            || id.contains("chat")
            || id.contains("record")
            || id.contains("mic")
            || id.contains("input")
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SubmixState {
    pub volume: i32,
    pub muted: bool,
    pub enabled: bool,
    pub linked: bool,
}

impl Default for SubmixState {
    fn default() -> Self {
        Self {
            volume: 80,
            muted: false,
            enabled: true,
            linked: false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct VolumeState {
    pub volume: i32,
    pub muted: bool,
}

impl Default for VolumeState {
    fn default() -> Self {
        Self {
            volume: 80,
            muted: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct WcOutputDevice {
    pub name: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Default)]
pub struct WcHardwareStatus {
    pub device_name: String,
    pub is_connected: bool,
    pub gain_db: i32,
    pub phantom_48v: bool,
    pub clipguard: bool,
    pub low_cut: String,
    pub low_impedance: bool,
    pub monitor_mix_pct: i32,
}

#[derive(Debug, Clone)]
pub struct WcEffectInfo {
    pub id: String,
    pub label: String,
    pub category: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Default)]
pub struct WcChannelFx {
    pub master_enabled: bool,
    pub effects: Vec<WcEffectInfo>,
}

#[derive(Debug, Clone, Default)]
pub struct WcState {
    pub connected: bool,
    pub last_error: String,
    pub channels: Vec<WcChannel>,
    pub mixes: Vec<WcMix>,
    pub channel_states: HashMap<String, HashMap<String, SubmixState>>,
    pub master_states: HashMap<String, VolumeState>,
    pub mix_states: HashMap<String, VolumeState>,
    pub peaks: HashMap<String, StereoPeak>,
    pub output_devices: Vec<WcOutputDevice>,
    pub assigned_apps: HashMap<String, Vec<String>>,
    pub hardware: WcHardwareStatus,
    pub channel_fx: HashMap<String, WcChannelFx>,
    pub default_output_channel_id: String,
    pub use_system_theme: bool,
    pub enable_game_banners: bool,
    pub view_mode: String,
}

impl WcState {
    pub fn find_channel(&self, ch_id: &str) -> Option<&WcChannel> {
        if self.channels.is_empty() {
            return None;
        }
        if ch_id.is_empty() {
            return self.channels.first();
        }
        let low = ch_id.trim().to_ascii_lowercase();
        self.channels
            .iter()
            .find(|c| c.id == ch_id || c.id.eq_ignore_ascii_case(&low) || c.name.eq_ignore_ascii_case(&low))
            .or_else(|| {
                self.channels.iter().find(|c| {
                    let cid = c.id.to_ascii_lowercase();
                    let cn = c.name.to_ascii_lowercase();
                    cid.contains(&low) || low.contains(&cid) || cn.contains(&low)
                })
            })
    }

    pub fn find_mix(&self, mix_id: &str) -> Option<&WcMix> {
        if self.mixes.is_empty() {
            return None;
        }
        if mix_id.is_empty() {
            return self.mixes.first();
        }
        let low = mix_id.trim().to_ascii_lowercase();
        self.mixes
            .iter()
            .find(|m| m.id == mix_id || m.id.eq_ignore_ascii_case(&low) || m.name.eq_ignore_ascii_case(&low))
            .or_else(|| {
                self.mixes.iter().find(|m| {
                    let mid = m.id.to_ascii_lowercase();
                    let mn = m.name.to_ascii_lowercase();
                    mid.contains(&low) || low.contains(&mid) || mn.contains(&low)
                })
            })
    }

    /// Strict zero-bleed canonical channel peak lookup (no fuzzy fallback).
    pub fn channel_peak(&self, ch_id: &str) -> StereoPeak {
        if let Some(p) = self.peaks.get(ch_id) {
            return p.clone();
        }
        let low = ch_id.to_ascii_lowercase();
        self.peaks
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(&low))
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    }

    /// Strict zero-bleed submix peak lookup: returns 0.0 when disabled or muted in the target mix.
    pub fn submix_peak(&self, ch_id: &str, mix_id: &str) -> StereoPeak {
        if let Some(st) = self
            .channel_states
            .get(ch_id)
            .and_then(|m| m.get(mix_id))
        {
            if !st.enabled || st.muted {
                return StereoPeak::default();
            }
        }
        self.channel_peak(ch_id)
    }

    /// Strict zero-bleed mix peak lookup: checks `{mix_id}_mix` and `{mix_id}` ONLY (never falls back to "master").
    pub fn mix_peak(&self, mix_id: &str) -> StereoPeak {
        let key_mix = format!("{mix_id}_mix");
        if let Some(p) = self.peaks.get(&key_mix) {
            return p.clone();
        }
        if let Some(p) = self.peaks.get(mix_id) {
            return p.clone();
        }
        let low_mix = key_mix.to_ascii_lowercase();
        let low = mix_id.to_ascii_lowercase();
        self.peaks
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(&low_mix) || k.eq_ignore_ascii_case(&low))
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    }

    pub fn channel_master_vol(&self, ch_id: &str) -> (i32, bool) {
        self.master_states
            .get(ch_id)
            .map(|s| (s.volume.clamp(0, 100), s.muted))
            .unwrap_or((80, false))
    }

    pub fn submix_vol(&self, ch_id: &str, mix_id: &str) -> (i32, bool, bool) {
        self.channel_states
            .get(ch_id)
            .and_then(|m| m.get(mix_id))
            .map(|s| (s.volume.clamp(0, 100), s.muted || !s.enabled, s.enabled))
            .unwrap_or((80, false, true))
    }

    pub fn mix_master_vol(&self, mix_id: &str) -> (i32, bool) {
        self.mix_states
            .get(mix_id)
            .map(|s| (s.volume.clamp(0, 100), s.muted))
            .unwrap_or((100, false))
    }

    pub fn is_channel_linked(&self, ch_id: &str) -> bool {
        if let Some(c) = self.find_channel(ch_id) {
            return c.linked;
        }
        self.channel_states
            .get(ch_id)
            .map(|m| m.values().any(|s| s.linked))
            .unwrap_or(false)
    }

    pub fn is_channel_system_default(&self, ch_id: &str) -> bool {
        !ch_id.is_empty() && !self.default_output_channel_id.is_empty() && self.default_output_channel_id == ch_id
    }

    pub fn is_fx_enabled(&self, ch_id: &str) -> bool {
        if let Some(fx) = self.channel_fx.get(ch_id) {
            return fx.master_enabled;
        }
        self.find_channel(ch_id).map(|c| c.fx_enabled).unwrap_or(true)
    }

    pub fn is_effect_enabled(&self, ch_id: &str, effect_id: &str) -> bool {
        if let Some(fx) = self.channel_fx.get(ch_id) {
            if !fx.master_enabled {
                return false;
            }
            if let Some(eff) = fx.effects.iter().find(|e| e.id == effect_id) {
                return eff.enabled;
            }
        }
        false
    }

    pub fn available_effects(&self, ch_id: &str) -> Vec<WcEffectInfo> {
        if let Some(fx) = self.channel_fx.get(ch_id) {
            if !fx.effects.is_empty() {
                return fx.effects.clone();
            }
        }
        default_builtin_effects()
    }
}

pub fn default_builtin_effects() -> Vec<WcEffectInfo> {
    BUILTIN_DSP_SPECS
        .iter()
        .map(|&(id, label, cat, def)| WcEffectInfo {
            id: id.to_string(),
            label: label.to_string(),
            category: cat.to_string(),
            enabled: def,
        })
        .collect()
}

const BUILTIN_DSP_SPECS: &[(&str, &str, &str, bool)] = &[
    ("dsp_highpass", "High-Pass Filter (80 Hz)", "Filter", true),
    ("dsp_noise_suppression", "AI Noise Suppression (RNNoise)", "Noise Reduction", true),
    ("dsp_noise_gate", "Broadcast Noise Gate", "Dynamics", false),
    ("dsp_equalizer", "Parametric Vocal Equalizer", "Equalizer", true),
    ("dsp_compressor", "Broadcast Vocal Compressor", "Dynamics", true),
    ("dsp_deesser", "Vocal De-Esser", "Equalizer", false),
    ("dsp_limiter", "Broadcast Peak Limiter", "Dynamics", true),
];

const LOCAL_WRITE_HOLD_MS: u64 = 450;

fn hold_key_mix(mix_id: &str) -> String {
    format!("mix:{}", mix_id.to_lowercase())
}

fn hold_key_channel_master(ch_id: &str) -> String {
    format!("ch_master:{}", ch_id.to_lowercase())
}

fn hold_key_submix(ch_id: &str, mix_id: &str) -> String {
    format!("ch_submix:{}:{}", ch_id.to_lowercase(), mix_id.to_lowercase())
}

fn is_target_held(holds: &HashMap<String, Instant>, key: &str, now: Instant) -> bool {
    holds
        .get(key)
        .map(|ts| now.saturating_duration_since(*ts) < Duration::from_millis(LOCAL_WRITE_HOLD_MS))
        .unwrap_or(false)
}

fn volume_cmd_coalesce_key(cmd: &Value) -> Option<String> {
    let name = cmd.get("command").and_then(|v| v.as_str())?;
    match name {
        "set_mix_master_volume" | "set_mix_volume" => {
            let mx = cmd.get("mix_id").and_then(|v| v.as_str())?;
            Some(hold_key_mix(mx))
        }
        "set_volume" => {
            let ch = cmd.get("channel_id").and_then(|v| v.as_str())?;
            if let Some(mx) = cmd.get("mix_id").and_then(|v| v.as_str()) {
                Some(hold_key_submix(ch, mx))
            } else {
                Some(hold_key_channel_master(ch))
            }
        }
        _ => None,
    }
}

/// Collapses superseded queued volume commands for the same target into a single
/// latest-value command while preserving any `muted` flag and non-volume command order.
fn coalesce_queued_commands(batch: Vec<Value>) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::with_capacity(batch.len());
    let mut key_to_idx: HashMap<String, usize> = HashMap::new();

    for cmd in batch {
        if let Some(key) = volume_cmd_coalesce_key(&cmd) {
            if let Some(&prev_idx) = key_to_idx.get(&key) {
                let mut merged = cmd;
                if merged.get("muted").is_none() {
                    if let Some(prev_muted) = out[prev_idx].get("muted").cloned() {
                        if let Some(obj) = merged.as_object_mut() {
                            obj.insert("muted".into(), prev_muted);
                        }
                    }
                }
                out[prev_idx] = merged;
                continue;
            }
            key_to_idx.insert(key, out.len());
        }
        out.push(cmd);
    }
    out
}

#[derive(Clone)]
pub struct WcClient {
    pub state: Arc<RwLock<WcState>>,
    cmd_tx: mpsc::UnboundedSender<Value>,
    local_write_holds: Arc<RwLock<HashMap<String, Instant>>>,
    meters_wanted: Arc<AtomicBool>,
    fx_channels: Arc<RwLock<HashSet<String>>>,
    refresh_notify: Arc<Notify>,
    state_notify: Arc<Notify>,
    vu_fps: Arc<RwLock<u32>>,
}

impl WcClient {
    pub fn start(state_notify: Arc<Notify>) -> Self {
        let state = Arc::new(RwLock::new(WcState::default()));
        // Pre-populate offline state from config.json immediately so first-frame labels & dropdowns are ready
        load_config_fallback(&state, &mut None);

        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let local_write_holds = Arc::new(RwLock::new(HashMap::new()));
        let meters_wanted = Arc::new(AtomicBool::new(false));
        let fx_channels = Arc::new(RwLock::new(HashSet::new()));
        let refresh_notify = Arc::new(Notify::new());
        let vu_fps = Arc::new(RwLock::new(30u32));

        let client = Self {
            state: state.clone(),
            cmd_tx,
            local_write_holds: local_write_holds.clone(),
            meters_wanted: meters_wanted.clone(),
            fx_channels: fx_channels.clone(),
            refresh_notify: refresh_notify.clone(),
            state_notify: state_notify.clone(),
            vu_fps: vu_fps.clone(),
        };

        // 1. Background async telemetry poller
        {
            let state = state.clone();
            let local_write_holds = local_write_holds.clone();
            let meters_wanted = meters_wanted.clone();
            let fx_channels = fx_channels.clone();
            let refresh_notify = refresh_notify.clone();
            let state_notify = state_notify.clone();
            let vu_fps = vu_fps.clone();
            tokio::spawn(async move {
                run_poller_loop(
                    state,
                    local_write_holds,
                    meters_wanted,
                    fx_channels,
                    refresh_notify,
                    state_notify,
                    vu_fps,
                )
                .await;
            });
        }

        // 2. Background sequential command dispatcher
        {
            let state = state.clone();
            let refresh_notify = refresh_notify.clone();
            let state_notify = state_notify.clone();
            tokio::spawn(async move {
                run_command_loop(cmd_rx, state, refresh_notify, state_notify).await;
            });
        }

        client
    }

    pub fn set_meters_wanted(&self, wanted: bool) {
        let prev = self.meters_wanted.swap(wanted, Ordering::Relaxed);
        if wanted && !prev {
            self.refresh_notify.notify_one();
        }
    }

    pub fn set_watched_fx_channels(&self, channels: HashSet<String>) {
        if let Ok(mut guard) = self.fx_channels.write() {
            if *guard != channels {
                *guard = channels;
                self.refresh_notify.notify_one();
            }
        }
    }

    pub fn set_vu_fps(&self, fps: u32) {
        if let Ok(mut guard) = self.vu_fps.write() {
            *guard = fps.clamp(10, 30);
        }
    }

    pub fn refresh_now(&self) {
        self.refresh_notify.notify_one();
    }

    pub fn send_cmd(&self, cmd: Value) {
        let _ = self.cmd_tx.send(cmd);
        self.state_notify.notify_one();
    }

    pub fn set_channel_volume(&self, ch_id: &str, volume: i32, mix_id: Option<&str>, muted: Option<bool>) {
        let vol = volume.clamp(0, 100);
        let now = Instant::now();
        let mut hold_keys = Vec::new();
        if let Ok(mut st) = self.state.write() {
            if let Some(mx) = mix_id {
                let entry = st
                    .channel_states
                    .entry(ch_id.to_string())
                    .or_default()
                    .entry(mx.to_string())
                    .or_default();
                entry.volume = vol;
                if let Some(m) = muted {
                    entry.muted = m;
                }
                hold_keys.push(hold_key_submix(ch_id, mx));
            } else {
                let is_linked = st.is_channel_linked(ch_id);
                let entry = st.master_states.entry(ch_id.to_string()).or_default();
                entry.volume = vol;
                if let Some(m) = muted {
                    entry.muted = m;
                }
                hold_keys.push(hold_key_channel_master(ch_id));
                if is_linked {
                    if let Some(sub_map) = st.channel_states.get_mut(ch_id) {
                        for (mx_k, sub) in sub_map.iter_mut() {
                            sub.volume = vol;
                            hold_keys.push(hold_key_submix(ch_id, mx_k));
                        }
                    }
                }
            }
        }
        if let Ok(mut holds) = self.local_write_holds.write() {
            for k in hold_keys {
                holds.insert(k, now);
            }
        }
        let mut obj = json!({
            "command": "set_volume",
            "channel_id": ch_id,
            "volume": vol,
        });
        if let Some(mx) = mix_id {
            obj["mix_id"] = json!(mx);
        }
        if let Some(m) = muted {
            obj["muted"] = json!(m);
        }
        self.send_cmd(obj);
    }

    pub fn set_mix_master_volume(&self, mix_id: &str, volume: i32, muted: Option<bool>) {
        let vol = volume.clamp(0, 100);
        let now = Instant::now();
        if let Ok(mut st) = self.state.write() {
            let entry = st.mix_states.entry(mix_id.to_string()).or_default();
            entry.volume = vol;
            if let Some(m) = muted {
                entry.muted = m;
            }
        }
        if let Ok(mut holds) = self.local_write_holds.write() {
            holds.insert(hold_key_mix(mix_id), now);
        }
        let mut obj = json!({
            "command": "set_mix_master_volume",
            "mix_id": mix_id,
            "volume": vol,
        });
        if let Some(m) = muted {
            obj["muted"] = json!(m);
        }
        self.send_cmd(obj);
    }

    pub fn set_mix_target_device(&self, mix_id: &str, target_device: &str) {
        if let Ok(mut st) = self.state.write() {
            if let Some(m) = st.mixes.iter_mut().find(|m| m.id == mix_id) {
                m.target_device = target_device.to_string();
            }
        }
        self.send_cmd(json!({
            "command": "set_mix_target_device",
            "mix_id": mix_id,
            "target_device": target_device,
        }));
    }

    pub fn cycle_mix_target_device(&self, mix_id: &str) {
        self.send_cmd(json!({
            "command": "cycle_mix_target_device",
            "mix_id": mix_id,
        }));
    }

    pub fn toggle_channel_link(&self, ch_id: &str) {
        if let Ok(mut st) = self.state.write() {
            let new_val = !st.is_channel_linked(ch_id);
            if let Some(c) = st.channels.iter_mut().find(|c| c.id == ch_id) {
                c.linked = new_val;
            }
            if let Some(m) = st.channel_states.get_mut(ch_id) {
                for sub in m.values_mut() {
                    sub.linked = new_val;
                }
            }
        }
        self.send_cmd(json!({
            "command": "toggle_channel_link",
            "channel_id": ch_id,
        }));
    }

    pub fn toggle_phantom_power(&self) {
        if let Ok(mut st) = self.state.write() {
            st.hardware.phantom_48v = !st.hardware.phantom_48v;
        }
        self.send_cmd(json!({ "command": "toggle_phantom_power" }));
    }

    pub fn toggle_clipguard(&self) {
        if let Ok(mut st) = self.state.write() {
            st.hardware.clipguard = !st.hardware.clipguard;
        }
        self.send_cmd(json!({ "command": "toggle_clipguard" }));
    }

    pub fn cycle_low_cut(&self) {
        let next = {
            let st = self.state.read().unwrap();
            match st.hardware.low_cut.as_str() {
                "80Hz" => "120Hz",
                "120Hz" => "Off",
                _ => "80Hz",
            }
        };
        if let Ok(mut st) = self.state.write() {
            st.hardware.low_cut = next.to_string();
        }
        self.send_cmd(json!({ "command": "set_low_cut", "mode": next }));
    }

    pub fn toggle_low_impedance(&self) {
        if let Ok(mut st) = self.state.write() {
            st.hardware.low_impedance = !st.hardware.low_impedance;
        }
        self.send_cmd(json!({ "command": "toggle_low_impedance" }));
    }

    pub fn set_monitor_mix(&self, pct: i32) {
        let clamped = pct.clamp(0, 100);
        if let Ok(mut st) = self.state.write() {
            st.hardware.monitor_mix_pct = clamped;
        }
        self.send_cmd(json!({
            "command": "set_monitor_mix",
            "percent": clamped,
            "transient": true,
        }));
    }

    pub fn toggle_fx(&self, ch_id: &str) {
        if let Ok(mut st) = self.state.write() {
            let new_val = !st.is_fx_enabled(ch_id);
            if let Some(c) = st.channels.iter_mut().find(|c| c.id == ch_id) {
                c.fx_enabled = new_val;
            }
            if let Some(fx) = st.channel_fx.get_mut(ch_id) {
                fx.master_enabled = new_val;
            }
        }
        self.send_cmd(json!({
            "command": "toggle_fx",
            "channel_id": ch_id,
        }));
    }

    pub fn toggle_channel_effect(&self, ch_id: &str, effect_id: &str) {
        if let Ok(mut st) = self.state.write() {
            let new_val = !st.is_effect_enabled(ch_id, effect_id);
            let fx = st
                .channel_fx
                .entry(ch_id.to_string())
                .or_insert_with(|| WcChannelFx {
                    master_enabled: true,
                    effects: default_builtin_effects(),
                });
            if new_val {
                fx.master_enabled = true;
            }
            if let Some(eff) = fx.effects.iter_mut().find(|e| e.id == effect_id) {
                eff.enabled = new_val;
            }
        }
        self.send_cmd(json!({
            "command": "toggle_channel_effect",
            "channel_id": ch_id,
            "effect_id": effect_id,
        }));
    }

    pub fn toggle_compact_mode(&self) {
        if let Ok(mut st) = self.state.write() {
            st.view_mode = if st.view_mode == "compact" {
                "full".into()
            } else {
                "compact".into()
            };
        }
        self.send_cmd(json!({ "command": "toggle_compact_mode" }));
    }
}

fn socket_candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        paths.push(PathBuf::from(home).join(".config/WaveController/wavecontroller.sock"));
    }
    if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR") {
        paths.push(PathBuf::from(xdg).join("wavecontroller.sock"));
    }
    paths.push(PathBuf::from("/run/user/1000/wavecontroller.sock"));
    paths.push(PathBuf::from("/tmp/wavecontroller.sock"));
    paths
}

fn config_json_path() -> Option<PathBuf> {
    std::env::var("HOME")
        .ok()
        .map(|h| PathBuf::from(h).join(".config/WaveController/config.json"))
}

async fn connect_wavecontroller() -> Option<UnixStream> {
    for p in socket_candidates() {
        if p.exists() {
            if let Ok(Ok(stream)) =
                tokio::time::timeout(Duration::from_millis(250), UnixStream::connect(&p)).await
            {
                return Some(stream);
            }
        }
    }
    None
}

async fn rpc_call(
    reader: &mut BufReader<tokio::net::unix::OwnedReadHalf>,
    writer: &mut tokio::net::unix::OwnedWriteHalf,
    payload: &Value,
) -> Option<Value> {
    let mut line = serde_json::to_string(payload).ok()?;
    line.push('\n');
    tokio::time::timeout(Duration::from_millis(350), writer.write_all(line.as_bytes()))
        .await
        .ok()?
        .ok()?;
    let mut resp = String::new();
    let n = tokio::time::timeout(Duration::from_millis(350), reader.read_line(&mut resp))
        .await
        .ok()?
        .ok()?;
    if n == 0 {
        return None;
    }
    serde_json::from_str::<Value>(resp.trim()).ok()
}

async fn run_command_loop(
    mut rx: mpsc::UnboundedReceiver<Value>,
    state: Arc<RwLock<WcState>>,
    refresh_notify: Arc<Notify>,
    state_notify: Arc<Notify>,
) {
    let mut conn: Option<(
        BufReader<tokio::net::unix::OwnedReadHalf>,
        tokio::net::unix::OwnedWriteHalf,
    )> = None;

    while let Some(first_cmd) = rx.recv().await {
        let mut batch = vec![first_cmd];
        while let Ok(next_cmd) = rx.try_recv() {
            batch.push(next_cmd);
        }
        for cmd in coalesce_queued_commands(batch) {
            let cmd_name = cmd
                .get("command")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            let mut resp = None;
            for attempt in 0..2 {
                if conn.is_none() {
                    if let Some(stream) = connect_wavecontroller().await {
                        let (r, w) = stream.into_split();
                        conn = Some((BufReader::new(r), w));
                    } else {
                        break;
                    }
                }
                if let Some((ref mut r, ref mut w)) = conn {
                    if let Some(val) = rpc_call(r, w, &cmd).await {
                        resp = Some(val);
                        break;
                    }
                    conn = None;
                    if attempt == 1 {
                        break;
                    }
                }
            }

            if let Some(res) = resp {
                apply_command_response(&state, &cmd_name, &cmd, &res);
                if matches!(
                    cmd_name.as_str(),
                    "cycle_mix_target_device"
                        | "set_mix_target_device"
                        | "toggle_fx"
                        | "toggle_channel_effect"
                        | "toggle_phantom_power"
                        | "toggle_clipguard"
                        | "set_low_cut"
                        | "toggle_low_impedance"
                        | "toggle_compact_mode"
                ) {
                    refresh_notify.notify_one();
                }
                state_notify.notify_one();
            }
        }
    }
}

fn apply_command_response(state: &Arc<RwLock<WcState>>, cmd_name: &str, req: &Value, res: &Value) {
    let Ok(mut st) = state.write() else {
        return;
    };
    match cmd_name {
        "cycle_mix_target_device" | "set_mix_target_device" => {
            if let (Some(mx), Some(dev)) = (
                req.get("mix_id").and_then(|v| v.as_str()),
                res.get("target_device").and_then(|v| v.as_str()),
            ) {
                if let Some(m) = st.mixes.iter_mut().find(|m| m.id == mx) {
                    m.target_device = dev.to_string();
                }
            }
        }
        "toggle_phantom_power" => {
            if let Some(v) = res.get("phantom_48v").and_then(|v| v.as_bool()) {
                st.hardware.phantom_48v = v;
            }
        }
        "toggle_clipguard" => {
            if let Some(v) = res.get("clipguard").and_then(|v| v.as_bool()) {
                st.hardware.clipguard = v;
            }
        }
        "set_low_cut" => {
            if let Some(v) = res.get("low_cut").and_then(|v| v.as_str()) {
                st.hardware.low_cut = v.to_string();
            }
        }
        "toggle_low_impedance" => {
            if let Some(v) = res.get("low_impedance").and_then(|v| v.as_bool()) {
                st.hardware.low_impedance = v;
            }
        }
        "set_monitor_mix" => {
            if let Some(v) = res.get("monitor_mix_pct").and_then(|v| v.as_i64()) {
                st.hardware.monitor_mix_pct = v as i32;
            }
        }
        "toggle_fx" => {
            if let (Some(ch), Some(en)) = (
                req.get("channel_id").and_then(|v| v.as_str()),
                res.get("enabled").and_then(|v| v.as_bool()),
            ) {
                if let Some(c) = st.channels.iter_mut().find(|c| c.id == ch) {
                    c.fx_enabled = en;
                }
                if let Some(fx) = st.channel_fx.get_mut(ch) {
                    fx.master_enabled = en;
                }
            }
        }
        "toggle_channel_effect" => {
            if let (Some(ch), Some(eff_id), Some(en)) = (
                res.get("channel_id")
                    .or_else(|| req.get("channel_id"))
                    .and_then(|v| v.as_str()),
                res.get("effect_id")
                    .or_else(|| req.get("effect_id"))
                    .and_then(|v| v.as_str()),
                res.get("enabled").and_then(|v| v.as_bool()),
            ) {
                if let Some(fx) = st.channel_fx.get_mut(ch) {
                    if let Some(m) = res.get("master_enabled").and_then(|v| v.as_bool()) {
                        fx.master_enabled = m;
                    }
                    if let Some(e) = fx.effects.iter_mut().find(|e| e.id == eff_id) {
                        e.enabled = en;
                    }
                }
            }
        }
        _ => {}
    }
}

async fn run_poller_loop(
    state: Arc<RwLock<WcState>>,
    local_write_holds: Arc<RwLock<HashMap<String, Instant>>>,
    meters_wanted: Arc<AtomicBool>,
    fx_channels: Arc<RwLock<HashSet<String>>>,
    refresh_notify: Arc<Notify>,
    state_notify: Arc<Notify>,
    vu_fps: Arc<RwLock<u32>>,
) {
    let mut conn: Option<(
        BufReader<tokio::net::unix::OwnedReadHalf>,
        tokio::net::unix::OwnedWriteHalf,
    )> = None;
    let mut last_full_poll = tokio::time::Instant::now() - Duration::from_secs(60);
    let mut last_cfg_mtime: Option<SystemTime> = None;

    loop {
        if conn.is_none() {
            match connect_wavecontroller().await {
                Some(stream) => {
                    let (r, w) = stream.into_split();
                    conn = Some((BufReader::new(r), w));
                    last_full_poll = tokio::time::Instant::now() - Duration::from_secs(60);
                    if let Ok(mut st) = state.write() {
                        st.connected = true;
                        st.last_error.clear();
                    }
                    state_notify.notify_one();
                }
                None => {
                    load_config_fallback(&state, &mut last_cfg_mtime);
                    let changed = {
                        let mut st = state.write().unwrap();
                        let was = st.connected;
                        st.connected = false;
                        st.peaks.clear();
                        if st.last_error.is_empty() {
                            st.last_error = "WaveController IPC socket not found".into();
                        }
                        was
                    };
                    if changed {
                        state_notify.notify_one();
                    }
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_millis(600)) => {}
                        _ = refresh_notify.notified() => {}
                    }
                    continue;
                }
            }
        }

        let need_full = last_full_poll.elapsed() >= Duration::from_secs(3);
        let mut ok = true;

        if let Some((ref mut r, ref mut w)) = conn {
            if need_full {
                last_full_poll = tokio::time::Instant::now();
                load_config_fallback(&state, &mut last_cfg_mtime);

                if let Some(res) = rpc_call(r, w, &json!({"command": "get_channels"})).await {
                    if res.get("status").and_then(|v| v.as_str()) == Some("ok") {
                        let holds = local_write_holds.read().map(|h| h.clone()).unwrap_or_default();
                        apply_channels_response(&state, &res, &holds, Instant::now());
                    }
                } else {
                    ok = false;
                }

                if ok {
                    if let Some(res) =
                        rpc_call(r, w, &json!({"command": "get_output_devices"})).await
                    {
                        apply_output_devices(&state, &res);
                    }
                }
                if ok {
                    if let Some(res) =
                        rpc_call(r, w, &json!({"command": "get_hardware_status"})).await
                    {
                        apply_hardware_status(&state, &res);
                    }
                }
                if ok {
                    if let Some(res) = rpc_call(r, w, &json!({"command": "get_view_mode"})).await {
                        if let Some(m) = res.get("mode").and_then(|v| v.as_str()) {
                            if let Ok(mut st) = state.write() {
                                st.view_mode = m.to_string();
                            }
                        }
                    }
                }
                if ok {
                    let watched: Vec<String> = fx_channels
                        .read()
                        .map(|s| s.iter().cloned().collect())
                        .unwrap_or_default();
                    for ch_id in watched {
                        if let Some(res) = rpc_call(
                            r,
                            w,
                            &json!({"command": "get_channel_fx", "channel_id": ch_id}),
                        )
                        .await
                        {
                            apply_channel_fx_response(&state, &ch_id, &res);
                        }
                    }
                }
                state_notify.notify_one();
            }

            if ok {
                if let Some(res) = rpc_call(r, w, &json!({"command": "get_peaks"})).await {
                    if res.get("status").and_then(|v| v.as_str()) == Some("ok") {
                        let holds = local_write_holds.read().map(|h| h.clone()).unwrap_or_default();
                        apply_peaks_response(&state, &res, &holds, Instant::now());
                        state_notify.notify_one();
                    }
                } else {
                    ok = false;
                }
            }
        }

        if !ok {
            conn = None;
            if let Ok(mut st) = state.write() {
                st.connected = false;
                st.peaks.clear();
                st.last_error = "Lost connection to WaveController".into();
            }
            state_notify.notify_one();
            tokio::time::sleep(Duration::from_millis(250)).await;
            continue;
        }

        let sleep_ms = if meters_wanted.load(Ordering::Relaxed) {
            let fps = vu_fps.read().map(|f| *f).unwrap_or(30).clamp(10, 30);
            (1000 / fps as u64).max(33)
        } else {
            650
        };

        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(sleep_ms)) => {}
            _ = refresh_notify.notified() => {
                last_full_poll = tokio::time::Instant::now() - Duration::from_secs(60);
            }
        }
    }
}

fn parse_peak_value(val: &Value) -> StereoPeak {
    if let Some(obj) = val.as_object() {
        let l = obj
            .get("left")
            .or_else(|| obj.get("l"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32;
        let r = obj
            .get("right")
            .or_else(|| obj.get("r"))
            .and_then(|v| v.as_f64())
            .unwrap_or(l as f64) as f32;
        StereoPeak {
            left: l.clamp(0.0, 1.0),
            right: r.clamp(0.0, 1.0),
        }
    } else if let Some(arr) = val.as_array() {
        let l = arr.first().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let r = arr.get(1).and_then(|v| v.as_f64()).unwrap_or(l as f64) as f32;
        StereoPeak {
            left: l.clamp(0.0, 1.0),
            right: r.clamp(0.0, 1.0),
        }
    } else if let Some(f) = val.as_f64() {
        let c = (f as f32).clamp(0.0, 1.0);
        StereoPeak { left: c, right: c }
    } else {
        StereoPeak::default()
    }
}

fn parse_channel_states(obj: &Value) -> HashMap<String, HashMap<String, SubmixState>> {
    let mut out = HashMap::new();
    let Some(map) = obj.as_object() else {
        return out;
    };
    for (ch_id, mixes_val) in map {
        let mut inner = HashMap::new();
        if let Some(m_obj) = mixes_val.as_object() {
            for (m_id, st_val) in m_obj {
                let vol = st_val.get("volume").and_then(|v| v.as_i64()).unwrap_or(80) as i32;
                let muted = st_val.get("muted").and_then(|v| v.as_bool()).unwrap_or(false);
                let enabled = st_val.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
                let linked = st_val.get("linked").and_then(|v| v.as_bool()).unwrap_or(false);
                inner.insert(
                    m_id.clone(),
                    SubmixState {
                        volume: vol.clamp(0, 100),
                        muted,
                        enabled,
                        linked,
                    },
                );
            }
        }
        out.insert(ch_id.clone(), inner);
    }
    out
}

fn parse_volume_map(obj: &Value, default_vol: i32) -> HashMap<String, VolumeState> {
    let mut out = HashMap::new();
    let Some(map) = obj.as_object() else {
        return out;
    };
    for (id, st_val) in map {
        let vol = st_val
            .get("volume")
            .and_then(|v| v.as_i64())
            .unwrap_or(default_vol as i64) as i32;
        let muted = st_val.get("muted").and_then(|v| v.as_bool()).unwrap_or(false);
        out.insert(
            id.clone(),
            VolumeState {
                volume: vol.clamp(0, 100),
                muted,
            },
        );
    }
    out
}

fn merge_volume_map_with_holds(
    existing: &mut HashMap<String, VolumeState>,
    incoming: HashMap<String, VolumeState>,
    holds: &HashMap<String, Instant>,
    now: Instant,
    key_fn: impl Fn(&str) -> String,
) {
    let mut merged = incoming;
    for (id, prev) in existing.iter() {
        if is_target_held(holds, &key_fn(id), now) {
            merged.insert(id.clone(), *prev);
        }
    }
    *existing = merged;
}

fn merge_channel_states_with_holds(
    existing: &mut HashMap<String, HashMap<String, SubmixState>>,
    incoming: HashMap<String, HashMap<String, SubmixState>>,
    holds: &HashMap<String, Instant>,
    now: Instant,
) {
    let mut merged = incoming;
    for (ch_id, prev_mixes) in existing.iter() {
        for (mx_id, prev_sub) in prev_mixes.iter() {
            if is_target_held(holds, &hold_key_submix(ch_id, mx_id), now) {
                let entry = merged
                    .entry(ch_id.clone())
                    .or_default()
                    .entry(mx_id.clone())
                    .or_insert(*prev_sub);
                entry.volume = prev_sub.volume;
                entry.muted = prev_sub.muted;
            }
        }
    }
    *existing = merged;
}

fn apply_channels_response(
    state: &Arc<RwLock<WcState>>,
    res: &Value,
    holds: &HashMap<String, Instant>,
    now: Instant,
) {
    let Ok(mut st) = state.write() else {
        return;
    };
    if let Some(def_id) = res.get("default_output_channel_id").and_then(|v| v.as_str()) {
        st.default_output_channel_id = def_id.to_string();
    }
    let def_ch_id = st.default_output_channel_id.clone();

    if let Some(arr) = res.get("channels").and_then(|v| v.as_array()) {
        st.channels = arr
            .iter()
            .filter_map(|c| {
                let id = c.get("id")?.as_str()?.to_string();
                let ch_type = c
                    .get("type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("sink")
                    .to_string();
                let is_def = !def_ch_id.is_empty() && id == def_ch_id;
                let mut icon = c
                    .get("icon")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if ch_type.eq_ignore_ascii_case("virtual") {
                    icon = if is_def {
                        "video-display-symbolic".into()
                    } else {
                        "audio-card-symbolic".into()
                    };
                }
                Some(WcChannel {
                    id,
                    name: c
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    ch_type,
                    icon,
                    fx_enabled: c.get("fx_enabled").and_then(|v| v.as_bool()).unwrap_or(true),
                    linked: c.get("linked").and_then(|v| v.as_bool()).unwrap_or(false),
                    is_default: is_def,
                    category: c
                        .get("category")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    steam_app_id: c
                        .get("steam_app_id")
                        .and_then(|v| v.as_str().map(|s| s.to_string()).or_else(|| v.as_i64().map(|n| n.to_string())))
                        .unwrap_or_default(),
                    custom_banner_path: c
                        .get("custom_banner_path")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    use_sgdb: c.get("use_sgdb").and_then(|v| v.as_bool()),
                    banner_enabled: c.get("banner_enabled").and_then(|v| v.as_bool()),
                    hide_title_overlay: c
                        .get("hide_title_overlay")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                })
            })
            .collect();
    }

    if let Some(arr) = res.get("mixes").and_then(|v| v.as_array()) {
        st.mixes = arr
            .iter()
            .filter_map(|m| {
                Some(WcMix {
                    id: m.get("id")?.as_str()?.to_string(),
                    name: m
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    mix_type: m
                        .get("type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("sink")
                        .to_string(),
                    icon: m
                        .get("icon")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    color: m
                        .get("color")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    target_device: m
                        .get("target_device")
                        .and_then(|v| v.as_str())
                        .unwrap_or("none")
                        .to_string(),
                    is_default: m.get("is_default").and_then(|v| v.as_bool()).unwrap_or(false),
                })
            })
            .collect();
    }

    if let Some(s) = res.get("states") {
        merge_channel_states_with_holds(&mut st.channel_states, parse_channel_states(s), holds, now);
    }
    if let Some(ms) = res.get("master_states") {
        merge_volume_map_with_holds(&mut st.master_states, parse_volume_map(ms, 80), holds, now, hold_key_channel_master);
    }
    if let Some(mx) = res.get("mix_states") {
        merge_volume_map_with_holds(&mut st.mix_states, parse_volume_map(mx, 100), holds, now, hold_key_mix);
    }
    if let Some(aa) = res.get("assigned_apps").and_then(|v| v.as_object()) {
        st.assigned_apps = aa
            .iter()
            .map(|(k, v)| {
                let list = v
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                (k.clone(), list)
            })
            .collect();
    }
}

fn apply_peaks_response(
    state: &Arc<RwLock<WcState>>,
    res: &Value,
    holds: &HashMap<String, Instant>,
    now: Instant,
) {
    let Ok(mut st) = state.write() else {
        return;
    };
    if let Some(peaks_obj) = res.get("peaks").and_then(|v| v.as_object()) {
        st.peaks.clear();
        for (k, v) in peaks_obj {
            st.peaks.insert(k.clone(), parse_peak_value(v));
        }
    }
    if let Some(mx) = res.get("mix_states") {
        if mx.is_object() {
            merge_volume_map_with_holds(&mut st.mix_states, parse_volume_map(mx, 100), holds, now, hold_key_mix);
        }
    }
    if let Some(ms) = res.get("channel_master_states") {
        if ms.is_object() {
            merge_volume_map_with_holds(&mut st.master_states, parse_volume_map(ms, 80), holds, now, hold_key_channel_master);
        }
    }
    if let Some(cs) = res.get("channel_states") {
        if cs.is_object() {
            merge_channel_states_with_holds(&mut st.channel_states, parse_channel_states(cs), holds, now);
        }
    }
    if let Some(links) = res.get("channel_links").and_then(|v| v.as_object()) {
        for ch in &mut st.channels {
            if let Some(b) = links.get(&ch.id).and_then(|v| v.as_bool()) {
                ch.linked = b;
            }
        }
    }
    if let Some(hw) = res.get("hardware").and_then(|v| v.as_object()) {
        if let Some(s) = hw.get("device_name").and_then(|v| v.as_str()) {
            st.hardware.device_name = s.to_string();
        }
        if let Some(b) = hw.get("is_connected").and_then(|v| v.as_bool()) {
            st.hardware.is_connected = b;
        }
        if let Some(g) = hw.get("gain_db").and_then(|v| v.as_i64()) {
            st.hardware.gain_db = g as i32;
        }
        if let Some(b) = hw.get("phantom_48v").and_then(|v| v.as_bool()) {
            st.hardware.phantom_48v = b;
        }
        if let Some(b) = hw.get("clipguard").and_then(|v| v.as_bool()) {
            st.hardware.clipguard = b;
        }
    }
}

fn apply_output_devices(state: &Arc<RwLock<WcState>>, res: &Value) {
    let Ok(mut st) = state.write() else {
        return;
    };
    if let Some(arr) = res.get("devices").and_then(|v| v.as_array()) {
        st.output_devices = arr
            .iter()
            .filter_map(|d| {
                let name = d.get("name")?.as_str()?.to_string();
                let display_name = d
                    .get("display_name")
                    .or_else(|| d.get("description"))
                    .and_then(|v| v.as_str())
                    .unwrap_or(&name)
                    .to_string();
                Some(WcOutputDevice { name, display_name })
            })
            .collect();
    }
}

fn apply_hardware_status(state: &Arc<RwLock<WcState>>, res: &Value) {
    let Ok(mut st) = state.write() else {
        return;
    };
    if let Some(s) = res.get("device_name").and_then(|v| v.as_str()) {
        st.hardware.device_name = s.to_string();
    }
    if let Some(b) = res.get("is_connected").and_then(|v| v.as_bool()) {
        st.hardware.is_connected = b;
    }
    if let Some(g) = res.get("gain_db").and_then(|v| v.as_i64()) {
        st.hardware.gain_db = g as i32;
    }
    if let Some(b) = res.get("phantom_48v").and_then(|v| v.as_bool()) {
        st.hardware.phantom_48v = b;
    }
    if let Some(b) = res.get("clipguard").and_then(|v| v.as_bool()) {
        st.hardware.clipguard = b;
    }
    if let Some(s) = res.get("low_cut").and_then(|v| v.as_str()) {
        st.hardware.low_cut = s.to_string();
    }
    if let Some(b) = res.get("low_impedance").and_then(|v| v.as_bool()) {
        st.hardware.low_impedance = b;
    }
    if let Some(m) = res.get("monitor_mix_pct").and_then(|v| v.as_i64()) {
        st.hardware.monitor_mix_pct = m as i32;
    }
}

fn apply_channel_fx_response(state: &Arc<RwLock<WcState>>, ch_id: &str, res: &Value) {
    if res.get("status").and_then(|v| v.as_str()) != Some("ok") {
        return;
    }
    let master_enabled = res
        .get("master_enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let mut effects = Vec::new();
    let builtin_obj = res.get("builtin_effects").and_then(|v| v.as_object());
    for &(eff_id, label, cat, def) in BUILTIN_DSP_SPECS {
        let enabled = builtin_obj
            .and_then(|m| m.get(eff_id))
            .and_then(|e| e.get("enabled"))
            .and_then(|v| v.as_bool())
            .unwrap_or(def);
        effects.push(WcEffectInfo {
            id: eff_id.to_string(),
            label: label.to_string(),
            category: cat.to_string(),
            enabled,
        });
    }
    if let Some(ext_arr) = res
        .get("available_external_plugins")
        .and_then(|v| v.as_array())
    {
        for p in ext_arr {
            let Some(pid) = p.get("id").and_then(|v| v.as_str()) else {
                continue;
            };
            let name = p.get("name").and_then(|v| v.as_str()).unwrap_or(pid);
            let cat = p
                .get("category")
                .and_then(|v| v.as_str())
                .unwrap_or("LV2 Plugin");
            let en = p.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
            effects.push(WcEffectInfo {
                id: pid.to_string(),
                label: format!("{name} ({cat})"),
                category: cat.to_string(),
                enabled: en,
            });
        }
    }

    if let Ok(mut st) = state.write() {
        st.channel_fx.insert(
            ch_id.to_string(),
            WcChannelFx {
                master_enabled,
                effects,
            },
        );
    }
}

fn load_config_fallback(state: &Arc<RwLock<WcState>>, last_mtime: &mut Option<SystemTime>) {
    let Some(path) = config_json_path() else {
        return;
    };
    if !Path::new(&path).is_file() {
        return;
    }
    let mtime = std::fs::metadata(&path).ok().and_then(|m| m.modified().ok());
    if mtime.is_some() && mtime == *last_mtime {
        return;
    }
    *last_mtime = mtime;

    let Ok(raw) = std::fs::read_to_string(&path) else {
        return;
    };
    let Ok(data) = serde_json::from_str::<Value>(&raw) else {
        return;
    };
    let Ok(mut st) = state.write() else {
        return;
    };

    st.use_system_theme = data
        .get("use_system_theme")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    st.enable_game_banners = data
        .get("enable_game_banners")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let sys_defs_enabled = data
        .get("system_defaults_enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let def_ch = if sys_defs_enabled {
        data.get("default_output_channel_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    } else {
        String::new()
    };
    st.default_output_channel_id = def_ch.clone();

    if st.channels.is_empty() {
        if let Some(arr) = data.get("channels").and_then(|v| v.as_array()) {
            let cs = data
                .get("channel_states")
                .map(parse_channel_states)
                .unwrap_or_default();
            st.channels = arr
                .iter()
                .filter_map(|c| {
                    let id = c.get("id")?.as_str()?.to_string();
                    let ch_type = c
                        .get("type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("sink")
                        .to_string();
                    let is_def = !def_ch.is_empty() && id == def_ch;
                    let mut icon = c
                        .get("icon")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if ch_type.eq_ignore_ascii_case("virtual") {
                        icon = if is_def {
                            "video-display-symbolic".into()
                        } else {
                            "audio-card-symbolic".into()
                        };
                    }
                    let linked = cs
                        .get(&id)
                        .map(|m| m.values().any(|s| s.linked))
                        .unwrap_or(false);
                    Some(WcChannel {
                        id,
                        name: c
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        ch_type,
                        icon,
                        fx_enabled: true,
                        linked,
                        is_default: is_def,
                        category: c
                            .get("category")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        steam_app_id: c
                            .get("steam_app_id")
                            .and_then(|v| v.as_str().map(|s| s.to_string()).or_else(|| v.as_i64().map(|n| n.to_string())))
                            .unwrap_or_default(),
                        custom_banner_path: c
                            .get("custom_banner_path")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        use_sgdb: c.get("use_sgdb").and_then(|v| v.as_bool()),
                        banner_enabled: c.get("banner_enabled").and_then(|v| v.as_bool()),
                        hide_title_overlay: c
                            .get("hide_title_overlay")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false),
                    })
                })
                .collect();
            st.channel_states = cs;
        }
        if let Some(arr) = data.get("mixes").and_then(|v| v.as_array()) {
            st.mixes = arr
                .iter()
                .filter_map(|m| {
                    Some(WcMix {
                        id: m.get("id")?.as_str()?.to_string(),
                        name: m
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        mix_type: m
                            .get("type")
                            .and_then(|v| v.as_str())
                            .unwrap_or("sink")
                            .to_string(),
                        icon: m
                            .get("icon")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        color: m
                            .get("color")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        target_device: m
                            .get("target_device")
                            .and_then(|v| v.as_str())
                            .unwrap_or("none")
                            .to_string(),
                        is_default: false,
                    })
                })
                .collect();
        }
        if let Some(ms) = data.get("channel_master_states") {
            st.master_states = parse_volume_map(ms, 80);
        }
        if let Some(mx) = data.get("mix_states") {
            st.mix_states = parse_volume_map(mx, 100);
        }
    } else {
        for ch in &mut st.channels {
            ch.is_default = !def_ch.is_empty() && ch.id == def_ch;
            if ch.ch_type.eq_ignore_ascii_case("virtual") {
                ch.icon = if ch.is_default {
                    "video-display-symbolic".into()
                } else {
                    "audio-card-symbolic".into()
                };
            }
        }
    }

    if st.output_devices.is_empty() {
        if let Some(aliases) = data.get("device_aliases").and_then(|v| v.as_object()) {
            st.output_devices = aliases
                .iter()
                .filter_map(|(k, v)| {
                    Some(WcOutputDevice {
                        name: k.clone(),
                        display_name: v.as_str()?.to_string(),
                    })
                })
                .collect();
        }
    }
}

pub fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        None => String::new(),
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
    }
}

pub fn title_from_id(s: &str) -> String {
    s.split('_')
        .filter(|p| !p.is_empty())
        .map(capitalize)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_zero_bleed_peaks_never_cross_match_or_fallback_to_master() {
        let mut st = WcState::default();
        st.peaks.insert(
            "spotify".into(),
            StereoPeak {
                left: 0.72,
                right: 0.65,
            },
        );
        st.peaks.insert(
            "master".into(),
            StereoPeak {
                left: 0.90,
                right: 0.88,
            },
        );
        st.channel_states.insert(
            "spotify".into(),
            HashMap::from([(
                "obs_music".into(),
                SubmixState {
                    volume: 80,
                    muted: false,
                    enabled: false,
                    linked: false,
                },
            )]),
        );

        // Exact channel matches cleanly
        assert!((st.channel_peak("spotify").left - 0.72).abs() < 0.001);
        // Quiet / unassigned channel reports strictly 0.0
        assert_eq!(st.channel_peak("desktop_audio").max(), 0.0);
        // Disabled submix reports strictly 0.0 (zero bleed!)
        assert_eq!(st.submix_peak("spotify", "obs_music").max(), 0.0);
        // Quiet mix NEVER falls back to "master"
        assert_eq!(st.mix_peak("chat_mix").max(), 0.0);
    }

    #[test]
    fn peaks_poller_respects_local_write_holds_and_preserves_live_peaks() {
        let state = Arc::new(RwLock::new(WcState::default()));
        {
            let mut st = state.write().unwrap();
            st.mix_states.insert(
                "personal_mix".into(),
                VolumeState { volume: 62, muted: false },
            );
            st.master_states.insert(
                "mic".into(),
                VolumeState { volume: 54, muted: false },
            );
        }

        let now = Instant::now();
        let mut holds = HashMap::new();
        holds.insert(hold_key_mix("personal_mix"), now);
        holds.insert(hold_key_channel_master("mic"), now);

        // Simulated stale 30 FPS get_peaks response arriving mid-turn
        let stale_res = json!({
            "status": "ok",
            "peaks": { "mic": { "left": 0.42, "right": 0.40 } },
            "mix_states": {
                "personal_mix": { "volume": 84, "muted": false },
                "chat_mix": { "volume": 95, "muted": false }
            },
            "channel_master_states": {
                "mic": { "volume": 48, "muted": false }
            }
        });

        apply_peaks_response(&state, &stale_res, &holds, now + Duration::from_millis(50));
        {
            let st = state.read().unwrap();
            // Held targets MUST NOT be clobbered by stale poll
            assert_eq!(st.mix_master_vol("personal_mix").0, 62);
            assert_eq!(st.channel_master_vol("mic").0, 54);
            // Unheld targets & live VU peaks still update immediately
            assert_eq!(st.mix_master_vol("chat_mix").0, 95);
            assert!((st.channel_peak("mic").left - 0.42).abs() < 0.001);
        }

        // Once the hold expires, authoritative server state syncs cleanly
        apply_peaks_response(&state, &stale_res, &holds, now + Duration::from_millis(600));
        {
            let st = state.read().unwrap();
            assert_eq!(st.mix_master_vol("personal_mix").0, 84);
            assert_eq!(st.channel_master_vol("mic").0, 48);
        }
    }

    #[test]
    fn coalesce_queued_commands_collapses_same_target_volumes_and_preserves_mute() {
        let batch = vec![
            json!({"command": "set_mix_master_volume", "mix_id": "personal_mix", "volume": 80}),
            json!({"command": "set_mix_master_volume", "mix_id": "personal_mix", "volume": 78, "muted": true}),
            json!({"command": "set_volume", "channel_id": "mic", "volume": 50}),
            json!({"command": "set_mix_master_volume", "mix_id": "personal_mix", "volume": 72}),
            json!({"command": "set_volume", "channel_id": "mic", "volume": 58}),
        ];
        let collapsed = coalesce_queued_commands(batch);
        assert_eq!(collapsed.len(), 2);
        assert_eq!(collapsed[0]["mix_id"], "personal_mix");
        assert_eq!(collapsed[0]["volume"], 72);
        assert_eq!(collapsed[0]["muted"], true);
        assert_eq!(collapsed[1]["channel_id"], "mic");
        assert_eq!(collapsed[1]["volume"], 58);
    }
}
