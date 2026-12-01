<div align="center">

<img src="app/src-tauri/icons/sonder.svg" alt="Sonder" width="128" />

<h1>Sonder</h1>

**A local, bit-perfect PCM & DSD lossless music player with a Roon-style DSP chain and LAN streaming to your phone.**

[![Latest Release](https://img.shields.io/github/v/release/Hong-Duc-Dev-Labs/sonder?style=for-the-badge&color=389BFF)](https://github.com/Hong-Duc-Dev-Labs/sonder/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Hong-Duc-Dev-Labs/sonder/total?style=for-the-badge&color=1B49C8)](https://github.com/Hong-Duc-Dev-Labs/sonder/releases)
![Platforms](https://img.shields.io/badge/Platforms-Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-0B1A3A?style=for-the-badge)
![Bit-Perfect](https://img.shields.io/badge/Bit--Perfect-PCM%2032--bit%2F384kHz%20%C2%B7%20DSD256-111111?style=for-the-badge)

[Tiếng Việt](README.md) | [English](README.en.md)

</div>

---

Sonder is a Rust audio core in a Tauri 2 shell with a Svelte 5 (Runes) UI. Its Atmospheric
Cosmic Glass interface sits on pure black (`#000000`) with a GPU fog backdrop (`FogBackdrop`)
and a spinning record and tonearm (`VinylDisc` + `Tonearm`) on the Now Playing stage. With all
DSP and software volume off, the bytes sent to the DAC are the decoded samples, and that is
verified, not assumed.

## ✨ Key Features

**🎧 Bit-Perfect PCM & DSD**
- FLAC, ALAC (M4A), WAV, AIFF, DSF, DFF, up to **32-bit/384 kHz** and **DSD256**.
- Exclusive mode via WASAPI (Windows), CoreAudio hog mode (macOS), ALSA `hw:` (Linux), plus an opt-in Shared mode.
- DSD as DoP, native DSD (where the driver exposes it) or PCM; **PCM → DSD64/128/256** with a 5th- or 7th-order sigma-delta modulator.

**🎛️ Pro DSP Chain**
- Headroom → **SRC** (Sonder filters or Roon tables you own) → **Convolution** (WAV IR) → **32-band PEQ** → **bs2b Crossfeed** → **EBU R128 levelling** → Dither.
- **AutoEQ**: search about 8,800 headphone corrections and apply one in a click; Equalizer APO import/export.
- The Now Playing view shows the signal path stage by stage.

**🔬 Lossless Quality Check**
- Spectral cutoff, real bit depth, fake hi-res and lossy-transcode detection, FLAC MD5 check, spectrogram.
- Check a single file, an album, a playlist or the whole library; nothing is uploaded or modified.

**📚 Library & Playback**
- Gapless and equal-power crossfade, Vinyl Turntable / Cover / Stage views.
- Synced lyrics (local LRC/TTML + online), playlists with M3U/M3U8 import/export.
- Listening stats, sleep timer, always-on-top mini player, tag editor, Google Drive streaming.

**📱 Mobile Companion (`Sonder Mobile`)**
- Embedded TLS LAN server (`crates/sonder-server`) with QR pairing and mDNS discovery (`_sonder._tcp.`).
- Android app: [Hong-Duc-Dev-Labs/sonder-mobile](https://github.com/Hong-Duc-Dev-Labs/sonder-mobile) ([Download APK](https://github.com/Hong-Duc-Dev-Labs/sonder-mobile/releases)).

## ⚡ Quick Demo

The core runs without the UI through `sonder-cli`:

```sh
cargo run -p sonder-cli -- devices                                   # list devices + accepted formats
cargo run -p sonder-cli -- play ~/Music/album --pcm-to-dsd dsd128    # PCM → DSD128 on the fly
cargo run -p sonder-cli -- play ~/Music/album --verify-hash          # prove bit-perfect on a real DAC
cargo run --release -p sonder-cli -- check track.flac --json         # lossless quality report as JSON
```

Pairing Desktop ↔ Mobile:

1. In Sonder Desktop open `Settings → Mobile Streaming` and turn on library streaming (port `48210`).
2. Click **Pair Android device** to show a one-time QR code (valid 5 minutes, carries the TLS fingerprint).
3. In Sonder Mobile, scan the QR code or pick the server found via mDNS.

## 📥 Download & Install

| Platform | Package |
|---|---|
| 🪟 Windows | `.exe` / `.msi` |
| 🍎 macOS (Universal) | `.dmg` |
| 🐧 Linux | `.AppImage` / `.deb` |
| 🤖 Android (Companion) | [Sonder Mobile Releases](https://github.com/Hong-Duc-Dev-Labs/sonder-mobile/releases) |

Desktop installers are on [GitHub Releases](https://github.com/Hong-Duc-Dev-Labs/sonder/releases/latest).
The app updates itself through a minisign-signed updater (`Settings → Updates`), and only
installs after you click.

## 🛠️ Build & Verify

Needs Rust 1.98 (`rust-toolchain.toml`), Node 22 + pnpm 12 and the
[Tauri 2 prerequisites](https://tauri.app/start/prerequisites/); Linux also needs
`libasound2-dev` and WebKitGTK.

```sh
cd app && pnpm install && pnpm tauri dev     # development with hot reload
cd app && pnpm tauri build                   # installer in target/release/bundle/

cargo test --workspace                                  # includes the sonder-verify acceptance suite
cargo clippy --workspace --all-targets -- -D warnings
bash scripts/check-forbidden-files.sh
```

Hardware verification notes are in [`docs/verification.md`](docs/verification.md); the design
system is in [`DESIGN.md`](DESIGN.md).
