# WaveController for Ballista

Official native Rust **WaveController** audio mixer, sub-mix, DSP effects, and Elgato Wave hardware control plugin for [Ballista](https://github.com/oparada1988/Ballista).

Communicates directly with WaveController's Unix IPC socket (`~/.config/WaveController/wavecontroller.sock`) using an asynchronous `tokio` client and zero-disk 30 FPS `tiny-skia` rendering — no Python compatibility bridge required.

## Actions Included

| Action | Surfaces | Highlights |
|---|---|---|
| **Channel** (`ChannelMaster`) | Keys, Dials, Touchscreen | Master channel fader, mute/PTM/PTT, 30 FPS stereo VU meter, Wave & DX dial styles, `Default Output`/`Default Input` badge, stacked **48V Phantom Power** + **Volume Link** touch controls on Wave XLR |
| **Sub-Mix** (`SubMix`) | Keys, Dials, Touchscreen | Independent channel send inside a specific mix bus (1:1 with WaveController matrix cells), dynamic mix-filtered channel selector, inherited mix accent color, strict zero-bleed metering |
| **Master Mix** (`MixMaster`) | Keys, Dials, Touchscreen | Mix bus master volume/mute/VU meter, physical output device selector (auto-hidden on virtual sources), long-press dial or right-zone tap to cycle output devices |
| **Toggle FX** (`ChannelFXToggle`) | Keys, Dials, Touchscreen | Master DSP & LV2 FX rack bypass toggle with glowing studio `FX` badge |
| **Effect Toggle** (`ChannelEffectToggle`) | Keys, Dials, Touchscreen | Toggle any built-in DSP effect (HPF, AI Denoise, Noise Gate, Vocal EQ, Compressor, De-Esser, Peak Limiter) or hostable LV2 plugin with Style A (Studio Badge) or Style B (Technical DSP Glyph curves) and custom neon glow color |
| **Monitor Mix** (`MonitorMix`) | Keys, Dials, Touchscreen | Elgato Wave zero-latency Mic ↔ PC headphone balance control |
| **Wave Hardware** (`HardwareControl`) | Keys, Dials, Touchscreen | Dedicated toggle/cycle for 48V Phantom Power, Clipguard, Low-Cut Filter (`Off` / `80Hz` / `120Hz`), or Low-Impedance Mode |
| **Compact Mode** (`CompactModeToggle`) | Keys | Switch WaveController between Full Mixer and Compact Mode |

## Building & Packaging

```bash
cargo test
./build-package.sh
```

To regenerate Ballista Store icons and showcase screenshots:

```bash
cargo run -- --generate-assets
```

## License

GPL-3.0-or-later — see [LICENSE](LICENSE).
