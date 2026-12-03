---
name: readmeclip
description: Open-source Rust Screen Studio alternative that captures Windows, macOS, and Linux windows/regions/screens, imports Playwright traces and GIF/video clips, and renders analytical spring-physics auto-zoom studio demos with AA SDF cursor/typography into <= 5 MB GIF, MP4, WebM, or WebP.
license: MIT
---

# readmeclip

Use `readmeclip` to record live desktop demos, convert Playwright E2E traces or existing videos/GIFs in CI, and export crisp `<= 5 MB` GitHub README GIFs, MP4/WebM/WebP clips, and peak-zoom hero stills.

## Core Commands

```bash
# 1. List visible, non-minimized capturable windows (Windows / macOS / Linux)
readmeclip windows

# 2. One-shot shoot: capture a window, region, or fullscreen and render immediately
readmeclip shoot --window "Windows Terminal" --duration 6 --fps 12 \
  --theme cinema --auto-zoom 1.65 --hide-titlebar 32 --window-chrome \
  --keys --viewfinder --cursor --preset github-5mb \
  --still-out hero.png --out demo.gif

# Region or fullscreen capture on Windows, macOS, or Linux:
readmeclip shoot --region 100,100,1280,720 --duration 5 --fps 12 --out region.gif
readmeclip shoot --fullscreen --duration 5 --fps 10 --format mp4 --out demo.mp4

# 3. Convert a Playwright trace (.zip) into an auto-zoomed README GIF in CI
readmeclip import-trace trace.zip --out ./trace-session
readmeclip render ./trace-session \
  --theme cinema --auto-zoom 1.5 --window-chrome --keys --cursor \
  --preset github-5mb --out playwright-demo.gif

# 4. Re-wrap an existing GIF (pure Rust, zero ffmpeg) or MP4/WebM (via ffmpeg)
readmeclip render --from-video raw.gif --theme paper --window-chrome --watermark --out polished.gif
readmeclip render --from-video raw.mp4 --format webp --out demo.webp

# 5. Non-destructive two-step workflow (record once, iterate on theme/zoom/trim/speed/format)
readmeclip record --window "Windows Terminal" --duration 6 --fps 12 --out ./raw-session

readmeclip render ./raw-session \
  --theme cinema \
  --auto-zoom 1.65 \
  --hide-titlebar 32 \
  --window-chrome \
  --keys \
  --viewfinder \
  --cursor \
  --trim 0.5..5.5 \
  --speed 1.25 \
  --preset github-5mb \
  --format gif \
  --still-out hero.png \
  --out demo.gif

# 6. Inspect built-in presets and themes
readmeclip presets
```

## Studio Rendering Options

- `--hide-titlebar <px>`: auto-crops the top `<px>` of each frame to strip OS window titlebars cleanly.
- `--window-chrome`: wraps the frame with a minimal 3-dot studio window chrome header bar.
- `--watermark`: opt-in subtle `recorded with readmeclip` badge in the bottom-right corner.
- `--format gif|mp4|webm|webp`: `gif` uses the pure-Rust delta-compressed encoder; `mp4`, `webm`, and `webp` invoke `ffmpeg` with flag/protocol injection protection.

## Privacy & Keystroke Capture

- On Windows, `record` and `shoot` sample input on a 120 Hz thread gated to `GetForegroundWindow() == target_hwnd` (for `--window`).
- Only shortcuts (`Ctrl/Alt/Shift/Win + key`) and navigation/function keys (`Enter`, `Esc`, `Tab`, `Backspace`, `F1`-`F12`, arrows) are captured by default.
- Raw alphanumeric typing is **disabled by default** (pass `--record-typing` to opt in).

## Cross-Platform `events.json` Schema

Pass any directory containing `frames/*.png` and an optional `events.json` to `readmeclip render`:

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

- `kind`: `"move"` | `"click"` | `"focus"` | `"key"` (`focus` zooms without moving the cursor).
- `x`, `y`: normalized window coordinates in `0.0..=1.0`.
- `frame_times_ms`: optional exact per-frame capture timestamps in ms (keeps telemetry synchronized under capture jitter).
