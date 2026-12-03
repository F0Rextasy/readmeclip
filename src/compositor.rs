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

/// Composite a single studio frame: gradient backdrop, soft drop shadow, spring-cropped rounded
/// window with bezel, optional cursor + coral click ripple, keystroke pill, and cinema viewfinder HUD.
pub fn compose_frame(
    src: &RgbaImage,
    cam: &CameraFrame,
    frame_idx: usize,
    fps: u32,
    opts: &ComposeOptions,
) -> RgbaImage {
    let (src_w, src_h) = src.dimensions();
    let (cx, cy, cw, ch) = crop_rect(src_w, src_h, cam);

    // Target output stage dimensions respecting preset max_width
    let pad = opts.padding;
    let max_inner_w = opts.max_width.saturating_sub(pad * 2).max(320);
    let inner_w = src_w.min(max_inner_w);
    let inner_h = ((src_h as f32) * (inner_w as f32 / src_w as f32)).round() as u32;
    let out_w = inner_w + pad * 2;
    let out_h = inner_h + pad * 2;

    // 1. Crop & resample source window smoothly
    let cropped = crop_imm(src, cx, cy, cw, ch).to_image();
    let scaled = resize(&cropped, inner_w, inner_h, FilterType::Triangle);

    // 2. Paint studio backdrop with subtle corner glow
    let mut canvas = RgbaImage::new(out_w, out_h);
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

            canvas.put_pixel(x, y, Rgba([r as u8, g as u8, b as u8, 255]));
        }
    }

    // 3. Soft multi-step drop shadow behind the rounded window card
    let radius = 14.0_f32;
    let shadow_off_y = 10_i32;
    let shadow_spread = 18_i32;
    let win_x = pad as i32;
    let win_y = pad as i32;
    let sx0 = (win_x - shadow_spread).max(0) as u32;
    let sy0 = (win_y - shadow_spread + shadow_off_y).max(0) as u32;
    let sx1 = (win_x + inner_w as i32 + shadow_spread).min(out_w as i32) as u32;
    let sy1 = (win_y + inner_h as i32 + shadow_spread + shadow_off_y).min(out_h as i32) as u32;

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
                blend_pixel(canvas.get_pixel_mut(x, y), Rgba([0, 0, 0, alpha]));
            }
        }
    }

    // 4. Composite rounded window frame with crisp 1px metallic bezel
    let bezel_col = Rgba([t.bezel[0], t.bezel[1], t.bezel[2], 235]);
    for ly in 0..inner_h {
        for lx in 0..inner_w {
            let d = rounded_box_sdf(
                lx as f32 + 0.5 - inner_w as f32 * 0.5,
                ly as f32 + 0.5 - inner_h as f32 * 0.5,
                inner_w as f32 * 0.5,
                inner_h as f32 * 0.5,
                radius,
            );
            if d <= 0.5 {
                let cov = (0.5 - d).clamp(0.0, 1.0);
                let mut px = *scaled.get_pixel(lx, ly);
                px[3] = (cov * 255.0).round() as u8;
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
        let sx = nx * (src_w as f32);
        let sy = ny * (src_h as f32);
        let rx = (sx - cx as f32) / (cw as f32);
        let ry = (sy - cy as f32) / (ch as f32);
        if (-0.02..=1.02).contains(&rx) && (-0.02..=1.02).contains(&ry) {
            Some((
                pad as i32 + (rx * inner_w as f32).round() as i32,
                pad as i32 + (ry * inner_h as f32).round() as i32,
            ))
        } else {
            None
        }
    };

    // 5. Coral click ripple + crisp vector cursor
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

    // 6. Bottom-center keystroke overlay pill
    if opts.show_keys {
        if let Some(label) = &cam.key_label {
            draw_keystroke_pill(&mut canvas, label, t.accent);
        }
    }

    // 7. Cinema Viewfinder L-brackets + live REC timecode & zoom indicator
    if opts.show_viewfinder {
        draw_viewfinder_hud(&mut canvas, frame_idx, fps, cam.zoom, t);
    }

    canvas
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
    // Crisp high-contrast vector pointer (white fill + dark outline)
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

fn draw_keystroke_pill(img: &mut RgbaImage, label: &str, accent: [u8; 3]) {
    let scale = 2;
    let tw = text_width(label, scale);
    let pill_w = tw + 34;
    let pill_h = 34;
    let w = img.width();
    let h = img.height();
    if pill_w + 16 >= w || pill_h + 16 >= h {
        return;
    }
    let px0 = (w - pill_w) / 2;
    let py0 = h - pill_h - 14;

    for ly in 0..pill_h {
        for lx in 0..pill_w {
            let d = rounded_box_sdf(
                lx as f32 + 0.5 - pill_w as f32 * 0.5,
                ly as f32 + 0.5 - pill_h as f32 * 0.5,
                pill_w as f32 * 0.5,
                pill_h as f32 * 0.5,
                9.0,
            );
            if d <= 0.5 {
                let dst = img.get_pixel_mut(px0 + lx, py0 + ly);
                blend_pixel(dst, Rgba([16, 16, 20, 224]));
                if d > -1.3 {
                    blend_pixel(dst, Rgba([accent[0], accent[1], accent[2], 210]));
                }
            }
        }
    }

    draw_text_scaled(
        img,
        (px0 + 17) as i32,
        (py0 + 10) as i32,
        label,
        scale,
        Rgba([250, 250, 252, 255]),
    );
}

fn draw_viewfinder_hud(
    img: &mut RgbaImage,
    frame_idx: usize,
    fps: u32,
    zoom: f32,
    theme: ThemeSpec,
) {
    let w = img.width();
    let h = img.height();
    let m = 14u32;
    let arm = 16u32;
    let col = Rgba([theme.accent[0], theme.accent[1], theme.accent[2], 210]);

    // 4 Cinema Viewfinder corner L-brackets
    for i in 0..arm {
        for thick in 0..2 {
            // Top-left
            blend_pixel(img.get_pixel_mut(m + i, m + thick), col);
            blend_pixel(img.get_pixel_mut(m + thick, m + i), col);
            // Top-right
            blend_pixel(img.get_pixel_mut(w - 1 - m - i, m + thick), col);
            blend_pixel(img.get_pixel_mut(w - 1 - m - thick, m + i), col);
            // Bottom-left
            blend_pixel(img.get_pixel_mut(m + i, h - 1 - m - thick), col);
            blend_pixel(img.get_pixel_mut(m + thick, h - 1 - m - i), col);
            // Bottom-right
            blend_pixel(img.get_pixel_mut(w - 1 - m - i, h - 1 - m - thick), col);
            blend_pixel(img.get_pixel_mut(w - 1 - m - thick, h - 1 - m - i), col);
        }
    }

    // Top-left live REC dot + timecode
    let secs = (frame_idx as f32) / (fps.max(1) as f32);
    let mins = (secs / 60.0).floor() as u32;
    let rem_s = secs - (mins as f32) * 60.0;
    let tc = format!("REC {:02}:{:04.1}", mins, rem_s);

    // Blinking coral dot
    let dot_alpha = if (frame_idx / (fps.max(2) as usize / 2).max(1)).is_multiple_of(2) {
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
                blend_pixel(img.get_pixel_mut(px as u32, py as u32), dot_col);
            }
        }
    }

    let txt_col = Rgba([theme.hud_text[0], theme.hud_text[1], theme.hud_text[2], 220]);
    draw_text_scaled(img, (m + 34) as i32, (m + 4) as i32, &tc, 1, txt_col);

    // Top-right live zoom readout
    let z_txt = format!("{:.2}X", zoom);
    let zw = text_width(&z_txt, 1);
    draw_text_scaled(
        img,
        (w - m - 22 - zw) as i32,
        (m + 4) as i32,
        &z_txt,
        1,
        txt_col,
    );
}
