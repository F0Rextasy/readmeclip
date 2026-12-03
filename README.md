<p align="center">
  <img src="https://raw.githubusercontent.com/F0Rextasy/readmeclip/main/assets/logo.svg" alt="readmeclip Cinema Viewfinder logo" width="248" />
</p>

<p align="center">
  <strong>Screen Studio costs $229 and is macOS-only. Record crisp auto-zoom GitHub README demos in Rust for $0.</strong><br/>
  908 KB pure-Rust binary with analytical spring-physics auto-zoom, rounded studio bezels, drop shadows, cursor ripples, foreground-scoped keystroke pills, and a delta-compressed <code>&lt;= 5 MB</code> GIF budget solver (zero FFmpeg required).
</p>

<p align="center">
  <a href="https://github.com/F0Rextasy/readmeclip/actions/workflows/ci.yml"><img src="https://github.com/F0Rextasy/readmeclip/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://crates.io/crates/readmeclip"><img src="https://img.shields.io/crates/v/readmeclip.svg" alt="crates.io" /></a>
  <a href="https://github.com/F0Rextasy/readmeclip/blob/main/LICENSE"><img src="https://img.shields.io/badge/License-MIT-yellow.svg" alt="License: MIT" /></a>
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/Rust-1.80%2B-orange?logo=rust" alt="Rust 1.80+" /></a>
  <a href="https://t.me/BigBull_App"><img src="https://img.shields.io/badge/Telegram-Community-26A5E4?logo=telegram&logoColor=white" alt="Telegram Community" /></a>
  <a href="https://kreosus.com/f0rextasy"><img src="https://img.shields.io/badge/Kreosus-Support-E91E63" alt="Support on Kreosus" /></a>
</p>

---

## Director's Cut (Dogfooded Studio Output)

Rendered by `readmeclip.exe` (`--theme cinema --auto-zoom 1.12 --keys --viewfinder --cursor --preset github-5mb`):

<p align="center">
  <img src="https://raw.githubusercontent.com/F0Rextasy/readmeclip/main/assets/demo.gif" alt="Auto-zoom studio GIF rendered by readmeclip.exe" width="100%" />
</p>

<details>
<summary>View peak-zoom 1.12x still frame (<code>--still-out hero-cinema.png</code>)</summary>
<p align="center">
  <img src="https://raw.githubusercontent.com/F0Rextasy/readmeclip/main/assets/hero-cinema.png" alt="Peak-zoom 1.12x studio frame rendered by readmeclip.exe" width="100%" />
</p>
</details>

## Why `readmeclip`?

| Feature | Screen Studio | OBS Studio | `readmeclip` (`v0.2.0`) |
|---|---|---|---|
| Price & License | `$229` proprietary | Free (GPL) | **$0 (MIT Open Source)** |
| Binary Footprint | ~250 MB app | ~140 MB install | **908 KB (0.91 MB) static Rust** |
| Spring-Physics Auto-Zoom | Yes | No | **Yes (exact analytical critically-damped spring, stable at any FPS)** |
| Keystroke Pill & Click Ripple | Yes | Plugin required | **Built-in (foreground-scoped shortcuts + navigation keys, zero font deps)** |
| Adaptive `<= 5 MB` GitHub GIF Solver | Manual export | Requires `ffmpeg` | **Shared global palette + delta dirty-rect + binary-search budget solver** |
| Memory Footprint | High | High | **Bounded-batch streaming compositor (`< 150 MB` RAM on long clips)** |
| Non-Destructive Re-Render | GUI timeline | Must re-record | **Yes (`frames/*.png` + `events.json` with `--trim` & `--speed`)** |
| Platform Support | macOS only | Win / macOS / Linux | **Windows native capture · Cross-OS studio renderer (Win/macOS/Linux)** |

## Timecode Pipeline Architecture

<p align="center">
  <img src="https://raw.githubusercontent.com/F0Rextasy/readmeclip/main/assets/architecture.svg" alt="readmeclip timecode pipeline: capture to analytical spring camera to cached compositor to delta-compressed <=5 MB GIF solver" width="100%" />
</p>

## Built-In Presets & Themes (`readmeclip presets`)

| Preset | Strict Byte Budget | Max Width | Best For |
|---|---:|---:|---|
| `github-5mb` | `<= 5.0 MB` | `960px` | GitHub README hero GIFs (default) |
| `compact-2mb` | `<= 2.0 MB` | `800px` | Fast-loading docs & PR comments |
| `github-10mb` | `<= 10.0 MB` | `1120px` | Larger GitHub README walkthroughs |
| `docs-hq` | `<= 15.0 MB` | `1280px` | High-detail landing page demos |

**Studio Themes (`--theme`):** `cinema` (graphite + coral `#FF5A36`), `carbon` (deep slate + cyan), `paper` (warm light editorial with light-mode keystroke pill), `coral` (bold launch-day vermilion).

## Install

```bash
# Install from crates.io (Rust 1.80+)
cargo install readmeclip

# Or install a prebuilt binary directly with cargo-binstall
cargo binstall readmeclip

# Optional: install the companion agent skill (Claude Code, Codex, Cursor, Antigravity)
npx skills add F0Rextasy/readmeclip

# Prebuilt binaries + SHA256SUMS for Windows, macOS (ARM64 + x64), and Linux (musl + gnu):
# https://github.com/F0Rextasy/readmeclip/releases
```

## Quick Start

```bash
# 1. List visible, non-minimized desktop windows (Windows)
readmeclip windows

# 2. One-shot shoot: record and immediately render a <= 5 MB README GIF
readmeclip shoot --window "Windows Terminal" --duration 6 --fps 12 \
  --theme cinema --auto-zoom 1.65 --keys --viewfinder --cursor \
  --preset github-5mb --still-out hero.png --out demo.gif

# 3. Non-destructive two-step workflow (record once, iterate on theme/zoom/trim/speed)
readmeclip record --window "Windows Terminal" --duration 6 --fps 12 --out ./raw-session

readmeclip render ./raw-session \
  --theme cinema \
  --auto-zoom 1.65 \
  --keys \
  --viewfinder \
  --cursor \
  --trim 0.5..5.5 \
  --speed 1.25 \
  --preset github-5mb \
  --still-out hero.png \
  --out demo.gif
```

### Privacy-First Keystroke Capture

During `readmeclip record` / `readmeclip shoot` on Windows, a dedicated 120 Hz input thread samples mouse clicks and keystrokes **only while the target window is focused** (`GetForegroundWindow() == target_hwnd`). By default, only shortcuts (`Ctrl/Alt/Shift/Win + key`) and navigation/function keys (`Enter`, `Esc`, `Tab`, `Backspace`, `F1`-`F12`, arrows) are captured. Raw alphanumeric typing is **never recorded** unless you explicitly pass `--record-typing`.

## Cross-Platform `events.json` Schema

On macOS, Linux, or CI pipelines, feed any directory containing `frames/*.png` (sorted numerically) and an optional `events.json` into `readmeclip render`:

```json
{
  "meta": {
    "fps": 12,
    "width": 1280,
    "height": 720,
    "window_title": "Terminal"
  },
  "frame_times_ms": [0, 83, 167, 250],
  "events": [
    { "time_ms": 120, "x": 0.42, "y": 0.58, "kind": "click", "zoom": 1.65 },
    { "time_ms": 150, "x": 0.50, "y": 0.50, "kind": "key", "key": "Ctrl + K" },
    { "time_ms": 400, "x": 0.60, "y": 0.48, "kind": "move" },
    { "time_ms": 900, "x": 0.30, "y": 0.35, "kind": "focus", "zoom": 1.5 }
  ]
}
```

- `frame_times_ms`: optional per-frame capture timestamps in milliseconds (prevents A/V telemetry drift under capture jitter).
- `events[].kind`: `"move"` | `"click"` | `"focus"` | `"key"` (`focus` triggers zoom without moving the cursor).
- `events[].x`, `events[].y`: normalized coordinates in `0.0..=1.0`.
- `events.json` is strictly validated (capped at `16 MB`, keystroke labels sanitized and capped at `64` chars).

## Who is this NOT for?

- If you need a full multi-track audio/video timeline editor with webcam picture-in-picture and voiceovers, use Premiere, DaVinci Resolve, or Screen Studio. `readmeclip` is intentionally a 908 KB single-purpose README demo studio.
- On macOS and Linux, `readmeclip render` works out of the box on any PNG frame session (`frames/*.png` + `events.json`); native live window capture (`record` / `shoot`) is currently Windows-only (Win32 `PrintWindow` + DWM + Per-Monitor DPI v2).

## More Lightweight Tools by F0Rextasy

| Project | What it does |
|---|---|
| [`bigbullui`](https://github.com/F0Rextasy/bigbullui) | 634 editorial React + Tailwind UI components with zero runtime dependencies and local MCP catalog |
| [`mcpdiet`](https://github.com/F0Rextasy/mcpdiet) | Audit and shrink MCP tool schema token bloat by 80%+ before turn 1 |
| [`hudpill`](https://github.com/F0Rextasy/hudpill) | 704 KB floating desktop status pill and SSH-friendly HUD for AI coding agents |
| [`slopgate`](https://github.com/F0Rextasy/slopgate) | Fast Rust diff gate and Claude Code hook that blocks AI code slop and leaked secrets |
| [`shellveil`](https://github.com/F0Rextasy/shellveil) | Zero-trust secret vault and outbound proxy that keeps real API keys out of agent context |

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
