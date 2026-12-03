use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::process::Command;

use anyhow::{bail, Context, Result};
use gif::{ColorOutput, DecodeOptions, DisposalMethod};
use image::{Rgba, RgbaImage};
use serde_json::Value;
use zip::ZipArchive;

use crate::capture::clean_stale_frames;
use crate::export::{ensure_ffmpeg_available, validate_ffmpeg_path};
use crate::telemetry::{sanitize_key_label, EventKind, InputEvent, SessionData, SessionMeta};

/// Safety limits for Playwright trace ZIP archives (guards against zip-bombs / DoS).
const MAX_TRACE_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
const MAX_TRACE_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
const MAX_TRACE_FRAMES: usize = 5000;

#[derive(Debug, Clone)]
pub struct TraceImportStats {
    pub frames_imported: usize,
    pub clicks: usize,
    pub moves: usize,
    pub keys: usize,
    pub navigations: usize,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

/// Import a video or GIF file into a standard `readmeclip` session (`frames/*.png` + `events.json`).
///
/// - `.gif` files are decoded 100% in pure Rust (zero `ffmpeg` required) with full disposal
///   compositing and accurate per-frame `frame_times_ms`.
/// - `.mp4`, `.webm`, `.mov`, `.mkv`, `.avi` files extract frames via injection-safe `ffmpeg`.
pub fn import_from_video(
    input_path: &Path,
    out_session_dir: &Path,
    fps_override: Option<u32>,
) -> Result<SessionData> {
    if !input_path.exists() {
        bail!("input video/GIF not found: {}", input_path.display());
    }

    let is_gif = input_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"));

    let frames_dir = out_session_dir.join("frames");
    fs::create_dir_all(&frames_dir)?;
    clean_stale_frames(&frames_dir)?;

    if is_gif {
        import_gif_pure_rust(input_path, out_session_dir, &frames_dir, fps_override)
    } else {
        import_video_via_ffmpeg(input_path, out_session_dir, &frames_dir, fps_override)
    }
}

/// Pure-Rust GIF decoder with full canvas compositing (`DisposalMethod::Keep`, `Background`,
/// `Previous`, sub-frame rects, and centisecond delay accumulation).
fn import_gif_pure_rust(
    gif_path: &Path,
    out_session_dir: &Path,
    frames_dir: &Path,
    fps_override: Option<u32>,
) -> Result<SessionData> {
    let file =
        File::open(gif_path).with_context(|| format!("failed to open {}", gif_path.display()))?;
    let mut opts = DecodeOptions::new();
    opts.set_color_output(ColorOutput::RGBA);
    let mut decoder = opts
        .read_info(file)
        .with_context(|| format!("failed to decode GIF header in {}", gif_path.display()))?;

    let screen_w = decoder.width() as u32;
    let screen_h = decoder.height() as u32;
    if screen_w == 0 || screen_h == 0 {
        bail!("GIF has invalid 0x0 dimensions: {}", gif_path.display());
    }

    let mut canvas = RgbaImage::from_pixel(screen_w, screen_h, Rgba([0, 0, 0, 255]));
    let mut prev_canvas = canvas.clone();
    let mut frame_times_ms: Vec<u64> = Vec::new();
    let mut elapsed_ms: u64 = 0;
    let mut count = 0usize;

    while let Some(frame) = decoder
        .read_next_frame()
        .with_context(|| format!("failed reading GIF frame #{}", count))?
    {
        if count >= MAX_TRACE_FRAMES {
            break;
        }
        if frame.dispose == DisposalMethod::Previous {
            prev_canvas = canvas.clone();
        }

        let left = frame.left as u32;
        let top = frame.top as u32;
        let fw = frame.width as u32;
        let fh = frame.height as u32;
        let buf = &frame.buffer;

        for fy in 0..fh {
            let dy = top + fy;
            if dy >= screen_h {
                break;
            }
            for fx in 0..fw {
                let dx = left + fx;
                if dx >= screen_w {
                    break;
                }
                let off = ((fy as usize) * (fw as usize) + (fx as usize)) * 4;
                if off + 4 <= buf.len() {
                    let a = buf[off + 3];
                    if a > 0 {
                        canvas.put_pixel(dx, dy, Rgba([buf[off], buf[off + 1], buf[off + 2], 255]));
                    }
                }
            }
        }

        let frame_path = frames_dir.join(format!("frame_{:06}.png", count));
        canvas
            .save(&frame_path)
            .with_context(|| format!("failed to save decoded frame {}", frame_path.display()))?;
        frame_times_ms.push(elapsed_ms);

        let delay_cs = (frame.delay as u64).max(2);
        elapsed_ms = elapsed_ms.saturating_add(delay_cs * 10);
        count += 1;

        match frame.dispose {
            DisposalMethod::Background => {
                for fy in 0..fh {
                    let dy = top + fy;
                    if dy >= screen_h {
                        break;
                    }
                    for fx in 0..fw {
                        let dx = left + fx;
                        if dx >= screen_w {
                            break;
                        }
                        canvas.put_pixel(dx, dy, Rgba([0, 0, 0, 255]));
                    }
                }
            }
            DisposalMethod::Previous => {
                canvas = prev_canvas.clone();
            }
            DisposalMethod::Any | DisposalMethod::Keep => {}
        }
    }

    if count == 0 {
        bail!("GIF contained 0 decodable frames: {}", gif_path.display());
    }

    let inferred_fps = fps_override.unwrap_or_else(|| infer_fps_from_times(&frame_times_ms, 12));
    let title = gif_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("gif-import")
        .to_string();

    let session = SessionData {
        meta: SessionMeta {
            fps: inferred_fps,
            width: screen_w,
            height: screen_h,
            window_title: title,
        },
        frame_times_ms,
        events: Vec::new(),
    };
    session.save(out_session_dir)?;
    Ok(session)
}

/// Extract frames from MP4/WebM/MOV video via injection-safe `ffmpeg`.
fn import_video_via_ffmpeg(
    video_path: &Path,
    out_session_dir: &Path,
    frames_dir: &Path,
    fps_override: Option<u32>,
) -> Result<SessionData> {
    let safe_in = validate_ffmpeg_path(video_path)?;
    let pattern_path = frames_dir.join("frame_%06d.png");
    let safe_out = validate_ffmpeg_path(&pattern_path)?;
    ensure_ffmpeg_available("importing non-GIF video (--from-video)")?;

    let target_fps = fps_override.unwrap_or(12).clamp(1, 60);
    let vf = format!("fps={}", target_fps);

    let output = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-i",
            &safe_in,
            "-vf",
            &vf,
            &safe_out,
        ])
        .output()
        .context("failed to invoke ffmpeg for video frame extraction")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "ffmpeg failed extracting frames from {}: {}",
            video_path.display(),
            stderr.trim()
        );
    }

    let mut extracted: Vec<_> = fs::read_dir(frames_dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        })
        .collect();
    extracted.sort();

    if extracted.is_empty() {
        bail!("ffmpeg extracted 0 frames from {}", video_path.display());
    }

    let first = image::open(&extracted[0]).with_context(|| {
        format!(
            "failed to inspect extracted frame {}",
            extracted[0].display()
        )
    })?;
    let (w, h) = (first.width(), first.height());
    let frame_times_ms: Vec<u64> = (0..extracted.len())
        .map(|i| (i as u64) * 1000 / (target_fps as u64))
        .collect();

    let title = video_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video-import")
        .to_string();

    let session = SessionData {
        meta: SessionMeta {
            fps: target_fps,
            width: w,
            height: h,
            window_title: title,
        },
        frame_times_ms,
        events: Vec::new(),
    };
    session.save(out_session_dir)?;
    Ok(session)
}

#[derive(Debug, Clone)]
struct ScreencastFrameEntry {
    timestamp_ms: f64,
    sha1: String,
    width: u32,
    height: u32,
}

#[derive(Debug, Clone)]
struct RawTraceEvent {
    timestamp_ms: f64,
    x: f32,
    y: f32,
    kind: EventKind,
    zoom: Option<f32>,
    key: Option<String>,
}

/// Normalize a Playwright key name (e.g. `"Control+k"`, `"Meta+Shift+P"`, `"ArrowDown"`)
/// into a crisp studio keystroke pill label.
pub fn format_playwright_key(raw: &str) -> Option<String> {
    let cleaned = sanitize_key_label(raw)?;
    let parts: Vec<String> = cleaned
        .split('+')
        .map(|part| {
            let p = part.trim();
            match p.to_ascii_lowercase().as_str() {
                "control" | "ctrl" => "Ctrl".to_string(),
                "meta" | "cmd" | "command" => "⌘".to_string(),
                "alt" | "option" => "⌥".to_string(),
                "shift" => "⇧".to_string(),
                "enter" | "return" => "⏎".to_string(),
                "escape" | "esc" => "Esc".to_string(),
                "backspace" => "⌫".to_string(),
                "tab" => "⇥".to_string(),
                "arrowleft" | "left" => "←".to_string(),
                "arrowright" | "right" => "→".to_string(),
                "arrowup" | "up" => "↑".to_string(),
                "arrowdown" | "down" => "↓".to_string(),
                _ if p.len() == 1 => p.to_ascii_uppercase(),
                _ => p.to_string(),
            }
        })
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" + "))
    }
}

/// Import a Playwright trace `.zip` archive (`.trace` NDJSON + `resources/*.jpeg|*.png`)
/// into a standard `readmeclip` session (`frames/*.png` + `events.json`) ready for `render`.
pub fn import_playwright_trace(
    trace_zip: &Path,
    out_session_dir: &Path,
) -> Result<TraceImportStats> {
    let file = File::open(trace_zip)
        .with_context(|| format!("failed to open Playwright trace {}", trace_zip.display()))?;
    let mut archive = ZipArchive::new(file)
        .with_context(|| format!("invalid ZIP archive: {}", trace_zip.display()))?;

    let frames_dir = out_session_dir.join("frames");
    fs::create_dir_all(&frames_dir)?;
    clean_stale_frames(&frames_dir)?;

    let mut trace_texts: Vec<String> = Vec::new();
    let mut resources: HashMap<String, Vec<u8>> = HashMap::new();
    let mut fallback_resource_names: Vec<String> = Vec::new();
    let mut total_bytes_read: u64 = 0;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let raw_name = entry.name().replace('\\', "/");
        if raw_name.contains("..") {
            continue;
        }

        let is_trace = raw_name.ends_with(".trace");
        let is_resource = raw_name.starts_with("resources/")
            || raw_name.contains("/resources/")
            || raw_name.ends_with(".jpeg")
            || raw_name.ends_with(".jpg")
            || raw_name.ends_with(".png");

        if !is_trace && !is_resource {
            continue;
        }

        if entry.size() > MAX_TRACE_ENTRY_BYTES {
            bail!(
                "trace entry `{}` exceeds safety limit ({} > {} bytes)",
                raw_name,
                entry.size(),
                MAX_TRACE_ENTRY_BYTES
            );
        }

        let mut buf = Vec::new();
        let mut limited = (&mut entry).take(MAX_TRACE_ENTRY_BYTES + 1);
        limited.read_to_end(&mut buf)?;
        if buf.len() as u64 > MAX_TRACE_ENTRY_BYTES {
            bail!(
                "trace entry `{}` exceeded decompressed byte limit",
                raw_name
            );
        }
        total_bytes_read = total_bytes_read.saturating_add(buf.len() as u64);
        if total_bytes_read > MAX_TRACE_TOTAL_BYTES {
            bail!(
                "Playwright trace archive exceeded total decompressed limit ({} bytes)",
                MAX_TRACE_TOTAL_BYTES
            );
        }

        if is_trace {
            trace_texts.push(String::from_utf8_lossy(&buf).into_owned());
        } else {
            let basename = raw_name.rsplit('/').next().unwrap_or(&raw_name).to_string();
            let stem = basename
                .strip_suffix(".jpeg")
                .or_else(|| basename.strip_suffix(".jpg"))
                .or_else(|| basename.strip_suffix(".png"))
                .unwrap_or(&basename)
                .to_string();

            if basename.ends_with(".jpeg")
                || basename.ends_with(".jpg")
                || basename.ends_with(".png")
            {
                fallback_resource_names.push(basename.clone());
            }
            resources.insert(basename.clone(), buf.clone());
            if stem != basename {
                resources.entry(stem).or_insert(buf);
            }
        }
    }

    let mut viewport_w: f32 = 1280.0;
    let mut viewport_h: f32 = 720.0;
    let mut screencast_frames: Vec<ScreencastFrameEntry> = Vec::new();
    let mut raw_events: Vec<RawTraceEvent> = Vec::new();
    let mut clicks = 0usize;
    let mut moves = 0usize;
    let mut keys = 0usize;
    let mut navigations = 0usize;
    let mut title = trace_zip
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("playwright-trace")
        .to_string();

    for trace_text in &trace_texts {
        for line in trace_text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            let ev_type = v.get("type").and_then(Value::as_str).unwrap_or("");
            match ev_type {
                "context-options" => {
                    if let Some(vp) = v.pointer("/options/viewport") {
                        if let Some(w) = vp.get("width").and_then(Value::as_f64) {
                            if w >= 16.0 {
                                viewport_w = w as f32;
                            }
                        }
                        if let Some(h) = vp.get("height").and_then(Value::as_f64) {
                            if h >= 16.0 {
                                viewport_h = h as f32;
                            }
                        }
                    }
                    if let Some(t) = v.get("title").and_then(Value::as_str) {
                        if !t.trim().is_empty() {
                            title = t.trim().to_string();
                        }
                    }
                }
                "screencast-frame" => {
                    if let Some(sha1) = v.get("sha1").and_then(Value::as_str) {
                        let ts = v.get("timestamp").and_then(Value::as_f64).unwrap_or(0.0);
                        let w = v.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
                        let h = v.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
                        if w >= 16 {
                            viewport_w = w as f32;
                        }
                        if h >= 16 {
                            viewport_h = h as f32;
                        }
                        screencast_frames.push(ScreencastFrameEntry {
                            timestamp_ms: ts,
                            sha1: sha1.to_string(),
                            width: w,
                            height: h,
                        });
                    }
                }
                "before" | "action" | "event" => {
                    let method = v
                        .get("method")
                        .and_then(Value::as_str)
                        .or_else(|| v.get("apiName").and_then(Value::as_str))
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let ts = v
                        .get("startTime")
                        .or_else(|| v.get("timestamp"))
                        .or_else(|| v.get("time"))
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);

                    let point = v
                        .get("point")
                        .or_else(|| v.pointer("/params/position"))
                        .or_else(|| v.pointer("/metadata/point"));
                    let norm_pt = point.and_then(|pt| {
                        let px = pt.get("x").and_then(Value::as_f64)?;
                        let py = pt.get("y").and_then(Value::as_f64)?;
                        Some((
                            (px as f32 / viewport_w.max(1.0)).clamp(0.0, 1.0),
                            (py as f32 / viewport_h.max(1.0)).clamp(0.0, 1.0),
                        ))
                    });

                    if method.contains("click") || method == "tap" {
                        let (nx, ny) = norm_pt.unwrap_or((0.5, 0.5));
                        raw_events.push(RawTraceEvent {
                            timestamp_ms: ts,
                            x: nx,
                            y: ny,
                            kind: EventKind::Click,
                            zoom: None,
                            key: None,
                        });
                        clicks += 1;
                    } else if method.contains("hover")
                        || method.contains("mousemove")
                        || method == "move"
                    {
                        if let Some((nx, ny)) = norm_pt {
                            raw_events.push(RawTraceEvent {
                                timestamp_ms: ts,
                                x: nx,
                                y: ny,
                                kind: EventKind::Move,
                                zoom: None,
                                key: None,
                            });
                            moves += 1;
                        }
                    } else if method.contains("press")
                        || method == "keydown"
                        || method == "keyboardpress"
                    {
                        let raw_key = v
                            .pointer("/params/key")
                            .or_else(|| v.get("key"))
                            .and_then(Value::as_str);
                        if let Some(k) = raw_key.and_then(format_playwright_key) {
                            raw_events.push(RawTraceEvent {
                                timestamp_ms: ts,
                                x: 0.5,
                                y: 0.5,
                                kind: EventKind::Key,
                                zoom: None,
                                key: Some(k),
                            });
                            keys += 1;
                        }
                    } else if method == "goto" || method.contains("navigate") {
                        raw_events.push(RawTraceEvent {
                            timestamp_ms: ts,
                            x: 0.5,
                            y: 0.5,
                            kind: EventKind::Focus,
                            zoom: Some(1.0),
                            key: None,
                        });
                        navigations += 1;
                    }
                }
                _ => {}
            }
        }
    }

    // Sort screencast frames chronologically; if no explicit screencast-frame lines exist,
    // fall back to sorted resource JPEG/PNG frames inside the zip.
    screencast_frames.sort_by(|a, b| a.timestamp_ms.total_cmp(&b.timestamp_ms));
    let mut frame_times_ms: Vec<u64> = Vec::new();
    let mut out_w: u32 = viewport_w.round().max(1.0) as u32;
    let mut out_h: u32 = viewport_h.round().max(1.0) as u32;
    let mut t0_ms: f64 = 0.0;
    let mut saved_count = 0usize;

    if !screencast_frames.is_empty() {
        t0_ms = screencast_frames[0].timestamp_ms;
        for entry in screencast_frames.iter().take(MAX_TRACE_FRAMES) {
            let key_clean = entry.sha1.rsplit('/').next().unwrap_or(&entry.sha1);
            let bytes = resources.get(key_clean).or_else(|| {
                let stem = key_clean
                    .strip_suffix(".jpeg")
                    .or_else(|| key_clean.strip_suffix(".jpg"))
                    .or_else(|| key_clean.strip_suffix(".png"))
                    .unwrap_or(key_clean);
                resources.get(stem)
            });
            let Some(img_bytes) = bytes else {
                continue;
            };
            let decoded = image::load_from_memory(img_bytes).with_context(|| {
                format!(
                    "failed to decode Playwright screencast frame `{}`",
                    entry.sha1
                )
            })?;
            let rgba = decoded.to_rgba8();
            if saved_count == 0 {
                out_w = if entry.width > 0 {
                    entry.width
                } else {
                    rgba.width()
                };
                out_h = if entry.height > 0 {
                    entry.height
                } else {
                    rgba.height()
                };
            }
            let dst = frames_dir.join(format!("frame_{:06}.png", saved_count));
            rgba.save(&dst)?;
            let rel_ms = (entry.timestamp_ms - t0_ms).max(0.0).round() as u64;
            frame_times_ms.push(rel_ms);
            saved_count += 1;
        }
    } else {
        fallback_resource_names.sort();
        for (idx, name) in fallback_resource_names
            .iter()
            .take(MAX_TRACE_FRAMES)
            .enumerate()
        {
            let Some(img_bytes) = resources.get(name) else {
                continue;
            };
            let Ok(decoded) = image::load_from_memory(img_bytes) else {
                continue;
            };
            let rgba = decoded.to_rgba8();
            if saved_count == 0 {
                out_w = rgba.width();
                out_h = rgba.height();
            }
            let dst = frames_dir.join(format!("frame_{:06}.png", saved_count));
            rgba.save(&dst)?;
            frame_times_ms.push((idx as u64) * 100);
            saved_count += 1;
        }
    }

    if saved_count == 0 {
        bail!(
            "no decodable screencast JPEG/PNG frames found in Playwright trace {}",
            trace_zip.display()
        );
    }

    // Rebase telemetry timestamps to t0_ms
    let mut events: Vec<InputEvent> = raw_events
        .into_iter()
        .map(|ev| InputEvent {
            time_ms: (ev.timestamp_ms - t0_ms).max(0.0).round() as u64,
            x: ev.x,
            y: ev.y,
            kind: ev.kind,
            zoom: ev.zoom,
            key: ev.key,
        })
        .collect();
    events.sort_by_key(|e| e.time_ms);

    let fps = infer_fps_from_times(&frame_times_ms, 10);
    let mut session = SessionData {
        meta: SessionMeta {
            fps,
            width: out_w,
            height: out_h,
            window_title: title,
        },
        frame_times_ms,
        events,
    };
    session.sanitize();
    session.save(out_session_dir)?;

    Ok(TraceImportStats {
        frames_imported: saved_count,
        clicks,
        moves,
        keys,
        navigations,
        width: out_w,
        height: out_h,
        fps,
    })
}

fn infer_fps_from_times(times_ms: &[u64], fallback: u32) -> u32 {
    if times_ms.len() < 2 {
        return fallback.clamp(1, 60);
    }
    let span = times_ms
        .last()
        .copied()
        .unwrap_or(0)
        .saturating_sub(times_ms[0]);
    if span == 0 {
        return fallback.clamp(1, 60);
    }
    let intervals = (times_ms.len() - 1) as f64;
    let avg_ms = (span as f64) / intervals;
    if avg_ms <= 0.0 {
        fallback.clamp(1, 60)
    } else {
        (1000.0 / avg_ms).round().clamp(1.0, 60.0) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::CompressionMethod;

    #[test]
    fn format_playwright_key_maps_modifiers_and_arrows() {
        assert_eq!(
            format_playwright_key("Control+k").as_deref(),
            Some("Ctrl + K")
        );
        assert_eq!(
            format_playwright_key("Meta+Shift+p").as_deref(),
            Some("⌘ + ⇧ + P")
        );
        assert_eq!(format_playwright_key("Enter").as_deref(), Some("⏎"));
        assert_eq!(format_playwright_key("ArrowDown").as_deref(), Some("↓"));
    }

    #[test]
    fn import_playwright_trace_parses_ndjson_and_jpeg_png_frames() {
        let dir =
            std::env::temp_dir().join(format!("readmeclip_trace_unit_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let zip_path = dir.join("sample-trace.zip");
        let session_dir = dir.join("session");

        // Encode 1 JPEG frame and 1 PNG frame into memory
        let img0 = image::DynamicImage::ImageRgba8(RgbaImage::from_pixel(
            320,
            200,
            Rgba([24, 28, 36, 255]),
        ));
        let mut jpeg_bytes = std::io::Cursor::new(Vec::new());
        img0.to_rgb8()
            .write_to(&mut jpeg_bytes, image::ImageFormat::Jpeg)
            .unwrap();

        let img1 = image::DynamicImage::ImageRgba8(RgbaImage::from_pixel(
            320,
            200,
            Rgba([40, 44, 58, 255]),
        ));
        let mut png_bytes = std::io::Cursor::new(Vec::new());
        img1.write_to(&mut png_bytes, image::ImageFormat::Png)
            .unwrap();

        let trace_ndjson = concat!(
            r#"{"type":"context-options","title":"Checkout Flow","options":{"viewport":{"width":320,"height":200}}}"#,
            "\n",
            r#"{"type":"screencast-frame","sha1":"frame0.jpeg","timestamp":1000.0,"width":320,"height":200}"#,
            "\n",
            r#"{"type":"before","method":"click","startTime":1150.0,"point":{"x":160,"y":100}}"#,
            "\n",
            r#"{"type":"before","method":"press","startTime":1200.0,"params":{"key":"Control+k"}}"#,
            "\n",
            r#"{"type":"before","method":"hover","startTime":1250.0,"point":{"x":224,"y":140}}"#,
            "\n",
            r#"{"type":"before","method":"goto","startTime":1300.0,"params":{"url":"https://example.com"}}"#,
            "\n",
            r#"{"type":"screencast-frame","sha1":"frame1.png","timestamp":1400.0,"width":320,"height":200}"#,
            "\n"
        );

        {
            let f = File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            zw.start_file("trace.trace", opts).unwrap();
            zw.write_all(trace_ndjson.as_bytes()).unwrap();
            zw.start_file("resources/frame0.jpeg", opts).unwrap();
            zw.write_all(&jpeg_bytes.into_inner()).unwrap();
            zw.start_file("resources/frame1.png", opts).unwrap();
            zw.write_all(&png_bytes.into_inner()).unwrap();
            zw.finish().unwrap();
        }

        let stats = import_playwright_trace(&zip_path, &session_dir).unwrap();
        assert_eq!(stats.frames_imported, 2);
        assert_eq!(stats.clicks, 1);
        assert_eq!(stats.moves, 1);
        assert_eq!(stats.keys, 1);
        assert_eq!(stats.navigations, 1);
        assert_eq!((stats.width, stats.height), (320, 200));

        assert!(session_dir.join("frames/frame_000000.png").exists());
        assert!(session_dir.join("frames/frame_000001.png").exists());

        let loaded = SessionData::load_or_default(&session_dir).unwrap();
        assert_eq!(loaded.meta.window_title, "Checkout Flow");
        assert_eq!(loaded.frame_times_ms, vec![0, 400]);
        assert_eq!(loaded.events.len(), 4);
        assert_eq!(loaded.events[0].kind, EventKind::Click);
        assert!((loaded.events[0].x - 0.5).abs() < 0.01);
        assert!((loaded.events[0].y - 0.5).abs() < 0.01);
        assert_eq!(loaded.events[1].key.as_deref(), Some("Ctrl + K"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_from_video_decodes_gif_pure_rust_without_ffmpeg() {
        use crate::export::export_gif_within_budget;
        use crate::presets::PresetName;

        let dir =
            std::env::temp_dir().join(format!("readmeclip_gif_import_unit_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Build a synthetic 4-frame delta-compressed GIF
        let mut frames = Vec::new();
        for i in 0..4u32 {
            let mut img = RgbaImage::from_pixel(160, 100, Rgba([20, 22, 28, 255]));
            for dy in 0..20 {
                for dx in 0..20 {
                    img.put_pixel(10 + i * 25 + dx, 40 + dy, Rgba([255, 90, 54, 255]));
                }
            }
            frames.push(img);
        }
        let gif_path = dir.join("source.gif");
        export_gif_within_budget(&frames, 10, PresetName::Github5mb.spec(), &gif_path).unwrap();

        let session_dir = dir.join("decoded_session");
        let imported = import_from_video(&gif_path, &session_dir, None).unwrap();
        assert_eq!(imported.frame_times_ms.len(), 4);
        assert_eq!((imported.meta.width, imported.meta.height), (160, 100));
        assert!(session_dir.join("frames/frame_000000.png").exists());
        assert!(session_dir.join("frames/frame_000003.png").exists());
        assert!(session_dir.join("events.json").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_playwright_trace_fallback_resources_and_zip_slip_safety() {
        let dir =
            std::env::temp_dir().join(format!("readmeclip_trace_fallback_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let zip_path = dir.join("fallback-trace.zip");
        let session_dir = dir.join("session");

        let img = image::DynamicImage::ImageRgba8(RgbaImage::from_pixel(
            180,
            120,
            Rgba([30, 50, 90, 255]),
        ));
        let mut png_bytes = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png_bytes, image::ImageFormat::Png)
            .unwrap();
        let raw_png = png_bytes.into_inner();

        {
            let f = File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            // Path traversal entry must be silently ignored
            zw.start_file("../escape.png", opts).unwrap();
            zw.write_all(&raw_png).unwrap();
            zw.start_file("resources/001.png", opts).unwrap();
            zw.write_all(&raw_png).unwrap();
            zw.start_file("resources/002.png", opts).unwrap();
            zw.write_all(&raw_png).unwrap();
            zw.finish().unwrap();
        }

        let stats = import_playwright_trace(&zip_path, &session_dir).unwrap();
        assert_eq!(stats.frames_imported, 2);
        assert!(!dir.join("escape.png").exists());
        assert!(session_dir.join("frames/frame_000000.png").exists());
        assert!(session_dir.join("frames/frame_000001.png").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_playwright_trace_rejects_invalid_archive() {
        let dir =
            std::env::temp_dir().join(format!("readmeclip_trace_badzip_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let bad_zip = dir.join("not-a-zip.zip");
        fs::write(&bad_zip, b"not a zip payload").unwrap();
        assert!(import_playwright_trace(&bad_zip, &dir.join("out")).is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
