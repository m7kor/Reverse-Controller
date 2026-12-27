//! Platform unit and regression suites.

use super::*;

#[cfg(test)]
mod hotkey_tests {
    use super::*;

    #[cfg(feature = "gui")]
    #[test]
    fn logical_points_convert_to_pixels_without_moving_anything_at_96_dpi() {
        // At 96 DPI the two units are the same, so nothing moves.
        assert_eq!(to_physical(0, 1.0), 0);
        assert_eq!(to_physical(100, 1.0), 100);
        assert_eq!(to_physical(1920, 1.0), 1920);
        assert_eq!(to_physical(-4000, 1.0), -4000);
        // On a denser display the same layout covers more pixels.
        assert_eq!(to_physical(100, 1.5), 150);
        assert_eq!(to_physical(100, 2.0), 200);
    }

    #[test]
    fn the_language_switch_picks_an_installed_layout() {
        // HKL low word holds the LANGID: 0x0401 = Arabic (Saudi Arabia),
        // 0x0409 = English (United States), 0x040C = French (France).
        let installed = [0x0409usize, 0x040C, 0x0401];
        assert_eq!(pick_input_language(&installed, true), Some(0x0401));
        assert_eq!(
            pick_input_language(&installed, false),
            Some(0x0409),
            "English wins over another non-Arabic layout"
        );
        // Without English, any non-Arabic layout is better than staying in
        // Arabic when the user asked for the other direction.
        assert_eq!(pick_input_language(&[0x0401, 0x040C], false), Some(0x040C));
        // Nothing to switch to: the caller must not send Win+Space blindly.
        assert_eq!(pick_input_language(&[0x0401], false), None);
        assert_eq!(pick_input_language(&[0x0409], true), None);
        assert_eq!(pick_input_language(&[], true), None);
    }

    #[test]
    fn the_overlay_zoom_stays_in_a_drawable_range() {
        // The settings slider offers 50-300%, and the config validator accepts
        // exactly that; a hand-edited config may still carry anything, because
        // scaling a window by 0 or by infinity is not a window.
        assert_eq!(clamp_zoom(1.0), 1.0);
        assert_eq!(
            clamp_zoom(crate::config::KB_SCALE_MIN),
            crate::config::KB_SCALE_MIN
        );
        assert_eq!(
            clamp_zoom(crate::config::KB_SCALE_MAX),
            crate::config::KB_SCALE_MAX
        );
        assert_eq!(clamp_zoom(0.0), 0.5);
        assert_eq!(clamp_zoom(-2.0), 0.5);
        assert_eq!(clamp_zoom(9.0), 3.0);
        assert_eq!(clamp_zoom(f32::NAN), 1.0);
        assert_eq!(clamp_zoom(f32::INFINITY), 1.0);
    }

    #[test]
    fn the_gamepad_navigation_backup_survives_a_round_trip() {
        // A value that was there is written back unchanged.
        assert_eq!(
            decode_nav_backup(&encode_nav_backup(NavBackup::Value(1))),
            Ok(NavBackup::Value(1))
        );
        assert_eq!(
            decode_nav_backup(&encode_nav_backup(NavBackup::Value(0))),
            Ok(NavBackup::Value(0))
        );
        // A value that was not there is remembered as "not there", so the
        // restore removes it again instead of leaving a 0 behind.
        assert_eq!(
            decode_nav_backup(&encode_nav_backup(NavBackup::Absent)),
            Ok(NavBackup::Absent)
        );
        assert_eq!(encode_nav_backup(NavBackup::Absent), "");
        // Corruption must not be misinterpreted as an absent original value.
        assert!(decode_nav_backup("not a number").is_err());
    }

    #[test]
    #[ignore = "writes a scratch registry key; opt-in integration test"]
    fn the_registry_helpers_round_trip() {
        // A scratch key, so the real settings are never touched.
        let key = "Software\\ControllerCompanionRust\\Tests";
        let _ = reg_delete_value(key, "Value");

        assert!(reg_write_dword(key, "Value", 7));
        assert_eq!(reg_read_dword(key, "Value"), Some(7));
        assert!(reg_delete_value(key, "Value"));
        assert_eq!(reg_read_dword(key, "Value"), None);

        assert!(reg_write_string(key, "Text", "hello"));
        assert_eq!(reg_read_string(key, "Text").as_deref(), Some("hello"));
        assert!(reg_delete_value(key, "Text"));
        assert_eq!(reg_read_string(key, "Text"), None);
    }
    #[test]
    fn next_monitor_wraps_and_needs_two_screens() {
        let one = [(0, 0, 1920, 1040)];
        assert_eq!(next_monitor_area(&one, 10, 10), None);
        let two = [(-1280, 0, 1280, 984), (0, 0, 1920, 1040)];
        assert_eq!(next_monitor_area(&two, 100, 100), Some(two[0]));
        assert_eq!(next_monitor_area(&two, -100, 100), Some(two[1]));
        // A point between screens starts from the first one.
        assert_eq!(next_monitor_area(&two, 5000, 5000), Some(two[1]));
    }

    #[test]
    fn task_switcher_detection_recognizes_explorer_hosted_switchers() {
        assert!(is_task_switcher_window(
            Some("explorer.exe"),
            "MultitaskingViewFrame",
            ""
        ));
        assert!(is_task_switcher_window(
            Some("Explorer.EXE"),
            "TaskSwitcherWnd",
            ""
        ));
        assert!(is_task_switcher_window(
            Some("explorer.exe"),
            "XamlExplorerHostIslandWindow",
            "Task Switching"
        ));
        assert!(!is_task_switcher_window(
            Some("explorer.exe"),
            "CabinetWClass",
            "Downloads"
        ));
        assert!(!is_task_switcher_window(
            Some("explorer.exe"),
            "Shell_TrayWnd",
            ""
        ));
        assert!(!is_task_switcher_window(
            Some("StartMenuExperienceHost.exe"),
            "Windows.UI.Core.CoreWindow",
            "Task View"
        ));
    }

    #[test]
    fn shell_open_target_guard_rejects_explorer_switches_and_empty_targets() {
        assert!(safe_shell_open_target(
            "https://github.com/m7kor/Reverse-Controller"
        ));
        assert!(safe_shell_open_target(
            r"C:\Users\KH\AppData\Roaming\ReverseController\doctor.txt"
        ));
        assert!(!safe_shell_open_target(""));
        assert!(!safe_shell_open_target("   "));
        assert!(!safe_shell_open_target("/select,C:\\Windows\\notepad.exe"));
        assert!(!safe_shell_open_target("-foo"));
        assert!(!safe_shell_open_target(",bar"));
        assert!(!safe_shell_open_target("https://example.com\0evil"));
        let explorer = explorer_exe_path().expect("Windows directory has explorer.exe");
        assert!(explorer.is_absolute());
        assert!(explorer
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("explorer.exe")));
    }

    #[test]
    fn command_line_quotes_paths_with_spaces_and_escapes_quotes() {
        let args = vec![
            "--config".to_string(),
            r"C:\My Settings\config.json".to_string(),
            "plain".to_string(),
            r#"say "hi""#.to_string(),
            r"C:\dir with space\".to_string(),
        ];
        assert_eq!(
            join_command_line(&args),
            r#"--config "C:\My Settings\config.json" plain "say \"hi\"" "C:\dir with space\\""#
        );
        assert_eq!(join_command_line(&[String::new()]), r#""""#);
    }

    #[test]
    fn chords_round_trip_through_the_packed_word() {
        for (mods, vk) in [
            (0u32, 'A' as u32),
            (MOD_CONTROL, 'K' as u32),
            (MOD_CONTROL | MOD_SHIFT, 'S' as u32),
            (MOD_MENU, 0x73), // F4
            (MOD_WIN, 0x09),  // Tab
        ] {
            let packed = pack_hotkey(mods, vk);
            assert_eq!((packed >> 32) as u32, mods, "modifiers lost for {mods:#x}");
            assert_eq!((packed & 0xFFFF_FFFF) as u32, vk, "vk lost for {vk:#x}");
        }
    }

    #[test]
    fn distinct_chords_do_not_collide() {
        // The packing puts modifiers in the high word and the key in the low
        // one; without that split Ctrl+K and plain K would be indistinguishable.
        assert_ne!(
            pack_hotkey(0, 'K' as u32),
            pack_hotkey(MOD_CONTROL, 'K' as u32)
        );
        assert_ne!(
            pack_hotkey(MOD_CONTROL, 'K' as u32),
            pack_hotkey(MOD_CONTROL | MOD_SHIFT, 'K' as u32)
        );
    }

    #[test]
    fn modifier_flags_are_distinct_and_non_overlapping() {
        // The VK codes overlap bitwise (0x10 & 0x11 != 0); the flags must not,
        // or Ctrl+Shift+K would be indistinguishable from Ctrl+K.
        let all = [MOD_SHIFT, MOD_CONTROL, MOD_MENU, MOD_WIN];
        for (i, a) in all.iter().enumerate() {
            for b in all.iter().skip(i + 1) {
                assert_eq!(a & b, 0, "modifier flags must not overlap: {a:#x} {b:#x}");
            }
        }
        // And every combination must be distinct.
        let combos: Vec<u32> = (0..16u32)
            .map(|i| {
                all.iter()
                    .enumerate()
                    .filter(|(b, _)| i & (1 << b) != 0)
                    .fold(0, |acc, (_, f)| acc | f)
            })
            .collect();
        let mut sorted = combos.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), combos.len(), "modifier combinations collided");
    }

    #[test]
    fn the_hotkey_edge_is_consumed_once() {
        // `take_hotkey` must be an edge, not a level: without the swap a single
        // press would toggle the engine on and then off again.
        HOTKEY_FIRED.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(take_hotkey(), "first read must report the press");
        assert!(!take_hotkey(), "second read must report nothing");
    }

    #[cfg(feature = "gui")]
    #[test]
    fn text_click_defers_consumption_while_lbutton_down() {
        use std::sync::atomic::Ordering;
        // Holding left button must defer classification until button is released
        CONTROLLER_LBUTTON_DOWN.store(true, Ordering::SeqCst);
        assert!(
            !take_text_click(),
            "must not consume text click while button is held"
        );
        CONTROLLER_LBUTTON_DOWN.store(false, Ordering::SeqCst);
    }

    #[cfg(feature = "gui")]
    #[test]
    fn drag_cancels_text_click() {
        use std::sync::atomic::Ordering;
        IS_DRAGGING.store(true, Ordering::SeqCst);
        CONTROLLER_LBUTTON_DOWN.store(false, Ordering::SeqCst);
        classify_pending_click();
        assert!(!take_text_click(), "dragging must suppress text click");
        IS_DRAGGING.store(false, Ordering::SeqCst);
    }

    #[cfg(feature = "gui")]
    #[test]
    fn uia_text_check_smoke_test() {
        com_init_thread();
        let pt = POINT { x: 100, y: 100 };
        let _ = check_uia_text(pt);
    }

    #[cfg(feature = "gui")]
    #[test]
    fn test_point_is_text_field_ibeam_fallback() {
        assert!(!point_is_text_field(POINT { x: -9999, y: -9999 }, false));
    }
}

#[cfg(test)]
mod logon_tests {
    use super::*;

    #[test]
    fn the_logon_plan_never_gives_a_writable_path_elevation() {
        assert_eq!(logon_plan(true, true, false, false), LogonPlan::Run);
        assert_eq!(logon_plan(true, false, false, false), LogonPlan::Run);
    }

    #[test]
    fn an_unelevated_installed_copy_does_not_add_a_second_entry() {
        // A Run entry next to an existing task is the logon race.
        assert_eq!(logon_plan(true, false, true, true), LogonPlan::KeepTask);
        assert_eq!(logon_plan(true, true, true, false), LogonPlan::Task);
    }

    #[test]
    fn an_unelevated_copy_with_no_task_falls_back_to_the_run_entry() {
        assert_eq!(logon_plan(true, false, true, false), LogonPlan::Run);
    }

    #[test]
    fn disabling_autostart_removes_both_entries() {
        assert_eq!(logon_plan(false, true, true, true), LogonPlan::Remove);
        assert_eq!(logon_plan(false, false, false, false), LogonPlan::Remove);
    }
}

#[cfg(test)]
mod accessibility_abi_regressions {
    #[test]
    fn sdk_variant_has_full_x64_storage_and_managed_values() {
        use windows::core::VARIANT;
        assert_eq!(std::mem::size_of::<VARIANT>(), 24);
        assert_eq!(std::mem::align_of::<VARIANT>(), 8);
        let role = VARIANT::from(42i32);
        let state = VARIANT::from(0x40i32);
        assert_eq!(i32::try_from(&role).unwrap(), 42);
        assert_eq!(i32::try_from(&state).unwrap(), 0x40);
    }
}
