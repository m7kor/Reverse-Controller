//! Pointer control logic extracted from the controller engine.
//! State ownership stays in the parent Engine; no new workers or locks.

use super::*;

impl Engine {
    /// `axes` are raw XInput units (see `shape_stick`). Movement is computed as
    /// pixels-per-second × `dt`, which is what `speed` is defined as, with the
    /// sub-pixel remainder carried in `leftover_*` so slow walks do not get
    /// rounded away to nothing.
    pub(super) fn mouse_move(&mut self, axes: (f32, f32), dt: f64, inverted: bool) {
        if axes.0 == 0.0 && axes.1 == 0.0 {
            self.move_state.accel_accum = 0.0;
            self.move_state.cruise_time = 0.0;
            self.move_state.leftover_x = 0.0;
            self.move_state.leftover_y = 0.0;
            return;
        }
        let mut m = self.config.mouse.clone();
        let mut factor = 1.0;
        if m.sniper_enabled && self.current_lt > 0 {
            let trigger_ratio = (self.current_lt as f32) / 255.0;
            factor *= 1.0 - (1.0 - m.sniper_scale) * trigger_ratio;
        }
        // Smart pointer: ease off over links and buttons.
        let norm = ((axes.0 * axes.0 + axes.1 * axes.1).sqrt() / 32767.0).min(1.0);
        let over_target =
            m.smart_pointer && self.injected.is_none() && crate::platform::cursor_is_hand();
        self.move_state.target_slow = ease_toward(
            self.move_state.target_slow,
            target_slowdown(norm, over_target),
            dt,
        );
        factor *= 1.0 - (1.0 - m.smart_pointer_speed.clamp(0.1, 1.0)) * self.move_state.target_slow;
        if factor < 1.0 {
            m.speed *= factor;
            if m.speed_x > 0.0 {
                m.speed_x *= factor;
            }
            if m.speed_y > 0.0 {
                m.speed_y *= factor;
            }
            m.acceleration *= factor;
        }
        let (px, py) = pointer_delta(
            axes,
            &m,
            &mut self.move_state.accel_accum,
            &mut self.move_state.cruise_time,
            dt,
            self.move_state.leftover_x,
            self.move_state.leftover_y,
        );
        self.move_state.leftover_x = px.fract();
        self.move_state.leftover_y = py.fract();

        // Screen Y grows downwards; stick Y grows upwards, so the default
        // (`inverted == false`) negates it. The remainder is carried *after*
        // this sign is applied, otherwise a slow vertical walk alternates
        // between rounding up and rounding down and can stall.
        let y_scalar: f32 = if inverted { 1.0 } else { -1.0 };
        let (ix, iy) = (px.trunc() as i32, (py * y_scalar).trunc() as i32);
        if ix != 0 || iy != 0 {
            mouse::move_relative(ix, iy);
            crate::platform::check_controller_drag();
        }
    }

    /// Right stick → wheel. `axes` are raw XInput units.
    /// Accumulates sub-pixel ticks in `scroll_accum_*` so slow micro-deflection
    /// scrolling is butter-smooth and never dropped.
    pub(super) fn mouse_scroll(&mut self, axes: (f32, f32), dt: f64, flip_y: bool) {
        let (ticks_x, ticks_y) = scroll_ticks(
            axes,
            &self.config.mouse,
            self.config.controller.right_stick_dead_zone as f32,
            dt,
            flip_y,
        );
        if ticks_x == 0.0 && ticks_y == 0.0 {
            // Stick released: drop the leftover fraction so the next touch
            // does not fire a stray wheel tick.
            self.move_state.scroll_accum_x = 0.0;
            self.move_state.scroll_accum_y = 0.0;
            return;
        }
        self.move_state.scroll_accum_y += ticks_y;
        self.move_state.scroll_accum_x += ticks_x;

        let step_y = self.move_state.scroll_accum_y.trunc() as i32;
        if step_y != 0 {
            self.move_state.scroll_accum_y -= step_y as f32;
            mouse::scroll_vertical(step_y);
        }

        let step_x = self.move_state.scroll_accum_x.trunc() as i32;
        if step_x != 0 {
            self.move_state.scroll_accum_x -= step_x as f32;
            mouse::scroll_horizontal(step_x);
        }
    }
}
