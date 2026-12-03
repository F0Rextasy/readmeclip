use std::fs;
use std::path::PathBuf;
use std::process::Command;

use image::{Rgba, RgbaImage};

fn readmeclip_bin() -> &'static str {
    env!("CARGO_BIN_EXE_readmeclip")
}

fn temp_test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("readmeclip_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_synthetic_frame(w: u32, h: u32, idx: u32) -> RgbaImage {
    let mut img = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let is_header = y < (h / 10).max(4);
            let col = if is_header {
                Rgba([30, 32, 38, 255])
            } else if (x + idx * 12) % 40 < 2 {
                Rgba([45, 50, 62, 255])
            } else {
                Rgba([16, 18, 24, 255])
            };
            img.put_pixel(x, y, col);
        }
    }
    img
}

#[test]
fn end_to_end_render_cinema_auto_zoom_under_5mb_budget() {
    let dir = temp_test_dir("e2e_cinema");
    let frames_dir = dir.join("session").join("frames");
    fs::create_dir_all(&frames_dir).unwrap();

    for idx in 0..8u32 {
        make_synthetic_frame(640, 380, idx)
            .save(frames_dir.join(format!("frame_{:06}.png", idx)))
            .unwrap();
    }

    let events_json = r#"{
  "meta": { "fps": 10, "width": 640, "height": 380, "window_title": "demo" },
  "events": [
    { "time_ms": 100, "x": 0.35, "y": 0.45, "kind": "click", "zoom": 1.65, "key": "Ctrl + K" },
    { "time_ms": 500, "x": 0.65, "y": 0.55, "kind": "move" }
  ]
}"#;
    fs::write(dir.join("session").join("events.json"), events_json).unwrap();

    let gif_out = dir.join("demo.gif");
    let still_out = dir.join("hero.png");

    let out = Command::new(readmeclip_bin())
        .args([
            "render",
            dir.join("session").to_str().unwrap(),
            "--theme",
            "cinema",
            "--auto-zoom",
            "1.65",
            "--keys",
            "--viewfinder",
            "--cursor",
            "--preset",
            "github-5mb",
            "--still-out",
            still_out.to_str().unwrap(),
            "--out",
            gif_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();

    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let gif_bytes = fs::read(&gif_out).unwrap();
    assert!(gif_bytes.starts_with(b"GIF89a"));
    assert!(gif_bytes.len() <= 5_000_000);
    assert!(still_out.exists());
    let still_bytes = fs::read(&still_out).unwrap();
    assert!(still_bytes.starts_with(&[0x89, b'P', b'N', b'G']));

    let presets_out = Command::new(readmeclip_bin())
        .arg("presets")
        .output()
        .unwrap();
    assert_eq!(presets_out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&presets_out.stdout).contains("github-5mb"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn render_supports_trim_and_speed_flags() {
    let dir = temp_test_dir("trim_speed");
    let frames_dir = dir.join("session").join("frames");
    fs::create_dir_all(&frames_dir).unwrap();

    for idx in 0..10u32 {
        make_synthetic_frame(320, 200, idx)
            .save(frames_dir.join(format!("frame_{:06}.png", idx)))
            .unwrap();
    }

    let events_json = r#"{
  "meta": { "fps": 10, "width": 320, "height": 200, "window_title": "trim-demo" },
  "events": []
}"#;
    fs::write(dir.join("session").join("events.json"), events_json).unwrap();

    let gif_out = dir.join("trimmed.gif");
    let out = Command::new(readmeclip_bin())
        .args([
            "render",
            dir.join("session").to_str().unwrap(),
            "--trim",
            "0.2..0.7",
            "--speed",
            "1.5",
            "--out",
            gif_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();

    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    // 0.2s..0.7s at 10fps = frames 2,3,4,5,6,7 => 6 frames
    assert!(
        stdout.contains("6 frames"),
        "expected 6 trimmed frames, got stdout: {}",
        stdout
    );
    assert!(fs::read(&gif_out).unwrap().starts_with(b"GIF89a"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn render_handles_tiny_frames_and_mixed_dimensions_without_panic() {
    let dir = temp_test_dir("tiny_mixed");
    let frames_dir = dir.join("session").join("frames");
    fs::create_dir_all(&frames_dir).unwrap();

    make_synthetic_frame(48, 48, 0)
        .save(frames_dir.join("frame_0.png"))
        .unwrap();
    make_synthetic_frame(96, 64, 1)
        .save(frames_dir.join("frame_1.png"))
        .unwrap();
    make_synthetic_frame(12, 10, 2)
        .save(frames_dir.join("frame_2.png"))
        .unwrap();

    let gif_out = dir.join("tiny.gif");
    let out = Command::new(readmeclip_bin())
        .args([
            "render",
            dir.join("session").to_str().unwrap(),
            "--padding",
            "0",
            "--viewfinder",
            "--keys",
            "--cursor",
            "--out",
            gif_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();

    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(fs::read(&gif_out).unwrap().starts_with(b"GIF89a"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn render_rejects_nan_auto_zoom_and_invalid_speed() {
    let dir = temp_test_dir("reject_nan");
    let frames_dir = dir.join("session").join("frames");
    fs::create_dir_all(&frames_dir).unwrap();
    make_synthetic_frame(160, 120, 0)
        .save(frames_dir.join("frame_000000.png"))
        .unwrap();

    let out_nan = Command::new(readmeclip_bin())
        .args([
            "render",
            dir.join("session").to_str().unwrap(),
            "--auto-zoom",
            "NaN",
            "--out",
            dir.join("a.gif").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_ne!(out_nan.status.code(), Some(0));

    let out_speed = Command::new(readmeclip_bin())
        .args([
            "render",
            dir.join("session").to_str().unwrap(),
            "--speed",
            "0",
            "--out",
            dir.join("b.gif").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_ne!(out_speed.status.code(), Some(0));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn render_all_four_themes_and_natural_numeric_frame_order() {
    let dir = temp_test_dir("themes_nat");
    let frames_dir = dir.join("session").join("frames");
    fs::create_dir_all(&frames_dir).unwrap();

    // Unpadded frame_1..frame_10 to verify natural numeric sort
    for idx in 1..=10u32 {
        make_synthetic_frame(280, 180, idx)
            .save(frames_dir.join(format!("frame_{}.png", idx)))
            .unwrap();
    }
    let events_json = r#"{
  "meta": { "fps": 10, "width": 280, "height": 180, "window_title": "themes" },
  "events": [
    { "time_ms": 200, "x": 0.5, "y": 0.5, "kind": "key", "key": "Ctrl + Shift + P" }
  ]
}"#;
    fs::write(dir.join("session").join("events.json"), events_json).unwrap();

    for theme in ["cinema", "carbon", "paper", "coral"] {
        let gif_out = dir.join(format!("{}.gif", theme));
        let out = Command::new(readmeclip_bin())
            .args([
                "render",
                dir.join("session").to_str().unwrap(),
                "--theme",
                theme,
                "--keys",
                "--viewfinder",
                "--out",
                gif_out.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "theme={} stderr={}",
            theme,
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(fs::read(&gif_out).unwrap().starts_with(b"GIF89a"));
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn render_flat_zoom_still_out_and_no_color_env() {
    let dir = temp_test_dir("flat_no_color");
    let frames_dir = dir.join("session").join("frames");
    fs::create_dir_all(&frames_dir).unwrap();

    for idx in 0..6u32 {
        make_synthetic_frame(300, 180, idx)
            .save(frames_dir.join(format!("frame_{:06}.png", idx)))
            .unwrap();
    }

    let gif_out = dir.join("flat.gif");
    let still_out = dir.join("mid.png");
    let out = Command::new(readmeclip_bin())
        .env("NO_COLOR", "1")
        .args([
            "render",
            dir.join("session").to_str().unwrap(),
            "--auto-zoom",
            "1.0",
            "--still-out",
            still_out.to_str().unwrap(),
            "--out",
            gif_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();

    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    // Midpoint of 6 frames is #03
    assert!(
        stdout.contains("#03"),
        "expected midpoint frame #03 on flat zoom, got: {}",
        stdout
    );
    // NO_COLOR must suppress ANSI escapes
    assert!(
        !stdout.contains("\x1b["),
        "unexpected ANSI escape in output"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn render_respects_frame_times_ms_in_events_json() {
    let dir = temp_test_dir("frame_times");
    let frames_dir = dir.join("session").join("frames");
    fs::create_dir_all(&frames_dir).unwrap();

    for idx in 0..4u32 {
        make_synthetic_frame(320, 200, idx)
            .save(frames_dir.join(format!("frame_{:06}.png", idx)))
            .unwrap();
    }

    let events_json = r#"{
  "meta": { "fps": 12, "width": 320, "height": 200, "window_title": "sync" },
  "frame_times_ms": [0, 400, 900, 1400],
  "events": [
    { "time_ms": 850, "x": 0.4, "y": 0.5, "kind": "click", "zoom": 1.65, "key": "Enter" }
  ]
}"#;
    fs::write(dir.join("session").join("events.json"), events_json).unwrap();

    let gif_out = dir.join("sync.gif");
    let out = Command::new(readmeclip_bin())
        .args([
            "render",
            dir.join("session").to_str().unwrap(),
            "--keys",
            "--cursor",
            "--viewfinder",
            "--out",
            gif_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();

    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(fs::read(&gif_out).unwrap().starts_with(b"GIF89a"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_help_lists_shoot_subcommand_and_trim_speed_flags() {
    let help = Command::new(readmeclip_bin())
        .arg("--help")
        .output()
        .unwrap();
    assert_eq!(help.status.code(), Some(0));
    let txt = String::from_utf8_lossy(&help.stdout);
    assert!(txt.contains("shoot"), "missing shoot subcommand in help");
    assert!(txt.contains("render"), "missing render subcommand in help");

    let render_help = Command::new(readmeclip_bin())
        .args(["render", "--help"])
        .output()
        .unwrap();
    let rtxt = String::from_utf8_lossy(&render_help.stdout);
    assert!(rtxt.contains("--trim"));
    assert!(rtxt.contains("--speed"));
    assert!(rtxt.contains("--allow-over-budget"));
}
