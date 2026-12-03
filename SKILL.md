---
name: readmeclip
description: Open-source Rust Screen Studio alternative that records desktop windows and renders spring-physics auto-zoom, rounded-bezel, keystroke-overlay GitHub README GIFs strictly under 5 MB with zero FFmpeg dependencies.
license: MIT
---

# readmeclip

Use `readmeclip` to record live desktop application demos and export crisp `<5 MB` GitHub README GIFs and peak-zoom hero stills.

## Core Commands

```bash
# 1. List capturable windows (Windows native)
readmeclip windows

# 2. Record a window + cursor/click telemetry into a non-destructive session
readmeclip record --window "Windows Terminal" --duration 6 --fps 12 --out ./raw-session

# 3. Render with spring-physics auto-zoom, cinema backdrop, keystroke pills, and <= 5 MB budget
readmeclip render ./raw-session \
  --theme cinema \
  --auto-zoom 1.65 \
  --keys \
  --viewfinder \
  --cursor \
  --preset github-5mb \
  --still-out hero.png \
  --out demo.gif

# 4. Inspect built-in presets and themes
readmeclip presets
```

## Non-Destructive Workflow

`readmeclip record` stores raw `frames/*.png` and `events.json` separately so you can change `--theme`, `--auto-zoom`, or `--preset` (`github-5mb`, `compact-2mb`, `github-10mb`, `docs-hq`) without re-recording.
