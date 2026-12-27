//! Centralized engine lifecycle and input-state recovery.
//! This module owns quiescence, release and shutdown transitions; no
//! native injection happens in the pure InputCore reducer.

use super::*;

impl Engine {
    /// Release held input once when control stops (disabled, paused for a
    /// fullscreen app, or disconnected) instead of on every frame.
    pub(super) fn quiesce(&mut self) {
        if !self.quiesced {
            self.release_all_if_needed();
            self.quiesced = true;
        }
    }

    /// Put the keyboard-navigation state back the way it is before the
    /// keyboard opens.
    ///
    /// Both leaving the keyboard normally and tearing the engine down go
    /// through here. The auto-repeat deadlines in particular must not
    /// survive one of them: a deadline left behind fires straight away in
    /// the next session, so a key that was being repeated would repeat
    /// again the moment the keyboard came back.
    ///
    /// `suppress` is the set of buttons that are still physically held and
    /// must not act again until they are released.
    pub(super) fn reset_nav_state(&mut self, suppress: u16) {
        self.nav_active = false;
        self.nav_last_raise = 0.0;
        self.nav_grid_active = false;
        self.nav_prev_buttons = 0;
        self.nav_suppress_buttons = suppress;
        self.nav_was_moving = false;
        self.nav_was_moving_right = false;
        self.nav_cooldown = 0.0;
        self.nav_right_cooldown = 0.0;
        self.nav_backspace_down = 0.0;
        self.nav_backspace_next = 0.0;
        self.nav_space_down = 0.0;
        self.nav_space_next = 0.0;
        self.nav_caret_left_down = 0.0;
        self.nav_caret_left_next = 0.0;
        self.nav_caret_right_down = 0.0;
        self.nav_caret_right_next = 0.0;
        self.nav_stick_chord = KeyboardStickChord::default();
        self.nav_prev_left_trigger = 0;
        self.nav_prev_right_trigger = 0;
    }

    pub(super) fn release_all_if_needed(&mut self) {
        // Motors are deliberately left alone: rumble ends through its own timer,
        // and stopping it here would also cancel a game's rumble every frame
        // while it runs fullscreen.
        // This also runs after a disconnect has already cleared was_connected.
        // Held input must be released regardless of the hardware flag.
        for e in &mut self.digital {
            if e.is_down {
                let action = e.def.action.clone();
                on_released(
                    &action,
                    &mut self.key,
                    &self.xinput,
                    self.config.controller.controller_index,
                );
                e.is_down = false;
            }
            e.was_pressed = false;
        }
        self.key.release_all();
        self.move_state = MoveState::default();
        self.current_mods = 0;
        self.next_mods = 0;
        self.reset_nav_state(0);
        self.switcher_active = false;
        self.switcher_prev_buttons = 0;
        self.switcher_was_moving = false;
        self.switcher_cooldown = 0.0;
        self.window_layer = false;
        self.window_prev_buttons = 0;
        self.window_suppress_buttons = 0;
        self.window_drag_armed = false;
        self.window_resize_armed = false;
        self.bumper_gate.reset();
        self.back_start_gate.reset();
        if self.drag_locked {
            mouse::button_up(crate::mouse::MouseButton::Left);
            self.drag_locked = false;
        }
        // A held in keyboard pointer mode presses the real left button.
        if self.nav_mouse_down {
            mouse::button_up(crate::mouse::MouseButton::Left);
            self.nav_mouse_down = false;
        }
        // Abandon any in-progress stick-driven window move/resize. Dropping the
        // state intentionally skips the release-path snap/maximise logic, so a
        // disable, disconnect or fullscreen pause cannot move the window after
        // the user let go.
        self.stick_drag_state = None;
        self.stick_resize_state = None;
        self.recent_window = None;
        crate::snap_overlay::hide();
        crate::platform::note_controller_left_release();
    }

    /// Graceful shutdown: release keys and stop all rumble.
    pub fn shutdown(&mut self) {
        self.xinput.stop_all_vibration();
        self.rumble_until = 0.0;
        self.release_all_if_needed();
        self.key.release_all();
        // Also covers keys held by other pressers (the on-screen keyboard).
        crate::keys::release_held_keys();
    }
}
