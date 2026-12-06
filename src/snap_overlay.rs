//! Live window-management feedback drawn over the desktop.
//!
//! A click-through, colour-keyed topmost window draws either the zone a
//! dragged window is about to snap to, or the outline of the window being
//! resized with its moving edges picked out. Nothing here takes focus, takes
//! clicks, or shows up in the task switcher.
//!
//! The window is sized to the frame it draws, so painting stays cheap on a
//! 4K desktop. Requests are coalesced: only the latest one is kept.

#![allow(non_snake_case, non_camel_case_types, dead_code)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

type HWND = *mut c_void;
type HDC = *mut c_void;
type HBRUSH = *mut c_void;
type WPARAM = usize;
type LPARAM = isize;
type LRESULT = isize;

const WM_DESTROY: u32 = 0x0002;
const WM_PAINT: u32 = 0x000F;
const WM_USER: u32 = 0x0400;
const WM_SNAP_UPDATE: u32 = WM_USER + 71;

const WS_POPUP: u32 = 0x8000_0000;
const WS_EX_TOPMOST: u32 = 0x0000_0008;
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
const WS_EX_LAYERED: u32 = 0x0008_0000;
const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;

const LWA_COLORKEY: u32 = 0x0000_0001;
const SWP_NOSIZE: u32 = 0x0001;
const SWP_NOMOVE: u32 = 0x0002;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_SHOWWINDOW: u32 = 0x0040;
const HWND_TOPMOST: HWND = -1isize as HWND;
const SW_HIDE: i32 = 0;
const SW_SHOWNOACTIVATE: i32 = 4;

/// Magenta: nothing on a normal desktop is exactly this colour.
const COLOR_KEY: u32 = 0x00FF_00FF;
/// OSD cyan, matching the HUD pills.
const ACCENT: u32 = 0x00FF_C81E;
/// Dim grey for the sides that are not moving.
const IDLE: u32 = 0x0082_7878;

#[repr(C)]
struct RECT {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct PAINTSTRUCT {
    hdc: HDC,
    fErase: i32,
    rcPaint: RECT,
    fRestore: i32,
    fIncUpdate: i32,
    rgbReserved: [u8; 32],
}

use crate::tray::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, PostMessageW, RegisterClassExW,
    TranslateMessage, MSG, WNDCLASSEXW,
};

#[link(name = "user32")]
extern "system" {
    fn SetLayeredWindowAttributes(hwnd: HWND, crKey: u32, bAlpha: u8, dwFlags: u32) -> i32;
    fn SetWindowPos(hwnd: HWND, after: HWND, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    fn ShowWindow(hwnd: HWND, cmd: i32) -> i32;
    fn InvalidateRect(hwnd: HWND, rect: *const RECT, erase: i32) -> i32;
    fn BeginPaint(hwnd: HWND, ps: *mut PAINTSTRUCT) -> HDC;
    fn EndPaint(hwnd: HWND, ps: *const PAINTSTRUCT) -> i32;
    fn GetClientRect(hwnd: HWND, rect: *mut RECT) -> i32;
    fn FillRect(hdc: HDC, rect: *const RECT, brush: HBRUSH) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateSolidBrush(color: u32) -> HBRUSH;
    fn DeleteObject(obj: *mut c_void) -> i32;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Outline {
    /// Screen rectangle: x, y, width, height.
    rect: (i32, i32, i32, i32),
    /// Sides that are moving: left, top, right, bottom. All false means a
    /// snap zone, which is drawn as one solid accent frame.
    active: (bool, bool, bool, bool),
}

static OVERLAY_HWND: AtomicUsize = AtomicUsize::new(0);
static APPLIED: Mutex<Option<Outline>> = Mutex::new(None);
static PENDING: Mutex<Option<Option<Outline>>> = Mutex::new(None);

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Start the overlay thread. Safe to call more than once.
pub fn spawn() {
    if OVERLAY_HWND.load(Ordering::Relaxed) != 0 {
        return;
    }
    std::thread::Builder::new()
        .name("cc-snap-overlay".into())
        .spawn(run)
        .map(|_| ())
        .unwrap_or_else(|e| crate::platform::log_debug(&format!("[overlay] could not start: {e}")));
}

/// Show `rect` (screen coordinates) as a snap zone. Needs no active edges.
pub fn show_zone(rect: (i32, i32, i32, i32)) {
    if rect.2 <= 0 || rect.3 <= 0 {
        hide();
        return;
    }
    post(Some(Outline {
        rect,
        active: (false, false, false, false),
    }));
}

/// Outline a window that is being resized, picking out the moving edges.
pub fn show_outline(rect: (i32, i32, i32, i32), active: (bool, bool, bool, bool)) {
    if rect.2 <= 0 || rect.3 <= 0 {
        hide();
        return;
    }
    post(Some(Outline { rect, active }));
}

/// Remove whatever is on screen.
pub fn hide() {
    post(None);
}

fn post(value: Option<Outline>) {
    {
        let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
        *pending = Some(value);
    }
    let hwnd = OVERLAY_HWND.load(Ordering::SeqCst);
    if hwnd != 0 {
        unsafe {
            PostMessageW(hwnd as HWND, WM_SNAP_UPDATE, 0, 0);
        }
    }
}

fn take_pending() -> Option<Option<Outline>> {
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    pending.take()
}

unsafe fn apply(hwnd: HWND, value: Option<Outline>) {
    match value {
        None => {
            *APPLIED.lock().unwrap_or_else(|e| e.into_inner()) = None;
            ShowWindow(hwnd, SW_HIDE);
        }
        Some(outline) => {
            let (x, y, w, h) = outline.rect;
            *APPLIED.lock().unwrap_or_else(|e| e.into_inner()) = Some(outline);
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                y,
                w.max(1),
                h.max(1),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            // Erase the whole client: a resized layered window would
            // otherwise keep the old frame's pixels inside the new one.
            InvalidateRect(hwnd, std::ptr::null(), 1);
        }
    }
}

unsafe fn paint(hwnd: HWND, hdc: HDC) {
    let mut client = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if GetClientRect(hwnd, &mut client) == 0 {
        return;
    }
    let (w, h) = (client.right, client.bottom);
    if w <= 0 || h <= 0 {
        return;
    }
    let Some(outline) = *APPLIED.lock().unwrap_or_else(|e| e.into_inner()) else {
        return;
    };
    let (al, at, ar, ab) = outline.active;
    let zone = !(al || at || ar || ab);
    let thickness = |moving: bool| -> i32 {
        if zone || moving {
            3
        } else {
            1
        }
    };

    let accent = CreateSolidBrush(ACCENT);
    let idle = CreateSolidBrush(IDLE);
    if !accent.is_null() && !idle.is_null() {
        let bars = [
            (
                al,
                RECT {
                    left: 0,
                    top: 0,
                    right: thickness(al),
                    bottom: h,
                },
            ),
            (
                at,
                RECT {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: thickness(at),
                },
            ),
            (
                ar,
                RECT {
                    left: w - thickness(ar),
                    top: 0,
                    right: w,
                    bottom: h,
                },
            ),
            (
                ab,
                RECT {
                    left: 0,
                    top: h - thickness(ab),
                    right: w,
                    bottom: h,
                },
            ),
        ];
        for (moving, bar) in bars {
            let brush = if zone || moving { accent } else { idle };
            FillRect(hdc, &bar, brush);
        }
    }
    if !accent.is_null() {
        DeleteObject(accent);
    }
    if !idle.is_null() {
        DeleteObject(idle);
    }
}

unsafe extern "system" fn overlay_wnd_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_SNAP_UPDATE => {
            if let Some(value) = take_pending() {
                apply(hwnd, value);
            }
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            if !hdc.is_null() {
                paint(hwnd, hdc);
                EndPaint(hwnd, &ps);
            }
            0
        }
        WM_DESTROY => 0,
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

fn run() {
    unsafe {
        let class_name = to_wide("CCSnapOverlayClass");
        let background = CreateSolidBrush(COLOR_KEY);
        let wnd_class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: overlay_wnd_proc as *const () as usize,
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: std::ptr::null_mut(),
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: background,
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wnd_class);

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
            class_name.as_ptr(),
            to_wide("CCSnapOverlay").as_ptr(),
            WS_POPUP,
            -4000,
            -4000,
            1,
            1,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        if hwnd.is_null() {
            crate::platform::log_debug("[overlay] CreateWindowExW failed");
            return;
        }
        SetLayeredWindowAttributes(hwnd, COLOR_KEY, 0, LWA_COLORKEY);
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        OVERLAY_HWND.store(hwnd as usize, Ordering::SeqCst);

        // A request may have arrived while the window was being created.
        if let Some(value) = take_pending() {
            apply(hwnd, value);
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// These tests share the pending-request slot, so they take turns.
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn lock() -> std::sync::MutexGuard<'static, ()> {
        TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn the_colour_key_is_not_white_or_black() {
        // A key of 0 or 0xFFFFFF would punch holes in ordinary windows.
        assert_ne!(COLOR_KEY, 0);
        assert_ne!(COLOR_KEY, 0x00FF_FFFF);
    }

    #[test]
    fn a_request_is_remembered_until_it_is_applied() {
        let _guard = lock();
        let _ = take_pending();
        post(Some(Outline {
            rect: (10, 20, 30, 40),
            active: (true, false, false, false),
        }));
        assert_eq!(
            take_pending(),
            Some(Some(Outline {
                rect: (10, 20, 30, 40),
                active: (true, false, false, false)
            }))
        );
        assert_eq!(take_pending(), None, "a request is only applied once");
    }

    #[test]
    fn a_new_request_replaces_an_older_unapplied_one() {
        let _guard = lock();
        let _ = take_pending();
        show_zone((0, 0, 960, 1080));
        show_zone((960, 0, 960, 1080));
        assert_eq!(
            take_pending(),
            Some(Some(Outline {
                rect: (960, 0, 960, 1080),
                active: (false, false, false, false)
            }))
        );
    }

    #[test]
    fn a_zone_with_no_area_is_dropped_instead_of_being_drawn() {
        let _guard = lock();
        let _ = take_pending();
        show_zone((100, 100, 0, 50));
        assert_eq!(
            take_pending(),
            Some(None),
            "a zero-width frame hides the overlay"
        );
    }

    /// The logic tests above never touch a desktop. This one creates the real
    /// window, so it only runs when asked for.
    #[test]
    #[ignore = "interactive desktop test: draws on the real screen; run explicitly with --ignored"]
    fn the_real_window_is_click_through_and_lands_on_the_requested_frame() {
        use std::time::{Duration, Instant};
        let _guard = lock();

        unsafe {
            #[link(name = "user32")]
            extern "system" {
                fn IsWindowVisible(hwnd: HWND) -> i32;
                fn GetWindowRect(hwnd: HWND, rect: *mut RECT) -> i32;
                fn GetWindowLongPtrW(hwnd: HWND, index: i32) -> isize;
                fn GetClassNameW(hwnd: HWND, buf: *mut u16, len: i32) -> i32;
            }

            spawn();
            let deadline = Instant::now() + Duration::from_secs(2);
            let hwnd = loop {
                let h = OVERLAY_HWND.load(Ordering::SeqCst);
                if h != 0 {
                    break h as HWND;
                }
                assert!(
                    Instant::now() < deadline,
                    "the overlay thread created no window"
                );
                std::thread::sleep(Duration::from_millis(10));
            };

            let mut class = [0u16; 64];
            let len = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
            assert_eq!(
                String::from_utf16_lossy(&class[..len.max(0) as usize]),
                "CCSnapOverlayClass"
            );

            // No focus, no clicks, no taskbar: the window must never get in
            // the user's way.
            let ex = GetWindowLongPtrW(hwnd, -20 /* GWL_EXSTYLE */) as usize;
            for (bit, name) in [
                (WS_EX_TOPMOST as usize, "topmost"),
                (WS_EX_TOOLWINDOW as usize, "tool window"),
                (WS_EX_LAYERED as usize, "layered"),
                (WS_EX_TRANSPARENT as usize, "click-through"),
                (WS_EX_NOACTIVATE as usize, "no activate"),
            ] {
                assert_ne!(ex & bit, 0, "the overlay is missing {name}");
            }

            let rect_of = |hwnd: HWND| {
                let mut r = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                let ok = GetWindowRect(hwnd, &mut r) != 0;
                (ok, (r.left, r.top, r.right - r.left, r.bottom - r.top))
            };
            let wait_for = |want: (i32, i32, i32, i32)| {
                let deadline = Instant::now() + Duration::from_secs(2);
                while Instant::now() < deadline {
                    if rect_of(hwnd) == (true, want) {
                        return true;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                rect_of(hwnd) == (true, want)
            };
            let wait_hidden = || {
                let deadline = Instant::now() + Duration::from_secs(2);
                while Instant::now() < deadline {
                    if IsWindowVisible(hwnd) == 0 {
                        return true;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                IsWindowVisible(hwnd) == 0
            };

            // Read the pixels the window painted, through its own DC: this
            // checks the frame itself, not just that a window exists.
            #[link(name = "user32")]
            extern "system" {
                fn GetDC(hwnd: HWND) -> HDC;
                fn ReleaseDC(hwnd: HWND, hdc: HDC) -> i32;
                fn GetPixel(hdc: HDC, x: i32, y: i32) -> u32;
            }
            #[link(name = "gdi32")]
            extern "system" {
                fn CreateCompatibleDC(hdc: HDC) -> HDC;
                fn CreateCompatibleBitmap(hdc: HDC, w: i32, h: i32) -> *mut c_void;
                fn SelectObject(hdc: HDC, obj: *mut c_void) -> *mut c_void;
                fn BitBlt(
                    dst: HDC,
                    x: i32,
                    y: i32,
                    w: i32,
                    h: i32,
                    src: HDC,
                    sx: i32,
                    sy: i32,
                    rop: u32,
                ) -> i32;
                fn DeleteDC(hdc: HDC) -> i32;
            }
            let sample = |w: i32, h: i32, x: i32, y: i32| -> u32 {
                let src = GetDC(hwnd);
                let mem = CreateCompatibleDC(src);
                let bmp = CreateCompatibleBitmap(src, w, h);
                let old = SelectObject(mem, bmp);
                let copied = BitBlt(mem, 0, 0, w, h, src, 0, 0, 0x00CC_0020 /* SRCCOPY */);
                let pixel = if copied != 0 {
                    GetPixel(mem, x, y)
                } else {
                    0xFFFF_FFFF
                };
                SelectObject(mem, old);
                DeleteObject(bmp);
                DeleteDC(mem);
                ReleaseDC(hwnd, src);
                pixel
            };
            let wait_pixel = |w: i32, h: i32, x: i32, y: i32, want: u32| {
                let deadline = Instant::now() + Duration::from_secs(2);
                while Instant::now() < deadline {
                    if sample(w, h, x, y) == want {
                        return true;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                sample(w, h, x, y) == want
            };

            let zone = (200, 150, 300, 200);
            show_zone(zone);
            assert!(wait_for(zone), "the overlay was not moved onto the zone");
            assert_ne!(IsWindowVisible(hwnd), 0, "the zone was not shown");
            assert!(
                wait_pixel(300, 200, 1, 1, ACCENT),
                "the zone frame is not drawn in the accent colour"
            );
            assert_eq!(
                sample(300, 200, 150, 100),
                COLOR_KEY,
                "the middle is see-through"
            );
            assert_eq!(
                sample(300, 200, 150, 198),
                ACCENT,
                "the bottom of the zone is drawn"
            );

            let frame = (240, 190, 420, 260);
            show_outline(frame, (true, false, true, false));
            assert!(
                wait_for(frame),
                "the overlay was not moved onto the outline"
            );
            assert!(
                wait_pixel(420, 260, 1, 130, ACCENT),
                "a moving edge is drawn in the accent colour"
            );
            assert_eq!(sample(420, 260, 1, 130), ACCENT);
            assert_eq!(
                sample(420, 260, 418, 130),
                ACCENT,
                "the other moving edge is drawn"
            );
            assert_eq!(sample(420, 260, 210, 0), IDLE, "a still edge is dimmed");
            assert_eq!(
                sample(420, 260, 210, 130),
                COLOR_KEY,
                "the middle is see-through"
            );

            hide();
            assert!(wait_hidden(), "the overlay stayed on screen after hiding");
        }
    }
}
