mod draw;
mod game_art;
mod icons;
mod protocol;
mod render_dial;
mod render_keys;
mod wc_client;

use draw::{parse_hex_rgba, write_png_atomic};
use game_art::resolve_game_art;
use icons::BadgeKind;
use protocol::{
    BridgeActionMeta, BridgeActionStateMeta, BridgeCommand, BridgeConfigRow, BridgeEvent,
    HostEmitter,
};
use render_dial::{
    render_hardware_dial, render_monitor_mix_dial, render_volume_dial, DialRenderParams, DialStyle,
    DialVuAnim, HardwareTelemetry, VolumeFormat, WavePalette,
};
use render_keys::{
    effect_metadata, generate_game_art_screenshot, generate_store_assets, render_compact_mode_key,
    render_effect_dial, render_effect_key, render_fader_key, render_fx_dial, render_fx_key,
    render_hardware_key, render_monitor_mix_key,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::{mpsc, Notify};
use wc_client::{capitalize, WcClient, WcState};

const PLUGIN_ID: &str = "com_oparada_BallistaWaveController";
const PLUGIN_NAME: &str = "WaveController";
const DEFAULT_GLOW_HEX: &str = "#9146FF";
const LONG_PRESS_MS: u128 = 500;

fn action_stem(action_id: &str) -> &str {
    action_id.rsplit("::").next().unwrap_or(action_id)
}

fn is_dial_slot(slot: &str) -> bool {
    slot.contains("::dial_") || slot.contains("::touch_") || slot.starts_with("dial_")
}

fn slot_device_prefix(slot: &str) -> &str {
    slot.split("::").next().unwrap_or("")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PluginConfig {
    #[serde(default = "default_vu_fps")]
    vu_fps: u32,
    #[serde(default = "default_step")]
    default_step: i32,
}

fn default_vu_fps() -> u32 {
    30
}

fn default_step() -> i32 {
    2
}

impl Default for PluginConfig {
    fn default() -> Self {
        Self {
            vu_fps: default_vu_fps(),
            default_step: default_step(),
        }
    }
}

fn load_plugin_config(data_dir: &Path) -> PluginConfig {
    let p = data_dir.join("config.json");
    std::fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_plugin_config(data_dir: &Path, cfg: &PluginConfig) {
    let _ = std::fs::create_dir_all(data_dir);
    if let Ok(s) = serde_json::to_string_pretty(cfg) {
        let _ = std::fs::write(data_dir.join("config.json"), s);
    }
}

#[derive(Clone)]
struct SlotInstance {
    action_id: String,
    settings: HashMap<String, Value>,
    vu: DialVuAnim,
    dial_down_at: Option<Instant>,
    device_flash_until: Option<(Instant, String)>,
    resting_sent: bool,
    last_static_sig: String,
    last_emitted_state: Option<usize>,
}

impl SlotInstance {
    fn new(action_id: String, settings: HashMap<String, Value>) -> Self {
        Self {
            action_id,
            settings,
            vu: DialVuAnim::default(),
            dial_down_at: None,
            device_flash_until: None,
            resting_sent: false,
            last_static_sig: String::new(),
            last_emitted_state: None,
        }
    }

    fn get_str(&self, key: &str, default: &str) -> String {
        self.settings
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or(default)
            .to_string()
    }

    fn get_bool(&self, key: &str, default: bool) -> bool {
        self.settings
            .get(key)
            .and_then(|v| v.as_bool().or_else(|| v.as_str().map(|s| s == "true")))
            .unwrap_or(default)
    }

    fn get_i32(&self, key: &str, default: i32) -> i32 {
        self.settings
            .get(key)
            .and_then(|v| {
                v.as_i64()
                    .map(|n| n as i32)
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .unwrap_or(default)
    }

    fn dial_style(&self) -> DialStyle {
        DialStyle::from_str(&self.get_str("ui_style", "wave"))
    }

    fn volume_format(&self) -> VolumeFormat {
        VolumeFormat::from_str(&self.get_str("volume_format", "percent"))
    }

    fn live_meter(&self) -> bool {
        self.get_bool("live_meter", true)
    }

    fn game_art_background(&self) -> bool {
        self.get_bool("game_art_background", true)
    }

    fn hide_type_badge(&self) -> bool {
        if self.settings.contains_key("hide_type_badge") {
            self.get_bool("hide_type_badge", false)
        } else {
            self.get_str("badge_style", "icon_text") == "text_only"
        }
    }

    fn step_size(&self, default_step: i32) -> i32 {
        self.get_i32("step_size", default_step).clamp(1, 20)
    }

    fn configured_channel_id(&self, wc: &WcState, prefer_source: bool) -> String {
        let ch = self.get_str("channel_id", "");
        if !ch.is_empty() {
            return ch;
        }
        if prefer_source {
            if let Some(src) = wc.channels.iter().find(|c| c.is_source()) {
                return src.id.clone();
            }
        }
        wc.channels
            .first()
            .map(|c| c.id.clone())
            .unwrap_or_else(|| "mic".into())
    }

    fn configured_mix_id(&self, wc: &WcState) -> String {
        let mx = self.get_str("mix_id", "");
        if !mx.is_empty() {
            return mx;
        }
        wc.mixes
            .first()
            .map(|m| m.id.clone())
            .unwrap_or_else(|| "personal".into())
    }
}

struct PluginState {
    plugin_dir: Option<PathBuf>,
    data_dir: PathBuf,
    cache_dir: PathBuf,
    config: PluginConfig,
    wc: WcClient,
    slots: HashMap<String, SlotInstance>,
    sleeping_devices: HashSet<String>,
    ballista_accent: [u8; 4],
}

impl PluginState {
    fn resolve_asset_svg(plugin_dir: Option<&Path>, rel: &str) -> String {
        plugin_dir
            .map(|d| d.join(rel))
            .filter(|p| p.is_file())
            .or_else(|| {
                std::env::current_exe()
                    .ok()
                    .and_then(|e| e.parent()?.parent()?.parent().map(|r| r.join(rel)))
                    .filter(|p| p.is_file())
            })
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default()
    }

    fn build_action_metas(plugin_dir: Option<&Path>) -> Vec<BridgeActionMeta> {
        let fx_svg = Self::resolve_asset_svg(plugin_dir, "assets/wave-fx-symbolic.svg");
        let effect_svg = Self::resolve_asset_svg(plugin_dir, "assets/wave-effect-symbolic.svg");
        let xlr_svg = Self::resolve_asset_svg(plugin_dir, "assets/elgato-wave-xlr-symbolic.svg");

        // Strictly monochrome symbolic icons in Ballista's Actions sidebar
        // (adapts automatically to Midnight Dark, System Dark, and System Light themes).
        let specs: &[(&str, &str, &str, &str, bool, bool, &[&str])] = &[
            (
                "ChannelMaster",
                "Channel",
                "",
                "audio-input-microphone-symbolic",
                true,
                true,
                &["Unmuted", "Muted"],
            ),
            (
                "SubMix",
                "Sub-Mix",
                "",
                "preferences-other-symbolic",
                true,
                true,
                &["Unmuted", "Muted"],
            ),
            (
                "MixMaster",
                "Master Mix",
                "",
                "audio-headphones-symbolic",
                true,
                true,
                &["Unmuted", "Muted"],
            ),
            (
                "ChannelFXToggle",
                "Toggle FX",
                &fx_svg,
                "applications-multimedia-symbolic",
                true,
                true,
                &["Bypass", "FX On"],
            ),
            (
                "ChannelEffectToggle",
                "Effect Toggle",
                &effect_svg,
                "emblem-system-symbolic",
                true,
                true,
                &["Bypass", "On"],
            ),
            (
                "MonitorMix",
                "Monitor Mix",
                "",
                "audio-card-symbolic",
                true,
                true,
                &[],
            ),
            (
                "HardwareControl",
                "Wave Hardware",
                &xlr_svg,
                "audio-input-microphone-symbolic",
                true,
                true,
                &["Off", "Active"],
            ),
            (
                "CompactModeToggle",
                "Compact Mode",
                "",
                "view-dual-symbolic",
                true,
                false,
                &["Full", "Compact"],
            ),
        ];

        specs
            .iter()
            .map(|(stem, name, svg_path, sym_name, key, dial, state_labels)| BridgeActionMeta {
                action_id: format!("{PLUGIN_ID}::{stem}"),
                action_name: (*name).to_string(),
                icon_path: (*svg_path).to_string(),
                icon_name: (*sym_name).to_string(),
                supports_key: *key,
                supports_dial: *dial,
                supports_touchscreen: *dial,
                states: state_labels
                    .iter()
                    .map(|lbl| BridgeActionStateMeta {
                        label: (*lbl).to_string(),
                        default_icon: String::new(),
                    })
                    .collect(),
            })
            .collect()
    }

    fn is_slot_sleeping(&self, slot: &str) -> bool {
        let dev = slot_device_prefix(slot);
        !dev.is_empty() && self.sleeping_devices.contains(dev)
    }

    fn sync_wc_subscriptions(&self) {
        let wc_snap = self.wc.state.read().unwrap().clone();
        let has_active_vu_dial = self.slots.iter().any(|(slot, inst)| {
            !self.is_slot_sleeping(slot)
                && is_dial_slot(slot)
                && inst.live_meter()
                && matches!(
                    action_stem(&inst.action_id),
                    "ChannelMaster" | "SubMix" | "MixMaster"
                )
        });
        self.wc.set_meters_wanted(has_active_vu_dial);

        let mut fx_chs = HashSet::new();
        for inst in self.slots.values() {
            if matches!(
                action_stem(&inst.action_id),
                "ChannelFXToggle" | "ChannelEffectToggle"
            ) {
                fx_chs.insert(inst.configured_channel_id(&wc_snap, true));
            }
        }
        self.wc.set_watched_fx_channels(fx_chs);
    }

    fn build_plugin_settings_rows(&self) -> Vec<BridgeConfigRow> {
        let wc = self.wc.state.read().unwrap().clone();
        let mut rows = Vec::new();

        // 0: Live VU FPS
        let mut r0 = BridgeConfigRow::new(0, "ComboRow", "Live VU Animation Rate");
        r0.subtitle = "30 FPS uses Ballista's zero-disk live frame engine".into();
        r0.options = vec![
            "30 FPS (Ultra Smooth)".into(),
            "24 FPS (Balanced)".into(),
            "15 FPS (Eco)".into(),
        ];
        r0.selected = match self.config.vu_fps {
            0..=18 => 2,
            19..=26 => 1,
            _ => 0,
        };
        rows.push(r0);

        // 1: Default dial step
        let mut r1 = BridgeConfigRow::new(1, "ComboRow", "Default Volume Dial Step");
        r1.subtitle = "Volume increment per rotary detent unless overridden on a dial".into();
        r1.options = vec!["1% (Fine)".into(), "2% (WaveController Default)".into(), "5% (Fast)".into()];
        r1.selected = match self.config.default_step {
            1 => 0,
            5.. => 2,
            _ => 1,
        };
        rows.push(r1);

        // 2: Refresh connection button
        let mut r2 = BridgeConfigRow::new(2, "ButtonRow", "Refresh WaveController");
        r2.subtitle = "Re-sync channels, mixes, output devices, and DSP plugins immediately".into();
        r2.button_label = "Sync Now".into();
        r2.suggested = true;
        rows.push(r2);

        // 3: Live connection status
        let mut r3 = BridgeConfigRow::new(3, "ActionRow", "Connection Status");
        r3.subtitle = if wc.connected {
            let hw = if wc.hardware.is_connected && !wc.hardware.device_name.is_empty() {
                format!(" · {}", wc.hardware.device_name)
            } else {
                String::new()
            };
            format!(
                "Connected · {} channels · {} mixes{}",
                wc.channels.len(),
                wc.mixes.len(),
                hw
            )
        } else {
            format!("Offline · {} (start wavecontroller.service)", wc.last_error)
        };
        rows.push(r3);

        rows
    }

    fn channel_dropdown_entries(&self, wc: &WcState, only_sources: bool, filter_mix: Option<&str>) -> Vec<(String, String)> {
        let mut list = Vec::new();
        for c in &wc.channels {
            if only_sources && !c.is_source() {
                continue;
            }
            if let Some(mx_id) = filter_mix {
                if let Some(st) = wc.channel_states.get(&c.id).and_then(|m| m.get(mx_id)) {
                    if !st.enabled {
                        continue;
                    }
                }
            }
            let mut label = c.display_name();
            if c.ch_type.eq_ignore_ascii_case("virtual") && wc.is_channel_system_default(&c.id) {
                label = format!("{label} (System Default)");
            }
            list.push((c.id.clone(), label));
        }
        if list.is_empty() {
            if only_sources {
                list.push(("mic".into(), "Microphone".into()));
            } else if filter_mix.is_some() && !wc.channel_states.is_empty() {
                list.push((String::new(), "None (No Channels in Mix)".into()));
            } else {
                list.push(("mic".into(), "Microphone".into()));
                list.push(("spotify".into(), "Spotify".into()));
            }
        }
        list
    }

    fn mix_dropdown_entries(&self, wc: &WcState) -> Vec<(String, String)> {
        if wc.mixes.is_empty() {
            return vec![
                ("personal".into(), "Personal Mix".into()),
                ("chat_mix".into(), "Chat Mix".into()),
            ];
        }
        wc.mixes
            .iter()
            .map(|m| (m.id.clone(), m.display_name()))
            .collect()
    }

    fn device_dropdown_entries(&self, wc: &WcState) -> Vec<(String, String)> {
        let mut list = vec![("none".to_string(), "None / Default".to_string())];
        for d in &wc.output_devices {
            list.push((d.name.clone(), d.display_name.clone()));
        }
        list
    }

    fn build_action_config_rows(&self, slot: &str, inst: &SlotInstance) -> Vec<BridgeConfigRow> {
        let wc = self.wc.state.read().unwrap().clone();
        let stem = action_stem(&inst.action_id);
        let is_dial = is_dial_slot(slot);
        let mut rows = Vec::new();

        match stem {
            "ChannelMaster" => {
                let chs = self.channel_dropdown_entries(&wc, false, None);
                let cur_ch = inst.configured_channel_id(&wc, false);
                let sel = chs.iter().position(|(id, _)| id == &cur_ch).unwrap_or(0);
                let eff_ch_id = chs.get(sel).map(|(id, _)| id.as_str()).unwrap_or(&cur_ch);
                let is_game_ch = wc
                    .find_channel(eff_ch_id)
                    .map(|c| c.is_game_channel())
                    .unwrap_or(false);
                let mut r0 = BridgeConfigRow::new(0, "ComboRow", "Audio Channel");
                r0.options = chs.iter().map(|(_, n)| n.clone()).collect();
                r0.selected = sel;
                rows.push(r0);

                if is_dial {
                    let mut r1 = BridgeConfigRow::new(1, "ComboRow", "UI Style");
                    r1.subtitle = "Display style matching WaveController app or DX radial dial".into();
                    r1.options = vec!["Wave (Default)".into(), "DX (Dial)".into()];
                    r1.selected = if inst.dial_style() == DialStyle::Dx { 1 } else { 0 };
                    rows.push(r1);
                } else {
                    let mut r1 = BridgeConfigRow::new(1, "ComboRow", "Key Mode");
                    r1.options = vec![
                        "Toggle Mute".into(),
                        "Push-to-Mute (PTM)".into(),
                        "Push-to-Talk (PTT)".into(),
                        "Toggle Volume Link".into(),
                    ];
                    r1.selected = match inst.get_str("key_mode", "toggle").as_str() {
                        "ptm" => 1,
                        "ptt" => 2,
                        "link" => 3,
                        _ => 0,
                    };
                    rows.push(r1);
                }

                let mut r2 = BridgeConfigRow::new(2, "ComboRow", "Volume Display Format");
                r2.options = vec!["Percentage (%)".into(), "Decibels (dB)".into()];
                r2.selected = if inst.volume_format() == VolumeFormat::Db { 1 } else { 0 };
                rows.push(r2);

                if is_dial {
                    let mut r3 = BridgeConfigRow::new(3, "SwitchRow", "Live Peak Meter");
                    r3.active = inst.live_meter();
                    rows.push(r3);

                    let mut r4 = BridgeConfigRow::new(4, "SwitchRow", "Hide Type Badge");
                    r4.subtitle = "Hide the channel or default type badge on the card".into();
                    r4.active = inst.hide_type_badge();
                    rows.push(r4);

                    let mut r5 = BridgeConfigRow::new(5, "ComboRow", "Dial Step Size");
                    r5.options = vec!["2% (Default)".into(), "1% (Fine)".into(), "5% (Fast)".into()];
                    r5.selected = match inst.step_size(self.config.default_step) {
                        1 => 1,
                        5.. => 2,
                        _ => 0,
                    };
                    rows.push(r5);

                    let mut r6 = BridgeConfigRow::new(6, "SwitchRow", "Game Art Background");
                    r6.subtitle = "Mirror game banner artwork & title overlay enabled in WaveController".into();
                    r6.active = inst.game_art_background();
                    r6.visible = is_game_ch;
                    rows.push(r6);
                } else {
                    let mut r3 = BridgeConfigRow::new(3, "SwitchRow", "Game Art Background");
                    r3.subtitle = "Mirror game banner artwork & title overlay enabled in WaveController".into();
                    r3.active = inst.game_art_background();
                    r3.visible = is_game_ch;
                    rows.push(r3);
                }
            }

            "SubMix" => {
                let mixes = self.mix_dropdown_entries(&wc);
                let cur_mx = inst.configured_mix_id(&wc);
                let mx_sel = mixes.iter().position(|(id, _)| id == &cur_mx).unwrap_or(0);
                let eff_mx = mixes.get(mx_sel).map(|(id, _)| id.as_str()).unwrap_or(&cur_mx);

                let mut r0 = BridgeConfigRow::new(0, "ComboRow", "Target Mix Bus");
                r0.options = mixes.iter().map(|(_, n)| n.clone()).collect();
                r0.selected = mx_sel;
                rows.push(r0);

                let chs = self.channel_dropdown_entries(&wc, false, Some(eff_mx));
                let cur_ch = inst.configured_channel_id(&wc, false);
                let ch_sel = chs.iter().position(|(id, _)| id == &cur_ch).unwrap_or(0);
                let eff_ch_id = chs.get(ch_sel).map(|(id, _)| id.as_str()).unwrap_or(&cur_ch);
                let is_game_ch = wc
                    .find_channel(eff_ch_id)
                    .map(|c| c.is_game_channel())
                    .unwrap_or(false);
                let mut r1 = BridgeConfigRow::new(1, "ComboRow", "Audio Channel");
                r1.subtitle = "Filtered to channels routed into the selected mix".into();
                r1.options = chs.iter().map(|(_, n)| n.clone()).collect();
                r1.selected = ch_sel;
                rows.push(r1);

                if is_dial {
                    let mut r2 = BridgeConfigRow::new(2, "ComboRow", "UI Style");
                    r2.options = vec!["Wave (Default)".into(), "DX (Dial)".into()];
                    r2.selected = if inst.dial_style() == DialStyle::Dx { 1 } else { 0 };
                    rows.push(r2);
                } else {
                    let mut r2 = BridgeConfigRow::new(2, "ComboRow", "Key Mode");
                    r2.options = vec![
                        "Toggle Mute".into(),
                        "Push-to-Mute (PTM)".into(),
                        "Push-to-Talk (PTT)".into(),
                    ];
                    r2.selected = match inst.get_str("key_mode", "toggle").as_str() {
                        "ptm" => 1,
                        "ptt" => 2,
                        _ => 0,
                    };
                    rows.push(r2);
                }

                let mut r3 = BridgeConfigRow::new(3, "ComboRow", "Volume Display Format");
                r3.options = vec!["Percentage (%)".into(), "Decibels (dB)".into()];
                r3.selected = if inst.volume_format() == VolumeFormat::Db { 1 } else { 0 };
                rows.push(r3);

                if is_dial {
                    let mut r4 = BridgeConfigRow::new(4, "SwitchRow", "Live Peak Meter");
                    r4.active = inst.live_meter();
                    rows.push(r4);

                    let mut r5 = BridgeConfigRow::new(5, "SwitchRow", "Hide Type Badge");
                    r5.active = inst.hide_type_badge();
                    rows.push(r5);

                    let mut r6 = BridgeConfigRow::new(6, "ComboRow", "Dial Step Size");
                    r6.options = vec!["2% (Default)".into(), "1% (Fine)".into(), "5% (Fast)".into()];
                    r6.selected = match inst.step_size(self.config.default_step) {
                        1 => 1,
                        5.. => 2,
                        _ => 0,
                    };
                    rows.push(r6);

                    let mut r7 = BridgeConfigRow::new(7, "SwitchRow", "Game Art Background");
                    r7.subtitle = "Mirror game banner artwork & title overlay enabled in WaveController".into();
                    r7.active = inst.game_art_background();
                    r7.visible = is_game_ch;
                    rows.push(r7);
                } else {
                    let mut r4 = BridgeConfigRow::new(4, "SwitchRow", "Game Art Background");
                    r4.subtitle = "Mirror game banner artwork & title overlay enabled in WaveController".into();
                    r4.active = inst.game_art_background();
                    r4.visible = is_game_ch;
                    rows.push(r4);
                }
            }

            "MixMaster" => {
                let mixes = self.mix_dropdown_entries(&wc);
                let cur_mx = inst.configured_mix_id(&wc);
                let mx_sel = mixes.iter().position(|(id, _)| id == &cur_mx).unwrap_or(0);
                let eff_mx_id = mixes.get(mx_sel).map(|(id, _)| id.as_str()).unwrap_or(&cur_mx);
                let mix_obj = wc.find_mix(eff_mx_id);
                let is_sink_mix = mix_obj.map(|m| !m.is_source_mix()).unwrap_or(true);

                let mut r0 = BridgeConfigRow::new(0, "ComboRow", "Target Mix Bus");
                r0.options = mixes.iter().map(|(_, n)| n.clone()).collect();
                r0.selected = mx_sel;
                rows.push(r0);

                let devs = self.device_dropdown_entries(&wc);
                let cur_dev = mix_obj
                    .map(|m| m.target_device.clone())
                    .filter(|d| !d.is_empty())
                    .unwrap_or_else(|| inst.get_str("target_device", "none"));
                let dev_sel = devs.iter().position(|(id, _)| id == &cur_dev).unwrap_or(0);
                let mut r1 = BridgeConfigRow::new(1, "ComboRow", "Physical Output Device");
                r1.subtitle = "Long-press dial or tap right badge to cycle outputs live".into();
                r1.options = devs.iter().map(|(_, n)| n.clone()).collect();
                r1.selected = dev_sel;
                r1.visible = is_sink_mix;
                rows.push(r1);

                if is_dial {
                    let mut r2 = BridgeConfigRow::new(2, "ComboRow", "UI Style");
                    r2.options = vec!["Wave (Default)".into(), "DX (Dial)".into()];
                    r2.selected = if inst.dial_style() == DialStyle::Dx { 1 } else { 0 };
                    rows.push(r2);
                } else {
                    let mut r2 = BridgeConfigRow::new(2, "ComboRow", "Key Mode");
                    r2.options = vec![
                        "Toggle Mute".into(),
                        "Push-to-Mute (PTM)".into(),
                        "Push-to-Talk (PTT)".into(),
                        "Cycle Output Device".into(),
                    ];
                    r2.selected = match inst.get_str("key_mode", "toggle").as_str() {
                        "ptm" => 1,
                        "ptt" => 2,
                        "cycle_device" => 3,
                        _ => 0,
                    };
                    rows.push(r2);
                }

                let mut r3 = BridgeConfigRow::new(3, "ComboRow", "Volume Display Format");
                r3.options = vec!["Percentage (%)".into(), "Decibels (dB)".into()];
                r3.selected = if inst.volume_format() == VolumeFormat::Db { 1 } else { 0 };
                rows.push(r3);

                if is_dial {
                    let mut r4 = BridgeConfigRow::new(4, "SwitchRow", "Live Peak Meter");
                    r4.active = inst.live_meter();
                    rows.push(r4);

                    let mut r5 = BridgeConfigRow::new(5, "SwitchRow", "Hide Type Badge");
                    r5.active = inst.hide_type_badge();
                    rows.push(r5);

                    let mut r6 = BridgeConfigRow::new(6, "ComboRow", "Dial Step Size");
                    r6.options = vec!["2% (Default)".into(), "1% (Fine)".into(), "5% (Fast)".into()];
                    r6.selected = match inst.step_size(self.config.default_step) {
                        1 => 1,
                        5.. => 2,
                        _ => 0,
                    };
                    rows.push(r6);
                }
            }

            "ChannelFXToggle" => {
                let chs = self.channel_dropdown_entries(&wc, true, None);
                let cur_ch = inst.configured_channel_id(&wc, true);
                let sel = chs.iter().position(|(id, _)| id == &cur_ch).unwrap_or(0);
                let mut r0 = BridgeConfigRow::new(0, "ComboRow", "Target Microphone / Channel");
                r0.options = chs.iter().map(|(_, n)| n.clone()).collect();
                r0.selected = sel;
                rows.push(r0);

                let mut r1 = BridgeConfigRow::new(1, "EntryRow", "Custom Title (Optional)");
                r1.text = inst.get_str("custom_title", "");
                rows.push(r1);
            }

            "ChannelEffectToggle" => {
                let chs = self.channel_dropdown_entries(&wc, true, None);
                let cur_ch = inst.configured_channel_id(&wc, true);
                let ch_sel = chs.iter().position(|(id, _)| id == &cur_ch).unwrap_or(0);
                let eff_ch = chs.get(ch_sel).map(|(id, _)| id.as_str()).unwrap_or(&cur_ch);

                let mut r0 = BridgeConfigRow::new(0, "ComboRow", "Target Microphone / Channel");
                r0.options = chs.iter().map(|(_, n)| n.clone()).collect();
                r0.selected = ch_sel;
                rows.push(r0);

                let effects = wc.available_effects(eff_ch);
                let cur_fx = inst.get_str("effect_id", "dsp_noise_suppression");
                let fx_sel = effects.iter().position(|e| e.id == cur_fx).unwrap_or(0);
                let mut r1 = BridgeConfigRow::new(1, "ComboRow", "Target Audio Effect");
                r1.options = effects
                    .iter()
                    .map(|e| {
                        if e.category.is_empty() {
                            e.label.clone()
                        } else {
                            format!("{} [{}]", e.label, e.category)
                        }
                    })
                    .collect();
                r1.selected = fx_sel;
                rows.push(r1);

                let mut r2 = BridgeConfigRow::new(2, "ComboRow", "Visual Style");
                r2.options = vec![
                    "Studio Badge (Style A)".into(),
                    "Technical Glyph (Style B)".into(),
                ];
                r2.selected = if inst.get_str("badge_style", "badge") == "hybrid" {
                    1
                } else {
                    0
                };
                rows.push(r2);

                let mut r3 = BridgeConfigRow::new(3, "ColorRow", "Glow Accent Color");
                r3.color = inst.get_str("glow_color", DEFAULT_GLOW_HEX);
                rows.push(r3);

                let mut r4 = BridgeConfigRow::new(4, "ButtonRow", "");
                r4.button_label = "Reset".into();
                r4.button_icon = "edit-undo-symbolic".into();
                r4.inline = true;
                rows.push(r4);

                let mut r5 = BridgeConfigRow::new(5, "EntryRow", "Custom Title (Optional)");
                r5.text = inst.get_str("custom_title", "");
                rows.push(r5);
            }

            "MonitorMix" => {
                if is_dial {
                    let mut r0 = BridgeConfigRow::new(0, "ComboRow", "Dial Step Size");
                    r0.options = vec!["5% (Default)".into(), "2% (Fine)".into(), "10% (Fast)".into()];
                    r0.selected = match inst.get_i32("step_size", 5) {
                        2 => 1,
                        10.. => 2,
                        _ => 0,
                    };
                    rows.push(r0);
                } else {
                    let mut r0 = BridgeConfigRow::new(0, "ComboRow", "Key Behavior");
                    r0.options = vec![
                        "Cycle 0% / 50% / 100%".into(),
                        "Reset to 50% Balanced".into(),
                        "Set 100% PC Mix".into(),
                        "Set 0% Mic Direct".into(),
                    ];
                    r0.selected = match inst.get_str("monitor_mode", "cycle").as_str() {
                        "reset50" => 1,
                        "pc100" => 2,
                        "mic0" => 3,
                        _ => 0,
                    };
                    rows.push(r0);
                }
            }

            "HardwareControl" => {
                let mut r0 = BridgeConfigRow::new(0, "ComboRow", "Hardware Function");
                r0.options = vec![
                    "48V Phantom Power".into(),
                    "Clipguard".into(),
                    "Low-Cut Filter (Off / 80Hz / 120Hz)".into(),
                    "Low-Impedance Mode".into(),
                ];
                r0.selected = match inst.get_str("hw_function", "phantom_48v").as_str() {
                    "clipguard" => 1,
                    "low_cut" => 2,
                    "low_impedance" => 3,
                    _ => 0,
                };
                rows.push(r0);

                let mut r1 = BridgeConfigRow::new(1, "EntryRow", "Custom Title (Optional)");
                r1.text = inst.get_str("custom_title", "");
                rows.push(r1);
            }

            "CompactModeToggle" => {
                let mut r0 = BridgeConfigRow::new(0, "ActionRow", "Compact Mode");
                r0.subtitle = "Press to toggle WaveController between Full and Compact views".into();
                rows.push(r0);
            }

            _ => {}
        }

        rows
    }

    fn apply_config_change(&mut self, cmd: &BridgeCommand, emitter: &HostEmitter) {
        let Some(slot) = cmd.slot.as_deref() else {
            return;
        };
        let Some(idx) = cmd.index else {
            return;
        };
        let wc = self.wc.state.read().unwrap().clone();
        let is_dial = is_dial_slot(slot);
        let Some(inst) = self.slots.get(slot).cloned() else {
            return;
        };
        let stem = action_stem(&inst.action_id).to_string();
        let mut settings = inst.settings.clone();
        let mut rebuild_rows = false;

        match stem.as_str() {
            "ChannelMaster" => match idx {
                0 => {
                    let chs = self.channel_dropdown_entries(&wc, false, None);
                    if let Some(sel) = cmd.selected.and_then(|i| chs.get(i)) {
                        settings.insert("channel_id".into(), json!(sel.0));
                        settings.insert("channel_name".into(), json!(sel.1));
                        rebuild_rows = true;
                    }
                }
                1 => {
                    if is_dial {
                        let style = if cmd.selected == Some(1) { "dx" } else { "wave" };
                        settings.insert("ui_style".into(), json!(style));
                    } else {
                        let mode = match cmd.selected.unwrap_or(0) {
                            1 => "ptm",
                            2 => "ptt",
                            3 => "link",
                            _ => "toggle",
                        };
                        settings.insert("key_mode".into(), json!(mode));
                    }
                }
                2 => {
                    let fmt = if cmd.selected == Some(1) { "db" } else { "percent" };
                    settings.insert("volume_format".into(), json!(fmt));
                }
                3 if is_dial => {
                    if let Some(a) = cmd.active {
                        settings.insert("live_meter".into(), json!(a));
                    }
                }
                3 if !is_dial => {
                    if let Some(a) = cmd.active {
                        settings.insert("game_art_background".into(), json!(a));
                    }
                }
                4 if is_dial => {
                    if let Some(a) = cmd.active {
                        settings.insert("hide_type_badge".into(), json!(a));
                    }
                }
                5 if is_dial => {
                    let step = match cmd.selected.unwrap_or(0) {
                        1 => 1,
                        2 => 5,
                        _ => 2,
                    };
                    settings.insert("step_size".into(), json!(step));
                }
                6 if is_dial => {
                    if let Some(a) = cmd.active {
                        settings.insert("game_art_background".into(), json!(a));
                    }
                }
                _ => {}
            },

            "SubMix" => match idx {
                0 => {
                    let mixes = self.mix_dropdown_entries(&wc);
                    if let Some(sel) = cmd.selected.and_then(|i| mixes.get(i)) {
                        settings.insert("mix_id".into(), json!(sel.0));
                        settings.insert("mix_name".into(), json!(sel.1));
                        // Re-filter channels for the new mix and pick valid channel if current isn't in mix
                        let chs = self.channel_dropdown_entries(&wc, false, Some(&sel.0));
                        let cur_ch = settings
                            .get("channel_id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        if !chs.iter().any(|(id, _)| id == cur_ch) {
                            if let Some((cid, cname)) = chs.first() {
                                settings.insert("channel_id".into(), json!(cid));
                                settings.insert("channel_name".into(), json!(cname));
                            }
                        }
                        rebuild_rows = true;
                    }
                }
                1 => {
                    let cur_mx = inst.configured_mix_id(&wc);
                    let chs = self.channel_dropdown_entries(&wc, false, Some(&cur_mx));
                    if let Some(sel) = cmd.selected.and_then(|i| chs.get(i)) {
                        settings.insert("channel_id".into(), json!(sel.0));
                        settings.insert("channel_name".into(), json!(sel.1));
                        rebuild_rows = true;
                    }
                }
                2 => {
                    if is_dial {
                        let style = if cmd.selected == Some(1) { "dx" } else { "wave" };
                        settings.insert("ui_style".into(), json!(style));
                    } else {
                        let mode = match cmd.selected.unwrap_or(0) {
                            1 => "ptm",
                            2 => "ptt",
                            _ => "toggle",
                        };
                        settings.insert("key_mode".into(), json!(mode));
                    }
                }
                3 => {
                    let fmt = if cmd.selected == Some(1) { "db" } else { "percent" };
                    settings.insert("volume_format".into(), json!(fmt));
                }
                4 if is_dial => {
                    if let Some(a) = cmd.active {
                        settings.insert("live_meter".into(), json!(a));
                    }
                }
                4 if !is_dial => {
                    if let Some(a) = cmd.active {
                        settings.insert("game_art_background".into(), json!(a));
                    }
                }
                5 if is_dial => {
                    if let Some(a) = cmd.active {
                        settings.insert("hide_type_badge".into(), json!(a));
                    }
                }
                6 if is_dial => {
                    let step = match cmd.selected.unwrap_or(0) {
                        1 => 1,
                        2 => 5,
                        _ => 2,
                    };
                    settings.insert("step_size".into(), json!(step));
                }
                7 if is_dial => {
                    if let Some(a) = cmd.active {
                        settings.insert("game_art_background".into(), json!(a));
                    }
                }
                _ => {}
            },

            "MixMaster" => match idx {
                0 => {
                    let mixes = self.mix_dropdown_entries(&wc);
                    if let Some(sel) = cmd.selected.and_then(|i| mixes.get(i)) {
                        settings.insert("mix_id".into(), json!(sel.0));
                        settings.insert("mix_name".into(), json!(sel.1));
                        rebuild_rows = true;
                    }
                }
                1 => {
                    let devs = self.device_dropdown_entries(&wc);
                    if let Some(sel) = cmd.selected.and_then(|i| devs.get(i)) {
                        let mx_id = inst.configured_mix_id(&wc);
                        settings.insert("target_device".into(), json!(sel.0));
                        self.wc.set_mix_target_device(&mx_id, &sel.0);
                    }
                }
                2 => {
                    if is_dial {
                        let style = if cmd.selected == Some(1) { "dx" } else { "wave" };
                        settings.insert("ui_style".into(), json!(style));
                    } else {
                        let mode = match cmd.selected.unwrap_or(0) {
                            1 => "ptm",
                            2 => "ptt",
                            3 => "cycle_device",
                            _ => "toggle",
                        };
                        settings.insert("key_mode".into(), json!(mode));
                    }
                }
                3 => {
                    let fmt = if cmd.selected == Some(1) { "db" } else { "percent" };
                    settings.insert("volume_format".into(), json!(fmt));
                }
                4 if is_dial => {
                    if let Some(a) = cmd.active {
                        settings.insert("live_meter".into(), json!(a));
                    }
                }
                5 if is_dial => {
                    if let Some(a) = cmd.active {
                        settings.insert("hide_type_badge".into(), json!(a));
                    }
                }
                6 if is_dial => {
                    let step = match cmd.selected.unwrap_or(0) {
                        1 => 1,
                        2 => 5,
                        _ => 2,
                    };
                    settings.insert("step_size".into(), json!(step));
                }
                _ => {}
            },

            "ChannelFXToggle" => match idx {
                0 => {
                    let chs = self.channel_dropdown_entries(&wc, true, None);
                    if let Some(sel) = cmd.selected.and_then(|i| chs.get(i)) {
                        settings.insert("channel_id".into(), json!(sel.0));
                        settings.insert("channel_name".into(), json!(sel.1));
                    }
                }
                1 => {
                    if let Some(t) = &cmd.text {
                        settings.insert("custom_title".into(), json!(t));
                    }
                }
                _ => {}
            },

            "ChannelEffectToggle" => match idx {
                0 => {
                    let chs = self.channel_dropdown_entries(&wc, true, None);
                    if let Some(sel) = cmd.selected.and_then(|i| chs.get(i)) {
                        settings.insert("channel_id".into(), json!(sel.0));
                        settings.insert("channel_name".into(), json!(sel.1));
                        rebuild_rows = true;
                    }
                }
                1 => {
                    let cur_ch = inst.configured_channel_id(&wc, true);
                    let effects = wc.available_effects(&cur_ch);
                    if let Some(eff) = cmd.selected.and_then(|i| effects.get(i)) {
                        settings.insert("effect_id".into(), json!(eff.id));
                        settings.insert("effect_name".into(), json!(eff.label));
                    }
                }
                2 => {
                    let style = if cmd.selected == Some(1) { "hybrid" } else { "badge" };
                    settings.insert("badge_style".into(), json!(style));
                }
                3 => {
                    if let Some(c) = &cmd.color {
                        settings.insert("glow_color".into(), json!(c));
                    }
                }
                4 => {
                    // Inline Reset Glow Color button
                    settings.insert("glow_color".into(), json!(DEFAULT_GLOW_HEX));
                    rebuild_rows = true;
                }
                5 => {
                    if let Some(t) = &cmd.text {
                        settings.insert("custom_title".into(), json!(t));
                    }
                }
                _ => {}
            },

            "MonitorMix" => {
                if idx == 0 {
                    if is_dial {
                        let step = match cmd.selected.unwrap_or(0) {
                            1 => 2,
                            2 => 10,
                            _ => 5,
                        };
                        settings.insert("step_size".into(), json!(step));
                    } else {
                        let mode = match cmd.selected.unwrap_or(0) {
                            1 => "reset50",
                            2 => "pc100",
                            3 => "mic0",
                            _ => "cycle",
                        };
                        settings.insert("monitor_mode".into(), json!(mode));
                    }
                }
            }

            "HardwareControl" => match idx {
                0 => {
                    let f = match cmd.selected.unwrap_or(0) {
                        1 => "clipguard",
                        2 => "low_cut",
                        3 => "low_impedance",
                        _ => "phantom_48v",
                    };
                    settings.insert("hw_function".into(), json!(f));
                }
                1 => {
                    if let Some(t) = &cmd.text {
                        settings.insert("custom_title".into(), json!(t));
                    }
                }
                _ => {}
            },

            _ => {}
        }

        if let Some(slot_mut) = self.slots.get_mut(slot) {
            slot_mut.settings = settings.clone();
            slot_mut.last_static_sig.clear();
        }
        emitter.set_settings(slot, settings);
        self.sync_wc_subscriptions();
        if rebuild_rows {
            if let Some(updated_inst) = self.slots.get(slot) {
                let rows = self.build_action_config_rows(slot, updated_inst);
                emitter.emit(&BridgeEvent::ActionConfigRows {
                    slot: slot.to_string(),
                    rows,
                });
            }
        }
        self.render_and_emit_slot(slot, emitter, true);
    }

    fn resolve_channel_icon(wc: &WcState, ch_id: &str) -> String {
        if let Some(c) = wc.find_channel(ch_id) {
            if c.ch_type.eq_ignore_ascii_case("virtual") {
                return if wc.is_channel_system_default(&c.id) {
                    "video-display-symbolic".into()
                } else {
                    "audio-card-symbolic".into()
                };
            }
            if !c.icon.is_empty() && c.icon != "network-offline-symbolic" {
                if (c.id.eq_ignore_ascii_case("mic") || c.id.eq_ignore_ascii_case("microphone"))
                    && c.icon == "audio-input-microphone-symbolic"
                {
                    let dev = wc.hardware.device_name.to_ascii_lowercase();
                    if dev.contains("xlr") || dev.contains("wave") {
                        return "elgato-wave-xlr-symbolic".into();
                    }
                }
                return c.icon.clone();
            }
            if let Some(apps) = wc.assigned_apps.get(&c.id) {
                if let Some(first) = apps.first() {
                    let low = first.to_ascii_lowercase();
                    for (kw, icon) in [
                        ("spotify", "spotify"),
                        ("discord", "discord"),
                        ("steam", "steam"),
                        ("firefox", "firefox"),
                        ("chrome", "chromium"),
                        ("chromium", "chromium"),
                        ("vlc", "vlc"),
                        ("obs", "obs"),
                    ] {
                        if low.contains(kw) {
                            return icon.into();
                        }
                    }
                }
            }
            if c.is_wave_hardware() {
                let dev = wc.hardware.device_name.to_ascii_lowercase();
                if dev.contains("xlr") || dev.contains("wave") {
                    return "elgato-wave-xlr-symbolic".into();
                }
                return "audio-input-microphone-symbolic".into();
            }
        }
        "audio-volume-high-symbolic".into()
    }

    fn resolve_mix_icon(wc: &WcState, mix_id: &str) -> String {
        if let Some(m) = wc.find_mix(mix_id) {
            let is_src = m.is_source_mix();
            if !m.icon.is_empty() {
                if is_src
                    && (m.icon == "audio-headphones-symbolic" || m.icon == "audio-headphones")
                {
                    return "audio-input-microphone-symbolic".into();
                }
                return m.icon.clone();
            }
            return if is_src {
                "audio-input-microphone-symbolic".into()
            } else {
                "audio-headphones-symbolic".into()
            };
        }
        "audio-headphones-symbolic".into()
    }

    fn resolve_accent_for_mix(wc: &WcState, mix_id: Option<&str>, fallback: [u8; 4]) -> [u8; 4] {
        if let Some(mid) = mix_id {
            if let Some(m) = wc.find_mix(mid) {
                if let Some(col) = parse_hex_rgba(&m.color) {
                    return col;
                }
            }
        }
        fallback
    }

    fn palette_for(wc: &WcState, accent: [u8; 4]) -> WavePalette {
        if wc.use_system_theme {
            WavePalette::system_dark(accent)
        } else {
            WavePalette::midnight(accent)
        }
    }

    fn hardware_telemetry_for_channel(wc: &WcState, ch_id: &str) -> Option<HardwareTelemetry> {
        let ch = wc.find_channel(ch_id);
        let is_wave = ch.map(|c| c.is_wave_hardware()).unwrap_or_else(|| {
            let low = ch_id.to_ascii_lowercase();
            low == "mic" || low == "microphone" || low.contains("xlr") || low.contains("wave")
        });
        if !is_wave {
            return None;
        }
        Some(HardwareTelemetry {
            is_online: wc.connected && wc.hardware.is_connected,
            phantom_48v: wc.hardware.phantom_48v,
        })
    }

    fn handle_key_event(&mut self, slot: &str, is_down: bool, emitter: &HostEmitter) {
        let Some(inst) = self.slots.get(slot).cloned() else {
            return;
        };
        let wc = self.wc.state.read().unwrap().clone();
        let stem = action_stem(&inst.action_id);

        match stem {
            "ChannelMaster" => {
                let ch_id = inst.configured_channel_id(&wc, false);
                let mode = inst.get_str("key_mode", "toggle");
                let (vol, muted) = wc.channel_master_vol(&ch_id);
                match mode.as_str() {
                    "ptm" => self.wc.set_channel_volume(&ch_id, vol, None, Some(is_down)),
                    "ptt" => self.wc.set_channel_volume(&ch_id, vol, None, Some(!is_down)),
                    "link" => {
                        if is_down {
                            self.wc.toggle_channel_link(&ch_id);
                        }
                    }
                    _ => {
                        if is_down {
                            self.wc.set_channel_volume(&ch_id, vol, None, Some(!muted));
                        }
                    }
                }
            }
            "SubMix" => {
                let ch_id = inst.configured_channel_id(&wc, false);
                let mx_id = inst.configured_mix_id(&wc);
                let mode = inst.get_str("key_mode", "toggle");
                let (vol, muted, _) = wc.submix_vol(&ch_id, &mx_id);
                match mode.as_str() {
                    "ptm" => self.wc.set_channel_volume(&ch_id, vol, Some(&mx_id), Some(is_down)),
                    "ptt" => self.wc.set_channel_volume(&ch_id, vol, Some(&mx_id), Some(!is_down)),
                    _ => {
                        if is_down {
                            self.wc.set_channel_volume(&ch_id, vol, Some(&mx_id), Some(!muted));
                        }
                    }
                }
            }
            "MixMaster" => {
                let mx_id = inst.configured_mix_id(&wc);
                let mode = inst.get_str("key_mode", "toggle");
                let (vol, muted) = wc.mix_master_vol(&mx_id);
                match mode.as_str() {
                    "ptm" => self.wc.set_mix_master_volume(&mx_id, vol, Some(is_down)),
                    "ptt" => self.wc.set_mix_master_volume(&mx_id, vol, Some(!is_down)),
                    "cycle_device" => {
                        if is_down {
                            self.wc.cycle_mix_target_device(&mx_id);
                        }
                    }
                    _ => {
                        if is_down {
                            self.wc.set_mix_master_volume(&mx_id, vol, Some(!muted));
                        }
                    }
                }
            }
            "ChannelFXToggle" if is_down => {
                let ch_id = inst.configured_channel_id(&wc, true);
                self.wc.toggle_fx(&ch_id);
            }
            "ChannelEffectToggle" if is_down => {
                let ch_id = inst.configured_channel_id(&wc, true);
                let fx_id = inst.get_str("effect_id", "dsp_noise_suppression");
                self.wc.toggle_channel_effect(&ch_id, &fx_id);
            }
            "MonitorMix" if is_down => {
                let cur = wc.hardware.monitor_mix_pct;
                let target = match inst.get_str("monitor_mode", "cycle").as_str() {
                    "reset50" => 50,
                    "pc100" => 100,
                    "mic0" => 0,
                    _ => {
                        if cur < 25 {
                            50
                        } else if cur < 75 {
                            100
                        } else {
                            0
                        }
                    }
                };
                self.wc.set_monitor_mix(target);
            }
            "HardwareControl" if is_down => {
                match inst.get_str("hw_function", "phantom_48v").as_str() {
                    "clipguard" => self.wc.toggle_clipguard(),
                    "low_cut" => self.wc.cycle_low_cut(),
                    "low_impedance" => self.wc.toggle_low_impedance(),
                    _ => self.wc.toggle_phantom_power(),
                }
            }
            "CompactModeToggle" if is_down => {
                self.wc.toggle_compact_mode();
            }
            _ => return,
        }

        if let Some(s) = self.slots.get_mut(slot) {
            s.last_static_sig.clear();
        }
        self.render_and_emit_slot(slot, emitter, true);
    }

    fn handle_dial_event(
        &mut self,
        slot: &str,
        event: &str,
        delta: i32,
        norm_x: Option<f64>,
        norm_y: Option<f64>,
        emitter: &HostEmitter,
    ) {
        let Some(inst) = self.slots.get(slot).cloned() else {
            return;
        };
        let wc = self.wc.state.read().unwrap().clone();
        let stem = action_stem(&inst.action_id);
        let now = Instant::now();

        match stem {
            "ChannelMaster" => {
                let ch_id = inst.configured_channel_id(&wc, false);
                let (vol, muted) = wc.channel_master_vol(&ch_id);
                match event {
                    "turn" => {
                        let step = inst.step_size(self.config.default_step);
                        let new_vol = (vol + delta * step).clamp(0, 100);
                        self.wc.set_channel_volume(&ch_id, new_vol, None, None);
                        if let Some(s) = self.slots.get_mut(slot) {
                            s.vu.last_adjust_at = Some(now);
                        }
                    }
                    "press" => {
                        self.wc.set_channel_volume(&ch_id, vol, None, Some(!muted));
                    }
                    "tap" => {
                        let hw = Self::hardware_telemetry_for_channel(&wc, &ch_id);
                        let nx = norm_x.unwrap_or(0.5);
                        let ny = norm_y.unwrap_or(0.5);
                        if hw.is_some() {
                            // Wave XLR stacked right column: top-right = 48V, mid-right = Volume Link
                            if nx >= 0.65 {
                                if ny <= 0.34 {
                                    self.wc.toggle_phantom_power();
                                } else if ny <= 0.68 {
                                    self.wc.toggle_channel_link(&ch_id);
                                }
                            }
                        } else {
                            // All other channels: tapping the card toggles Volume Link Across Mixes
                            self.wc.toggle_channel_link(&ch_id);
                        }
                    }
                    _ => return,
                }
            }

            "SubMix" => {
                let ch_id = inst.configured_channel_id(&wc, false);
                let mx_id = inst.configured_mix_id(&wc);
                let (vol, muted, _) = wc.submix_vol(&ch_id, &mx_id);
                match event {
                    "turn" => {
                        let step = inst.step_size(self.config.default_step);
                        let new_vol = (vol + delta * step).clamp(0, 100);
                        self.wc.set_channel_volume(&ch_id, new_vol, Some(&mx_id), None);
                        if let Some(s) = self.slots.get_mut(slot) {
                            s.vu.last_adjust_at = Some(now);
                        }
                    }
                    "press" | "tap" => {
                        self.wc.set_channel_volume(&ch_id, vol, Some(&mx_id), Some(!muted));
                    }
                    _ => return,
                }
            }

            "MixMaster" => {
                let mx_id = inst.configured_mix_id(&wc);
                let (vol, muted) = wc.mix_master_vol(&mx_id);
                let is_sink = wc.find_mix(&mx_id).map(|m| !m.is_source_mix()).unwrap_or(true);
                match event {
                    "turn" => {
                        let step = inst.step_size(self.config.default_step);
                        let new_vol = (vol + delta * step).clamp(0, 100);
                        self.wc.set_mix_master_volume(&mx_id, new_vol, None);
                        if let Some(s) = self.slots.get_mut(slot) {
                            s.vu.last_adjust_at = Some(now);
                        }
                    }
                    "press" => {
                        if is_sink {
                            if let Some(s) = self.slots.get_mut(slot) {
                                s.dial_down_at = Some(now);
                            }
                            return;
                        } else {
                            self.wc.set_mix_master_volume(&mx_id, vol, Some(!muted));
                        }
                    }
                    "release" => {
                        let held_ms = self
                            .slots
                            .get_mut(slot)
                            .and_then(|s| s.dial_down_at.take())
                            .map(|t| now.duration_since(t).as_millis());
                        if let Some(ms) = held_ms {
                            if is_sink && ms >= LONG_PRESS_MS {
                                self.wc.cycle_mix_target_device(&mx_id);
                                if let Some(s) = self.slots.get_mut(slot) {
                                    s.device_flash_until =
                                        Some((now + Duration::from_millis(1800), "Switching Output…".into()));
                                }
                            } else {
                                self.wc.set_mix_master_volume(&mx_id, vol, Some(!muted));
                            }
                        } else {
                            return;
                        }
                    }
                    "tap" => {
                        let nx = norm_x.unwrap_or(0.5);
                        if is_sink && nx >= 0.62 {
                            self.wc.cycle_mix_target_device(&mx_id);
                            if let Some(s) = self.slots.get_mut(slot) {
                                s.device_flash_until =
                                    Some((now + Duration::from_millis(1800), "Switching Output…".into()));
                            }
                        } else {
                            self.wc.set_mix_master_volume(&mx_id, vol, Some(!muted));
                        }
                    }
                    _ => return,
                }
            }

            "ChannelFXToggle" => {
                if matches!(event, "press" | "tap") {
                    let ch_id = inst.configured_channel_id(&wc, true);
                    self.wc.toggle_fx(&ch_id);
                } else {
                    return;
                }
            }

            "ChannelEffectToggle" => {
                if matches!(event, "press" | "tap") {
                    let ch_id = inst.configured_channel_id(&wc, true);
                    let fx_id = inst.get_str("effect_id", "dsp_noise_suppression");
                    self.wc.toggle_channel_effect(&ch_id, &fx_id);
                } else {
                    return;
                }
            }

            "MonitorMix" => match event {
                "turn" => {
                    let step = inst.get_i32("step_size", 5).clamp(1, 20);
                    let next = (wc.hardware.monitor_mix_pct + delta * step).clamp(0, 100);
                    self.wc.set_monitor_mix(next);
                }
                "press" | "tap" => {
                    self.wc.set_monitor_mix(50);
                }
                _ => return,
            },

            "HardwareControl" => {
                if matches!(event, "press" | "tap") {
                    match inst.get_str("hw_function", "phantom_48v").as_str() {
                        "clipguard" => self.wc.toggle_clipguard(),
                        "low_cut" => self.wc.cycle_low_cut(),
                        "low_impedance" => self.wc.toggle_low_impedance(),
                        _ => self.wc.toggle_phantom_power(),
                    }
                } else {
                    return;
                }
            }

            _ => return,
        }

        if let Some(s) = self.slots.get_mut(slot) {
            s.last_static_sig.clear();
        }
        self.render_and_emit_slot(slot, emitter, true);
    }

    fn render_slot(&mut self, slot: &str, now: Instant) -> Option<(Pixmap, String, Option<usize>, bool)> {
        let wc = self.wc.state.read().unwrap().clone();
        let is_dial = is_dial_slot(slot);
        let ballista_accent = self.ballista_accent;
        let inst = self.slots.get_mut(slot)?;
        let stem = action_stem(&inst.action_id).to_string();

        // Clear expired flash message
        if let Some((until, _)) = &inst.device_flash_until {
            if now >= *until {
                inst.device_flash_until = None;
            }
        }
        let flash_msg = inst.device_flash_until.as_ref().map(|(_, m)| m.clone());

        match stem.as_str() {
            "ChannelMaster" => {
                let ch_id = inst.configured_channel_id(&wc, false);
                let ch = wc.find_channel(&ch_id);
                let title = ch
                    .map(|c| c.display_name())
                    .unwrap_or_else(|| capitalize(&ch_id));
                let is_virtual = ch
                    .map(|c| c.ch_type.eq_ignore_ascii_case("virtual"))
                    .unwrap_or(false);
                let is_def = wc.is_channel_system_default(&ch_id);
                let subtitle = if is_virtual {
                    if is_def {
                        "System Audio Device"
                    } else {
                        "Virtual Audio Device"
                    }
                } else {
                    "Master"
                };
                let default_badge = if is_def {
                    if ch.map(|c| c.is_source()).unwrap_or(false) {
                        "Default Input"
                    } else {
                        "Default Output"
                    }
                } else {
                    ""
                };
                let (vol, muted) = wc.channel_master_vol(&ch_id);
                let icon_ident = Self::resolve_channel_icon(&wc, &ch_id);
                let hw = Self::hardware_telemetry_for_channel(&wc, &ch_id);
                let linked = wc.is_channel_linked(&ch_id);
                let accent = ballista_accent;
                let pal = Self::palette_for(&wc, accent);
                let fmt = inst.volume_format();
                let style = inst.dial_style();
                let live = inst.live_meter();
                let game_art = if inst.game_art_background() {
                    ch.and_then(|c| resolve_game_art(c, wc.enable_game_banners, !is_dial))
                } else {
                    None
                };

                let raw_peak = wc.channel_peak(&ch_id);
                inst.vu.step(raw_peak, live && wc.connected, muted, now);
                let animating = is_dial && inst.vu.is_active(now);

                let sig = format!(
                    "ch|{ch_id}|{title}|{subtitle}|{icon_ident}|{vol}|{muted}|{live}|{style:?}|{fmt:?}|{}|{linked}|{default_badge}|{hw:?}|{game_art:?}|{:?}|{}|{:.2}|{:.2}|{:.2}|{}",
                    inst.hide_type_badge(),
                    accent,
                    wc.connected,
                    inst.vu.peak_l,
                    inst.vu.peak_r,
                    inst.vu.peak_hold,
                    inst.vu.is_adjusting(now)
                );

                let pm = if is_dial {
                    render_volume_dial(&DialRenderParams {
                        style,
                        volume_format: fmt,
                        title: &title,
                        subtitle,
                        icon_ident: &icon_ident,
                        volume: vol,
                        muted,
                        live_meter: live,
                        peak_l: inst.vu.peak_l,
                        peak_r: inst.vu.peak_r,
                        peak_hold: inst.vu.peak_hold,
                        is_adjusting: inst.vu.is_adjusting(now),
                        hide_type_badge: inst.hide_type_badge(),
                        badge_kind: if is_def { BadgeKind::Output } else { BadgeKind::Channel },
                        default_badge,
                        hardware: hw,
                        link_supported: true,
                        is_linked: linked,
                        palette: pal,
                        device_flash: None,
                        game_art: game_art.as_ref(),
                    })
                } else {
                    let is_mic = ch.map(|c| c.is_source()).unwrap_or(false);
                    render_fader_key(
                        wc.connected,
                        &title,
                        subtitle,
                        &icon_ident,
                        vol,
                        muted,
                        fmt,
                        &inst.get_str("key_mode", "toggle"),
                        is_mic,
                        accent,
                        game_art.as_ref(),
                    )
                };
                let state_idx = if !is_dial {
                    Some(if muted { 1 } else { 0 })
                } else {
                    None
                };
                Some((pm, sig, state_idx, animating))
            }

            "SubMix" => {
                let ch_id = inst.configured_channel_id(&wc, false);
                let mx_id = inst.configured_mix_id(&wc);
                let ch = wc.find_channel(&ch_id);
                let mx = wc.find_mix(&mx_id);
                let title = ch
                    .map(|c| c.display_name())
                    .unwrap_or_else(|| capitalize(&ch_id));
                let subtitle = mx
                    .map(|m| m.display_name())
                    .unwrap_or_else(|| capitalize(&mx_id));
                let (vol, muted, enabled) = wc.submix_vol(&ch_id, &mx_id);
                let icon_ident = Self::resolve_channel_icon(&wc, &ch_id);
                let accent = Self::resolve_accent_for_mix(&wc, Some(&mx_id), ballista_accent);
                let pal = Self::palette_for(&wc, accent);
                let fmt = inst.volume_format();
                let style = inst.dial_style();
                let live = inst.live_meter();
                let badge = if mx.map(|m| m.is_source_mix()).unwrap_or(false) {
                    BadgeKind::Source
                } else {
                    BadgeKind::Output
                };
                let game_art = if inst.game_art_background() {
                    ch.and_then(|c| resolve_game_art(c, wc.enable_game_banners, !is_dial))
                } else {
                    None
                };

                let raw_peak = wc.submix_peak(&ch_id, &mx_id);
                inst.vu.step(raw_peak, live && wc.connected && enabled, muted, now);
                let animating = is_dial && inst.vu.is_active(now);

                let sig = format!(
                    "sub|{ch_id}|{mx_id}|{title}|{subtitle}|{icon_ident}|{vol}|{muted}|{enabled}|{live}|{style:?}|{fmt:?}|{}|{game_art:?}|{:?}|{}|{:.2}|{:.2}|{:.2}|{}",
                    inst.hide_type_badge(),
                    accent,
                    wc.connected,
                    inst.vu.peak_l,
                    inst.vu.peak_r,
                    inst.vu.peak_hold,
                    inst.vu.is_adjusting(now)
                );

                let pm = if is_dial {
                    render_volume_dial(&DialRenderParams {
                        style,
                        volume_format: fmt,
                        title: &title,
                        subtitle: &subtitle,
                        icon_ident: &icon_ident,
                        volume: vol,
                        muted,
                        live_meter: live,
                        peak_l: inst.vu.peak_l,
                        peak_r: inst.vu.peak_r,
                        peak_hold: inst.vu.peak_hold,
                        is_adjusting: inst.vu.is_adjusting(now),
                        hide_type_badge: inst.hide_type_badge(),
                        badge_kind: badge,
                        default_badge: "",
                        hardware: None,
                        link_supported: false,
                        is_linked: false,
                        palette: pal,
                        device_flash: None,
                        game_art: game_art.as_ref(),
                    })
                } else {
                    let is_mic = ch.map(|c| c.is_source()).unwrap_or(false);
                    render_fader_key(
                        wc.connected,
                        &title,
                        &subtitle,
                        &icon_ident,
                        vol,
                        muted,
                        fmt,
                        &inst.get_str("key_mode", "toggle"),
                        is_mic,
                        accent,
                        game_art.as_ref(),
                    )
                };
                let state_idx = if !is_dial {
                    Some(if muted { 1 } else { 0 })
                } else {
                    None
                };
                Some((pm, sig, state_idx, animating))
            }

            "MixMaster" => {
                let mx_id = inst.configured_mix_id(&wc);
                let mx = wc.find_mix(&mx_id);
                let title = mx
                    .map(|m| m.display_name())
                    .unwrap_or_else(|| capitalize(&mx_id));
                let is_source = mx.map(|m| m.is_source_mix()).unwrap_or(false);
                let subtitle = if is_source { "Input" } else { "Output" };
                let default_badge = if mx.map(|m| m.is_default).unwrap_or(false) {
                    if is_source {
                        "Default Input"
                    } else {
                        "Default Output"
                    }
                } else {
                    ""
                };
                let (vol, muted) = wc.mix_master_vol(&mx_id);
                let icon_ident = Self::resolve_mix_icon(&wc, &mx_id);
                let accent = Self::resolve_accent_for_mix(&wc, Some(&mx_id), ballista_accent);
                let pal = Self::palette_for(&wc, accent);
                let fmt = inst.volume_format();
                let style = inst.dial_style();
                let live = inst.live_meter();
                let badge = if is_source {
                    BadgeKind::Source
                } else {
                    BadgeKind::Output
                };

                let raw_peak = wc.mix_peak(&mx_id);
                inst.vu.step(raw_peak, live && wc.connected, muted, now);
                let animating = is_dial && (inst.vu.is_active(now) || flash_msg.is_some());

                let sig = format!(
                    "mix|{mx_id}|{title}|{subtitle}|{icon_ident}|{vol}|{muted}|{live}|{style:?}|{fmt:?}|{}|{default_badge}|{flash_msg:?}|{:?}|{}|{:.2}|{:.2}|{:.2}|{}",
                    inst.hide_type_badge(),
                    accent,
                    wc.connected,
                    inst.vu.peak_l,
                    inst.vu.peak_r,
                    inst.vu.peak_hold,
                    inst.vu.is_adjusting(now)
                );

                let pm = if is_dial {
                    render_volume_dial(&DialRenderParams {
                        style,
                        volume_format: fmt,
                        title: &title,
                        subtitle,
                        icon_ident: &icon_ident,
                        volume: vol,
                        muted,
                        live_meter: live,
                        peak_l: inst.vu.peak_l,
                        peak_r: inst.vu.peak_r,
                        peak_hold: inst.vu.peak_hold,
                        is_adjusting: inst.vu.is_adjusting(now),
                        hide_type_badge: inst.hide_type_badge(),
                        badge_kind: badge,
                        default_badge,
                        hardware: None,
                        link_supported: false,
                        is_linked: false,
                        palette: pal,
                        device_flash: flash_msg.as_deref(),
                        game_art: None,
                    })
                } else {
                    let dev_sub = mx
                        .and_then(|m| {
                            wc.output_devices
                                .iter()
                                .find(|d| d.name == m.target_device)
                                .map(|d| d.display_name.clone())
                        })
                        .unwrap_or_else(|| subtitle.to_string());
                    render_fader_key(
                        wc.connected,
                        &title,
                        &dev_sub,
                        &icon_ident,
                        vol,
                        muted,
                        fmt,
                        &inst.get_str("key_mode", "toggle"),
                        is_source,
                        accent,
                        None,
                    )
                };
                let state_idx = if !is_dial {
                    Some(if muted { 1 } else { 0 })
                } else {
                    None
                };
                Some((pm, sig, state_idx, animating))
            }

            "ChannelFXToggle" => {
                let ch_id = inst.configured_channel_id(&wc, true);
                let custom = inst.get_str("custom_title", "");
                let title = if !custom.trim().is_empty() {
                    custom.trim().to_string()
                } else if let Some(c) = wc.find_channel(&ch_id) {
                    c.display_name()
                } else if ch_id == "mic" || ch_id == "microphone" {
                    "Mic FX".into()
                } else {
                    capitalize(&ch_id)
                };
                let enabled = wc.is_fx_enabled(&ch_id);
                let accent = [145, 70, 255, 255];
                let sig = format!("fx|{ch_id}|{title}|{enabled}|{}", wc.connected);
                let pm = if is_dial {
                    render_fx_dial(wc.connected, &title, enabled, accent)
                } else {
                    render_fx_key(wc.connected, &title, enabled, accent)
                };
                let state_idx = if !is_dial {
                    Some(if enabled { 1 } else { 0 })
                } else {
                    None
                };
                Some((pm, sig, state_idx, false))
            }

            "ChannelEffectToggle" => {
                let ch_id = inst.configured_channel_id(&wc, true);
                let fx_id = inst.get_str("effect_id", "dsp_noise_suppression");
                let raw_name = inst.get_str("effect_name", "");
                let (short_title, code) = effect_metadata(&fx_id, &raw_name);
                let custom = inst.get_str("custom_title", "");
                let title = if !custom.trim().is_empty() {
                    custom.trim().to_string()
                } else {
                    short_title
                };
                let hybrid = inst.get_str("badge_style", "badge") == "hybrid";
                let glow_hex = inst.get_str("glow_color", DEFAULT_GLOW_HEX);
                let glow = parse_hex_rgba(&glow_hex).unwrap_or([145, 70, 255, 255]);
                let enabled = wc.is_effect_enabled(&ch_id, &fx_id);
                let sig = format!(
                    "eff|{ch_id}|{fx_id}|{title}|{code}|{hybrid}|{glow_hex}|{enabled}|{}",
                    wc.connected
                );
                let pm = if is_dial {
                    render_effect_dial(wc.connected, &title, &fx_id, &code, hybrid, enabled, glow)
                } else {
                    render_effect_key(wc.connected, &title, &fx_id, &code, hybrid, enabled, glow)
                };
                let state_idx = if !is_dial {
                    Some(if enabled { 1 } else { 0 })
                } else {
                    None
                };
                Some((pm, sig, state_idx, false))
            }

            "MonitorMix" => {
                let pct = wc.hardware.monitor_mix_pct;
                let accent = ballista_accent;
                let pal = Self::palette_for(&wc, accent);
                let sig = format!(
                    "mon|{pct}|{}|{}|{:?}",
                    wc.connected, wc.hardware.is_connected, accent
                );
                let pm = if is_dial {
                    render_monitor_mix_dial(wc.connected, wc.hardware.is_connected, pct, pal)
                } else {
                    render_monitor_mix_key(wc.connected, wc.hardware.is_connected, pct, accent)
                };
                Some((pm, sig, None, false))
            }

            "HardwareControl" => {
                let func = inst.get_str("hw_function", "phantom_48v");
                let custom = inst.get_str("custom_title", "");
                let (def_title, status, active, accent) = match func.as_str() {
                    "clipguard" => (
                        "Clipguard",
                        if wc.hardware.clipguard { "ACTIVE" } else { "OFF" }.to_string(),
                        wc.hardware.clipguard,
                        [74, 222, 128, 255],
                    ),
                    "low_cut" => {
                        let lc = if wc.hardware.low_cut.is_empty() {
                            "Off".to_string()
                        } else {
                            wc.hardware.low_cut.clone()
                        };
                        let on = !lc.eq_ignore_ascii_case("off");
                        ("Low-Cut", lc.to_ascii_uppercase(), on, [56, 189, 248, 255])
                    }
                    "low_impedance" => (
                        "Low-Z Mode",
                        if wc.hardware.low_impedance { "ACTIVE" } else { "OFF" }.to_string(),
                        wc.hardware.low_impedance,
                        ballista_accent,
                    ),
                    _ => (
                        "48V Phantom",
                        if wc.hardware.phantom_48v { "48V ON" } else { "OFF" }.to_string(),
                        wc.hardware.phantom_48v,
                        [245, 158, 11, 255],
                    ),
                };
                let title = if !custom.trim().is_empty() {
                    custom.trim().to_string()
                } else {
                    def_title.to_string()
                };
                let pal = Self::palette_for(&wc, accent);
                let sig = format!(
                    "hw|{func}|{title}|{status}|{active}|{}|{}",
                    wc.connected, wc.hardware.is_connected
                );
                let pm = if is_dial {
                    render_hardware_dial(
                        wc.connected,
                        wc.hardware.is_connected,
                        &title,
                        &status,
                        active,
                        accent,
                        pal,
                    )
                } else {
                    render_hardware_key(
                        wc.connected,
                        wc.hardware.is_connected,
                        &title,
                        &status,
                        active,
                        accent,
                    )
                };
                let state_idx = if !is_dial {
                    Some(if active { 1 } else { 0 })
                } else {
                    None
                };
                Some((pm, sig, state_idx, false))
            }

            "CompactModeToggle" => {
                let is_compact = wc.view_mode == "compact";
                let accent = ballista_accent;
                let sig = format!("compact|{is_compact}|{}|{:?}", wc.connected, accent);
                let pm = render_compact_mode_key(wc.connected, is_compact, accent);
                Some((pm, sig, Some(if is_compact { 1 } else { 0 }), false))
            }

            _ => None,
        }
    }

    fn render_and_emit_slot(&mut self, slot: &str, emitter: &HostEmitter, force: bool) {
        if !force && self.is_slot_sleeping(slot) {
            return;
        }
        let now = Instant::now();
        let Some((pm, sig, state_idx, animating)) = self.render_slot(slot, now) else {
            return;
        };

        let (resting_sent, prev_sig, prev_state) = match self.slots.get(slot) {
            Some(s) => (s.resting_sent, s.last_static_sig.clone(), s.last_emitted_state),
            None => return,
        };

        if !force && resting_sent && sig == prev_sig && !animating {
            return;
        }

        if let Some(s) = self.slots.get_mut(slot) {
            s.last_static_sig = sig;
        }

        if let Some(st_i) = state_idx {
            if prev_state != Some(st_i) || !resting_sent {
                if let Some(path) = write_png_atomic(&self.cache_dir, &format!("{slot}_s{st_i}"), &pm) {
                    emitter.set_media_for_state(slot, st_i, &path.to_string_lossy(), Some(1.0));
                }
                emitter.set_state(slot, st_i);
                if let Some(s) = self.slots.get_mut(slot) {
                    s.resting_sent = true;
                    s.last_emitted_state = Some(st_i);
                }
                return;
            }
        }

        if !resting_sent {
            if let Some(path) = write_png_atomic(&self.cache_dir, slot, &pm) {
                emitter.set_media(slot, &path.to_string_lossy(), Some(1.0));
                if let Some(s) = self.slots.get_mut(slot) {
                    s.resting_sent = true;
                }
            }
        } else {
            emitter.set_frame_pixmap(slot, &pm);
        }
    }

    fn render_all_slots(&mut self, emitter: &HostEmitter, force: bool) {
        let keys: Vec<String> = self.slots.keys().cloned().collect();
        for slot in keys {
            self.render_and_emit_slot(&slot, emitter, force);
        }
    }

    fn tick_live_dials(&mut self, emitter: &HostEmitter) {
        let keys: Vec<String> = self
            .slots
            .iter()
            .filter(|(slot, _)| !self.is_slot_sleeping(slot) && is_dial_slot(slot))
            .map(|(k, _)| k.clone())
            .collect();
        for slot in keys {
            self.render_and_emit_slot(&slot, emitter, false);
        }
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--generate-game-art-shot") {
        let Some(wc_img) = args.get(pos + 1).map(PathBuf::from) else {
            eprintln!("Usage: --generate-game-art-shot <wc_panel_image> <output_png>");
            std::process::exit(1);
        };
        let out_png = args
            .get(pos + 2)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("store/screenshots/03-game-art.png"));
        match generate_game_art_screenshot(&wc_img, &out_png) {
            Ok(()) => {
                println!("[Ballista WaveController] Generated game-art screenshot: {}", out_png.display());
                return;
            }
            Err(e) => {
                eprintln!("[Ballista WaveController] Game-art screenshot failed: {e}");
                std::process::exit(1);
            }
        }
    }
    if let Some(pos) = args.iter().position(|a| a == "--generate-assets") {
        let root = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        match generate_store_assets(&root) {
            Ok(()) => {
                println!("[Ballista WaveController] Generated store assets in {}", root.display());
                return;
            }
            Err(e) => {
                eprintln!("[Ballista WaveController] Asset generation failed: {e}");
                std::process::exit(1);
            }
        }
    }

    let data_dir = std::env::var("BALLISTA_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("ballista_wavecontroller_data"));
    let cache_dir = std::env::var("BALLISTA_CACHE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("ballista_wavecontroller_cache"));
    let init_accent = std::env::var("BALLISTA_ACCENT_COLOR")
        .ok()
        .and_then(|s| parse_hex_rgba(&s))
        .unwrap_or([145, 70, 255, 255]);

    let config = load_plugin_config(&data_dir);
    let state_notify = Arc::new(Notify::new());
    let wc = WcClient::start(state_notify.clone());
    wc.set_vu_fps(config.vu_fps);

    let emitter = HostEmitter::new();
    let mut st = PluginState {
        plugin_dir: std::env::var("BALLISTA_PLUGIN_DIR").ok().map(PathBuf::from),
        data_dir,
        cache_dir,
        config,
        wc,
        slots: HashMap::new(),
        sleeping_devices: HashSet::new(),
        ballista_accent: init_accent,
    };

    // Async stdin JSONL reader task
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<BridgeCommand>();
    tokio::spawn(async move {
        let mut lines = BufReader::new(tokio::io::stdin()).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(cmd) = serde_json::from_str::<BridgeCommand>(trimmed) {
                if cmd_tx.send(cmd).is_err() {
                    break;
                }
            }
        }
    });

    let mut frame_interval = tokio::time::interval(Duration::from_millis(33));
    frame_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            maybe_cmd = cmd_rx.recv() => {
                let Some(cmd) = maybe_cmd else {
                    break;
                };
                match cmd.cmd.as_str() {
                    "init_plugin" => {
                        if let Some(p) = &cmd.plugin_path {
                            st.plugin_dir = Some(PathBuf::from(p));
                        }
                        let selector_svg = PluginState::resolve_asset_svg(
                            st.plugin_dir.as_deref(),
                            "assets/wavecontroller-symbolic.svg",
                        );
                        emitter.emit(&BridgeEvent::PluginInitialized {
                            plugin_id: PLUGIN_ID.to_string(),
                            plugin_name: PLUGIN_NAME.to_string(),
                            has_settings: true,
                            selector_icon_path: selector_svg,
                            selector_icon_name: "audio-volume-high-symbolic".to_string(),
                            actions: PluginState::build_action_metas(st.plugin_dir.as_deref()),
                        });
                    }

                    "create_action" => {
                        if let (Some(slot), Some(action_id)) = (cmd.slot.clone(), cmd.action_id.clone()) {
                            let settings = cmd.settings.unwrap_or_default();
                            st.slots.insert(slot.clone(), SlotInstance::new(action_id, settings));
                            st.sync_wc_subscriptions();
                            let rows = st.build_action_config_rows(&slot, &st.slots[&slot]);
                            emitter.emit(&BridgeEvent::ActionConfigRows {
                                slot: slot.clone(),
                                rows,
                            });
                            st.render_and_emit_slot(&slot, &emitter, true);
                        }
                    }

                    "destroy_action" => {
                        if let Some(slot) = cmd.slot.as_deref() {
                            st.slots.remove(slot);
                            st.sync_wc_subscriptions();
                        }
                    }

                    "clear_all_actions" => {
                        st.slots.clear();
                        st.sync_wc_subscriptions();
                    }

                    "clear_device_actions" => {
                        if let Some(dkey) = cmd.slot.as_deref() {
                            let prefix = format!("{dkey}::");
                            st.slots.retain(|k, _| !k.starts_with(&prefix));
                            st.sync_wc_subscriptions();
                        }
                    }

                    "update_action_settings" => {
                        if let (Some(slot), Some(settings)) = (cmd.slot.as_deref(), cmd.settings) {
                            if let Some(inst) = st.slots.get_mut(slot) {
                                inst.settings = settings;
                                inst.last_static_sig.clear();
                            }
                            st.sync_wc_subscriptions();
                            st.render_and_emit_slot(slot, &emitter, true);
                        }
                    }

                    "get_action_config_rows" => {
                        if let Some(slot) = cmd.slot.as_deref() {
                            if let Some(inst) = st.slots.get(slot) {
                                let rows = st.build_action_config_rows(slot, inst);
                                emitter.emit(&BridgeEvent::ActionConfigRows {
                                    slot: slot.to_string(),
                                    rows,
                                });
                            }
                        }
                    }

                    "set_action_config_row" | "trigger_action_config_button" => {
                        st.apply_config_change(&cmd, &emitter);
                    }

                    "get_plugin_settings_rows" => {
                        emitter.emit(&BridgeEvent::PluginSettingsRows {
                            plugin_id: PLUGIN_ID.to_string(),
                            rows: st.build_plugin_settings_rows(),
                        });
                    }

                    "set_plugin_settings_row" => {
                        if let Some(idx) = cmd.index {
                            match idx {
                                0 => {
                                    st.config.vu_fps = match cmd.selected.unwrap_or(0) {
                                        1 => 24,
                                        2 => 15,
                                        _ => 30,
                                    };
                                    st.wc.set_vu_fps(st.config.vu_fps);
                                }
                                1 => {
                                    st.config.default_step = match cmd.selected.unwrap_or(1) {
                                        0 => 1,
                                        2 => 5,
                                        _ => 2,
                                    };
                                }
                                _ => {}
                            }
                            save_plugin_config(&st.data_dir, &st.config);
                            emitter.emit(&BridgeEvent::PluginSettingsRows {
                                plugin_id: PLUGIN_ID.to_string(),
                                rows: st.build_plugin_settings_rows(),
                            });
                        }
                    }

                    "trigger_plugin_settings_button" => {
                        if cmd.index == Some(2) {
                            st.wc.refresh_now();
                            emitter.emit(&BridgeEvent::PluginSettingsRows {
                                plugin_id: PLUGIN_ID.to_string(),
                                rows: st.build_plugin_settings_rows(),
                            });
                        }
                    }

                    "key_event" => {
                        if let Some(slot) = cmd.slot.as_deref() {
                            match cmd.event.as_deref() {
                                Some("down") => st.handle_key_event(slot, true, &emitter),
                                Some("up") => st.handle_key_event(slot, false, &emitter),
                                _ => {}
                            }
                        }
                    }

                    "dial_event" => {
                        if let Some(slot) = cmd.slot.as_deref() {
                            let ev = cmd.event.as_deref().unwrap_or("");
                            let delta = cmd.delta.unwrap_or(0);
                            st.handle_dial_event(slot, ev, delta, cmd.norm_x, cmd.norm_y, &emitter);
                        }
                    }

                    "device_sleep" => {
                        if let Some(dev_key) = cmd.slot.as_deref() {
                            let sleeping = cmd.sleeping.unwrap_or(false);
                            if sleeping {
                                st.sleeping_devices.insert(dev_key.to_string());
                            } else {
                                st.sleeping_devices.remove(dev_key);
                            }
                            st.sync_wc_subscriptions();
                            if !sleeping {
                                st.render_all_slots(&emitter, true);
                            }
                        }
                    }

                    "theme_changed" => {
                        if let Some(ref hex) = cmd.color {
                            if let Some(rgba) = parse_hex_rgba(hex) {
                                st.ballista_accent = rgba;
                                st.render_all_slots(&emitter, true);
                            }
                        }
                    }

                    "refresh_slot" => {
                        if let Some(slot) = cmd.slot.as_deref() {
                            if let Some(s) = st.slots.get_mut(slot) {
                                s.resting_sent = false;
                                s.last_static_sig.clear();
                                s.last_emitted_state = None;
                            }
                            st.render_and_emit_slot(slot, &emitter, true);
                        }
                    }

                    "shutdown" => break,
                    _ => {}
                }
            }

            _ = state_notify.notified() => {
                st.render_all_slots(&emitter, false);
            }

            _ = frame_interval.tick() => {
                st.tick_live_dials(&emitter);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::pixmap_to_png;
    use crate::wc_client::StereoPeak;

    #[test]
    fn all_8_actions_strictly_use_symbolic_sidebar_icons() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let metas = PluginState::build_action_metas(Some(root));
        assert_eq!(metas.len(), 8);
        for m in &metas {
            if !m.icon_path.is_empty() {
                assert!(
                    m.icon_path.ends_with("-symbolic.svg"),
                    "Action {} icon_path must be monochrome -symbolic.svg (got '{}')",
                    m.action_id,
                    m.icon_path
                );
                assert!(Path::new(&m.icon_path).is_file(), "Missing SVG: {}", m.icon_path);
            }
            assert!(
                m.icon_name.ends_with("-symbolic"),
                "Action {} must provide a Freedesktop -symbolic icon_name (got '{}')",
                m.action_id,
                m.icon_name
            );
        }
        let sel = PluginState::resolve_asset_svg(Some(root), "assets/wavecontroller-symbolic.svg");
        assert!(sel.ends_with("-symbolic.svg") && Path::new(&sel).is_file());
    }

    #[test]
    fn wave_and_dx_dials_including_default_badge_render_clean_pngs() {
        let pal = WavePalette::midnight([145, 70, 255, 255]);
        for style in [DialStyle::Wave, DialStyle::Dx] {
            for default_badge in ["", "Default Output"] {
                for muted in [false, true] {
                    let pm = render_volume_dial(&DialRenderParams {
                        style,
                        volume_format: VolumeFormat::Db,
                        title: "Desktop Audio",
                        subtitle: "System Audio Device",
                        icon_ident: "video-display-symbolic",
                        volume: 76,
                        muted,
                        live_meter: true,
                        peak_l: 0.72,
                        peak_r: 0.68,
                        peak_hold: 0.75,
                        is_adjusting: false,
                        hide_type_badge: false,
                        badge_kind: BadgeKind::Output,
                        default_badge,
                        hardware: None,
                        link_supported: true,
                        is_linked: true,
                        palette: pal,
                        device_flash: None,
                        game_art: None,
                    });
                    assert_eq!((pm.width(), pm.height()), (200, 100));
                    let png = pixmap_to_png(&pm).expect("dial png");
                    assert!(png.len() > 800 && png.len() < 30_000, "png={}B", png.len());
                }
            }
        }
    }

    #[test]
    fn all_dsp_effect_glyphs_and_keys_render_cleanly() {
        let effects = [
            "dsp_highpass",
            "dsp_noise_suppression",
            "dsp_noise_gate",
            "dsp_equalizer",
            "dsp_compressor",
            "dsp_deesser",
            "dsp_limiter",
            "urn:dragonfly:hall",
        ];
        for eff in effects {
            let (title, code) = effect_metadata(eff, "");
            for hybrid in [false, true] {
                let k = render_effect_key(true, &title, eff, &code, hybrid, true, [145, 70, 255, 255]);
                assert_eq!((k.width(), k.height()), (144, 144));
                let png = pixmap_to_png(&k).expect("effect key png");
                assert!(png.len() > 600 && png.len() < 25_000);
            }
        }
        let fx_k = render_fx_key(true, "Wave XLR", true, [145, 70, 255, 255]);
        assert!(pixmap_to_png(&fx_k).unwrap().len() > 600);

        let cm_k = render_compact_mode_key(true, true, [61, 179, 86, 255]);
        assert_eq!(cm_k.data()[(143 * 144) * 4 + 3], 0, "Bottom corner stays alpha=0");
    }

    #[test]
    fn vu_ballistics_settle_to_zero_when_silent() {
        let mut vu = DialVuAnim::default();
        let t0 = Instant::now();
        vu.step(StereoPeak { left: 0.8, right: 0.7 }, true, false, t0);
        assert!(vu.peak_l > 0.3);
        for i in 1..120 {
            let t = t0 + Duration::from_millis(i * 33 + 1500);
            vu.step(StereoPeak::default(), true, false, t);
        }
        assert!(!vu.is_active(t0 + Duration::from_secs(10)));
    }

    #[test]
    fn effect_name_shortening_matches_studio_conventions() {
        assert_eq!(
            effect_metadata("https://github.com/michaelwillis/dragonfly-reverb#hall", "Dragonfly Hall Reverb").0,
            "Hall Reverb"
        );
        assert_eq!(
            effect_metadata("https://github.com/michaelwillis/dragonfly-reverb#hall", "Dragonfly Hall Reverb").1,
            "REV"
        );
        assert_eq!(effect_metadata("dsp_noise_suppression", "").0, "AI Denoise");
        assert_eq!(effect_metadata("dsp_noise_suppression", "").1, "AI");
    }

    #[test]
    fn manifest_json_matches_runtime_actions_and_symbolic_icon_rules() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let raw = std::fs::read_to_string(root.join("manifest.json")).expect("manifest.json");
        let manifest: Value = serde_json::from_str(&raw).expect("valid json");
        assert_eq!(manifest["id"].as_str(), Some(PLUGIN_ID));
        assert_eq!(manifest["runtime"].as_str(), Some("ballista"));
        let actions = manifest["actions"].as_array().expect("actions array");
        let metas = PluginState::build_action_metas(Some(root));
        assert_eq!(actions.len(), metas.len());
        for (a, m) in actions.iter().zip(metas.iter()) {
            assert_eq!(a["id"].as_str(), Some(m.action_id.as_str()));
            let icon = a["icon"].as_str().unwrap_or("");
            assert!(
                icon.ends_with("-symbolic") || icon.ends_with("-symbolic.svg"),
                "Manifest action {} icon '{}' must be symbolic",
                m.action_id,
                icon
            );
            if icon.ends_with(".svg") {
                assert!(root.join(icon).is_file(), "Missing manifest SVG: {icon}");
            }
        }
    }
}
