//! Window control logic extracted from the controller engine.
//! State ownership stays in the parent Engine; no new workers or locks.

use super::*;

impl Engine {
    /// The dead zone of the stick a binding is attached to, so rescaling or
    /// rebinding window control to the left stick still respects its own zone.
    pub(super) fn stick_dead_zone(&self, input: Input) -> f32 {
        match input {
            Input::LeftStick => self.config.controller.left_stick_dead_zone as f32,
            _ => self.config.controller.right_stick_dead_zone as f32,
        }
    }

    /// Enter the window layer: release anything the normal bindings held so no
    /// key or mouse button can stick, then take over until a bumper is released.
    pub(super) fn enter_window_layer(&mut self, buttons: u16) {
        // Drag lock holds the real left button down; window mode must not start
        // with a click in flight.
        if self.drag_locked {
            mouse::button_up(mouse::MouseButton::Left);
            self.drag_locked = false;
        }
        self.release_layer_entry();
        self.window_layer = true;
        self.window_prev_buttons = buttons;
        self.window_suppress_buttons = 0;
        self.window_drag_armed = false;
        self.window_resize_armed = false;
        self.bumper_gate.reset();
        self.back_start_gate.reset();
        self.rumble_pulse(12000, 14000, 0.05);
        crate::osd::show_info(
            "▣",
            &crate::osd::tr("Window mode", "وضع النوافذ"),
            &crate::osd::tr(
                "R stick moves · L stick resizes · D-pad snaps",
                "اليمنى تحريك · اليسرى تحجيم · الأسهم محاذاة",
            ),
        );
    }

    /// Leave the window layer, putting down any window being moved or resized
    /// before the stick is let go, and ignoring whatever is held until it is
    /// released.
    pub(super) fn exit_window_layer(&mut self, buttons: u16) {
        // Dropping the gesture here rather than feeding it a centred stick:
        // the release is deliberately delayed (see `ReleaseTimer`), and a
        // gesture that outlived the layer would be picked up again, still
        // holding the old window, on the next entry.
        self.end_window_gesture();
        crate::snap_overlay::hide();
        self.release_layer_entry();
        self.window_layer = false;
        self.window_prev_buttons = 0;
        self.window_suppress_buttons = buttons;
        self.bumper_gate.reset();
        self.back_start_gate.reset();
    }

    pub(super) fn release_layer_entry(&mut self) {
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
    }

    /// Put a moved or resized window back where it was picked up and drop the
    /// gesture. Unlike letting the stick go, this does not snap.
    pub(super) fn cancel_window_gesture(&mut self) -> bool {
        fn restore(hwnd: usize, rect: (i32, i32, i32, i32)) {
            unsafe {
                #[link(name = "user32")]
                extern "system" {
                    fn SetWindowPos(
                        hWnd: *mut std::ffi::c_void,
                        after: *mut std::ffi::c_void,
                        x: i32,
                        y: i32,
                        cx: i32,
                        cy: i32,
                        flags: u32,
                    ) -> i32;
                }
                SetWindowPos(
                    hwnd as _,
                    std::ptr::null_mut(),
                    rect.0,
                    rect.1,
                    rect.2.max(1),
                    rect.3.max(1),
                    0x0004 /* SWP_NOZORDER */ | 0x0010 /* SWP_NOACTIVATE */
                        | 0x4000, /* SWP_ASYNCWINDOWPOS */
                );
            }
        }

        /// A window that was maximized when it was picked up has nothing to
        /// restore to a rectangle: put it back maximized instead.
        fn put_back(hwnd: usize, was_zoomed: bool, rect: (i32, i32, i32, i32)) {
            if was_zoomed {
                crate::altsnap::snap_window(hwnd as _, crate::altsnap::SnapQuadrant::Maximize);
            } else {
                restore(hwnd, rect);
            }
        }

        self.recent_window = None;
        if let Some(state) = self.stick_drag_state.take() {
            put_back(state.hwnd, state.was_zoomed, state.start);
            // Require the stick to be centred again, or the still-deflected
            // one would pick a window straight back up.
            self.window_drag_armed = false;
            self.window_resize_armed = false;
            crate::snap_overlay::hide();
            crate::osd::show_info(
                "↺",
                &crate::osd::tr("Move cancelled", "أُلغي التحريك"),
                &crate::osd::tr("Window put back", "أُعيدت النافذة"),
            );
            return true;
        }
        if let Some(state) = self.stick_resize_state.take() {
            put_back(state.hwnd, state.was_zoomed, state.origin);
            self.window_drag_armed = false;
            self.window_resize_armed = false;
            crate::snap_overlay::hide();
            crate::osd::show_info(
                "↺",
                &crate::osd::tr("Resize cancelled", "أُلغي تغيير الحجم"),
                &crate::osd::tr("Window put back", "أُعيدت النافذة"),
            );
            return true;
        }
        false
    }

    /// The window the layer is working on, if there is one.
    ///
    /// A gesture wins over the pointer: while a window is being resized, the
    /// edge moves away from the pointer, and an action meant for that window
    /// must not land on whatever happens to be under the pointer by then.
    pub(super) fn window_layer_target(&self) -> Option<usize> {
        self.stick_drag_state
            .as_ref()
            .map(|state| state.hwnd)
            .or_else(|| self.stick_resize_state.as_ref().map(|state| state.hwnd))
            .or_else(|| crate::altsnap::get_window_under_cursor().map(|hwnd| hwnd as usize))
    }

    /// Drop a stick gesture without putting the window back.
    ///
    /// Used when another action has just moved or closed the window: the
    /// held rectangle is stale, and the gesture would drag the window back.
    /// The stick has to be centred again before it can pick a window up.
    pub(super) fn end_window_gesture(&mut self) {
        let active = self.stick_drag_state.is_some() || self.stick_resize_state.is_some();
        self.stick_drag_state = None;
        self.stick_resize_state = None;
        self.recent_window = None;
        self.window_drag_armed = false;
        self.window_resize_armed = false;
        if active {
            crate::snap_overlay::hide();
        }
    }

    /// While the layer is held: sticks move/resize, face buttons and D-pad act.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn feed_window_layer(
        &mut self,
        buttons: u16,
        lx: f32,
        ly: f32,
        rx: f32,
        ry: f32,
        now: f64,
        dt: f64,
    ) {
        let pressed = buttons & !self.window_prev_buttons;
        self.window_prev_buttons = buttons;
        let idx = self.config.controller.controller_index;
        // Only look for a window when a button was actually pressed: the
        // layer is fed every frame, and the pointer lookup is a system call.
        let target = if pressed != 0 {
            self.window_layer_target()
        } else {
            None
        };
        for bit in [
            B_A,
            B_B,
            B_X,
            B_Y,
            B_START,
            B_DPAD_LEFT,
            B_DPAD_RIGHT,
            B_DPAD_UP,
            B_DPAD_DOWN,
        ] {
            if pressed & bit != 0 {
                if let Some(action) = window_layer_action(bit) {
                    on_pressed(&action, &mut self.key, &self.xinput, idx, now, None, target);
                    if window_action_changes_geometry(&action) {
                        self.end_window_gesture();
                    }
                }
            }
        }
        if pressed & B_BACK != 0 {
            self.cancel_window_gesture();
        }
        let left_zone = self.stick_dead_zone(Input::LeftStick);
        let right_zone = self.stick_dead_zone(Input::RightStick);
        if !self.window_drag_armed && (rx * rx + ry * ry).sqrt() <= right_zone {
            self.window_drag_armed = true;
        }
        if !self.window_resize_armed && (lx * lx + ly * ly).sqrt() <= left_zone {
            self.window_resize_armed = true;
        }
        // A stick that has not been centred yet is fed nothing, so it cannot
        // grab a window; the other stick is unaffected.
        let drag = if self.window_drag_armed {
            (rx, ry)
        } else {
            (0.0, 0.0)
        };
        let resize = if self.window_resize_armed {
            (lx, ly)
        } else {
            (0.0, 0.0)
        };
        // Only one window is handled at a time. Both sticks used to feed
        // their own window state every frame: moving and resizing then
        // fought over the same window, and after a move the resize picked
        // its edge from the cursor, which the move had parked on the
        // title bar. Whichever stick picked a window up first keeps it
        // until it is let go.
        if self.stick_drag_state.is_some() {
            self.window_drag(drag, dt, right_zone);
            self.window_resize((0.0, 0.0), dt, left_zone);
        } else if self.stick_resize_state.is_some() {
            self.window_resize(resize, dt, left_zone);
            self.window_drag((0.0, 0.0), dt, right_zone);
        } else {
            self.window_drag(drag, dt, right_zone);
            if self.stick_drag_state.is_none() {
                self.window_resize(resize, dt, left_zone);
            }
        }
    }

    pub(super) fn feed_stick(&mut self, action: &Action, axes: (f32, f32), dt: f64, input: Input) {
        match action {
            Action::MouseMove { inverted } => {
                let inverted = *inverted;
                self.mouse_move(axes, dt, inverted);
            }
            Action::MouseScroll { flip_y } => {
                // Either the binding or the global override may request the flip.
                self.mouse_scroll(axes, dt, *flip_y != self.config.mouse.scroll_flip_y)
            }
            Action::WindowDrag => {
                // The same one-window rule as the window layer: when both
                // sticks are bound to window actions, the first one to pick a
                // window up keeps it.
                let axes = if self.stick_resize_state.is_some() {
                    (0.0, 0.0)
                } else {
                    axes
                };
                self.window_drag(axes, dt, self.stick_dead_zone(input));
            }
            Action::WindowResize => {
                let axes = if self.stick_drag_state.is_some() {
                    (0.0, 0.0)
                } else {
                    axes
                };
                self.window_resize(axes, dt, self.stick_dead_zone(input));
            }
            _ => {}
        }
    }

    /// Where a window is now, as (left, top, width, height).
    pub(super) fn window_rect_of(hwnd: usize) -> Option<(i32, i32, i32, i32)> {
        unsafe {
            #[link(name = "user32")]
            extern "system" {
                fn GetWindowRect(
                    hWnd: *mut std::ffi::c_void,
                    lpRect: *mut crate::altsnap::RECT,
                ) -> i32;
            }
            let mut rect = crate::altsnap::RECT::default();
            if GetWindowRect(hwnd as _, &mut rect) == 0 {
                return None;
            }
            Some((
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
            ))
        }
    }

    /// The window an action was aimed at by the caller, if it is still alive.
    ///
    /// While a window is being moved or resized, the pointer can drift off it
    /// (a resize grows away from the pointer), so the layer hands the actions
    /// the window it is working on instead of looking under the pointer.
    pub(super) fn explicit_window(target: Option<usize>) -> Option<*mut std::ffi::c_void> {
        target
            .map(|hwnd| hwnd as *mut std::ffi::c_void)
            .filter(|hwnd| crate::altsnap::window_alive(*hwnd))
    }

    /// The window an action should act on: the one it was aimed at, or the
    /// one under the pointer.
    pub(super) fn action_window(target: Option<usize>) -> Option<*mut std::ffi::c_void> {
        Self::explicit_window(target).or_else(crate::altsnap::get_window_under_cursor)
    }

    /// Is the pointer inside a window's outer rectangle?
    pub(super) fn pointer_is_over(hwnd: usize) -> bool {
        let Some((px, py)) = crate::win32::get_cursor_pos() else {
            return false;
        };
        Self::window_rect_of(hwnd)
            .is_some_and(|(x, y, w, h)| px >= x && px < x + w && py >= y && py < y + h)
    }

    /// The window a stick should pick up now.
    ///
    /// The window worked on last wins while it is still alive and the pointer
    /// is still on it: letting go leaves the pointer there, so the next push
    /// means "carry on with this one". Only then is the window under the
    /// pointer consulted, which is what a fresh look at the screen should do.
    pub(super) fn window_to_grab(&self) -> Option<usize> {
        if let Some(hwnd) = recently_used(self.recent_window, std::time::Instant::now()) {
            if Self::window_is_live(hwnd) && Self::pointer_is_over(hwnd) {
                return Some(hwnd);
            }
        }
        crate::altsnap::get_window_under_cursor().map(|hwnd| hwnd as usize)
    }

    /// Put the pointer back on the window it was working on, if it drifted off.
    pub(super) fn keep_pointer_on(hwnd: usize) {
        if Self::pointer_is_over(hwnd) {
            return;
        }
        if let Some((x, y, w, h)) = Self::window_rect_of(hwnd) {
            crate::win32::set_cursor_pos(x + w / 2, y + h / 2);
        }
    }

    /// Is the window exactly where the gesture wants it, and was that already
    /// the last thing it was asked for?
    ///
    /// A window that is being held still would otherwise be sent a
    /// `SetWindowPos` on every frame, which is a context switch into the
    /// window's process for no change at all.
    pub(super) fn window_is_already_there(
        actual: (i32, i32, i32, i32),
        intent: (i32, i32, i32, i32),
        asked: (i32, i32, i32, i32),
    ) -> bool {
        actual == intent && asked == intent
    }

    /// The free position after the screen clamp has had its say.
    ///
    /// The drawn position is a whole pixel, but the free position is not: the
    /// fraction is what makes a slow stick move the window smoothly instead
    /// of in one-pixel steps. Only the clamp's correction is carried back.
    pub(super) fn clamp_free_position(
        free: (f32, f32),
        display: (i32, i32),
        clamped: (i32, i32),
    ) -> (f32, f32) {
        (
            free.0 + (clamped.0 - display.0) as f32,
            free.1 + (clamped.1 - display.1) as f32,
        )
    }

    /// Is this still a window that can be moved or resized?
    pub(super) fn window_is_live(hwnd: usize) -> bool {
        unsafe {
            #[link(name = "user32")]
            extern "system" {
                fn IsWindow(hWnd: *mut std::ffi::c_void) -> i32;
                fn IsIconic(hWnd: *mut std::ffi::c_void) -> i32;
                fn IsZoomed(hWnd: *mut std::ffi::c_void) -> i32;
            }
            // A window that became maximized mid-gesture would ignore the
            // move/resize requests and keep the sync loop waiting forever.
            IsWindow(hwnd as _) != 0 && IsIconic(hwnd as _) == 0 && IsZoomed(hwnd as _) == 0
        }
    }

    /// Where the magnet puts a window edge, if it is holding.
    ///
    /// `pos` and `size` are the visible rectangle, and `leading` selects the
    /// left/top edge rather than the right/bottom one. The magnet holds while
    /// the edge is inside the band and the stick is not pulling away from the
    /// edge. It is only ever applied to the frame that is drawn: the free
    /// position keeps moving underneath, so pushing on takes the window past
    /// the edge to the next monitor.
    ///
    /// `held` says that the edge was already lined up on the last frame. A
    /// held edge uses `hold_band` instead of `band` and keeps its grip even
    /// while the stick pulls away, so the window has to be pulled out a
    /// little before it comes off; a fresh edge still only grips when the
    /// window is pushed into it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn magnet_edge(
        pos: f32,
        size: f32,
        work_start: f32,
        work_end: f32,
        delta: f32,
        band: f32,
        hold_band: f32,
        leading: bool,
        held: bool,
    ) -> Option<f32> {
        let reach = if held { hold_band } else { band };
        if leading {
            let near = pos >= work_start && pos - work_start <= reach;
            (near && (delta <= 0.0 || held)).then_some(work_start)
        } else {
            let end = pos + size;
            let near = end <= work_end && work_end - end <= reach;
            (near && (delta >= 0.0 || held)).then_some(work_end - size)
        }
    }

    /// The visible frame with the screen edges it has gripped applied.
    ///
    /// `vis` is the free visible rectangle, `work` the work area and `delta`
    /// the movement of this frame. The band grows with the movement, because
    /// a window can travel further in one frame than a fixed band is wide,
    /// and it would be jumped over at speed. Once one axis is gripped the
    /// other is caught from a wider corner band, so a window aimed at a
    /// corner sticks there instead of sliding past it.
    ///
    /// `held` says which axes were already lined up with an edge; those are
    /// only released once the free position is pulled a little further out
    /// (see `magnet_edge`), which is what makes the grip feel like a plug
    /// that needs a real pull rather than a nudge.
    pub(super) fn magnet_frame(
        vis: (f32, f32, f32, f32),
        work: (f32, f32, f32, f32),
        delta: (f32, f32),
        snap: f32,
        held: (bool, bool),
    ) -> (f32, f32) {
        let (vx, vy, vw, vh) = vis;
        let (wx, wy, ww, wh) = work;
        let (dx, dy) = delta;
        let (wr, wb) = (wx + ww, wy + wh);
        let band_x = snap.max(dx.abs() * 1.5).max(1.0);
        let band_y = snap.max(dy.abs() * 1.5).max(1.0);
        let corner_x = (snap * 2.5).max(band_x * 1.5);
        let corner_y = (snap * 2.5).max(band_y * 1.5);
        // How far a lined-up edge lets the free position be pulled away
        // before it lets go. Relative to the snap distance, so a wide band is
        // not held by a narrow one, but never so small that a single nudge
        // frame tears the window off.
        let hold_band = snap + (snap * 0.8).max(6.0);
        let axis =
            |pos: f32, size: f32, start: f32, end: f32, delta: f32, band: f32, held: bool| {
                Self::magnet_edge(pos, size, start, end, delta, band, hold_band, true, held)
                    .or_else(|| {
                        Self::magnet_edge(
                            pos, size, start, end, delta, band, hold_band, false, held,
                        )
                    })
            };
        let x = axis(vx, vw, wx, wr, dx, band_x, held.0);
        let y = axis(vy, vh, wy, wb, dy, band_y, held.1);
        let x = match (x, y) {
            (None, Some(_)) => axis(vx, vw, wx, wr, dx, corner_x, held.0),
            _ => x,
        };
        let y = match (x, y) {
            (Some(_), None) => axis(vy, vh, wy, wb, dy, corner_y, held.1),
            _ => y,
        };
        (x.unwrap_or(vx), y.unwrap_or(vy))
    }

    /// Continuous window drag / move driven by stick (native AltSnap replacement).
    pub(super) fn window_drag(&mut self, axes: (f32, f32), dt: f64, deadzone: f32) {
        let (x, y) = axes;
        let mag = (x * x + y * y).sqrt();
        // The window may have been closed (or minimised) while it was being
        // dragged. Continuing would send requests nowhere and keep warping
        // the pointer to a window that is no longer there.
        if self
            .stick_drag_state
            .as_ref()
            .is_some_and(|state| !Self::window_is_live(state.hwnd))
        {
            self.stick_drag_state = None;
            self.recent_window = None;
            self.window_grab_blocked_until =
                std::time::Instant::now() + std::time::Duration::from_millis(400);
        }
        // A window that has been picked up is only put down once the stick
        // has come back well inside the dead zone, and stayed there for a
        // moment. A stick hovering at the edge of the dead zone would
        // otherwise put the window down and pick it straight back up, and a
        // stick swept across the centre on the way to the other direction
        // dips there for only a few frames: letting go then dropped the
        // window mid-move, and the next frame picked up whatever was under
        // the lagging pointer instead of the window being moved.
        let picked_up = self.stick_drag_state.is_some();
        let mut grab_target = None;
        if !picked_up {
            if mag <= deadzone {
                return;
            }
            if std::time::Instant::now() < self.window_grab_blocked_until {
                return;
            }
            grab_target = self.window_to_grab();
        } else if let Some(state) = self.stick_drag_state.as_mut() {
            let held = crate::altsnap::still_held(mag, deadzone);
            if state.release.update(held, dt.max(0.0) as f32) {
                let hwnd = state.hwnd;
                self.stick_drag_state = None;
                Self::keep_pointer_on(hwnd);
                self.recent_window = Some((hwnd, std::time::Instant::now()));
                crate::platform::log_debug(&format!(
                    "[window] released 0x{hwnd:X} (stick centred)"
                ));
                return;
            }
        }

        let speed = 1200.0f32; // pixels/s at full deflection
        let (dx, dy) = window_stick_delta((x, y), deadzone, speed, dt);

        let state = match self.stick_drag_state.as_mut() {
            Some(s) => s,
            None => {
                let Some(hwnd) = grab_target else {
                    return;
                };
                let hwnd = hwnd as *mut std::ffi::c_void;
                crate::platform::log_debug(&format!("[window] grabbed 0x{:X}", hwnd as usize));
                unsafe {
                    #[link(name = "user32")]
                    extern "system" {
                        fn SetForegroundWindow(hWnd: *mut std::ffi::c_void) -> i32;
                        fn IsZoomed(hWnd: *mut std::ffi::c_void) -> i32;
                        fn ShowWindowAsync(hWnd: *mut std::ffi::c_void, nCmdShow: i32) -> i32;
                        fn GetWindowRect(
                            hWnd: *mut std::ffi::c_void,
                            lpRect: *mut crate::altsnap::RECT,
                        ) -> i32;
                        fn GetWindowPlacement(
                            hWnd: *mut std::ffi::c_void,
                            lpwndpl: *mut crate::altsnap::WINDOWPLACEMENT,
                        ) -> i32;
                        fn SetWindowPos(
                            hWnd: *mut std::ffi::c_void,
                            hWndInsertAfter: *mut std::ffi::c_void,
                            X: i32,
                            Y: i32,
                            cx: i32,
                            cy: i32,
                            uFlags: u32,
                        ) -> i32;
                    }
                    SetForegroundWindow(hwnd);
                    let zoomed = IsZoomed(hwnd) != 0;
                    let (win_x, win_y, win_w, win_h) = if zoomed {
                        let mut wp: crate::altsnap::WINDOWPLACEMENT = std::mem::zeroed();
                        wp.length = std::mem::size_of::<crate::altsnap::WINDOWPLACEMENT>() as u32;
                        let (mut rw, mut rh) = (960, 600);
                        if GetWindowPlacement(hwnd, &mut wp) != 0 {
                            let nw = wp.rcNormalPosition.right - wp.rcNormalPosition.left;
                            let nh = wp.rcNormalPosition.bottom - wp.rcNormalPosition.top;
                            if nw > 200 && nh > 150 {
                                rw = nw;
                                rh = nh;
                            }
                        }
                        ShowWindowAsync(hwnd, 9 /* SW_RESTORE */);
                        let pt = crate::win32::get_cursor_pos().unwrap_or((500, 300));
                        let (wa_x, wa_y, wa_w, _wa_h) = crate::platform::work_area_at(pt.0, pt.1);
                        let ratio_x = if wa_w > 0 {
                            ((pt.0 - wa_x) as f32 / wa_w as f32).clamp(0.05, 0.95)
                        } else {
                            0.5
                        };
                        let x = pt.0 - (rw as f32 * ratio_x).round() as i32;
                        let y = (pt.1 - 20).max(wa_y);
                        SetWindowPos(
                            hwnd,
                            std::ptr::null_mut(),
                            x,
                            y,
                            rw,
                            rh,
                            0x0004 /* SWP_NOZORDER */ | 0x0010 /* SWP_NOACTIVATE */ | 0x4000, /* SWP_ASYNCWINDOWPOS */
                        );
                        (x, y, rw, rh)
                    } else {
                        let mut rect = crate::altsnap::RECT::default();
                        if GetWindowRect(hwnd, &mut rect) == 0 {
                            return;
                        }
                        (
                            rect.left,
                            rect.top,
                            rect.right - rect.left,
                            rect.bottom - rect.top,
                        )
                    };

                    let display_timing = crate::platform::WindowDisplayTiming::new(hwnd as usize);
                    let motion = crate::window_motion::WindowMotion::new(display_timing.hz());
                    self.stick_drag_state = Some(StickDragState {
                        hwnd: hwnd as usize,
                        motion,
                        display_timing,
                        start: (win_x, win_y, win_w, win_h),
                        was_zoomed: zoomed,
                        pos_x: win_x as f32,
                        pos_y: win_y as f32,
                        width: win_w,
                        height: win_h,
                        borders: crate::altsnap::window_borders(hwnd),
                        last_warp: Some((win_x, win_y)),
                        release: crate::stick::ReleaseTimer::default(),
                        magnet_hold: (false, false),
                        sync: WindowSync::new((win_x, win_y, win_w, win_h)),
                    });
                    // Put the pointer on the window straight away, so that
                    // letting go at once still leaves it inside and the next
                    // push picks this window up again.
                    let anchor =
                        crate::window_motion::title_anchor((win_x, win_y, win_w, win_h), 0);
                    crate::win32::set_cursor_pos(anchor.0, anchor.1);
                }
                match self.stick_drag_state.as_mut() {
                    Some(state) => state,
                    None => return,
                }
            }
        };

        state
            .motion
            .set_refresh(state.display_timing.refresh(state.hwnd));
        let (dx, dy) = state.motion.step((dx, dy), dt);
        let actual = Self::window_rect_of(state.hwnd).unwrap_or(state.sync.asked);
        // Follow the acknowledged window every time it actually moves. A
        // distance threshold made the hardware pointer jump by dozens of pixels.
        if let Some(anchor) = crate::window_motion::changed_title_anchor(
            &mut state.last_warp,
            actual,
            state.borders.1,
        ) {
            crate::win32::set_cursor_pos(anchor.0, anchor.1);
        }
        // Free movement with a light grip at the screen edges and corners:
        // there is no zone to snap to on release, and the D-pad is what snaps
        // and maximizes. The grip is applied to the drawn position only (see
        // `magnet_frame`), never written back into the free position.
        let bounded = state
            .motion
            .bound_lead((state.pos_x + dx, state.pos_y + dy), (actual.0, actual.1));
        state.pos_x = bounded.0;
        state.pos_y = bounded.1;

        let mut display_x = state.pos_x.round() as i32;
        let mut display_y = state.pos_y.round() as i32;

        // A window that is dragged off the screen cannot be picked up
        // again, so a strip of it is kept on the screen. The work area is
        // taken at the window's centre, so the window can be carried to
        // another monitor and is then kept on that one. The clamp is a hard
        // limit, so its correction is applied to the free position as well;
        // a frame that the clamp leaves alone must not be rounded into the
        // free position, or slow movement would lose its fraction every
        // frame and the window would step a pixel at a time instead of
        // gliding.
        let (wa_x, wa_y, wa_w, wa_h) = crate::platform::work_area_at(
            display_x + state.width / 2,
            display_y + state.height / 2,
        );
        let (clamped_x, clamped_y, _, _) = crate::altsnap::clamp_to_work_area(
            (display_x, display_y, state.width, state.height),
            (wa_x, wa_y, wa_w, wa_h),
        );
        let (free_x, free_y) = Self::clamp_free_position(
            (state.pos_x, state.pos_y),
            (display_x, display_y),
            (clamped_x, clamped_y),
        );
        state.pos_x = free_x;
        state.pos_y = free_y;
        display_x = clamped_x;
        display_y = clamped_y;

        // Grip the screen's edges: a window that comes up to an edge is
        // lined up with it, and stays lined up while the stick is still.
        // Pushing on carries the window past the edge to the next monitor,
        // because the magnet is only ever applied to what is drawn, never
        // written back as the window's position. A window that is already
        // lined up needs a real pull before it comes off, so a nudge does not
        // undo the line-up.
        let snap_edges = self.config.altsnap.snap_to_edges;
        let snap_dist = self.config.altsnap.snap_distance;
        if snap_edges && snap_dist > 0 {
            let (border_left, border_top, border_right, border_bottom) = state.borders;
            let vis_w = (state.width - border_left - border_right).max(1);
            let vis_h = (state.height - border_top - border_bottom).max(1);
            let free = (
                (display_x + border_left) as f32,
                (display_y + border_top) as f32,
                vis_w as f32,
                vis_h as f32,
            );
            let (mx, my) = Self::magnet_frame(
                free,
                (wa_x as f32, wa_y as f32, wa_w as f32, wa_h as f32),
                (dx, dy),
                snap_dist as f32,
                state.magnet_hold,
            );
            // Remember what is lined up now, so the next frame holds it
            // against a nudge instead of letting go at once.
            let flush = |pos: f32, size: f32, start: f32, end: f32| {
                (pos - start).abs() < 0.5 || (pos + size - end).abs() < 0.5
            };
            state.magnet_hold = (
                flush(mx, vis_w as f32, wa_x as f32, (wa_x + wa_w) as f32),
                flush(my, vis_h as f32, wa_y as f32, (wa_y + wa_h) as f32),
            );
            // A window that is already wider or taller than the screen has
            // no inside to line up from; leave that axis alone.
            let margin = snap_dist.saturating_mul(3);
            if vis_w < wa_w.saturating_sub(margin) {
                display_x = mx.round() as i32 - border_left;
            }
            if vis_h < wa_h.saturating_sub(margin) {
                display_y = my.round() as i32 - border_top;
            }
        } else {
            state.magnet_hold = (false, false);
        }

        // The window is only asked to move once it has got there. A program
        // that is slow to move its window would otherwise be given a
        // request every frame, and it would fall further and further behind
        // while the window is being dragged.
        if (state.width, state.height) != (actual.2, actual.3) {
            // Moving a window to a monitor with a different scaling factor
            // resizes it (Windows' own DPI change), and a program may resize
            // itself too. The drag never sets the size, so follow the window;
            // otherwise the clamp, the magnet and the border compensation
            // would all work from the size it used to be.
            state.width = actual.2;
            state.height = actual.3;
            state.borders = crate::altsnap::window_borders(state.hwnd as _);
        }
        // Holding the stick still used to send the window the same position
        // every frame, a context switch into the window's process for nothing.
        let intent = (display_x, display_y, state.width, state.height);
        if Self::window_is_already_there(actual, intent, state.sync.asked) {
            return;
        }
        let (ready, stalled) = state.sync.ready(actual);
        if stalled {
            // The window is not going where it is asked to go. Take it where
            // it actually is and carry on from there.
            state.pos_x = actual.0 as f32;
            state.pos_y = actual.1 as f32;
            state.width = actual.2;
            state.height = actual.3;
            state.sync.asked = actual;
            state.sync.asked_once = false;
            return;
        }
        if !ready || !state.motion.take_frame() {
            return;
        }

        unsafe {
            #[link(name = "user32")]
            extern "system" {
                fn SetWindowPos(
                    hWnd: *mut std::ffi::c_void,
                    hWndInsertAfter: *mut std::ffi::c_void,
                    X: i32,
                    Y: i32,
                    cx: i32,
                    cy: i32,
                    uFlags: u32,
                ) -> i32;
            }
            SetWindowPos(
                state.hwnd as _,
                std::ptr::null_mut(),
                display_x,
                display_y,
                0,
                0,
                0x0001 /* SWP_NOSIZE */ | 0x0004 /* SWP_NOZORDER */ | 0x0010 /* SWP_NOACTIVATE */ | 0x4000, /* SWP_ASYNCWINDOWPOS */
            );
            state.sync.asked = (display_x, display_y, state.width, state.height);
            state.sync.asked_once = true;
        }
    }

    /// Say which side a resize grabbed, and how to grow or shrink it.
    ///
    /// The outline colours the grabbed sides, but a colour alone does not
    /// tell a first-time user which way the window will move. A short toast
    /// names the side and the two directions.
    pub(super) fn announce_resize(edges: ResizeEdges) {
        let side = if crate::osd::is_arabic() {
            match (edges.left, edges.top, edges.right, edges.bottom) {
                (true, true, _, _) => "الزاوية العلوية اليسرى",
                (true, _, _, true) => "الزاوية السفلية اليسرى",
                (_, true, true, _) => "الزاوية العلوية اليمنى",
                (_, _, true, true) => "الزاوية السفلية اليمنى",
                (true, _, _, _) => "الحافة اليسرى",
                (_, true, _, _) => "الحافة العليا",
                (_, _, true, _) => "الحافة اليمنى",
                _ => "الحافة السفلى",
            }
        } else {
            match (edges.left, edges.top, edges.right, edges.bottom) {
                (true, true, _, _) => "Top-left corner",
                (true, _, _, true) => "Bottom-left corner",
                (_, true, true, _) => "Top-right corner",
                (_, _, true, true) => "Bottom-right corner",
                (true, _, _, _) => "Left edge",
                (_, true, _, _) => "Top edge",
                (_, _, true, _) => "Right edge",
                _ => "Bottom edge",
            }
        };
        crate::osd::show_info(
            "⤢",
            side,
            &crate::osd::tr("Away grows · back shrinks", "بعيداً يكبّر · للخلف يصغّر"),
        );
    }

    /// Continuous window resize from the left stick, worked the way a mouse
    /// works a border.
    ///
    /// The direction the stick is first pushed grabs a side, or the corner
    /// between two: that side stays grabbed for the gesture. Pushing the
    /// stick away from the window grows it; pulling it back shrinks it, so
    /// the window can be made smaller as easily as larger. A side stops dead
    /// at the edge of the screen it is on and cannot be pushed past it, and
    /// the window never drops below a usable minimum. Snapping and
    /// maximizing are the D-pad's job.
    pub(super) fn window_resize(&mut self, axes: (f32, f32), dt: f64, deadzone: f32) {
        let (x, y) = axes;
        let mag = (x * x + y * y).sqrt();
        let release = deadzone.max(1.0) * 0.55;
        // The window may have been closed (or minimised) while it was being
        // resized; a stale handle would keep sending requests nowhere.
        if self
            .stick_resize_state
            .as_ref()
            .is_some_and(|state| !Self::window_is_live(state.hwnd))
        {
            if self
                .stick_resize_state
                .as_ref()
                .is_some_and(|s| s.outline.is_some())
            {
                crate::snap_overlay::hide();
            }
            self.stick_resize_state = None;
            self.recent_window = None;
            self.window_grab_blocked_until =
                std::time::Instant::now() + std::time::Duration::from_millis(400);
        }
        let picked_up = self.stick_resize_state.is_some();
        let mut grab_target = None;
        if !picked_up {
            if mag <= deadzone || mag == 0.0 {
                return;
            }
            if std::time::Instant::now() < self.window_grab_blocked_until {
                return;
            }
            grab_target = self.window_to_grab();
        } else if let Some(state) = self.stick_resize_state.as_mut() {
            // Both axes came back to the middle: the stick has been let go.
            // Like a move, a sweep through the centre must not let go: the
            // stick has to stay there for a moment (see `ReleaseTimer`).
            let held = !(x.abs() < release && y.abs() < release);
            let had_outline = state.outline.is_some();
            if state.release.update(held, dt.max(0.0) as f32) {
                let hwnd = state.hwnd;
                if had_outline {
                    crate::snap_overlay::hide();
                }
                self.stick_resize_state = None;
                Self::keep_pointer_on(hwnd);
                self.recent_window = Some((hwnd, std::time::Instant::now()));
                crate::platform::log_debug(&format!(
                    "[window] resize released 0x{hwnd:X} (stick centred)"
                ));
                return;
            }
        }

        // Resizing is a one-to-one drag with a mouse: at full stick the edge
        // has to cross a screen quickly, or it feels like the window is not
        // keeping up.
        let speed = 1500.0f32;
        let (dx, dy) = window_stick_delta((x, y), deadzone, speed, dt);

        if !picked_up {
            let Some(hwnd) = grab_target else {
                return;
            };
            let hwnd = hwnd as *mut std::ffi::c_void;
            unsafe {
                #[link(name = "user32")]
                extern "system" {
                    fn SetForegroundWindow(hWnd: *mut std::ffi::c_void) -> i32;
                    fn IsZoomed(hWnd: *mut std::ffi::c_void) -> i32;
                    fn ShowWindowAsync(hWnd: *mut std::ffi::c_void, nCmdShow: i32) -> i32;
                    fn GetWindowPlacement(
                        hWnd: *mut std::ffi::c_void,
                        lpwndpl: *mut crate::altsnap::WINDOWPLACEMENT,
                    ) -> i32;
                    fn GetWindowRect(
                        hWnd: *mut std::ffi::c_void,
                        lpRect: *mut crate::altsnap::RECT,
                    ) -> i32;
                }
                SetForegroundWindow(hwnd);
                let zoomed = IsZoomed(hwnd) != 0;
                let rect_now = if zoomed {
                    let mut wp: crate::altsnap::WINDOWPLACEMENT = std::mem::zeroed();
                    wp.length = std::mem::size_of::<crate::altsnap::WINDOWPLACEMENT>() as u32;
                    let normal = if GetWindowPlacement(hwnd, &mut wp) != 0 {
                        let r = wp.rcNormalPosition;
                        (r.right > r.left && r.bottom > r.top).then_some((
                            r.left,
                            r.top,
                            r.right - r.left,
                            r.bottom - r.top,
                        ))
                    } else {
                        None
                    };
                    ShowWindowAsync(hwnd, 9 /* SW_RESTORE */);
                    match normal {
                        Some(n) => n,
                        None => {
                            let mut rect = crate::altsnap::RECT::default();
                            if GetWindowRect(hwnd, &mut rect) == 0 {
                                return;
                            }
                            (
                                rect.left,
                                rect.top,
                                rect.right - rect.left,
                                rect.bottom - rect.top,
                            )
                        }
                    }
                } else {
                    let mut rect = crate::altsnap::RECT::default();
                    if GetWindowRect(hwnd, &mut rect) == 0 {
                        return;
                    }
                    (
                        rect.left,
                        rect.top,
                        rect.right - rect.left,
                        rect.bottom - rect.top,
                    )
                };
                let borders = crate::altsnap::window_borders(hwnd);
                let (wa_x, wa_y, wa_w, wa_h) = crate::platform::work_area_at(
                    rect_now.0 + rect_now.2 / 2,
                    rect_now.1 + rect_now.3 / 2,
                );
                // The visible frame is what meets the screen. A side that
                // already sits inside the screen may not be pushed past its
                // edge; a side already outside (a window larger than the
                // screen) may be pulled in but not pushed further out.
                let vis_left = rect_now.0 + borders.0;
                let vis_top = rect_now.1 + borders.1;
                let vis_right = rect_now.0 + rect_now.2 - borders.2;
                let vis_bottom = rect_now.1 + rect_now.3 - borders.3;
                let wa_right = wa_x + wa_w;
                let wa_bottom = wa_y + wa_h;
                let limits = (
                    (if vis_left >= wa_x { wa_x } else { vis_left }) as f32,
                    (if vis_top >= wa_y { wa_y } else { vis_top }) as f32,
                    (if vis_right <= wa_right {
                        wa_right
                    } else {
                        vis_right
                    }) as f32,
                    (if vis_bottom <= wa_bottom {
                        wa_bottom
                    } else {
                        vis_bottom
                    }) as f32,
                );
                let Some(edges) = ResizeEdges::from_stick(x, y) else {
                    return;
                };
                self.stick_resize_state = Some(StickResizeState {
                    hwnd: hwnd as usize,
                    rect: (
                        rect_now.0 as f32,
                        rect_now.1 as f32,
                        rect_now.2 as f32,
                        rect_now.3 as f32,
                    ),
                    edges,
                    limits,
                    origin: rect_now,
                    was_zoomed: zoomed,
                    borders,
                    outline: None,
                    next_outline: std::time::Instant::now(),
                    release: crate::stick::ReleaseTimer::default(),
                    sync: WindowSync::new(rect_now),
                });
                Self::announce_resize(edges);
            }
        }

        let state = match self.stick_resize_state.as_mut() {
            Some(state) => state,
            None => return,
        };

        // Work in the visible frame: the outer rectangle includes Windows'
        // invisible resize border, and the visible edge is what the user sees
        // meet the screen.
        let border_left = state.borders.0.max(0) as f32;
        let border_top = state.borders.1.max(0) as f32;
        let border_right = state.borders.2.max(0) as f32;
        let border_bottom = state.borders.3.max(0) as f32;
        let mut left = state.rect.0 + border_left;
        let mut top = state.rect.1 + border_top;
        let mut width = (state.rect.2 - border_left - border_right).max(1.0);
        let mut height = (state.rect.3 - border_top - border_bottom).max(1.0);

        // Move only the grabbed sides, each around the side opposite it.
        // Pulling the stick the other way moves the same side back inward,
        // which shrinks the window.
        if state.edges.right {
            width += dx;
        }
        if state.edges.left {
            left += dx;
            width -= dx;
        }
        if state.edges.bottom {
            height += dy;
        }
        if state.edges.top {
            top += dy;
            height -= dy;
        }

        let mut right = left + width;
        let mut bottom = top + height;

        // A grabbed side stops dead at the screen edge it is on. The side
        // opposite it does not move, so this only ever makes the window
        // smaller. A window that was already bigger than the screen cannot
        // be pushed further out, only pulled in.
        if state.edges.left {
            left = left.max(state.limits.0);
        }
        if state.edges.top {
            top = top.max(state.limits.1);
        }
        if state.edges.right {
            right = right.min(state.limits.2);
        }
        if state.edges.bottom {
            bottom = bottom.min(state.limits.3);
        }

        // Never shrink below a usable window: the grabbed side stops
        // instead, leaving the opposite side where it is.
        const MIN_W: f32 = 160.0;
        const MIN_H: f32 = 100.0;
        if right - left < MIN_W {
            if state.edges.left {
                left = right - MIN_W;
            } else if state.edges.right {
                right = left + MIN_W;
            }
        }
        if bottom - top < MIN_H {
            if state.edges.top {
                top = bottom - MIN_H;
            } else if state.edges.bottom {
                bottom = top + MIN_H;
            }
        }
        // The screen edge wins over the minimum on a screen too small to
        // hold a window; the window must never be pushed off the screen.
        if state.edges.left {
            left = left.max(state.limits.0);
        }
        if state.edges.right {
            right = right.min(state.limits.2);
        }
        if state.edges.top {
            top = top.max(state.limits.1);
        }
        if state.edges.bottom {
            bottom = bottom.min(state.limits.3);
        }

        let width = right - left;
        let height = bottom - top;

        let outer_left = left - border_left;
        let outer_top = top - border_top;
        let outer_width = width + border_left + border_right;
        let outer_height = height + border_top + border_bottom;
        state.rect = (outer_left, outer_top, outer_width, outer_height);

        let display_x = outer_left.round() as i32;
        let display_y = outer_top.round() as i32;
        let display_w = outer_width.round() as i32;
        let display_h = outer_height.round() as i32;

        // The window is only asked to resize once it has got there. A
        // program that is slow to redraw its window would otherwise be
        // given a request every frame, and it would fall further and
        // further behind while the window is being resized.
        let actual = Self::window_rect_of(state.hwnd).unwrap_or(state.sync.asked);
        let intent = (display_x, display_y, display_w, display_h);
        let (ready, stalled) = state.sync.ready(actual);
        if stalled {
            // The window is not going where it is asked to go. Take it where
            // it actually is and carry on from there.
            state.rect = (
                actual.0 as f32,
                actual.1 as f32,
                actual.2 as f32,
                actual.3 as f32,
            );
            state.sync.asked = actual;
            state.sync.asked_once = false;
            return;
        }

        // Outline what the window is actually doing, with the sides that
        // were grabbed picked out. Drawing the requested frame instead made
        // the outline lead the window by however far the window was behind.
        // The overlay repaints a whole window, so it is fed at ~60 Hz and
        // only when the frame actually changed.
        let (ax, ay, aw, ah) = actual;
        let frame = (
            ax + state.borders.0,
            ay + state.borders.1,
            (aw - state.borders.0 - state.borders.2).max(1),
            (ah - state.borders.1 - state.borders.3).max(1),
        );
        let now = std::time::Instant::now();
        if state.outline != Some(frame) && now >= state.next_outline {
            state.outline = Some(frame);
            state.next_outline = now + std::time::Duration::from_millis(16);
            if crate::osd::is_osd_enabled() {
                crate::snap_overlay::show_outline(frame, state.edges.overlay());
            }
        }
        if !ready {
            return;
        }
        // Holding the stick still used to send the window the same rectangle
        // every frame, a context switch into the window's process for nothing.
        if Self::window_is_already_there(actual, intent, state.sync.asked) {
            return;
        }

        unsafe {
            #[link(name = "user32")]
            extern "system" {
                fn SetWindowPos(
                    hWnd: *mut std::ffi::c_void,
                    hWndInsertAfter: *mut std::ffi::c_void,
                    X: i32,
                    Y: i32,
                    cx: i32,
                    cy: i32,
                    uFlags: u32,
                ) -> i32;
            }
            SetWindowPos(
                state.hwnd as _,
                std::ptr::null_mut(),
                display_x,
                display_y,
                display_w,
                display_h,
                0x0004 /* SWP_NOZORDER */ | 0x0010 /* SWP_NOACTIVATE */ | 0x4000, /* SWP_ASYNCWINDOWPOS */
            );
            state.sync.asked = (display_x, display_y, display_w, display_h);
            state.sync.asked_once = true;
        }
    }
}
