//! Shared controller-navigation state for the on-screen virtual keyboard.
//!
//! When the keyboard is visible the engine switches into "keyboard mode": it
//! stops the normal mouse/key bindings and instead feeds directional steps and
//! button edges here. The virtual-keyboard overlay drains this each frame to
//! move its cursor and press keys — this is how you drive the keyboard with the
//! controller (the port of the original `GetKeyboardModeBindings` idea).

#[derive(Default, Clone, Copy)]
pub struct VkNav {
    /// Accumulated horizontal grid steps (-1 left, +1 right). Drained by the UI.
    pub dx: i32,
    /// Accumulated vertical grid steps (-1 up, +1 down).
    pub dy: i32,
    /// Number of "select key" presses (A).
    pub select: u32,
    /// Number of backspace presses (X).
    pub backspace: u32,
    /// Number of delete-word presses (RT + X).
    pub delete_word: u32,
    /// Number of space presses (Y).
    pub space: u32,
    /// Number of accept-prediction presses (RT + Y).
    pub accept_prediction: u32,
    /// Number of close requests (B / O, the ✕ button, or Back).
    pub close: u32,
    /// Move text cursor left in text field (L1 / LB).
    pub caret_left: u32,
    /// Move text cursor right in text field (R1 / RB).
    pub caret_right: u32,
    /// Number of Shift-latch toggles (RightShoulder / RightTrigger).
    pub shift: u32,
    /// Number of layer toggles (?123 / ABC).
    pub layer: u32,
    /// Number of language toggles (EN / ع).
    pub lang: u32,
    /// Number of Enter presses (Start).
    pub enter: u32,
    /// Number of Shift+Enter presses (RT + Start).
    pub shift_enter: u32,
    /// Number of hide requests (LeftThumb / L3 in the original).
    pub hide: u32,
    /// Raw left stick X (-32768..32767) for radial menu steering.
    pub stick_x: f32,
    /// Raw left stick Y (-32768..32767) for radial menu steering.
    pub stick_y: f32,
    /// Accumulated right stick horizontal grid steps (-1 left, +1 right) for Dual-Stick Split mode.
    pub rx: i32,
    /// Accumulated right stick vertical grid steps (-1 up, +1 down) for Dual-Stick Split mode.
    pub ry: i32,
    /// Number of "select left key" presses (Left Trigger in Dual-Stick Split mode).
    pub select_left: u32,
    /// Number of "select right key" presses (Right Trigger in Dual-Stick Split mode).
    pub select_right: u32,
    /// Number of requests to toggle Dual-Stick Split Keyboard mode.
    pub toggle_split: u32,
    /// Number of requests to toggle Keyboard Repositioning / Move Mode (R3).
    pub reposition_toggle: u32,
    /// Raw right stick X (-32768..32767) for keyboard repositioning.
    pub right_stick_x: f32,
    /// Raw right stick Y (-32768..32767) for keyboard repositioning.
    pub right_stick_y: f32,
    /// The configured right-stick dead zone, so repositioning starts moving at
    /// the same push as moving a window.
    pub right_stick_dead_zone: f32,
    /// Whether keyboard repositioning / move mode is currently active.
    pub is_repositioning: bool,
    /// Whether D-pad arrow navigation is actively focused on the keyboard grid.
    /// When false, the yellow focus highlight is hidden and Button A clicks with the mouse pointer.
    pub grid_nav_active: bool,
    /// Set by the keyboard while Dual-Stick Split mode is on. The engine then
    /// drives both cursors from the sticks and selects with the triggers.
    pub split_mode: bool,
    /// Set by the overlay while the radial menu is shown, so the left stick
    /// steers the menu instead of the pointer.
    pub radial_active: bool,
}

impl VkNav {
    /// Read the pending state and reset it (single consumer).
    #[cfg_attr(not(feature = "gui"), allow(dead_code))]
    pub fn drain(&mut self) -> VkNav {
        let is_rep = self.is_repositioning;
        let is_grid = self.grid_nav_active;
        let split = self.split_mode;
        let radial = self.radial_active;
        let rx = self.right_stick_x;
        let ry = self.right_stick_y;
        let rz = self.right_stick_dead_zone;
        let sx = self.stick_x;
        let sy = self.stick_y;
        let mut s = *self;
        *self = VkNav::default();
        self.is_repositioning = is_rep;
        self.grid_nav_active = is_grid;
        self.split_mode = split;
        self.radial_active = radial;
        self.right_stick_x = rx;
        self.right_stick_y = ry;
        self.right_stick_dead_zone = rz;
        self.stick_x = sx;
        self.stick_y = sy;
        // Bound work per frame without losing queued presses on slow frames.
        self.select = s.select.saturating_sub(32);
        s.select = s.select.min(32);
        self.select_left = s.select_left.saturating_sub(32);
        s.select_left = s.select_left.min(32);
        self.select_right = s.select_right.saturating_sub(32);
        s.select_right = s.select_right.min(32);
        self.backspace = s.backspace.saturating_sub(32);
        s.backspace = s.backspace.min(32);
        self.delete_word = s.delete_word.saturating_sub(32);
        s.delete_word = s.delete_word.min(32);
        self.space = s.space.saturating_sub(32);
        s.space = s.space.min(32);
        self.accept_prediction = s.accept_prediction.saturating_sub(32);
        s.accept_prediction = s.accept_prediction.min(32);
        self.caret_left = s.caret_left.saturating_sub(32);
        s.caret_left = s.caret_left.min(32);
        self.caret_right = s.caret_right.saturating_sub(32);
        s.caret_right = s.caret_right.min(32);
        self.enter = s.enter.saturating_sub(32);
        s.enter = s.enter.min(32);
        self.shift_enter = s.shift_enter.saturating_sub(32);
        s.shift_enter = s.shift_enter.min(32);
        s
    }

    /// Cancel actions on hide/reopen while retaining mode and analog state.
    pub fn clear_pending_input(&mut self) {
        let _ = self.drain();
        self.select = 0;
        self.select_left = 0;
        self.select_right = 0;
        self.backspace = 0;
        self.delete_word = 0;
        self.space = 0;
        self.accept_prediction = 0;
        self.caret_left = 0;
        self.caret_right = 0;
        self.enter = 0;
        self.shift_enter = 0;
    }

    /// Reset any queued close or hide signals so stale cancel requests never kill a newly opened keyboard.
    pub fn clear_close_and_hide(&mut self) {
        self.close = 0;
        self.hide = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_frames_retain_excess_presses_and_cancel_drops_them() {
        let mut nav = VkNav {
            select_left: 75,
            backspace: 75,
            space: 75,
            split_mode: true,
            ..Default::default()
        };
        let mut total = (0, 0, 0);
        for expected in [32, 32, 11] {
            let frame = nav.drain();
            assert_eq!(
                (frame.select_left, frame.backspace, frame.space),
                (expected, expected, expected)
            );
            total.0 += frame.select_left;
            total.1 += frame.backspace;
            total.2 += frame.space;
        }
        assert_eq!(total, (75, 75, 75));
        nav.select_left = 100;
        nav.enter = 100;
        nav.hide = 1;
        nav.clear_pending_input();
        let next = nav.drain();
        assert_eq!((next.select_left, next.enter, next.hide), (0, 0, 0));
        assert!(next.split_mode);
    }

    #[test]
    fn drain_preserves_is_repositioning_and_analog_sticks() {
        let mut nav = VkNav {
            dx: 3,
            select: 1,
            close: 2,
            is_repositioning: true,
            right_stick_x: 12000.0,
            right_stick_y: -8000.0,
            stick_x: 5000.0,
            stick_y: -5000.0,
            split_mode: true,
            radial_active: true,
            ..Default::default()
        };

        let drained = nav.drain();
        assert!(
            nav.split_mode && nav.radial_active,
            "mode flags are state, not events"
        );
        assert_eq!(drained.dx, 3);
        assert_eq!(drained.select, 1);
        assert_eq!(drained.close, 2);
        assert!(drained.is_repositioning);
        assert_eq!(drained.right_stick_x, 12000.0);
        assert_eq!(drained.right_stick_y, -8000.0);

        assert_eq!(nav.dx, 0);
        assert_eq!(nav.select, 0);
        assert_eq!(nav.close, 0);
        assert!(
            nav.is_repositioning,
            "is_repositioning must persist after drain"
        );
        assert_eq!(
            nav.right_stick_x, 12000.0,
            "analog stick X must persist after drain"
        );
        assert_eq!(
            nav.right_stick_y, -8000.0,
            "analog stick Y must persist after drain"
        );
        assert_eq!(nav.stick_x, 5000.0, "left stick X must persist after drain");
        assert_eq!(
            nav.stick_y, -5000.0,
            "left stick Y must persist after drain"
        );

        nav.close = 1;
        nav.hide = 1;
        nav.clear_close_and_hide();
        assert_eq!(nav.close, 0);
        assert_eq!(nav.hide, 0);
    }

    #[test]
    fn test_ergonomic_shortcuts_drain_properly() {
        let mut nav = VkNav {
            delete_word: 2,
            accept_prediction: 1,
            ..Default::default()
        };
        let drained = nav.drain();
        assert_eq!(drained.delete_word, 2);
        assert_eq!(drained.accept_prediction, 1);
        assert_eq!(nav.delete_word, 0);
        assert_eq!(nav.accept_prediction, 0);
    }
}
