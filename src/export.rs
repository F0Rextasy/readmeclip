use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};
use clap::ValueEnum;
use color_quant::NeuQuant;
use gif::{DisposalMethod, Encoder, Frame, Repeat};
use image::imageops::{resize, FilterType};
use image::RgbaImage;

use crate::presets::PresetSpec;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    /// Pure-Rust adaptive delta-compressed GIF (default, zero ffmpeg required).
    Gif,
    /// H.264 MP4 video (requires `ffmpeg` in PATH).
    Mp4,
    /// VP9 WebM video (requires `ffmpeg` in PATH).
    Webm,
    /// Animated WebP image (requires `ffmpeg` in PATH).
    Webp,
}

impl OutputFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            OutputFormat::Gif => "gif",
            OutputFormat::Mp4 => "mp4",
            OutputFormat::Webm => "webm",
            OutputFormat::Webp => "webp",
        }
    }
}

/// Validate a filesystem path before passing it to `ffmpeg` to prevent CLI flag injection
/// (paths starting with `-`) and protocol injection (`http:`, `concat:`, `file:`, `pipe:`, etc.).
/// Allows standard Windows single-letter drive prefixes such as `C:\...` or `D:/...`.
pub fn validate_ffmpeg_path(path: &Path) -> Result<String> {
    let raw = path
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("path contains invalid UTF-8: {}", path.display()))?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("ffmpeg path must not be empty");
    }
    if raw.contains('\0') || raw.contains('\r') || raw.contains('\n') {
        bail!("ffmpeg path contains forbidden control characters");
    }
    if trimmed.starts_with('-') {
        bail!(
            "refusing unsafe path starting with `-` (potential ffmpeg flag injection): `{}`",
            raw
        );
    }
    // Reject protocol prefixes such as `http:`, `https:`, `file:`, `concat:`, `pipe:`,
    // `lavfi:`, `data:`, `subfile:`, `crypto:`, `tcp:`, `udp:`, `rtmp:`, `rtsp:`, `ftp:`, `fd:`.
    // A single ASCII letter followed by `:` (e.g. `C:\dir\out.mp4`) is a valid Windows drive letter.
    if let Some(colon_idx) = trimmed.find(':') {
        let scheme = &trimmed[..colon_idx];
        let is_windows_drive = scheme.len() == 1
            && scheme.as_bytes()[0].is_ascii_alphabetic()
            && trimmed
                .as_bytes()
                .get(colon_idx + 1)
                .is_some_and(|&b| b == b'\\' || b == b'/');
        if !is_windows_drive {
            if scheme.len() >= 2
                && scheme
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'-' || b == b'.')
            {
                bail!(
                    "refusing path with ffmpeg protocol prefix `{}:`: `{}`",
                    scheme,
                    raw
                );
            }
            // Also reject `foo:bar` without path separator before colon (e.g. `file:out.mp4`, `fd:1`)
            if !scheme.contains('/') && !scheme.contains('\\') {
                bail!(
                    "refusing ambiguous colon-prefixed path for ffmpeg: `{}`",
                    raw
                );
            }
        }
    }
    Ok(raw.to_string())
}

/// Check that `ffmpeg` is executable in PATH and return an actionable error if missing.
pub fn ensure_ffmpeg_available(action: &str) -> Result<()> {
    match Command::new("ffmpeg")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        Ok(status) if status.success() => Ok(()),
        Ok(_) => bail!(
            "`ffmpeg` exited with an error while checking availability for {}. \
             Reinstall ffmpeg or use `--format gif` for pure-Rust zero-dependency export.",
            action
        ),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => bail!(
            "`ffmpeg` is required for {} but was not found in PATH. \
             Install ffmpeg (`brew install ffmpeg`, `winget install Gyan.FFmpeg`, or `apt install ffmpeg`), \
             or use `--format gif` for pure-Rust zero-dependency export.",
            action
        ),
        Err(err) => Err(err).context("failed to execute `ffmpeg -version`"),
    }
}

/// Export rendered frames to the requested `OutputFormat` (`gif`, `mp4`, `webm`, or `webp`).
pub fn export_media_streaming<F>(
    format: OutputFormat,
    num_frames: usize,
    get_frame: F,
    opts: &ExportOptions,
    out_path: &Path,
) -> Result<ExportStats>
where
    F: Fn(usize) -> Result<RgbaImage>,
{
    match format {
        OutputFormat::Gif => export_gif_streaming(num_frames, get_frame, opts, out_path),
        OutputFormat::Mp4 | OutputFormat::Webm | OutputFormat::Webp => {
            export_via_ffmpeg(format, num_frames, get_frame, opts, out_path)
        }
    }
}

/// Build the injection-safe `ffmpeg` argument array for `mp4`, `webm`, or `webp`.
pub fn build_ffmpeg_export_args(
    format: OutputFormat,
    width: u32,
    height: u32,
    fps_eff: u32,
    safe_out_path: &str,
) -> Result<Vec<String>> {
    let size_arg = format!("{}x{}", width, height);
    let fps_arg = fps_eff.max(1).to_string();
    let mut args = vec![
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-y".to_string(),
        "-f".to_string(),
        "rawvideo".to_string(),
        "-pixel_format".to_string(),
        "rgba".to_string(),
        "-video_size".to_string(),
        size_arg,
        "-framerate".to_string(),
        fps_arg,
        "-i".to_string(),
        "pipe:0".to_string(),
    ];

    match format {
        OutputFormat::Mp4 => {
            args.extend([
                "-vf".to_string(),
                "pad=ceil(iw/2)*2:ceil(ih/2)*2".to_string(),
                "-c:v".to_string(),
                "libx264".to_string(),
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
                "-crf".to_string(),
                "20".to_string(),
                "-movflags".to_string(),
                "+faststart".to_string(),
            ]);
        }
        OutputFormat::Webm => {
            args.extend([
                "-vf".to_string(),
                "pad=ceil(iw/2)*2:ceil(ih/2)*2".to_string(),
                "-c:v".to_string(),
                "libvpx-vp9".to_string(),
                "-pix_fmt".to_string(),
                "yuv420p".to_string(),
                "-crf".to_string(),
                "28".to_string(),
                "-b:v".to_string(),
                "0".to_string(),
            ]);
        }
        OutputFormat::Webp => {
            args.extend([
                "-c:v".to_string(),
                "libwebp".to_string(),
                "-loop".to_string(),
                "0".to_string(),
                "-q:v".to_string(),
                "82".to_string(),
                "-preset".to_string(),
                "picture".to_string(),
                "-an".to_string(),
            ]);
        }
        OutputFormat::Gif => {
            bail!("internal error: GIF export uses pure-Rust encoder, not ffmpeg");
        }
    }

    args.push(safe_out_path.to_string());
    Ok(args)
}

fn export_via_ffmpeg<F>(
    format: OutputFormat,
    num_frames: usize,
    get_frame: F,
    opts: &ExportOptions,
    out_path: &Path,
) -> Result<ExportStats>
where
    F: Fn(usize) -> Result<RgbaImage>,
{
    if num_frames == 0 {
        bail!("cannot export {} from 0 frames", format.as_str());
    }
    let safe_out = validate_ffmpeg_path(out_path)?;
    ensure_ffmpeg_available(&format!("`--format {}` export", format.as_str()))?;

    let first = get_frame(0)?;
    let (w, h) = first.dimensions();
    if w == 0 || h == 0 {
        bail!("cannot export {} from 0x0 frame", format.as_str());
    }
    drop(first);

    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    let fps_eff = ((opts.fps.max(1) as f32) * opts.speed_factor.clamp(0.05, 20.0))
        .round()
        .max(1.0) as u32;
    let args = build_ffmpeg_export_args(format, w, h, fps_eff, &safe_out)?;

    let mut child = Command::new("ffmpeg")
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("failed to spawn `ffmpeg` process")?;

    {
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow::anyhow!("failed to open stdin pipe to ffmpeg"))?;
        for idx in 0..num_frames {
            let frame = get_frame(idx)?;
            let normalized = if frame.dimensions() == (w, h) {
                frame
            } else {
                resize(&frame, w, h, FilterType::CatmullRom)
            };
            stdin
                .write_all(normalized.as_raw())
                .with_context(|| format!("failed piping frame #{} to ffmpeg", idx))?;
        }
        stdin.flush()?;
    }

    let output = child
        .wait_with_output()
        .context("failed waiting for ffmpeg to finish")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "ffmpeg `{}` export failed (exit {:?}): {}",
            format.as_str(),
            output.status.code(),
            stderr.trim()
        );
    }

    let bytes = fs::metadata(out_path)
        .with_context(|| format!("failed to stat exported file {}", out_path.display()))?
        .len() as usize;

    let over_budget = bytes > opts.preset.max_bytes;
    if over_budget && !opts.allow_over_budget {
        let _ = fs::remove_file(out_path);
        bail!(
            "{} output ({:.2} MB, {} bytes) exceeded preset `{}` budget ({:.2} MB). \
             Use a larger --preset, --trim, or pass --allow-over-budget.",
            format.as_str().to_uppercase(),
            bytes as f64 / 1_000_000.0,
            bytes,
            opts.preset.id,
            opts.preset.max_bytes as f64 / 1_000_000.0
        );
    }

    Ok(ExportStats {
        bytes,
        width: w,
        height: h,
        frames_written: num_frames,
        fps_effective: fps_eff,
        passes: 1,
        over_budget,
    })
}

#[derive(Debug, Clone)]
pub struct ExportStats {
    pub bytes: usize,
    pub width: u32,
    pub height: u32,
    pub frames_written: usize,
    pub fps_effective: u32,
    pub passes: usize,
    pub over_budget: bool,
}

#[derive(Debug, Clone)]
pub struct ExportOptions {
    pub fps: u32,
    pub preset: PresetSpec,
    pub frame_times_ms: Option<Vec<u64>>,
    pub speed_factor: f32,
    pub allow_over_budget: bool,
}

#[derive(Debug, Clone, Copy)]
struct EncodeCandidate {
    scale: f32,
    stride: usize,
    colors: usize,
    nq_speed: i32,
}

const TRANSPARENT_IDX: u8 = 255;

/// Build a monotonic quality ladder from full resolution/255 colors down to physical floor.
/// Binary search over this ladder finds the highest quality fitting `<= preset.max_bytes`
/// in O(log N) passes (~4-5 passes).
fn quality_ladder(base_speed: i32) -> Vec<EncodeCandidate> {
    vec![
        EncodeCandidate {
            scale: 1.00,
            stride: 1,
            colors: 255,
            nq_speed: base_speed,
        },
        EncodeCandidate {
            scale: 1.00,
            stride: 1,
            colors: 192,
            nq_speed: (base_speed + 2).min(20),
        },
        EncodeCandidate {
            scale: 0.92,
            stride: 1,
            colors: 192,
            nq_speed: 12,
        },
        EncodeCandidate {
            scale: 0.85,
            stride: 1,
            colors: 160,
            nq_speed: 14,
        },
        EncodeCandidate {
            scale: 0.80,
            stride: 1,
            colors: 128,
            nq_speed: 14,
        },
        EncodeCandidate {
            scale: 0.85,
            stride: 2,
            colors: 192,
            nq_speed: 14,
        },
        EncodeCandidate {
            scale: 0.78,
            stride: 2,
            colors: 160,
            nq_speed: 16,
        },
        EncodeCandidate {
            scale: 0.70,
            stride: 2,
            colors: 128,
            nq_speed: 16,
        },
        EncodeCandidate {
            scale: 0.62,
            stride: 2,
            colors: 128,
            nq_speed: 18,
        },
        EncodeCandidate {
            scale: 0.56,
            stride: 2,
            colors: 96,
            nq_speed: 18,
        },
        EncodeCandidate {
            scale: 0.62,
            stride: 3,
            colors: 128,
            nq_speed: 20,
        },
        EncodeCandidate {
            scale: 0.54,
            stride: 3,
            colors: 96,
            nq_speed: 20,
        },
        EncodeCandidate {
            scale: 0.48,
            stride: 3,
            colors: 96,
            nq_speed: 22,
        },
        EncodeCandidate {
            scale: 0.45,
            stride: 4,
            colors: 96,
            nq_speed: 22,
        },
        EncodeCandidate {
            scale: 0.40,
            stride: 4,
            colors: 64,
            nq_speed: 25,
        },
        EncodeCandidate {
            scale: 0.35,
            stride: 5,
            colors: 64,
            nq_speed: 25,
        },
        EncodeCandidate {
            scale: 0.32,
            stride: 6,
            colors: 64,
            nq_speed: 30,
        },
    ]
}

/// Pure-Rust adaptive GIF exporter with shared global palette, delta-transparency,
/// tight dirty-rect cropping (`DisposalMethod::Keep`), and strict byte-budget enforcement.
#[allow(dead_code)]
pub fn export_gif_within_budget(
    frames: &[RgbaImage],
    fps: u32,
    preset: PresetSpec,
    out_path: &Path,
) -> Result<ExportStats> {
    let opts = ExportOptions {
        fps,
        preset,
        frame_times_ms: None,
        speed_factor: 1.0,
        allow_over_budget: false,
    };
    export_gif_streaming(frames.len(), |i| Ok(frames[i].clone()), &opts, out_path)
}

/// Streaming variant of the adaptive GIF exporter that fetches frames on-demand via `get_frame`,
/// keeping memory bounded even for long 1080p/30fps recordings.
pub fn export_gif_streaming<F>(
    num_frames: usize,
    get_frame: F,
    opts: &ExportOptions,
    out_path: &Path,
) -> Result<ExportStats>
where
    F: Fn(usize) -> Result<RgbaImage>,
{
    if num_frames == 0 {
        bail!("cannot export GIF from 0 frames");
    }
    let fps = opts.fps.max(1);
    let speed_factor = if opts.speed_factor.is_finite() && opts.speed_factor > 0.0 {
        opts.speed_factor
    } else {
        bail!("--speed must be a positive finite number");
    };

    let first = get_frame(0)?;
    let (base_w, base_h) = first.dimensions();
    if base_w == 0 || base_h == 0 {
        bail!("cannot export GIF from 0x0 frame");
    }
    if base_w > u16::MAX as u32 || base_h > u16::MAX as u32 {
        bail!(
            "frame dimensions {}x{} exceed GIF maximum {}x{}",
            base_w,
            base_h,
            u16::MAX,
            u16::MAX
        );
    }
    drop(first);

    let ladder = quality_ladder(opts.preset.speed);
    let mut passes = 0usize;

    // Pass 1: try full quality candidate 0 first
    passes += 1;
    let mut best_result = encode_pass(
        num_frames,
        base_w,
        base_h,
        &get_frame,
        fps,
        opts.frame_times_ms.as_deref(),
        speed_factor,
        ladder[0],
    )?;

    if best_result.bytes.len() > opts.preset.max_bytes && ladder.len() > 1 {
        // Binary search over candidates 1..ladder.len() to find the highest-quality
        // (lowest index) candidate that fits within `max_bytes`.
        let mut lo = 1usize;
        let mut hi = ladder.len() - 1;
        let mut found_fit: Option<PassResult> = None;
        let mut smallest = best_result;

        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            passes += 1;
            let res = encode_pass(
                num_frames,
                base_w,
                base_h,
                &get_frame,
                fps,
                opts.frame_times_ms.as_deref(),
                speed_factor,
                ladder[mid],
            )?;

            if res.bytes.len() < smallest.bytes.len() {
                smallest = res.clone();
            }

            if res.bytes.len() <= opts.preset.max_bytes {
                found_fit = Some(res);
                if mid == 0 {
                    break;
                }
                hi = mid - 1;
            } else {
                lo = mid + 1;
            }
        }

        best_result = found_fit.unwrap_or(smallest);
    }

    let over_budget = best_result.bytes.len() > opts.preset.max_bytes;
    if over_budget && !opts.allow_over_budget {
        bail!(
            "GIF size ({:.2} MB, {} bytes) still exceeds preset `{}` budget ({:.2} MB, {} bytes) \
             even at minimum quality ({}x{}, {} frames). Use a larger --preset, --trim, or pass --allow-over-budget.",
            best_result.bytes.len() as f64 / 1_000_000.0,
            best_result.bytes.len(),
            opts.preset.id,
            opts.preset.max_bytes as f64 / 1_000_000.0,
            opts.preset.max_bytes,
            best_result.width,
            best_result.height,
            best_result.frames_written
        );
    }

    atomic_write(out_path, &best_result.bytes)?;

    Ok(ExportStats {
        bytes: best_result.bytes.len(),
        width: best_result.width,
        height: best_result.height,
        frames_written: best_result.frames_written,
        fps_effective: best_result.fps_effective,
        passes,
        over_budget,
    })
}

#[derive(Clone)]
struct PassResult {
    bytes: Vec<u8>,
    width: u32,
    height: u32,
    frames_written: usize,
    fps_effective: u32,
}

#[allow(clippy::too_many_arguments)]
fn encode_pass<F>(
    num_frames: usize,
    base_w: u32,
    base_h: u32,
    get_frame: &F,
    fps: u32,
    frame_times_ms: Option<&[u64]>,
    speed_factor: f32,
    cand: EncodeCandidate,
) -> Result<PassResult>
where
    F: Fn(usize) -> Result<RgbaImage>,
{
    let selected_indices: Vec<usize> = (0..num_frames).step_by(cand.stride.max(1)).collect();
    if selected_indices.is_empty() {
        bail!("no frames selected for stride {}", cand.stride);
    }

    // Never clamp w/h ABOVE base_w/base_h!
    let min_w = base_w.clamp(1, 160);
    let min_h = base_h.clamp(1, 100);
    let w = ((base_w as f32 * cand.scale).round() as u32).clamp(min_w, base_w);
    let h = ((base_h as f32 * cand.scale).round() as u32).clamp(min_h, base_h);
    if w > u16::MAX as u32 || h > u16::MAX as u32 {
        bail!("scaled dimensions {}x{} exceed GIF limit", w, h);
    }

    // Compute per-frame centisecond delays using accumulated timestamps (zero stride drift).
    let delays_cs = compute_frame_delays_cs(
        &selected_indices,
        num_frames,
        fps,
        frame_times_ms,
        speed_factor,
    );
    let eff_fps = ((fps as f32 * speed_factor) / (cand.stride as f32))
        .round()
        .max(1.0) as u32;

    // 1. Sample evenly distributed pixels across selected frames to build ONE shared global palette.
    let colors = cand.colors.clamp(16, 255);
    let samples = sample_palette_pixels(&selected_indices, w, h, get_frame)?;
    let nq = NeuQuant::new(cand.nq_speed.clamp(1, 30), colors, &samples);
    let raw_pal = nq.color_map_rgb();

    // Build full 256-color Global Color Table: 0..colors from NeuQuant, index 255 reserved for transparency.
    let mut global_palette = vec![0u8; 256 * 3];
    let copy_len = raw_pal.len().min(colors * 3);
    global_palette[..copy_len].copy_from_slice(&raw_pal[..copy_len]);

    // Build a 32 KB 5-bit RGB LUT for deterministic, zero-shimmer, blazing-fast pixel quantization.
    let lut = build_rgb555_lut(&global_palette[..colors * 3], colors);

    // 2. Encode frames with delta-transparency + tight dirty-rect bounding boxes.
    let mut buf: Vec<u8> = Vec::new();
    {
        let mut encoder = Encoder::new(&mut buf, w as u16, h as u16, &global_palette)?;
        encoder.set_repeat(Repeat::Infinite)?;

        let total_px = (w as usize) * (h as usize);
        let mut prev_indices = vec![0u8; total_px];
        let mut curr_indices = vec![0u8; total_px];

        for (seq, &frame_idx) in selected_indices.iter().enumerate() {
            let src = get_frame(frame_idx)?;
            let normalized = if src.dimensions() == (w, h) {
                src
            } else {
                resize(&src, w, h, FilterType::CatmullRom)
            };
            let raw = normalized.as_raw();

            // Quantize frame via 5-bit LUT
            for (p_idx, px) in raw.chunks_exact(4).enumerate() {
                let key = ((px[0] as usize >> 3) << 10)
                    | ((px[1] as usize >> 3) << 5)
                    | (px[2] as usize >> 3);
                curr_indices[p_idx] = lut[key];
            }

            let delay = delays_cs[seq];

            if seq == 0 {
                prev_indices.copy_from_slice(&curr_indices);
                let mut frame = Frame {
                    width: w as u16,
                    height: h as u16,
                    left: 0,
                    top: 0,
                    delay,
                    dispose: DisposalMethod::Keep,
                    transparent: None,
                    needs_user_input: false,
                    interlaced: false,
                    palette: None,
                    buffer: std::borrow::Cow::Borrowed(&curr_indices),
                };
                frame.delay = delay;
                encoder.write_frame(&frame)?;
            } else {
                // Find tight dirty-rect of changed pixels
                let mut min_x = w;
                let mut min_y = h;
                let mut max_x = 0u32;
                let mut max_y = 0u32;
                let mut any_changed = false;

                for y in 0..h {
                    let row_off = (y as usize) * (w as usize);
                    for x in 0..w {
                        let pos = row_off + (x as usize);
                        if curr_indices[pos] != prev_indices[pos] {
                            any_changed = true;
                            if x < min_x {
                                min_x = x;
                            }
                            if x > max_x {
                                max_x = x;
                            }
                            if y < min_y {
                                min_y = y;
                            }
                            if y > max_y {
                                max_y = y;
                            }
                        }
                    }
                }

                if !any_changed {
                    // Emit minimal 1x1 transparent frame to preserve timing cleanly
                    let tiny = [TRANSPARENT_IDX];
                    let frame = Frame {
                        width: 1,
                        height: 1,
                        left: 0,
                        top: 0,
                        delay,
                        dispose: DisposalMethod::Keep,
                        transparent: Some(TRANSPARENT_IDX),
                        needs_user_input: false,
                        interlaced: false,
                        palette: None,
                        buffer: std::borrow::Cow::Borrowed(&tiny),
                    };
                    encoder.write_frame(&frame)?;
                } else {
                    let dw = max_x - min_x + 1;
                    let dh = max_y - min_y + 1;
                    let mut delta_buf = vec![TRANSPARENT_IDX; (dw as usize) * (dh as usize)];

                    for dy in 0..dh {
                        let sy = (min_y + dy) as usize;
                        let src_row = sy * (w as usize);
                        let dst_row = (dy as usize) * (dw as usize);
                        for dx in 0..dw {
                            let sx = (min_x + dx) as usize;
                            let pos = src_row + sx;
                            let c = curr_indices[pos];
                            if c != prev_indices[pos] {
                                prev_indices[pos] = c;
                                delta_buf[dst_row + (dx as usize)] = c;
                            }
                        }
                    }

                    let frame = Frame {
                        width: dw as u16,
                        height: dh as u16,
                        left: min_x as u16,
                        top: min_y as u16,
                        delay,
                        dispose: DisposalMethod::Keep,
                        transparent: Some(TRANSPARENT_IDX),
                        needs_user_input: false,
                        interlaced: false,
                        palette: None,
                        buffer: std::borrow::Cow::Owned(delta_buf),
                    };
                    encoder.write_frame(&frame)?;
                }
            }
        }
    }

    Ok(PassResult {
        bytes: buf,
        width: w,
        height: h,
        frames_written: selected_indices.len(),
        fps_effective: eff_fps,
    })
}

fn sample_palette_pixels<F>(
    selected_indices: &[usize],
    w: u32,
    h: u32,
    get_frame: &F,
) -> Result<Vec<u8>>
where
    F: Fn(usize) -> Result<RgbaImage>,
{
    // Sample up to 12 frames evenly across the clip and up to ~100k pixels total
    let max_sample_frames = 12usize.min(selected_indices.len()).max(1);
    let frame_step = (selected_indices.len() / max_sample_frames).max(1);
    let target_px_per_frame = (100_000usize / max_sample_frames).max(2048);
    let total_px = (w as usize) * (h as usize);
    let px_step = (total_px / target_px_per_frame).max(1);

    let mut samples = Vec::with_capacity(max_sample_frames * target_px_per_frame * 4);
    for &idx in selected_indices.iter().step_by(frame_step) {
        let img = get_frame(idx)?;
        let normalized = if img.dimensions() == (w, h) {
            img
        } else {
            resize(&img, w, h, FilterType::Triangle)
        };
        for px in normalized.as_raw().chunks_exact(4).step_by(px_step) {
            samples.extend_from_slice(&[px[0], px[1], px[2], 255]);
        }
    }
    if samples.is_empty() {
        samples.extend_from_slice(&[0, 0, 0, 255]);
    }
    Ok(samples)
}

fn build_rgb555_lut(palette_rgb: &[u8], colors: usize) -> Vec<u8> {
    let mut lut = vec![0u8; 32 * 32 * 32];
    for r5 in 0..32usize {
        let r = ((r5 << 3) | (r5 >> 2)) as i32;
        for g5 in 0..32usize {
            let g = ((g5 << 3) | (g5 >> 2)) as i32;
            for b5 in 0..32usize {
                let b = ((b5 << 3) | (b5 >> 2)) as i32;
                let mut best_idx = 0u8;
                let mut best_dist = i32::MAX;
                for c in 0..colors {
                    let off = c * 3;
                    let dr = r - palette_rgb[off] as i32;
                    let dg = g - palette_rgb[off + 1] as i32;
                    let db = b - palette_rgb[off + 2] as i32;
                    // Perceptual-weighted RGB squared distance
                    let dist = dr * dr * 2 + dg * dg * 4 + db * db;
                    if dist < best_dist {
                        best_dist = dist;
                        best_idx = c as u8;
                        if dist == 0 {
                            break;
                        }
                    }
                }
                lut[(r5 << 10) | (g5 << 5) | b5] = best_idx;
            }
        }
    }
    lut
}

/// Compute per-frame GIF centisecond delays using timestamp accumulation so stride changes
/// and irregular frame capture timestamps never cause cumulative playback speed drift.
pub fn compute_frame_delays_cs(
    selected_indices: &[usize],
    total_frames: usize,
    fps: u32,
    frame_times_ms: Option<&[u64]>,
    speed_factor: f32,
) -> Vec<u16> {
    let fps = fps.max(1) as f64;
    let speed = (speed_factor as f64).max(0.05);
    let default_frame_ms = 1000.0 / fps;

    let time_of = |idx: usize| -> f64 {
        let raw_ms = frame_times_ms
            .and_then(|ts| ts.get(idx).copied().map(|t| t as f64))
            .unwrap_or((idx as f64) * default_frame_ms);
        raw_ms / speed
    };

    let t0 = time_of(selected_indices[0]);
    let mut delays = Vec::with_capacity(selected_indices.len());
    let mut acc_cs: u64 = 0;

    for (pos, &idx) in selected_indices.iter().enumerate() {
        let end_ms = if pos + 1 < selected_indices.len() {
            time_of(selected_indices[pos + 1]) - t0
        } else {
            // Last frame duration: remaining frames up to total_frames, or 1 stride period
            let rem_frames = total_frames.saturating_sub(idx).max(1) as f64;
            (time_of(idx) - t0) + (rem_frames * default_frame_ms / speed)
        };
        let target_cs = (end_ms / 10.0).round().max(0.0) as u64;
        let delay = target_cs.saturating_sub(acc_cs).clamp(2, u16::MAX as u64);
        acc_cs += delay;
        delays.push(delay as u16);
    }

    delays
}

fn atomic_write(out_path: &Path, data: &[u8]) -> Result<()> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let file_name = out_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("output.gif");
    let tmp_name = format!(".readmeclip_tmp_{}_{}", std::process::id(), file_name);
    let tmp_path = out_path.with_file_name(tmp_name);

    if let Err(err) = fs::write(&tmp_path, data) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err)
            .with_context(|| format!("failed to write temp file {}", tmp_path.display()));
    }

    if let Err(err) = fs::rename(&tmp_path, out_path) {
        // Fallback if target exists on restrictive filesystems: remove then rename
        let _ = fs::remove_file(out_path);
        if let Err(err2) = fs::rename(&tmp_path, out_path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err2).with_context(|| {
                format!(
                    "failed to atomically replace {} (initial error: {})",
                    out_path.display(),
                    err
                )
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn budget_solver_enforces_byte_limit_and_writes_valid_gif89a() {
        let mut frames = Vec::new();
        for i in 0..6u8 {
            let mut img = RgbaImage::new(360, 220);
            for y in 0..220 {
                for x in 0..360 {
                    img.put_pixel(
                        x,
                        y,
                        Rgba([
                            ((x as u8).wrapping_add(i * 20)),
                            ((y as u8).wrapping_add(i * 15)),
                            40,
                            255,
                        ]),
                    );
                }
            }
            frames.push(img);
        }

        let dir =
            std::env::temp_dir().join(format!("readmeclip_export_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let out = dir.join("out.gif");
        let tight = PresetSpec {
            id: "tight-test",
            max_bytes: 120_000,
            max_width: 360,
            speed: 10,
            description: "tight test",
        };
        let stats = export_gif_within_budget(&frames, 10, tight, &out).unwrap();
        let bytes = fs::read(&out).unwrap();
        assert!(bytes.starts_with(b"GIF89a"));
        assert!(!stats.over_budget);
        assert!(
            stats.bytes <= tight.max_bytes,
            "expected <= {} bytes, got {}",
            tight.max_bytes,
            stats.bytes
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mixed_frame_sizes_and_tiny_frames_never_panic() {
        let f0 = RgbaImage::from_pixel(64, 48, Rgba([20, 30, 40, 255]));
        let f1 = RgbaImage::from_pixel(120, 90, Rgba([20, 30, 40, 255]));
        let f2 = RgbaImage::from_pixel(32, 24, Rgba([80, 90, 100, 255]));
        let frames = vec![f0, f1, f2];

        let dir =
            std::env::temp_dir().join(format!("readmeclip_mixed_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let out = dir.join("mixed.gif");
        let preset = PresetSpec {
            id: "test",
            max_bytes: 500_000,
            max_width: 360,
            speed: 10,
            description: "test",
        };
        let stats = export_gif_within_budget(&frames, 10, preset, &out).unwrap();
        // Must NEVER clamp above base_w (64) or base_h (48)
        assert_eq!(stats.width, 64);
        assert_eq!(stats.height, 48);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dirty_rect_delta_compression_keeps_static_backdrop_tiny() {
        let mut frames = Vec::new();
        for i in 0..10u32 {
            let mut img = RgbaImage::from_pixel(400, 240, Rgba([24, 24, 28, 255]));
            // Only move a small 16x16 coral square across frames
            for dy in 0..16 {
                for dx in 0..16 {
                    img.put_pixel(40 + i * 20 + dx, 100 + dy, Rgba([255, 90, 54, 255]));
                }
            }
            frames.push(img);
        }

        let dir =
            std::env::temp_dir().join(format!("readmeclip_delta_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let out = dir.join("delta.gif");
        let preset = PresetSpec {
            id: "test",
            max_bytes: 5_000_000,
            max_width: 400,
            speed: 10,
            description: "test",
        };
        let stats = export_gif_within_budget(&frames, 10, preset, &out).unwrap();
        assert_eq!(stats.passes, 1);
        // 10 frames of 400x240 with delta-rect compression should be tiny (< 15 KB!)
        assert!(
            stats.bytes < 15_000,
            "expected tiny delta-compressed GIF < 15 KB, got {} bytes",
            stats.bytes
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn impossible_budget_fails_unless_allow_over_budget_is_set() {
        let mut frames = Vec::new();
        for i in 0..4u8 {
            let mut img = RgbaImage::new(200, 120);
            for y in 0..120 {
                for x in 0..200 {
                    img.put_pixel(
                        x,
                        y,
                        Rgba([
                            (x as u8).wrapping_mul(3),
                            (y as u8).wrapping_add(i * 40),
                            90,
                            255,
                        ]),
                    );
                }
            }
            frames.push(img);
        }

        let dir =
            std::env::temp_dir().join(format!("readmeclip_overbudget_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let out = dir.join("tiny.gif");
        let impossible = PresetSpec {
            id: "impossible",
            max_bytes: 500,
            max_width: 200,
            speed: 10,
            description: "impossible",
        };
        let strict_opts = ExportOptions {
            fps: 10,
            preset: impossible,
            frame_times_ms: None,
            speed_factor: 1.0,
            allow_over_budget: false,
        };
        assert!(
            export_gif_streaming(frames.len(), |i| Ok(frames[i].clone()), &strict_opts, &out)
                .is_err()
        );

        let lenient_opts = ExportOptions {
            allow_over_budget: true,
            ..strict_opts
        };
        let stats =
            export_gif_streaming(frames.len(), |i| Ok(frames[i].clone()), &lenient_opts, &out)
                .unwrap();
        assert!(stats.over_budget);
        assert!(out.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn accumulated_centisecond_delays_eliminate_stride_drift() {
        let selected: Vec<usize> = (0..12).step_by(2).collect();
        let delays = compute_frame_delays_cs(&selected, 12, 12, None, 1.0);
        let total_cs: u32 = delays.iter().map(|&d| d as u32).sum();
        // 12 frames @ 12 fps = 100 centiseconds (1.00s)
        assert!(
            (98..=102).contains(&total_cs),
            "expected ~100cs total duration, got {}cs ({:?})",
            total_cs,
            delays
        );
    }

    #[test]
    fn validate_ffmpeg_path_rejects_flag_and_protocol_injection() {
        for bad in [
            "-out.mp4",
            "--overwrite.mp4",
            "  -flag.webm",
            "http://attacker.invalid/pwn.mp4",
            "https://example.com/v.mp4",
            "file:///etc/passwd",
            "concat:a.mp4|b.mp4",
            "pipe:0",
            "lavfi:testsrc",
            "data:text/plain,hello",
            "fd:1",
            "subfile,,start,0,end,10,,:secret",
            "out\n.mp4",
            "",
        ] {
            assert!(
                validate_ffmpeg_path(Path::new(bad)).is_err(),
                "expected unsafe ffmpeg path `{}` to be rejected",
                bad
            );
        }

        for good in [
            "demo.mp4",
            "assets/demo-v3.webm",
            "./my-clip.webp",
            r"C:\Users\dev\clips\demo.mp4",
            "D:/projects/readmeclip/out.webm",
        ] {
            assert!(
                validate_ffmpeg_path(Path::new(good)).is_ok(),
                "expected valid path `{}` to be accepted",
                good
            );
        }
    }

    #[test]
    fn build_ffmpeg_export_args_selects_expected_encoders() {
        let mp4 = build_ffmpeg_export_args(OutputFormat::Mp4, 960, 540, 12, "demo.mp4").unwrap();
        assert!(mp4.contains(&"libx264".to_string()));
        assert!(mp4.contains(&"yuv420p".to_string()));
        assert!(mp4.contains(&"+faststart".to_string()));
        assert_eq!(mp4.last().map(String::as_str), Some("demo.mp4"));

        let webm = build_ffmpeg_export_args(OutputFormat::Webm, 800, 600, 15, "demo.webm").unwrap();
        assert!(webm.contains(&"libvpx-vp9".to_string()));
        assert_eq!(webm.last().map(String::as_str), Some("demo.webm"));

        let webp = build_ffmpeg_export_args(OutputFormat::Webp, 640, 400, 12, "demo.webp").unwrap();
        assert!(webp.contains(&"libwebp".to_string()));
        assert!(webp.contains(&"-loop".to_string()));
        assert_eq!(webp.last().map(String::as_str), Some("demo.webp"));

        assert!(build_ffmpeg_export_args(OutputFormat::Gif, 640, 400, 12, "a.gif").is_err());
    }
}
