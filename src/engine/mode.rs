//! Pure arbitration of controller modes, with a neutral-before-reuse barrier.
//!
//! There is one highest-priority destination for each input frame. The router
//! does not inject input or own Windows windows; native transitions remain in
//! Engine, and emergency release stays in engine/recovery.rs.

use super::*;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum InputMode {
    #[default]
    Disconnected,
    Disabled,
    GamePassThrough,
    Keyboard,
    KeyboardExit,
    TaskSwitcher,
    Window,
    Desktop,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ModeSignals {
    pub enabled: bool,
    pub game_fullscreen: bool,
    pub keyboard_visible: bool,
    pub keyboard_was_active: bool,
    pub task_switcher_visible: bool,
    pub window_enabled: bool,
    pub window_was_active: bool,
    pub buttons: u16,
}

/// Priority follows the existing Windows app: protection and native gameplay
/// before on-screen text, task-switcher and window gestures, then bindings.
/// A keyboard close takes one frame to release prior navigation ownership.
pub(super) fn select_mode(s: ModeSignals) -> InputMode {
    if !s.enabled {
        InputMode::Disabled
    } else if s.game_fullscreen {
        InputMode::GamePassThrough
    } else if s.keyboard_visible {
        InputMode::Keyboard
    } else if s.keyboard_was_active {
        InputMode::KeyboardExit
    } else if s.task_switcher_visible {
        InputMode::TaskSwitcher
    } else if s.window_was_active
        || (s.window_enabled
            && s.buttons & (B_LEFT_SHOULDER | B_RIGHT_SHOULDER)
                == B_LEFT_SHOULDER | B_RIGHT_SHOULDER)
    {
        InputMode::Window
    } else {
        InputMode::Desktop
    }
}

#[derive(Default)]
pub(super) struct ModeRouter {
    current: InputMode,
    /// Shares the same pure held-control barrier as device handoff; prevents
    /// stale keys, trigger pulls or stick movement crossing mode boundaries.
    stale: DeviceSuppression,
}

impl ModeRouter {
    /// Record a configuration-level disable immediately, including when the
    /// user toggles twice between polls. The next enabled frame must still
    /// pass through the held-input barrier.
    pub fn disable(&mut self) {
        self.current = InputMode::Disabled;
        self.stale = DeviceSuppression::default();
    }

    pub fn reset(&mut self) {
        self.current = InputMode::Disconnected;
        self.stale = DeviceSuppression::default();
    }

    #[cfg(test)]
    pub fn current(&self) -> InputMode {
        self.current
    }

    pub fn filter(
        &mut self,
        gamepad: w32::XINPUT_GAMEPAD,
        config: &crate::config::ControllerSettings,
    ) -> w32::XINPUT_GAMEPAD {
        self.stale.filter(
            gamepad,
            config.trigger_threshold,
            config.left_stick_dead_zone,
            config.right_stick_dead_zone,
        )
    }

    /// Establish the next mode and arm an input barrier only at transitions
    /// that could reinterpret already held inputs as new OS commands.
    pub fn enter(
        &mut self,
        desired: InputMode,
        sample: &w32::XINPUT_GAMEPAD,
        config: &crate::config::ControllerSettings,
    ) -> InputMode {
        let old = self.current;
        // On resuming desktop control after native gameplay, or closing the
        // keyboard/switcher/window layer, first return through Desktop with
        // all held controls quarantined. Otherwise both bumpers could
        // immediately activate the window layer on the same frame.
        let return_from = matches!(
            old,
            InputMode::GamePassThrough
                | InputMode::Disabled
                | InputMode::KeyboardExit
                | InputMode::TaskSwitcher
                | InputMode::Window
        );
        let next = if desired != old && return_from && desired == InputMode::Window {
            InputMode::Desktop
        } else {
            desired
        };
        if next != old {
            if (return_from && next == InputMode::Desktop)
                || (next == InputMode::TaskSwitcher && old != InputMode::TaskSwitcher)
                || (next == InputMode::KeyboardExit && old == InputMode::Keyboard)
            {
                self.stale = DeviceSuppression::on_switch(
                    sample,
                    config.trigger_threshold,
                    config.left_stick_dead_zone,
                    config.right_stick_dead_zone,
                );
            }
            self.current = next;
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signals() -> ModeSignals {
        ModeSignals {
            enabled: true,
            game_fullscreen: false,
            keyboard_visible: false,
            keyboard_was_active: false,
            task_switcher_visible: false,
            window_enabled: true,
            window_was_active: false,
            buttons: 0,
        }
    }

    #[test]
    fn mode_priority_is_explicit_and_exclusive() {
        let all = ModeSignals {
            enabled: false,
            game_fullscreen: true,
            keyboard_visible: true,
            keyboard_was_active: true,
            task_switcher_visible: true,
            window_enabled: true,
            window_was_active: true,
            buttons: B_LEFT_SHOULDER | B_RIGHT_SHOULDER,
        };
        assert_eq!(select_mode(all), InputMode::Disabled);
        assert_eq!(
            select_mode(ModeSignals {
                enabled: true,
                ..all
            }),
            InputMode::GamePassThrough
        );
        assert_eq!(
            select_mode(ModeSignals {
                game_fullscreen: false,
                enabled: true,
                ..all
            }),
            InputMode::Keyboard
        );
        assert_eq!(
            select_mode(ModeSignals {
                keyboard_visible: false,
                game_fullscreen: false,
                enabled: true,
                ..all
            }),
            InputMode::KeyboardExit
        );
        assert_eq!(
            select_mode(ModeSignals {
                keyboard_was_active: false,
                keyboard_visible: false,
                game_fullscreen: false,
                enabled: true,
                ..all
            }),
            InputMode::TaskSwitcher
        );
        assert_eq!(
            select_mode(ModeSignals {
                task_switcher_visible: false,
                keyboard_was_active: false,
                keyboard_visible: false,
                game_fullscreen: false,
                enabled: true,
                ..all
            }),
            InputMode::Window
        );
        assert_eq!(select_mode(signals()), InputMode::Desktop);
    }

    #[test]
    fn full_screen_resume_does_not_reinterpret_held_window_chord() {
        let config = crate::config::ControllerSettings::default();
        let mut router = ModeRouter::default();
        let held = w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_SHOULDER | B_RIGHT_SHOULDER | B_A,
            sThumbLX: 26000,
            bRightTrigger: 190,
            ..Default::default()
        };
        router.enter(InputMode::GamePassThrough, &held, &config);
        assert_eq!(
            router.enter(InputMode::Window, &held, &config),
            InputMode::Desktop
        );
        assert_eq!(router.current(), InputMode::Desktop);
        let blocked = router.filter(held, &config);
        assert_eq!(blocked.wButtons, 0);
        assert_eq!(blocked.sThumbLX, 0);
        assert_eq!(blocked.bRightTrigger, 0);
        // Held controls remain suppressed until physically released.
        assert_eq!(router.filter(held, &config).wButtons, 0);
        router.filter(w32::XINPUT_GAMEPAD::default(), &config);
        assert_eq!(router.filter(held, &config).wButtons, held.wButtons);
    }

    #[test]
    fn entering_task_switcher_seeds_a_release_barrier() {
        let config = crate::config::ControllerSettings::default();
        let mut router = ModeRouter::default();
        let idle = w32::XINPUT_GAMEPAD::default();
        router.enter(InputMode::Desktop, &idle, &config);
        let held = w32::XINPUT_GAMEPAD {
            wButtons: B_A | B_X,
            sThumbLY: 24000,
            ..Default::default()
        };
        router.enter(InputMode::TaskSwitcher, &held, &config);
        assert_eq!(router.filter(held, &config).wButtons, 0);
        assert_eq!(router.filter(held, &config).sThumbLY, 0);
        router.filter(idle, &config);
        assert_eq!(router.filter(held, &config).wButtons, B_A | B_X);
    }

    #[test]
    fn switcher_has_priority_immediately_after_window_or_keyboard_exit() {
        let config = crate::config::ControllerSettings::default();
        let held = w32::XINPUT_GAMEPAD {
            wButtons: B_A | B_X,
            ..Default::default()
        };
        for old_mode in [InputMode::Window, InputMode::KeyboardExit] {
            let mut router = ModeRouter::default();
            router.enter(old_mode, &w32::XINPUT_GAMEPAD::default(), &config);
            assert_eq!(
                router.enter(InputMode::TaskSwitcher, &held, &config),
                InputMode::TaskSwitcher
            );
            assert_eq!(router.filter(held, &config).wButtons, 0);
        }
    }

    #[test]
    fn keyboard_exit_cannot_leak_buttons_into_window_mode() {
        let config = crate::config::ControllerSettings::default();
        let mut router = ModeRouter::default();
        let held = w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_SHOULDER | B_RIGHT_SHOULDER,
            ..Default::default()
        };
        router.enter(InputMode::Keyboard, &held, &config);
        assert_eq!(
            router.enter(InputMode::KeyboardExit, &held, &config),
            InputMode::KeyboardExit
        );
        assert_eq!(
            router.enter(InputMode::Window, &held, &config),
            InputMode::Desktop
        );
        assert_eq!(router.filter(held, &config).wButtons, 0);
        router.filter(w32::XINPUT_GAMEPAD::default(), &config);
        assert_eq!(router.filter(held, &config).wButtons, held.wButtons);
    }

    #[test]
    fn active_window_mode_is_not_reclassified_as_a_new_mode_each_frame() {
        let config = crate::config::ControllerSettings::default();
        let mut router = ModeRouter::default();
        let held = w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_SHOULDER | B_RIGHT_SHOULDER,
            ..Default::default()
        };
        assert_eq!(
            router.enter(InputMode::Window, &held, &config),
            InputMode::Window
        );
        for _ in 0..250 {
            assert_eq!(
                router.enter(InputMode::Window, &held, &config),
                InputMode::Window,
                "keeping the window gesture must not route through desktop"
            );
            assert_eq!(router.filter(held, &config).wButtons, held.wButtons);
        }
        // The first frame with only one bumper still belongs to window
        // mode so Engine can run its explicit exit, retaining that bumper's
        // release-suppression mask.
        let one_bumper = w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_SHOULDER,
            ..Default::default()
        };
        assert_eq!(
            router.enter(InputMode::Window, &one_bumper, &config),
            InputMode::Window
        );
    }
}
