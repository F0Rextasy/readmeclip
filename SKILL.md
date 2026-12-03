---
name: readmeclip
description: Open-source Rust Screen Studio alternative that records Windows desktop windows with foreground-scoped shortcut telemetry and renders analytical spring-physics auto-zoom, rounded-bezel, keystroke-overlay GitHub README GIFs strictly under 5 MB with zero FFmpeg dependencies.
license: MIT
---

# readmeclip

Use `readmeclip` to record live desktop application demos and export crisp `<= 5 MB` GitHub README GIFs and peak-zoom hero stills.

## Core Commands

```bash
# 1. List visible, non-minimized capturable windows (Windows native)
readmeclip windows

# 2. One-shot shoot: record a window and immediately render a <= 5 MB README GIF
readmeclip shoot --window "Windows Terminal" --duration 6 --fps 12 \
  --theme cinema --auto-zoom 1.65 --keys --viewfinder --cursor \
  --preset github-5mb --still-out hero.png --out demo.gif

# 3. Non-destructive two-step workflow (record raw session, then re-render freely)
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

# 4. Inspect built-in presets and themes
readmeclip presets
```

## Privacy & Keystroke Capture

- `record` and `shoot` sample input on a 120 Hz thread gated to `GetForegroundWindow() == target_hwnd`.
- Only shortcuts (`Ctrl/Alt/Shift/Win + key`) and navigation/function keys (`Enter`, `Esc`, `Tab`, `Backspace`, `F1`-`F12`, arrows) are captured by default.
- Raw alphanumeric typing is **disabled by default** (pass `--record-typing` to opt in).

## Cross-Platform `events.json` Schema

On macOS and Linux (or in CI), pass any directory containing `frames/*.png` and an optional `events.json` to `readmeclip render`:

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
