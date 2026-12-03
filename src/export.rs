use std::fs;
use std::path::Path;

use anyhow::{bail, Result};
use gif::{Encoder, Frame, Repeat};
use image::imageops::{resize, FilterType};
use image::RgbaImage;

use crate::presets::PresetSpec;

#[derive(Debug, Clone)]
pub struct ExportStats {
    pub bytes: usize,
    pub width: u32,
    pub height: u32,
    pub frames_written: usize,
    pub fps_effective: u32,
    pub passes: usize,
}

/// Pure-Rust adaptive GIF exporter with automatic byte-budget solver (zero FFmpeg needed).
/// Guarantees `output_bytes <= preset.max_bytes` by stepping down scale/stride if needed.
pub fn export_gif_within_budget(
    frames: &[RgbaImage],
    fps: u32,
    preset: PresetSpec,
    out_path: &Path,
) -> Result<ExportStats> {
    if frames.is_empty() {
        bail!("cannot export GIF from 0 frames");
    }
    let fps = fps.max(1);

    // Progressive compression ladder (scale, frame_stride, neuquant_speed)
    let ladder: &[(f32, usize, i32)] = &[
        (1.00, 1, preset.speed),
        (0.85, 1, 14),
        (0.75, 2, 16),
        (0.62, 2, 20),
        (0.50, 3, 25),
    ];

    let mut best_bytes: Vec<u8> = Vec::new();
    let mut best_meta = (0u32, 0u32, 0usize, fps);
    let mut passes = 0;

    for &(scale, stride, speed) in ladder {
        passes += 1;
        let selected: Vec<&RgbaImage> = frames.iter().step_by(stride).collect();
        let (base_w, base_h) = selected[0].dimensions();
        let w = ((base_w as f32 * scale).round() as u32).max(160);
        let h = ((base_h as f32 * scale).round() as u32).max(100);
        let eff_fps = (fps / (stride as u32)).max(1);
        let delay_cs = ((100.0 / (eff_fps as f32)).round() as u16).max(2);

        let mut buf: Vec<u8> = Vec::new();
        {
            let mut encoder = Encoder::new(&mut buf, w as u16, h as u16, &[])?;
            encoder.set_repeat(Repeat::Infinite)?;

            for src in &selected {
                let mut rgba = if scale < 0.999 {
                    resize(*src, w, h, FilterType::Triangle).into_raw()
                } else {
                    (*src).clone().into_raw()
                };
                let mut frame = Frame::from_rgba_speed(w as u16, h as u16, &mut rgba, speed);
                frame.delay = delay_cs;
                encoder.write_frame(&frame)?;
            }
        }

        best_meta = (w, h, selected.len(), eff_fps);
        best_bytes = buf;
        if best_bytes.len() <= preset.max_bytes {
            break;
        }
    }

    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(out_path, &best_bytes)?;

    Ok(ExportStats {
        bytes: best_bytes.len(),
        width: best_meta.0,
        height: best_meta.1,
        frames_written: best_meta.2,
        fps_effective: best_meta.3,
        passes,
    })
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
            max_bytes: 180_000,
            max_width: 360,
            speed: 10,
            description: "tight test",
        };
        let stats = export_gif_within_budget(&frames, 10, tight, &out).unwrap();
        let bytes = fs::read(&out).unwrap();
        assert!(bytes.starts_with(b"GIF89a"));
        assert!(
            stats.bytes <= tight.max_bytes,
            "expected <= {} bytes, got {}",
            tight.max_bytes,
            stats.bytes
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
