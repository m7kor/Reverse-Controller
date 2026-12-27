//! Engine state machine, window gesture and navigation regression suites.

use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::MouseSettings;

    /// A configuration for tests that drive the engine.
    ///
    /// The engine pauses itself whenever the foreground window looks
    /// fullscreen, and that heuristic also matches a maximised window — so
    /// an engine test silently stops processing input depending on which
    /// window happens to be focused when the suite runs. Turning the check
    /// off keeps the tests hermetic: they exercise the input pipeline, not
    /// the state of the desktop underneath it.
    fn test_config() -> Config {
        Config {
            disable_in_fullscreen: false,
            ..Config::default()
        }
    }

    #[test]
    fn window_layer_maps_face_buttons_and_dpad_to_window_actions() {
        assert_eq!(window_layer_action(B_A), Some(Action::WindowToggleTopmost));
        assert_eq!(
            window_layer_action(B_B),
            Some(Action::WindowCloseUnderCursor)
        );
        assert_eq!(window_layer_action(B_X), Some(Action::WindowToggleRoll));
        assert_eq!(
            window_layer_action(B_Y),
            Some(Action::WindowCycleTransparency)
        );
        assert_eq!(
            window_layer_action(B_START),
            Some(Action::WindowToggleMaximizeUnderCursor)
        );
        assert_eq!(
            window_layer_action(B_DPAD_LEFT),
            Some(Action::SnapWindowLeft)
        );
        assert_eq!(
            window_layer_action(B_DPAD_RIGHT),
            Some(Action::SnapWindowRight)
        );
        assert_eq!(window_layer_action(B_DPAD_UP), Some(Action::MaximizeWindow));
        assert_eq!(
            window_layer_action(B_DPAD_DOWN),
            Some(Action::MinimizeWindow)
        );
        // The bumpers are the layer producers, not actions.
        assert_eq!(window_layer_action(B_LEFT_SHOULDER), None);
        assert_eq!(window_layer_action(B_RIGHT_SHOULDER), None);
        assert_eq!(window_layer_action(0), None);
    }

    #[test]
    fn a_window_action_that_moves_the_window_ends_the_stick_gesture() {
        // These move, roll up or close the window: a live gesture still holds
        // the rectangle from before and would pull the window straight back.
        for action in [
            Action::SnapWindowLeft,
            Action::SnapWindowRight,
            Action::MaximizeWindow,
            Action::MinimizeWindow,
            Action::WindowCloseUnderCursor,
            Action::WindowToggleRoll,
            Action::WindowToggleMaximizeUnderCursor,
            Action::WindowMinimizeUnderCursor,
            Action::WindowSnapTopLeft,
            Action::WindowSnapTopRight,
            Action::WindowSnapBottomLeft,
            Action::WindowSnapBottomRight,
        ] {
            assert!(
                window_action_changes_geometry(&action),
                "{action:?} changes the window and must end the gesture"
            );
        }
        // These leave the rectangle alone, so the gesture carries on.
        for action in [
            Action::WindowToggleTopmost,
            Action::WindowCycleTransparency,
            Action::WindowLower,
        ] {
            assert!(
                !window_action_changes_geometry(&action),
                "{action:?} does not move the window"
            );
        }
    }

    #[test]
    fn a_window_that_is_already_there_is_not_asked_again() {
        let rect = (100, 100, 400, 300);
        assert!(Engine::window_is_already_there(rect, rect, rect));
        // The window has not reached the requested rectangle yet.
        assert!(!Engine::window_is_already_there(
            rect,
            (101, 100, 400, 300),
            rect
        ));
        // The window happens to be there, but the last request was another
        // rectangle: the request is made again rather than assumed.
        assert!(!Engine::window_is_already_there(
            rect,
            rect,
            (99, 100, 400, 300)
        ));
    }

    #[test]
    fn a_window_starts_from_a_standstill_and_reaches_full_speed() {
        let zone = 8689.0;
        let dt = 1.0 / 125.0;
        // Inside the dead zone nothing moves.
        assert_eq!(
            window_stick_delta((zone, 0.0), zone, 1200.0, dt),
            (0.0, 0.0)
        );
        // Just outside it the window creeps instead of setting off at a
        // quarter of its top speed.
        let creep = window_stick_delta((zone + 60.0, 0.0), zone, 1200.0, dt).0;
        assert!(creep > 0.0 && creep < 0.6, "creep was {creep}");
        // Full deflection gives the full speed.
        let full = window_stick_delta((32767.0, 0.0), zone, 1200.0, dt).0;
        assert!((full - 1200.0 * dt as f32).abs() < 0.01, "full was {full}");
        // Up on the stick is up on the screen, and a diagonal push is no
        // faster than a straight one.
        let (dx, dy) = window_stick_delta((16384.0, 16384.0), zone, 1200.0, dt);
        assert!(dx > 0.0 && dy < 0.0);
        let len = (dx * dx + dy * dy).sqrt();
        let mag = (16384.0f32 * 16384.0 * 2.0).sqrt();
        let push = ((mag - zone) / (32767.0 - zone)).powf(1.35);
        let expected = 1200.0 * push * dt as f32;
        assert!(
            (len - expected).abs() < 0.01,
            "diagonal was {len}, expected {expected}"
        );
    }

    #[test]
    fn slow_movement_keeps_its_fraction() {
        // At a third of a pixel a frame the drawn position stays put for two
        // frames, but the free position has to keep the fraction: rounding it
        // back would leave the window stuck.
        let mut free = 0.0f32;
        for _ in 0..10 {
            free += 0.3;
            let display = free.round() as i32;
            free = Engine::clamp_free_position((free, 0.0), (display, 0), (display, 0)).0;
        }
        assert!(
            (free - 3.0).abs() < 0.001,
            "free position drifted to {free}"
        );
        // A clamp that moves the window takes the free position with it, so
        // pulling away from the edge moves at once instead of after a run-up.
        let (x, y) = Engine::clamp_free_position((10.4, 10.6), (10, 11), (7, 11));
        assert!((x - 7.4).abs() < 0.001, "clamped free x was {x}");
        assert!((y - 10.6).abs() < 0.001, "clamped free y was {y}");
    }

    #[test]
    fn profile_names_cannot_escape_the_profiles_folder() {
        assert!(profile_stem_is_safe("Default"));
        assert!(profile_stem_is_safe("my profile"));
        assert!(profile_stem_is_safe("game.v2"));
        assert!(!profile_stem_is_safe(""));
        assert!(!profile_stem_is_safe("."));
        assert!(!profile_stem_is_safe(".."));
        assert!(!profile_stem_is_safe("../evil"));
        assert!(!profile_stem_is_safe("nested/profile"));
        assert!(!profile_stem_is_safe(r"nested\profile"));
        assert!(!profile_stem_is_safe(r"C:\Windows\evil"));
        assert!(!profile_stem_is_safe(r"\\server\share\evil"));
    }

    #[test]
    fn auto_repeat_resyncs_after_a_stall_instead_of_bursting() {
        let step = 1.0 + 0.033;
        // On cadence: one step past the last repeat.
        assert_eq!(next_repeat_time(1.0, 1.033, 0.033), step);
        // A slightly late frame keeps the steady cadence.
        assert_eq!(next_repeat_time(1.0, 1.040, 0.033), step);
        // A long stall (test paused, pad reconnected) resyncs to now.
        assert_eq!(next_repeat_time(1.0, 3.0, 0.033), 3.0);
    }

    fn ms() -> MouseSettings {
        MouseSettings::default()
    }

    #[test]
    fn disconnect_releases_digital_state_after_hardware_flag_clears() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(xinput, test_config());
        let entry = engine
            .digital
            .first_mut()
            .expect("default profile has buttons");
        entry.def.action = Action::DoNothing;
        entry.is_down = true;
        entry.was_pressed = true;
        engine.was_connected = false;

        engine.release_all_if_needed();

        assert!(engine
            .digital
            .iter()
            .all(|entry| !entry.is_down && !entry.was_pressed));
    }

    #[test]
    fn switching_controller_sources_releases_previous_owners_and_blocks_inherited_buttons() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(xinput, test_config());
        let a = engine
            .digital
            .iter_mut()
            .find(|entry| entry.def.input == Input::A && entry.def.modifier.is_none())
            .expect("default profile has an A button");
        a.def.action = Action::DoNothing;
        a.is_down = true;
        a.was_pressed = true;

        // Simulate an old Xbox button owner still held when the synthetic
        // adapter takes over with its own buttons, right stick and trigger
        // already actuated. No OS input is injected in this test.
        engine.active_device = Some(DeviceSource::XInput(0));
        engine.was_connected = true;
        let mut pad = w32::XINPUT_GAMEPAD {
            wButtons: B_A | B_BACK | B_START,
            bLeftTrigger: 220,
            sThumbRX: 30000,
            ..Default::default()
        };
        engine.set_injected_gamepad(Some(pad));
        engine.update(1.0, 0.008);
        assert_eq!(engine.active_device, Some(DeviceSource::Injected));
        assert!(
            engine.is_enabled(),
            "an inherited Back+Start must not toggle desktop control"
        );
        assert!(
            engine.digital.iter().all(|entry| !entry.is_down),
            "no old or new bound button may remain logically pressed during handoff"
        );

        // Physical neutral is required before a new press can reach the
        // action router. A fresh A press then works normally.
        pad = w32::XINPUT_GAMEPAD::default();
        engine.set_injected_gamepad(Some(pad));
        engine.update(1.008, 0.008);
        pad.wButtons = B_A;
        engine.set_injected_gamepad(Some(pad));
        engine.update(1.016, 0.008);
        assert!(
            engine
                .digital
                .iter()
                .any(|entry| entry.def.input == Input::A
                    && entry.def.modifier.is_none()
                    && entry.is_down),
            "new input must work after the previous held state returns to neutral"
        );
    }

    #[test]
    fn back_start_recovers_control_when_disabled_without_repeating() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut config = Config {
            enabled: false,
            ..test_config()
        };
        config.controller.haptic_feedback = false;
        let mut engine = Engine::new(xinput, config);
        let mut pad = w32::XINPUT_GAMEPAD {
            wButtons: B_BACK | B_START,
            ..Default::default()
        };
        engine.set_injected_gamepad(Some(pad));
        engine.update(0.0, 0.008);
        assert!(engine.is_enabled());
        engine.update(0.008, 0.008);
        assert!(
            engine.is_enabled(),
            "holding the chord must toggle only once"
        );

        pad.wButtons = 0;
        engine.set_injected_gamepad(Some(pad));
        engine.update(0.016, 0.008);
        pad.wButtons = B_BACK | B_START;
        engine.set_injected_gamepad(Some(pad));
        engine.update(0.024, 0.008);
        assert!(!engine.is_enabled());
    }

    #[test]
    fn fullscreen_gives_all_gamepad_shortcuts_to_the_game_until_neutral() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut config = test_config();
        config.disable_in_fullscreen = true;
        config.controller.haptic_feedback = false;
        let mut engine = Engine::new(xinput, config);
        let combo = w32::XINPUT_GAMEPAD {
            wButtons: B_BACK | B_START | B_GUIDE,
            ..Default::default()
        };

        // Simulated fullscreen has the same input route as a real game, with
        // no need to steal focus from the user's actual desktop during tests.
        engine.fullscreen_test_override = Some(true);
        engine.pending_command = Some(PendingCommand::ToggleEnabled);
        engine.set_injected_gamepad(Some(combo));
        engine.update(0.0, 0.008);
        assert!(engine.is_enabled(), "game shortcuts cannot disable the app");
        assert!(
            engine.pending_command.is_none(),
            "stale desktop command dropped"
        );
        assert_eq!(engine.mode_router.current(), InputMode::GamePassThrough);
        assert!(engine.quiesced);
        assert!(engine.guide_press_start.is_none());
        assert!(!engine.toggle_chord_down);

        engine.update(3.0, 0.008);
        assert!(engine.is_enabled(), "long Guide hold belongs to the game");
        assert!(engine.guide_press_start.is_none());

        // The same held buttons are not a fresh desktop shortcut when a game
        // minimises or loses fullscreen focus.
        engine.fullscreen_test_override = Some(false);
        engine.update(3.008, 0.008);
        assert!(engine.is_enabled());
        assert_eq!(engine.mode_router.current(), InputMode::Desktop);
        assert!(engine.guide_press_start.is_none());
        assert!(!engine.toggle_chord_down);

        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        engine.update(3.016, 0.008);
        assert!(!engine.fullscreen_shortcuts_await_neutral);

        // After real physical neutral, Back+Start is intentionally available
        // again for manually disabling/re-enabling desktop control.
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_BACK | B_START,
            ..Default::default()
        }));
        engine.update(3.024, 0.008);
        assert!(!engine.is_enabled());
    }

    #[test]
    fn fullscreen_pauses_and_releases_prior_desktop_owners() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut config = test_config();
        config.disable_in_fullscreen = true;
        config.controller.haptic_feedback = false;
        let mut engine = Engine::new(xinput, config);
        engine.fullscreen_test_override = Some(false);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        engine.update(0.0, 0.008);

        let entry = engine.digital.first_mut().expect("default button binding");
        entry.def.action = Action::DoNothing;
        entry.is_down = true;
        entry.was_pressed = true;
        engine.fullscreen_test_override = Some(true);
        engine.update(0.008, 0.008);
        assert!(engine.quiesced);
        assert!(engine.digital.iter().all(|e| !e.is_down && !e.was_pressed));

        // The user's manual `enabled` setting is not overwritten: the app
        // automatically resumes the desktop route when fullscreen ends.
        assert!(engine.config.enabled);
        engine.fullscreen_test_override = Some(false);
        engine.update(0.016, 0.008);
        assert_eq!(engine.mode_router.current(), InputMode::Desktop);
        assert!(!engine.quiesced);
        assert!(engine.config.enabled);
    }

    #[test]
    fn repeated_window_fullscreen_return_cycles_do_not_reactivate_held_bumpers() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut config = test_config();
        config.altsnap.enabled = true;
        config.disable_in_fullscreen = true;
        config.controller.haptic_feedback = false;
        let mut engine = Engine::new(xinput, config);
        let held = w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_SHOULDER | B_RIGHT_SHOULDER,
            ..Default::default()
        };
        let neutral = w32::XINPUT_GAMEPAD::default();
        engine.fullscreen_test_override = Some(false);
        let mut now = 0.0;

        // Stress the actual Engine + ModeRouter over repeated native-game
        // focus transitions, without touching the real desktop or windows.
        for cycle in 0..48 {
            engine.set_injected_gamepad(Some(neutral));
            engine.update(now, 0.008);
            now += 0.008;
            assert!(!engine.window_layer, "cycle {cycle}: neutral desktop");

            engine.set_injected_gamepad(Some(held));
            engine.update(now, 0.008);
            now += 0.008;
            assert!(
                engine.window_layer,
                "cycle {cycle}: bumpers enter window mode"
            );
            assert_eq!(engine.mode_router.current(), InputMode::Window);

            engine.fullscreen_test_override = Some(true);
            engine.update(now, 0.008);
            now += 0.008;
            assert_eq!(engine.mode_router.current(), InputMode::GamePassThrough);
            assert!(engine.quiesced);
            assert!(!engine.window_layer);
            assert!(engine.stick_drag_state.is_none());
            assert!(engine.stick_resize_state.is_none());
            assert!(!crate::altsnap::desktop_active_for_test());

            // A game closes while both bumpers are physically held. They
            // must not instantly become a fresh desktop/window shortcut.
            engine.fullscreen_test_override = Some(false);
            engine.update(now, 0.008);
            now += 0.008;
            assert!(engine.is_enabled());
            assert!(!engine.window_layer, "cycle {cycle}: hold quarantined");
            assert!(crate::altsnap::desktop_active_for_test());

            engine.set_injected_gamepad(Some(neutral));
            engine.update(now, 0.008);
            now += 0.008;
            assert!(!engine.window_layer);
            assert!(engine.digital.iter().all(|entry| !entry.is_down));
        }
        assert!(engine.is_enabled());
    }

    #[test]
    fn native_altsnap_hook_respects_fullscreen_and_manual_engine_disable() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut config = test_config();
        config.disable_in_fullscreen = true;
        config.altsnap.enabled = true;
        config.altsnap.allow_physical_input = true;
        config.controller.haptic_feedback = false;
        let mut engine = Engine::new(xinput, config);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));

        engine.fullscreen_test_override = Some(false);
        engine.update(0.0, 0.008);
        assert!(crate::altsnap::desktop_active_for_test());

        // The same frame that changes to game-pass-through also disables
        // the opt-in physical mouse hook's permission to modify windows.
        engine.fullscreen_test_override = Some(true);
        engine.update(0.008, 0.008);
        assert!(!crate::altsnap::desktop_active_for_test());

        engine.fullscreen_test_override = Some(false);
        engine.update(0.016, 0.008);
        assert!(crate::altsnap::desktop_active_for_test());

        engine.set_enabled(false);
        engine.update(0.024, 0.008);
        assert!(!crate::altsnap::desktop_active_for_test());

        // Restore the shared test-only gate before this test exits.
        engine.set_enabled(true);
        engine.update(0.032, 0.008);
        assert!(crate::altsnap::desktop_active_for_test());
    }

    #[test]
    fn toggled_chord_keeps_both_members_suppressed_until_fully_released() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut config = test_config();
        config.enabled = false;
        config.controller.haptic_feedback = false;
        let mut engine = Engine::new(xinput, config);
        for entry in &mut engine.digital {
            if matches!(entry.def.input, Input::Start | Input::Back) {
                entry.def.action = Action::DoNothing;
            }
        }
        let mut pad = w32::XINPUT_GAMEPAD {
            wButtons: B_BACK | B_START,
            ..Default::default()
        };
        engine.set_injected_gamepad(Some(pad));
        engine.update(0.0, 0.008);
        assert!(engine.is_enabled());

        // Let go of Back first. Start must remain consumed, even if Back is
        // pressed again while Start has never been released.
        pad.wButtons = B_START;
        engine.set_injected_gamepad(Some(pad));
        engine.update(0.008, 0.008);
        assert!(engine.digital.iter().all(|e| !e.is_down));
        pad.wButtons = B_BACK | B_START;
        engine.set_injected_gamepad(Some(pad));
        engine.update(0.016, 0.008);
        assert!(
            engine.is_enabled(),
            "repressing only Back must not retoggle"
        );

        // The second release order must also retain suppression.
        pad.wButtons = B_BACK;
        engine.set_injected_gamepad(Some(pad));
        engine.update(0.024, 0.008);
        assert!(engine.digital.iter().all(|e| !e.is_down));
        pad.wButtons = 0;
        engine.set_injected_gamepad(Some(pad));
        engine.update(0.032, 0.008);
        pad.wButtons = B_BACK | B_START;
        engine.set_injected_gamepad(Some(pad));
        engine.update(0.040, 0.008);
        assert!(
            !engine.is_enabled(),
            "the full released chord can toggle again"
        );
    }

    #[test]
    fn resumed_same_slot_waits_for_neutral_before_accepting_held_controls() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(xinput, test_config());
        for entry in &mut engine.digital {
            if entry.def.input == Input::A && entry.def.modifier.is_none() {
                entry.def.action = Action::DoNothing;
            }
        }
        let neutral = w32::XINPUT_GAMEPAD::default();
        let held = w32::XINPUT_GAMEPAD {
            wButtons: B_A | B_GUIDE,
            bLeftTrigger: 220,
            sThumbLX: 26000,
            ..Default::default()
        };
        engine.set_injected_gamepad(Some(neutral));
        engine.update(0.0, 0.008);
        engine.set_injected_gamepad(Some(held));
        engine.update(0.008, 0.008);
        assert!(engine
            .digital
            .iter()
            .any(|e| e.def.input == Input::A && e.is_down));

        // A long XInput polling gap and a confirmed reconnect both invalidate
        // session ownership, even when the next snapshot names the same slot.
        engine.quiesce();
        engine.rearm_device_on_resume = true;
        engine.update(1.0, 0.008);
        assert!(!engine.rearm_device_on_resume);
        assert!(engine.digital.iter().all(|e| !e.is_down));
        assert_eq!(engine.guide_press_start, None);
        assert!(!engine.guide_hold_powered_off);
        engine.update(1.008, 0.008);
        assert!(engine.digital.iter().all(|e| !e.is_down));

        engine.set_injected_gamepad(Some(neutral));
        engine.update(1.016, 0.008);
        engine.set_injected_gamepad(Some(held));
        engine.update(1.024, 0.008);
        assert!(engine
            .digital
            .iter()
            .any(|e| e.def.input == Input::A && e.is_down));

        engine.rearm_device_on_resume = true;
        engine.active_device = None;
        engine.update(2.0, 0.008);
        assert!(engine.digital.iter().all(|e| !e.is_down));
    }

    #[test]
    fn enabling_desktop_with_chord_does_not_fire_another_held_button() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut config = test_config();
        config.enabled = false;
        config.controller.haptic_feedback = false;
        let mut engine = Engine::new(xinput, config);
        for entry in &mut engine.digital {
            if entry.def.input == Input::A && entry.def.modifier.is_none() {
                entry.def.action = Action::DoNothing;
            }
        }
        assert_eq!(engine.mode_router.current(), InputMode::Disabled);
        let held = w32::XINPUT_GAMEPAD {
            wButtons: B_BACK | B_START | B_A,
            ..Default::default()
        };
        engine.set_injected_gamepad(Some(held));
        engine.update(0.0, 0.008);
        assert!(engine.is_enabled(), "recovery chord must still work");
        assert_eq!(engine.mode_router.current(), InputMode::Desktop);
        assert!(engine
            .digital
            .iter()
            .all(|entry| !(entry.def.input == Input::A && entry.is_down)));
        engine.update(0.008, 0.008);
        assert!(engine
            .digital
            .iter()
            .all(|entry| !(entry.def.input == Input::A && entry.is_down)));

        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        engine.update(0.016, 0.008);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_A,
            ..Default::default()
        }));
        engine.update(0.024, 0.008);
        assert!(engine
            .digital
            .iter()
            .any(|entry| entry.def.input == Input::A
                && entry.def.modifier.is_none()
                && entry.is_down));
    }

    #[test]
    fn smart_pointer_slows_fine_aim_but_not_a_full_sweep() {
        assert_eq!(target_slowdown(0.3, false), 0.0, "no target, no slowdown");
        assert_eq!(
            target_slowdown(0.3, true),
            1.0,
            "gentle aim over a link is slowed fully"
        );
        assert_eq!(
            target_slowdown(1.0, true),
            0.0,
            "a full push sweeps past at full speed"
        );
        let mid = target_slowdown(0.8, true);
        assert!(mid > 0.0 && mid < 1.0);
        let mut last = 2.0;
        for i in 0..=20 {
            let v = target_slowdown(i as f32 / 20.0, true);
            assert!(v <= last + 1e-6, "slowdown never grows with deflection");
            last = v;
        }
    }

    #[test]
    fn smart_pointer_eases_in_instead_of_jumping() {
        let after_one_frame = ease_toward(0.0, 1.0, 0.008);
        assert!(
            after_one_frame > 0.0 && after_one_frame < 0.25,
            "{after_one_frame}"
        );
        let mut v = 0.0;
        for _ in 0..40 {
            v = ease_toward(v, 1.0, 0.008);
        }
        assert!(v > 0.95, "settles within a third of a second");
        assert_eq!(
            ease_toward(0.5, 1.0, 1.0),
            1.0,
            "a long frame never overshoots"
        );
    }

    #[test]
    fn window_layer_takes_over_and_keeps_held_buttons_quiet_on_exit() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(xinput, test_config());
        let bumpers = B_LEFT_SHOULDER | B_RIGHT_SHOULDER;

        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: bumpers,
            ..Default::default()
        }));
        engine.update(0.0, 0.008);
        assert!(engine.window_layer, "both bumpers enter the window layer");

        // Release RB: the layer closes and the bumper still held stays quiet.
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_SHOULDER,
            ..Default::default()
        }));
        engine.update(0.008, 0.008);
        assert!(!engine.window_layer, "releasing a bumper leaves the layer");
        assert_ne!(engine.window_suppress_buttons & B_LEFT_SHOULDER, 0);

        // Release the second bumper: suppression clears.
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        engine.update(0.016, 0.008);
        assert_eq!(engine.window_suppress_buttons, 0);
    }

    #[test]
    fn window_layer_waits_for_the_sticks_to_centre_before_moving_a_window() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(xinput, test_config());
        let bumpers = B_LEFT_SHOULDER | B_RIGHT_SHOULDER;

        // Both bumpers down with the right stick already pushed.
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: bumpers,
            sThumbRX: 20000,
            ..Default::default()
        }));
        engine.update(0.0, 0.008);
        assert!(engine.window_layer);
        assert!(
            !engine.window_drag_armed,
            "a deflected stick must not arm the layer"
        );
        assert!(
            engine.stick_drag_state.is_none(),
            "no window is grabbed on entry"
        );

        // Centring the stick arms it.
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: bumpers,
            ..Default::default()
        }));
        engine.update(0.008, 0.008);
        assert!(engine.window_drag_armed, "centring arms the layer");
    }

    #[test]
    fn steering_the_pointer_with_the_left_stick_does_not_stop_a_window_move() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(xinput, test_config());
        let bumpers = B_LEFT_SHOULDER | B_RIGHT_SHOULDER;

        // Entering the layer while the mouse stick is held over: the right
        // stick still has to be able to move a window, and the held left
        // stick must not be able to resize one.
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: bumpers,
            sThumbLX: 20000,
            ..Default::default()
        }));
        engine.update(0.0, 0.008);
        assert!(engine.window_layer);
        assert!(
            engine.window_drag_armed,
            "the resting right stick may move a window"
        );
        assert!(
            !engine.window_resize_armed,
            "the held left stick must not resize one"
        );

        // Centring the left stick arms the resize too.
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: bumpers,
            ..Default::default()
        }));
        engine.update(0.008, 0.008);
        assert!(engine.window_resize_armed);
    }

    #[test]
    fn a_window_that_was_just_let_go_is_picked_up_again_before_the_one_under_the_pointer() {
        let now = std::time::Instant::now();
        assert_eq!(recently_used(Some((42, now)), now), Some(42));
        assert_eq!(
            recently_used(
                Some((42, now - std::time::Duration::from_millis(1400))),
                now
            ),
            Some(42)
        );
        assert_eq!(
            recently_used(
                Some((42, now - std::time::Duration::from_millis(1600))),
                now
            ),
            None
        );
        assert_eq!(recently_used(None, now), None);
    }

    #[test]
    fn the_magnet_grips_edges_corners_and_keeps_up_with_the_stick() {
        let work = (0.0, 0.0, 1920.0, 1080.0);
        let free = (false, false);
        let mid = (100.0, 100.0, 800.0, 600.0);
        // Nothing near an edge: the frame is left alone.
        assert_eq!(
            Engine::magnet_frame(mid, work, (-7.0, 7.0), 15.0, free),
            (100.0, 100.0)
        );
        // Coming up to the left edge.
        let near = (9.0, 100.0, 800.0, 600.0);
        assert_eq!(
            Engine::magnet_frame(near, work, (-7.0, 0.0), 15.0, free).0,
            0.0
        );
        // Standing still just inside the band: still lined up.
        assert_eq!(
            Engine::magnet_frame(near, work, (0.0, 0.0), 15.0, free).0,
            0.0
        );
        // A window that was not lined up is not caught while pulling away.
        assert_eq!(
            Engine::magnet_frame(near, work, (7.0, 0.0), 15.0, free).0,
            9.0
        );
        // One frame can be wider than a fixed band. 30 px inside at 20 px a
        // frame is still caught, because the band grows with the movement.
        let fast = (30.0, 100.0, 800.0, 600.0);
        assert_eq!(
            Engine::magnet_frame(fast, work, (-20.0, 0.0), 15.0, free).0,
            0.0
        );
        // Far enough that even a fast frame is not a snap.
        let far = (80.0, 100.0, 800.0, 600.0);
        assert_eq!(
            Engine::magnet_frame(far, work, (-20.0, 0.0), 15.0, free).0,
            80.0
        );
        // Near the corner: the top is gripped, so the left catches from the
        // wider corner band instead of sliding past.
        let corner = (35.0, 3.0, 800.0, 600.0);
        assert_eq!(
            Engine::magnet_frame(corner, work, (-7.0, -7.0), 15.0, free),
            (0.0, 0.0)
        );
        // The same 35 px without the other axis near an edge is not a corner.
        let edge = (35.0, 300.0, 800.0, 600.0);
        assert_eq!(
            Engine::magnet_frame(edge, work, (-7.0, 0.0), 15.0, free),
            (35.0, 300.0)
        );
    }

    #[test]
    fn a_lined_up_window_has_to_be_pulled_out_of_the_grip() {
        let work = (0.0, 0.0, 1920.0, 1080.0);
        // Lined up on the left edge, with the free position 9 px inside.
        let near = (9.0, 100.0, 800.0, 600.0);
        // A 7 px pull used to let go on the first frame; once the edge is
        // held it stays lined up.
        assert_eq!(
            Engine::magnet_frame(near, work, (7.0, 0.0), 15.0, (true, false)).0,
            0.0
        );
        // A gentle pull keeps holding for a few frames...
        let nudged = (20.0, 100.0, 800.0, 600.0);
        assert_eq!(
            Engine::magnet_frame(nudged, work, (3.0, 0.0), 15.0, (true, false)).0,
            0.0
        );
        // ...and further out than the band plus the plug it lets go.
        let pulled = (30.0, 100.0, 800.0, 600.0);
        assert_eq!(
            Engine::magnet_frame(pulled, work, (7.0, 0.0), 15.0, (true, false)).0,
            30.0
        );
        // Pushing on still carries the window past the edge at once.
        let over = (-3.0, 100.0, 800.0, 600.0);
        assert_eq!(
            Engine::magnet_frame(over, work, (-7.0, 0.0), 15.0, (true, false)).0,
            -3.0
        );
        // The right edge resists a pull in the same way.
        let right = (1105.0, 100.0, 800.0, 600.0);
        assert_eq!(
            Engine::magnet_frame(right, work, (-7.0, 0.0), 15.0, (true, false)).0,
            1120.0
        );
    }

    #[test]
    fn the_resize_grabs_the_corner_the_stick_pushes_toward() {
        // A cardinal push grabs one side, and the side matches the push.
        assert_eq!(
            ResizeEdges::from_stick(20_000.0, 0.0),
            Some(ResizeEdges {
                right: true,
                ..Default::default()
            })
        );
        assert_eq!(
            ResizeEdges::from_stick(-20_000.0, 0.0),
            Some(ResizeEdges {
                left: true,
                ..Default::default()
            })
        );
        // Raw XInput Y grows upwards, so pushing up grabs the top.
        assert_eq!(
            ResizeEdges::from_stick(0.0, 20_000.0),
            Some(ResizeEdges {
                top: true,
                ..Default::default()
            })
        );
        assert_eq!(
            ResizeEdges::from_stick(0.0, -20_000.0),
            Some(ResizeEdges {
                bottom: true,
                ..Default::default()
            })
        );
        // A little noise does not turn a side into a corner.
        assert_eq!(
            ResizeEdges::from_stick(20_000.0, 5_000.0),
            Some(ResizeEdges {
                right: true,
                ..Default::default()
            })
        );
        // Roughly diagonal: the corner between the two pushes.
        assert_eq!(
            ResizeEdges::from_stick(20_000.0, 20_000.0),
            Some(ResizeEdges {
                top: true,
                right: true,
                ..Default::default()
            })
        );
        assert_eq!(
            ResizeEdges::from_stick(-20_000.0, -20_000.0),
            Some(ResizeEdges {
                bottom: true,
                left: true,
                ..Default::default()
            })
        );
        // Nothing pushed: nothing to grab.
        assert_eq!(ResizeEdges::from_stick(0.0, 0.0), None);
        // The overlay is told about exactly the grabbed sides.
        let edges = ResizeEdges::from_stick(15_000.0, -15_000.0).unwrap();
        assert_eq!(edges.overlay(), (false, false, true, true));
    }

    #[test]
    fn releasing_input_lets_go_of_the_keyboard_pointer_click() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(xinput, test_config());
        engine.nav_mouse_down = true;
        engine.drag_locked = true;
        engine.release_all_if_needed();
        assert!(
            !engine.nav_mouse_down,
            "a disconnect while holding A must not leave the left button down"
        );
        assert!(!engine.drag_locked);
    }

    #[test]
    fn releasing_the_scroll_stick_drops_the_leftover_tick() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(xinput, test_config());
        engine.move_state.scroll_accum_y = 0.9;
        engine.mouse_scroll((0.0, 0.0), 0.008, false);
        assert_eq!(engine.move_state.scroll_accum_y, 0.0);
    }

    #[test]
    fn status_snapshot_uses_cached_connection_and_battery() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(xinput, test_config());
        engine.was_connected = true;
        engine.battery_cache = Some((0x02, 0x01));
        let status = engine.runtime_status();
        assert!(status.connected);
        assert_eq!(status.battery_level, Some(1));
        engine.battery_cache = Some((0xFF, 0x00)); // unknown type: no level, not "empty"
        assert_eq!(engine.runtime_status().battery_level, None);
    }

    #[test]
    fn the_keyboard_pointer_click_is_released_so_the_watcher_keeps_working() {
        // A click that is "in progress" stops the text watcher from looking
        // at any later click, and the on-screen keyboard then never appears
        // on its own again. The flag has to be cleared when the button goes
        // up.
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(xinput, test_config());
        engine.nav_mouse_down = true;
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_A,
            ..Default::default()
        }));
        engine.set_vk_nav(Arc::new(Mutex::new(crate::vknav::VkNav::default())));
        engine.set_vk_handle(Arc::new(AtomicBool::new(true)));
        engine.nav_active = true;
        // A press, then the button up: the click must be over.
        engine.update(0.0, 0.008);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: 0,
            ..Default::default()
        }));
        engine.update(0.008, 0.008);
        assert!(
            !engine.nav_mouse_down,
            "the pointer click must not stay in progress after the button is up"
        );
    }

    #[cfg(feature = "gui")]
    #[test]
    fn closing_keyboard_while_a_button_is_held_never_clicks_desktop() {
        let (mut engine, _nav) = keyboard_engine(false);
        let binding = engine
            .digital
            .iter_mut()
            .find(|entry| entry.def.input == Input::B && entry.def.modifier.is_none())
            .expect("default profile contains B");
        // Use an inert binding so this integration test cannot send an OS
        // click, key or shortcut even if an edge leaks through.
        binding.def.action = Action::DoNothing;
        let held = w32::XINPUT_GAMEPAD {
            wButtons: B_B,
            ..Default::default()
        };
        engine.set_injected_gamepad(Some(held));
        engine.update(0.0, 0.008);
        assert!(engine.nav_active);
        assert_eq!(engine.mode_router.current(), InputMode::Keyboard);

        engine
            .vk_visible
            .as_ref()
            .unwrap()
            .store(false, Ordering::SeqCst);
        engine.update(0.008, 0.008);
        assert!(!engine.nav_active);
        assert_eq!(engine.mode_router.current(), InputMode::KeyboardExit);
        engine.update(0.016, 0.008);
        assert_eq!(engine.mode_router.current(), InputMode::Desktop);
        assert!(
            engine
                .digital
                .iter()
                .all(|entry| !entry.is_down && !entry.was_pressed),
            "closing a keyboard while B is held must never trigger a desktop binding"
        );

        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        engine.update(0.024, 0.008);
        engine.set_injected_gamepad(Some(held));
        engine.update(0.032, 0.008);
        assert!(
            engine
                .digital
                .iter()
                .any(|entry| entry.def.input == Input::B
                    && entry.def.modifier.is_none()
                    && entry.is_down),
            "a deliberate new B press must work after the close gesture is released"
        );
    }

    /// A click that was never released must not count for ever.
    #[test]
    fn a_click_that_was_never_released_stops_counting_after_a_while() {
        let now = 1_000_000u64;
        assert!(!crate::platform::click_is_stale(now, now));
        assert!(!crate::platform::click_is_stale(now, now + 1_999));
        assert!(crate::platform::click_is_stale(now, now + 2_001));
    }

    #[cfg(feature = "gui")]
    #[test]
    fn the_l3_and_r3_chord_is_not_lost_to_the_frame_timing() {
        // L3 and R3 are almost never pressed inside the same 8 ms frame, so
        // the chord has to be recognised across two of them: L3 on its own
        // waits one frame to see whether R3 joins it.
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let nav = Arc::new(Mutex::new(crate::vknav::VkNav::default()));
        let mut engine = Engine::new(xinput, test_config());
        engine.set_vk_nav(nav.clone());
        // The navigation feed only runs while the keyboard is on screen.
        engine.set_vk_handle(Arc::new(AtomicBool::new(true)));
        engine.nav_active = true;

        // L3 alone, then R3 joins it a frame later.
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_THUMB,
            ..Default::default()
        }));
        engine.update(0.0, 0.008);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_THUMB | B_RIGHT_THUMB,
            ..Default::default()
        }));
        engine.update(0.008, 0.008);

        let drained = nav.lock().unwrap().drain();
        assert_eq!(
            drained.toggle_split, 1,
            "L3 and R3 together switch the split mode"
        );
        assert_eq!(
            drained.hide, 0,
            "the chord must not also close the keyboard"
        );
    }

    #[cfg(feature = "gui")]
    #[test]
    fn l3_on_its_own_still_closes_the_keyboard() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let nav = Arc::new(Mutex::new(crate::vknav::VkNav::default()));
        let mut engine = Engine::new(xinput, test_config());
        engine.set_vk_nav(nav.clone());
        engine.set_vk_handle(Arc::new(AtomicBool::new(true)));
        engine.nav_active = true;

        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_THUMB,
            ..Default::default()
        }));
        engine.update(0.0, 0.008);
        // The next frame, with R3 nowhere near it.
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: 0,
            ..Default::default()
        }));
        engine.update(0.008, 0.008);

        let drained = nav.lock().unwrap().drain();
        assert_eq!(drained.hide, 1, "L3 on its own closes the keyboard");
        assert_eq!(drained.toggle_split, 0);
    }

    #[test]
    fn profile_cycling_wraps_in_both_directions() {
        let stems: Vec<String> = ["Default", "Browser", "Games"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(step_profile(&stems, "Default", true), "Browser");
        assert_eq!(
            step_profile(&stems, "games", true),
            "Default",
            "matching ignores case"
        );
        assert_eq!(step_profile(&stems, "Default", false), "Games");
        assert_eq!(step_profile(&stems, "Deleted", true), "Default");
        assert_eq!(step_profile(&[], "x", true), crate::profiles::DEFAULT_NAME);
    }

    #[test]
    fn triggers_release_below_the_press_threshold() {
        // Pressing needs the full threshold; holding survives a small dip.
        assert!(!input_active(Input::LeftTrigger, 0, 25, 0, 30, false));
        assert!(input_active(Input::LeftTrigger, 0, 30, 0, 30, false));
        assert!(input_active(Input::LeftTrigger, 0, 25, 0, 30, true));
        assert!(!input_active(Input::LeftTrigger, 0, 21, 0, 30, true));
        // Buttons are digital and unaffected.
        assert!(input_active(Input::A, B_A, 0, 0, 30, true));
        assert!(!input_active(Input::A, 0, 0, 0, 30, true));
    }

    #[cfg(feature = "gui")] // the keyboard overlay only exists with the GUI
    fn keyboard_engine(split: bool) -> (Engine, Arc<Mutex<VkNav>>) {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut config = test_config();
        config.controller.haptic_feedback = false;
        let mut engine = Engine::new(xinput, config);
        let nav = Arc::new(Mutex::new(VkNav {
            split_mode: split,
            ..Default::default()
        }));
        engine.set_vk_nav(nav.clone());
        engine.set_vk_handle(Arc::new(AtomicBool::new(true)));
        (engine, nav)
    }

    #[cfg(feature = "gui")] // the keyboard overlay only exists with the GUI
    #[test]
    fn split_keyboard_types_with_the_triggers_instead_of_shift_and_symbols() {
        let (mut engine, nav) = keyboard_engine(true);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        engine.update(0.0, 0.008);
        let pull = w32::XINPUT_GAMEPAD {
            bLeftTrigger: 200,
            bRightTrigger: 200,
            ..Default::default()
        };
        engine.set_injected_gamepad(Some(pull));
        engine.update(0.008, 0.008);
        let fed = nav.lock().unwrap().drain();
        assert_eq!((fed.select_left, fed.select_right), (1, 1));
        assert_eq!((fed.layer, fed.shift), (0, 0));
        assert!(fed.grid_nav_active, "split cursors are always shown");
    }

    #[cfg(feature = "gui")] // the keyboard overlay only exists with the GUI
    #[test]
    fn split_keyboard_moves_the_left_cursor_with_the_left_stick() {
        let (mut engine, nav) = keyboard_engine(true);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        engine.update(0.0, 0.008);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            sThumbLX: 30000,
            ..Default::default()
        }));
        engine.update(0.008, 0.008);
        assert_eq!(nav.lock().unwrap().drain().dx, 1);
    }

    #[cfg(feature = "gui")] // the keyboard overlay only exists with the GUI
    #[test]
    fn normal_keyboard_keeps_triggers_as_symbols_and_shift() {
        let (mut engine, nav) = keyboard_engine(false);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        engine.update(0.0, 0.008);
        let pull = w32::XINPUT_GAMEPAD {
            bLeftTrigger: 200,
            bRightTrigger: 200,
            ..Default::default()
        };
        engine.set_injected_gamepad(Some(pull));
        engine.update(0.008, 0.008);
        let fed = nav.lock().unwrap().drain();
        assert_eq!((fed.layer, fed.shift), (1, 1));
        assert_eq!((fed.select_left, fed.select_right), (0, 0));
    }

    #[cfg(feature = "gui")]
    #[test]
    fn normal_keyboard_right_stick_does_not_generate_grid_steps() {
        let (mut engine, nav) = keyboard_engine(false);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        engine.update(0.0, 0.008);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            sThumbRX: 30000,
            sThumbRY: 30000,
            ..Default::default()
        }));
        engine.update(0.008, 0.008);
        let fed = nav.lock().unwrap().drain();
        assert_eq!(
            (fed.rx, fed.ry),
            (0, 0),
            "Right stick must not generate discrete grid steps in normal mode"
        );
    }

    #[cfg(feature = "gui")]
    #[test]
    fn split_keyboard_right_stick_generates_grid_steps() {
        let (mut engine, nav) = keyboard_engine(true);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        engine.update(0.0, 0.008);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            sThumbRX: 30000,
            ..Default::default()
        }));
        engine.update(0.008, 0.008);
        assert_eq!(
            nav.lock().unwrap().drain().rx,
            1,
            "Right stick moves right cursor in split mode"
        );
    }

    #[test]
    fn disabled_engine_releases_once_and_then_stays_quiet() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut config = Config {
            enabled: false,
            ..test_config()
        };
        config.controller.haptic_feedback = false;
        let mut engine = Engine::new(xinput, config);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        engine.quiesced = false;
        engine.update(0.0, 0.008);
        assert!(engine.quiesced, "first disabled frame releases held input");
        engine.digital[0].is_down = true; // would be cleared by a repeated release
        engine.update(0.008, 0.008);
        assert!(
            engine.digital[0].is_down,
            "later frames do not repeat the release"
        );
    }

    #[test]
    fn auto_profile_returns_to_the_users_choice() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(
            xinput,
            Config {
                active_profile: "Mine".into(),
                ..test_config()
            },
        );
        engine.set_auto_profile("Game", Vec::new());
        assert_eq!(engine.config().active_profile, "Game");
        assert!(
            engine.changed_base_profile().is_none(),
            "an auto switch is never saved"
        );
        engine.clear_auto_profile();
        assert_eq!(engine.config().active_profile, "Mine");
        assert_eq!(engine.config().bindings.len(), default_profile().len());
        engine.set_profile("Other", Vec::new());
        assert_eq!(
            engine.changed_base_profile().map(|(s, _)| s),
            Some("Other".into())
        );
    }

    #[test]
    fn dead_zone_blocks_everything_below_it() {
        let m = ms();
        let dz = 7849.0;
        // Straight down the dead zone, and just inside it.
        assert_eq!(shape_stick(dz - 1.0, 0.0, &m, dz), (0.0, 0.0));
        assert_eq!(shape_stick(dz * 0.5, dz * 0.5, &m, dz), (0.0, 0.0));
        // Exactly at the edge it starts to move.
        let (x, _) = shape_stick(dz + 500.0, 0.0, &m, dz);
        assert!(x > 0.0, "movement must begin past the dead zone, got {x}");
    }

    #[test]
    fn shaped_output_is_in_raw_xinput_units() {
        // Regression guard: this used to return a 0..1 ratio, which made the
        // acceleration threshold meaningless and starved the pointer of speed.
        let m = ms();
        let (x, y) = shape_stick(32767.0, 0.0, &m, 7849.0);
        assert!(x > 30000.0, "full right must stay in raw units, got {x}");
        assert!(y.abs() < 1.0);
    }

    #[test]
    fn diagonal_gate_snaps_near_centre_to_eight_ways() {
        let mut m = ms();
        m.diagonal_range = 12.0;
        // A tiny off-axis nudge must come out as a pure axis, not a diagonal.
        let (x, y) = shape_stick(3000.0, 400.0, &m, 100.0);
        assert!(
            y.abs() < 0.01 || x.abs() < 0.01,
            "expected a cardinal direction, got ({x}, {y})"
        );
        // Well past the gate the true angle is preserved again.
        let (x2, y2) = shape_stick(20000.0, 20000.0, &m, 100.0);
        assert!(
            (x2 - y2).abs() < 1.0,
            "diagonal must stay diagonal: {x2},{y2}"
        );
    }

    #[test]
    fn diagonal_default_is_pure_free_analog() {
        let m = ms();
        let (_x, y) = shape_stick(3000.0, 400.0, &m, 100.0);
        assert!(y > 350.0, "true analog angle must be preserved: {y}");
    }

    #[test]
    fn max_zone_saturates_instead_of_climbing_to_the_rail() {
        let mut m = ms();
        m.max_zone = 20000.0;
        // Beyond max_zone the magnitude must stop growing.
        let (x1, _) = shape_stick(20000.0, 0.0, &m, 1000.0);
        let (x2, _) = shape_stick(32767.0, 0.0, &m, 1000.0);
        assert!((x1 - x2).abs() < 1.0, "saturated: {x1} vs {x2}");
    }

    #[test]
    fn pointer_follows_the_stick_in_all_eight_directions() {
        // The regression that started all of this: `atan2` was called as
        // atan2(x, y), rotating every snapped direction by 90 degrees, so
        // "push right" moved the pointer up.
        let m = ms();
        let mut accel = 0.0;
        let dt = 1.0 / 125.0;
        // Past the default gate, so the 8-way snap is not applied and the true
        // angle must be preserved.
        let push = 32000.0f32;
        let d = std::f32::consts::FRAC_1_SQRT_2;
        let cases: [(f32, f32, &str); 8] = [
            (1.0, 0.0, "right"),
            (-1.0, 0.0, "left"),
            (0.0, 1.0, "up"),
            (0.0, -1.0, "down"),
            (d, d, "up-right"),
            (-d, d, "up-left"),
            (d, -d, "down-right"),
            (-d, -d, "down-left"),
        ];
        for (dx, dy, name) in cases {
            let mut cruise = 0.0;
            let (px, py) = pointer_delta(
                (dx * push, dy * push),
                &m,
                &mut accel,
                &mut cruise,
                dt,
                0.0,
                0.0,
            );
            // Compare the direction only: AltSnap and the cruise curve scale
            // the magnitude, never the direction.
            let got = (px.signum(), py.signum());
            let want = (dx.signum(), dy.signum());
            assert_eq!(got, want, "{name}: wrong direction");
        }
    }

    #[test]
    fn screen_y_inversion_makes_up_go_up() {
        // `inverted == false` is the default, and it must send a stick-up push
        // to a *negative* screen delta because screen Y grows downward.
        let m = ms();
        let mut accel = 0.0;
        let mut cruise = 0.0;
        let (_px, py) = pointer_delta(
            (0.0, 30000.0),
            &m,
            &mut accel,
            &mut cruise,
            1.0 / 125.0,
            0.0,
            0.0,
        );
        assert!(py > 0.0, "stick up must produce positive stick-space Y");
        let iy = (-py).trunc() as i32;
        assert!(
            iy <= 0,
            "stick up must move the cursor up (negative screen Y), got {iy}"
        );
        // And `inverted == true` does the opposite.
        let iy2 = (py * 1.0f32).trunc() as i32;
        assert!(
            iy2 >= 0,
            "inverted=true should move the cursor down, got {iy2}"
        );
    }

    #[test]
    fn leftover_carries_sub_pixel_motion_instead_of_losing_it() {
        // At a low speed each frame is a fraction of a pixel; without the carry
        // the pointer would round to zero and never move.
        let mut m = ms();
        m.speed = 30.0; // 30 px/s at 125 Hz = 0.24 px/frame
        m.acceleration = 0.0;
        let dt = 1.0 / 125.0;
        let mut accel = 0.0;
        let mut cruise = 0.0;
        let mut lx = 0.0f32;
        let mut ly = 0.0f32;
        let mut moved = 0i32;
        for _ in 0..25 {
            let (px, py) = pointer_delta((20000.0, 0.0), &m, &mut accel, &mut cruise, dt, lx, ly);
            moved += px.trunc() as i32;
            lx = px.fract();
            ly = py.fract();
        }
        assert!(
            moved > 0,
            "slow movement rounded away to nothing over 25 frames"
        );
    }

    #[test]
    fn leftover_is_stable_for_vertical_walks() {
        // The remainder used to be stored before the Y sign flip, so a slow
        // vertical walk oscillated between +0 and -0 and could stall.
        let mut m = ms();
        m.speed = 60.0;
        m.acceleration = 0.0;
        m.precision_enabled = false; // keep the per-frame step constant
        let dt = 1.0 / 125.0;
        let mut accel = 0.0;
        let mut cruise = 0.0;
        let mut ly = 0.0f32;
        let mut total = 0.0f32;
        for _ in 0..25 {
            let (px, py) = pointer_delta((0.0, 30000.0), &m, &mut accel, &mut cruise, dt, 0.0, ly);
            let screen_y = -py; // default: not inverted
            total += screen_y.trunc();
            ly = py.fract();
            let _ = px;
        }
        assert!(
            total < 0.0,
            "a sustained upward push must accumulate upward screen motion, got {total}"
        );
    }

    #[test]
    fn temporal_cruise_acceleration_scales_speed_over_time() {
        let m = ms();
        let mut accel = 0.0;
        let mut cruise = 0.0;
        let dt = 0.01;

        // Frame 1: Initial push past modifier_zone (30000 > 10000)
        let (p1, _) = pointer_delta((30000.0, 0.0), &m, &mut accel, &mut cruise, dt, 0.0, 0.0);

        // Simulate holding stick for 1.5 seconds
        for _ in 0..150 {
            let _ = pointer_delta((30000.0, 0.0), &m, &mut accel, &mut cruise, dt, 0.0, 0.0);
        }
        let (p2, _) = pointer_delta((30000.0, 0.0), &m, &mut accel, &mut cruise, dt, 0.0, 0.0);

        assert!(
            p2 > p1 * 1.3,
            "sustained stick hold must progressively cruise faster: p1={p1}, p2={p2}"
        );
    }

    #[test]
    fn scroll_up_is_positive_ticks() {
        // MOUSEEVENTF_WHEEL scrolls up for positive ticks and the stick's Y is
        // positive when pushed up. Negating made "push up" scroll down.
        let m = ms();
        let (_, up) = scroll_ticks((0.0, 30000.0), &m, 8689.0, 1.0 / 125.0, false);
        let (_, down) = scroll_ticks((0.0, -30000.0), &m, 8689.0, 1.0 / 125.0, false);
        assert!(
            up > 0.0,
            "pushing up must scroll up (positive ticks), got {up}"
        );
        assert!(down < 0.0, "pushing down must scroll down, got {down}");
        assert!((up + down).abs() < 0.01, "up and down must be symmetric");
    }

    #[test]
    fn scroll_flip_y_reverses_only_the_vertical_axis() {
        let m = ms();
        let a = scroll_ticks((0.0, 30000.0), &m, 8689.0, 0.1, false);
        let b = scroll_ticks((0.0, 30000.0), &m, 8689.0, 0.1, true);
        assert_eq!(a.1, -b.1, "flip_y must invert vertical scroll");
        assert_eq!(a.0, b.0, "flip_y must leave horizontal scroll alone");
    }

    #[test]
    fn scroll_dead_zone_blocks_the_wheel() {
        let m = ms();
        let zone = 8689.0;
        assert_eq!(
            scroll_ticks((0.0, zone - 1.0), &m, zone, 0.1, false),
            (0.0, 0.0)
        );
        assert_eq!(scroll_ticks((0.0, 0.0), &m, zone, 0.1, false), (0.0, 0.0));
    }

    #[test]
    fn four_way_scroll_kills_the_drift_axis() {
        let mut m = ms();
        m.scroll_four_way = true;
        m.wheel_speed_x = 4800.0;
        let zone = 8689.0;
        // Mostly vertical: no horizontal component may leak out.
        let (hx, vy) = scroll_ticks((2000.0, 30000.0), &m, zone, 0.1, false);
        assert_eq!(hx, 0.0, "vertical push must not scroll sideways");
        assert!(vy > 0.0);
        // Mostly horizontal: no vertical component.
        let (hx2, vy2) = scroll_ticks((30000.0, 2000.0), &m, zone, 0.1, false);
        assert_eq!(vy2, 0.0, "horizontal push must not scroll vertically");
        assert!(hx2 > 0.0);
    }

    #[test]
    fn scroll_accumulator_emits_sub_pixel_ticks_smoothly() {
        let m = ms();
        let zone = 8689.0;
        let dt = 1.0 / 120.0;
        // Gentle micro-push just above deadzone: produces tiny fractional ticks per frame
        let (_, tiny_tick) = scroll_ticks((0.0, 8900.0), &m, zone, dt, false);
        assert!(
            tiny_tick > 0.0 && tiny_tick < 1.0,
            "tiny micro-push must be fractional, got {tiny_tick}"
        );

        let mut accum_y = 0.0f32;
        let mut emitted_ticks = 0;
        for _ in 0..120 {
            accum_y += tiny_tick;
            let step = accum_y.trunc() as i32;
            if step != 0 {
                accum_y -= step as f32;
                emitted_ticks += step;
            }
        }
        assert!(
            emitted_ticks > 0,
            "sub-pixel ticks must accumulate and emit integer wheel steps over 1 second"
        );
    }

    #[test]
    fn diagonal_gate_preserves_direction() {
        // Regression guard: atan2 was called as atan2(x, y), which rotated every
        // snapped direction by 90 degrees — pushing right moved the pointer up.
        let m = ms();
        // Force the gate wide so a moderate push is inside it.
        let d = std::f32::consts::FRAC_1_SQRT_2;
        let cases: [(f32, f32, &str); 8] = [
            (1.0, 0.0, "right"),
            (-1.0, 0.0, "left"),
            (0.0, 1.0, "up"),
            (0.0, -1.0, "down"),
            (d, d, "up-right"),
            (-d, d, "up-left"),
            (d, -d, "down-right"),
            (-d, -d, "down-left"),
        ];
        let push = 5000.0; // inside the default gate
        for (dx, dy, name) in cases {
            let (x, y) = shape_stick(dx * push, dy * push, &m, 100.0);
            let dot = (x * dx + y * dy) / (push.max(1.0));
            assert!(
                dot > 0.99,
                "{name}: snapped to the wrong direction ({x:.0}, {y:.0})"
            );
        }
    }

    #[test]
    fn altsnap_is_continuous_at_its_zone() {
        let mut m = ms();
        m.precision_enabled = true;
        m.precision_speed = 0.35;
        let z = m.precision_zone;
        let below = altsnap_factor(z - 100.0, &m);
        let at = altsnap_factor(z, &m);
        let just_above = altsnap_factor(z + 100.0, &m);
        assert!((below - 1.0).abs() < 1e-6);
        assert!((at - 1.0).abs() < 1e-6, "must be exactly 1.0 at the zone");
        // No visible jump as the stick crosses the threshold.
        assert!(
            (just_above - at).abs() < 0.01,
            "jump of {} at the zone",
            (just_above - at).abs()
        );
    }

    #[test]
    fn altsnap_never_speeds_the_pointer_up() {
        let mut m = ms();
        m.precision_enabled = true;
        m.precision_speed = 0.35;
        let mut prev = f32::INFINITY;
        for mag in (0..=32767).step_by(500) {
            let f = altsnap_factor(mag as f32, &m);
            assert!(
                f <= 1.0 + 1e-6,
                "AltSnap must only slow down, got {f} at {mag}"
            );
            assert!(
                f >= m.precision_speed - 1e-3,
                "must not drop below the floor"
            );
            assert!(f <= prev + 1e-6, "curve must be monotonic");
            prev = f;
        }
    }

    #[test]
    fn altsnap_reaches_its_floor_at_full_deflection() {
        let mut m = ms();
        m.precision_enabled = true;
        m.precision_speed = 0.35;
        let full = altsnap_factor(32767.0, &m);
        assert!(
            (full - m.precision_speed).abs() < 1e-3,
            "full deflection should hit the floor, got {full} want {}",
            m.precision_speed
        );
    }

    #[test]
    fn altsnap_can_be_switched_off() {
        let mut m = ms();
        m.precision_enabled = false;
        assert_eq!(altsnap_factor(32767.0, &m), 1.0);
    }

    #[test]
    fn default_curve_is_monotonic_across_the_whole_range() {
        let m = ms();
        let mut prev_mag = -1.0;
        for mag in (0..=32767).step_by(1000) {
            let (x, y) = shape_stick(mag as f32, 0.0, &m, 7849.0);
            let got = (x * x + y * y).sqrt();
            assert!(got >= prev_mag - 0.01, "response must not go backwards");
            prev_mag = got;
        }
    }

    #[test]
    fn sniper_mode_scaling_reduces_speed() {
        let mut m = ms();
        m.sniper_enabled = true;
        m.sniper_scale = 0.25;
        let lt = 255u8;
        let trigger_ratio = (lt as f32) / 255.0;
        let factor = 1.0 - (1.0 - m.sniper_scale) * trigger_ratio;
        assert!(
            (factor - 0.25).abs() < 1e-4,
            "at full trigger press factor must be 0.25"
        );

        let lt_half = 128u8;
        let trigger_half_ratio = (lt_half as f32) / 255.0;
        let factor_half = 1.0 - (1.0 - m.sniper_scale) * trigger_half_ratio;
        assert!(
            factor_half > 0.25 && factor_half < 1.0,
            "half squeeze must interpolate smoothly"
        );
    }
}

#[cfg(test)]
mod audit_regressions {
    use super::*;

    fn engine(config: Config) -> Engine {
        Engine::new(w32::XInputApi::load().unwrap(), config)
    }
    #[test]
    fn a_connected_generic_pad_is_not_debounced_as_missing_xinput() {
        for frame in 0..1000 {
            assert!(!debounce_xinput(true, true, frame % 125));
        }
        assert!(debounce_xinput(true, false, 10));
        assert!(!debounce_xinput(true, false, 125));
    }
    #[test]
    fn acceleration_changes_actual_pointer_travel() {
        let m = crate::config::MouseSettings {
            modifier_zone: 32767.0,
            ..Default::default()
        };
        let (mut a, mut t) = (0.0, 0.0);
        let first = pointer_delta((32700.0, 0.0), &m, &mut a, &mut t, 0.008, 0.0, 0.0).0;
        for _ in 0..125 {
            pointer_delta((32700.0, 0.0), &m, &mut a, &mut t, 0.008, 0.0, 0.0);
        }
        let later = pointer_delta((32700.0, 0.0), &m, &mut a, &mut t, 0.008, 0.0, 0.0).0;
        assert!(later > first * 1.5);
    }
    #[test]
    fn reordered_sticks_keep_back_priority_and_duplicates_do_not_fire() {
        let b = |input, modifier, action| PadBindingDef {
            input,
            modifier,
            action,
        };
        let config = Config {
            bindings: vec![
                b(
                    Input::LeftStick,
                    None,
                    Action::MouseMove { inverted: false },
                ),
                b(Input::LeftStick, Some(Modifier::Back), Action::WindowResize),
                b(Input::A, None, Action::DoNothing),
                b(Input::A, None, Action::CloseActiveWindow),
            ],
            ..Default::default()
        };
        let e = engine(config);
        assert_eq!(e.left_stick[0].def.modifier, Some(Modifier::Back));
        assert_eq!(e.digital.len(), 1);
        assert_eq!(e.digital[0].def.action, Action::DoNothing);
    }
    #[test]
    fn unrelated_disk_edits_preserve_live_toggle_and_manual_profile() {
        let before = Config::default();
        let mut e = engine(before.clone());
        e.set_enabled(false);
        e.set_profile(
            "Mine",
            vec![PadBindingDef {
                input: Input::A,
                modifier: None,
                action: Action::DoNothing,
            }],
        );
        let mut fresh = before.clone();
        fresh.gui_language = "ar".into();
        e.apply_disk_config(fresh, &before);
        assert!(!e.is_enabled());
        assert_eq!(e.config.active_profile, "Mine");
        assert!(e.changed_base_profile().is_some());
        let old = e.config.clone();
        let mut explicit = old.clone();
        explicit.enabled = true;
        e.apply_disk_config(explicit, &old);
        assert!(e.is_enabled());
    }
    #[test]
    fn active_axes_accept_the_negative_xinput_limit() {
        assert!(i16::MIN.unsigned_abs() > 4000);
        let m = crate::config::MouseSettings::default();
        assert!(shape_stick(i16::MIN as f32, 0.0, &m, 7849.0).0 < 0.0);
    }
}

#[cfg(test)]
mod explicit_command_tests {
    use super::*;
    #[test]
    fn explicit_on_command_is_applied_even_if_disk_already_said_on() {
        let disk = Config::default();
        let mut e = Engine::new(w32::XInputApi::load().unwrap(), disk.clone());
        e.set_enabled(false);
        let mut command = disk.clone();
        command.enabled_revision += 1;
        e.apply_disk_config(command, &disk);
        assert!(e.is_enabled());
    }
    #[test]
    fn explicit_profile_command_can_reselect_the_saved_profile() {
        let disk = Config::default();
        let mut e = Engine::new(w32::XInputApi::load().unwrap(), disk.clone());
        e.set_profile("Temporary", vec![]);
        let mut command = disk.clone();
        command.profile_revision += 1;
        e.apply_disk_config(command, &disk);
        assert!(e.config.active_profile.is_empty());
    }
}

#[cfg(all(test, feature = "gui"))]
mod keyboard_repairs {

    use super::*;
    #[test]
    fn stick_chord_accepts_either_order_with_human_timing_and_fires_once() {
        let both = B_LEFT_THUMB | B_RIGHT_THUMB;
        for first in [B_LEFT_THUMB, B_RIGHT_THUMB] {
            let mut chord = KeyboardStickChord::default();
            assert_eq!(chord.update(first, first, 0.008), None);
            for _ in 0..8 {
                assert_eq!(chord.update(first, 0, 0.008), None);
            }
            assert_eq!(chord.update(both, both & !first, 0.008), Some(both));
            for _ in 0..30 {
                assert_eq!(chord.update(both, 0, 0.008), None);
            }
            assert_eq!(chord.update(0, 0, 0.008), None);
            assert_eq!(chord.update(both, both, 0.008), Some(both));
        }
    }
    #[test]
    fn individual_stick_taps_and_holds_still_work() {
        for button in [B_LEFT_THUMB, B_RIGHT_THUMB] {
            let mut chord = KeyboardStickChord::default();
            assert_eq!(chord.update(button, button, 0.008), None);
            assert_eq!(chord.update(0, 0, 0.008), Some(button));
            assert_eq!(chord.update(button, button, 0.008), None);
            let mut actions = Vec::new();
            for _ in 0..40 {
                if let Some(action) = chord.update(button, 0, 0.008) {
                    actions.push(action);
                }
            }
            assert_eq!(actions, vec![button]);
        }
    }
    #[test]
    fn kb_probe_split_chord_r3_then_l3() {
        let nav = Arc::new(Mutex::new(crate::vknav::VkNav::default()));
        let mut engine = Engine::new(
            w32::XInputApi::load().unwrap(),
            Config {
                disable_in_fullscreen: false,
                ..Config::default()
            },
        );
        let visible = Arc::new(AtomicBool::new(true));
        engine.set_vk_nav(nav.clone());
        engine.set_vk_handle(visible.clone());
        engine.nav_active = true;
        for (i, buttons) in [
            B_RIGHT_THUMB,
            B_LEFT_THUMB | B_RIGHT_THUMB,
            B_LEFT_THUMB | B_RIGHT_THUMB,
        ]
        .into_iter()
        .enumerate()
        {
            engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
                wButtons: buttons,
                ..Default::default()
            }));
            engine.update(i as f64 * 0.008, 0.008);
        }
        let n = nav.lock().unwrap().drain();
        println!(
            "R3 then L3: split={}, hide={}, reposition={}, visible={}",
            n.toggle_split,
            n.hide,
            n.reposition_toggle,
            visible.load(Ordering::SeqCst)
        );
        assert_eq!(n.toggle_split, 1);
        assert_eq!(n.hide, 0);
    }
}

#[cfg(test)]
mod move_acknowledgement_tests {
    use super::*;
    #[test]
    fn waits_for_the_last_command_instead_of_the_next_desired_position() {
        let mut sync = WindowSync::new((0, 0, 800, 600));
        sync.asked = (20, 10, 800, 600);
        sync.asked_once = true;
        assert!(!sync.ready((0, 0, 800, 600)).0);
        assert!(!sync.ready((10, 5, 800, 600)).0);
        assert!(sync.ready((20, 10, 800, 600)).0);
    }
}

#[cfg(test)]
mod auto_reload_regressions {
    use super::*;
    #[test]
    fn unrelated_disk_save_preserves_auto_profile_and_live_bindings() {
        let cfg = Config {
            disable_in_fullscreen: false,
            ..Config::default()
        };
        let mut e = Engine::new(w32::XInputApi::load().unwrap(), cfg.clone());
        let game = vec![PadBindingDef {
            input: Input::A,
            modifier: None,
            action: Action::DoNothing,
        }];
        e.set_auto_profile("Game", game.clone());
        let mut fresh = cfg.clone();
        fresh.mouse.speed += 1.0;
        e.apply_disk_config(fresh, &cfg);
        assert_eq!(e.auto_profile(), Some("Game"));
        assert_eq!(e.config.bindings, game);
        e.clear_auto_profile();
        assert_eq!(e.config.bindings, cfg.bindings);
        assert_eq!(e.config.mouse.speed, cfg.mouse.speed + 1.0);
    }
    #[test]
    fn explicit_profile_change_replaces_auto_profile() {
        let cfg = Config::default();
        let mut e = Engine::new(w32::XInputApi::load().unwrap(), cfg.clone());
        e.set_auto_profile("Game", Vec::new());
        let mut fresh = cfg.clone();
        fresh.active_profile = "Manual".into();
        fresh.profile_revision += 1;
        e.apply_disk_config(fresh, &cfg);
        assert_eq!(e.auto_profile(), None);
        assert_eq!(e.config.active_profile, "Manual");
    }

    #[test]
    fn chord_gate_absorbs_staggered_chord_and_preserves_quick_tap_and_hold() {
        let both = B_LEFT_SHOULDER | B_RIGHT_SHOULDER;
        let mut gate = ChordGate::new(both);

        // Staggered chord: LB then RB inside the 110 ms window.
        assert_eq!(gate.filter(B_LEFT_SHOULDER, 0.008, true), 0);
        assert_eq!(gate.filter(B_LEFT_SHOULDER, 0.080, true), 0);
        assert_eq!(gate.filter(both, 0.008, true), both);

        // Quick tap: LB pressed and released before the window ends must emit a one-frame pulse.
        gate.reset();
        assert_eq!(gate.filter(B_LEFT_SHOULDER, 0.008, true), 0);
        assert_eq!(gate.filter(B_LEFT_SHOULDER, 0.016, true), 0);
        assert_eq!(gate.filter(0, 0.008, true), B_LEFT_SHOULDER);
        assert_eq!(gate.filter(0, 0.008, true), 0);

        // Hold past the 110 ms window: passes through and stays held.
        assert_eq!(gate.filter(B_LEFT_SHOULDER, 0.008, true), 0);
        assert_eq!(gate.filter(B_LEFT_SHOULDER, 0.060, true), 0);
        assert_eq!(gate.filter(B_LEFT_SHOULDER, 0.055, true), B_LEFT_SHOULDER);
        assert_eq!(gate.filter(B_LEFT_SHOULDER, 0.008, true), B_LEFT_SHOULDER);
    }

    #[test]
    fn staggered_lb_then_rb_enters_window_mode_without_firing_lb() {
        let cfg = Config {
            disable_in_fullscreen: false,
            ..Config::default()
        };
        let mut e = Engine::new(w32::XInputApi::load().unwrap(), cfg);
        for entry in &mut e.digital {
            if entry.def.input == Input::LeftShoulder && entry.def.modifier.is_none() {
                entry.def.action = Action::DoNothing;
            }
        }
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_SHOULDER,
            ..Default::default()
        }));
        e.update(0.0, 0.008);
        assert!(!e.window_layer);
        assert!(
            e.digital
                .iter()
                .all(|d| !(d.def.input == Input::LeftShoulder && d.is_down)),
            "LB must wait for the chord window before firing"
        );
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_SHOULDER | B_RIGHT_SHOULDER,
            ..Default::default()
        }));
        e.update(0.016, 0.008);
        assert!(e.window_layer, "staggered LB+RB enters window mode");
        assert!(e
            .digital
            .iter()
            .all(|d| !(d.def.input == Input::LeftShoulder && d.is_down)));
    }

    #[test]
    fn staggered_start_then_back_toggles_without_firing_start() {
        let mut cfg = Config {
            disable_in_fullscreen: false,
            ..Config::default()
        };
        cfg.controller.haptic_feedback = false;
        let mut e = Engine::new(w32::XInputApi::load().unwrap(), cfg);
        for entry in &mut e.digital {
            if entry.def.input == Input::Start && entry.def.modifier.is_none() {
                entry.def.action = Action::DoNothing;
            }
        }
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_START,
            ..Default::default()
        }));
        e.update(0.0, 0.008);
        assert!(e.is_enabled());
        assert!(
            e.digital
                .iter()
                .all(|d| !(d.def.input == Input::Start && d.is_down)),
            "Start must wait for the chord window before firing"
        );
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_START | B_BACK,
            ..Default::default()
        }));
        e.update(0.016, 0.008);
        assert!(!e.is_enabled(), "staggered Start+Back toggles engine off");
        assert!(e
            .digital
            .iter()
            .all(|d| !(d.def.input == Input::Start && d.is_down)));
    }

    #[test]
    fn quick_lb_tap_fires_once_on_release() {
        let cfg = Config {
            disable_in_fullscreen: false,
            ..Config::default()
        };
        let mut e = Engine::new(w32::XInputApi::load().unwrap(), cfg);
        for entry in &mut e.digital {
            if entry.def.input == Input::LeftShoulder && entry.def.modifier.is_none() {
                entry.def.action = Action::DoNothing;
            }
        }
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_SHOULDER,
            ..Default::default()
        }));
        e.update(0.0, 0.008);
        e.update(0.016, 0.008);
        assert!(e
            .digital
            .iter()
            .all(|d| !(d.def.input == Input::LeftShoulder && d.is_down)));
        // Releasing quickly emits the tap pulse on the release frame.
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        e.update(0.024, 0.008);
        assert!(
            e.digital.iter().any(|d| d.def.input == Input::LeftShoulder
                && d.def.modifier.is_none()
                && d.is_down),
            "quick LB tap must not be lost"
        );
        e.update(0.032, 0.008);
        assert!(e
            .digital
            .iter()
            .all(|d| !(d.def.input == Input::LeftShoulder && d.is_down)));
    }

    #[test]
    fn staggered_back_then_start_toggles_and_clears_gates() {
        let mut cfg = Config {
            disable_in_fullscreen: false,
            ..Config::default()
        };
        cfg.controller.haptic_feedback = false;
        let mut e = Engine::new(w32::XInputApi::load().unwrap(), cfg);
        for entry in &mut e.digital {
            if entry.def.input == Input::Start && entry.def.modifier.is_none() {
                entry.def.action = Action::DoNothing;
            }
        }
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_BACK,
            ..Default::default()
        }));
        e.update(0.0, 0.008);
        assert!(e.is_enabled());
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_BACK | B_START,
            ..Default::default()
        }));
        e.update(0.016, 0.008);
        assert!(!e.is_enabled());
        assert_eq!(e.back_start_gate.pending, 0);
        assert_eq!(e.bumper_gate.pending, 0);
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        e.update(0.032, 0.008);
        assert!(e
            .digital
            .iter()
            .all(|d| !(d.def.input == Input::Start && d.is_down)));

        // Toggle back ON with staggered Start then Back.
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_START,
            ..Default::default()
        }));
        e.update(0.048, 0.008);
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_START | B_BACK,
            ..Default::default()
        }));
        e.update(0.064, 0.008);
        assert!(e.is_enabled());
        assert_eq!(e.back_start_gate.pending, 0);
        assert_eq!(e.bumper_gate.pending, 0);
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        e.update(0.080, 0.008);
        assert!(e
            .digital
            .iter()
            .all(|d| !(d.def.input == Input::Start && d.is_down)));
    }

    #[test]
    fn l3_modifier_allows_l3_plus_start_while_back_plus_start_still_toggles() {
        let mut cfg = Config {
            disable_in_fullscreen: false,
            ..Config::default()
        };
        cfg.controller.haptic_feedback = false;
        for b in &mut cfg.bindings {
            if b.input == Input::Back && b.modifier.is_none() {
                b.action = Action::DoNothing;
            }
            if b.input == Input::LeftThumb && b.modifier.is_none() {
                b.action = Action::Modifier(Modifier::Back);
            }
        }
        cfg.bindings.push(PadBindingDef {
            input: Input::Start,
            modifier: Some(Modifier::Back),
            action: Action::DoNothing,
        });
        let mut e = Engine::new(w32::XInputApi::load().unwrap(), cfg);

        // Hold L3 (so double-buffered modifier activates), then hold Start past the 110 ms chord window.
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_THUMB,
            ..Default::default()
        }));
        e.update(0.0, 0.008);
        e.update(0.008, 0.008);
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_THUMB | B_START,
            ..Default::default()
        }));
        for i in 0..14 {
            e.update(0.016 + i as f64 * 0.010, 0.010);
        }
        assert!(
            e.is_enabled(),
            "L3 + Start must not trigger the Back + Start toggle chord"
        );
        assert!(
            e.digital.iter().any(|d| d.def.input == Input::Start
                && d.def.modifier == Some(Modifier::Back)
                && d.is_down),
            "L3 + Start must activate the second-layer Start binding"
        );

        // Release, then verify Back + Start still toggles desktop control OFF.
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        e.update(0.200, 0.008);
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_BACK | B_START,
            ..Default::default()
        }));
        e.update(0.220, 0.008);
        assert!(
            !e.is_enabled(),
            "Back + Start must remain reserved even when modifier is rebound to L3"
        );
    }

    #[test]
    fn chord_gate_timing_boundary_matrix() {
        let both = B_LEFT_SHOULDER | B_RIGHT_SHOULDER;
        let mut gate = ChordGate::new(both);
        // Just before 110ms: still absorbed.
        assert_eq!(gate.filter(B_LEFT_SHOULDER, 0.001, true), 0);
        assert_eq!(gate.filter(B_LEFT_SHOULDER, 0.108, true), 0);
        // Reaching 110ms: passes through cleanly and remains held.
        assert_eq!(gate.filter(B_LEFT_SHOULDER, 0.002, true), B_LEFT_SHOULDER);
        assert_eq!(gate.filter(B_LEFT_SHOULDER, 0.010, true), B_LEFT_SHOULDER);

        // Staggered LB then RB at 85ms enters Window Mode with zero stray LB,
        // and releasing LB while RB stays held exits Window Mode cleanly with
        // RB suppressed until neutral.
        let mut cfg = Config {
            disable_in_fullscreen: false,
            ..Config::default()
        };
        cfg.controller.haptic_feedback = false;
        let mut e = Engine::new(w32::XInputApi::load().unwrap(), cfg);
        for d in &mut e.digital {
            if matches!(d.def.input, Input::LeftShoulder | Input::RightShoulder)
                && d.def.modifier.is_none()
            {
                d.def.action = Action::DoNothing;
            }
        }
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_SHOULDER,
            ..Default::default()
        }));
        e.update(0.0, 0.085);
        assert!(!e.window_layer);
        assert!(e
            .digital
            .iter()
            .all(|d| !(d.def.input == Input::LeftShoulder && d.is_down)));

        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: both,
            ..Default::default()
        }));
        e.update(0.058, 0.008);
        assert!(e.window_layer);

        // Release LB while keeping RB held: Window Mode exits, RB must not fire.
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_RIGHT_SHOULDER,
            ..Default::default()
        }));
        e.update(0.066, 0.008);
        assert!(!e.window_layer);
        assert!(e
            .digital
            .iter()
            .all(|d| !(d.def.input == Input::RightShoulder && d.is_down)));
    }

    #[test]
    fn disconnect_and_reconnect_clears_gates_mods_and_window_layer() {
        let mut cfg = Config {
            disable_in_fullscreen: false,
            ..Config::default()
        };
        cfg.controller.haptic_feedback = false;
        let mut e = Engine::new(w32::XInputApi::load().unwrap(), cfg);
        for d in &mut e.digital {
            if d.def.input == Input::A && d.def.modifier.is_none() {
                d.def.action = Action::DoNothing;
            }
        }
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_SHOULDER | B_RIGHT_SHOULDER | B_BACK,
            ..Default::default()
        }));
        e.update(0.0, 0.008);
        assert!(e.window_layer);

        // Simulate Bluetooth sleep/disconnect mid-chord.
        e.set_injected_gamepad(None);
        e.was_connected = false;
        e.release_all_if_needed();
        assert!(!e.window_layer);
        assert_eq!(e.bumper_gate.pending, 0);
        assert_eq!(e.back_start_gate.pending, 0);
        assert_eq!(e.current_mods, 0);
        assert_eq!(e.next_mods, 0);

        // Reconnect: first neutral frame clears the window/disconnect barrier,
        // then a fresh button press works with zero stuck state.
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        e.update(0.992, 0.008);
        e.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_A,
            ..Default::default()
        }));
        e.update(1.0, 0.008);
        assert!(e
            .digital
            .iter()
            .any(|d| d.def.input == Input::A && d.def.modifier.is_none() && d.is_down));
    }

    #[test]
    fn risky_combos_are_blocked_when_elevated_unless_opted_in() {
        let win_r = [Key::LWin, Key::R];
        let win_x = [Key::LWin, Key::X];
        let win_pause = [Key::LWin, Key::Pause];
        let win_d = [Key::LWin, Key::D];

        assert!(dispatch::combo_blocked_while_elevated(&win_r, false, true));
        assert!(dispatch::combo_blocked_while_elevated(&win_x, false, true));
        assert!(dispatch::combo_blocked_while_elevated(
            &win_pause, false, true
        ));
        assert!(!dispatch::combo_blocked_while_elevated(&win_d, false, true));
        assert!(!dispatch::combo_blocked_while_elevated(&win_r, true, true));
        assert!(!dispatch::combo_blocked_while_elevated(
            &win_r, false, false
        ));
    }
}
