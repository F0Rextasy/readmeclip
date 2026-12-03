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
    assert!(rtxt.contains("--format"));
    assert!(rtxt.contains("--from-video"));
    assert!(rtxt.contains("--hide-titlebar"));
    assert!(rtxt.contains("--window-chrome"));
    assert!(rtxt.contains("--watermark"));

    assert!(
        txt.contains("import-trace"),
        "missing import-trace subcommand in help"
    );

    let record_help = Command::new(readmeclip_bin())
        .args(["record", "--help"])
        .output()
        .unwrap();
    let rec_txt = String::from_utf8_lossy(&record_help.stdout);
    assert!(rec_txt.contains("--window"));
    assert!(rec_txt.contains("--region"));
    assert!(rec_txt.contains("--fullscreen"));
}

#[test]
fn cli_import_trace_and_full_studio_render_pipeline() {
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::CompressionMethod;

    let dir = temp_test_dir("cli_playwright_e2e");
    let zip_path = dir.join("playwright-trace.zip");
    let session_dir = dir.join("trace_session");
    let gif_out = dir.join("trace_demo.gif");
    let still_out = dir.join("trace_hero.png");

    // Encode 3 synthetic frames (2 JPEG + 1 PNG) into a valid Playwright trace ZIP
    let mut jpegs = Vec::new();
    for idx in 0..2u32 {
        let img = image::DynamicImage::ImageRgba8(make_synthetic_frame(480, 300, idx));
        let mut cursor = std::io::Cursor::new(Vec::new());
        img.to_rgb8()
            .write_to(&mut cursor, image::ImageFormat::Jpeg)
            .unwrap();
        jpegs.push(cursor.into_inner());
    }
    let png_img = image::DynamicImage::ImageRgba8(make_synthetic_frame(480, 300, 2));
    let mut png_cursor = std::io::Cursor::new(Vec::new());
    png_img
        .write_to(&mut png_cursor, image::ImageFormat::Png)
        .unwrap();
    let png_bytes = png_cursor.into_inner();

    let trace_ndjson = concat!(
        r#"{"type":"context-options","title":"Playwright CI E2E","options":{"viewport":{"width":480,"height":300}}}"#,
        "\n",
        r#"{"type":"screencast-frame","sha1":"sc0.jpeg","timestamp":5000.0,"width":480,"height":300}"#,
        "\n",
        r#"{"type":"before","method":"hover","startTime":5050.0,"point":{"x":120,"y":90}}"#,
        "\n",
        r#"{"type":"before","method":"click","startTime":5120.0,"point":{"x":280,"y":160}}"#,
        "\n",
        r#"{"type":"before","method":"press","startTime":5180.0,"params":{"key":"Meta+Shift+p"}}"#,
        "\n",
        r#"{"type":"screencast-frame","sha1":"sc1.jpeg","timestamp":5200.0,"width":480,"height":300}"#,
        "\n",
        r#"{"type":"screencast-frame","sha1":"sc2.png","timestamp":5400.0,"width":480,"height":300}"#,
        "\n"
    );

    {
        let f = fs::File::create(&zip_path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zw.start_file("0-trace.trace", opts).unwrap();
        zw.write_all(trace_ndjson.as_bytes()).unwrap();
        zw.start_file("resources/sc0.jpeg", opts).unwrap();
        zw.write_all(&jpegs[0]).unwrap();
        zw.start_file("resources/sc1.jpeg", opts).unwrap();
        zw.write_all(&jpegs[1]).unwrap();
        zw.start_file("resources/sc2.png", opts).unwrap();
        zw.write_all(&png_bytes).unwrap();
        zw.finish().unwrap();
    }

    let import_out = Command::new(readmeclip_bin())
        .args([
            "import-trace",
            zip_path.to_str().unwrap(),
            "--out",
            session_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(
        import_out.status.code(),
        Some(0),
        "import-trace stderr={}",
        String::from_utf8_lossy(&import_out.stderr)
    );
    let import_stdout = String::from_utf8_lossy(&import_out.stdout);
    assert!(import_stdout.contains("3 frames"));
    assert!(import_stdout.contains("1 clicks"));
    assert!(import_stdout.contains("1 keys"));

    let render_out = Command::new(readmeclip_bin())
        .args([
            "render",
            session_dir.to_str().unwrap(),
            "--theme",
            "cinema",
            "--auto-zoom",
            "1.5",
            "--window-chrome",
            "--watermark",
            "--keys",
            "--cursor",
            "--viewfinder",
            "--still-out",
            still_out.to_str().unwrap(),
            "--out",
            gif_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(
        render_out.status.code(),
        Some(0),
        "render stderr={}",
        String::from_utf8_lossy(&render_out.stderr)
    );
    assert!(fs::read(&gif_out).unwrap().starts_with(b"GIF89a"));
    assert!(fs::read(&still_out)
        .unwrap()
        .starts_with(&[0x89, b'P', b'N', b'G']));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_render_from_video_pure_rust_gif_rewraps_without_ffmpeg() {
    let dir = temp_test_dir("cli_from_gif");
    let frames_dir = dir.join("base_session").join("frames");
    fs::create_dir_all(&frames_dir).unwrap();
    for idx in 0..4u32 {
        make_synthetic_frame(280, 180, idx)
            .save(frames_dir.join(format!("frame_{:06}.png", idx)))
            .unwrap();
    }

    let base_gif = dir.join("base.gif");
    let base_out = Command::new(readmeclip_bin())
        .args([
            "render",
            dir.join("base_session").to_str().unwrap(),
            "--padding",
            "0",
            "--auto-zoom",
            "1.0",
            "--out",
            base_gif.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(base_out.status.code(), Some(0));

    let rewrapped_gif = dir.join("rewrapped.gif");
    let from_out = Command::new(readmeclip_bin())
        .args([
            "render",
            "--from-video",
            base_gif.to_str().unwrap(),
            "--theme",
            "paper",
            "--window-chrome",
            "--watermark",
            "--out",
            rewrapped_gif.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(
        from_out.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&from_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&from_out.stdout);
    assert!(stdout.contains("Imported 4 frames"));
    assert!(fs::read(&rewrapped_gif).unwrap().starts_with(b"GIF89a"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_render_hide_titlebar_window_chrome_and_watermark_dimensions() {
    let dir = temp_test_dir("cli_chrome_crop");
    let frames_dir = dir.join("session").join("frames");
    fs::create_dir_all(&frames_dir).unwrap();
    for idx in 0..3u32 {
        make_synthetic_frame(360, 220, idx)
            .save(frames_dir.join(format!("frame_{:06}.png", idx)))
            .unwrap();
    }

    let gif_out = dir.join("styled.gif");
    let still_out = dir.join("styled.png");
    let out = Command::new(readmeclip_bin())
        .args([
            "render",
            dir.join("session").to_str().unwrap(),
            "--padding",
            "20",
            "--hide-titlebar",
            "30",
            "--window-chrome",
            "--watermark",
            "--auto-zoom",
            "1.0",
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
    let still = image::open(&still_out).unwrap();
    // Width = 360 + 2*20 = 400; Height = (220 - 30) + 28 (chrome) + 2*20 = 258
    assert_eq!(still.width(), 400);
    assert_eq!(still.height(), 258);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_render_rejects_ffmpeg_flag_and_protocol_injection() {
    let dir = temp_test_dir("cli_ffmpeg_inj");
    let frames_dir = dir.join("session").join("frames");
    fs::create_dir_all(&frames_dir).unwrap();
    make_synthetic_frame(200, 140, 0)
        .save(frames_dir.join("frame_000000.png"))
        .unwrap();

    for (fmt, unsafe_out) in [
        ("mp4", "concat:a.mp4|b.mp4"),
        ("webm", "http://evil.invalid/out.webm"),
        ("webp", "file:///tmp/evil.webp"),
    ] {
        let out = Command::new(readmeclip_bin())
            .args([
                "render",
                dir.join("session").to_str().unwrap(),
                "--format",
                fmt,
                "--out",
                unsafe_out,
            ])
            .output()
            .unwrap();
        assert_ne!(
            out.status.code(),
            Some(0),
            "expected unsafe --out `{}` to fail",
            unsafe_out
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("protocol") || stderr.contains("refusing"),
            "unexpected stderr for `{}`: {}",
            unsafe_out,
            stderr
        );
    }

    // Passing both <session> and --from-video must fail cleanly
    let both = Command::new(readmeclip_bin())
        .args([
            "render",
            dir.join("session").to_str().unwrap(),
            "--from-video",
            dir.join("dummy.gif").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_ne!(both.status.code(), Some(0));

    // Passing neither <session> nor --from-video must fail cleanly
    let neither = Command::new(readmeclip_bin())
        .args(["render", "--out", dir.join("x.gif").to_str().unwrap()])
        .output()
        .unwrap();
    assert_ne!(neither.status.code(), Some(0));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_record_validates_capture_targets_and_region_format() {
    let dir = temp_test_dir("cli_record_args");
    let out_dir = dir.join("rec");

    // Missing target
    let none = Command::new(readmeclip_bin())
        .args(["record", "--out", out_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert_ne!(none.status.code(), Some(0));

    // Mutually exclusive targets
    let conflict = Command::new(readmeclip_bin())
        .args([
            "record",
            "--window",
            "Terminal",
            "--fullscreen",
            "--out",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_ne!(conflict.status.code(), Some(0));

    // Invalid region syntax
    let bad_region = Command::new(readmeclip_bin())
        .args([
            "record",
            "--region",
            "10,20,0,100",
            "--out",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_ne!(bad_region.status.code(), Some(0));

    let _ = fs::remove_dir_all(&dir);
}
