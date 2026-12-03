mod camera;
mod capture;
mod cli;
mod compositor;
mod export;
mod font;
mod import;
mod presets;
mod telemetry;

use std::cmp::Ordering;
use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use anyhow::{bail, Context, Result};
use clap::Parser;
use image::RgbaImage;
use rayon::prelude::*;

use crate::camera::{select_still_frame_index, solve_camera_path_with_times, CameraFrame};
use crate::capture::{
    enable_windows_vt, list_visible_windows, record_session, resolve_capture_target,
};
use crate::cli::{Cli, Command};
use crate::compositor::{compose_frame_cached, ComposeOptions, StageCache};
use crate::export::{export_media_streaming, ExportOptions, OutputFormat};
use crate::import::{import_from_video, import_playwright_trace};
use crate::presets::{PresetName, ThemeName};
use crate::telemetry::SessionData;

const STREAM_BATCH_SIZE: usize = 16;
const IN_MEMORY_COMPOSE_THRESHOLD: usize = 120;

fn use_color_stdout() -> bool {
    std::env::var_os("NO_COLOR").is_none() && std::io::stdout().is_terminal()
}

fn use_color_stderr() -> bool {
    std::env::var_os("NO_COLOR").is_none() && std::io::stderr().is_terminal()
}

fn styled(text: &str, ansi: &str, color: bool) -> String {
    if color {
        format!("{ansi}{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

fn make_temp_session_dir(prefix: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "readmeclip_{}_{}_{}",
        prefix,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ))
}

fn main() {
    enable_windows_vt();
    if let Err(err) = run() {
        let err_tag = styled("readmeclip error:", "\x1b[1;31m", use_color_stderr());
        eprintln!("{} {:#}", err_tag, err);
        std::process::exit(1);
    }
}

struct RenderConfig {
    session: PathBuf,
    out: PathBuf,
    format: OutputFormat,
    still_out: Option<PathBuf>,
    auto_zoom: f32,
    theme: ThemeName,
    preset: PresetName,
    padding: u32,
    hide_titlebar: u32,
    window_chrome: bool,
    watermark: bool,
    keys: bool,
    viewfinder: bool,
    cursor: bool,
    fps: Option<u32>,
    trim: Option<String>,
    speed: f32,
    allow_over_budget: bool,
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let color = use_color_stdout();

    match cli.command {
        Command::Windows => {
            let wins = list_visible_windows()?;
            if wins.is_empty() {
                println!("No native capturable windows listed on this platform (use `--region x,y,w,h`, `--fullscreen`, or `readmeclip render <session>`).");
                return Ok(());
            }
            println!(
                "{} {}\n",
                styled("REC", "\x1b[1;31m", color),
                styled(
                    &format!("Capturable Windows ({})", wins.len()),
                    "\x1b[1m",
                    color
                )
            );
            println!("{:<12} TITLE", "SIZE");
            println!("{}", "-".repeat(64));
            for w in wins {
                println!("{:<12} {}", format!("{}x{}", w.width, w.height), w.title);
            }
            Ok(())
        }

        Command::Record {
            window,
            region,
            fullscreen,
            duration,
            fps,
            out,
            record_typing,
        } => {
            validate_record_args(duration, fps)?;
            let target = resolve_capture_target(window, region, fullscreen)?;
            println!(
                "{} Recording {} ({:.1}s @ {} fps) -> {}",
                styled(" REC ", "\x1b[1;41;97m", color),
                target.display_label(),
                duration,
                fps,
                out.display()
            );
            let count = record_session(&target, duration, fps, record_typing, &out)?;
            println!(
                "{} in {}",
                styled(
                    &format!("Saved {} raw frames + events.json", count),
                    "\x1b[1;32m",
                    color
                ),
                out.display()
            );
            Ok(())
        }

        Command::Render {
            session,
            from_video,
            out,
            format,
            still_out,
            auto_zoom,
            theme,
            preset,
            padding,
            hide_titlebar,
            window_chrome,
            watermark,
            keys,
            viewfinder,
            cursor,
            fps,
            trim,
            speed,
            allow_over_budget,
        } => {
            let (session_dir, temp_cleanup) = match (session, from_video) {
                (Some(dir), None) => (dir, false),
                (None, Some(video_path)) => {
                    let tmp = make_temp_session_dir("from_video");
                    let imported = import_from_video(&video_path, &tmp, fps)?;
                    println!(
                        "{} Imported {} frames ({}x{} @ {} fps) from {}",
                        styled(" IMPORT ", "\x1b[1;44;97m", color),
                        imported.frame_times_ms.len(),
                        imported.meta.width,
                        imported.meta.height,
                        imported.meta.fps,
                        video_path.display()
                    );
                    (tmp, true)
                }
                (Some(_), Some(_)) => {
                    bail!("specify either `<session>` OR `--from-video <path>`, not both");
                }
                (None, None) => {
                    bail!("provide a `<session>` directory or `--from-video <path>`");
                }
            };

            let res = render_session(
                RenderConfig {
                    session: session_dir.clone(),
                    out,
                    format,
                    still_out,
                    auto_zoom,
                    theme,
                    preset,
                    padding,
                    hide_titlebar,
                    window_chrome,
                    watermark,
                    keys,
                    viewfinder,
                    cursor,
                    fps,
                    trim,
                    speed,
                    allow_over_budget,
                },
                color,
            );

            if temp_cleanup {
                let _ = fs::remove_dir_all(&session_dir);
            }
            res
        }

        Command::Shoot {
            window,
            region,
            fullscreen,
            duration,
            fps,
            record_typing,
            keep_session,
            out,
            format,
            still_out,
            auto_zoom,
            theme,
            preset,
            padding,
            hide_titlebar,
            window_chrome,
            watermark,
            keys,
            viewfinder,
            cursor,
            trim,
            speed,
            allow_over_budget,
        } => {
            validate_record_args(duration, fps)?;
            validate_render_args(auto_zoom, Some(fps), speed)?;
            let target = resolve_capture_target(window, region, fullscreen)?;

            let (session_dir, is_temp) = match keep_session {
                Some(dir) => (dir, false),
                None => (make_temp_session_dir("shoot"), true),
            };

            println!(
                "{} Shooting {} ({:.1}s @ {} fps) -> {}",
                styled(" SHOOT ", "\x1b[1;41;97m", color),
                target.display_label(),
                duration,
                fps,
                out.display()
            );
            let count = record_session(&target, duration, fps, record_typing, &session_dir)?;
            if count == 0 {
                if is_temp {
                    let _ = fs::remove_dir_all(&session_dir);
                }
                bail!("no frames were captured");
            }

            let res = render_session(
                RenderConfig {
                    session: session_dir.clone(),
                    out,
                    format,
                    still_out,
                    auto_zoom,
                    theme,
                    preset,
                    padding,
                    hide_titlebar,
                    window_chrome,
                    watermark,
                    keys,
                    viewfinder,
                    cursor,
                    fps: Some(fps),
                    trim,
                    speed,
                    allow_over_budget,
                },
                color,
            );

            if is_temp {
                let _ = fs::remove_dir_all(&session_dir);
            }
            res
        }

        Command::ImportTrace { trace, out } => {
            let stats = import_playwright_trace(&trace, &out)?;
            println!(
                "{} {} -> {} ({} frames, {}x{} @ {} fps · {} clicks, {} moves, {} keys, {} nav)",
                styled(" TRACE ", "\x1b[1;45;97m", color),
                trace.display(),
                out.display(),
                stats.frames_imported,
                stats.width,
                stats.height,
                stats.fps,
                stats.clicks,
                stats.moves,
                stats.keys,
                stats.navigations
            );
            Ok(())
        }

        Command::Presets => {
            println!(
                "{} {}",
                styled("REC", "\x1b[1;31m", color),
                styled("Export Size Presets", "\x1b[1m", color)
            );
            println!(
                "{:<14} {:<10} {:<10} DESCRIPTION",
                "PRESET", "BUDGET", "MAX WIDTH"
            );
            println!("{}", "-".repeat(74));
            for p in PresetName::all() {
                let s = p.spec();
                println!(
                    "{:<14} {:<10} {:<10} {}",
                    s.id,
                    format!("{:.1} MB", s.max_bytes as f64 / 1_000_000.0),
                    format!("{}px", s.max_width),
                    s.description
                );
            }
            println!("\n{}", styled("Studio Themes", "\x1b[1m", color));
            println!("{:<14} DESCRIPTION", "THEME");
            println!("{}", "-".repeat(74));
            for t in ThemeName::all() {
                let s = t.spec();
                println!("{:<14} {}", s.id, s.description);
            }
            Ok(())
        }
    }
}

fn validate_record_args(duration: f32, fps: u32) -> Result<()> {
    if !duration.is_finite() || duration <= 0.0 {
        bail!(
            "--duration must be a positive finite number (got {})",
            duration
        );
    }
    if fps == 0 {
        bail!("--fps must be >= 1");
    }
    Ok(())
}

fn validate_render_args(auto_zoom: f32, fps: Option<u32>, speed: f32) -> Result<()> {
    if !auto_zoom.is_finite() || !(1.0..=4.0).contains(&auto_zoom) {
        bail!(
            "--auto-zoom must be a finite number between 1.0 and 4.0 (got {})",
            auto_zoom
        );
    }
    if let Some(f) = fps {
        if f == 0 {
            bail!("--fps must be >= 1");
        }
    }
    if !speed.is_finite() || speed <= 0.0 || speed > 20.0 {
        bail!(
            "--speed must be a finite number in (0.0, 20.0] (got {})",
            speed
        );
    }
    Ok(())
}

/// Parse `--trim start..end` (in seconds) into `(Option<u64>, Option<u64>)` milliseconds.
pub fn parse_trim_range(spec: &str) -> Result<(Option<u64>, Option<u64>)> {
    let Some((lhs, rhs)) = spec.split_once("..") else {
        bail!(
            "invalid --trim value `{}`: expected `start..end`, `start..`, or `..end` in seconds",
            spec
        );
    };
    let start_ms = if lhs.trim().is_empty() {
        None
    } else {
        let s: f64 = lhs
            .trim()
            .parse()
            .with_context(|| format!("invalid --trim start `{}`", lhs))?;
        if !s.is_finite() || s < 0.0 {
            bail!("--trim start must be a non-negative finite number");
        }
        Some((s * 1000.0).round() as u64)
    };
    let end_ms = if rhs.trim().is_empty() {
        None
    } else {
        let e: f64 = rhs
            .trim()
            .parse()
            .with_context(|| format!("invalid --trim end `{}`", rhs))?;
        if !e.is_finite() || e < 0.0 {
            bail!("--trim end must be a non-negative finite number");
        }
        Some((e * 1000.0).round() as u64)
    };
    if let (Some(s), Some(e)) = (start_ms, end_ms) {
        if s >= e {
            bail!(
                "--trim start ({:.2}s) must be less than end ({:.2}s)",
                s as f64 / 1000.0,
                e as f64 / 1000.0
            );
        }
    }
    Ok((start_ms, end_ms))
}

/// Natural numeric filename comparator (`frame_2.png` < `frame_10.png`).
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();

    loop {
        match (ai.peek(), bi.peek()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(&ac), Some(&bc)) if ac.is_ascii_digit() && bc.is_ascii_digit() => {
                let mut a_num = String::new();
                while let Some(&c) = ai.peek() {
                    if c.is_ascii_digit() {
                        a_num.push(c);
                        ai.next();
                    } else {
                        break;
                    }
                }
                let mut b_num = String::new();
                while let Some(&c) = bi.peek() {
                    if c.is_ascii_digit() {
                        b_num.push(c);
                        bi.next();
                    } else {
                        break;
                    }
                }
                let a_trim = a_num.trim_start_matches('0');
                let b_trim = b_num.trim_start_matches('0');
                let ord = a_trim
                    .len()
                    .cmp(&b_trim.len())
                    .then_with(|| a_trim.cmp(b_trim))
                    .then_with(|| a_num.len().cmp(&b_num.len()));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(&ac), Some(&bc)) => {
                let ord = ac.cmp(&bc);
                if ord != Ordering::Equal {
                    return ord;
                }
                ai.next();
                bi.next();
            }
        }
    }
}

fn collect_sorted_frame_paths(frames_dir: &Path) -> Result<Vec<PathBuf>> {
    let mut frame_paths: Vec<PathBuf> = fs::read_dir(frames_dir)
        .with_context(|| format!("failed to read {}", frames_dir.display()))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        })
        .collect();

    frame_paths.sort_by(|a, b| {
        let an = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let bn = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
        natural_cmp(an, bn)
    });

    Ok(frame_paths)
}

fn decode_frame(path: &Path) -> Result<RgbaImage> {
    image::open(path)
        .with_context(|| format!("failed to decode {}", path.display()))
        .map(|img| img.to_rgba8())
}

fn render_session(cfg: RenderConfig, color: bool) -> Result<()> {
    validate_render_args(cfg.auto_zoom, cfg.fps, cfg.speed)?;
    let trim_bounds = match cfg.trim.as_deref() {
        Some(spec) => Some(parse_trim_range(spec)?),
        None => None,
    };

    let t0 = Instant::now();
    let frames_dir = cfg.session.join("frames");
    let all_frame_paths = collect_sorted_frame_paths(&frames_dir)?;
    if all_frame_paths.is_empty() {
        bail!("no PNG frames found in {}", frames_dir.display());
    }

    let session_data = SessionData::load_or_default(&cfg.session)?;
    let preset_spec = cfg.preset.spec();
    let theme_spec = cfg.theme.spec();
    let render_fps = cfg.fps.unwrap_or(session_data.meta.fps.max(1));

    // Resolve per-frame timestamps (from recorded `frame_times_ms` if complete, else synthetic)
    let raw_times: Vec<u64> = if session_data.frame_times_ms.len() == all_frame_paths.len() {
        session_data.frame_times_ms.clone()
    } else {
        (0..all_frame_paths.len())
            .map(|i| (i as u64) * 1000 / (render_fps as u64))
            .collect()
    };

    // Solve camera path over full timeline first so spring velocity is accurate, then apply --trim
    let full_cam_path = solve_camera_path_with_times(
        all_frame_paths.len(),
        render_fps,
        Some(&raw_times),
        &session_data.events,
        cfg.auto_zoom,
    );

    let (frame_paths, cam_path, frame_times_ms): (Vec<PathBuf>, Vec<CameraFrame>, Vec<u64>) =
        if let Some((start_ms, end_ms)) = trim_bounds {
            let mut sel_paths = Vec::new();
            let mut sel_cams = Vec::new();
            let mut sel_times = Vec::new();
            for ((p, mut c), t) in all_frame_paths
                .into_iter()
                .zip(full_cam_path)
                .zip(raw_times)
            {
                if start_ms.is_some_and(|s| t < s) {
                    continue;
                }
                if end_ms.is_some_and(|e| t > e) {
                    continue;
                }
                let shifted_t = t.saturating_sub(start_ms.unwrap_or(0));
                c.time_ms = shifted_t;
                sel_paths.push(p);
                sel_cams.push(c);
                sel_times.push(shifted_t);
            }
            if sel_paths.is_empty() {
                bail!("--trim range excluded all frames");
            }
            (sel_paths, sel_cams, sel_times)
        } else {
            (all_frame_paths, full_cam_path, raw_times)
        };

    // Inspect first frame dimensions to pre-render the static studio stage ONCE
    let first_raw = decode_frame(&frame_paths[0])?;
    let (src_w, src_h) = first_raw.dimensions();
    drop(first_raw);

    let compose_opts = ComposeOptions {
        theme: theme_spec,
        padding: cfg.padding,
        max_width: preset_spec.max_width,
        show_keys: cfg.keys,
        show_viewfinder: cfg.viewfinder,
        show_cursor: cfg.cursor,
        hide_titlebar: cfg.hide_titlebar,
        window_chrome: cfg.window_chrome,
        watermark: cfg.watermark,
    };
    let stage_cache = StageCache::new(src_w, src_h, &compose_opts);

    let num_frames = frame_paths.len();

    // Save peak-zoom (or midpoint if flat) still frame directly without holding all raw frames
    if let Some(still_path) = cfg.still_out {
        let peak_idx = select_still_frame_index(&cam_path);
        let raw_still = decode_frame(&frame_paths[peak_idx])?;
        let composed_still = compose_frame_cached(
            &stage_cache,
            &raw_still,
            &cam_path[peak_idx],
            peak_idx,
            render_fps,
            &compose_opts,
        );
        if let Some(parent) = still_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        composed_still.save(&still_path)?;
        println!(
            "{} Saved peak-zoom frame #{:02} ({:.2}x) -> {}",
            styled("STILL", "\x1b[1;36m", color),
            peak_idx,
            cam_path[peak_idx].zoom,
            still_path.display()
        );
    }

    let export_opts = ExportOptions {
        fps: render_fps,
        preset: preset_spec,
        frame_times_ms: Some(frame_times_ms),
        speed_factor: cfg.speed,
        allow_over_budget: cfg.allow_over_budget,
    };

    // Bounded-memory streaming pipeline
    let stats = if num_frames <= IN_MEMORY_COMPOSE_THRESHOLD && cfg.format == OutputFormat::Gif {
        let mut composed: Vec<RgbaImage> = Vec::with_capacity(num_frames);
        for batch_start in (0..num_frames).step_by(STREAM_BATCH_SIZE) {
            let batch_end = (batch_start + STREAM_BATCH_SIZE).min(num_frames);
            let batch_composed: Vec<RgbaImage> = (batch_start..batch_end)
                .into_par_iter()
                .map(|idx| -> Result<RgbaImage> {
                    let raw = decode_frame(&frame_paths[idx])?;
                    Ok(compose_frame_cached(
                        &stage_cache,
                        &raw,
                        &cam_path[idx],
                        idx,
                        render_fps,
                        &compose_opts,
                    ))
                })
                .collect::<Result<Vec<_>>>()?;
            composed.extend(batch_composed);
        }
        export_media_streaming(
            cfg.format,
            composed.len(),
            |i| Ok(composed[i].clone()),
            &export_opts,
            &cfg.out,
        )?
    } else {
        struct BatchCache {
            start: usize,
            frames: Vec<RgbaImage>,
        }
        let cache_state = Mutex::new(BatchCache {
            start: usize::MAX,
            frames: Vec::new(),
        });

        export_media_streaming(
            cfg.format,
            num_frames,
            |idx| -> Result<RgbaImage> {
                let mut guard = cache_state
                    .lock()
                    .map_err(|_| anyhow::anyhow!("batch cache lock poisoned"))?;
                if idx >= guard.start && idx < guard.start.saturating_add(guard.frames.len()) {
                    return Ok(guard.frames[idx - guard.start].clone());
                }
                let batch_start = (idx / STREAM_BATCH_SIZE) * STREAM_BATCH_SIZE;
                let batch_end = (batch_start + STREAM_BATCH_SIZE).min(num_frames);
                let batch: Vec<RgbaImage> = (batch_start..batch_end)
                    .into_par_iter()
                    .map(|i| -> Result<RgbaImage> {
                        let raw = decode_frame(&frame_paths[i])?;
                        Ok(compose_frame_cached(
                            &stage_cache,
                            &raw,
                            &cam_path[i],
                            i,
                            render_fps,
                            &compose_opts,
                        ))
                    })
                    .collect::<Result<Vec<_>>>()?;
                let img = batch[idx - batch_start].clone();
                guard.start = batch_start;
                guard.frames = batch;
                Ok(img)
            },
            &export_opts,
            &cfg.out,
        )?
    };

    if stats.over_budget {
        eprintln!(
            "{} output ({:.2} MB) exceeded preset `{}` budget ({:.2} MB); written because --allow-over-budget was set.",
            styled("WARNING:", "\x1b[1;33m", use_color_stderr()),
            stats.bytes as f64 / 1_000_000.0,
            preset_spec.id,
            preset_spec.max_bytes as f64 / 1_000_000.0
        );
    }

    let total_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let kb = (stats.bytes as f64) / 1_000.0;
    let mb = (stats.bytes as f64) / 1_000_000.0;

    println!(
        "{} {} [{}] · {} · {}x{} · {} frames @ {} fps · {:.0} ms ({} pass)",
        styled(" EXPORTED ", "\x1b[1;42;30m", color),
        cfg.out.display(),
        cfg.format.as_str().to_uppercase(),
        styled(&format!("{:.2} MB ({:.0} KB)", mb, kb), "\x1b[1m", color),
        stats.width,
        stats.height,
        stats.frames_written,
        stats.fps_effective,
        total_ms,
        stats.passes
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_sort_orders_numeric_frame_names_correctly() {
        let mut names = vec![
            "frame_10.png",
            "frame_2.png",
            "frame_1.png",
            "frame_100.png",
            "frame_000003.png",
        ];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            vec![
                "frame_1.png",
                "frame_2.png",
                "frame_000003.png",
                "frame_10.png",
                "frame_100.png"
            ]
        );
    }

    #[test]
    fn parse_trim_range_handles_open_and_closed_intervals() {
        assert_eq!(
            parse_trim_range("1.0..4.5").unwrap(),
            (Some(1000), Some(4500))
        );
        assert_eq!(parse_trim_range("..3.0").unwrap(), (None, Some(3000)));
        assert_eq!(parse_trim_range("1.5..").unwrap(), (Some(1500), None));
        assert!(parse_trim_range("4.0..2.0").is_err());
        assert!(parse_trim_range("NaN..2.0").is_err());
        assert!(parse_trim_range("invalid").is_err());
    }

    #[test]
    fn validate_args_rejects_nan_and_zero_values() {
        assert!(validate_render_args(f32::NAN, Some(10), 1.0).is_err());
        assert!(validate_render_args(f32::INFINITY, Some(10), 1.0).is_err());
        assert!(validate_render_args(1.65, Some(0), 1.0).is_err());
        assert!(validate_render_args(1.65, Some(10), 0.0).is_err());
        assert!(validate_render_args(1.65, Some(10), f32::NAN).is_err());
        assert!(validate_record_args(f32::NAN, 12).is_err());
        assert!(validate_record_args(-1.0, 12).is_err());
        assert!(validate_record_args(5.0, 0).is_err());
    }
}
