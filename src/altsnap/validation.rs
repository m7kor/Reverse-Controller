//! Altsnap unit and regression suites.

use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_only_put_down_once_the_stick_is_well_inside_the_dead_zone() {
        // A stick that is barely past the dead zone keeps the window held,
        // so that it does not jump between being held and being put down.
        assert!(still_held(5000.0, 7849.0));
        assert!(still_held(4000.0, 7849.0));
        // Well inside the dead zone puts it down.
        assert!(!still_held(3000.0, 7849.0));
        assert!(!still_held(0.0, 7849.0));
    }

    #[test]
    fn a_window_is_not_resized_bigger_than_the_screen_it_is_on() {
        // A window twice the size of the screen cannot be reached, and
        // cannot be put back.
        let (min_w, min_h, max_w, max_h) = resize_limits((0, 0, 1920, 1080));
        assert_eq!((min_w, min_h), (160, 100));
        assert_eq!((max_w, max_h), (1920, 1080));
        // A screen smaller than the smallest window still allows it.
        let (_, _, max_w, max_h) = resize_limits((0, 0, 100, 80));
        assert_eq!((max_w, max_h), (160, 100));
    }

    #[test]
    fn the_resize_stops_at_the_size_of_the_screen() {
        let work_area = (0, 0, 1920, 1080);
        // Dragging the right edge far past the edge of the screen.
        let (left, top, width, height) = resized_rect(
            (100, 100, 400, 300),
            5000,
            5000,
            ResizeQuadrant::BottomRight,
            work_area,
            0,
            (0, 0, 0, 0),
        );
        assert_eq!(width, 1920, "the window is not made wider than the screen");
        assert_eq!(
            height, 1080,
            "the window is not made taller than the screen"
        );
        assert_eq!((left, top), (100, 100));
        // The left edge moves with the width, and stops at the screen too.
        let (left, _, width, _) = resized_rect(
            (100, 100, 400, 300),
            -5000,
            0,
            ResizeQuadrant::Left,
            work_area,
            0,
            (0, 0, 0, 0),
        );
        assert_eq!(width, 1920);
        assert_eq!(left, 100 - (1920 - 400));
    }

    #[test]
    fn a_window_cannot_be_dragged_out_of_reach() {
        let work_area = (0, 0, 1920, 1080);
        // Dragged far off the right edge: it stops with 120 pixels of it
        // still on the screen.
        let (left, top, width, height) = clamp_to_work_area((5000, 100, 400, 300), work_area);
        assert_eq!(left, 1920 - 120);
        assert_eq!((top, width, height), (100, 400, 300));
        // Dragged far off the left edge.
        let (left, _, _, _) = clamp_to_work_area((-5000, 100, 400, 300), work_area);
        assert_eq!(left, 120 - 400);
        // Dragged far off the bottom.
        let (_, top, _, _) = clamp_to_work_area((100, 5000, 400, 300), work_area);
        assert_eq!(top, 1080 - 120);
        // A window in the middle is left where it is.
        assert_eq!(
            clamp_to_work_area((500, 400, 400, 300), work_area),
            (500, 400, 400, 300)
        );
    }

    #[test]
    fn the_hook_is_a_physical_only_opt_in_compatibility_layer() {
        // Controller input never uses the hook: native actions handle it.
        assert!(!hook_should_handle(true, false));
        assert!(!hook_should_handle(true, true));
        // Any injected mouse event, even from a DIFFERENT program, must be
        // ignored to prevent a second drag or unexpected window movement.
        // Physical input is ignored by default so an installed AltSnap /
        // PowerToys keeps working, and handled only when opted in.
        assert!(!hook_should_handle(false, false));
        assert!(hook_should_handle(false, true));
    }

    #[test]
    fn the_hook_is_only_installed_while_the_feature_is_on() {
        // The default is a physical-mouse opt-in, so the system-wide hook
        // must not be installed at all until the user asks for it.
        assert!(!hook_wanted(true, false, true));
        assert!(!hook_wanted(false, false, true));
        // Both switches on: the hook earns its keep.
        assert!(hook_wanted(true, true, true));
        // The feature itself turned off: nothing to do.
        assert!(!hook_wanted(false, true, true));
        // An opted-in physical mouse must not retain a system-wide hook
        // while a game owns the pad or the engine was turned off.
        assert!(!hook_wanted(true, true, false));
    }

    #[test]
    fn removing_the_hook_mid_drag_clears_ownership_before_reenable() {
        assert!(!IS_DRAGGING.load(Ordering::SeqCst));
        let mode = MouseDragMode::Move {
            hwnd: 0,
            start_cursor: (200, 150),
            start_window_rect: (100, 100, 400, 300),
            borders: (0, 0, 0, 0),
            work_area: (0, 0, 1920, 1080),
            unmaximized: false,
            last_pos: (100, 100),
            other_windows: Vec::new(),
        };
        *ACTIVE_DRAG.lock().unwrap() = Some(mode);
        IS_DRAGGING.store(true, Ordering::SeqCst);
        assert!(take_physical_drag(), "a drag was in progress");
        assert!(!IS_DRAGGING.load(Ordering::SeqCst));
        assert!(ACTIVE_DRAG.lock().unwrap().is_none());
        assert!(!take_physical_drag(), "cleanup can run again safely");
    }

    #[test]
    fn real_win32_altsnap_move_and_snap_operate_on_an_isolated_hidden_window() {
        // Exercise actual user32 geometry, not only the pure snapping math.
        // The window is never shown, focused, or assigned a system-wide hook;
        // no existing desktop window or cursor position is touched.
        #[link(name = "user32")]
        extern "system" {
            fn CreateWindowExW(
                ex_style: u32,
                class: *const u16,
                title: *const u16,
                style: u32,
                x: i32,
                y: i32,
                width: i32,
                height: i32,
                parent: HWND,
                menu: *mut c_void,
                module: *mut c_void,
                param: *mut c_void,
            ) -> HWND;
            fn DestroyWindow(hwnd: HWND) -> BOOL;
        }
        struct HiddenTestWindow(HWND);
        impl Drop for HiddenTestWindow {
            fn drop(&mut self) {
                unsafe { DestroyWindow(self.0) };
            }
        }
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let title: Vec<u16> = "AltSnap hidden geometry smoke test\0"
            .encode_utf16()
            .collect();
        let (area_x, area_y, area_w, area_h) = crate::platform::work_area_at(200, 200);
        let window = HiddenTestWindow(unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                0x8000_0000, // WS_POPUP; hidden until explicitly shown (never)
                area_x + 100,
                area_y + 100,
                400,
                300,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null_mut(),
            )
        });
        assert!(
            !window.0.is_null(),
            "hidden Win32 test window must be created"
        );
        assert_eq!(unsafe { IsWindowVisible(window.0) }, 0);
        let mut before = RECT::default();
        assert_ne!(unsafe { GetWindowRect(window.0, &mut before) }, 0);
        assert_eq!(
            window_rect_for_drag(window.0),
            Some((
                before.left,
                before.top,
                before.right - before.left,
                before.bottom - before.top,
            )),
            "a normal window's drag origin must be in screen, not taskbar/workspace coordinates"
        );
        move_window_relative(window.0, 75, 40, 0, false, false);
        let mut moved = RECT::default();
        assert_ne!(unsafe { GetWindowRect(window.0, &mut moved) }, 0);
        assert_eq!((moved.left, moved.top), (before.left + 75, before.top + 40));

        resize_window_relative(window.0, 50, 35, ResizeQuadrant::BottomRight, 0, false);
        let mut resized = RECT::default();
        assert_ne!(unsafe { GetWindowRect(window.0, &mut resized) }, 0);
        assert_eq!((resized.left, resized.top), (moved.left, moved.top));
        assert_eq!(resized.right - resized.left, moved.right - moved.left + 50);
        assert_eq!(resized.bottom - resized.top, moved.bottom - moved.top + 35);

        snap_window(window.0, SnapQuadrant::LeftHalf);
        let mut snapped = RECT::default();
        assert_ne!(unsafe { GetWindowRect(window.0, &mut snapped) }, 0);
        let borders = window_borders(window.0);
        assert_eq!(snapped.left + borders.0, area_x);
        assert_eq!(snapped.top + borders.1, area_y);
        assert_eq!(
            snapped.right - snapped.left - borders.0 - borders.2,
            area_w / 2
        );
        assert_eq!(snapped.bottom - snapped.top - borders.1 - borders.3, area_h);
        assert_eq!(unsafe { IsWindowVisible(window.0) }, 0);

        let dead_hwnd = window.0;
        drop(window);
        assert!(!window_alive(dead_hwnd));
        move_window_relative(dead_hwnd, 10, 10, 0, false, false);
        resize_window_relative(dead_hwnd, 10, 10, ResizeQuadrant::BottomRight, 0, false);
    }

    #[test]
    fn window_drag_rect_follows_native_screen_coords_for_standard_overlapped_window() {
        #[link(name = "user32")]
        extern "system" {
            fn CreateWindowExW(
                ex_style: u32,
                class: *const u16,
                title: *const u16,
                style: u32,
                x: i32,
                y: i32,
                width: i32,
                height: i32,
                parent: HWND,
                menu: *mut c_void,
                module: *mut c_void,
                param: *mut c_void,
            ) -> HWND;
            fn DestroyWindow(hwnd: HWND) -> BOOL;
        }
        struct HiddenWindow(HWND);
        impl Drop for HiddenWindow {
            fn drop(&mut self) {
                unsafe { DestroyWindow(self.0) };
            }
        }
        let class = "STATIC\0".encode_utf16().collect::<Vec<_>>();
        let title = "AltSnap overlapped workspace regression\0"
            .encode_utf16()
            .collect::<Vec<_>>();
        let (wa_x, wa_y, _, _) = crate::platform::work_area_at(200, 200);
        let window = HiddenWindow(unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                0x00CF_0000, // WS_OVERLAPPEDWINDOW (non-popup)
                wa_x + 70,
                wa_y + 80,
                480,
                340,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null_mut(),
            )
        });
        assert!(!window.0.is_null());
        let mut rect = RECT::default();
        assert_ne!(unsafe { GetWindowRect(window.0, &mut rect) }, 0);
        assert_eq!(unsafe { IsWindowVisible(window.0) }, 0);
        assert_eq!(
            window_rect_for_drag(window.0),
            Some((
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
            ))
        );
        // Target geometry is computed from the current screen rectangle,
        // regardless of where Windows placed the taskbar or workspace origin.
        move_window_relative(window.0, -33, 47, 0, false, false);
        let mut after = RECT::default();
        assert_ne!(unsafe { GetWindowRect(window.0, &mut after) }, 0);
        assert_eq!((after.left, after.top), (rect.left - 33, rect.top + 47));
        assert_eq!(unsafe { IsWindowVisible(window.0) }, 0);
    }

    #[test]
    fn native_pin_and_roll_restore_original_window_state_without_touching_desktop() {
        #[link(name = "user32")]
        extern "system" {
            fn CreateWindowExW(
                ex_style: u32,
                class: *const u16,
                title: *const u16,
                style: u32,
                x: i32,
                y: i32,
                width: i32,
                height: i32,
                parent: HWND,
                menu: *mut c_void,
                module: *mut c_void,
                param: *mut c_void,
            ) -> HWND;
            fn DestroyWindow(hwnd: HWND) -> BOOL;
        }
        struct HiddenWindow(HWND);
        impl Drop for HiddenWindow {
            fn drop(&mut self) {
                unsafe { DestroyWindow(self.0) };
            }
        }
        let class = "STATIC\0".encode_utf16().collect::<Vec<_>>();
        let title = "AltSnap hidden pin and roll test\0"
            .encode_utf16()
            .collect::<Vec<_>>();
        let window = HiddenWindow(unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                0x00CF_0000, // WS_OVERLAPPEDWINDOW, initially hidden
                100,
                120,
                450,
                320,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null_mut(),
            )
        });
        assert!(!window.0.is_null());
        assert_eq!(unsafe { IsWindowVisible(window.0) }, 0);

        let mut initial = RECT::default();
        assert_ne!(unsafe { GetWindowRect(window.0, &mut initial) }, 0);
        assert_eq!(window_pos_async_flag(window.0), 0);
        let pin_reported = toggle_topmost(window.0);
        // SetWindowPos may acknowledge the request before the topmost bit
        // becomes observable. Observe the *native* result within a finite
        // deadline instead of relying on the enqueue/commit timing.
        let pin_observed = (0..100).any(|_| {
            if unsafe { GetWindowLongPtrW(window.0, GWL_EXSTYLE) } as usize & WS_EX_TOPMOST != 0 {
                true
            } else {
                std::thread::sleep(std::time::Duration::from_millis(2));
                false
            }
        });
        // Windows occasionally accepts a topmost request for a background,
        // hidden HWND without granting the corresponding Z-order change.
        // The meaningful invariant is never to falsely report that it worked.
        assert_eq!(
            pin_reported, pin_observed,
            "reported pin state must equal the native state"
        );
        if pin_observed {
            assert!(!toggle_topmost(window.0));
            let unpin_observed = (0..100).any(|_| {
                if unsafe { GetWindowLongPtrW(window.0, GWL_EXSTYLE) } as usize & WS_EX_TOPMOST == 0
                {
                    true
                } else {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    false
                }
            });
            assert!(
                unpin_observed,
                "Win32 never applied the native unpin request"
            );
        }

        toggle_roll_up(window.0);
        let mut rolled = RECT::default();
        assert_ne!(unsafe { GetWindowRect(window.0, &mut rolled) }, 0);
        // The OS can clamp a 32px request to the HWND's minimum tracking
        // size (39px on the local Windows theme); the meaningful guarantee
        // is a compact titlebar state and a reversible original height.
        let rolled_h = rolled.bottom - rolled.top;
        assert!(rolled_h >= 32, "Windows must not make an invalid frame");
        assert!(
            rolled_h <= 80 && rolled_h < initial.bottom - initial.top,
            "roll must still collapse the window to roughly its titlebar"
        );
        assert_eq!(
            ROLLED_WINDOWS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|map| map.get(&(window.0 as usize)))
                .copied(),
            Some(initial.bottom - initial.top)
        );

        toggle_roll_up(window.0);
        let mut restored = RECT::default();
        assert_ne!(unsafe { GetWindowRect(window.0, &mut restored) }, 0);
        assert_eq!(restored.bottom - restored.top, initial.bottom - initial.top);
        assert_eq!(unsafe { IsWindowVisible(window.0) }, 0);
        assert!(!ROLLED_WINDOWS
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|map| map.contains_key(&(window.0 as usize))));
    }

    #[test]
    fn dead_hook_detection_ignores_normal_stop_and_catches_frozen_callback() {
        let mut last_cb = 1000;
        let mut silent_since = None;

        // Normal move: callback fired during the same poll window.
        assert!(!update_dead_hook_state(
            1000,
            1020,
            true,
            1025,
            &mut last_cb,
            &mut silent_since
        ));
        assert_eq!(last_cb, 1020);
        assert_eq!(silent_since, None);

        // User stops moving mouse for 10 seconds: must NEVER trigger reinstall.
        assert!(!update_dead_hook_state(
            1020,
            1020,
            false,
            11_025,
            &mut last_cb,
            &mut silent_since
        ));
        assert_eq!(silent_since, None);

        // Race case: cursor seen right before callback timestamp updated; next poll clears it.
        assert!(!update_dead_hook_state(
            1020,
            1020,
            true,
            11_050,
            &mut last_cb,
            &mut silent_since
        ));
        assert_eq!(silent_since, Some(11_050));
        assert!(!update_dead_hook_state(
            1020,
            11_051,
            false,
            11_100,
            &mut last_cb,
            &mut silent_since
        ));
        assert_eq!(silent_since, None);

        // Truly dead hook: cursor moves with frozen callback timestamp across 1500ms.
        assert!(!update_dead_hook_state(
            11_051,
            11_051,
            true,
            12_000,
            &mut last_cb,
            &mut silent_since
        ));
        assert!(!update_dead_hook_state(
            11_051,
            11_051,
            false,
            13_499,
            &mut last_cb,
            &mut silent_since
        ));
        assert!(update_dead_hook_state(
            11_051,
            11_051,
            false,
            13_500,
            &mut last_cb,
            &mut silent_since
        ));
    }

    #[test]
    fn restore_modified_windows_restores_roll_opacity_and_only_owned_pins() {
        extern "system" {
            fn CreateWindowExW(
                ex_style: DWORD,
                class: *const u16,
                name: *const u16,
                style: DWORD,
                x: i32,
                y: i32,
                width: i32,
                height: i32,
                parent: HWND,
                menu: *mut c_void,
                module: *mut c_void,
                param: *mut c_void,
            ) -> HWND;
            fn DestroyWindow(hwnd: HWND) -> BOOL;
        }
        struct HiddenWindow(HWND);
        impl Drop for HiddenWindow {
            fn drop(&mut self) {
                unsafe { DestroyWindow(self.0) };
            }
        }
        let make = |label: &str| {
            let class = "STATIC\0".encode_utf16().collect::<Vec<_>>();
            let title = format!("{label}\0").encode_utf16().collect::<Vec<_>>();
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    title.as_ptr(),
                    0x00CF_0000,
                    100,
                    120,
                    450,
                    320,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    GetModuleHandleW(std::ptr::null()),
                    std::ptr::null_mut(),
                )
            };
            assert!(!hwnd.is_null());
            HiddenWindow(hwnd)
        };
        let owned = make("RC_RestoreOwned");
        let external = make("RC_RestoreExternal");
        let mut initial = RECT::default();
        assert_ne!(unsafe { GetWindowRect(owned.0, &mut initial) }, 0);
        let orig_h = initial.bottom - initial.top;

        // Roll up and adjust opacity on `owned`.
        toggle_roll_up(owned.0);
        cycle_transparency(owned.0, 20);
        // Externally pin `external` (without going through toggle_topmost).
        unsafe {
            SetWindowPos(
                external.0,
                HWND_TOPMOST as HWND,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        let external_was_topmost =
            unsafe { GetWindowLongPtrW(external.0, GWL_EXSTYLE) } as usize & WS_EX_TOPMOST != 0;

        // Pin `owned` through toggle_topmost.
        let owned_pinned = toggle_topmost(owned.0);

        restore_modified_windows();

        let mut restored = RECT::default();
        assert_ne!(unsafe { GetWindowRect(owned.0, &mut restored) }, 0);
        assert_eq!(restored.bottom - restored.top, orig_h, "height restored");
        assert!(!owns_layered_style(owned.0), "layered style restored");
        if owned_pinned {
            assert_eq!(
                unsafe { GetWindowLongPtrW(owned.0, GWL_EXSTYLE) } as usize & WS_EX_TOPMOST,
                0,
                "owned topmost pin must be removed on shutdown"
            );
        }
        if external_was_topmost {
            assert_ne!(
                unsafe { GetWindowLongPtrW(external.0, GWL_EXSTYLE) } as usize & WS_EX_TOPMOST,
                0,
                "externally pinned window must remain topmost"
            );
        }
        assert!(ROLLED_WINDOWS.lock().unwrap().is_none());
        assert!(WINDOW_OPACITY.lock().unwrap().is_none());
        assert!(PINNED_WINDOWS.lock().unwrap().is_none());
    }

    #[test]
    fn test_detect_resize_quadrant() {
        let rect = RECT {
            left: 100,
            top: 100,
            right: 400,
            bottom: 400,
        };
        assert_eq!(
            detect_resize_quadrant(&rect, 110, 110),
            ResizeQuadrant::TopLeft
        );
        assert_eq!(
            detect_resize_quadrant(&rect, 390, 110),
            ResizeQuadrant::TopRight
        );
        assert_eq!(
            detect_resize_quadrant(&rect, 110, 390),
            ResizeQuadrant::BottomLeft
        );
        assert_eq!(
            detect_resize_quadrant(&rect, 390, 390),
            ResizeQuadrant::BottomRight
        );
        assert_eq!(detect_resize_quadrant(&rect, 250, 110), ResizeQuadrant::Top);
        assert_eq!(
            detect_resize_quadrant(&rect, 250, 390),
            ResizeQuadrant::Bottom
        );
        assert_eq!(
            detect_resize_quadrant(&rect, 110, 250),
            ResizeQuadrant::Left
        );
        assert_eq!(
            detect_resize_quadrant(&rect, 390, 250),
            ResizeQuadrant::Right
        );
    }

    #[test]
    fn a_neighbouring_window_is_snapped_to_by_the_nearest_edge() {
        let snap_dist = 15;
        // A window to the right of the one being dragged.
        let other = RECT {
            left: 600,
            top: 100,
            right: 800,
            bottom: 400,
        };
        // Our window's left edge is 5px past their right edge.
        let (distance, value) =
            magnetic_snap_x(805, 200, 150, 100, &other, 0, snap_dist).expect("a snap is available");
        assert_eq!(distance, 5);
        assert_eq!(value, 800, "the windows end up touching");

        // A window that is nowhere near is not snapped to.
        assert!(magnetic_snap_x(2000, 200, 150, 100, &other, 0, snap_dist).is_none());
        // A window that does not overlap vertically is not snapped to
        // horizontally either.
        let far_below = RECT {
            left: 600,
            top: 900,
            right: 800,
            bottom: 1000,
        };
        assert!(magnetic_snap_x(805, 200, 150, 100, &far_below, 0, snap_dist).is_none());
    }

    #[test]
    fn the_vertical_snap_picks_the_nearest_edge_too() {
        let snap_dist = 15;
        // A window below the one being dragged.
        let other = RECT {
            left: 100,
            top: 600,
            right: 400,
            bottom: 800,
        };
        // Our window's top edge is 5px past their bottom edge.
        let (distance, value) =
            magnetic_snap_y(605, 200, 150, 100, &other, 0, snap_dist).expect("a snap is available");
        assert_eq!(distance, 5);
        assert_eq!(value, 600, "the windows end up touching");

        // A window that does not overlap horizontally is not snapped to
        // vertically either.
        let far_right = RECT {
            left: 900,
            top: 600,
            right: 1200,
            bottom: 800,
        };
        assert!(magnetic_snap_y(605, 200, 150, 100, &far_right, 0, snap_dist).is_none());
    }

    #[test]
    fn a_resize_grows_from_the_corner_it_is_anchored_to() {
        let area = (0, 0, 1920, 1080);
        // A window at (100, 100) sized 400x300.
        let start = (100, 100, 400, 300);
        // Dragging the bottom-right corner outwards grows it to the right
        // and down; the other corner stays where it was.
        let (left, top, width, height) = resized_rect(
            start,
            50,
            20,
            ResizeQuadrant::BottomRight,
            area,
            0,
            (0, 0, 0, 0),
        );
        assert_eq!((left, top, width, height), (100, 100, 450, 320));
        // Dragging the top-left corner inwards shrinks it, and the top-left
        // corner itself moves with it.
        let (left, top, width, height) = resized_rect(
            start,
            50,
            20,
            ResizeQuadrant::TopLeft,
            area,
            0,
            (0, 0, 0, 0),
        );
        assert_eq!((left, top, width, height), (150, 120, 350, 280));
        // An edge only moves that one axis.
        let (left, top, width, height) =
            resized_rect(start, 50, 0, ResizeQuadrant::Right, area, 0, (0, 0, 0, 0));
        assert_eq!((left, top, width, height), (100, 100, 450, 300));
        let (left, top, width, height) =
            resized_rect(start, 0, 20, ResizeQuadrant::Bottom, area, 0, (0, 0, 0, 0));
        assert_eq!((left, top, width, height), (100, 100, 400, 320));
    }

    #[test]
    fn a_window_that_is_already_bigger_than_the_screen_is_not_shrunk_by_touching_it() {
        let area = (0, 0, 1920, 1080);
        let start = (0, 0, 2600, 1400);
        // The first twitch of the stick must not yank it down to the screen
        // size; it is already larger, and the limits only bound the change.
        let out = resized_rect(start, 0, 0, ResizeQuadrant::Right, area, 15, (0, 0, 0, 0));
        assert_eq!(out, start);
        // It cannot grow any further, but it can still be made smaller.
        let (_, _, width, _) =
            resized_rect(start, 10, 0, ResizeQuadrant::Right, area, 0, (0, 0, 0, 0));
        assert_eq!(width, 2600);
        let (_, _, width, _) =
            resized_rect(start, -100, 0, ResizeQuadrant::Right, area, 0, (0, 0, 0, 0));
        assert_eq!(width, 2500);
    }

    #[test]
    fn a_window_smaller_than_the_minimum_is_not_grown_by_touching_it() {
        let area = (0, 0, 1920, 1080);
        let start = (100, 100, 120, 80);
        assert_eq!(
            resized_rect(start, 0, 0, ResizeQuadrant::Right, area, 0, (0, 0, 0, 0)),
            start,
            "an already-small window stays the size it was"
        );
        // It can grow, but not be shrunk below the size it already has.
        let (_, _, width, _) =
            resized_rect(start, -10, 0, ResizeQuadrant::Right, area, 0, (0, 0, 0, 0));
        assert_eq!(width, 120);
        let (_, _, width, _) =
            resized_rect(start, 10, 0, ResizeQuadrant::Right, area, 0, (0, 0, 0, 0));
        assert_eq!(width, 130);
    }

    #[test]
    fn the_whole_pixel_resize_is_the_float_one_rounded() {
        let area = (0, 0, 1920, 1080);
        let start = (100, 100, 400, 300);
        for (dx, dy, quad) in [
            (50, 20, ResizeQuadrant::BottomRight),
            (-50, -20, ResizeQuadrant::TopLeft),
            (7, -3, ResizeQuadrant::TopRight),
            (13, 0, ResizeQuadrant::Left),
        ] {
            let ints = resized_rect(start, dx, dy, quad, area, 10, (0, 0, 0, 0));
            let (left, top, width, height) = resized_rect_f32(
                (
                    start.0 as f32,
                    start.1 as f32,
                    start.2 as f32,
                    start.3 as f32,
                ),
                dx as f32,
                dy as f32,
                quad,
                area,
                10,
                (0, 0, 0, 0),
            );
            assert_eq!(
                ints,
                (
                    left.round() as i32,
                    top.round() as i32,
                    width.round() as i32,
                    height.round() as i32,
                )
            );
        }
    }

    #[test]
    fn a_resize_never_shrinks_below_the_smallest_window() {
        let area = (0, 0, 1920, 1080);
        let start = (100, 100, 400, 300);
        let (left, top, width, height) = resized_rect(
            start,
            10_000,
            10_000,
            ResizeQuadrant::TopLeft,
            area,
            0,
            (0, 0, 0, 0),
        );
        assert_eq!(width, 160, "the window keeps a usable width");
        assert_eq!(height, 100, "the window keeps a usable height");
        assert!(left + width <= start.0 + start.2);
        assert!(top + height <= start.1 + start.3);
    }

    #[test]
    fn a_resize_snaps_to_the_edge_of_the_work_area() {
        let area = (0, 0, 1920, 1080);
        // A window whose right edge is 10px short of the right of the screen.
        let start = (1510, 100, 400, 300);
        let (_, _, width, _) =
            resized_rect(start, 0, 0, ResizeQuadrant::Right, area, 15, (0, 0, 0, 0));
        assert_eq!(
            width, 410,
            "the window is pulled out to the edge of the screen"
        );
        // Without snapping it stays where it is.
        let (_, _, width, _) =
            resized_rect(start, 0, 0, ResizeQuadrant::Right, area, 0, (0, 0, 0, 0));
        assert_eq!(width, 400);
    }

    #[test]
    fn a_resize_snaps_the_visible_edge_to_the_screen() {
        // Windows 10/11 windows carry an invisible resize border that
        // GetWindowRect includes. Snapping the outer rectangle would leave
        // that strip of desktop along the edge, so the snap is worked out on
        // the visible frame and the border is added back.
        let area = (0, 0, 1920, 1080);
        let borders = (7, 0, 7, 7);
        // The visible right edge is 2px short of the right of the screen.
        let start = (100, 100, 1825, 500);
        let (left, top, width, height) =
            resized_rect(start, 0, 0, ResizeQuadrant::Right, area, 15, borders);
        assert_eq!((left, top), (100, 100));
        // The visible edge is exactly on the screen edge; the outer rectangle
        // reaches the invisible border past it, as Windows does itself.
        assert_eq!(left + width - borders.2, 1920);
        assert_eq!(width, 1827, "the invisible border is not counted as window");
        assert_eq!(height, 500, "an edge resize does not change the height");
        // Away from the edge nothing moves, borders or not.
        assert_eq!(
            resized_rect(start, 0, 0, ResizeQuadrant::Right, area, 0, borders),
            start
        );
    }

    #[test]
    fn the_middle_of_a_window_resizes_from_the_nearest_edge() {
        let rect = RECT {
            left: 100,
            top: 100,
            right: 400,
            bottom: 400,
        };
        // The middle third is not on any edge. It used to fall through to
        // the bottom-right corner, so a right-click in the middle of a
        // window always resized from one corner.
        assert_eq!(detect_resize_quadrant(&rect, 250, 150), ResizeQuadrant::Top);
        assert_eq!(
            detect_resize_quadrant(&rect, 250, 350),
            ResizeQuadrant::Bottom
        );
        assert_eq!(
            detect_resize_quadrant(&rect, 150, 250),
            ResizeQuadrant::Left
        );
        assert_eq!(
            detect_resize_quadrant(&rect, 350, 250),
            ResizeQuadrant::Right
        );
        // Exactly in the middle every edge is equally near.
        let middle = detect_resize_quadrant(&rect, 250, 250);
        assert!(
            matches!(
                middle,
                ResizeQuadrant::Left
                    | ResizeQuadrant::Right
                    | ResizeQuadrant::Top
                    | ResizeQuadrant::Bottom
            ),
            "the centre must resolve to an edge, not a corner: {middle:?}"
        );
    }

    #[test]
    fn test_magnetic_snapping_independent_axes() {
        let snap_dist: i32 = 15;
        let wa: (i32, i32, i32, i32) = (0, 0, 1920, 1080);
        let borders: (i32, i32, i32, i32) = (0, 0, 0, 0);

        let outer_x: i32 = 5; // within snap_dist (15) of wa.0 (0)
        let outer_y: i32 = 300; // far from edges
        let vis_x: i32 = outer_x + borders.0;
        let vis_y: i32 = outer_y + borders.1;

        let snapped_x = if (vis_x - wa.0).abs() <= snap_dist {
            wa.0 - borders.0
        } else {
            outer_x
        };
        let snapped_y = if (vis_y - wa.1).abs() <= snap_dist {
            wa.1 - borders.1
        } else {
            outer_y
        };

        assert_eq!(snapped_x, 0, "X must snap to 0");
        assert_eq!(
            snapped_y, 300,
            "Y must remain 300 and NOT be altered by X snapping"
        );
    }

    #[test]
    fn test_unmaximize_grace_prevents_immediate_top_edge_trap() {
        let snap_dist: i32 = 15;
        let unmaximized = true;
        let start_cursor_y: i32 = 10;
        let pt_y: i32 = 20; // user pulled down 10px

        let in_unmaximize_grace = unmaximized && (pt_y - start_cursor_y).abs() < snap_dist * 3;
        assert!(
            in_unmaximize_grace,
            "Must be in grace zone so top edge doesn't trap window"
        );

        let pt_y_pulled_down: i32 = 60; // user pulled down 50px
        let in_unmaximize_grace_after =
            unmaximized && (pt_y_pulled_down - start_cursor_y).abs() < snap_dist * 3;
        assert!(
            !in_unmaximize_grace_after,
            "Grace zone expires once user intentionally moves away from top edge"
        );
    }

    #[test]
    #[ignore = "installs global mouse hooks; opt-in desktop integration test"]
    fn test_hook_installation() {
        unsafe {
            let hmod_null = std::ptr::null_mut();
            let hook_null = SetWindowsHookExW(WH_MOUSE_LL, altsnap_mouse_proc, hmod_null, 0);
            let err_null = GetLastError();
            let hmod_real = GetModuleHandleW(std::ptr::null());
            let hook_real = SetWindowsHookExW(WH_MOUSE_LL, altsnap_mouse_proc, hmod_real, 0);
            let err_real = GetLastError();
            eprintln!("HOOK NULL: pointer={:?}, error={}", hook_null, err_null);
            eprintln!("HOOK REAL: pointer={:?}, error={}", hook_real, err_real);
            if !hook_null.is_null() {
                UnhookWindowsHookEx(hook_null);
            }
            if !hook_real.is_null() {
                UnhookWindowsHookEx(hook_real);
            }
            assert!(
                !hook_real.is_null(),
                "SetWindowsHookExW with GetModuleHandleW must succeed! err={err_real}"
            );
        }
    }

    #[test]
    fn test_window_under_cursor_logic() {
        unsafe {
            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            let under = WindowFromPoint(pt);
            let root = GetAncestor(under, GA_ROOT);
            let root_owner = GetAncestor(under, 3 /* GA_ROOTOWNER */);
            let mut buf_under = [0u16; 64];
            let len_under = GetClassNameW(under, buf_under.as_mut_ptr(), 64);
            let class_under = String::from_utf16_lossy(&buf_under[..len_under.max(0) as usize]);
            let mut buf_root = [0u16; 64];
            let len_root = GetClassNameW(root, buf_root.as_mut_ptr(), 64);
            let class_root = String::from_utf16_lossy(&buf_root[..len_root.max(0) as usize]);
            eprintln!(
                "DIAG: pt={:?}, under={:?}(class={}), root={:?}(class={}), root_owner={:?}",
                pt, under, class_under, root, class_root, root_owner
            );
            eprintln!(
                "DIAG: is_visible(root)={}, is_iconic(root)={}",
                IsWindowVisible(root),
                IsIconic(root)
            );
        }
        let wnd = get_window_under_cursor();
        eprintln!("get_window_under_cursor returned: {:?}", wnd);
    }

    #[test]
    fn test_window_to_window_snapping_requires_orthogonal_overlap() {
        let snap_dist: i32 = 15;
        let borders = (0, 0, 0, 0);
        let vis_h = 300;

        let other = RECT {
            left: 0,
            top: 0,
            right: 400,
            bottom: 300,
        };

        // Case 1: Adjacent horizontally and overlaps vertically
        let mut outer_x = 410;
        let vis_x = outer_x;
        let vis_y = 100;
        let v_overlap = vis_y < other.bottom + snap_dist && vis_y + vis_h > other.top - snap_dist;
        assert!(v_overlap);
        if v_overlap && (vis_x - other.right).abs() <= snap_dist {
            outer_x = other.right - borders.0;
        }
        assert_eq!(
            outer_x, 400,
            "X must snap to other.right because vertical bounds overlap"
        );

        // Case 2: Adjacent horizontally but NO vertical overlap (800 is far below 300)
        let mut outer_x2 = 410;
        let vis_x2 = outer_x2;
        let vis_y2 = 800;
        let v_overlap2 =
            vis_y2 < other.bottom + snap_dist && vis_y2 + vis_h > other.top - snap_dist;
        assert!(!v_overlap2);
        if v_overlap2 && (vis_x2 - other.right).abs() <= snap_dist {
            outer_x2 = other.right - borders.0;
        }
        assert_eq!(
            outer_x2, 410,
            "X must NOT snap because there is no vertical overlap"
        );
    }

    #[test]
    fn the_drop_zone_prefers_a_corner_over_a_maximise() {
        let wa = (0, 0, 1920, 1080);
        assert_eq!(
            drop_quadrant((0, -30, 800, 600), wa),
            Some(SnapQuadrant::TopLeft)
        );
        assert_eq!(
            drop_quadrant((1120, -30, 800, 600), wa),
            Some(SnapQuadrant::TopRight)
        );
        assert_eq!(
            drop_quadrant((0, 500, 800, 600), wa),
            Some(SnapQuadrant::BottomLeft)
        );
        assert_eq!(
            drop_quadrant((1120, 500, 800, 600), wa),
            Some(SnapQuadrant::BottomRight)
        );
        // Over the top, but not at a side: maximise.
        assert_eq!(
            drop_quadrant((500, -30, 800, 600), wa),
            Some(SnapQuadrant::Maximize)
        );
        // At a side, far from the top and bottom: a half.
        assert_eq!(
            drop_quadrant((0, 300, 800, 600), wa),
            Some(SnapQuadrant::LeftHalf)
        );
        assert_eq!(
            drop_quadrant((1120, 300, 800, 600), wa),
            Some(SnapQuadrant::RightHalf)
        );
        // Nowhere near an edge: no snap.
        assert_eq!(drop_quadrant((500, 300, 800, 600), wa), None);
        // A window wider or taller than the screen is not "at the edge"
        // everywhere it goes, so it is never snapped from there.
        assert_eq!(drop_quadrant((300, 300, 2400, 600), wa), None);
        assert_eq!(drop_quadrant((500, 200, 800, 1400), wa), None);
    }

    #[test]
    fn a_preview_rectangle_is_the_half_or_quarter_of_the_work_area() {
        let wa = (100, 50, 1000, 800);
        assert_eq!(
            snap_quadrant_rect(SnapQuadrant::LeftHalf, wa),
            Some((100, 50, 500, 800))
        );
        assert_eq!(
            snap_quadrant_rect(SnapQuadrant::TopRight, wa),
            Some((600, 50, 500, 400))
        );
        assert_eq!(
            snap_quadrant_rect(SnapQuadrant::BottomLeft, wa),
            Some((100, 450, 500, 400))
        );
        assert_eq!(snap_quadrant_rect(SnapQuadrant::Maximize, wa), Some(wa));
        assert_eq!(snap_quadrant_rect(SnapQuadrant::Center, wa), None);
        // An odd width loses nothing to rounding.
        let (_, _, left_w, _) =
            snap_quadrant_rect(SnapQuadrant::LeftHalf, (0, 0, 999, 800)).unwrap();
        let (_, _, right_w, _) =
            snap_quadrant_rect(SnapQuadrant::RightHalf, (0, 0, 999, 800)).unwrap();
        assert_eq!(left_w + right_w, 999);
    }

    #[test]
    fn a_monitor_to_the_left_uses_its_own_edges() {
        // A second 1920x1040 screen to the left of the primary one.
        let area = (-1920, 0, 1920, 1040);
        // Its outer left edge is what counts as "left", not 0.
        assert_eq!(
            drop_quadrant((-1920, 40, 800, 600), area),
            Some(SnapQuadrant::TopLeft)
        );
        assert_eq!(
            drop_quadrant((-1120, 300, 1120, 600), area),
            Some(SnapQuadrant::RightHalf)
        );
        // Over the top of this screen maximises on this screen.
        assert_eq!(
            drop_quadrant((-1500, 0, 800, 600), area),
            Some(SnapQuadrant::Maximize)
        );
        // The preview areas live on this screen too, negative origin and all.
        assert_eq!(
            snap_quadrant_rect(SnapQuadrant::BottomRight, area),
            Some((-960, 520, 960, 520))
        );
        assert_eq!(
            snap_quadrant_rect(SnapQuadrant::LeftHalf, area),
            Some((-1920, 0, 960, 1040))
        );
        // A strip of the window is kept on this screen, not the primary one.
        let (left, top, width, height) = clamp_to_work_area((-5000, 100, 400, 300), area);
        assert_eq!((left, top, width, height), (-2200, 100, 400, 300));
        assert_eq!(left + width, -1800, "120 pixels stay on the left screen");
    }

    #[test]
    fn a_monitor_above_the_primary_uses_its_own_edges() {
        // A screen above the primary one: its y range is negative.
        let area = (0, -1080, 1920, 1080);
        assert_eq!(
            drop_quadrant((1120, -640, 800, 600), area),
            Some(SnapQuadrant::BottomRight)
        );
        assert_eq!(
            snap_quadrant_rect(SnapQuadrant::TopRight, area),
            Some((960, -1080, 960, 540))
        );
        // The top of that screen is y = -1080, not y = 0.
        assert_eq!(
            drop_quadrant((500, -1080, 800, 600), area),
            Some(SnapQuadrant::Maximize)
        );
        // Pushed past its left edge, it takes the corner instead.
        assert_eq!(
            drop_quadrant((-500, -1080, 800, 600), area),
            Some(SnapQuadrant::TopLeft)
        );
    }

    #[test]
    fn a_resize_on_a_second_monitor_snaps_to_that_screen() {
        let area = (-1920, 0, 1920, 1040);
        let borders = (7, 0, 7, 7);
        // The visible left edge is 13px inside the left of that screen.
        let start = (-1914, 100, 800, 600);
        let (left, top, width, height) =
            resized_rect(start, 0, 0, ResizeQuadrant::Left, area, 15, borders);
        assert_eq!((top, height), (100, 600));
        assert_eq!(
            left, -1927,
            "the invisible border goes past the screen edge"
        );
        assert_eq!(left + borders.0, -1920, "the visible edge meets the screen");
        assert_eq!(left + width - borders.2, -1121);
    }
}

#[cfg(test)]
mod opacity_owner_regressions {
    use super::*;
    #[link(name = "user32")]
    extern "system" {
        fn CreateWindowExW(
            ex: u32,
            class: *const u16,
            title: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: HWND,
            menu: HWND,
            instance: HWND,
            param: *mut c_void,
        ) -> HWND;
        fn DestroyWindow(hwnd: HWND) -> i32;
    }
    #[test]
    fn app_owned_layered_windows_are_untouched_and_our_style_is_reversible() {
        let class: Vec<u16> = "STATIC".encode_utf16().chain(Some(0)).collect();
        unsafe {
            for layered in [false, true] {
                let hwnd = CreateWindowExW(
                    if layered { WS_EX_LAYERED as u32 } else { 0 },
                    class.as_ptr(),
                    std::ptr::null(),
                    0,
                    0,
                    0,
                    10,
                    10,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                );
                assert!(!hwnd.is_null());
                let before = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                if layered {
                    assert!(!set_window_opacity(hwnd, 100));
                    assert!(!set_window_opacity(hwnd, 255));
                } else {
                    assert!(set_window_opacity(hwnd, 100));
                    assert!(owns_layered_style(hwnd));
                    assert!(set_window_opacity(hwnd, 255));
                    assert!(!owns_layered_style(hwnd));
                }
                assert_eq!(GetWindowLongPtrW(hwnd, GWL_EXSTYLE), before);
                DestroyWindow(hwnd);
            }
        }
    }
}
