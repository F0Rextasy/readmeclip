use image::imageops::{crop_imm, resize, FilterType};
use image::{Rgba, RgbaImage};

use crate::camera::{crop_rect, CameraFrame};
use crate::font::{blend_pixel, draw_text_aa, draw_text_scaled, text_width, text_width_aa};
use crate::presets::ThemeSpec;

#[derive(Debug, Clone, Copy)]
pub struct ComposeOptions {
    pub theme: ThemeSpec,
    pub padding: u32,
    pub max_width: u32,
    pub show_keys: bool,
    pub show_viewfinder: bool,
    pub show_cursor: bool,
    /// Number of top pixels to auto-crop from each source frame (e.g. OS window titlebar).
    pub hide_titlebar: u32,
    /// Draw a minimal 3-dot studio window chrome header bar integrated into the rounded frame.
    pub window_chrome: bool,
    /// Opt-in subtle `recorded with readmeclip` badge in the bottom-right corner.
    pub watermark: bool,
}

/// Height in pixels of the minimal 3-dot studio window chrome bar when enabled.
const WINDOW_CHROME_HEIGHT: u32 = 28;

/// Compute safe top-crop pixel count so at least 1 pixel of source height always remains.
#[inline]
pub fn safe_titlebar_crop(src_h: u32, hide_titlebar: u32) -> u32 {
    if src_h <= 1 {
        0
    } else {
        hide_titlebar.min(src_h - 1)
    }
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
    pub chrome_h: u32,
    pub card_h: u32,
    pub out_w: u32,
    pub out_h: u32,
}

impl StageCache {
    pub fn new(src_w: u32, src_h: u32, opts: &ComposeOptions) -> Self {
        let safe_src_w = src_w.max(1);
        let crop_top = safe_titlebar_crop(src_h, opts.hide_titlebar);
        let safe_src_h = src_h.saturating_sub(crop_top).max(1);
        let max_width = opts.max_width.max(16);

        // Strictly enforce `out_w <= max_width` even when padding is large.
        let pad = opts.padding.min(max_width.saturating_sub(16) / 2);
        let max_inner_w = max_width.saturating_sub(pad * 2).max(1);
        let inner_w = safe_src_w.min(max_inner_w).max(1);
        let inner_h = ((safe_src_h as f32) * (inner_w as f32 / safe_src_w as f32))
            .round()
            .max(1.0) as u32;
        let chrome_h = if opts.window_chrome && inner_w >= 120 && inner_h >= 24 {
            WINDOW_CHROME_HEIGHT
        } else {
            0
        };
        let card_h = inner_h + chrome_h;
        let out_w = inner_w + pad * 2;
        let out_h = card_h + pad * 2;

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
            let radius = 14.0_f32.min((inner_w.min(card_h) as f32) * 0.5);
            let shadow_off_y = 10_i32;
            let shadow_spread = 18_i32;
            let win_x = pad as i32;
            let win_y = pad as i32;
            let sx0 = (win_x - shadow_spread).max(0) as u32;
            let sy0 = (win_y - shadow_spread + shadow_off_y).max(0) as u32;
            let sx1 = (win_x + inner_w as i32 + shadow_spread).min(out_w as i32) as u32;
            let sy1 =
                (win_y + card_h as i32 + shadow_spread + shadow_off_y).min(out_h as i32) as u32;

            for y in sy0..sy1 {
                for x in sx0..sx1 {
                    let d = rounded_box_sdf(
                        x as f32 - (win_x as f32 + inner_w as f32 * 0.5),
                        y as f32 - (win_y as f32 + shadow_off_y as f32 + card_h as f32 * 0.5),
                        inner_w as f32 * 0.5,
                        card_h as f32 * 0.5,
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
            chrome_h,
            card_h,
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

    // Apply --hide-titlebar crop safely before camera zoom/pan
    let crop_top = safe_titlebar_crop(src_h, opts.hide_titlebar);
    let eff_src_h = src_h.saturating_sub(crop_top).max(1);
    let (cx, cy, cw, ch) = crop_rect(src_w, eff_src_h, cam);
    let pad = cache.pad;
    let inner_w = cache.inner_w;
    let inner_h = cache.inner_h;
    let chrome_h = cache.chrome_h;
    let card_h = cache.card_h;

    // 1. Crop & resample source window crisply with CatmullRom
    let cropped = crop_imm(src, cx, cy + crop_top, cw, ch).to_image();
    let scaled = if cw == inner_w && ch == inner_h {
        cropped
    } else {
        resize(&cropped, inner_w, inner_h, FilterType::CatmullRom)
    };

    // 2. Clone cached backdrop + drop shadow (O(1) memcpy vs per-pixel trig/SDF)
    let mut canvas = cache.backdrop.clone();
    let t = opts.theme;
    let light = is_light_theme(t);

    // 3. Composite rounded window card (optional 3-dot chrome bar + video frame) with 1px metallic bezel
    let radius = 14.0_f32.min((inner_w.min(card_h) as f32) * 0.5);
    let bezel_col = Rgba([t.bezel[0], t.bezel[1], t.bezel[2], 235]);
    let half_w = inner_w as f32 * 0.5;
    let half_h = card_h as f32 * 0.5;
    let r_margin = (radius.ceil() as u32) + 3;

    let chrome_bg = if light {
        Rgba([238, 235, 228, 255])
    } else {
        Rgba([30, 30, 36, 255])
    };
    let chrome_sep = if light {
        Rgba([206, 200, 190, 255])
    } else {
        Rgba([54, 54, 64, 255])
    };

    for ly in 0..card_h {
        let near_y = ly < r_margin || ly + r_margin >= card_h;
        let in_chrome = ly < chrome_h;
        for lx in 0..inner_w {
            let near_x = lx < r_margin || lx + r_margin >= inner_w;
            let px = if in_chrome {
                if ly + 1 == chrome_h {
                    chrome_sep
                } else {
                    chrome_bg
                }
            } else {
                *scaled.get_pixel(lx, ly - chrome_h)
            };

            if !near_x && !near_y {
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
                let mut blended_px = px;
                let src_a = (blended_px[3] as f32) / 255.0;
                blended_px[3] = (cov * src_a * 255.0).round() as u8;
                let dst = canvas.get_pixel_mut(pad + lx, pad + ly);
                blend_pixel(dst, blended_px);
                if d > -1.35 {
                    let mut bc = bezel_col;
                    bc[3] = (cov * 210.0).round() as u8;
                    blend_pixel(dst, bc);
                }
            }
        }
    }

    // 3b. Anti-aliased 3-dot studio traffic-light controls when --window-chrome is enabled
    if chrome_h > 0 {
        let cy_dot = pad as f32 + (chrome_h as f32) * 0.5;
        let dots = [
            (pad as f32 + 18.0, Rgba([255u8, 95, 86, 255])),
            (pad as f32 + 36.0, Rgba([255u8, 189, 46, 255])),
            (pad as f32 + 54.0, Rgba([39u8, 201, 63, 255])),
        ];
        for (cx_dot, col) in dots {
            draw_aa_circle(&mut canvas, cx_dot, cy_dot, 5.2, col);
        }
    }

    // Helper to map normalized source coords (0..1 of original uncropped window) into stage coords
    let map_norm = |nx: f32, ny: f32| -> Option<(i32, i32)> {
        if !nx.is_finite() || !ny.is_finite() {
            return None;
        }
        let sx = nx * (src_w as f32);
        let sy = ny * (src_h as f32) - (crop_top as f32);
        let rx = (sx - cx as f32) / (cw.max(1) as f32);
        let ry = (sy - cy as f32) / (ch.max(1) as f32);
        if (-0.02..=1.02).contains(&rx) && (-0.02..=1.02).contains(&ry) {
            Some((
                pad as i32 + (rx * inner_w as f32).round() as i32,
                (pad + chrome_h) as i32 + (ry * inner_h as f32).round() as i32,
            ))
        } else {
            None
        }
    };

    // 4. Coral click ripple + anti-aliased SDF vector cursor with soft drop shadow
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
                draw_cursor_sdf(&mut canvas, px as f32, py as f32);
            }
        }
    }

    // 5. Bottom-center keystroke overlay pill (positioned cleanly inside window with no bezel overlap)
    if opts.show_keys {
        if let Some(label) = &cam.key_label {
            draw_keystroke_pill(&mut canvas, label, t, pad + chrome_h, inner_h);
        }
    }

    // 6. Cinema Viewfinder L-brackets + live REC timecode & zoom indicator
    if opts.show_viewfinder {
        draw_viewfinder_hud(&mut canvas, cam.time_ms, frame_idx, fps, cam.zoom, t);
    }

    // 7. Opt-in subtle studio watermark (`recorded with readmeclip`)
    if opts.watermark {
        draw_watermark(&mut canvas, t, opts.show_viewfinder);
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

fn draw_aa_circle(img: &mut RgbaImage, cx: f32, cy: f32, radius: f32, color: Rgba<u8>) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let x0 = (cx - radius - 2.0).floor().max(0.0) as i32;
    let y0 = (cy - radius - 2.0).floor().max(0.0) as i32;
    let x1 = (cx + radius + 2.0).ceil().min((w - 1) as f32) as i32;
    let y1 = (cy + radius + 2.0).ceil().min((h - 1) as f32) as i32;
    for py in y0..=y1 {
        for px in x0..=x1 {
            let d = ((px as f32 + 0.5) - cx).hypot((py as f32 + 0.5) - cy) - radius;
            if d < 0.75 {
                let cov = ((0.75 - d) / 1.5).clamp(0.0, 1.0);
                let mut c = color;
                c[3] = ((c[3] as f32) * cov).round() as u8;
                blend_pixel(img.get_pixel_mut(px as u32, py as u32), c);
            }
        }
    }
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

/// Studio pointer arrow polygon (tip at `(0.0, 0.0)`, height ~22px).
const CURSOR_POLY: [(f32, f32); 7] = [
    (0.0, 0.0),
    (0.0, 19.2),
    (4.6, 14.6),
    (8.4, 22.0),
    (11.2, 20.6),
    (7.4, 13.2),
    (14.0, 13.0),
];

/// Exact signed distance from `(px, py)` to a closed polygon (negative inside, positive outside).
fn polygon_sdf(px: f32, py: f32, poly: &[(f32, f32)]) -> f32 {
    let n = poly.len();
    let mut min_d_sq = f32::INFINITY;
    let mut inside = false;

    for i in 0..n {
        let (ax, ay) = poly[i];
        let (bx, by) = poly[(i + 1) % n];

        let ex = bx - ax;
        let ey = by - ay;
        let wx = px - ax;
        let wy = py - ay;
        let denom = ex * ex + ey * ey;
        let t = if denom > 1e-6 {
            ((wx * ex + wy * ey) / denom).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let dx = wx - ex * t;
        let dy = wy - ey * t;
        let d_sq = dx * dx + dy * dy;
        if d_sq < min_d_sq {
            min_d_sq = d_sq;
        }

        // Standard ray-casting odd-even crossing test
        let cond_y = (ay > py) != (by > py);
        if cond_y {
            let x_int = ax + (py - ay) * (bx - ax) / (by - ay);
            if px < x_int {
                inside = !inside;
            }
        }
    }

    let d = min_d_sq.sqrt();
    if inside {
        -d
    } else {
        d
    }
}

/// Render a smooth anti-aliased SDF vector cursor with a soft floating drop shadow.
pub fn draw_cursor_sdf(img: &mut RgbaImage, x: f32, y: f32) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let x0 = (x.floor() as i32 - 5).max(0);
    let y0 = (y.floor() as i32 - 4).max(0);
    let x1 = (x.ceil() as i32 + 21).min(w - 1);
    let y1 = (y.ceil() as i32 + 29).min(h - 1);

    if x0 > x1 || y0 > y1 {
        return;
    }

    let outline_w = 1.85_f32;
    let aa_px = 0.55_f32;
    let shadow_spread = 4.6_f32;

    for py in y0..=y1 {
        let ly = (py as f32 + 0.5) - y;
        for px in x0..=x1 {
            let lx = (px as f32 + 0.5) - x;
            let dst = img.get_pixel_mut(px as u32, py as u32);

            // 1. Soft floating drop shadow
            let d_shadow = polygon_sdf(lx - 1.5, ly - 2.4, &CURSOR_POLY) - outline_w;
            if d_shadow < shadow_spread {
                let k = (1.0 - (d_shadow.max(0.0) / shadow_spread)).powi(2);
                let sa = (k * 108.0).round() as u8;
                if sa > 0 {
                    blend_pixel(dst, Rgba([0, 0, 0, sa]));
                }
            }

            // 2. Crisp 1.85px dark outline + anti-aliased pure-white core
            let d = polygon_sdf(lx, ly, &CURSOR_POLY);
            let d_outer = d - outline_w;
            if d_outer < aa_px {
                let outer_cov = ((aa_px - d_outer) / (2.0 * aa_px)).clamp(0.0, 1.0);
                let oa = (outer_cov * 255.0).round() as u8;
                blend_pixel(dst, Rgba([16, 16, 20, oa]));

                if d < aa_px {
                    let inner_cov = ((aa_px - d) / (2.0 * aa_px)).clamp(0.0, 1.0);
                    let ia = (inner_cov * 255.0).round() as u8;
                    blend_pixel(dst, Rgba([252, 252, 255, ia]));
                }
            }
        }
    }
}

fn is_light_theme(theme: ThemeSpec) -> bool {
    let lum = (theme.bg_top[0] as u32 + theme.bg_top[1] as u32 + theme.bg_top[2] as u32) / 3;
    lum > 160
}

fn truncate_pill_label(label: &str, height_px: f32, max_text_w: u32) -> String {
    if text_width_aa(label, height_px) <= max_text_w {
        return label.to_string();
    }
    let char_step = ((11.2 * height_px / 14.0).ceil() as u32).max(1);
    let max_chars = (max_text_w / char_step) as usize;
    if max_chars <= 3 {
        return label.chars().take(max_chars.max(1)).collect();
    }
    let mut out: String = label.chars().take(max_chars - 3).collect();
    out.push_str("...");
    out
}

fn draw_keystroke_pill(
    img: &mut RgbaImage,
    label: &str,
    theme: ThemeSpec,
    content_top: u32,
    inner_h: u32,
) {
    let w = img.width();
    let h = img.height();
    let text_h = 15.0_f32;
    let pill_h = 34u32;
    if w < 80 || h < pill_h + 16 {
        return;
    }

    let max_pill_w = w.saturating_sub(24);
    let max_text_w = max_pill_w.saturating_sub(34);
    if max_text_w < 12 {
        return;
    }

    let fitted = truncate_pill_label(label, text_h, max_text_w);
    let tw = text_width_aa(&fitted, text_h);
    let pill_w = (tw + 34).min(max_pill_w);

    let px0 = (w.saturating_sub(pill_w)) / 2;
    // Place cleanly inside the bottom of the rounded window (no overlap with bottom bezel)
    let win_bottom = content_top.saturating_add(inner_h);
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

    let text_x = px0 + (pill_w.saturating_sub(tw)) / 2;
    let text_y = py0 + 9;
    draw_text_aa(
        img,
        text_x as i32,
        text_y as i32,
        text_h,
        &fitted,
        Rgba([text_rgb[0], text_rgb[1], text_rgb[2], 255]),
    );
}

fn draw_watermark(img: &mut RgbaImage, theme: ThemeSpec, viewfinder_active: bool) {
    let w = img.width();
    let h = img.height();
    let label = "recorded with readmeclip";
    let text_h = 9.0_f32;
    let tw = text_width_aa(label, text_h);
    let pill_w = tw + 18;
    let pill_h = 18u32;

    let right_margin = if viewfinder_active { 34u32 } else { 14u32 };
    let bottom_margin = if viewfinder_active { 12u32 } else { 10u32 };
    if w < pill_w + right_margin + 16 || h < pill_h + bottom_margin + 16 {
        return;
    }

    let px0 = w - pill_w - right_margin;
    let py0 = h - pill_h - bottom_margin;
    let light = is_light_theme(theme);
    let (bg_rgb, bg_a, txt_rgb, txt_a) = if light {
        ([255u8, 254, 250], 175.0_f32, [38u8, 38, 42], 185u8)
    } else {
        ([12u8, 12, 16], 150.0_f32, [228u8, 228, 232], 180u8)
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
                5.0,
            );
            if d <= 0.5 {
                let cov = (0.5 - d).clamp(0.0, 1.0);
                blend_at(
                    img,
                    px0 + lx,
                    py0 + ly,
                    Rgba([bg_rgb[0], bg_rgb[1], bg_rgb[2], (cov * bg_a).round() as u8]),
                );
            }
        }
    }

    draw_text_aa(
        img,
        (px0 + 9) as i32,
        (py0 + 4) as i32,
        text_h,
        label,
        Rgba([txt_rgb[0], txt_rgb[1], txt_rgb[2], txt_a]),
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

    // Blinking anti-aliased coral dot (MSRV-friendly modulo check)
    let blink_period = ((fps.max(2) as usize) / 2).max(1);
    let dot_alpha = if (frame_idx / blink_period) % 2 == 0 {
        255
    } else {
        110
    };
    let dot_col = Rgba([theme.accent[0], theme.accent[1], theme.accent[2], dot_alpha]);
    draw_aa_circle(img, (m + 24) as f32, (m + 8) as f32, 3.2, dot_col);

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

    fn default_opts(theme: ThemeSpec) -> ComposeOptions {
        ComposeOptions {
            theme,
            padding: 44,
            max_width: 960,
            show_keys: true,
            show_viewfinder: true,
            show_cursor: true,
            hide_titlebar: 0,
            window_chrome: false,
            watermark: false,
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
            padding: 0,
            max_width: 48,
            hide_titlebar: 100, // larger than src_h; must clamp safely
            window_chrome: true,
            watermark: true,
            ..default_opts(ThemeName::Cinema.spec())
        };
        let out = compose_frame(&src, &sample_cam(100, Some("Ctrl + K")), 0, 10, &opts);
        assert!(out.width() <= 48);
        assert!(out.height() >= 1);
    }

    #[test]
    fn compositor_enforces_max_width_and_supports_all_themes() {
        let src = RgbaImage::from_pixel(1200, 700, Rgba([24, 28, 36, 255]));
        for theme in ThemeName::all() {
            let opts = ComposeOptions {
                padding: 44,
                max_width: 300,
                ..default_opts(theme.spec())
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
            hide_titlebar: 0,
            window_chrome: false,
            watermark: false,
        };
        let cache = StageCache::new(200, 140, &opts);
        let out = compose_frame_cached(&cache, &src, &sample_cam(0, None), 0, 10, &opts);
        let center_out = *out.get_pixel(out.width() / 2, out.height() / 2);
        let center_bg = *cache.backdrop.get_pixel(out.width() / 2, out.height() / 2);
        assert_eq!(center_out, center_bg);
    }

    #[test]
    fn sdf_cursor_renders_antialiased_pointer_and_soft_drop_shadow() {
        let mut img = RgbaImage::from_pixel(64, 64, Rgba([120, 120, 120, 255]));
        draw_cursor_sdf(&mut img, 20.0, 16.0);

        let mut white_core = 0usize;
        let mut dark_outline = 0usize;
        let mut shadow_px = 0usize;
        for px in img.pixels() {
            if px[0] >= 245 {
                white_core += 1;
            } else if px[0] <= 30 {
                dark_outline += 1;
            } else if px[0] < 116 && px[0] > 30 {
                shadow_px += 1;
            }
        }
        assert!(white_core > 30, "expected white cursor fill");
        assert!(dark_outline > 20, "expected dark outline around pointer");
        assert!(shadow_px > 20, "expected soft drop shadow + AA transitions");
    }

    #[test]
    fn hide_titlebar_crops_top_pixels_and_reduces_stage_height() {
        // Top 36px are bright red (titlebar), rest is dark blue (app content)
        let mut src = RgbaImage::from_pixel(320, 200, Rgba([20, 40, 80, 255]));
        for y in 0..36 {
            for x in 0..320 {
                src.put_pixel(x, y, Rgba([255, 0, 0, 255]));
            }
        }

        let opts_full = ComposeOptions {
            padding: 20,
            max_width: 400,
            show_keys: false,
            show_viewfinder: false,
            show_cursor: false,
            hide_titlebar: 0,
            window_chrome: false,
            watermark: false,
            theme: ThemeName::Cinema.spec(),
        };
        let opts_cropped = ComposeOptions {
            hide_titlebar: 36,
            ..opts_full
        };
        let cam = CameraFrame {
            time_ms: 0,
            zoom: 1.0,
            center_x: 0.5,
            center_y: 0.5,
            cursor: None,
            click_ripple: None,
            key_label: None,
        };
        let out_full = compose_frame(&src, &cam, 0, 10, &opts_full);
        let out_crop = compose_frame(&src, &cam, 0, 10, &opts_cropped);

        assert_eq!(out_full.height() - out_crop.height(), 36);
        // Top interior pixel of cropped window must be dark blue, NOT red titlebar
        let top_px = *out_crop.get_pixel(opts_cropped.padding + 40, opts_cropped.padding + 4);
        assert!(
            top_px[2] > top_px[0],
            "expected blue content after titlebar crop, got {:?}",
            top_px
        );
    }

    #[test]
    fn window_chrome_adds_studio_header_bar_with_three_dots() {
        let src = RgbaImage::from_pixel(320, 180, Rgba([16, 18, 22, 255]));
        let opts_plain = ComposeOptions {
            padding: 20,
            max_width: 400,
            show_keys: false,
            show_viewfinder: false,
            show_cursor: false,
            hide_titlebar: 0,
            window_chrome: false,
            watermark: false,
            theme: ThemeName::Cinema.spec(),
        };
        let opts_chrome = ComposeOptions {
            window_chrome: true,
            ..opts_plain
        };
        let cam = CameraFrame {
            time_ms: 0,
            zoom: 1.0,
            center_x: 0.5,
            center_y: 0.5,
            cursor: None,
            click_ripple: None,
            key_label: None,
        };
        let plain = compose_frame(&src, &cam, 0, 10, &opts_plain);
        let chrome = compose_frame(&src, &cam, 0, 10, &opts_chrome);
        assert_eq!(chrome.height(), plain.height() + WINDOW_CHROME_HEIGHT);

        // Verify red, amber, green traffic-light dots rendered in chrome header
        let cy = opts_chrome.padding + WINDOW_CHROME_HEIGHT / 2;
        let red_dot = *chrome.get_pixel(opts_chrome.padding + 18, cy);
        let amber_dot = *chrome.get_pixel(opts_chrome.padding + 36, cy);
        let green_dot = *chrome.get_pixel(opts_chrome.padding + 54, cy);
        assert!(red_dot[0] > 200 && red_dot[1] < 130);
        assert!(amber_dot[0] > 200 && amber_dot[1] > 150);
        assert!(green_dot[1] > 170 && green_dot[0] < 90);
    }

    #[test]
    fn opt_in_watermark_modifies_bottom_right_corner() {
        let src = RgbaImage::from_pixel(420, 240, Rgba([20, 24, 30, 255]));
        let opts_none = ComposeOptions {
            padding: 24,
            max_width: 500,
            show_keys: false,
            show_viewfinder: false,
            show_cursor: false,
            hide_titlebar: 0,
            window_chrome: false,
            watermark: false,
            theme: ThemeName::Cinema.spec(),
        };
        let opts_wm = ComposeOptions {
            watermark: true,
            ..opts_none
        };
        let cam = CameraFrame {
            time_ms: 0,
            zoom: 1.0,
            center_x: 0.5,
            center_y: 0.5,
            cursor: None,
            click_ripple: None,
            key_label: None,
        };
        let plain = compose_frame(&src, &cam, 0, 10, &opts_none);
        let marked = compose_frame(&src, &cam, 0, 10, &opts_wm);
        assert_ne!(
            plain.as_raw(),
            marked.as_raw(),
            "watermark should render pixels in bottom-right corner"
        );
    }
}
