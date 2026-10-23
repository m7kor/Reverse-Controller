//! Stick deflection to per-frame travel, shared by the window mover and the
//! on-screen keyboard.
//!
//! Both move something with a stick, and both want the same feel: the travel
//! starts at the edge of the dead zone, grows with a slight curve, and is
//! measured in time so the frame rate does not change the speed. Only the unit
//! and the top speed differ - physical pixels for another program's window,
//! logical points for this program's own overlay - so those are parameters.

/// A frame that took longer than this is treated as this long.
///
/// After a stall (a debugger pause, the compositor hitching, a laptop waking)
/// a stick held at full push would otherwise carry the target across the
/// screen in one step.
const MAX_DT: f64 = 0.05;

/// How far to travel this frame for `axes` at `speed` per second.
///
/// `axes` are XInput values (-32768..=32767, Y up). The result is in screen
/// direction: Y is inverted, because screen Y grows downwards. `deadzone` is
/// the configured dead-zone radius; the travel is measured from its edge, so
/// the target starts from a standstill instead of at a quarter of its top
/// speed. `speed` is in the caller's unit (pixels or points per second), and
/// must match the unit the result is added to.
pub fn delta(axes: (f32, f32), deadzone: f32, speed: f32, dt: f64) -> (f32, f32) {
    let (x, y) = (
        axes.0.clamp(-32767.0, 32767.0),
        axes.1.clamp(-32767.0, 32767.0),
    );
    let mag = (x * x + y * y).sqrt();
    if mag <= deadzone || mag == 0.0 {
        return (0.0, 0.0);
    }
    let push = ((mag - deadzone) / (32767.0 - deadzone).max(1.0)).clamp(0.0, 1.0);
    // A slight curve gives the first part of the travel finer control without
    // leaving a full push feeling slow.
    let push = push.powf(1.35);
    let (ux, uy) = (x / mag, y / mag);
    let step = speed * push * dt.clamp(0.0, MAX_DT) as f32;
    (ux * step, -uy * step)
}

/// How long the stick must stay inside the release threshold before a window
/// that is being moved or resized is put down.
///
/// A stick swept across the centre on its way to the other direction dips
/// inside the threshold for only a few frames. Letting go there drops the
/// window mid-gesture, and the next frame picks up whatever is under the
/// pointer - which is not necessarily the window that was just dropped. The
/// stick's travel inside the dead zone is zero, so the wait costs nothing.
pub const RELEASE_AFTER: f32 = 0.15;

/// A stick's "let go" timer.
///
/// `update` is fed whether the stick is still holding the gesture and this
/// frame's time, and says when the gesture should end: once the stick has
/// been inside the release threshold for [`RELEASE_AFTER`] without
/// interruption. Coming back out of the threshold resets it, so a sweep
/// through the centre never lets go.
#[derive(Debug, Default, Clone, Copy)]
pub struct ReleaseTimer {
    below: f32,
}

impl ReleaseTimer {
    pub fn update(&mut self, held: bool, dt: f32) -> bool {
        if held {
            self.below = 0.0;
            return false;
        }
        self.below += dt.max(0.0);
        self.below >= RELEASE_AFTER
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 125.0;
    const ZONE: f32 = 8000.0;
    const SPEED: f32 = 1200.0;

    #[test]
    fn a_stick_inside_the_dead_zone_does_not_move() {
        assert_eq!(delta((0.0, 0.0), ZONE, SPEED, DT), (0.0, 0.0));
        assert_eq!(delta((ZONE, 0.0), ZONE, SPEED, DT), (0.0, 0.0));
        assert_eq!(delta((-4000.0, 4000.0), ZONE, SPEED, DT), (0.0, 0.0));
    }

    #[test]
    fn the_travel_is_measured_from_the_edge_of_the_dead_zone() {
        // Just outside the edge is a creep, not a quarter of the top speed.
        let creep = delta((ZONE + 80.0, 0.0), ZONE, SPEED, DT).0;
        assert!(creep > 0.0 && creep < 1.0, "creep was {creep}");
        // Full deflection gives exactly the top speed.
        let full = delta((32767.0, 0.0), ZONE, SPEED, DT).0;
        assert!((full - SPEED * DT as f32).abs() < 0.01, "full was {full}");
    }

    #[test]
    fn a_diagonal_push_is_not_faster_than_a_straight_one() {
        let len = |(x, y): (f32, f32)| (x * x + y * y).sqrt();
        let straight = delta((32767.0, 0.0), ZONE, SPEED, 0.01);
        let diagonal = delta((23170.0, 23170.0), ZONE, SPEED, 0.01);
        assert!((len(straight) - len(diagonal)).abs() < 0.01);
    }

    #[test]
    fn pushing_up_moves_towards_the_top_of_the_screen() {
        assert!(delta((0.0, 32767.0), ZONE, SPEED, DT).1 < 0.0);
        assert!(delta((0.0, -32767.0), ZONE, SPEED, DT).1 > 0.0);
    }

    #[test]
    fn the_speed_does_not_depend_on_the_frame_rate() {
        let fast: f32 = (0..100)
            .map(|_| delta((32767.0, 0.0), ZONE, SPEED, 0.01).0)
            .sum();
        let slow: f32 = (0..50)
            .map(|_| delta((32767.0, 0.0), ZONE, SPEED, 0.02).0)
            .sum();
        assert!(
            (fast - slow).abs() < 1.0,
            "frame rate changed the speed: {fast} vs {slow}"
        );
        assert!(
            (fast - SPEED).abs() < 5.0,
            "one second should be ~{SPEED}, got {fast}"
        );
    }

    #[test]
    fn a_stalled_frame_does_not_become_a_jump() {
        assert_eq!(
            delta((32767.0, 0.0), ZONE, SPEED, 5.0),
            delta((32767.0, 0.0), ZONE, SPEED, MAX_DT)
        );
        assert_eq!(delta((32767.0, 0.0), ZONE, SPEED, -1.0), (0.0, 0.0));
    }

    #[test]
    fn out_of_range_axes_are_clamped_to_a_full_push() {
        assert_eq!(
            delta((40000.0, 0.0), ZONE, SPEED, DT),
            delta((32767.0, 0.0), ZONE, SPEED, DT)
        );
        assert_eq!(
            delta((-40000.0, -40000.0), ZONE, SPEED, DT),
            delta((-32767.0, -32767.0), ZONE, SPEED, DT)
        );
    }

    #[test]
    fn a_stick_swept_through_the_centre_does_not_let_go() {
        let mut timer = ReleaseTimer::default();
        // The dip of a flick: a few frames near the centre, then out the
        // other side, all faster than the release delay.
        for _ in 0..5 {
            assert!(!timer.update(false, DT as f32));
        }
        assert!(!timer.update(true, DT as f32));
        assert!(
            !timer.update(false, DT as f32),
            "the flick's dip must not count towards the release"
        );
    }

    #[test]
    fn a_stick_brought_back_to_the_middle_lets_go_after_a_moment() {
        let mut timer = ReleaseTimer::default();
        assert!(!timer.update(false, RELEASE_AFTER - 0.01));
        assert!(timer.update(false, 0.02));
    }

    #[test]
    fn coming_back_out_of_the_middle_resets_the_release_timer() {
        let mut timer = ReleaseTimer::default();
        assert!(!timer.update(false, 0.1));
        assert!(!timer.update(true, DT as f32));
        assert!(!timer.update(false, 0.1));
        assert!(timer.update(false, 0.1));
    }

    #[test]
    fn a_negative_frame_time_does_not_rewind_the_release_timer() {
        let mut timer = ReleaseTimer::default();
        assert!(!timer.update(false, 0.1));
        assert!(!timer.update(false, -5.0));
        assert!(timer.update(false, 0.05));
    }
}
