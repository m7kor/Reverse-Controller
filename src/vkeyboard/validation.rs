//! Tests of keyboard layout, input behavior and native overlay lifecycles.

use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn hidden_overlay_does_not_start_renderer_until_woken_by_a_show() {
        let visible = Arc::new(AtomicBool::new(false));
        let running = Arc::new(AtomicBool::new(true));
        let flag = visible.clone();
        let run = running.clone();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            ready_tx.send(()).unwrap();
            wait_for_first_show(&flag, &run)
        });
        ready_rx.recv().unwrap();
        assert!(
            !worker.is_finished(),
            "initially hidden overlay must not initialize the renderer"
        );
        visible.store(true, Ordering::SeqCst);
        worker.thread().unpark();
        assert!(
            worker.join().unwrap(),
            "the first show must wake the worker"
        );
    }

    #[test]
    fn hidden_overlay_can_shutdown_without_initializing_renderer() {
        let visible = Arc::new(AtomicBool::new(false));
        let running = Arc::new(AtomicBool::new(true));
        let flag = visible.clone();
        let run = running.clone();
        let worker = std::thread::spawn(move || wait_for_first_show(&flag, &run));
        running.store(false, Ordering::Relaxed);
        worker.thread().unpark();
        assert!(
            !worker.join().unwrap(),
            "shutdown before first show must not initialize the renderer"
        );
    }

    /// Explicit opt-in: opens a real, short-lived keyboard window on the
    /// interactive desktop. It must not run in unattended test suites.
    #[test]
    #[ignore = "native interactive-desktop smoke test: briefly displays the keyboard"]
    fn deferred_keyboard_first_show_then_hide_is_native_and_clean() {
        #[link(name = "user32")]
        extern "system" {
            fn IsWindowVisible(hwnd: *mut std::ffi::c_void) -> i32;
        }

        let running = Arc::new(AtomicBool::new(true));
        let (flag, worker) = spawn(
            Arc::new(Mutex::new(VkNav::default())),
            crate::config::KeyboardPrefs::default(),
            false,
            false,
            running.clone(),
        );

        let outcome = (|| -> Result<(), &'static str> {
            std::thread::sleep(Duration::from_millis(250));
            if platform::overlay_hwnd() != 0 {
                return Err("hidden startup unexpectedly created a native overlay");
            }
            show_keyboard(&flag);

            let start = Instant::now();
            let hwnd = loop {
                let hwnd = platform::overlay_hwnd();
                if hwnd != 0 && unsafe { IsWindowVisible(hwnd as *mut _) } != 0 {
                    break hwnd;
                }
                if start.elapsed() > Duration::from_secs(15) {
                    return Err("first keyboard show failed to create a visible owned HWND");
                }
                std::thread::sleep(Duration::from_millis(50));
            };

            hide_keyboard(&flag);
            let start = Instant::now();
            while unsafe { IsWindowVisible(hwnd as *mut _) } != 0 {
                if start.elapsed() > Duration::from_secs(5) {
                    return Err("keyboard remained visible after hide");
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Ok(())
        })();

        // Even on failure, close the real window through the app's own
        // shutdown path. Never strand a temporary topmost overlay.
        running.store(false, Ordering::Relaxed);
        request_vkeyboard_shutdown();
        worker.join().expect("the native overlay worker panicked");
        assert!(outcome.is_ok(), "{outcome:?}");
    }

    /// Native stress: exercise the already initialized GUI thread repeatedly
    /// without injecting a single key or moving any other application's HWND.
    /// Disabled in regular CI because it temporarily shows a topmost overlay.
    #[test]
    #[ignore = "interactive native stress test: repeatedly shows a real overlay window"]
    fn repeated_native_show_hide_remains_owned_and_hidden_after_each_cycle() {
        #[link(name = "user32")]
        extern "system" {
            fn IsWindowVisible(hwnd: *mut std::ffi::c_void) -> i32;
        }
        #[link(name = "dwmapi")]
        extern "system" {
            fn DwmGetWindowAttribute(
                hwnd: *mut std::ffi::c_void,
                attribute: u32,
                value: *mut std::ffi::c_void,
                len: u32,
            ) -> i32;
        }

        fn native_visible(hwnd: usize) -> bool {
            unsafe { IsWindowVisible(hwnd as *mut _) != 0 }
        }

        fn compositor_cloaked(hwnd: usize) -> Option<bool> {
            let mut state = 0u32;
            // DWMWA_CLOAKED (14) exposes DWM's actual compositor state.
            let rc = unsafe {
                DwmGetWindowAttribute(
                    hwnd as *mut _,
                    14,
                    &mut state as *mut _ as *mut std::ffi::c_void,
                    std::mem::size_of::<u32>() as u32,
                )
            };
            (rc >= 0).then_some(state != 0)
        }

        let running = Arc::new(AtomicBool::new(true));
        let (flag, worker) = spawn(
            Arc::new(Mutex::new(VkNav::default())),
            crate::config::KeyboardPrefs::default(),
            false,
            false,
            running.clone(),
        );
        let outcome = (|| -> Result<(), String> {
            let mut native_hwnd = 0;
            for cycle in 0..60 {
                show_keyboard(&flag);
                let started = Instant::now();
                let hwnd = loop {
                    let hwnd = platform::overlay_hwnd();
                    if hwnd != 0 && native_visible(hwnd) && compositor_cloaked(hwnd) == Some(false)
                    {
                        break hwnd;
                    }
                    if started.elapsed() > Duration::from_secs(12) {
                        return Err(format!(
                            "cycle {cycle}: native keyboard did not become visible/uncloaked"
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(20));
                };
                if native_hwnd != 0 && hwnd != native_hwnd {
                    return Err(format!(
                        "cycle {cycle}: overlay HWND was unexpectedly recreated"
                    ));
                }
                native_hwnd = hwnd;

                hide_keyboard(&flag);
                let started = Instant::now();
                while native_visible(hwnd) || compositor_cloaked(hwnd) != Some(true) {
                    if started.elapsed() > Duration::from_secs(5) {
                        return Err(format!(
                            "cycle {cycle}: ghost window remained visible or uncloaked"
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                if cycle % 20 == 19 {
                    println!(
                        "native overlay cycle {}/60: hidden and compositor-cloaked",
                        cycle + 1
                    );
                }
            }
            Ok(())
        })();
        running.store(false, Ordering::Relaxed);
        let shutdown_at = Instant::now();
        request_vkeyboard_shutdown();
        worker
            .join()
            .expect("overlay worker panicked during native stress");
        assert!(
            shutdown_at.elapsed() < Duration::from_secs(5),
            "hidden keyboard must exit promptly after native WM_CLOSE"
        );
        assert!(outcome.is_ok(), "{outcome:?}");
    }

    #[test]
    fn a_drag_moves_the_keyboard_by_the_pointer_delta() {
        // Everything is in physical pixels. A 10-pixel pointer move may only
        // move the window 10 pixels. The earlier code mixed in the display
        // scale, so on a scaled display the window jumped by its own origin on
        // the first frame and then ran away from the pointer.
        let anchor = DragAnchor {
            cursor: (140.0, 300.0),
            origin: (100.0, 600.0),
        };
        assert_eq!(
            dragged_origin(anchor, (150.0, 290.0), (0.0, 0.0), (1530.0, 1000.0)),
            (110, 590)
        );
        // It cannot leave the monitor's work area.
        assert_eq!(
            dragged_origin(anchor, (-500.0, -800.0), (0.0, 0.0), (1530.0, 1000.0)),
            (0, 0)
        );
        assert_eq!(
            dragged_origin(anchor, (9000.0, 9000.0), (0.0, 0.0), (1530.0, 1000.0)),
            (1530, 1000)
        );
    }

    #[test]
    fn repositioning_is_time_based_and_ignores_a_resting_stick() {
        let zone = 4000.0;
        // Inside the dead zone the window must not creep.
        assert_eq!(reposition_delta(2000.0, -2500.0, zone, 0.016), (0.0, 0.0));
        assert_eq!(reposition_delta(0.0, 0.0, zone, 0.016), (0.0, 0.0));

        // The distance covered in a second must not depend on the frame rate:
        // one second of 100 Hz frames and one second of 50 Hz frames end at
        // the same place.
        let fast: f32 = (0..100)
            .map(|_| reposition_delta(32767.0, 0.0, zone, 0.01).0)
            .sum();
        let slow: f32 = (0..50)
            .map(|_| reposition_delta(32767.0, 0.0, zone, 0.02).0)
            .sum();
        assert!(
            (fast - slow).abs() < 1.0,
            "frame rate changed the speed: {fast} vs {slow}"
        );
        assert!(
            (fast - 900.0).abs() < 5.0,
            "full push should be ~900 points/s, got {fast}"
        );

        // A long stall must not teleport the keyboard across the screen.
        assert_eq!(
            reposition_delta(32767.0, 0.0, zone, 2.0),
            reposition_delta(32767.0, 0.0, zone, 0.05)
        );
        assert_eq!(reposition_delta(32767.0, 0.0, zone, 0.0), (0.0, 0.0));

        // XInput Y grows upwards, screen Y grows downwards: pushing up moves
        // the window towards the top (negative logical Y).
        assert!(reposition_delta(0.0, 20000.0, zone, 0.016).1 < 0.0);

        // The push that starts the keyboard moving is the configured one, so
        // it matches moving a window rather than starting at half of it.
        assert_eq!(reposition_delta(5000.0, 0.0, 8689.0, 0.016), (0.0, 0.0));
        assert!(reposition_delta(9000.0, 0.0, 8689.0, 0.016).0 > 0.0);
    }

    #[test]
    fn toolbar_columns_match_the_actions_the_controller_runs() {
        // The painter and the controller build the same list; a mismatch here
        // means the highlighted button and the executed button differ.
        for (buffer, word) in [("", ""), ("hel", "hel"), ("hello ", ""), ("مرحبا", "مرحبا")]
        {
            for lang in [Lang::En, Lang::Ar] {
                let (has_clear, items) = action_items(buffer, word, lang);
                let mut app = VKbdApp::new(
                    Arc::new(AtomicBool::new(false)),
                    Arc::new(Mutex::new(VkNav::default())),
                    lang,
                    false,
                    crate::config::KeyboardPrefs::default(),
                    Arc::new(AtomicBool::new(true)),
                );
                // These tests never paint, so setting the fields directly is
                // enough to reproduce the toolbar state.
                app.typed_buffer = buffer.to_string();
                app.typed_word = word.to_string();
                let offset = usize::from(has_clear);
                if has_clear {
                    assert_eq!(app.get_toolbar_actions().first(), Some(&Act::ClearTyped));
                }
                for (i, item) in items.iter().enumerate() {
                    assert_eq!(
                        app.get_toolbar_actions().get(offset + i),
                        Some(&item.act),
                        "column {} does not match the painted action {item:?}",
                        offset + i
                    );
                }
            }
        }
    }

    #[test]
    fn arabic_prediction_context_handles_ligatures_marks_and_punctuation() {
        assert_eq!(trailing_word("مرحبا لا"), "لا");
        assert_eq!(trailing_word("كَتَبَ"), "كَتَبَ");
        assert_eq!(trailing_word("مرحبا،"), "");
        assert_eq!(trailing_word("مرحبا؟"), "");
        assert_eq!(trailing_word("hello wor"), "wor");
        assert_eq!(trailing_word("hello "), "");
        let mut text = "hello ".to_string();
        text.pop();
        assert_eq!(trailing_word(&text), "hello");
    }

    #[test]
    fn the_window_is_the_layout_plus_its_padding() {
        // The window is created and clamped against `BASE` before the first
        // frame draws, and the Abc layer is what opens first, so the default
        // layout must match it exactly or the window visibly resizes on open.
        // Key widths are fractions of a pixel, so allow the rounding the
        // drawing code also sees. Both languages now use the same canvas.
        for layer in [Layer::Abc, Layer::Num, Layer::Edit] {
            let (w, h) = layout_px(&build_layout(Lang::En, layer));
            let (w, h) = (w + PAD * 2.0, h + PAD * 2.0);
            assert!(
                w <= BASE_W + 0.1 && h <= BASE_H + 0.1,
                "English {layer:?} is {w}x{h}, larger than {BASE_W}x{BASE_H}"
            );
            if layer == Layer::Abc {
                assert!(
                    (w - BASE_W).abs() < 0.1,
                    "width {w} does not match {BASE_W}"
                );
                assert!(
                    (h - BASE_H).abs() < 0.1,
                    "height {h} does not match {BASE_H}"
                );
            }
        }
    }

    #[test]
    fn editing_layout_exposes_tools_in_both_languages_and_fits() {
        for lang in [Lang::En, Lang::Ar] {
            let rows = build_layout(lang, Layer::Edit);
            assert_eq!(rows.len(), 5);
            let actions: Vec<_> = rows.iter().flatten().map(|key| key.act).collect();
            for act in [
                Act::Copy,
                Act::Paste,
                Act::Cut,
                Act::Undo,
                Act::Redo,
                Act::DeleteWord,
                Act::SelectAll,
                Act::EditTools,
            ] {
                assert!(actions.contains(&act), "missing {act:?}");
            }
            let (width, height) = layout_px(&rows);
            assert!(width <= BASE_W && height <= BASE_H);
            let sizes = layout::widths(&rows);
            assert!(sizes.iter().all(|size| (*size - sizes[0]).abs() < 0.001));
            assert!(!repeatable(Act::DeleteWord));
        }
    }

    #[test]
    fn switching_target_discards_old_predictions_and_preview() {
        let mut app = VKbdApp::new(
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(VkNav::default())),
            Lang::En,
            false,
            crate::config::KeyboardPrefs::default(),
            Arc::new(AtomicBool::new(true)),
        );
        app.typing_target = 10;
        app.typed_word = "hel".into();
        app.typed_buffer = "hel".into();
        app.sync_typing_target(10);
        assert_eq!(app.typed_word, "hel");
        app.sync_typing_target(11);
        assert!(app.typed_word.is_empty());
        assert!(app.typed_buffer.is_empty());
        app.execute_action(Act::EditTools);
        assert_eq!(app.layer, Layer::Edit);
        app.execute_action(Act::EditTools);
        assert_eq!(app.layer, Layer::Abc);
    }

    const ALL: [(Lang, Layer); 4] = [
        (Lang::En, Layer::Abc),
        (Lang::En, Layer::Num),
        (Lang::Ar, Layer::Abc),
        (Lang::Ar, Layer::Num),
    ];

    #[test]
    fn every_row_has_the_same_width() {
        for (lang, layer) in ALL {
            let rows = build_layout(lang, layer);
            let w = layout::widths(&rows);
            let first = w[0];
            for x in w {
                assert!(
                    (x - first).abs() < 0.001,
                    "{lang:?}/{layer:?}: row width {x} != {first}"
                );
            }
        }
    }

    #[test]
    fn every_row_has_the_same_pixel_width() {
        for (lang, layer) in ALL {
            let rows = build_layout(lang, layer);
            let first = row_px(&rows[0]);
            for r in &rows {
                assert!(
                    (row_px(r) - first).abs() < 0.01,
                    "{lang:?}/{layer:?} px width mismatch"
                );
            }
            assert!((layout_px(&rows).0 - first).abs() < 0.01);
        }
    }

    #[test]
    fn the_features_the_controller_cannot_reach_still_have_a_key() {
        // The cheat sheet and the AltGr latch are no longer fed straight
        // from the controller — every button is spoken for. They are still
        // reachable through the key grid, so the keys that do them have to
        // stay on the layout.
        let editing = layout::editing_layer(Lang::En);
        assert!(
            editing
                .iter()
                .flatten()
                .any(|k| matches!(k.act, Act::Hints)),
            "the editing layer must keep a key that shows the cheat sheet"
        );
        let bottom = layout::bottom_row(Lang::En, false);
        assert!(
            bottom.iter().any(|k| matches!(k.act, Act::AltGr)),
            "the bottom row must keep a key that latches AltGr"
        );
    }

    #[test]
    fn layout_has_five_rows_and_no_empty_keys() {
        for (lang, layer) in ALL {
            let rows = build_layout(lang, layer);
            assert_eq!(rows.len(), 5, "{lang:?}/{layer:?} should have 5 rows");
            for (ri, row) in rows.iter().enumerate() {
                assert!(!row.is_empty(), "{lang:?} row {ri} is empty");
                for k in row {
                    assert!(k.w > 0.0, "{lang:?} row {ri} has a zero-width key");
                }
            }
        }
    }

    /// The Windows Arabic (101) layout as (letter, physical key) pairs.
    ///
    /// This is the spec the virtual keyboard has to match: every Arabic
    /// letter sits on one specific physical key, and the small corner hint
    /// drawn on each key shows that key. Asserting the whole table keeps the
    /// layout honest — an earlier version had ذ at the head of row 4, which
    /// pushed every other row-4 letter one key to the left and left ذ
    /// unreachable from the keyboard.
    const ARABIC_101: &[(&str, &str)] = &[
        // Number row: ذ is the leftmost key of the row (OEM_3), left of "1".
        ("\u{0630}", "`"),
        // Row 2.
        ("\u{0636}", "q"),
        ("\u{0635}", "w"),
        ("\u{062B}", "e"),
        ("\u{0642}", "r"),
        ("\u{0641}", "t"),
        ("\u{063A}", "y"),
        ("\u{0639}", "u"),
        ("\u{0647}", "i"),
        ("\u{062E}", "o"),
        ("\u{062D}", "p"),
        ("\u{062C}", "["),
        ("\u{062F}", "]"),
        // Row 3.
        ("\u{0634}", "a"),
        ("\u{0633}", "s"),
        ("\u{064A}", "d"),
        ("\u{0628}", "f"),
        ("\u{0644}", "g"),
        ("\u{0627}", "h"),
        ("\u{062A}", "j"),
        ("\u{0646}", "k"),
        ("\u{0645}", "l"),
        ("\u{0643}", ";"),
        ("\u{0637}", "'"),
        // Row 4.
        ("\u{0626}", "z"),
        ("\u{0621}", "x"),
        ("\u{0624}", "c"),
        ("\u{0631}", "v"),
        ("\u{0644}\u{0627}", "b"),
        ("\u{0649}", "n"),
        ("\u{0629}", "m"),
        ("\u{0648}", ","),
        ("\u{0632}", "."),
        ("\u{0638}", "/"),
    ];

    /// The Arabic letter keys of a layout, in reading order.
    fn arabic_letter_keys(rows: &[Vec<layout::KDef>]) -> Vec<(&'static str, Option<&'static str>)> {
        rows.iter()
            .flatten()
            .filter(|k| matches!(k.act, Act::Char(..) | Act::CharOrStr(..) | Act::Str(..)))
            .filter(|k| {
                k.label
                    .chars()
                    .any(|c| ('\u{0600}'..='\u{06FF}').contains(&c))
            })
            .map(|k| (k.label, k.alt))
            .collect()
    }

    #[test]
    fn arabic_layout_matches_the_windows_arabic_101_letter_positions() {
        let rows = layout::ar_abc();
        let expected: Vec<(&str, Option<&str>)> = ARABIC_101
            .iter()
            .map(|(letter, hint)| (*letter, Some(*hint)))
            .collect();
        assert_eq!(
            arabic_letter_keys(&rows),
            expected,
            "the Arabic layout must place every letter on its Windows Arabic (101) key"
        );
    }

    #[test]
    fn arabic_corner_hints_agree_with_the_virtual_key_map() {
        // The corner hint and the physical virtual key have to be the same
        // key, otherwise a shortcut like Ctrl+ذ would act on a different
        // letter than the one the user pointed at.
        for (letter, hint) in ARABIC_101 {
            // The lam-alef ligature is emitted as a string, so it never goes
            // through the virtual-key map; only single letters do.
            let mut chars = letter.chars();
            let (Some(ch), None) = (chars.next(), chars.next()) else {
                continue;
            };
            let Some(expected) = layout::char_to_nav_key(hint.chars().next().unwrap()) else {
                continue;
            };
            let Some(actual) = layout::char_to_nav_key(ch) else {
                continue;
            };
            assert_eq!(
                actual, expected,
                "{letter} is drawn on the {hint} key but maps to a different virtual key"
            );
        }
    }

    #[test]
    fn arabic_row4_has_the_ten_letters_of_the_windows_layout() {
        let rows = layout::ar_abc();
        let r4 = &rows[3];
        assert_eq!(
            r4.len(),
            12,
            "Arabic row 4 is Shift + 10 letters + Shift on the Windows Arabic (101) layout"
        );
    }

    #[test]
    fn every_row_of_every_layout_has_the_same_total_width() {
        for (lang, layer) in ALL {
            let rows = build_layout(lang, layer);
            let target = layout_units(&rows);
            for (ri, row) in rows.iter().enumerate() {
                let have: f32 = row.iter().map(|k| k.w).sum();
                assert!(
                    (have - target).abs() < 0.01,
                    "{lang:?}/{layer:?} row {ri} is {have} units, expected {target}"
                );
            }
        }
    }

    #[test]
    fn bottom_row_has_the_toggle_keys_and_space() {
        let rows = layout::en_abc();
        let bottom = rows.last().unwrap();
        let acts: Vec<Act> = bottom.iter().map(|k| k.act).collect();
        for needed in [
            Act::Lang,
            Act::ToggleLayer,
            Act::Space,
            Act::Ctrl,
            Act::WinKey,
            Act::AltGr,
        ] {
            assert!(acts.contains(&needed), "bottom row is missing {needed:?}");
        }
    }

    #[test]
    fn digits_layer_can_backspace() {
        for lang in [Lang::En, Lang::Ar] {
            let rows = build_layout(lang, Layer::Num);
            assert!(
                rows.iter().flatten().any(|k| k.act == Act::Backspace),
                "{lang:?} ?123 layer has no Backspace"
            );
        }
    }

    #[test]
    fn symbols_layer_is_reachable_and_complete() {
        for lang in [Lang::En, Lang::Ar] {
            let rows = build_layout(lang, Layer::Num);
            assert!(
                rows[4].iter().any(|k| k.act == Act::ToggleLayer),
                "{lang:?}: no layer toggle"
            );
            let top: String = rows[0]
                .iter()
                .filter_map(|k| match k.act {
                    Act::Char(c, _) => Some(c),
                    _ => None,
                })
                .collect();
            for d in "0123456789".chars() {
                assert!(top.contains(d), "{lang:?} ?123 row is missing {d}");
            }
            assert!(rows[4].iter().any(|k| k.act == Act::Space));
            assert!(rows[4].iter().any(|k| k.act == Act::Ctrl));
        }
    }

    #[test]
    fn every_layout_fits_a_reasonable_screen() {
        let (w, h) = layout_px(&build_layout(Lang::En, Layer::Abc));
        let (sw, sh) = platform::screen_size();
        assert!(
            w + PAD * 2.0 <= sw as f32,
            "keyboard {w} wider than screen {sw}"
        );
        assert!(
            h + PAD * 2.0 <= sh as f32,
            "keyboard {h} taller than screen {sh}"
        );
    }

    #[test]
    fn layer_key_label_reflects_the_current_layer() {
        let abc = build_layout(Lang::En, Layer::Abc);
        let num = build_layout(Lang::En, Layer::Num);
        let label = |rows: &Vec<Vec<KDef>>| {
            rows[4]
                .iter()
                .find(|k| k.act == Act::ToggleLayer)
                .unwrap()
                .label
        };
        assert_eq!(label(&abc), "?123");
        assert_eq!(label(&num), "abc");
    }

    #[test]
    fn arabic_layout_has_digit_row() {
        let rows = layout::ar_abc();
        let first = &rows[0];
        assert!(!first.is_empty());
        let digits: String = first
            .iter()
            .filter_map(|k| match k.act {
                Act::Char(c, _) if c.is_ascii_digit() => Some(c),
                _ => None,
            })
            .collect();
        for d in "1234567890".chars() {
            assert!(digits.contains(d), "Arabic layout missing digit {d}");
        }
    }

    #[test]
    fn arabic_shift_lam_alef_sends_real_letters_not_presentation_forms() {
        let rows = layout::ar_abc();
        for (base, want) in [
            ('\u{0641}', "\u{0644}\u{0625}"),
            ('\u{0644}', "\u{0644}\u{0623}"),
        ] {
            let k = rows
                .iter()
                .flatten()
                .find(|k| matches!(k.act, Act::CharOrStr(c, _) if c == base))
                .unwrap();
            assert_eq!(k.act, Act::CharOrStr(base, want));
            assert_eq!(k.shifted, Some(want));
        }
        for k in rows.iter().flatten() {
            for s in [k.label].into_iter().chain(k.shifted) {
                assert!(
                    !s.chars().any(|c| ('\u{FB50}'..='\u{FEFF}').contains(&c)),
                    "presentation form in {s:?}"
                );
            }
        }
    }

    #[test]
    fn toolbar_offers_only_the_editing_shortcuts() {
        let app = VKbdApp::new(
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(VkNav::default())),
            Lang::En,
            true,
            crate::config::KeyboardPrefs::default(),
            Arc::new(AtomicBool::new(true)),
        );
        assert_eq!(
            app.get_toolbar_actions(),
            vec![Act::Copy, Act::Paste, Act::ShiftEnter, Act::Dictate]
        );
    }

    #[test]
    fn toolbar_suggests_next_words_after_space_in_both_languages() {
        let (_, en_items) = action_items("good ", "", Lang::En);
        assert!(
            en_items
                .iter()
                .any(|item| matches!(item.act, Act::AcceptPrediction(_))),
            "expected English next-word suggestion after 'good '"
        );
        let (_, ar_items) = action_items("صباح ", "", Lang::Ar);
        assert!(
            ar_items
                .iter()
                .any(|item| matches!(item.act, Act::AcceptPrediction(_))),
            "expected Arabic next-word suggestion after 'صباح '"
        );
    }

    #[test]
    fn edit_tools_are_reachable_from_every_letter_layout() {
        for lang in [Lang::En, Lang::Ar] {
            for layer in [Layer::Abc, Layer::Num] {
                let rows = build_layout(lang, layer);
                assert!(
                    rows.iter().flatten().any(|k| k.act == Act::EditTools),
                    "{lang:?}/{layer:?} has no Edit key"
                );
            }
        }
    }

    #[test]
    fn arabic_ligature_is_a_string_action() {
        let rows = layout::ar_abc();
        assert!(
            rows.iter()
                .flatten()
                .any(|k| matches!(k.act, Act::Str("لا"))),
            "the لا ligature should be emitted as a string"
        );
    }

    #[test]
    fn arabic_layout_has_the_full_alphabet_with_no_duplicates() {
        let rows = layout::ar_abc();
        let mut seen = HashSet::new();
        for k in rows.iter().flatten() {
            if let Act::Char(c, _) | Act::CharOrStr(c, _) = k.act {
                assert!(
                    seen.insert(c),
                    "duplicate key for {c:?} in the Arabic layout"
                );
            }
        }
        for c in "ضصثقفغعهخحجدشسيبلاتنمكطذئءؤرىةوزظ".chars() {
            assert!(seen.contains(&c), "missing Arabic letter {c}");
        }
    }

    #[test]
    fn shift_swaps_every_letter_label() {
        let rows = layout::en_abc();
        let b = rows[1].iter().find(|k| k.label == "q").unwrap();
        assert_eq!(b.shifted, Some("Q"));
        assert_eq!(shown_label(b, true, false), "Q");
        assert_eq!(shown_label(b, false, true), "Q");
        assert_eq!(shown_label(b, true, true), "q");
    }

    #[test]
    fn shift_also_swaps_punctuation_labels() {
        let rows = layout::en_abc();
        let k = rows[1].iter().find(|k| k.label == "[").unwrap();
        assert_eq!(shown_label(k, true, false), "{");
        assert_eq!(
            shown_label(k, false, true),
            "[",
            "Caps must not affect punctuation"
        );
    }

    #[test]
    fn displayed_label_always_matches_the_emitted_char() {
        for (lang, layer) in ALL {
            for k in build_layout(lang, layer).iter().flatten() {
                if let Act::Char(c, s) = k.act {
                    for (shift, caps) in
                        [(false, false), (true, false), (false, true), (true, true)]
                    {
                        let out = resolve_char(c, s, shift, caps);
                        if k.shifted.is_some() {
                            assert_eq!(shown_label(k, shift, caps), out.to_string());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn caps_and_shift_combine_like_a_real_keyboard() {
        assert_eq!(resolve_char('a', Some('A'), false, false), 'a');
        assert_eq!(resolve_char('a', Some('A'), true, false), 'A');
        assert_eq!(resolve_char('a', Some('A'), false, true), 'A');
        assert_eq!(resolve_char('a', Some('A'), true, true), 'a');
        assert_eq!(resolve_char('1', Some('!'), false, true), '1');
        assert_eq!(resolve_char('1', Some('!'), true, false), '!');
        assert_eq!(resolve_char('\u{0628}', None, true, true), '\u{0628}');
    }

    #[test]
    fn shift_state_machine() {
        assert_eq!(ShiftState::Off.tap(false), ShiftState::Once);
        assert_eq!(ShiftState::Once.tap(true), ShiftState::Locked);
        assert_eq!(ShiftState::Once.tap(false), ShiftState::Off);
        assert_eq!(ShiftState::Locked.tap(false), ShiftState::Off);
        assert_eq!(ShiftState::Locked.tap(true), ShiftState::Off);
        assert!(!ShiftState::Off.on());
        assert!(ShiftState::Once.on() && ShiftState::Locked.on());
    }

    #[test]
    fn vertical_navigation_follows_the_visual_column() {
        let rows = build_layout(Lang::En, Layer::Abc);
        let right = key_center(&rows[0], rows[0].len() - 1);
        assert_eq!(nearest_col(&rows[4], right), rows[4].len() - 1);
        let left = key_center(&rows[0], 0);
        assert_eq!(nearest_col(&rows[4], left), 0);
        for (ci, _) in rows[1].iter().enumerate() {
            let x = key_center(&rows[1], ci);
            let below = nearest_col(&rows[2], x);
            let dist = (key_center(&rows[2], below) - x).abs();
            assert!(dist <= UNIT * 1.5, "col {ci}: landed {dist}px away");
        }
    }

    #[test]
    fn key_geometry_fits_inside_the_row() {
        for (lang, layer) in ALL {
            let rows = build_layout(lang, layer);
            for row in &rows {
                let last = row.len() - 1;
                let right = key_x(row, last) + key_px_w(row[last].w);
                assert!((right - row_px(row)).abs() < 0.01);
            }
        }
    }

    #[test]
    fn only_typing_keys_repeat() {
        assert!(repeatable(Act::Backspace));
        assert!(repeatable(Act::Space));
        assert!(repeatable(Act::Char('a', None)));
        for act in [
            Act::Shift,
            Act::Ctrl,
            Act::Alt,
            Act::AltGr,
            Act::Caps,
            Act::Enter,
            Act::ShiftEnter,
            Act::Lang,
            Act::ToggleLayer,
        ] {
            assert!(!repeatable(act), "{act:?} must not auto-repeat");
        }
    }

    #[test]
    fn align_rows_gives_a_synthetic_deficit_to_the_space_bar() {
        let mut rows = vec![
            vec![
                KDef::new("a", Act::Char('a', None)),
                KDef::new("b", Act::Char('b', None)),
            ],
            vec![
                KDef::spec("Ctrl", Act::Ctrl, 1.0),
                KDef::spec("Space", Act::Space, 2.0),
                KDef::spec("Alt", Act::Alt, 1.0),
            ],
        ];
        align_rows(&mut rows, 8.0);
        assert!((rows[1].iter().find(|k| k.act == Act::Space).unwrap().w - 6.0).abs() < 0.001);
        assert!((rows[1].iter().find(|k| k.act == Act::Ctrl).unwrap().w - 1.0).abs() < 0.001);
        assert!((rows[0][0].w - 4.0).abs() < 0.001);
        assert!((rows[0][1].w - 4.0).abs() < 0.001);
    }

    #[test]
    fn space_is_the_widest_key_of_every_layout() {
        for (lang, layer) in ALL {
            let rows = build_layout(lang, layer);
            let bottom = rows.last().unwrap();
            let space = bottom.iter().find(|k| k.act == Act::Space).unwrap();
            let widest = bottom.iter().map(|k| k.w).fold(0.0f32, f32::max);
            assert!(
                (space.w - widest).abs() < 0.001,
                "{lang:?}/{layer:?}: Space {:?} is not the widest key ({widest})",
                space.w
            );
            assert!(
                space.w >= 4.0,
                "{lang:?}/{layer:?}: Space got squeezed to {}",
                space.w
            );
        }
    }

    #[test]
    fn interning_does_not_leak_on_rebuild() {
        let a = intern("unique-test-label");
        let b = intern("unique-test-label");
        assert!(
            std::ptr::eq(a, b),
            "same text must reuse the same allocation"
        );
        let first = build_layout(Lang::En, Layer::Abc)[1][1].label;
        for _ in 0..50 {
            let again = build_layout(Lang::En, Layer::Abc)[1][1].label;
            assert!(std::ptr::eq(first, again));
        }
    }

    #[test]
    fn radial_menu_sector_math_covers_all_cardinal_and_diagonal_directions() {
        let two_pi = std::f32::consts::PI * 2.0;
        let step = two_pi / 8.0;
        let sector_of = |sx: f32, sy: f32| -> usize {
            let phi = (-sy).atan2(sx);
            let mut theta = phi + std::f32::consts::FRAC_PI_2;
            while theta < 0.0 {
                theta += two_pi;
            }
            while theta >= two_pi {
                theta -= two_pi;
            }
            (((theta + step * 0.5) / step).floor() as usize) % 8
        };

        assert_eq!(sector_of(0.0, 30000.0), 0);
        assert_eq!(sector_of(20000.0, 20000.0), 1);
        assert_eq!(sector_of(30000.0, 0.0), 2);
        assert_eq!(sector_of(20000.0, -20000.0), 3);
        assert_eq!(sector_of(0.0, -30000.0), 4);
        assert_eq!(sector_of(-20000.0, -20000.0), 5);
        assert_eq!(sector_of(-30000.0, 0.0), 6);
        assert_eq!(sector_of(-20000.0, 20000.0), 7);
    }

    #[test]
    fn test_nearest_col_clamped_left_and_right() {
        let rows = layout::en_abc();
        let r1 = &rows[1];
        let mid = r1.len() / 2;
        let left_idx = nearest_col_clamped(r1, 5000.0, 0, mid);
        assert!(left_idx < mid);
        let right_idx = nearest_col_clamped(r1, 0.0, mid, r1.len());
        assert!(right_idx >= mid);
    }

    #[test]
    fn test_essential_toolbar_actions_exist() {
        let app = VKbdApp::new(
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(VkNav::default())),
            Lang::En,
            false,
            crate::config::KeyboardPrefs::default(),
            Arc::new(AtomicBool::new(true)),
        );
        let acts = app.get_toolbar_actions();
        assert!(acts.contains(&Act::Copy));
        assert!(acts.contains(&Act::Paste));
        assert!(acts.contains(&Act::ShiftEnter));
    }

    #[test]
    fn test_accept_top_prediction() {
        let mut app = VKbdApp::new(
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(VkNav::default())),
            Lang::En,
            false,
            crate::config::KeyboardPrefs::default(),
            Arc::new(AtomicBool::new(true)),
        );
        app.public_text = true;
        app.typed_word = "hel".to_string();
        let expected = crate::predict::predict("hel", false, 1)[0].clone();
        app.accept_top_prediction();
        assert!(app.typed_word.is_empty());
        assert_eq!(app.typed_buffer, format!("{expected} "));
    }

    #[test]
    fn focus_cache_max_age_comfortably_exceeds_poll_interval() {
        assert!(
            FOCUS_CACHE_MAX_AGE >= FOCUS_CACHE_POLL_INTERVAL * 2,
            "FOCUS_CACHE_MAX_AGE ({FOCUS_CACHE_MAX_AGE:?}) must exceed 2x FOCUS_CACHE_POLL_INTERVAL ({FOCUS_CACHE_POLL_INTERVAL:?})"
        );
    }
}

#[cfg(test)]
mod audit_regressions {
    use super::*;

    fn app() -> VKbdApp {
        VKbdApp::new(
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(VkNav::default())),
            Lang::En,
            true,
            crate::config::KeyboardPrefs {
                learn_words: false,
                ..Default::default()
            },
            Arc::new(AtomicBool::new(true)),
        )
    }
    fn focus(id: i32, public_text: bool) -> Option<platform::TextFocus> {
        Some(platform::TextFocus {
            runtime_id: vec![id],
            public_text,
        })
    }
    #[test]
    fn reopening_before_a_hidden_frame_forces_the_arabic_geometry_again() {
        let mut a = app();
        a.lang = Lang::Ar;
        a.rebuild();
        let want = natural_window_size(&a.rows);
        a.shown = true;
        a.sized = want;
        a.last_placed_pos = Some((100, 100));
        // An external hide/show can happen without update observing the hidden
        // frame. A cached natural size does not prove the native window has it.
        a.invalidate_open_geometry();
        assert!(!a.shown);
        assert_eq!(a.sized, (0.0, 0.0));
        assert_eq!(a.last_placed_pos, None);
        assert_eq!(natural_window_size(&a.rows), want);
        assert!((want.0 - BASE_W).abs() < 0.1);
    }
    #[test]
    fn password_and_unknown_fields_never_retain_a_preview() {
        let mut a = app();
        for state in [focus(1, false), None] {
            a.sync_text_focus(state);
            for c in "Secretword".chars() {
                a.execute_action(Act::Char(c, None));
            }
            assert!(a.typed_buffer.is_empty());
            assert!(a.typed_word.is_empty());
            a.execute_action(Act::Enter);
        }
    }
    #[test]
    fn moving_between_fields_in_one_window_discards_old_text() {
        let mut a = app();
        a.sync_text_focus(focus(1, true));
        a.execute_action(Act::Char('a', None));
        assert_eq!(a.typed_buffer, "a");
        a.sync_text_focus(focus(2, true));
        assert!(a.typed_buffer.is_empty());
        a.execute_action(Act::Char('b', None));
        a.execute_action(Act::Tab);
        assert!(a.typed_buffer.is_empty());
    }
    #[test]
    fn rejected_or_partial_unicode_never_becomes_learned_prediction_context() {
        let mut a = app();
        a.sync_text_focus(focus(7, true));
        a.execute_action(Act::Char('a', None));
        assert_eq!(a.typed_buffer, "a");

        {
            let _rejected = crate::win32::test_send_input_results(&[0]);
            a.execute_action(Act::Char('b', None));
        }
        assert!(a.typed_buffer.is_empty());
        assert!(a.typed_word.is_empty());

        a.execute_action(Act::Char('c', None));
        assert_eq!(a.typed_buffer, "c");
        {
            // One full Arabic UTF-16 unit and the next DOWN are accepted;
            // restoring that DOWN still does not make the whole string typed.
            let _partial = crate::win32::test_send_input_results(&[3, 1]);
            a.execute_action(Act::Str("سلام"));
        }
        assert!(a.typed_buffer.is_empty());
        assert!(a.typed_word.is_empty());
        a.execute_action(Act::Char('d', None));
        assert_eq!(a.typed_buffer, "d");
    }
    #[test]
    fn rejected_virtual_keyboard_modifier_never_types_a_naked_shortcut_key() {
        let mut a = app();
        crate::win32::take_test_key_events();
        {
            // Ctrl DOWN fails: never send C on its own to the focused app.
            let _reject = crate::win32::test_send_input_results(&[0]);
            a.execute_action(Act::Copy);
        }
        assert!(crate::win32::take_test_key_events().is_empty());

        a.execute_action(Act::Copy);
        let events = crate::win32::take_test_key_events();
        assert_eq!(
            events,
            [
                (NavKey::LControl.vk(), 0),
                (NavKey::C.vk(), 0),
                (NavKey::C.vk(), crate::win32::KEYEVENTF_KEYUP),
                (NavKey::LControl.vk(), crate::win32::KEYEVENTF_KEYUP),
            ]
        );
    }

    #[test]
    fn rejected_shift_enter_never_emits_bare_enter_or_adds_a_newline() {
        let mut a = app();
        a.sync_text_focus(focus(8, true));
        a.typed_buffer = "hello".into();
        crate::win32::take_test_key_events();
        {
            let _reject = crate::win32::test_send_input_results(&[0]);
            a.execute_action(Act::ShiftEnter);
        }
        assert!(crate::win32::take_test_key_events().is_empty());
        assert!(a.typed_buffer.is_empty());
        assert!(a.typed_word.is_empty());
    }
    #[test]
    fn closing_the_keyboard_forgets_sensitive_context() {
        let mut a = app();
        a.sync_text_focus(focus(1, true));
        a.execute_action(Act::Char('a', None));
        a.reset_transient();
        assert!(a.typed_buffer.is_empty());
        assert!(a.typed_word.is_empty());
    }
}

#[cfg(test)]
mod reopening_geometry_tests {
    use super::*;
    #[test]
    fn large_saved_zoom_fits_the_entire_arabic_layout_on_small_monitors() {
        let size = natural_window_size(&build_layout(Lang::Ar, Layer::Abc));
        for area in [(1280.0, 720.0), (1920.0, 1040.0), (960.0, 520.0)] {
            let zoom = fitting_zoom(3.0, area, size);
            assert!(size.0 * zoom <= area.0);
            assert!(size.1 * zoom <= area.1);
        }
        assert_eq!(fitting_zoom(1.0, (2560.0, 1392.0), size), 1.0);
    }
    #[test]
    fn all_layouts_include_every_keys_right_and_bottom_edges() {
        for lang in [Lang::En, Lang::Ar] {
            for layer in [Layer::Abc, Layer::Num, Layer::Edit] {
                let rows = build_layout(lang, layer);
                let (w, h) = natural_window_size(&rows);
                for row in &rows {
                    assert!(row_px(row) + 2.0 * PAD <= w + 0.01);
                }
                assert!(
                    CHROME_H
                        + TOOLBAR_H
                        + 6.0
                        + rows.len() as f32 * KEY_H
                        + (rows.len() - 1) as f32 * ROW_GAP
                        + 2.0 * PAD
                        <= h
                );
            }
        }
        assert!((natural_window_size(&build_layout(Lang::Ar, Layer::Abc)).0 - BASE_W).abs() < 0.1);
    }
}

#[cfg(test)]
mod keyboard_repairs {

    use super::*;
    #[test]
    fn shift_is_applied_to_arrows_and_ctrl_shortcuts_but_not_unicode_twice() {
        let mut a = app();
        let _ = crate::win32::take_test_key_events();
        a.shift = ShiftState::Once;
        a.execute_action(Act::Key(NavKey::Left));
        let arrow = crate::win32::take_test_key_events();
        assert!(arrow
            .iter()
            .any(|&(vk, flags)| vk == NavKey::LShift.vk()
                && flags & crate::win32::KEYEVENTF_KEYUP == 0));
        assert_eq!(a.shift, ShiftState::Off);
        a.shift = ShiftState::Once;
        a.ctrl = true;
        a.execute_action(Act::Char('c', Some('C')));
        let shortcut = crate::win32::take_test_key_events();
        for key in [NavKey::LShift, NavKey::LControl, NavKey::C] {
            assert!(shortcut
                .iter()
                .any(|&(vk, flags)| vk == key.vk() && flags & crate::win32::KEYEVENTF_KEYUP == 0));
        }
        a.shift = ShiftState::Once;
        a.execute_action(Act::Char('a', Some('A')));
        let unicode = crate::win32::take_test_key_events();
        assert!(!unicode.iter().any(|&(vk, _)| vk == NavKey::LShift.vk()));
        assert!(a.typed_buffer.ends_with('A'));
    }
    #[test]
    fn cancel_clears_queued_typing_before_the_next_opening() {
        let mut a = app();
        {
            let mut nav = a.nav.lock().unwrap();
            nav.select = 80;
            nav.grid_nav_active = true;
            nav.close = 1;
        }
        assert!(a.consume_controller_nav());
        assert!(a.typed_buffer.is_empty());
        assert_eq!(a.nav.lock().unwrap().drain().select, 0);
    }
    fn app() -> VKbdApp {
        let mut a = VKbdApp::new(
            Arc::new(AtomicBool::new(true)),
            Arc::new(Mutex::new(VkNav::default())),
            Lang::En,
            false,
            crate::config::KeyboardPrefs {
                learn_words: false,
                ..Default::default()
            },
            Arc::new(AtomicBool::new(true)),
        );
        a.public_text = true;
        a
    }
    #[test]
    fn kb_probe_shift_tab_must_send_shift() {
        let mut a = app();
        let _ = crate::win32::take_test_key_events();
        a.execute_action(Act::Shift);
        a.execute_action(Act::Tab);
        let events = crate::win32::take_test_key_events();
        println!("Shift+Tab events={events:?}");
        assert!(events
            .iter()
            .any(|(vk, flags)| *vk == NavKey::LShift.vk()
                && flags & crate::win32::KEYEVENTF_KEYUP == 0));
    }
    #[test]
    fn kb_probe_split_preserves_three_queued_presses() {
        let mut a = app();
        a.split_mode = true;
        a.left_cursor = (1, 1);
        {
            let mut n = a.nav.lock().unwrap();
            n.split_mode = true;
            n.select_left = 3;
        }
        a.consume_controller_nav();
        println!("3 split presses yielded {:?}", a.typed_buffer);
        assert_eq!(a.typed_buffer.chars().count(), 3);
    }
    #[test]
    fn kb_probe_backspace_preserves_five_queued_presses() {
        let mut a = app();
        a.typed_buffer = "abcdef".into();
        a.nav.lock().unwrap().backspace = 5;
        a.consume_controller_nav();
        println!("5 backspaces on abcdef yielded {:?}", a.typed_buffer);
        assert_eq!(a.typed_buffer, "a");
    }
    #[test]
    fn kb_probe_split_shortcut_works_on_toolbar() {
        let mut a = app();
        a.toolbar_focused = true;
        a.nav.lock().unwrap().toggle_split = 1;
        a.consume_controller_nav();
        assert!(a.split_mode, "Split shortcut was discarded on toolbar");
    }
    #[test]
    fn kb_probe_control_normal_grid_preserves_three_presses() {
        let mut a = app();
        a.cursor = (1, 1);
        {
            let mut n = a.nav.lock().unwrap();
            n.grid_nav_active = true;
            n.select = 3;
        }
        a.consume_controller_nav();
        assert_eq!(a.typed_buffer.chars().count(), 3);
    }
    #[test]
    fn kb_probe_control_split_shortcut_works_on_grid() {
        let mut a = app();
        a.nav.lock().unwrap().toggle_split = 1;
        a.consume_controller_nav();
        assert!(a.split_mode);
    }
    #[test]
    fn kb_probe_control_shift_enter_really_emits_shift() {
        let mut a = app();
        let _ = crate::win32::take_test_key_events();
        a.execute_action(Act::ShiftEnter);
        assert!(crate::win32::take_test_key_events()
            .iter()
            .any(|(vk, flags)| *vk == NavKey::LShift.vk()
                && flags & crate::win32::KEYEVENTF_KEYUP == 0));
    }
    #[test]
    fn kb_probe_control_typical_monitor_fits() {
        let size = natural_window_size(&build_layout(Lang::Ar, Layer::Abc));
        let area = (1920.0, 1040.0);
        let zoom = fitting_zoom(3.0, area, size);
        assert!(size.0 * zoom <= area.0 && size.1 * zoom <= area.1);
    }
    #[test]
    fn kb_probe_keyboard_fits_high_dpi_small_work_area() {
        let size = natural_window_size(&build_layout(Lang::Ar, Layer::Abc));
        let area = (1280.0 / 3.0, 680.0 / 3.0);
        let zoom = fitting_zoom(3.0, area, size);
        println!("native logical work area={area:?}, layout={size:?}, chosen zoom={zoom}, drawn width={}",size.0*zoom);
        assert!(size.0 * zoom <= area.0 && size.1 * zoom <= area.1);
    }
}

#[cfg(test)]
mod fixed_language_geometry_tests {
    use super::*;
    #[test]
    fn languages_and_presets_keep_the_same_keyboard_geometry() {
        for layer in [Layer::Abc, Layer::Num, Layer::Edit] {
            let en = natural_window_size(&build_layout(Lang::En, layer));
            let ar = natural_window_size(&build_layout(Lang::Ar, layer));
            assert!((en.0 - ar.0).abs() < 0.1 && (en.1 - ar.1).abs() < 0.1);
            for scale in [0.75, 1.0, 1.25, 1.5] {
                assert!((en.0 * scale - ar.0 * scale).abs() < 0.1);
            }
        }
    }
}

#[cfg(test)]
mod live_split_regressions {
    use super::*;
    #[test]
    fn settings_switch_split_mode_both_ways_and_cancel_pending_keys() {
        let flag = Arc::new(AtomicBool::new(false));
        let nav = Arc::new(Mutex::new(VkNav::default()));
        let mut a = VKbdApp::new(
            flag,
            nav.clone(),
            Lang::En,
            false,
            crate::config::KeyboardPrefs::default(),
            Arc::new(AtomicBool::new(true)),
        );
        for on in [true, false, true] {
            nav.lock().unwrap().select = 3;
            a.apply_live_prefs(crate::config::KeyboardPrefs {
                split_mode: on,
                ..a.prefs.clone()
            });
            assert_eq!(a.split_mode, on);
            let n = nav.lock().unwrap();
            assert_eq!(n.split_mode, on);
            assert_eq!(n.select, 0);
        }
    }
}

#[cfg(test)]
mod hidden_lifecycle_regressions {
    use super::*;
    #[test]
    fn hidden_frames_clear_transients_and_receive_live_preferences() {
        let visible = Arc::new(AtomicBool::new(false));
        let nav = Arc::new(Mutex::new(VkNav::default()));
        let mut app = VKbdApp::new(
            visible,
            nav.clone(),
            Lang::En,
            false,
            crate::config::KeyboardPrefs::default(),
            Arc::new(AtomicBool::new(true)),
        );
        app.shown = true;
        app.parked = false;
        app.ctrl = true;
        app.typed_buffer = "test".into();
        nav.lock().unwrap().select = 4;
        update_prefs(crate::config::KeyboardPrefs {
            split_mode: true,
            ..app.prefs.clone()
        });
        app.background_tick(&egui::Context::default());
        assert!(app.split_mode);
        assert!(!app.ctrl);
        assert!(app.typed_buffer.is_empty());
        assert_eq!(nav.lock().unwrap().select, 0);
        assert!(!nav.lock().unwrap().split_mode);
        assert!(app.parked);
        assert!(!app.shown);
    }
}
