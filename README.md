<p align="center">
  <img src="assets/logo.svg" alt="readmeclip Cinema Viewfinder logo" width="248" />
</p>

<p align="center">
  <strong>Screen Studio costs $229 and is macOS-only. Record crisp auto-zoom GitHub README demos in Rust for $0.</strong><br/>
  798 KB pure-Rust binary with spring-physics auto-zoom, rounded studio bezels, drop shadows, cursor ripples, keystroke pills, and an adaptive <code>&lt;= 5 MB</code> GIF budget solver (zero FFmpeg required).
</p>

<p align="center">
  <a href="https://github.com/F0Rextasy/readmeclip/actions/workflows/ci.yml"><img src="https://github.com/F0Rextasy/readmeclip/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://crates.io/crates/readmeclip"><img src="https://img.shields.io/crates/v/readmeclip.svg" alt="crates.io" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-yellow.svg" alt="License: MIT" /></a>
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/Rust-1.87%2B-orange?logo=rust" alt="Rust 1.87+" /></a>
  <a href="https://t.me/BigBull_App"><img src="https://img.shields.io/badge/Telegram-Community-26A5E4?logo=telegram&logoColor=white" alt="Telegram Community" /></a>
  <a href="https://kreosus.com/f0rextasy"><img src="https://img.shields.io/badge/Kreosus-Support-E91E63" alt="Support on Kreosus" /></a>
</p>

---

## Director's Cut (Dogfooded: Recorded & Rendered by `readmeclip` Itself)

Recorded live on Windows via `readmeclip record --window` and rendered in **3.6 seconds** (`2.58 MB` · `960x564` · `36 frames @ 10 fps` · `--theme cinema --auto-zoom 1.65 --keys --viewfinder --cursor --preset github-5mb`):

<p align="center">
  <img src="assets/demo.gif" alt="Dogfooded auto-zoom studio GIF recorded and rendered by readmeclip.exe" width="100%" />
</p>

<details>
<summary>View peak-zoom 1.65x still frame (<code>--still-out hero-cinema.png</code>)</summary>
<p align="center">
  <img src="assets/hero-cinema.png" alt="Peak-zoom 1.65x studio frame rendered by readmeclip.exe" width="100%" />
</p>
</details>

## Why `readmeclip`?

| Feature | Screen Studio | OBS Studio | `readmeclip` (`v0.1.0`) |
|---|---|---|---|
| Price & License | `$229` proprietary | Free (GPL) | **$0 (MIT Open Source)** |
| Binary Footprint | ~250 MB app | ~140 MB install | **798 KB (0.78 MB) static Rust** |
| Spring-Physics Auto-Zoom | Yes | No | **Yes (critically-damped 2nd-order spring)** |
| Keystroke Pill & Click Ripple | Yes | Plugin required | **Built-in (zero system font deps)** |
| Adaptive `<= 5 MB` GitHub GIF Solver | Manual export | Requires `ffmpeg` | **Built-in pure-Rust budget solver (0 FFmpeg)** |
| Non-Destructive Re-Render | GUI timeline | Must re-record | **Yes (`frames/*.png` + `events.json`)** |
| Platform Support | macOS only | Win / macOS / Linux | **Win native capture · Cross-OS studio renderer** |

## Timecode Pipeline Architecture

<p align="center">
  <img src="assets/architecture.svg" alt="readmeclip timecode pipeline: capture to spring camera to parallel compositor to <=5 MB GIF budget solver" width="100%" />
</p>

## Built-In Presets & Themes (`readmeclip presets`)

| Preset | Strict Byte Budget | Max Width | Best For |
|---|---:|---:|---|
| `github-5mb` | `<= 5.0 MB` | `960px` | GitHub README hero GIFs (default) |
| `compact-2mb` | `<= 2.0 MB` | `800px` | Fast-loading docs & PR comments |
| `github-10mb` | `<= 10.0 MB` | `1120px` | Larger GitHub README walkthroughs |
| `docs-hq` | `<= 15.0 MB` | `1280px` | High-detail landing page demos |

**Studio Themes (`--theme`):** `cinema` (graphite + coral `#FF5A36`), `carbon` (deep slate + cyan), `paper` (warm light editorial), `coral` (bold launch-day vermilion).

## Install

```bash
# Install from crates.io (Rust 1.87+)
cargo install readmeclip

# Optional: install the companion agent skill (Claude Code, Codex, Cursor, Antigravity)
npx skills add F0Rextasy/readmeclip

# Prebuilt binaries for Windows, macOS, and Linux:
# https://github.com/F0Rextasy/readmeclip/releases
```

## Quick Start

```bash
# 1. List visible capturable desktop windows (Windows)
readmeclip windows

# 2. Record a live window + cursor/click telemetry into a non-destructive session
readmeclip record --window "Windows Terminal" --duration 6 --fps 12 --out ./raw-session

# 3. Render an auto-zoom cinema GIF guaranteed <= 5 MB + peak-zoom PNG hero still
readmeclip render ./raw-session \
  --theme cinema \
  --auto-zoom 1.65 \
  --keys \
  --viewfinder \
  --cursor \
  --preset github-5mb \
  --still-out hero.png \
  --out demo.gif
```

## Who is this NOT for?

- If you need a full multi-track audio/video timeline editor with webcam picture-in-picture and voiceovers, use Premiere, DaVinci Resolve, or Screen Studio. `readmeclip` is intentionally a 798 KB single-purpose README demo studio.
- On macOS and Linux, `readmeclip render` works out of the box on any PNG frame session (`frames/*.png` + `events.json`); native live window capture is currently Windows-first (macOS ScreenCaptureKit and Linux PipeWire are planned for v0.2).

## Community & Support

- **Telegram Community:** https://t.me/BigBull_App
- **Support on Kreosus:** https://kreosus.com/f0rextasy
- **Issues & Feature Requests:** https://github.com/F0Rextasy/readmeclip/issues

## Star History

<a href="https://star-history.com/#F0Rextasy/readmeclip&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=F0Rextasy/readmeclip&type=Date&theme=dark" />
    <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=F0Rextasy/readmeclip&type=Date" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=F0Rextasy/readmeclip&type=Date" />
  </picture>
</a>

## License

MIT © 2026 F0Rextasy.
