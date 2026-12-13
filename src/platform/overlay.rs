//! Native overlay placement, DWM composition and regression tests.

use super::*;

pub(super) fn find_target_hwnd(title: &str) -> HWND {
    let is_overlay_query = title == "CCVKbd" || title == "Reverse Controller Keyboard";
    if is_overlay_query {
        // Never send cloak, style, position, or close commands to a window
        // found by title in another process. Recycled HWNDs can also point at
        // an unrelated application after our overlay is destroyed.
        return overlay_hwnd() as HWND;
    }
    let wide = to_wide(title);
    let hwnd = unsafe { FindWindowW(std::ptr::null(), wide.as_ptr()) };
    if hwnd.is_null() {
        return std::ptr::null_mut();
    }
    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid == std::process::id() {
        hwnd
    } else {
        std::ptr::null_mut()
    }
}

/// Move/resize the overlay so it hugs the content and sits at the bottom centre
/// of the screen. Returns true when the HWND was found.
pub fn place_window(title: &str, x: i32, y: i32, w: i32, h: i32) -> bool {
    unsafe {
        let hwnd = find_target_hwnd(title);
        if hwnd.is_null() {
            return false;
        }
        let cur_parent = GetWindowLongPtrW(hwnd, -8 /* GWLP_HWNDPARENT */);
        if cur_parent != 0 {
            SetWindowLongPtrW(hwnd, -8, 0);
        }
        SetWindowPos(
            hwnd,
            (-1isize) as HWND,
            x,
            y,
            w,
            h,
            SWP_NOACTIVATE | async_flag(hwnd),
        );
        true
    }
}

/// Convert a length in logical points to physical pixels.
pub(super) fn to_physical(value: i32, scale: f32) -> i32 {
    (value as f32 * scale).round() as i32
}

/// Place a window at a logical position and size.
///
/// The overlay is laid out in logical points, the unit egui works in, but
/// `SetWindowPos` takes physical pixels. The position and size are
/// converted here so the overlay ends up where it was designed to be on a
/// display that is not at 100%.
///
/// `scale` is the factor of the monitor the window belongs to; it is 1.0 at
/// 96 DPI.
pub fn place_window_logical(title: &str, scale: f32, x: i32, y: i32, w: i32, h: i32) -> bool {
    place_window(
        title,
        to_physical(x, scale),
        to_physical(y, scale),
        to_physical(w, scale),
        to_physical(h, scale),
    )
}

/// Move the overlay without touching its size.
///
/// `SetWindowPos` is *not* a no-op for size unless `SWP_NOSIZE` is passed: a
/// plain call resizes the window, which makes winit re-run its layout and the
/// keyboard visibly stutters while being dragged.
pub fn move_window(title: &str, x: i32, y: i32) -> bool {
    unsafe {
        let hwnd = find_target_hwnd(title);
        if hwnd.is_null() {
            return false;
        }
        let is_hidden = x < -2000 || y < -2000;
        let (insert_after, flags) = if is_hidden {
            (
                std::ptr::null_mut(),
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | async_flag(hwnd),
            )
        } else {
            (
                (-1isize) as HWND,
                SWP_NOSIZE | SWP_NOACTIVATE | async_flag(hwnd),
            )
        };
        SetWindowPos(hwnd, insert_after, x, y, 0, 0, flags);
        true
    }
}

/// Reassert topmost without activation. Protected shell UI additionally needs
/// a signed, securely installed UIAccess build; topmost alone cannot promise it.
pub fn bring_to_top(title: &str) -> bool {
    unsafe {
        let hwnd = find_target_hwnd(title);
        if hwnd.is_null() {
            return false;
        }
        let cur_parent = GetWindowLongPtrW(hwnd, -8 /* GWLP_HWNDPARENT */);
        if cur_parent != 0 {
            SetWindowLongPtrW(hwnd, -8, 0);
        }
        SetWindowPos(
            hwnd,
            (-1isize) as HWND,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | async_flag(hwnd),
        ) != 0
    }
}

/// Is the foreground window covering its entire monitor?
///
/// This is the exact test the original .NET app used (`SystemActiveWindowMonitor
/// .GetIsFullScreen`): compare the foreground window rect against the rect of the
/// monitor it sits on. It is what lets the keyboard appear over full-screen games,
/// where no Win32 edit control or caret exists to detect.
pub fn is_fullscreen() -> bool {
    unsafe {
        let w = GetForegroundWindow();
        if w.is_null() {
            return false;
        }

        let ov = overlay_hwnd() as HWND;
        if !ov.is_null() && w == ov {
            return false;
        }

        // Ignore desktop background, taskbar shells, Start Menu, Settings, and UWP app frames
        let mut class_buf = [0u16; 64];
        let class_len = GetClassNameW(w, class_buf.as_mut_ptr(), class_buf.len() as i32);
        if class_len > 0 {
            let class_name = String::from_utf16_lossy(&class_buf[..class_len as usize]);
            if class_name == "Progman"
                || class_name == "WorkerW"
                || class_name == "Shell_TrayWnd"
                || class_name == "Shell_SecondaryTrayWnd"
                || class_name == "Windows.UI.Core.CoreWindow"
                || class_name == "ApplicationFrameWindow"
                || class_name == "Xaml_WindowedPopupClass"
                || class_name == "TopLevelWindowForOverflowXamlIsland"
                || class_name.starts_with("Windows.UI.")
            {
                return false;
            }
        }

        // Check window title: Reverse Controller's own windows (Settings, etc.) are never fullscreen games
        #[link(name = "user32")]
        extern "system" {
            fn GetWindowTextW(hWnd: HWND, lpString: *mut u16, nMaxCount: i32) -> i32;
        }

        // Known Windows system, shell, and Settings processes are never fullscreen games
        if let Some(exe) = foreground_process_name() {
            let exe_lower = exe.to_lowercase();
            if exe_lower == "explorer.exe"
                || exe_lower == "systemsettings.exe"
                || exe_lower == "startmenuexperiencehost.exe"
                || exe_lower == "searchhost.exe"
                || exe_lower == "shellexperiencehost.exe"
                || exe_lower == "textinputhost.exe"
                || exe_lower == "applicationframehost.exe"
                || exe_lower == "lockapp.exe"
                || exe_lower == "reversecontroller.exe"
                || exe_lower == "reverse-controller.exe"
            {
                return false;
            }
        }

        let mut rc: RECT = std::mem::zeroed();
        if GetWindowRect(w, &mut rc) == 0 {
            return false;
        }
        // MONITOR_DEFAULTTONEAREST
        let mon = MonitorFromWindow(w, 2);
        if mon.is_null() {
            return false;
        }
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as DWORD;
        if GetMonitorInfoW(mon, &mut mi) == 0 {
            return false;
        }
        let m = mi.rcMonitor;
        (rc.right - rc.left) == (m.right - m.left)
            && (rc.bottom - rc.top) == (m.bottom - m.top)
            && rc.top == m.top
            && rc.left == m.left
    }
}

/// Immediately queue a visibility transition for a window owned by another
/// thread, without performing any synchronous HWND operations. This must be
/// safe while the eframe window thread waits for the state lock: invoking
/// SetWindowPos without SWP_ASYNCWINDOWPOS from the requester deadlocked the
/// real keyboard when controller and text-watcher visibility raced.
pub fn queue_window_visibility(title: &str, visible: bool) -> bool {
    unsafe {
        let hwnd = find_target_hwnd(title);
        if hwnd.is_null() {
            return false;
        }
        if !visible {
            set_window_dwm_cloak(hwnd, true);
        }
        let cmd = if visible { SW_SHOWNOACTIVATE } else { SW_HIDE };
        ShowWindowAsync(hwnd, cmd);
        // A show request must NOT uncloak a retained WGPU surface yet.
        // The eframe thread owns the transition to visible after it has
        // measured/painted the first frame with the new monitor DPI.
        true
    }
}

/// Sets or removes the DWM cloak before queuing a native visibility change.
/// Hiding the compositor surface *first* prevents a stale buffered frame from
/// appearing while the asynchronous ShowWindow request is being processed.
unsafe fn set_window_dwm_cloak(hwnd: HWND, cloaked: bool) {
    const DWMWA_CLOAK: u32 = 13;
    let value: BOOL = i32::from(cloaked);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            &value as *const _ as *const c_void,
            std::mem::size_of::<BOOL>() as DWORD,
        );
    }
}

/// eframe does not honour `ViewportCommand::Visible` on the native Windows
/// window. This complete native transition (including SetWindowPos) is only
/// invoked by the eframe window's owner thread; external requesters use
/// queue_window_visibility instead.
pub fn set_window_visible(title: &str, visible: bool) -> bool {
    unsafe {
        let hwnd = find_target_hwnd(title);
        if hwnd.is_null() {
            return false;
        }
        // Keep the compositor from presenting a retained frame (or its
        // system backdrop) while ShowWindowAsync waits on the overlay thread.
        // Cloaking is independent of the Win32 WS_VISIBLE flag, and must be
        // lifted again when the window reopens.
        if !visible {
            set_window_dwm_cloak(hwnd, true);
        }
        let cmd = if visible { SW_SHOWNOACTIVATE } else { SW_HIDE };
        if async_flag(hwnd) != 0 {
            ShowWindowAsync(hwnd, cmd);
        } else {
            ShowWindow(hwnd, cmd);
        }
        if visible {
            set_window_dwm_cloak(hwnd, false);
            let cur_parent = GetWindowLongPtrW(hwnd, -8 /* GWLP_HWNDPARENT */);
            if cur_parent != 0 {
                SetWindowLongPtrW(hwnd, -8, 0);
            }
            SetWindowPos(
                hwnd,
                (-1isize) as HWND,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            InvalidateRect(hwnd, std::ptr::null(), 0);
        }
        true
    }
}

#[link(name = "dwmapi")]
extern "system" {
    pub(super) fn DwmSetWindowAttribute(
        hwnd: HWND,
        dwAttribute: DWORD,
        pvAttribute: *const c_void,
        cbAttribute: DWORD,
    ) -> i32;
}

/// Force a window (found by exact title) to be a topmost, tool, no-activate
/// overlay so clicking its keys never steals focus from the target app.
///
/// The renderer already owns the alpha channel for the rounded keyboard
/// panel. A DWM Acrylic system backdrop adds an *independent, opaque window-
/// sized surface*, which can survive a delayed asynchronous hide as a grey
/// rectangle. It must never be applied to this per-pixel transparent overlay.
pub fn enforce_overlay_style(title: &str, _backdrop: bool) -> bool {
    unsafe {
        let hwnd = find_target_hwnd(title);
        if hwnd.is_null() {
            return false;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        // Clear WS_EX_APPWINDOW (0x0004_0000) so the overlay window never leaks into the Windows taskbar or alt-tab thumbnails!
        const WS_EX_APPWINDOW: isize = 0x0004_0000;
        let want = (style & !WS_EX_APPWINDOW) | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        if want != style {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want);
            const SWP_FRAMECHANGED: u32 = 0x0020;
            const SWP_NOMOVE: u32 = 0x0002;
            const SWP_NOSIZE: u32 = 0x0001;
            const SWP_NOACTIVATE: u32 = 0x0010;
            SetWindowPos(
                hwnd,
                (-1isize) as HWND,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
            );
        }
        let cur_parent = GetWindowLongPtrW(hwnd, -8 /* GWLP_HWNDPARENT */);
        if cur_parent != 0 {
            SetWindowLongPtrW(hwnd, -8, 0);
        }
        // Enable Windows 11 immersive dark mode and rounded corner preference
        let dark_mode: BOOL = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            20, // DWMWA_USE_IMMERSIVE_DARK_MODE
            &dark_mode as *const _ as *const c_void,
            std::mem::size_of::<BOOL>() as DWORD,
        );
        // eframe paints rounded corners itself; DWM's own opaque rounded
        // frame is separate from the alpha-composited keyboard graphics.
        let corner_round: u32 = 1; // DWMWCP_DONOTROUND
        let _ = DwmSetWindowAttribute(
            hwnd,
            33, // DWMWA_WINDOW_CORNER_PREFERENCE
            &corner_round as *const _ as *const c_void,
            std::mem::size_of::<u32>() as DWORD,
        );
        // DWMWA_SYSTEMBACKDROP_TYPE = 38: DWMSBT_NONE = 1.
        // In particular, NEVER use DWMSBT_TRANSIENTWINDOW (Desktop Acrylic)
        // with eframe's .with_transparent(true) native window.
        let backdrop_type: u32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            38, // DWMWA_SYSTEMBACKDROP_TYPE
            &backdrop_type as *const _ as *const c_void,
            std::mem::size_of::<u32>() as DWORD,
        );
        true
    }
}

#[cfg(test)]
mod overlay_composition_regressions {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT_TITLE: AtomicU32 = AtomicU32::new(1);

    #[link(name = "user32")]
    extern "system" {
        fn CreateWindowExW(
            ex_style: DWORD,
            class: *const u16,
            title: *const u16,
            style: DWORD,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: HWND,
            menu: HWND,
            instance: HINSTANCE,
            param: *mut c_void,
        ) -> HWND;
        fn DestroyWindow(hwnd: HWND) -> BOOL;
        fn IsWindowVisible(hwnd: HWND) -> BOOL;
        fn GetWindowThreadProcessId(hwnd: HWND, process_id: *mut DWORD) -> DWORD;
        fn PostMessageW(hwnd: HWND, msg: DWORD, wparam: usize, lparam: isize) -> BOOL;
    }
    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmGetWindowAttribute(
            hwnd: HWND,
            attribute: DWORD,
            value: *mut c_void,
            size: DWORD,
        ) -> i32;
    }

    struct TestWindow(HWND);
    impl Drop for TestWindow {
        fn drop(&mut self) {
            unsafe { DestroyWindow(self.0) };
        }
    }

    #[test]
    fn a_same_title_window_without_our_identity_is_never_claimed() {
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                to_wide("STATIC").as_ptr(),
                to_wide("CCVKbd").as_ptr(),
                0x8000_0000, // WS_POPUP
                0,
                0,
                100,
                40,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert!(!hwnd.is_null());
        let _window = TestWindow(hwnd);
        assert!(!is_our_overlay_window(hwnd));
        // This is deliberately the same PID and same title. Only the
        // *registered HWND property* distinguishes our real WGPU overlay.
        assert_ne!(overlay_hwnd(), hwnd as usize);
        assert_ne!(find_target_hwnd("CCVKbd"), hwnd);
    }

    #[test]
    fn transparent_window_has_no_acrylic_and_hide_removes_its_dwm_surface() {
        let title = format!(
            "RC-overlay-compositor-test-{}-{}",
            std::process::id(),
            NEXT_TITLE.fetch_add(1, Ordering::Relaxed)
        );
        let hwnd = unsafe {
            CreateWindowExW(
                0x0008_0000, // WS_EX_LAYERED: same transparency class as the overlay
                to_wide("STATIC").as_ptr(),
                to_wide(&title).as_ptr(),
                0x8000_0000 | 0x1000_0000, // WS_POPUP | WS_VISIBLE
                0,
                0,
                180,
                100,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert!(!hwnd.is_null(), "test window must be created");
        let _window = TestWindow(hwnd);
        assert!(enforce_overlay_style(&title, true));
        let exstyle = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
        assert_ne!(exstyle & WS_EX_TOPMOST, 0, "overlay must stay topmost");
        assert_ne!(
            exstyle & WS_EX_TOOLWINDOW,
            0,
            "overlay is not a taskbar window"
        );
        assert_ne!(
            exstyle & WS_EX_NOACTIVATE,
            0,
            "typing focus must be preserved"
        );
        assert_eq!(
            exstyle & 0x0004_0000,
            0,
            "overlay must not be an app window"
        );
        let mut backdrop: u32 = 0;
        let backdrop_hr = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                38, // DWMWA_SYSTEMBACKDROP_TYPE
                &mut backdrop as *mut _ as *mut c_void,
                std::mem::size_of::<u32>() as DWORD,
            )
        };
        if backdrop_hr == 0 {
            assert_eq!(backdrop, 1, "transparent overlays must never have Acrylic");
        }

        assert!(set_window_visible(&title, false));
        assert_eq!(unsafe { IsWindowVisible(hwnd) }, 0);
        let mut cloaked: u32 = 0;
        let cloak_hr = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                14, // DWMWA_CLOAKED (read-only counterpart to DWMWA_CLOAK)
                &mut cloaked as *mut _ as *mut c_void,
                std::mem::size_of::<u32>() as DWORD,
            )
        };
        if cloak_hr == 0 {
            assert_ne!(cloaked, 0, "hidden window must be cloaked");
        }

        assert!(set_window_visible(&title, true));
        assert_ne!(unsafe { IsWindowVisible(hwnd) }, 0);
        if cloak_hr == 0 {
            let hr = unsafe {
                DwmGetWindowAttribute(
                    hwnd,
                    14,
                    &mut cloaked as *mut _ as *mut c_void,
                    std::mem::size_of::<u32>() as DWORD,
                )
            };
            assert_eq!(hr, 0);
            assert_eq!(cloaked, 0, "shown window must be uncloaked");
        }
        // Exercise the exact lifecycle repeatedly: repeated asynchronous
        // transitions previously left a window-sized composited rectangle.
        for _ in 0..32 {
            assert!(set_window_visible(&title, false));
            assert_eq!(unsafe { IsWindowVisible(hwnd) }, 0);
            assert!(set_window_visible(&title, true));
            assert_ne!(unsafe { IsWindowVisible(hwnd) }, 0);
        }
    }

    /// Opt-in: creates the real eframe/WGPU keyboard on the current desktop.
    /// Unlike the STATIC-window regression above, these transitions go through
    /// vkeyboard::hide_keyboard and show_keyboard on the *real* overlay.
    #[cfg(feature = "gui")]
    #[test]
    #[ignore = "interactive desktop test: displays the real keyboard overlay"]
    fn real_keyboard_cloaks_and_uncloaks_without_ghost_surface() {
        use std::sync::{Arc, Mutex};
        use std::time::{Duration, Instant};

        let occupied = find_target_hwnd(crate::vkeyboard::WINDOW_TITLE);
        assert!(
            occupied.is_null(),
            "cannot exercise the actual overlay when another instance owns its window"
        );
        let running = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let nav = Arc::new(Mutex::new(crate::vknav::VkNav::default()));
        let (flag, handle) = crate::vkeyboard::spawn(
            nav,
            crate::config::KeyboardPrefs::default(),
            true,
            true,
            running.clone(),
        );
        let mut failure: Option<String> = None;
        let started = Instant::now();
        let hwnd = loop {
            let hwnd = find_target_hwnd(crate::vkeyboard::WINDOW_TITLE);
            if !hwnd.is_null() {
                let mut pid = 0;
                unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
                if pid == std::process::id() {
                    break hwnd;
                }
                failure = Some(format!(
                    "keyboard overlay owned by a different process: {pid}"
                ));
                break std::ptr::null_mut();
            }
            if started.elapsed() > Duration::from_secs(9) {
                failure = Some("real keyboard window was not created".to_string());
                break std::ptr::null_mut();
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        if !hwnd.is_null() {
            for cycle in 0..20 {
                crate::vkeyboard::hide_keyboard(&flag);
                let hide_deadline = Instant::now() + Duration::from_millis(1000);
                let hidden = loop {
                    let mut cloaked = 0u32;
                    let result = unsafe {
                        DwmGetWindowAttribute(
                            hwnd,
                            14, // DWMWA_CLOAKED
                            &mut cloaked as *mut _ as *mut c_void,
                            std::mem::size_of::<u32>() as DWORD,
                        )
                    };
                    let invisible = unsafe { IsWindowVisible(hwnd) } == 0;
                    if invisible && result == 0 && cloaked != 0 {
                        break true;
                    }
                    if Instant::now() >= hide_deadline {
                        break false;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                };
                if !hidden {
                    failure = Some(format!(
                        "cycle {cycle}: hide left the keyboard visible/uncloaked"
                    ));
                    break;
                }

                crate::vkeyboard::show_keyboard(&flag);
                let show_deadline = Instant::now() + Duration::from_millis(1500);
                let shown = loop {
                    let mut cloaked = 1u32;
                    let result = unsafe {
                        DwmGetWindowAttribute(
                            hwnd,
                            14,
                            &mut cloaked as *mut _ as *mut c_void,
                            std::mem::size_of::<u32>() as DWORD,
                        )
                    };
                    if unsafe { IsWindowVisible(hwnd) } != 0 && result == 0 && cloaked == 0 {
                        break true;
                    }
                    if Instant::now() >= show_deadline {
                        break false;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                };
                if !shown {
                    failure = Some(format!("cycle {cycle}: show did not uncloak the keyboard"));
                    break;
                }
            }
            if failure.is_none() {
                // Real races involve multiple sources: the controller thread
                // may close while the text watcher requests a new opening.
                // Regardless of their interleaving, the *last* request must
                // win, and the DWM surface must not stay visible after hide.
                let mut threads = Vec::new();
                for caller in 0..4 {
                    let flag = flag.clone();
                    threads.push(std::thread::spawn(move || {
                        for n in 0..40 {
                            if (caller + n) % 2 == 0 {
                                crate::vkeyboard::show_keyboard(&flag);
                            } else {
                                crate::vkeyboard::hide_keyboard(&flag);
                            }
                        }
                    }));
                }
                for thread in threads {
                    if thread.join().is_err() {
                        failure = Some("concurrent overlay requester panicked".into());
                        break;
                    }
                }
                crate::vkeyboard::hide_keyboard(&flag);
                let deadline = Instant::now() + Duration::from_secs(2);
                let final_hide_ok = loop {
                    let mut cloaked = 0u32;
                    let status = unsafe {
                        DwmGetWindowAttribute(
                            hwnd,
                            14,
                            &mut cloaked as *mut _ as *mut c_void,
                            std::mem::size_of::<u32>() as DWORD,
                        )
                    };
                    if status == 0 && cloaked != 0 && unsafe { IsWindowVisible(hwnd) } == 0 {
                        break true;
                    }
                    if Instant::now() >= deadline {
                        break false;
                    }
                    std::thread::sleep(Duration::from_millis(15));
                };
                if !final_hide_ok {
                    failure = Some(
                        "concurrent show/hide left a visible, uncloaked keyboard after final hide"
                            .into(),
                    );
                }
            }
        }
        running.store(false, Ordering::SeqCst);
        crate::vkeyboard::request_vkeyboard_repaint();
        if !hwnd.is_null() {
            unsafe { PostMessageW(hwnd, 0x0010, 0, 0) }; // WM_CLOSE
        }
        if handle.join().is_err() {
            failure.get_or_insert_with(|| "keyboard renderer panicked during shutdown".into());
        }
        if let Some(error) = failure {
            panic!("{error}");
        }
    }
}
