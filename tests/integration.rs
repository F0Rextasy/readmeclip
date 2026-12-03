use std::fs;
use std::process::Command;

use image::{Rgba, RgbaImage};

fn readmeclip_bin() -> &'static str {
    env!("CARGO_BIN_EXE_readmeclip")
}

#[test]
fn end_to_end_render_cinema_auto_zoom_under_5mb_budget() {
    let dir = std::env::temp_dir().join(format!("readmeclip_e2e_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let frames_dir = dir.join("session").join("frames");
    fs::create_dir_all(&frames_dir).unwrap();

    // Generate 8 realistic synthetic UI frames
    for idx in 0..8u32 {
        let mut img = RgbaImage::new(640, 380);
        for y in 0..380 {
            for x in 0..640 {
                let is_header = y < 34;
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
        img.save(frames_dir.join(format!("frame_{:04}.png", idx)))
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
