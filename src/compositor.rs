use image::imageops::{crop_imm, resize, FilterType};
use image::{Rgba, RgbaImage};

use crate::camera::{crop_rect, CameraFrame};
use crate::font::{blend_pixel, draw_text_scaled, text_width};
use crate::presets::ThemeSpec;

#[derive(Debug, Clone, Copy)]
pub struct ComposeOptions {
    pub theme: ThemeSpec,
    pub padding: u32,
    pub max_width: u32,
    pub show_keys: bool,
    pub show_viewfinder: bool,
    pub show_cursor: bool,
}

/// Pre-rendered static studio stage (gradient backdrop + corner glow + drop shadow)
/// cached once per session so per-frame compositing only clones the stage buffer.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct StageCache {
    pub backdrop: RgbaImage,
    pub pad: u32,
    pub inner_w: u32,
    pub inner_h: u32,
    pub out_w: u32,
    pub out_h: u32,
}

impl StageCache {
    pub fn new(src_w: u32, src_h: u32, opts: &ComposeOptions) -> Self {
        let safe_src_w = src_w.max(1);
        let safe_src_h = src_h.max(1);
        let max_width = opts.max_width.max(16);

        // Strictly enforce `out_w <= max_width` even when padding is large.
        let pad = opts.padding.min(max_width.saturating_sub(16) / 2);
        let max_inner_w = max_width.saturating_sub(pad * 2).max(1);
        let inner_w = safe_src_w.min(max_inner_w).max(1);
        let inner_h = ((safe_src_h as f32) * (inner_w as f32 / safe_src_w as f32))
            .round()
            .max(1.0) as u32;
        let out_w = inner_w + pad * 2;
        let out_h = inner_h + pad * 2;

        // 1. Paint studio backdrop with subtle corner glow
        let mut backdrop = RgbaImage::new(out_w, out_h);
        let t = opts.theme;
        for y in 0..out_h {
            let fy = (y as f32) / (out_h.max(1) as f32);
            for x in 0..out_w {
                let fx = (x as f32) / (out_w.max(1) as f32);
                let mut r = t.bg_top[0] as f32 * (1.0 - fy) + t.bg_bottom[0] as f32 * fy;
                let mut g = t.bg_top[1] as f32 * (1.0 - fy) + t.bg_bottom[1] as f32 * fy;
                let mut b = t.bg_top[2] as f32 * (1.0 - fy) + t.bg_bottom[2] as f32 * fy;

                // Subtle radial accent glow near top-right
                let dx = fx - 0.85;
                let dy = fy - 0.12;
                let dist = (dx * dx + dy * dy).sqrt();
                let glow_k = (1.0 - (dist / 0.65)).clamp(0.0, 1.0).powi(2) * 0.14;
                r = (r * (1.0 - glow_k) + t.glow[0] as f32 * glow_k).clamp(0.0, 255.0);
                g = (g * (1.0 - glow_k) + t.glow[1] as f32 * glow_k).clamp(0.0, 255.0);
                b = (b * (1.0 - glow_k) + t.glow[2] as f32 * glow_k).clamp(0.0, 255.0);

                backdrop.put_pixel(x, y, Rgba([r as u8, g as u8, b as u8, 255]));
            }
        }

        // 2. Soft multi-step drop shadow behind the rounded window card
        if pad > 0 {
            let radius = 14.0_f32.min((inner_w.min(inner_h) as f32) * 0.5);
            let shadow_off_y = 10_i32;
            let shadow_spread = 18_i32;
            let win_x = pad as i32;
            let win_y = pad as i32;
            let sx0 = (win_x - shadow_spread).max(0) as u32;
            let sy0 = (win_y - shadow_spread + shadow_off_y).max(0) as u32;
            let sx1 = (win_x + inner_w as i32 + shadow_spread).min(out_w as i32) as u32;
            let sy1 =
                (win_y + inner_h as i32 + shadow_spread + shadow_off_y).min(out_h as i32) as u32;

            for y in sy0..sy1 {
                for x in sx0..sx1 {
                    let d = rounded_box_sdf(
                        x as f32 - (win_x as f32 + inner_w as f32 * 0.5),
                        y as f32 - (win_y as f32 + shadow_off_y as f32 + inner_h as f32 * 0.5),
                        inner_w as f32 * 0.5,
                        inner_h as f32 * 0.5,
                        radius,
                    );
                    if d < shadow_spread as f32 {
                        let k = (1.0 - (d.max(0.0) / shadow_spread as f32)).powi(2);
                        let alpha = (k * 125.0).round() as u8;
                        blend_pixel(backdrop.get_pixel_mut(x, y), Rgba([0, 0, 0, alpha]));
                    }
                }
            }
        }

        Self {
            backdrop,
            pad,
            inner_w,
            inner_h,
            out_w,
            out_h,
        }
    }
}

/// Composite a single studio frame using a pre-rendered `StageCache`.
pub fn compose_frame_cached(
    cache: &StageCache,
    src: &RgbaImage,
    cam: &CameraFrame,
    frame_idx: usize,
    fps: u32,
    opts: &ComposeOptions,
) -> RgbaImage {
    let (src_w, src_h) = src.dimensions();
    if src_w == 0 || src_h == 0 {
        return cache.backdrop.clone();
    }
    let (cx, cy, cw, ch) = crop_rect(src_w, src_h, cam);
    let pad = cache.pad;
    let inner_w = cache.inner_w;
    let inner_h = cache.inner_h;

    // 1. Crop & resample source window crisply with CatmullRom
    let cropped = crop_imm(src, cx, cy, cw, ch).to_image();
    let scaled = if cw == inner_w && ch == inner_h {
        cropped
    } else {
        resize(&cropped, inner_w, inner_h, FilterType::CatmullRom)
    };

    // 2. Clone cached backdrop + drop shadow (O(1) memcpy vs per-pixel trig/SDF)
    let mut canvas = cache.backdrop.clone();
    let t = opts.theme;

    // 3. Composite rounded window frame with crisp 1px metallic bezel and preserved source alpha
    let radius = 14.0_f32.min((inner_w.min(inner_h) as f32) * 0.5);
    let bezel_col = Rgba([t.bezel[0], t.bezel[1], t.bezel[2], 235]);
    let half_w = inner_w as f32 * 0.5;
    let half_h = inner_h as f32 * 0.5;
    let r_margin = (radius.ceil() as u32) + 3;

    for ly in 0..inner_h {
        let near_y = ly < r_margin || ly + r_margin >= inner_h;
        for lx in 0..inner_w {
            let near_x = lx < r_margin || lx + r_margin >= inner_w;
            if !near_x && !near_y {
                // Interior pixel: skip SDF, preserve source alpha directly
                let px = *scaled.get_pixel(lx, ly);
                let dst = canvas.get_pixel_mut(pad + lx, pad + ly);
                blend_pixel(dst, px);
                continue;
            }
            let d = rounded_box_sdf(
                lx as f32 + 0.5 - half_w,
                ly as f32 + 0.5 - half_h,
                half_w,
                half_h,
                radius,
            );
            if d <= 0.5 {
                let cov = (0.5 - d).clamp(0.0, 1.0);
                let mut px = *scaled.get_pixel(lx, ly);
                let src_a = (px[3] as f32) / 255.0;
                px[3] = (cov * src_a * 255.0).round() as u8;
                let dst = canvas.get_pixel_mut(pad + lx, pad + ly);
                blend_pixel(dst, px);
                if d > -1.35 {
                    let mut bc = bezel_col;
                    bc[3] = (cov * 210.0).round() as u8;
                    blend_pixel(dst, bc);
                }
            }
        }
    }

    // Helper to map normalized source coords (0..1) through active camera crop into stage coords
    let map_norm = |nx: f32, ny: f32| -> Option<(i32, i32)> {
        if !nx.is_finite() || !ny.is_finite() {
            return None;
        }
        let sx = nx * (src_w as f32);
        let sy = ny * (src_h as f32);
        let rx = (sx - cx as f32) / (cw.max(1) as f32);
        let ry = (sy - cy as f32) / (ch.max(1) as f32);
        if (-0.02..=1.02).contains(&rx) && (-0.02..=1.02).contains(&ry) {
            Some((
                pad as i32 + (rx * inner_w as f32).round() as i32,
                pad as i32 + (ry * inner_h as f32).round() as i32,
            ))
        } else {
            None
        }
    };

    // 4. Coral click ripple + crisp vector cursor
    if opts.show_cursor {
        if let Some((rx, ry, progress)) = cam.click_ripple {
            if let Some((px, py)) = map_norm(rx, ry) {
                let ring_r = 8.0 + progress * 34.0;
                let alpha = ((1.0 - progress) * 230.0).round() as u8;
                draw_ring(
                    &mut canvas,
                    px,
                    py,
                    ring_r,
                    2.6,
                    Rgba([t.accent[0], t.accent[1], t.accent[2], alpha]),
                );
            }
        }
        if let Some((mx, my)) = cam.cursor {
            if let Some((px, py)) = map_norm(mx, my) {
                draw_cursor(&mut canvas, px, py);
            }
        }
    }

    // 5. Bottom-center keystroke overlay pill (positioned cleanly inside window with no bezel overlap)
    if opts.show_keys {
        if let Some(label) = &cam.key_label {
            draw_keystroke_pill(&mut canvas, label, t, pad, inner_h);
        }
    }

    // 6. Cinema Viewfinder L-brackets + live REC timecode & zoom indicator
    if opts.show_viewfinder {
        draw_viewfinder_hud(&mut canvas, cam.time_ms, frame_idx, fps, cam.zoom, t);
    }

    canvas
}

/// Convenience wrapper for single-frame compositing (builds a one-off `StageCache`).
#[allow(dead_code)]
pub fn compose_frame(
    src: &RgbaImage,
    cam: &CameraFrame,
    frame_idx: usize,
    fps: u32,
    opts: &ComposeOptions,
) -> RgbaImage {
    let (src_w, src_h) = src.dimensions();
    let cache = StageCache::new(src_w, src_h, opts);
    compose_frame_cached(&cache, src, cam, frame_idx, fps, opts)
}

#[inline]
fn blend_at(img: &mut RgbaImage, x: u32, y: u32, col: Rgba<u8>) {
    if x < img.width() && y < img.height() {
        blend_pixel(img.get_pixel_mut(x, y), col);
    }
}

fn rounded_box_sdf(px: f32, py: f32, bx: f32, by: f32, r: f32) -> f32 {
    let qx = px.abs() - bx + r;
    let qy = py.abs() - by + r;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

fn draw_ring(img: &mut RgbaImage, cx: i32, cy: i32, radius: f32, thickness: f32, color: Rgba<u8>) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let bound = (radius + thickness + 2.0).ceil() as i32;
    for dy in -bound..=bound {
        for dx in -bound..=bound {
            let px = cx + dx;
            let py = cy + dy;
            if px < 0 || py < 0 || px >= w || py >= h {
                continue;
            }
            let dist = ((dx * dx + dy * dy) as f32).sqrt();
            let edge = (dist - radius).abs();
            if edge <= thickness {
                let k = (1.0 - edge / thickness).clamp(0.0, 1.0);
                let mut c = color;
                c[3] = (c[3] as f32 * k).round() as u8;
                blend_pixel(img.get_pixel_mut(px as u32, py as u32), c);
            }
        }
    }
}

fn draw_cursor(img: &mut RgbaImage, x: i32, y: i32) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let rows: [&str; 14] = [
        "B.............",
        "BB............",
        "BWB...........",
        "BWWB..........",
        "BWWWB.........",
        "BWWWWB........",
        "BWWWWWB.......",
        "BWWWWWWB......",
        "BWWWWWWWB.....",
        "BWWWWWBBBB....",
        "BWWBWWB.......",
        "BWB.BWWB......",
        "BB...BWWB.....",
        "......BB......",
    ];
    for (dy, row) in rows.iter().enumerate() {
        for (dx, ch) in row.chars().enumerate() {
            let px = x + dx as i32;
            let py = y + dy as i32;
            if px < 0 || py < 0 || px >= w || py >= h {
                continue;
            }
            match ch {
                'B' => img.put_pixel(px as u32, py as u32, Rgba([15, 15, 18, 255])),
                'W' => img.put_pixel(px as u32, py as u32, Rgba([250, 250, 252, 255])),
                _ => {}
            }
        }
    }
}

fn is_light_theme(theme: ThemeSpec) -> bool {
    let lum = (theme.bg_top[0] as u32 + theme.bg_top[1] as u32 + theme.bg_top[2] as u32) / 3;
    lum > 160
}

fn truncate_pill_label(label: &str, scale: u32, max_text_w: u32) -> String {
    if text_width(label, scale) <= max_text_w {
        return label.to_string();
    }
    let char_step = 6 * scale;
    let max_chars = (max_text_w / char_step.max(1)) as usize;
    if max_chars <= 3 {
        return label.chars().take(max_chars.max(1)).collect();
    }
    let mut out: String = label.chars().take(max_chars - 3).collect();
    out.push_str("...");
    out
}

fn draw_keystroke_pill(img: &mut RgbaImage, label: &str, theme: ThemeSpec, pad: u32, inner_h: u32) {
    let w = img.width();
    let h = img.height();
    let scale = 2u32;
    let pill_h = 34u32;
    if w < 80 || h < pill_h + 16 {
        return;
    }

    let max_pill_w = w.saturating_sub(24);
    let max_text_w = max_pill_w.saturating_sub(34);
    if max_text_w < 12 {
        return;
    }

    let fitted = truncate_pill_label(label, scale, max_text_w);
    let tw = text_width(&fitted, scale);
    let pill_w = (tw + 34).min(max_pill_w);

    let px0 = (w.saturating_sub(pill_w)) / 2;
    // Place cleanly inside the bottom of the rounded window (no overlap with bottom bezel)
    let win_bottom = pad.saturating_add(inner_h);
    let py0 = if inner_h >= pill_h + 28 && win_bottom <= h {
        win_bottom - pill_h - 14
    } else {
        h.saturating_sub(pill_h + 8)
    };

    let light = is_light_theme(theme);
    let (fill_rgb, fill_a, border_rgb, text_rgb) = if light {
        ([252u8, 250, 246], 238.0_f32, theme.accent, [24u8, 24, 27])
    } else {
        ([16u8, 16, 20], 226.0_f32, theme.accent, [250u8, 250, 252])
    };

    let half_w = pill_w as f32 * 0.5;
    let half_h = pill_h as f32 * 0.5;

    for ly in 0..pill_h {
        for lx in 0..pill_w {
            let d = rounded_box_sdf(
                lx as f32 + 0.5 - half_w,
                ly as f32 + 0.5 - half_h,
                half_w,
                half_h,
                9.0,
            );
            if d <= 0.5 {
                let cov = (0.5 - d).clamp(0.0, 1.0);
                let bx = px0 + lx;
                let by = py0 + ly;
                if bx < w && by < h {
                    let dst = img.get_pixel_mut(bx, by);
                    blend_pixel(
                        dst,
                        Rgba([
                            fill_rgb[0],
                            fill_rgb[1],
                            fill_rgb[2],
                            (cov * fill_a).round() as u8,
                        ]),
                    );
                    if d > -1.35 {
                        let border_cov = cov * ((d + 1.35) / 1.35).clamp(0.0, 1.0);
                        blend_pixel(
                            dst,
                            Rgba([
                                border_rgb[0],
                                border_rgb[1],
                                border_rgb[2],
                                (border_cov * 215.0).round() as u8,
                            ]),
                        );
                    }
                }
            }
        }
    }

    draw_text_scaled(
        img,
        (px0 + 17) as i32,
        (py0 + 10) as i32,
        &fitted,
        scale,
        Rgba([text_rgb[0], text_rgb[1], text_rgb[2], 255]),
    );
}

/// Format REC timecode using integer-rounded tenths so `59.96s` rolls cleanly to `REC 01:00.0`
/// instead of `REC 00:60.0`.
pub fn format_rec_timecode(time_ms: u64) -> String {
    let total_tenths = (time_ms.saturating_add(50)) / 100;
    let mins = total_tenths / 600;
    let rem_tenths = total_tenths % 600;
    let secs = rem_tenths / 10;
    let tenths = rem_tenths % 10;
    format!("REC {:02}:{:02}.{}", mins, secs, tenths)
}

fn draw_viewfinder_hud(
    img: &mut RgbaImage,
    time_ms: u64,
    frame_idx: usize,
    fps: u32,
    zoom: f32,
    theme: ThemeSpec,
) {
    let w = img.width();
    let h = img.height();
    // Guard against small frames so HUD never panics or overlaps itself.
    if w < 160 || h < 64 {
        return;
    }

    let m = 14u32;
    let arm = 16u32;
    let col = Rgba([theme.accent[0], theme.accent[1], theme.accent[2], 210]);

    // 4 Cinema Viewfinder corner L-brackets (vertical arm starts at i=2 to prevent 2x2 double-blending)
    for thick in 0..2u32 {
        for i in 0..arm {
            // Top-left horizontal
            blend_at(img, m + i, m + thick, col);
            // Top-right horizontal
            if let Some(x) = w.checked_sub(1 + m + i) {
                blend_at(img, x, m + thick, col);
            }
            // Bottom-left horizontal
            if let Some(y) = h.checked_sub(1 + m + thick) {
                blend_at(img, m + i, y, col);
            }
            // Bottom-right horizontal
            if let (Some(x), Some(y)) = (w.checked_sub(1 + m + i), h.checked_sub(1 + m + thick)) {
                blend_at(img, x, y, col);
            }
        }
        for i in 2..arm {
            // Top-left vertical
            blend_at(img, m + thick, m + i, col);
            // Top-right vertical
            if let Some(x) = w.checked_sub(1 + m + thick) {
                blend_at(img, x, m + i, col);
            }
            // Bottom-left vertical
            if let Some(y) = h.checked_sub(1 + m + i) {
                blend_at(img, m + thick, y, col);
            }
            // Bottom-right vertical
            if let (Some(x), Some(y)) = (w.checked_sub(1 + m + thick), h.checked_sub(1 + m + i)) {
                blend_at(img, x, y, col);
            }
        }
    }

    // Top-left live REC dot + integer-rounded timecode
    let tc = format_rec_timecode(time_ms);

    // Blinking coral dot (MSRV-friendly modulo check)
    let blink_period = ((fps.max(2) as usize) / 2).max(1);
    let dot_alpha = if (frame_idx / blink_period) % 2 == 0 {
        255
    } else {
        110
    };
    let dot_col = Rgba([theme.accent[0], theme.accent[1], theme.accent[2], dot_alpha]);
    for dy in -3_i32..=3 {
        for dx in -3_i32..=3 {
            if dx * dx + dy * dy <= 9 {
                let px = (m + 24) as i32 + dx;
                let py = (m + 8) as i32 + dy;
                if px >= 0 && py >= 0 {
                    blend_at(img, px as u32, py as u32, dot_col);
                }
            }
        }
    }

    let txt_col = Rgba([theme.hud_text[0], theme.hud_text[1], theme.hud_text[2], 220]);
    draw_text_scaled(img, (m + 34) as i32, (m + 4) as i32, &tc, 1, txt_col);

    // Top-right live zoom readout
    let safe_zoom = if zoom.is_finite() { zoom } else { 1.0 };
    let z_txt = format!("{:.2}X", safe_zoom);
    let zw = text_width(&z_txt, 1);
    if let Some(zx) = w.checked_sub(m + 22 + zw) {
        draw_text_scaled(img, zx as i32, (m + 4) as i32, &z_txt, 1, txt_col);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::ThemeName;

    fn sample_cam(time_ms: u64, key: Option<&str>) -> CameraFrame {
        CameraFrame {
            time_ms,
            zoom: 1.25,
            center_x: 0.5,
            center_y: 0.5,
            cursor: Some((0.5, 0.5)),
            click_ripple: Some((0.5, 0.5, 0.4)),
            key_label: key.map(String::from),
        }
    }

    #[test]
    fn rec_timecode_rolls_over_cleanly_at_59_96s() {
        assert_eq!(format_rec_timecode(0), "REC 00:00.0");
        assert_eq!(format_rec_timecode(59_940), "REC 00:59.9");
        assert_eq!(format_rec_timecode(59_960), "REC 01:00.0");
        assert_eq!(format_rec_timecode(60_000), "REC 01:00.0");
        assert_eq!(format_rec_timecode(125_460), "REC 02:05.5");
    }

    #[test]
    fn compositor_handles_tiny_frames_without_panic() {
        let src = RgbaImage::from_pixel(48, 48, Rgba([40, 80, 120, 255]));
        let opts = ComposeOptions {
            theme: ThemeName::Cinema.spec(),
            padding: 0,
            max_width: 48,
            show_keys: true,
            show_viewfinder: true,
            show_cursor: true,
        };
        let out = compose_frame(&src, &sample_cam(100, Some("Ctrl + K")), 0, 10, &opts);
        assert_eq!(out.dimensions(), (48, 48));
    }

    #[test]
    fn compositor_enforces_max_width_and_supports_all_themes() {
        let src = RgbaImage::from_pixel(1200, 700, Rgba([24, 28, 36, 255]));
        for theme in ThemeName::all() {
            let opts = ComposeOptions {
                theme: theme.spec(),
                padding: 44,
                max_width: 300,
                show_keys: true,
                show_viewfinder: true,
                show_cursor: true,
            };
            let out = compose_frame(
                &src,
                &sample_cam(500, Some("Ctrl + Shift + Alt + SuperLongShortcutName")),
                1,
                12,
                &opts,
            );
            assert!(
                out.width() <= 300,
                "theme {:?} exceeded max_width: {}",
                theme,
                out.width()
            );
        }
    }

    #[test]
    fn compositor_preserves_transparent_source_pixels() {
        let src = RgbaImage::from_pixel(200, 140, Rgba([0, 0, 0, 0]));
        let opts = ComposeOptions {
            theme: ThemeName::Paper.spec(),
            padding: 20,
            max_width: 400,
            show_keys: false,
            show_viewfinder: false,
            show_cursor: false,
        };
        let cache = StageCache::new(200, 140, &opts);
        let out = compose_frame_cached(&cache, &src, &sample_cam(0, None), 0, 10, &opts);
        // Center pixel of fully transparent source should match backdrop, not solid black!
        let center_out = *out.get_pixel(out.width() / 2, out.height() / 2);
        let center_bg = *cache.backdrop.get_pixel(out.width() / 2, out.height() / 2);
        assert_eq!(center_out, center_bg);
    }
}
