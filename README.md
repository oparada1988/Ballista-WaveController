<img width="987" height="347" alt="WaveController for Ballista Banner" src="assets/thumbnail.png" />

**WaveController for Ballista** (`com_oparada_BallistaWaveController`) is the official native **Rust** companion plugin connecting **[WaveController](https://github.com/oparada1988/WaveController)** to **[Ballista](https://github.com/oparada1988/Ballista)** on Linux. It communicates directly with WaveController's Unix IPC socket (`~/.config/WaveController/wavecontroller.sock`) over an asynchronous `tokio` client with zero Python compatibility bridge overhead, delivering smooth **30 FPS stereo VU meters**, **Wave & DX Stream Deck + dial cards**, **mirrored game channel artwork**, **real-time DSP/LV2 FX toggles**, and **Elgato Wave hardware controls** across every Stream Deck surface.

---

### Screenshots

#### Stream Deck + Wave Dials (30 FPS Stereo VU & Touch Controls)
<img width="900" height="506" alt="WaveController Stream Deck + Wave Dials" src="store/screenshots/01-wave-dials.png" />

#### DX Radial Dials, DSP FX Rack & Technical Effect Glyph LCD Keys
<img width="848" height="340" alt="WaveController DX Radial Dials, FX Rack & LCD Keys" src="store/screenshots/02-dx-dials-and-keys.png" />

#### Mirrored Game Channel Artwork (Dials & LCD Keys)
<img width="1280" height="720" alt="WaveController Mirrored Game Channel Artwork on Ballista Dials and Keys" src="store/screenshots/03-game-art.png" />

---

### Supported Hardware & Surfaces

WaveController for Ballista adapts automatically across both rotary-dial touchscreen decks and key-only Stream Decks:

| Device Family | Supported Surfaces | Experience |
| :--- | :---: | :--- |
| **Stream Deck + / Stream Deck + XL** | Keys, Rotary Dials, Touchscreen | Full 2× supersampled `200×100` Wave & DX dial cards with 30 FPS stereo VU meters, interactive 48V/Link touch buttons, long-press & tap output cycling, and LCD keys |
| **Stream Deck XL / MK.2 / Original / Mini / Neo** | LCD Keys (`144×144`) | Crisp 2-state fader keys (Mute / PTM / PTT / Link / Device Switch), mirrored game art key tiles, glowing DSP FX & Technical Glyph effect keys, Wave hardware toggles, and Compact Mode switch |
| **Audio Backends (via WaveController)** | PipeWire & Elgato Wave USB | Full Elgato Wave XLR / Wave hardware telemetry (48V Phantom, Clipguard, Low-Cut, Low-Z, Monitor Mix) alongside universal PipeWire USB microphones, virtual buses, and app/game channels |

---

### Features

#### 1. Native Rust Engine & Direct Unix IPC
- **Zero Python Bridge Overhead**: Compiled self-contained Rust binary (`ballista-wavecontroller`) communicating directly with `~/.config/WaveController/wavecontroller.sock` via `tokio`.
- **Zero-Disk 30 FPS Live Frame Pipeline**: Streams live VU animations directly into Ballista's volatile `SetFrame` fast-path with zero disk churn, configurable refresh rate (`30 / 24 / 15 FPS`), and automatic idle/sleep power saving when devices go to sleep (`device_sleep`).
- **Offline Config Caching & Live Accent Sync**: Pre-populates channels, mixes, and theme state from `~/.config/WaveController/config.json` (mtime-cached) and adapts live to Ballista's accent color (`theme_changed`) and WaveController's per-mix accent palette.

#### 2. Wave & DX Stream Deck + Dials with Strict Zero-Bleed Metering
- **Two Selectable Studio Dial Styles**:
  - **Wave (Default)** — Matches WaveController's horizontal Midnight/System channel card with twin L/R stereo VU bars, floating peak hold, speaker mute indicator, and `%` or `dB` readout.
  - **DX (Radial Dial)** — Broadcast rotary knob with 9-tick radial scale, green→amber→red VU arc, live 2-second white adjustment peek, and peak-hold indicator.
- **Strict Zero-Bleed Peak Contract**: Uses canonical PipeWire keys (`channel_id`, `submix_<ch>_<mix>`, `mix_<mix>`) with zero cross-channel fallback — silent or unrouted streams strictly report `0.0`.
- **Touchscreen Hardware & Bus Controls**:
  - Stacked **48V Phantom Power** + **Volume Link** touch buttons directly on Wave XLR channel dials (`ChannelMaster`).
  - **`Default Output` / `Default Input`** pills mirroring WaveController system defaults.
  - **Physical Output Device Cycling** on `MixMaster` via **long dial press** (≥ 500 ms) or **right-zone touchscreen tap**, with instant on-card feedback flash.

#### 3. Mirrored Game Channel Artwork (Dials & LCD Keys)
- **Automatic 1:1 WaveController Mirroring**: Automatically reflects WaveController's global `enable_game_banners`, per-channel `banner_enabled`, `custom_banner_path`, SteamGridDB cache, local Steam `librarycache`, and `Hide Title Overlay` toggle — zero manual asset setup required.
- **Smart Aspect & Readability Composition**:
  - When **`Hide Title Overlay`** is enabled in WaveController, displays crisp official `2.14:1` header art in clean poster mode with a smooth bottom scrim behind the stereo VU meter (plus a frosted top-right mix pill on `SubMix` dials).
  - When **`Hide Title Overlay`** is disabled, selects textless high-res hero artwork with shadow-protected titles so text never collides with baked-in game logos.
- **Zero 30 FPS Overhead**: Pre-baked rounded and scrimmed backdrops are cached in memory per `(file, mtime, style, mute)` so live stereo VU animation stays effortless at 30 FPS.

#### 4. Real-Time DSP FX Rack & Individual Effect Toggles
- **Master FX Rack Toggle (`ChannelFXToggle`)**: Enable or bypass the entire microphone/input DSP & LV2 chain with a glowing studio `FX` badge on both keys and dials.
- **Per-Effect DSP & LV2 Toggles (`ChannelEffectToggle`)**: Individually toggle built-in processors (**High-Pass Filter**, **AI Noise Suppression / RNNoise**, **Noise Gate**, **Vocal EQ**, **Compressor**, **De-Esser**, **Peak Limiter**) and hostable external **LV2** plugins with:
  - **Style A (Studio Badge)** — Luminous studio code pill (`HPF`, `AI`, `GATE`, `EQ`, `COMP`, `DE-ESS`, `LIMIT`, `REV`, `DLY`).
  - **Style B (Technical DSP Glyph)** — Vector audio transfer/EQ response curves paired with studio code labels.
  - **Custom Neon Glow Accent** with native color picker and inline **Reset** button.

#### 5. Native Elgato Wave Hardware & Compact Mode Controls
- **Monitor Mix (`MonitorMix`)**: Smooth rotary or stepped key control for zero-latency hardware **Mic ↔ PC** headphone balance (`0%–100%`).
- **Wave Hardware (`HardwareControl`)**: Dedicated key or dial toggle/cycler for **48V Phantom Power**, **Clipguard**, **Low-Cut Filter** (`Off` / `80Hz` / `120Hz`), and **Low-Impedance Mode**.
- **Compact Mode (`CompactModeToggle`)**: One-press switching between WaveController's **Full Mixer** and **Compact Mode**.

#### 6. Complete Actions Reference

| Action | Surfaces | Highlights |
| :--- | :---: | :--- |
| **Channel** (`ChannelMaster`) | Keys, Dials, Touchscreen | Master channel fader, Mute/PTM/PTT/Link key modes, 30 FPS stereo VU, Wave & DX styles, mirrored game art, `Default Output`/`Default Input` badge, stacked **48V** + **Link** touch buttons |
| **Sub-Mix** (`SubMix`) | Keys, Dials, Touchscreen | Independent channel send inside a specific mix bus (1:1 with WaveController matrix cells), dynamic mix-filtered channel list, inherited mix accent color, mirrored game art |
| **Master Mix** (`MixMaster`) | Keys, Dials, Touchscreen | Mix bus master fader, mute, stereo VU meter, physical output device selector (auto-hidden on virtual sources), long-press or right-zone tap device cycling |
| **Toggle FX** (`ChannelFXToggle`) | Keys, Dials, Touchscreen | Master DSP & LV2 FX rack bypass toggle with glowing studio `FX` badge |
| **Effect Toggle** (`ChannelEffectToggle`) | Keys, Dials, Touchscreen | Individual DSP/LV2 effect toggle with Studio Badge (Style A) or Technical DSP Glyph (Style B) and custom neon glow color |
| **Monitor Mix** (`MonitorMix`) | Keys, Dials, Touchscreen | Elgato Wave hardware Mic ↔ PC zero-latency headphone balance control |
| **Wave Hardware** (`HardwareControl`) | Keys, Dials, Touchscreen | Toggle or cycle 48V Phantom Power, Clipguard, Low-Cut Filter (`Off` / `80Hz` / `120Hz`), or Low-Impedance Mode |
| **Compact Mode** (`CompactModeToggle`) | Keys | Switch WaveController between Full Mixer and Compact Mode |

---

### Requirements & Installation

#### Requirements
- **[Ballista](https://github.com/oparada1988/Ballista)** (`>= 0.1.0`)
- **[WaveController](https://github.com/oparada1988/WaveController)** running (`wavecontroller.service` or desktop app)

#### 1. Install via Ballista Store (Recommended)
1. Open **Ballista** and click **Ballista Store**.
2. Search for **WaveController** (under **Audio** or **Spotlight**) and click **Install**.
3. Drag any **WaveController** action onto your Stream Deck keys or rotary dials — channels, mixes, DSP effects, and game artwork sync automatically with zero manual configuration.

#### 2. Build & Package from Source
Requires a standard **Rust** toolchain (`cargo`):

```bash
git clone https://github.com/oparada1988/Ballista-WaveController.git
cd Ballista-WaveController
cargo test
./build-package.sh
```

This creates a ready-to-sideload archive at `dist/Ballista-WaveController-v<version>-linux-x86_64.zip` which can be installed via **Ballista Store → Install Local**.

To regenerate the 2×2 Wave dials and DX showcase screenshots:

```bash
cargo run -- --generate-assets
```

---

### Ecosystem & Links

- [**WaveController**](https://github.com/oparada1988/WaveController) — Native Linux multi-track PipeWire audio mixer, DSP/VST3/LV2 rack, and Elgato Wave hardware controller.
- [**Ballista**](https://github.com/oparada1988/Ballista) — Native Rust Linux Stream Deck studio supporting all 17 Elgato USB Product IDs and Elgato Network Dock.
- [**Ballista Market**](https://github.com/oparada1988/Ballista-Market) — Official Ballista plugin catalog and Native Rust Plugin Developer Guide.
- [**Community Discord**](https://discord.gg/KJZVZvxSDE) — Support, feature requests, and testing.
- [**License**](LICENSE) — Licensed under the GNU General Public License v3.0 or later (`GPL-3.0-or-later`).
