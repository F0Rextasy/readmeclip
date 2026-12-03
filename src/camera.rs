use crate::telemetry::{EventKind, InputEvent};

#[derive(Debug, Clone)]
pub struct CameraFrame {
    pub time_ms: u64,
    pub zoom: f32,
    pub center_x: f32,
    pub center_y: f32,
    pub cursor: Option<(f32, f32)>,
    /// Active expanding click ripple: `(norm_x, norm_y, progress 0.0..1.0)`.
    pub click_ripple: Option<(f32, f32, f32)>,
    pub key_label: Option<String>,
}

/// Exact closed-form analytical step for a critically-damped 2nd-order spring.
///
/// With angular frequency `omega`, stiffness `k = omega^2`, damping `c = 2 * omega`:
///   x(dt) = target + exp(-omega * dt) * (x0 + (v0 + omega * x0) * dt)
///   v(dt) = exp(-omega * dt) * (v0 - omega * (v0 + omega * x0) * dt)
///
/// O(1) per step, zero overshoot, and unconditionally stable for ANY `dt > 0`
/// (including `fps = 1`, `fps = 2`, `fps = 5`, or irregular capture intervals).
#[inline]
fn step_critically_damped(x: &mut f32, v: &mut f32, target: f32, omega: f32, dt: f32) {
    if !dt.is_finite() || dt <= 0.0 {
        return;
    }
    let x0 = *x - target;
    let v0 = *v;
    let decay = (-omega * dt).exp();
    let coeff = v0 + omega * x0;
    *x = target + decay * (x0 + coeff * dt);
    *v = decay * (v0 - omega * coeff * dt);
}

/// Clamp normalized pan coordinate to the valid visible range `[0.5/z, 1 - 0.5/z]`
/// so the spring never wastes travel in the clamped edge dead-zone.
#[inline]
fn clamp_pan_for_zoom(coord: f32, zoom: f32) -> f32 {
    let z = if zoom.is_finite() { zoom.max(1.0) } else { 1.0 };
    let half = (0.5 / z).clamp(0.0, 0.5);
    let c = if coord.is_finite() { coord } else { 0.5 };
    c.clamp(half, 1.0 - half)
}

/// Critically-damped spring-physics auto-zoom camera solver.
/// Smoothly eases into click/focus clusters and springs back to 1.0x with zero overshoot.
#[allow(dead_code)]
pub fn solve_camera_path(
    num_frames: usize,
    fps: u32,
    events: &[InputEvent],
    max_zoom: f32,
) -> Vec<CameraFrame> {
    solve_camera_path_with_times(num_frames, fps, None, events, max_zoom)
}

/// Critically-damped spring-physics auto-zoom camera solver with optional exact per-frame timestamps.
pub fn solve_camera_path_with_times(
    num_frames: usize,
    fps: u32,
    frame_times_ms: Option<&[u64]>,
    events: &[InputEvent],
    max_zoom: f32,
) -> Vec<CameraFrame> {
    if num_frames == 0 {
        return Vec::new();
    }
    let fps = fps.max(1);
    let max_zoom = if max_zoom.is_finite() {
        max_zoom.clamp(1.0, 3.0)
    } else {
        1.0
    };

    // Sort events chronologically so out-of-order events.json behaves deterministically.
    let mut sorted_events: Vec<InputEvent> = events.to_vec();
    sorted_events.sort_by_key(|e| e.time_ms);

    let mut zoom = 1.0_f32;
    let mut zoom_vel = 0.0_f32;
    let mut cx = 0.5_f32;
    let mut cy = 0.5_f32;
    let mut cx_vel = 0.0_f32;
    let mut cy_vel = 0.0_f32;

    // Spring-smoothed cursor state: (x, y, vx, vy), initialized on first Move/Click
    let mut cursor_state: Option<(f32, f32, f32, f32)> = None;

    // omega = 10.0 rad/s => stiffness k = 100, critical damping c = 20
    let omega = 10.0_f32;
    // Snappier critically-damped cursor glide (omega = 18.0 rad/s, zero overshoot)
    let cursor_omega = 18.0_f32;
    let hold_ms: u64 = 1350;
    let ripple_ms: u64 = 750;
    let key_ms: u64 = 1200;

    let default_dt = 1.0 / (fps as f32);
    let mut prev_t_ms: Option<u64> = None;
    let mut out = Vec::with_capacity(num_frames);

    for i in 0..num_frames {
        let t_ms = frame_times_ms
            .and_then(|ts| ts.get(i).copied())
            .unwrap_or_else(|| (i as u64) * 1000 / (fps as u64));

        let dt = match prev_t_ms {
            Some(prev) => {
                let delta_ms = t_ms.saturating_sub(prev);
                if delta_ms == 0 {
                    default_dt
                } else {
                    (delta_ms as f32) / 1000.0
                }
            }
            None => default_dt,
        };
        prev_t_ms = Some(t_ms);

        // Determine active focus/click target
        let mut target_zoom = 1.0_f32;
        let mut target_x = 0.5_f32;
        let mut target_y = 0.5_f32;

        if max_zoom > 1.01 {
            if let Some(ev) = sorted_events.iter().rev().find(|e| {
                matches!(e.kind, EventKind::Click | EventKind::Focus)
                    && e.time_ms <= t_ms
                    && t_ms.saturating_sub(e.time_ms) <= hold_ms
            }) {
                let raw_z = ev.zoom.unwrap_or(max_zoom);
                target_zoom = if raw_z.is_finite() {
                    raw_z.clamp(1.0, max_zoom)
                } else {
                    max_zoom
                };
                target_x = clamp_pan_for_zoom(ev.x, target_zoom);
                target_y = clamp_pan_for_zoom(ev.y, target_zoom);
            }
        }

        // Exact analytical critically-damped spring integration (unconditionally stable)
        step_critically_damped(&mut zoom, &mut zoom_vel, target_zoom, omega, dt);
        zoom = zoom.clamp(1.0, max_zoom);

        step_critically_damped(&mut cx, &mut cx_vel, target_x, omega, dt);
        step_critically_damped(&mut cy, &mut cy_vel, target_y, omega, dt);
        cx = clamp_pan_for_zoom(cx, zoom);
        cy = clamp_pan_for_zoom(cy, zoom);

        // Latest cursor target: strictly Move or Click (exclude EventKind::Focus),
        // then smoothly glide via critically-damped spring physics.
        let cursor_target = sorted_events
            .iter()
            .rev()
            .find(|e| matches!(e.kind, EventKind::Move | EventKind::Click) && e.time_ms <= t_ms)
            .map(|e| {
                let x = if e.x.is_finite() {
                    e.x.clamp(0.0, 1.0)
                } else {
                    0.5
                };
                let y = if e.y.is_finite() {
                    e.y.clamp(0.0, 1.0)
                } else {
                    0.5
                };
                (x, y)
            });

        let cursor = match cursor_target {
            Some((tx, ty)) => {
                match &mut cursor_state {
                    None => {
                        cursor_state = Some((tx, ty, 0.0, 0.0));
                    }
                    Some((cur_x, cur_y, cur_vx, cur_vy)) => {
                        step_critically_damped(cur_x, cur_vx, tx, cursor_omega, dt);
                        step_critically_damped(cur_y, cur_vy, ty, cursor_omega, dt);
                        *cur_x = cur_x.clamp(0.0, 1.0);
                        *cur_y = cur_y.clamp(0.0, 1.0);
                    }
                }
                cursor_state.map(|(x, y, _, _)| (x, y))
            }
            None => None,
        };

        // Active click ripple (extended to 750ms so it stays visible through zoom peak)
        let click_ripple = sorted_events
            .iter()
            .rev()
            .find(|e| {
                e.kind == EventKind::Click
                    && e.time_ms <= t_ms
                    && t_ms.saturating_sub(e.time_ms) <= ripple_ms
            })
            .map(|e| {
                let p = (t_ms.saturating_sub(e.time_ms) as f32) / (ripple_ms as f32);
                let x = if e.x.is_finite() {
                    e.x.clamp(0.0, 1.0)
                } else {
                    0.5
                };
                let y = if e.y.is_finite() {
                    e.y.clamp(0.0, 1.0)
                } else {
                    0.5
                };
                (x, y, p.clamp(0.0, 1.0))
            });

        // Active keystroke pill
        let key_label = sorted_events
            .iter()
            .rev()
            .find(|e| {
                e.key.is_some() && e.time_ms <= t_ms && t_ms.saturating_sub(e.time_ms) <= key_ms
            })
            .and_then(|e| e.key.clone());

        out.push(CameraFrame {
            time_ms: t_ms,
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

/// Pick the peak-zoom frame index for `--still-out`, or the midpoint frame if zoom is flat.
pub fn select_still_frame_index(cam_path: &[CameraFrame]) -> usize {
    if cam_path.is_empty() {
        return 0;
    }
    let min_z = cam_path
        .iter()
        .map(|f| f.zoom)
        .fold(f32::INFINITY, f32::min);
    let max_z = cam_path
        .iter()
        .map(|f| f.zoom)
        .fold(f32::NEG_INFINITY, f32::max);
    if (max_z - min_z) < 0.01 {
        return cam_path.len() / 2;
    }
    cam_path
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.zoom.total_cmp(&b.zoom))
        .map(|(i, _)| i)
        .unwrap_or(cam_path.len() / 2)
}

/// Compute strictly clamped pixel crop `(x, y, w, h)` guaranteed within `[0..src_w, 0..src_h]`.
/// Never panics even for tiny frames (`src_w < 16` or `src_h < 16`) or non-finite camera fields.
pub fn crop_rect(src_w: u32, src_h: u32, cam: &CameraFrame) -> (u32, u32, u32, u32) {
    if src_w == 0 || src_h == 0 {
        return (0, 0, 0, 0);
    }
    let z = if cam.zoom.is_finite() {
        cam.zoom.clamp(1.0, 4.0)
    } else {
        1.0
    };
    let min_w = src_w.clamp(1, 16) as f32;
    let min_h = src_h.clamp(1, 16) as f32;
    let cw = ((src_w as f32) / z).round().clamp(min_w, src_w as f32) as u32;
    let ch = ((src_h as f32) / z).round().clamp(min_h, src_h as f32) as u32;

    let half_w = (cw as f32) * 0.5;
    let half_h = (ch as f32) * 0.5;
    let norm_x = if cam.center_x.is_finite() {
        cam.center_x.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let norm_y = if cam.center_y.is_finite() {
        cam.center_y.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let cx_px = norm_x * (src_w as f32);
    let cy_px = norm_y * (src_h as f32);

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
        let peak = path.iter().map(|f| f.zoom).fold(1.0_f32, f32::max);
        assert!(
            peak > 1.5,
            "expected smooth spring zoom > 1.5, got {}",
            peak
        );
        assert!(path.last().unwrap().zoom < 1.15);

        for f in &path {
            let (x, y, w, h) = crop_rect(920, 500, f);
            assert!(x + w <= 920);
            assert!(y + h <= 500);
            assert!(w >= 16 && h >= 16);
        }
    }

    #[test]
    fn analytical_spring_is_stable_at_low_fps() {
        let events = vec![InputEvent {
            time_ms: 0,
            x: 0.3,
            y: 0.4,
            kind: EventKind::Click,
            zoom: Some(1.8),
            key: None,
        }];
        for fps in [1u32, 2, 5] {
            let path = solve_camera_path(12, fps, &events, 1.8);
            for f in &path {
                assert!(f.zoom.is_finite());
                assert!(f.zoom >= 1.0 && f.zoom <= 1.8 + 1e-5);
                assert!(f.center_x.is_finite() && f.center_y.is_finite());
            }
            // Critically damped spring must approach target monotonically without wild oscillation
            assert!(path[1].zoom >= 1.0 && path[1].zoom <= 1.8);
        }
    }

    #[test]
    fn nan_max_zoom_and_tiny_source_do_not_panic() {
        let events = vec![InputEvent {
            time_ms: 0,
            x: f32::NAN,
            y: f32::INFINITY,
            kind: EventKind::Click,
            zoom: Some(f32::NAN),
            key: None,
        }];
        let path = solve_camera_path(5, 10, &events, f32::NAN);
        assert_eq!(path.len(), 5);
        for f in &path {
            assert!((f.zoom - 1.0).abs() < 1e-5);
            let (x, y, w, h) = crop_rect(8, 6, f);
            assert_eq!((x, y, w, h), (0, 0, 8, 6));
        }
    }

    #[test]
    fn focus_event_does_not_move_cursor_and_out_of_order_events_are_sorted() {
        let events = vec![
            InputEvent {
                time_ms: 500,
                x: 0.9,
                y: 0.9,
                kind: EventKind::Focus,
                zoom: Some(1.5),
                key: None,
            },
            InputEvent {
                time_ms: 100,
                x: 0.25,
                y: 0.35,
                kind: EventKind::Move,
                zoom: None,
                key: None,
            },
        ];
        let path = solve_camera_path(8, 10, &events, 1.65);
        // At t=500ms (frame 5), cursor must still be at (0.25, 0.35), NOT (0.9, 0.9) from Focus!
        assert_eq!(path[5].cursor, Some((0.25, 0.35)));
        // Zoom should still respond to Focus event at t=500ms
        assert!(path[7].zoom > 1.2);
    }

    #[test]
    fn flat_zoom_still_selection_picks_midpoint() {
        let path = solve_camera_path(10, 10, &[], 1.0);
        assert_eq!(select_still_frame_index(&path), 5);
    }

    #[test]
    fn custom_frame_times_keep_telemetry_synchronized() {
        let events = vec![InputEvent {
            time_ms: 2000,
            x: 0.4,
            y: 0.5,
            kind: EventKind::Click,
            zoom: Some(1.65),
            key: Some("Enter".into()),
        }];
        // Even though there are only 4 frames, frame 2 occurred at t=2000ms
        let times = [0u64, 1000, 2000, 2500];
        let path = solve_camera_path_with_times(4, 10, Some(&times), &events, 1.65);
        assert!(path[1].key_label.is_none());
        assert_eq!(path[2].key_label.as_deref(), Some("Enter"));
        assert!(path[3].zoom > 1.4);
    }

    #[test]
    fn spring_cursor_trajectory_glides_smoothly_without_overshoot() {
        let events = vec![
            InputEvent {
                time_ms: 0,
                x: 0.10,
                y: 0.20,
                kind: EventKind::Move,
                zoom: None,
                key: None,
            },
            InputEvent {
                time_ms: 100,
                x: 0.90,
                y: 0.80,
                kind: EventKind::Click,
                zoom: Some(1.5),
                key: None,
            },
        ];
        let path = solve_camera_path(18, 20, &events, 1.5);
        // Frame 0 snaps directly to first cursor event (no fly-in from center)
        assert_eq!(path[0].cursor, Some((0.10, 0.20)));

        // Immediately after target jumps to (0.90, 0.80) at t=100ms (frame 2),
        // cursor must glide smoothly through intermediate coordinates with zero overshoot
        let (mid_x, mid_y) = path[3].cursor.unwrap();
        assert!(
            mid_x > 0.15 && mid_x < 0.88,
            "expected smooth intermediate cursor x, got {}",
            mid_x
        );
        assert!(
            mid_y > 0.25 && mid_y < 0.78,
            "expected smooth intermediate cursor y, got {}",
            mid_y
        );

        let mut prev_x = 0.10_f32;
        for f in &path {
            let (cx, cy) = f.cursor.unwrap();
            assert!(
                cx >= prev_x - 1e-4,
                "cursor moved backward: {} < {}",
                cx,
                prev_x
            );
            assert!(cx <= 0.90 + 1e-4, "cursor overshot target x: {}", cx);
            assert!(cy <= 0.80 + 1e-4, "cursor overshot target y: {}", cy);
            prev_x = cx;
        }
        // Converges close to target by end of clip
        let (end_x, end_y) = path.last().unwrap().cursor.unwrap();
        assert!((end_x - 0.90).abs() < 0.02);
        assert!((end_y - 0.80).abs() < 0.02);
    }

    #[test]
    fn spring_cursor_remains_bounded_with_irregular_frame_times() {
        let events = vec![
            InputEvent {
                time_ms: 0,
                x: 0.0,
                y: 1.0,
                kind: EventKind::Move,
                zoom: None,
                key: None,
            },
            InputEvent {
                time_ms: 50,
                x: 1.0,
                y: 0.0,
                kind: EventKind::Move,
                zoom: None,
                key: None,
            },
        ];
        let times = [0u64, 50, 50, 1200, 1250];
        let path = solve_camera_path_with_times(5, 12, Some(&times), &events, 1.5);
        for f in &path {
            let (cx, cy) = f.cursor.unwrap();
            assert!(cx.is_finite() && (0.0..=1.0).contains(&cx));
            assert!(cy.is_finite() && (0.0..=1.0).contains(&cy));
        }
    }
}
