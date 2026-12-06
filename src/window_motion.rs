//! Smooth controller dragging and bound travel queued for a slow window.
#[derive(Clone, Debug)]
pub struct WindowMotion {
    velocity: (f32, f32),
    elapsed: f32,
    period: f32,
}
impl WindowMotion {
    pub fn new(refresh: f32) -> Self {
        let hz = if refresh.is_finite() && refresh >= 30.0 {
            refresh.clamp(30.0, 120.0)
        } else {
            60.0
        };
        Self {
            velocity: (0.0, 0.0),
            elapsed: 1.0 / hz,
            period: 1.0 / hz,
        }
    }
    pub fn set_refresh(&mut self, hz: f32) {
        let period = if hz.is_finite() && hz >= 30.0 {
            1.0 / hz.clamp(30.0, 120.0)
        } else {
            1.0 / 60.0
        };
        if (period - self.period).abs() > f32::EPSILON {
            self.period = period;
            self.elapsed = self.elapsed.min(period);
        }
    }
    pub fn step(&mut self, raw: (f32, f32), dt: f64) -> (f32, f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return (0.0, 0.0);
        }
        let dt = dt.min(0.05) as f32;
        self.elapsed = (self.elapsed + dt).min(self.period * 2.0);
        if raw == (0.0, 0.0) {
            self.velocity = (0.0, 0.0);
            return (0.0, 0.0);
        }
        // Exact integration of a 45ms response avoids frame-rate dependence.
        let tau = 0.045_f32;
        let decay = (-dt / tau).exp();
        let axis = |old: f32, delta: f32| {
            let target = delta / dt;
            (
                target * dt + (old - target) * tau * (1.0 - decay),
                target + (old - target) * decay,
            )
        };
        let (dx, vx) = axis(self.velocity.0, raw.0);
        let (dy, vy) = axis(self.velocity.1, raw.1);
        self.velocity = (vx, vy);
        (dx, dy)
    }
    pub fn take_frame(&mut self) -> bool {
        if self.elapsed < self.period {
            return false;
        }
        self.elapsed %= self.period;
        true
    }
    pub fn bound_lead(&self, position: (f32, f32), actual: (i32, i32)) -> (f32, f32) {
        let max = (1200.0 * self.period * 2.0).clamp(20.0, 80.0);
        (
            position
                .0
                .clamp(actual.0 as f32 - max, actual.0 as f32 + max),
            position
                .1
                .clamp(actual.1 as f32 - max, actual.1 as f32 + max),
        )
    }
}
pub fn title_anchor(rect: (i32, i32, i32, i32), top_border: i32) -> (i32, i32) {
    (
        rect.0 + rect.2 / 2,
        rect.1 + (top_border.max(0) + 16).min((rect.3 - 1).max(0)),
    )
}

/// Track actual motion even when it is only one pixel; never wait for a
/// distance threshold or jump ahead to an unacknowledged requested rectangle.
pub fn changed_title_anchor(
    last: &mut Option<(i32, i32)>,
    actual: (i32, i32, i32, i32),
    border: i32,
) -> Option<(i32, i32)> {
    let anchor = title_anchor(actual, border);
    if *last == Some(anchor) {
        return None;
    }
    *last = Some(anchor);
    Some(anchor)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pointer_follows_every_actual_pixel_without_distance_jumps() {
        let mut last = None;
        for x in 100..120 {
            assert_eq!(
                changed_title_anchor(&mut last, (x, 50, 800, 600), 8),
                Some((x + 400, 74))
            );
            assert_eq!(changed_title_anchor(&mut last, (x, 50, 800, 600), 8), None);
        }
        assert_eq!(
            changed_title_anchor(&mut last, (-400, -500, 800, 600), 8),
            Some((0, -476))
        );
    }
    #[test]
    fn time_based_smoothing_and_neutral_stop() {
        let mut distances = Vec::new();
        for hz in [50, 125, 240] {
            let mut m = WindowMotion::new(60.0);
            let dt = 1.0 / hz as f64;
            let mut x = 0.0;
            for _ in 0..hz {
                x += m.step((1200.0 * dt as f32, 0.0), dt).0;
            }
            assert_eq!(m.step((0.0, 0.0), dt), (0.0, 0.0));
            distances.push(x);
        }
        assert!((distances[0] - distances[1]).abs() < 0.1);
        assert!((distances[1] - distances[2]).abs() < 0.1);
    }
    #[test]
    fn reversal_pacing_and_lag_are_bounded() {
        let mut m = WindowMotion::new(60.0);
        for _ in 0..30 {
            m.step((9.6, 0.0), 0.008);
        }
        let dx = m.step((-9.6, 0.0), 0.008).0;
        assert!(dx > 0.0 && dx < 9.6);
        let bounded = m.bound_lead((10000.0, -10000.0), (100, 100));
        assert!((bounded.0 - 140.0).abs() < 0.001 && (bounded.1 - 60.0).abs() < 0.001);
        let mut frames = 0;
        for _ in 0..125 {
            m.step((9.6, 0.0), 0.008);
            if m.take_frame() {
                frames += 1;
            }
        }
        assert!((59..=62).contains(&frames));
        assert_eq!(title_anchor((0, 0, 800, 600), 8), (400, 24));
        assert_eq!(title_anchor((0, -500, 800, 10), 8), (400, -491));
    }
}

#[cfg(test)]
mod refresh_regressions {
    use super::*;
    #[test]
    fn monitor_rate_change_updates_pacing_without_resetting_velocity() {
        let mut m = WindowMotion::new(60.0);
        m.step((9.6, 0.0), 0.008);
        let velocity = m.velocity;
        m.set_refresh(99.0);
        assert!((m.period - 1.0 / 99.0).abs() < 0.000001);
        assert_eq!(m.velocity, velocity);
        m.set_refresh(f32::NAN);
        assert!((m.period - 1.0 / 60.0).abs() < 0.000001);
        m.set_refresh(360.0);
        assert!((m.period - 1.0 / 120.0).abs() < 0.000001);
    }
}
