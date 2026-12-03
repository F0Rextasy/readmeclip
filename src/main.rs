mod camera;
mod capture;
mod cli;
mod compositor;
mod export;
mod font;
mod presets;
mod telemetry;

use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use anyhow::{bail, Context, Result};
use clap::Parser;
use image::RgbaImage;
use rayon::prelude::*;

use crate::camera::solve_camera_path;
use crate::capture::{enable_windows_vt, list_visible_windows, record_window_session};
use crate::cli::{Cli, Command};
use crate::compositor::{compose_frame, ComposeOptions};
use crate::export::export_gif_within_budget;
use crate::presets::{PresetName, ThemeName};
use crate::telemetry::SessionData;

fn main() {
    enable_windows_vt();
    if let Err(err) = run() {
        eprintln!("\x1b[1;31mreadmeclip error:\x1b[0m {:#}", err);
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Command::Windows => {
            let wins = list_visible_windows()?;
            if wins.is_empty() {
                println!("No native capturable windows listed on this platform (use `readmeclip render <session>` for PNG sessions).");
                return Ok(());
            }
            println!(
                "\x1b[1;31mREC\x1b[0m \x1b[1mCapturable Windows ({})\x1b[0m\n",
                wins.len()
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
            duration,
            fps,
            out,
        } => {
            println!(
                "\x1b[1;41;97m REC \x1b[0m Recording window matching `{}` ({:.1}s @ {} fps) -> {}",
                window,
                duration,
                fps,
                out.display()
            );
            let count = record_window_session(&window, duration, fps, &out)?;
            println!(
                "\x1b[1;32mSaved {} raw frames + events.json\x1b[0m in {}",
                count,
                out.display()
            );
            Ok(())
        }

        Command::Render {
            session,
            out,
            still_out,
            auto_zoom,
            theme,
            preset,
            padding,
            keys,
            viewfinder,
            cursor,
            fps,
        } => {
            let t0 = Instant::now();
            let frames_dir = session.join("frames");
            let mut frame_paths: Vec<PathBuf> = fs::read_dir(&frames_dir)
                .with_context(|| format!("failed to read {}", frames_dir.display()))?
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| {
                    p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
                })
                .collect();
            frame_paths.sort();

            if frame_paths.is_empty() {
                bail!("no PNG frames found in {}", frames_dir.display());
            }

            let session_data = SessionData::load_or_default(&session)?;
            let preset_spec = preset.spec();
            let theme_spec = theme.spec();
            let render_fps = fps.unwrap_or(session_data.meta.fps.max(1));

            let raw_frames: Vec<RgbaImage> = frame_paths
                .par_iter()
                .map(|p| {
                    image::open(p)
                        .with_context(|| format!("failed to decode {}", p.display()))
                        .map(|img| img.to_rgba8())
                })
                .collect::<Result<Vec<_>>>()?;

            let cam_path = solve_camera_path(
                raw_frames.len(),
                render_fps,
                &session_data.events,
                auto_zoom,
            );

            let opts = ComposeOptions {
                theme: theme_spec,
                padding,
                max_width: preset_spec.max_width,
                show_keys: keys,
                show_viewfinder: viewfinder,
                show_cursor: cursor,
            };

            let composed: Vec<RgbaImage> = raw_frames
                .par_iter()
                .enumerate()
                .map(|(idx, src)| compose_frame(src, &cam_path[idx], idx, render_fps, &opts))
                .collect();

            if let Some(still_path) = still_out {
                // Pick the peak-zoom frame (or midpoint if zoom is flat) for crisp hero still
                let peak_idx = cam_path
                    .iter()
                    .enumerate()
                    .max_by(|(_, a), (_, b)| a.zoom.total_cmp(&b.zoom))
                    .map(|(i, _)| i)
                    .unwrap_or(composed.len() / 2);
                if let Some(parent) = still_path.parent() {
                    if !parent.as_os_str().is_empty() {
                        fs::create_dir_all(parent)?;
                    }
                }
                composed[peak_idx].save(&still_path)?;
                println!(
                    "\x1b[1;36mSTILL\x1b[0m Saved peak-zoom frame #{:02} ({:.2}x) -> {}",
                    peak_idx,
                    cam_path[peak_idx].zoom,
                    still_path.display()
                );
            }

            let stats = export_gif_within_budget(&composed, render_fps, preset_spec, &out)?;
            let total_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let kb = (stats.bytes as f64) / 1024.0;
            let mb = kb / 1024.0;

            println!(
                "\x1b[1;42;30m EXPORTED \x1b[0m {} · \x1b[1m{:.2} MB ({:.0} KB)\x1b[0m · {}x{} · {} frames @ {} fps · {:.0} ms ({} pass)",
                out.display(),
                mb,
                kb,
                stats.width,
                stats.height,
                stats.frames_written,
                stats.fps_effective,
                total_ms,
                stats.passes
            );
            Ok(())
        }

        Command::Presets => {
            println!("\x1b[1;31mREC\x1b[0m \x1b[1mExport Size Presets\x1b[0m");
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
            println!("\n\x1b[1;31mREC\x1b[0m \x1b[1mStudio Themes\x1b[0m");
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
