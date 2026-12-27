//! Settings page, profile, layout and localization regression suites.

use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_shortcut_catalog_is_built_once() {
        // The settings window asks for the catalog on every frame, and the
        // list owns a vector per combination.
        let first = action_catalog().as_ptr();
        let second = action_catalog().as_ptr();
        assert_eq!(first, second, "the catalog must not be rebuilt");
    }

    /// What the per-frame work in this window used to cost.
    ///
    /// The shortcut catalogue used to be rebuilt on every label lookup:
    /// ninety entries, ten of which own a vector. The buttons page looks a
    /// label up for every row, so that was the frame's whole cost.
    ///
    /// "Has anything changed?" used to turn both configurations into JSON
    /// trees and compare them, twice a frame.
    ///
    /// Run with: cargo test --release -- --nocapture --ignored
    #[test]
    #[ignore]
    fn measures_the_frame_cost() {
        use std::time::Instant;
        const ROWS: usize = 34;

        let start = Instant::now();
        for _ in 0..10_000 {
            std::hint::black_box(action_catalog());
        }
        let cached = start.elapsed() / 10_000;
        println!("catalogue, per lookup: {cached:?} (it used to rebuild ninety entries every time, about 4.4µs)");
        println!(
            "  the buttons page, {ROWS} rows: {:?} of work per frame",
            cached * ROWS as u32
        );

        let working = crate::config::Config::default();
        let baseline = crate::config::Config::default();
        let start = Instant::now();
        for _ in 0..1_000 {
            let _ = serde_json::to_value(&working).ok() != serde_json::to_value(&baseline).ok();
        }
        let json = start.elapsed() / 1_000;
        let start = Instant::now();
        for _ in 0..1_000 {
            let _ = working != baseline;
        }
        let direct = start.elapsed() / 1_000;
        println!("has anything changed: two JSON trees {json:?}, compared directly {direct:?}");
    }

    #[test]
    fn every_catalog_entry_has_both_languages_and_a_unique_action() {
        let catalog = action_catalog();
        assert!(
            catalog.len() >= 70,
            "the shortcut library should stay comprehensive"
        );
        for (i, (_, en, ar_str, act)) in catalog.iter().enumerate() {
            assert!(!en.is_empty() && !ar_str.is_empty());
            assert!(
                !en.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c)),
                "Arabic in English label {en}"
            );
            assert!(
                !catalog[..i]
                    .iter()
                    .any(|(_, _, _, other)| same_shortcut(other, act)),
                "duplicate action {act:?}"
            );
            assert_eq!(format_action(act, GuiLang::En), *en);
        }
        for group in ActionGroup::ALL {
            assert!(
                catalog.iter().any(|(g, ..)| *g == group),
                "{group:?} is empty"
            );
        }
    }

    #[test]
    fn the_system_tray_is_reachable_from_the_controller() {
        // The hidden-icons flyout is the only door into the system tray, and
        // the app turns off the native gamepad navigation that used to
        // cover it. Without this binding, anything living in the tray (a
        // clipboard manager, a cloud client, a chat app, antivirus) would
        // still need a physical mouse.
        let catalog = action_catalog();
        assert!(
            catalog.iter().any(|(_, _, _, act)| matches!(
                act,
                Action::Combo(keys) if keys == &[Key::LWin, Key::B]
            )),
            "the shortcut library must offer the notification area"
        );
    }

    #[test]
    fn default_bindings_all_have_friendly_names() {
        for b in crate::bindings::default_profile() {
            let label = format_action(&b.action, GuiLang::En);
            assert!(
                !label.contains("Combo") && !label.starts_with("Key:"),
                "unfriendly label {label}"
            );
        }
        assert_eq!(
            format_action(
                &Action::Combo(vec![Key::LControl, Key::LShift, Key::D5]),
                GuiLang::En
            ),
            "Ctrl+Shift+5"
        );
    }

    #[test]
    fn tutorial_steps_tick_off_from_real_controller_actions() {
        let mut done = [false; TUTORIAL_STEPS];
        let idle = crate::win32::XINPUT_GAMEPAD::default();
        tutorial_progress(&idle, &mut done);
        assert_eq!(done, [false; TUTORIAL_STEPS], "resting does nothing");
        tutorial_progress(
            &crate::win32::XINPUT_GAMEPAD {
                sThumbLX: 30000,
                ..idle
            },
            &mut done,
        );
        assert!(done[0]);
        tutorial_progress(
            &crate::win32::XINPUT_GAMEPAD {
                wButtons: 0x1000,
                ..idle
            },
            &mut done,
        );
        assert!(done[1]);
        tutorial_progress(
            &crate::win32::XINPUT_GAMEPAD {
                sThumbRY: -30000,
                ..idle
            },
            &mut done,
        );
        assert!(done[2]);
        tutorial_progress(
            &crate::win32::XINPUT_GAMEPAD {
                bLeftTrigger: 255,
                sThumbLY: 15000,
                ..idle
            },
            &mut done,
        );
        assert!(done[3]);
        tutorial_progress(
            &crate::win32::XINPUT_GAMEPAD {
                wButtons: 0x0080,
                ..idle
            },
            &mut done,
        );
        assert!(!done[5], "R3 alone is not the quick menu");
        tutorial_progress(
            &crate::win32::XINPUT_GAMEPAD {
                wButtons: 0x00A0,
                ..idle
            },
            &mut done,
        );
        assert!(done[5]);
        tutorial_progress(
            &crate::win32::XINPUT_GAMEPAD {
                wButtons: 0x0300,
                ..idle
            },
            &mut done,
        );
        assert!(done[6], "LB+RB triggers window mode step");
        tutorial_progress(
            &crate::win32::XINPUT_GAMEPAD {
                wButtons: 0x0220,
                ..idle
            },
            &mut done,
        );
        assert!(done[7], "Back+RB triggers second layer step");
        tutorial_progress(&idle, &mut done);
        assert!(done[0] && done[5] && done[6] && done[7], "steps stay done");
        assert!(!done[4]);
    }

    #[test]
    fn language_setting_resolves_explicit_choices() {
        assert_eq!(resolve_lang("ar"), GuiLang::Ar);
        assert_eq!(resolve_lang("EN"), GuiLang::En);
    }

    #[test]
    fn save_preserves_external_changes_to_untouched_fields() {
        let original = json!({"enabled": true, "active_profile": "Default", "mouse": {"speed": 600, "acceleration": 800}});
        let edited = json!({"enabled": true, "active_profile": "Default", "mouse": {"speed": 750, "acceleration": 800}});
        let current = json!({"enabled": false, "active_profile": "Browser", "mouse": {"speed": 600, "acceleration": 400}});
        let merged = merge_edits(&original, &edited, &current);
        assert_eq!(
            merged,
            json!({"enabled": false, "active_profile": "Browser", "mouse": {"speed": 750, "acceleration": 400}})
        );
    }

    #[test]
    fn merge_edits_preserves_deleted_optional_fields() {
        let original = json!({
            "enabled": true,
            "keyboard": { "position": "Custom", "last_position": [100, 200] },
            "custom_pad_layouts": [{"vendor": 1, "product": 2}]
        });
        // `last_position` and `custom_pad_layouts` are omitted when cleared due to skip_serializing_if.
        let edited = json!({
            "enabled": true,
            "keyboard": { "position": "Bottom" }
        });
        let current = json!({
            "enabled": false,
            "keyboard": { "position": "Custom", "last_position": [100, 200] },
            "custom_pad_layouts": [{"vendor": 1, "product": 2}]
        });
        let merged = merge_edits(&original, &edited, &current);
        assert_eq!(
            merged,
            json!({
                "enabled": false,
                "keyboard": { "position": "Bottom" }
            })
        );
    }

    #[test]
    fn test_gui_language_localization_pure_english_and_arabic() {
        // In English mode, format_input and format_action must NOT contain any Arabic script
        let en_input = format_input(Input::DPadUp, GuiLang::En);
        assert_eq!(en_input, "D-Pad Up");
        assert!(!en_input
            .chars()
            .any(|c| ('\u{0600}'..='\u{06FF}').contains(&c)));

        let en_act = format_action(
            &Action::MouseClick(crate::mouse::MouseButton::Left),
            GuiLang::En,
        );
        assert_eq!(en_act, "Left Click");
        assert!(!en_act
            .chars()
            .any(|c| ('\u{0600}'..='\u{06FF}').contains(&c)));

        // In Arabic mode, format_input and format_action must return valid Arabic text
        let ar_input = format_input(Input::DPadUp, GuiLang::Ar);
        assert!(ar_input.contains(&ar("سهم لأعلى")));

        let ar_act = format_action(
            &Action::MouseClick(crate::mouse::MouseButton::Left),
            GuiLang::Ar,
        );
        assert_eq!(ar_act, ar("النقر الأيسر بالماوس"));
    }

    #[test]
    fn every_face_button_reads_its_own_xinput_mask() {
        let cases = [
            (Input::A, 0x1000),
            (Input::B, 0x2000),
            (Input::X, 0x4000),
            (Input::Y, 0x8000),
            (Input::LeftShoulder, 0x0100),
            (Input::RightShoulder, 0x0200),
            (Input::LeftThumb, 0x0040),
            (Input::RightThumb, 0x0080),
            (Input::DPadUp, 0x0001),
            (Input::DPadDown, 0x0002),
            (Input::DPadLeft, 0x0004),
            (Input::DPadRight, 0x0008),
            (Input::Back, 0x0020),
            (Input::Start, 0x0010),
            (Input::Guide, 0x0400),
        ];
        for (input, mask) in cases {
            let pressed = crate::win32::XINPUT_GAMEPAD {
                wButtons: mask,
                ..Default::default()
            };
            assert!(
                is_input_pressed(&pressed, input, 30, 7849, 8689),
                "{input:?} should read mask {mask:#06x}"
            );
            let released = crate::win32::XINPUT_GAMEPAD::default();
            assert!(
                !is_input_pressed(&released, input, 30, 7849, 8689),
                "{input:?} should be released with no buttons"
            );
        }
    }

    #[test]
    fn triggers_and_sticks_use_their_configured_thresholds() {
        let below = crate::win32::XINPUT_GAMEPAD {
            bLeftTrigger: 29,
            ..Default::default()
        };
        assert!(!is_input_pressed(
            &below,
            Input::LeftTrigger,
            30,
            7849,
            8689
        ));
        let at = crate::win32::XINPUT_GAMEPAD {
            bLeftTrigger: 30,
            ..Default::default()
        };
        assert!(is_input_pressed(&at, Input::LeftTrigger, 30, 7849, 8689));
        let right = crate::win32::XINPUT_GAMEPAD {
            bRightTrigger: 30,
            ..Default::default()
        };
        assert!(is_input_pressed(
            &right,
            Input::RightTrigger,
            30,
            7849,
            8689
        ));
        assert!(!is_input_pressed(
            &right,
            Input::LeftTrigger,
            30,
            7849,
            8689
        ));

        let edge = crate::win32::XINPUT_GAMEPAD {
            sThumbLX: 7849,
            ..Default::default()
        };
        assert!(!is_input_pressed(&edge, Input::LeftStick, 30, 7849, 8689));
        let past = crate::win32::XINPUT_GAMEPAD {
            sThumbLX: 7850,
            ..Default::default()
        };
        assert!(is_input_pressed(&past, Input::LeftStick, 30, 7849, 8689));
        let diagonal = crate::win32::XINPUT_GAMEPAD {
            sThumbLX: 5000,
            sThumbLY: 7000,
            ..Default::default()
        };
        assert!(is_input_pressed(
            &diagonal,
            Input::LeftStick,
            30,
            7849,
            8689
        ));

        let right_edge = crate::win32::XINPUT_GAMEPAD {
            sThumbRX: 8689,
            ..Default::default()
        };
        assert!(!is_input_pressed(
            &right_edge,
            Input::RightStick,
            30,
            7849,
            8689
        ));
        let right_past = crate::win32::XINPUT_GAMEPAD {
            sThumbRX: -8690,
            ..Default::default()
        };
        assert!(is_input_pressed(
            &right_past,
            Input::RightStick,
            30,
            7849,
            8689
        ));
    }

    #[test]
    fn recorded_egui_keys_map_to_windows_keys() {
        assert_eq!(key_from_egui(egui::Key::A), Some(Key::A));
        assert_eq!(key_from_egui(egui::Key::Z), Some(Key::Z));
        assert_eq!(key_from_egui(egui::Key::Num9), Some(Key::D9));
        assert_eq!(key_from_egui(egui::Key::F12), Some(Key::F12));
        assert_eq!(key_from_egui(egui::Key::ArrowLeft), Some(Key::Left));
        assert_eq!(key_from_egui(egui::Key::PageDown), Some(Key::PageDown));
        assert_eq!(
            key_from_egui(egui::Key::OpenBracket),
            Some(Key::OemOpenBrackets)
        );
        assert_eq!(key_from_egui(egui::Key::Backtick), Some(Key::Oemtilde));
        // The app only models F1–F12 and the editing keys, so these stay unbound.
        assert_eq!(key_from_egui(egui::Key::F13), None);
        assert_eq!(key_from_egui(egui::Key::Copy), None);
    }

    #[test]
    fn action_search_is_bilingual_and_respects_the_group_filter() {
        assert!(action_matches(
            ActionGroup::Mouse,
            "Left Click",
            "النقر الأيسر",
            None,
            "left"
        ));
        assert!(action_matches(
            ActionGroup::Mouse,
            "Left Click",
            "النقر الأيسر",
            None,
            "النقر"
        ));
        assert!(action_matches(
            ActionGroup::Typing,
            "Paste",
            "لصق",
            None,
            "PASTE"
        ));
        assert!(!action_matches(
            ActionGroup::Mouse,
            "Left Click",
            "النقر الأيسر",
            None,
            "scroll"
        ));
        assert!(!action_matches(
            ActionGroup::Mouse,
            "Left Click",
            "النقر الأيسر",
            Some(ActionGroup::Media),
            ""
        ));
        assert!(action_matches(
            ActionGroup::Mouse,
            "Left Click",
            "النقر الأيسر",
            Some(ActionGroup::Mouse),
            ""
        ));
    }

    #[test]
    fn the_live_canvases_paint_without_a_controller() {
        let live = Live {
            connected: false,
            enabled: false,
            battery: None,
            wired: false,
            pad: None,
            name: String::new(),
            profile: String::new(),
            mode: None,
            slot: 0,
        };
        let ctx = egui::Context::default();
        let mut clicked = None;
        let _ = ctx.run_ui(egui::RawInput::default(), |root_ui| {
            egui::CentralPanel::default().show_inside(root_ui, |ui| {
                clicked = blueprint_controller_canvas(ui, GuiLang::En, &live, 30, 7849, 8689);
                stick_curve_graph(
                    ui,
                    GuiLang::En,
                    &crate::config::MouseSettings::default(),
                    7849,
                    None,
                );
                assert!(!window_mode_diagram(ui, GuiLang::En, &live));
            });
        });
        assert!(clicked.is_none());
    }

    #[test]
    fn the_remove_button_wins_over_the_clickable_card() {
        // The card registers a click sense after its children, so egui would
        // otherwise pick the card as the top-most click target even when the
        // pointer is over the ✕. The card's click area is kept clear of the
        // button; clicking either region must produce exactly one action.
        for lang in [GuiLang::En, GuiLang::Ar] {
            let ctx = egui::Context::default();
            let card_rect = std::cell::Cell::new(egui::Rect::NOTHING);
            let outcome = std::cell::Cell::new((false, false));
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480.0, 160.0),
                )),
                ..Default::default()
            };

            let draw = |root_ui: &mut egui::Ui| {
                egui::CentralPanel::default().show_inside(root_ui, |ui| {
                    let (response, remove) = blueprint_callout_card(
                        ui,
                        &BlueprintCard {
                            lang,
                            input: Input::A,
                            badge: "A",
                            action: "Jump",
                            accent: C_INFO,
                            pressed: false,
                            removable: true,
                        },
                    );
                    card_rect.set(response.rect);
                    outcome.set((response.clicked(), remove));
                });
            };

            let _ = ctx.run_ui(input.clone(), draw);

            let rect = card_rect.get();
            let remove_pos = if lang == GuiLang::Ar {
                egui::pos2(rect.left() + 18.0, rect.center().y)
            } else {
                egui::pos2(rect.right() - 18.0, rect.center().y)
            };
            input.events = vec![
                egui::Event::PointerMoved(remove_pos),
                egui::Event::PointerButton {
                    pos: remove_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                },
                egui::Event::PointerButton {
                    pos: remove_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::default(),
                },
            ];
            let _ = ctx.run_ui(input.clone(), draw);
            assert_eq!(
                outcome.get(),
                (false, true),
                "clicking ✕ removes the shortcut instead of opening the editor ({lang:?})"
            );

            let body_pos = rect.center();
            input.events = vec![
                egui::Event::PointerMoved(body_pos),
                egui::Event::PointerButton {
                    pos: body_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                },
                egui::Event::PointerButton {
                    pos: body_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::default(),
                },
            ];
            let _ = ctx.run_ui(input, draw);
            assert_eq!(
                outcome.get(),
                (true, false),
                "clicking the card body opens the editor ({lang:?})"
            );
        }
    }

    #[test]
    fn action_studio_refuses_to_open_for_modifier_bindings() {
        let dir = std::env::temp_dir().join(format!("cc-modifier-guard-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let cfg = Config::default();
        cfg.save(&path).unwrap();
        let mut app = SettingsApp::new(
            Arc::new(Mutex::new(Engine::new(
                crate::win32::XInputApi::load().unwrap(),
                cfg,
            ))),
            path,
            None,
        );
        app.open_action_studio(Input::Back, None);
        assert_eq!(
            app.editing_binding, None,
            "Action Studio must never open for Action::Modifier bindings"
        );
        app.open_action_studio(Input::A, None);
        assert_eq!(app.editing_binding, Some((Input::A, None)));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn second_layer_bindings_use_the_back_modifier() {
        assert_eq!(layer_modifier(ButtonsLayerTab::Base), None);
        assert_eq!(
            layer_modifier(ButtonsLayerTab::SecondLayer),
            Some(Modifier::Back)
        );
        assert_eq!(layer_modifier(ButtonsLayerTab::WindowMode), None);
        assert_eq!(ButtonsLayerTab::ALL.len(), 3);
        assert_ne!(
            ButtonsLayerTab::Base.accent(),
            ButtonsLayerTab::SecondLayer.accent()
        );
        assert_ne!(
            ButtonsLayerTab::SecondLayer.accent(),
            ButtonsLayerTab::WindowMode.accent()
        );
    }
}

#[cfg(test)]
mod profile_persistence_regressions {
    use super::*;
    fn setup(label: &str) -> (SettingsApp, PathBuf) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("cc-profile-{label}-{stamp}"));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let config = Config::default();
        config.save(&path).unwrap();
        let engine = Engine::new(crate::win32::XInputApi::load().unwrap(), config);
        let mut app = SettingsApp::new(Arc::new(Mutex::new(engine)), path, None);
        app.profiles_dir = dir.join("profiles");
        (app, dir)
    }
    #[test]
    fn project_probe_failed_config_save_preserves_profile() {
        use std::os::windows::fs::OpenOptionsExt;
        let (mut app, dir) = setup("failure");
        let profile = crate::profiles::Profile::from_bindings(crate::bindings::default_profile());
        crate::profiles::save(&app.profiles_dir, "Mine", &profile).unwrap();
        app.refresh_profiles();
        app.activate_profile("Mine");
        let before = crate::profiles::load(&app.profiles_dir.join("Mine.json"))
            .unwrap()
            .bindings;
        app.working.bindings[0].action = Action::DoNothing;
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&app.config_path)
            .unwrap();
        let committed = app.commit();
        let after = crate::profiles::load(&app.profiles_dir.join("Mine.json"))
            .unwrap()
            .bindings;
        drop(held);
        std::fs::remove_dir_all(dir).unwrap();
        println!(
            "commit={committed}; profile changed despite failure={}",
            before != after
        );
        assert!(!committed);
        assert_eq!(after, before, "Failed save has already changed the profile");
    }
    #[test]
    fn saved_button_changes_survive_switching_away_and_back() {
        let (mut app, dir) = setup("edit");
        let profile = crate::profiles::Profile::from_bindings(crate::bindings::default_profile());
        crate::profiles::save(&app.profiles_dir, "Mine", &profile).unwrap();
        app.refresh_profiles();
        app.activate_profile("Mine");
        app.working.bindings[0].action = Action::DoNothing;
        assert!(app.commit());
        let expected = app.working.bindings.clone();
        app.activate_profile(crate::profiles::DEFAULT_NAME);
        app.activate_profile("Mine");
        assert_eq!(app.working.bindings, expected);
        assert_eq!(
            crate::profiles::load(&app.profiles_dir.join("Mine.json"))
                .unwrap()
                .bindings,
            expected
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn legacy_amgp_can_be_activated_and_then_edited() {
        let (mut app, dir) = setup("legacy");
        std::fs::create_dir_all(&app.profiles_dir).unwrap();
        std::fs::write(app.profiles_dir.join("Old.amgp"),r#"<gamecontroller><set index="1"><button index="1"><slot><mode>keyboard</mode><code>65</code></slot></button></set></gamecontroller>"#).unwrap();
        app.refresh_profiles();
        app.activate_profile("Old");
        assert_eq!(app.working.active_profile, "Old");
        assert!(app.profiles_dir.join("Old.json").exists());
        app.working.bindings[0].action = Action::DoNothing;
        assert!(app.commit());
        assert_eq!(
            crate::profiles::load(&app.profiles_dir.join("Old.json"))
                .unwrap()
                .bindings[0]
                .action,
            Action::DoNothing
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod profile_conflict_regressions {
    use super::*;
    fn setup(tag: &str) -> (SettingsApp, PathBuf) {
        let dir = std::env::temp_dir().join(format!("cc-conflict-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let cfg = Config::default();
        cfg.save(&path).unwrap();
        let mut app = SettingsApp::new(
            Arc::new(Mutex::new(Engine::new(
                crate::win32::XInputApi::load().unwrap(),
                cfg,
            ))),
            path,
            None,
        );
        app.profiles_dir = dir.join("profiles");
        (app, dir)
    }
    #[test]
    fn external_profile_switch_is_not_combined_with_stale_button_edits() {
        let (mut app, dir) = setup("switch");
        app.working.bindings[0].action = Action::DoNothing;
        let mut other = Config::try_load(&app.config_path).unwrap();
        other.active_profile = "Other".into();
        other.bindings = vec![PadBindingDef {
            input: Input::A,
            modifier: None,
            action: Action::Key {
                key: Key::Enter,
                repeat: false,
            },
        }];
        other.save(&app.config_path).unwrap();
        let before = std::fs::read(&app.config_path).unwrap();
        assert!(!app.commit());
        assert!(app.status_error);
        assert_eq!(std::fs::read(&app.config_path).unwrap(), before);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn competing_edits_to_same_profile_are_preserved() {
        let (mut app, dir) = setup("same");
        app.working.bindings[0].action = Action::DoNothing;
        let mut other = Config::try_load(&app.config_path).unwrap();
        other.bindings[1].action = Action::DoNothing;
        other.save(&app.config_path).unwrap();
        assert!(!app.commit());
        assert_eq!(Config::try_load(&app.config_path).unwrap(), other);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod page_flash_regressions {
    use super::*;
    fn diagnostic_text(shape: &egui::epaint::Shape, errors: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(text) => {
                let text = &text.galley.job.text;
                if text.contains("use of") && text.contains(" ID ") {
                    errors.push(text.clone());
                }
            }
            egui::epaint::Shape::Vec(shapes) => {
                for shape in shapes {
                    diagnostic_text(shape, errors);
                }
            }
            _ => {}
        }
    }
    #[test]
    fn switching_every_page_never_paints_id_clash_warnings() {
        let dir = std::env::temp_dir().join(format!("cc-page-flash-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = Config::default();
        let path = dir.join("config.json");
        cfg.save(&path).unwrap();
        let mut app = SettingsApp::new(
            Arc::new(Mutex::new(Engine::new(
                crate::win32::XInputApi::load().unwrap(),
                cfg,
            ))),
            path,
            None,
        );
        let ctx = egui::Context::default();
        apply_theme(&ctx);
        crate::vkeyboard::install_fonts(&ctx);
        ctx.options_mut(|opts| opts.warn_on_id_clash = true);
        let mut found = Vec::new();
        for lang in [GuiLang::Ar, GuiLang::En] {
            app.lang = lang;
            for page in SettingsPage::ALL {
                app.page = page;
                for frame in 0..3 {
                    let input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1000.0, 760.0),
                        )),
                        ..Default::default()
                    };
                    let output = ctx.run_ui(input, |ui| app.render_settings(ui));
                    let mut errors = Vec::new();
                    for clipped in &output.shapes {
                        diagnostic_text(&clipped.shape, &mut errors);
                    }
                    if !errors.is_empty() {
                        found.push(format!("{lang:?}/{page:?}/frame{frame}: {errors:?}"));
                    }
                }
            }
        }
        for page in SettingsPage::ALL {
            let rect = app
                .nav_test_rects
                .iter()
                .find(|(target, _)| *target == page)
                .unwrap()
                .1;
            for pressed in [None, Some(true), Some(false)] {
                let pos = rect.center();
                let mut events = vec![egui::Event::PointerMoved(pos)];
                if let Some(pressed) = pressed {
                    events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::default(),
                    });
                }
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 760.0),
                    )),
                    events,
                    ..Default::default()
                };
                let output = ctx.run_ui(input, |ui| app.render_settings(ui));
                let mut errors = Vec::new();
                for clipped in &output.shapes {
                    diagnostic_text(&clipped.shape, &mut errors);
                }
                if !errors.is_empty() {
                    found.push(format!("pointer {page:?}/{pressed:?}: {errors:?}"));
                }
            }
            assert_eq!(
                app.page, page,
                "Navigation click must select the intended page"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
        assert!(found.is_empty(), "{}", found.join("\n"));
    }

    #[test]
    fn all_pages_render_cleanly_at_narrow_and_ultrawide_widths() {
        let dir = std::env::temp_dir().join(format!("cc-gui-widths-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let config_path = dir.join("config.json");
        let engine = Arc::new(Mutex::new(Engine::new(
            crate::win32::XInputApi::load().unwrap(),
            Config::default(),
        )));
        let mut app = SettingsApp::new(engine, config_path, None);
        let ctx = egui::Context::default();
        ctx.options_mut(|options| options.warn_on_id_clash = true);

        let mut found = Vec::new();
        for width in [880.0_f32, 2200.0_f32] {
            for lang in [GuiLang::En, GuiLang::Ar] {
                app.lang = lang;
                for page in SettingsPage::ALL {
                    app.page = page;
                    let input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 900.0),
                        )),
                        ..Default::default()
                    };
                    let output = ctx.run_ui(input, |ui| app.render_settings(ui));
                    let mut errors = Vec::new();
                    for clipped in &output.shapes {
                        diagnostic_text(&clipped.shape, &mut errors);
                    }
                    if !errors.is_empty() {
                        found.push(format!("{width}px/{lang:?}/{page:?}: {errors:?}"));
                    }
                }
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
        assert!(found.is_empty(), "{}", found.join("\n"));
    }

    #[test]
    fn commit_blocks_save_while_hotkey_error_is_active() {
        let dir = std::env::temp_dir().join(format!("cc-gui-hotkey-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config_path = dir.join("config.json");
        let engine = Arc::new(Mutex::new(Engine::new(
            crate::win32::XInputApi::load().unwrap(),
            Config::default(),
        )));
        let mut app = SettingsApp::new(engine, config_path.clone(), None);
        app.working.osd_enabled = false;
        app.hotkey_text = "K".into();
        app.hotkey_error = true;
        assert!(
            !app.commit(),
            "commit must refuse to save while toggle hotkey input is invalid"
        );
        assert!(app.status_error);
        assert!(
            !config_path.exists(),
            "blocked commit must not write config.json"
        );

        app.hotkey_text = "Ctrl+Alt+F8".into();
        app.hotkey_error = false;
        app.working.toggle_hotkey = "Ctrl+Alt+F8".into();
        assert!(app.commit(), "valid hotkey must allow saving");
        let saved = Config::try_load(&config_path).unwrap();
        assert_eq!(saved.toggle_hotkey, "Ctrl+Alt+F8");
        assert!(!saved.osd_enabled);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn action_studio_lb_and_rb_show_window_mode_note_in_both_languages() {
        let dir = std::env::temp_dir().join(format!("cc-gui-lbrb-note-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config_path = dir.join("config.json");
        let engine = Arc::new(Mutex::new(Engine::new(
            crate::win32::XInputApi::load().unwrap(),
            Config::default(),
        )));
        let mut app = SettingsApp::new(engine, config_path, None);
        app.working.altsnap.enabled = true;
        app.page = SettingsPage::Buttons;
        app.open_action_studio(Input::LeftShoulder, None);

        let ctx = egui::Context::default();
        for lang in [GuiLang::En, GuiLang::Ar] {
            app.lang = lang;
            let mut texts = Vec::new();
            let mut errors = Vec::new();
            // egui::Window sizes itself on frame 1 and paints on frame 2.
            for _ in 0..2 {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 760.0),
                    )),
                    ..Default::default()
                };
                let output = ctx.run_ui(input, |ui| {
                    app.action_studio(ui.ctx());
                });
                texts.clear();
                errors.clear();
                for clipped in &output.shapes {
                    diagnostic_text(&clipped.shape, &mut errors);
                    if let egui::epaint::Shape::Text(t) = &clipped.shape {
                        texts.push(t.galley.text().to_string());
                    }
                }
            }
            assert!(errors.is_empty(), "{lang:?}: {errors:?}");
            assert!(
                texts.join(" ").contains("LB + RB"),
                "expected LB + RB note in Action Studio for {lang:?}; saw {texts:?}"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rebinding_modifier_to_l3_renders_start_option_on_second_layer() {
        let dir = std::env::temp_dir().join(format!("cc-gui-l3-start-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config_path = dir.join("config.json");
        let mut cfg = Config::default();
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
        let engine = Arc::new(Mutex::new(Engine::new(
            crate::win32::XInputApi::load().unwrap(),
            cfg,
        )));
        let mut app = SettingsApp::new(engine, config_path, None);
        app.page = SettingsPage::Buttons;
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 2000.0),
            )),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| app.page_buttons_compact(ui));
        let mut texts = Vec::new();
        for clipped in &output.shapes {
            if let egui::epaint::Shape::Text(t) = &clipped.shape {
                texts.push(t.galley.text().to_string());
            }
        }
        assert!(
            texts.iter().any(|s| s.contains("L3 + Start")),
            "expected L3 + Start row when modifier is rebound to L3; saw {texts:?}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn relative_luminance(c: egui::Color32) -> f64 {
        let lin = |ch: u8| {
            let s = ch as f64 / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    }

    fn contrast_ratio(a: egui::Color32, b: egui::Color32) -> f64 {
        let la = relative_luminance(a);
        let lb = relative_luminance(b);
        let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn theme_palette_meets_wcag_contrast_ratios() {
        for (name, bg) in [
            ("C_BG", C_BG),
            ("C_SIDEBAR", C_SIDEBAR),
            ("C_CARD", C_CARD),
            ("C_CARD_ELEVATED", C_CARD_ELEVATED),
        ] {
            let text_cr = contrast_ratio(C_TEXT, bg);
            assert!(
                text_cr >= 7.0,
                "C_TEXT on {name} contrast {text_cr:.2} < 7.0 (AAA)"
            );
            let dim_cr = contrast_ratio(C_DIM, bg);
            assert!(
                dim_cr >= 4.5,
                "C_DIM on {name} contrast {dim_cr:.2} < 4.5 (AA)"
            );
        }
        let accent_btn_cr = contrast_ratio(C_ON_ACCENT, C_ACCENT);
        assert!(
            accent_btn_cr >= 7.0,
            "C_ON_ACCENT on C_ACCENT contrast {accent_btn_cr:.2} < 7.0 (AAA)"
        );
        for (name, fg) in [
            ("C_ACCENT", C_ACCENT),
            ("C_GOOD", C_GOOD),
            ("C_WARN", C_WARN),
            ("C_BAD", C_BAD),
            ("C_INFO", C_INFO),
            ("C_WINDOW", C_WINDOW),
        ] {
            let cr = contrast_ratio(fg, C_CARD);
            assert!(cr >= 4.5, "{name} on C_CARD contrast {cr:.2} < 4.5 (AA)");
        }
    }

    #[test]
    fn sidebar_nav_rects_never_overlap_and_mirror_cleanly_in_rtl() {
        let dir = std::env::temp_dir().join(format!("cc-gui-nav-geom-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config_path = dir.join("config.json");
        let engine = Arc::new(Mutex::new(Engine::new(
            crate::win32::XInputApi::load().unwrap(),
            Config::default(),
        )));
        let mut app = SettingsApp::new(engine, config_path, None);
        let ctx = egui::Context::default();
        for lang in [GuiLang::En, GuiLang::Ar] {
            app.lang = lang;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 760.0),
                )),
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| app.render_settings(ui));
            assert_eq!(app.nav_test_rects.len(), SettingsPage::ALL.len());
            for (i, (p1, r1)) in app.nav_test_rects.iter().enumerate() {
                assert!(
                    r1.height() >= 32.0,
                    "{lang:?} {p1:?} nav target too short: {}",
                    r1.height()
                );
                if lang == GuiLang::En {
                    assert!(r1.left() < 260.0, "LTR nav {p1:?} must sit on left: {r1:?}");
                } else {
                    assert!(
                        r1.right() > 740.0,
                        "RTL nav {p1:?} must mirror to right: {r1:?}"
                    );
                }
                for (p2, r2) in &app.nav_test_rects[i + 1..] {
                    assert!(
                        !r1.intersects(*r2),
                        "{lang:?} nav rects overlap: {p1:?} {r1:?} vs {p2:?} {r2:?}"
                    );
                }
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
