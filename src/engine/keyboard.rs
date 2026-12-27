//! Keyboard control logic extracted from the controller engine.
//! State ownership stays in the parent Engine; no new workers or locks.

use super::*;

impl Engine {
    /// A task-switcher tap uses the same reference-counted key ownership and
    /// pending-UP recovery as bound desktop actions. A rejected DOWN must not
    /// generate a phantom UP or positive haptic feedback.
    fn send_switcher_tap(&mut self, key: Key) -> bool {
        super::output::deliver_chord(&mut self.key, &[key]).should_consume_press()
    }

    /// Feed controller input to the virtual keyboard while it is visible.
    /// The engine is in "keyboard mode": no normal bindings run this frame.
    pub(super) fn feed_nav(
        &mut self,
        gp: &w32::XINPUT_GAMEPAD,
        dt: f64,
        split: bool,
        radial: bool,
    ) {
        #[cfg(feature = "gui")]
        {
            let now_raise = crate::steady_seconds();
            if self.nav_last_raise == 0.0 || now_raise - self.nav_last_raise >= 0.25 {
                self.nav_last_raise = now_raise;
                crate::platform::bring_to_top(crate::vkeyboard::WINDOW_TITLE);
            }
        }

        let b = gp.wButtons;
        let newly = b & !self.nav_prev_buttons;
        const STICK_TH: i16 = 16000;

        let cur_pos = crate::win32::get_cursor_pos();
        let physical_mouse_moved = match (cur_pos, self.last_cursor_pos) {
            (Some(cur), Some(prev)) => (cur.0 - prev.0).abs() > 1 || (cur.1 - prev.1).abs() > 1,
            _ => false,
        };
        if cur_pos.is_some() {
            self.last_cursor_pos = cur_pos;
        }

        // Direction from D-pad arrows vs Mouse stick motion or physical mouse movement
        let dpad_moving = (b & (B_DPAD_RIGHT | B_DPAD_LEFT | B_DPAD_DOWN | B_DPAD_UP)) != 0;
        const MOUSE_STICK_DEADZONE: i32 = 4000;
        let mouse_moving = (gp.sThumbLX as i32).abs() > MOUSE_STICK_DEADZONE
            || (gp.sThumbLY as i32).abs() > MOUSE_STICK_DEADZONE
            || physical_mouse_moved;

        if split || radial || dpad_moving {
            // Split mode always shows both cursors, radial mode navigates the pie menu:
            // the sticks never drive the pointer there, so they cannot mean "the user went back to the mouse".
            self.nav_grid_active = true;
        } else if mouse_moving {
            self.nav_grid_active = false;
        }

        let mut dx: i32 = 0;
        let mut dy: i32 = 0;
        if b & B_DPAD_RIGHT != 0 || (split && gp.sThumbLX > STICK_TH) {
            dx += 1;
        }
        if b & B_DPAD_LEFT != 0 || (split && gp.sThumbLX < -STICK_TH) {
            dx -= 1;
        }
        if b & B_DPAD_DOWN != 0 || (split && gp.sThumbLY < -STICK_TH) {
            dy += 1;
        }
        if b & B_DPAD_UP != 0 || (split && gp.sThumbLY > STICK_TH) {
            dy -= 1;
        }
        let (dx, dy) = (dx.clamp(-1, 1), dy.clamp(-1, 1));

        // Movement with first-step-immediate + hold-repeat.
        let moving = dx != 0 || dy != 0;
        let step = if moving {
            if !self.nav_was_moving {
                self.nav_was_moving = true;
                self.nav_cooldown = 0.28;
                true
            } else if self.nav_cooldown <= 0.0 {
                self.nav_cooldown = 0.09;
                true
            } else {
                false
            }
        } else {
            self.nav_was_moving = false;
            self.nav_cooldown = 0.0;
            false
        };
        if moving && !step {
            // Count down only while holding a direction.
            self.nav_cooldown -= dt;
        }

        // Right stick discrete movement (for Dual-Stick Split Keyboard mode only).
        let mut rdx: i32 = 0;
        let mut rdy: i32 = 0;
        if split {
            if gp.sThumbRX > STICK_TH {
                rdx = 1;
            } else if gp.sThumbRX < -STICK_TH {
                rdx = -1;
            }
            if gp.sThumbRY > STICK_TH {
                rdy = -1;
            } else if gp.sThumbRY < -STICK_TH {
                rdy = 1;
            }
        }

        let moving_r = split && (rdx != 0 || rdy != 0);
        let step_r = if moving_r {
            if !self.nav_was_moving_right {
                self.nav_was_moving_right = true;
                self.nav_right_cooldown = 0.28;
                true
            } else if self.nav_right_cooldown <= 0.0 {
                self.nav_right_cooldown = 0.09;
                true
            } else {
                false
            }
        } else {
            self.nav_was_moving_right = false;
            self.nav_right_cooldown = 0.0;
            false
        };
        if moving_r && !step_r {
            self.nav_right_cooldown -= dt;
        }

        if let Some(nav_arc) = self.vk_nav.clone() {
            if let Ok(mut nav) = nav_arc.lock() {
                nav.stick_x = gp.sThumbLX as f32;
                nav.stick_y = gp.sThumbLY as f32;
                nav.right_stick_x = gp.sThumbRX as f32;
                nav.right_stick_y = gp.sThumbRY as f32;
                nav.right_stick_dead_zone = self.stick_dead_zone(Input::RightStick);
                if step {
                    nav.dx += dx;
                    nav.dy += dy;
                }
                if step_r {
                    nav.rx += rdx;
                    nav.ry += rdy;
                }
                // Two-way sync: if GUI or pointer interaction set grid_nav_active to false,
                // and user is not actively pressing D-pad, sync Engine state to false!
                if !nav.grid_nav_active && !dpad_moving && !split {
                    self.nav_grid_active = false;
                }
                nav.grid_nav_active = self.nav_grid_active;
                // Face buttons, mapped from the original `GetKeyboardModeBindings`:
                // If D-pad navigation or Radial mode is active: Button A selects the highlighted key/slice.
                // If mouse pointer is being used: Button A sends native mouse left-click!
                if newly & B_A != 0 {
                    if self.nav_grid_active || radial {
                        nav.select += 1;
                    } else {
                        if mouse::try_button_down(mouse::MouseButton::Left) {
                            crate::platform::note_controller_left_click();
                            self.nav_mouse_down = true;
                        }
                    }
                }
                if self.nav_mouse_down && (b & B_A == 0) {
                    mouse::button_up(mouse::MouseButton::Left);
                    self.nav_mouse_down = false;
                    // The click is over. Without this the "a click is in
                    // progress" flag stays set, and the text watcher then
                    // refuses to look at any later click — so the keyboard
                    // would stop appearing on its own for the rest of the
                    // session.
                    crate::platform::note_controller_left_release();
                }
                let now = crate::steady_seconds();
                const TRIGGER_TH: u8 = 40;
                // In split mode RT types the right-hand key, so it is not a modifier.
                let rt_held = !split && gp.bRightTrigger > TRIGGER_TH;

                // X button = Backspace (or Delete Whole Word if RT is held!)
                if newly & B_X != 0 {
                    if rt_held {
                        nav.delete_word += 1;
                    } else {
                        nav.backspace += 1;
                        self.nav_backspace_down = now;
                        self.nav_backspace_next = now + 0.40;
                    }
                } else if b & B_X != 0 && !rt_held {
                    if self.nav_backspace_down > 0.0 && now >= self.nav_backspace_next {
                        nav.backspace += 1;
                        self.nav_backspace_next = now + 0.065; // ~15 chars per sec clean deletion
                    }
                } else {
                    self.nav_backspace_down = 0.0;
                    self.nav_backspace_next = 0.0;
                }

                // Y button = Space (or Accept Top Prediction if RT is held!)
                if newly & B_Y != 0 {
                    if rt_held {
                        nav.accept_prediction += 1;
                    } else {
                        nav.space += 1;
                        self.nav_space_down = now;
                        self.nav_space_next = now + 0.40;
                    }
                } else if b & B_Y != 0 && !rt_held {
                    if self.nav_space_down > 0.0 && now >= self.nav_space_next {
                        nav.space += 1;
                        self.nav_space_next = now + 0.080;
                    }
                } else {
                    self.nav_space_down = 0.0;
                    self.nav_space_next = 0.0;
                }
                // PlayStation's circle button reports as B over XInput. The user
                // asked for it to close the keyboard, which is also the natural
                // "cancel" action.
                if newly & B_B != 0 {
                    nav.close += 1;
                    self.nav_suppress_buttons |= B_B;
                    if let Some(f) = &self.vk_visible {
                        #[cfg(feature = "gui")]
                        crate::vkeyboard::hide_keyboard(f);
                        #[cfg(not(feature = "gui"))]
                        f.store(false, Ordering::SeqCst);
                    }
                }
                // Shoulders: L1 (LB) moves caret left, R1 (RB) moves caret right
                // L1 (LB): Move caret left with continuous hold-to-repeat
                if newly & B_LEFT_SHOULDER != 0 {
                    nav.caret_left += 1;
                    self.nav_caret_left_down = now;
                    self.nav_caret_left_next = now + 0.35;
                } else if b & B_LEFT_SHOULDER != 0 {
                    if self.nav_caret_left_down > 0.0 && now >= self.nav_caret_left_next {
                        nav.caret_left += 1;
                        self.nav_caret_left_next = now + 0.065;
                    }
                } else {
                    self.nav_caret_left_down = 0.0;
                    self.nav_caret_left_next = 0.0;
                }

                // R1 (RB): Move caret right with continuous hold-to-repeat
                if newly & B_RIGHT_SHOULDER != 0 {
                    nav.caret_right += 1;
                    self.nav_caret_right_down = now;
                    self.nav_caret_right_next = now + 0.35;
                } else if b & B_RIGHT_SHOULDER != 0 {
                    if self.nav_caret_right_down > 0.0 && now >= self.nav_caret_right_next {
                        nav.caret_right += 1;
                        self.nav_caret_right_next = now + 0.065;
                    }
                } else {
                    self.nav_caret_right_down = 0.0;
                    self.nav_caret_right_next = 0.0;
                }

                // Analogue triggers. Normally L2 (LT) opens numbers and symbols
                // and R2 (RT) is Shift; in split mode they type the key under the
                // left and right cursor, like a Steam Deck.
                let lt_edge =
                    gp.bLeftTrigger > TRIGGER_TH && self.nav_prev_left_trigger <= TRIGGER_TH;
                let rt_edge =
                    gp.bRightTrigger > TRIGGER_TH && self.nav_prev_right_trigger <= TRIGGER_TH;
                if split {
                    if lt_edge {
                        nav.select_left += 1;
                    }
                    if rt_edge {
                        nav.select_right += 1;
                    }
                } else {
                    if lt_edge {
                        nav.layer += 1;
                    }
                    if rt_edge {
                        nav.shift += 1;
                    }
                }
                if radial && (rt_edge || (newly & B_RIGHT_SHOULDER != 0)) {
                    nav.select += 1;
                }

                // Start types Enter, or Shift+Enter if RT (Shift trigger) is held!
                if newly & B_START != 0 {
                    if rt_held {
                        nav.shift_enter += 1;
                    } else {
                        nav.enter += 1;
                    }
                }
                // Back (Select) switches language (EN <-> Arabic).
                if newly & B_BACK != 0 {
                    nav.lang += 1;
                }
                // Defer individual stick actions until the chord is resolved.
                if let Some(action) = self.nav_stick_chord.update(b, newly, dt) {
                    if action == B_LEFT_THUMB | B_RIGHT_THUMB {
                        nav.toggle_split += 1;
                        self.nav_suppress_buttons |= action;
                    } else if action == B_LEFT_THUMB {
                        nav.hide += 1;
                        self.nav_suppress_buttons |= action;
                        if let Some(f) = &self.vk_visible {
                            #[cfg(feature = "gui")]
                            crate::vkeyboard::hide_keyboard(f);
                            #[cfg(not(feature = "gui"))]
                            f.store(false, Ordering::SeqCst);
                        }
                    } else {
                        nav.reposition_toggle += 1;
                    }
                }
                nav.right_stick_x = gp.sThumbRX as f32;
                nav.right_stick_y = gp.sThumbRY as f32;
                nav.right_stick_dead_zone = self.stick_dead_zone(Input::RightStick);
            }
        }
        self.nav_prev_left_trigger = gp.bLeftTrigger;
        self.nav_prev_right_trigger = gp.bRightTrigger;

        self.nav_was_moving = moving;
        self.nav_prev_buttons = b;
    }

    /// Windows Task Switcher (Alt+Tab / Task View) controller navigation assist.
    /// Maps D-Pad, Left Stick, and shoulder buttons to arrow keys with repeat rate and haptic feedback.
    /// Maps A to Enter, B to Escape, X to Delete.
    pub(super) fn feed_task_switcher(
        &mut self,
        gp: &w32::XINPUT_GAMEPAD,
        _now: f64,
        dt: f64,
    ) -> bool {
        let b = gp.wButtons;
        let newly = b & !self.switcher_prev_buttons;
        self.switcher_prev_buttons = b;

        const STICK_TH: i16 = 16000;
        let mut dx: i32 = 0;
        let mut dy: i32 = 0;

        if b & B_DPAD_RIGHT != 0 || gp.sThumbLX > STICK_TH {
            dx += 1;
        }
        if b & B_DPAD_LEFT != 0 || gp.sThumbLX < -STICK_TH {
            dx -= 1;
        }
        if b & B_DPAD_DOWN != 0 || gp.sThumbLY < -STICK_TH {
            dy += 1;
        }
        if b & B_DPAD_UP != 0 || gp.sThumbLY > STICK_TH {
            dy -= 1;
        }

        // Shoulder bumpers also step left/right
        if newly & B_LEFT_SHOULDER != 0 {
            dx -= 1;
        }
        if newly & B_RIGHT_SHOULDER != 0 {
            dx += 1;
        }

        let moving = dx != 0 || dy != 0;
        let step = if moving {
            if !self.switcher_was_moving {
                self.switcher_was_moving = true;
                self.switcher_cooldown = 0.28;
                true
            } else if self.switcher_cooldown <= 0.0 {
                self.switcher_cooldown = 0.16;
                true
            } else {
                false
            }
        } else {
            self.switcher_was_moving = false;
            self.switcher_cooldown = 0.0;
            false
        };
        if moving && !step {
            self.switcher_cooldown -= dt;
        }

        if step {
            let key = if dx > 0 {
                Some(Key::Right)
            } else if dx < 0 {
                Some(Key::Left)
            } else if dy > 0 {
                Some(Key::Down)
            } else if dy < 0 {
                Some(Key::Up)
            } else {
                None
            };
            if let Some(key) = key {
                if self.send_switcher_tap(key) {
                    crate::sound::play_sfx(crate::sound::SoundEffect::RadialSnap);
                    self.rumble_pulse(4000, 6000, 0.02);
                }
            }
        }

        // Face buttons:
        // A = Select / Switch to window (VK_RETURN)
        if newly & B_A != 0 {
            if self.send_switcher_tap(Key::Enter) {
                self.rumble_pulse(12000, 15000, 0.04);
            }
            return true;
        }

        // B = Cancel / Dismiss (VK_ESCAPE)
        if newly & B_B != 0 {
            if self.send_switcher_tap(Key::Escape) {
                self.rumble_pulse(8000, 10000, 0.03);
            }
            return true;
        }

        // X = Close window (VK_DELETE)
        if newly & B_X != 0 {
            if self.send_switcher_tap(Key::Delete) {
                self.rumble_pulse(16000, 20000, 0.05);
            }
            return true;
        }

        true // Consume input and block mouse movement while in task switcher
    }
}

#[cfg(test)]
mod switcher_output_tests {
    use super::*;

    #[test]
    fn task_switcher_navigation_and_face_buttons_use_acknowledged_taps() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut config = Config::default();
        config.controller.haptic_feedback = false;
        config.disable_in_fullscreen = false;
        let mut engine = Engine::new(xinput, config);
        w32::take_test_key_events();

        // D-pad navigation must deliver a paired, extended arrow key.
        let right = w32::XINPUT_GAMEPAD {
            wButtons: B_DPAD_RIGHT,
            ..Default::default()
        };
        assert!(engine.feed_task_switcher(&right, 0.0, 0.008));
        let events = w32::take_test_key_events();
        assert_eq!(events.len(), 2);
        assert!(events.iter().all(|&(vk, _)| vk == Key::Right.vk()));
        assert_eq!(events[0].1 & w32::KEYEVENTF_KEYUP, 0);
        assert_ne!(events[1].1 & w32::KEYEVENTF_KEYUP, 0);
        assert_ne!(events[0].1 & w32::KEYEVENTF_EXTENDEDKEY, 0);

        // A rejected Enter DOWN must not generate an UP. After releasing A,
        // another real press is allowed to retry and produces one balanced tap.
        let neutral = w32::XINPUT_GAMEPAD::default();
        engine.feed_task_switcher(&neutral, 0.01, 0.008);
        let select = w32::XINPUT_GAMEPAD {
            wButtons: B_A,
            ..Default::default()
        };
        {
            let _reject = w32::test_send_input_results(&[0]);
            engine.feed_task_switcher(&select, 0.02, 0.008);
            assert!(w32::take_test_key_events().is_empty());
        }
        engine.feed_task_switcher(&neutral, 0.03, 0.008);
        engine.feed_task_switcher(&select, 0.04, 0.008);
        let events = w32::take_test_key_events();
        assert_eq!(events.len(), 2);
        assert!(events.iter().all(|&(vk, _)| vk == Key::Enter.vk()));
        assert_eq!(events[0].1 & w32::KEYEVENTF_KEYUP, 0);
        assert_ne!(events[1].1 & w32::KEYEVENTF_KEYUP, 0);
    }

    #[test]
    fn failed_task_switcher_key_up_can_be_recovered() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(xinput, Config::default());
        w32::take_test_key_events();
        {
            let _reject_up = w32::test_send_input_results(&[1, 0]);
            assert!(engine.send_switcher_tap(Key::Escape));
            assert_eq!(
                w32::take_test_key_events(),
                [(Key::Escape.vk(), 0)],
                "an accepted DOWN must be owned even if its UP was rejected"
            );
        }
        crate::keys::retry_pending_key_releases();
        assert_eq!(
            w32::take_test_key_events(),
            [(Key::Escape.vk(), w32::KEYEVENTF_KEYUP)],
            "the failed UP is retried instead of leaving Escape stuck"
        );
    }
}
