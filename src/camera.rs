use crate::telemetry::{EventKind, InputEvent};

#[derive(Debug, Clone)]
pub struct CameraFrame {
    pub zoom: f32,
    pub center_x: f32,
    pub center_y: f32,
    pub cursor: Option<(f32, f32)>,
    /// Active expanding click ripple: `(norm_x, norm_y, progress 0.0..1.0)`.
    pub click_ripple: Option<(f32, f32, f32)>,
    pub key_label: Option<String>,
}

/// Critically-damped spring-physics auto-zoom camera solver.
/// Smoothly eases into click/focus clusters and springs back to 1.0x with zero overshoot.
pub fn solve_camera_path(
    num_frames: usize,
    fps: u32,
    events: &[InputEvent],
    max_zoom: f32,
) -> Vec<CameraFrame> {
    let fps = fps.max(1);
    let dt = 1.0 / (fps as f32);
    let max_zoom = max_zoom.clamp(1.0, 3.0);

    let mut zoom = 1.0_f32;
    let mut zoom_vel = 0.0_f32;
    let mut cx = 0.5_f32;
    let mut cy = 0.5_f32;
    let mut cx_vel = 0.0_f32;
    let mut cy_vel = 0.0_f32;

    let stiffness = 95.0_f32;
    let damping = 20.0_f32;
    let hold_ms: u64 = 1350;
    let ripple_ms: u64 = 480;
    let key_ms: u64 = 1200;

    let mut out = Vec::with_capacity(num_frames);

    for i in 0..num_frames {
        let t_ms = (i as u64) * 1000 / (fps as u64);

        // Determine active focus/click target
        let mut target_zoom = 1.0_f32;
        let mut target_x = 0.5_f32;
        let mut target_y = 0.5_f32;

        if max_zoom > 1.01 {
            if let Some(ev) = events.iter().rev().find(|e| {
                matches!(e.kind, EventKind::Click | EventKind::Focus)
                    && e.time_ms <= t_ms
                    && t_ms.saturating_sub(e.time_ms) <= hold_ms
            }) {
                target_zoom = ev.zoom.unwrap_or(max_zoom).clamp(1.0, max_zoom);
                target_x = ev.x.clamp(0.05, 0.95);
                target_y = ev.y.clamp(0.05, 0.95);
            }
        }

        // Sub-step spring integration for unconditional stability at low FPS
        let sub_steps = 4;
        let sub_dt = dt / (sub_steps as f32);
        for _ in 0..sub_steps {
            let az = stiffness * (target_zoom - zoom) - damping * zoom_vel;
            zoom_vel += az * sub_dt;
            zoom = (zoom + zoom_vel * sub_dt).clamp(1.0, max_zoom);

            let ax = stiffness * (target_x - cx) - damping * cx_vel;
            cx_vel += ax * sub_dt;
            cx = (cx + cx_vel * sub_dt).clamp(0.0, 1.0);

            let ay = stiffness * (target_y - cy) - damping * cy_vel;
            cy_vel += ay * sub_dt;
            cy = (cy + cy_vel * sub_dt).clamp(0.0, 1.0);
        }

        // Latest cursor position
        let cursor = events
            .iter()
            .rev()
            .find(|e| {
                matches!(
                    e.kind,
                    EventKind::Move | EventKind::Click | EventKind::Focus
                ) && e.time_ms <= t_ms
            })
            .map(|e| (e.x.clamp(0.0, 1.0), e.y.clamp(0.0, 1.0)));

        // Active click ripple
        let click_ripple = events
            .iter()
            .rev()
            .find(|e| {
                e.kind == EventKind::Click
                    && e.time_ms <= t_ms
                    && t_ms.saturating_sub(e.time_ms) <= ripple_ms
            })
            .map(|e| {
                let p = (t_ms.saturating_sub(e.time_ms) as f32) / (ripple_ms as f32);
                (e.x.clamp(0.0, 1.0), e.y.clamp(0.0, 1.0), p.clamp(0.0, 1.0))
            });

        // Active keystroke pill
        let key_label = events
            .iter()
            .rev()
            .find(|e| {
                e.key.is_some() && e.time_ms <= t_ms && t_ms.saturating_sub(e.time_ms) <= key_ms
            })
            .and_then(|e| e.key.clone());

        out.push(CameraFrame {
            zoom,
            center_x: cx,
            center_y: cy,
            cursor,
            click_ripple,
            key_label,
        });
    }

    out
}

/// Compute strictly clamped pixel crop `(x, y, w, h)` guaranteed within `[0..src_w, 0..src_h]`.
pub fn crop_rect(src_w: u32, src_h: u32, cam: &CameraFrame) -> (u32, u32, u32, u32) {
    let z = cam.zoom.clamp(1.0, 4.0);
    let cw = ((src_w as f32) / z).round().clamp(16.0, src_w as f32) as u32;
    let ch = ((src_h as f32) / z).round().clamp(16.0, src_h as f32) as u32;

    let half_w = (cw as f32) * 0.5;
    let half_h = (ch as f32) * 0.5;
    let cx_px = cam.center_x.clamp(0.0, 1.0) * (src_w as f32);
    let cy_px = cam.center_y.clamp(0.0, 1.0) * (src_h as f32);

    let max_x = src_w.saturating_sub(cw) as f32;
    let max_y = src_h.saturating_sub(ch) as f32;
    let x = (cx_px - half_w).clamp(0.0, max_x).round() as u32;
    let y = (cy_px - half_h).clamp(0.0, max_y).round() as u32;

    (x, y, cw, ch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_camera_zooms_smoothly_and_never_overflows_crop_bounds() {
        let events = vec![
            InputEvent {
                time_ms: 400,
                x: 0.02,
                y: 0.98,
                kind: EventKind::Click,
                zoom: Some(1.8),
                key: Some("Ctrl + K".into()),
            },
            InputEvent {
                time_ms: 2500,
                x: 0.99,
                y: 0.01,
                kind: EventKind::Focus,
                zoom: Some(1.0),
                key: None,
            },
        ];

        let path = solve_camera_path(40, 10, &events, 1.8);
        assert_eq!(path.len(), 40);
        // Peak zoom should approach 1.8 around t=1000ms
        let peak = path.iter().map(|f| f.zoom).fold(1.0_f32, f32::max);
        assert!(
            peak > 1.5,
            "expected smooth spring zoom > 1.5, got {}",
            peak
        );
        // Final frame after zoom-out should settle back near 1.0
        assert!(path.last().unwrap().zoom < 1.15);

        // Verify strict clamping at every single frame
        for f in &path {
            let (x, y, w, h) = crop_rect(920, 500, f);
            assert!(x + w <= 920);
            assert!(y + h <= 500);
            assert!(w >= 16 && h >= 16);
        }
    }
}
