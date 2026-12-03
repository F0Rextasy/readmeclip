# Changelog

All notable changes to `readmeclip` are documented in this file.

## [0.2.0] - 2026-12-03

### Added
- `readmeclip shoot`: one-shot live window record + render command (with optional `--keep-session`).
- `--trim <start..end>` (seconds) and `--speed <factor>` flags on `render` and `shoot`.
- `--allow-over-budget` flag for explicit opt-in when even physical minimum quality exceeds a preset byte budget.
- `--record-typing` opt-in flag on `record` and `shoot`; foreground-scoped shortcut/navigation keystroke capture (`Ctrl/Alt/Shift/Win + key`, `Enter`, `Esc`, `Tab`, `Backspace`, `F1`-`F12`, arrows) is now live on Windows gated by `GetForegroundWindow() == target_hwnd`.
- Shared cross-frame global palette + delta-transparency + tight dirty-rect bounding-box GIF encoder (`DisposalMethod::Keep`), cutting output GIF size by 4-6x with zero backdrop shimmer.
- Adaptive binary search budget solver over `(scale, stride, colors)` with atomic temp+rename output writing.
- Per-frame `frame_times_ms` recorded in `events.json` and consumed by the camera solver and GIF delay accumulator to eliminate A/V desync and stride playback drift.
- `StageCache` static backdrop + drop shadow pre-renderer (10x+ faster per-frame compositing).
- Expanded 5x7 HUD pixel font with brackets, punctuation, arrows, and modifier symbols.
- `NO_COLOR` and TTY-aware ANSI output formatting.
- `[package.metadata.binstall]`, static `x86_64-unknown-linux-musl` + `x86_64-apple-darwin` release targets, `SHA256SUMS.txt`, and GitHub build provenance attestations.
- `SECURITY.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, and issue template.

### Fixed
- **Panic 1 (`export.rs`)**: normalize all frames to canonical `(w, h)`, never clamp above `base_w/base_h`, and guard `<= u16::MAX`.
- **Panic 2 (`compositor.rs`)**: guard `draw_viewfinder_hud` on small frames (`w < 160 || h < 64`) with checked arithmetic and bounds-checked pixel writes.
- **Panic 3 (`camera.rs`)**: reject `NaN`/non-finite CLI arguments and guard `crop_rect` for `< 16px` frames.
- **Panic 4 (`camera.rs`)**: replace Euler sub-stepping with exact closed-form analytical critically-damped spring integration (O(1), unconditionally stable at any FPS including `fps = 1`).
- **RAM OOM (`main.rs`)**: stream PNG decoding and compositing in bounded batches of 16 instead of holding dual `raw_frames` + `composed` buffers in memory.
- **Sync & capture (`capture.rs`)**: decouple PNG writes onto a background channel (`frame_{:06}.png`), clean stale `frames/*.png` before recording, add Per-Monitor DPI v2 + `DWMWA_EXTENDED_FRAME_BOUNDS` + `IsIconic`/`DWMWA_CLOAKED` checks + GDI RAII drop guards + `Ctrl+C` graceful `events.json` flush.
- **Compositor polish (`compositor.rs`)**: fix `REC 00:60.0` rounding rollover (`59.96s` -> `REC 01:00.0`), fix keystroke pill vertical placement (zero bezel overlap), SDF AA corners, long-label truncation, light `Paper` theme pill styling, viewfinder corner double-blending, source alpha preservation, strict `max_width` enforcement, and `CatmullRom` resampling.
- **Camera polish (`camera.rs`)**: sort events chronologically, clamp edge dead-zone pan to `[0.5/z, 1 - 0.5/z]`, exclude `EventKind::Focus` from cursor position, pick midpoint on flat-zoom `--still-out`, and extend click ripple duration to `750 ms`.
- Lowered MSRV to Rust `1.80` (replaced `.is_multiple_of(2)` with `% 2 == 0`).

## [0.1.0] - 2026-11-30

### Added
- Initial public release with Windows PrintWindow capture, spring auto-zoom compositor, 4 studio themes, 4 export presets, and pure-Rust GIF export.
