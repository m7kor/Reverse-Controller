//! AltSnap native window management engine.
//!
//! Replicates RamonUnch/AltSnap features inside Reverse Controller:
//!   - Alt-Click + Drag: Move window under cursor from anywhere (not just titlebar)
//!   - Alt-RightClick + Drag: Resize window from nearest quadrant/corner
//!   - Magnetic Window Snapping to monitor borders (Aero Snap)
//!   - Quick Snap to Halves, Quarters, Maximize, Minimize, Restore, Center
//!   - Always on Top toggle (Pin window)
//!   - Roll up / Shade window to titlebar
//!   - Transparency / Opacity cycling & scroll adjustment
//!   - Lower window (Send to Back) & Close under cursor
//!   - Both physical Mouse (with Alt/Win/Ctrl/Shift modifier) AND Controller stick/button actions!
//!
//! The controller never needs the mouse hook: window move and resize are native
//! stick actions, and every other window op (snap, pin, roll up, transparency,
//! close, minimize) is a bindable action. The hook is only a compatibility layer
//! for a physical mouse, and it is off until `AltSnapSettings::allow_physical_input`
//! is enabled, so an installed AltSnap or PowerToys is left alone.

#![allow(non_snake_case, dead_code, clippy::not_unsafe_ptr_arg_deref)]

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

type HWND = *mut c_void;
type BOOL = i32;
type DWORD = u32;
type WPARAM = usize;
type LPARAM = isize;
type LRESULT = isize;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
struct MSLLHOOKSTRUCT {
    pt: POINT,
    mouse_data: u32,
    flags: u32,
    time: u32,
    dw_extra_info: usize,
}

use crate::tray::{DispatchMessageW, GetMessageW, TranslateMessage, MSG};

type HOOKPROC = unsafe extern "system" fn(code: i32, wparam: usize, lparam: isize) -> isize;

const GA_ROOT: u32 = 2;
const SW_RESTORE: i32 = 9;
const SW_MAXIMIZE: i32 = 3;
const SW_MINIMIZE: i32 = 6;
const SWP_NOSIZE: u32 = 0x0001;
const SWP_NOMOVE: u32 = 0x0002;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_FRAMECHANGED: u32 = 0x0020;
const SWP_ASYNCWINDOWPOS: u32 = 0x4000;

const HWND_TOPMOST: isize = -1;
const HWND_NOTOPMOST: isize = -2;
const HWND_BOTTOM: isize = 1;

const GWL_EXSTYLE: i32 = -20;
const WS_EX_TOPMOST: usize = 0x00000008;
const WS_EX_LAYERED: usize = 0x00080000;
const LWA_ALPHA: u32 = 0x00000002;
const WM_CLOSE: u32 = 0x0010;

const WM_LBUTTONDOWN: usize = 0x0201;
const WM_LBUTTONUP: usize = 0x0202;
const WM_MOUSEMOVE: usize = 0x0200;
const WM_RBUTTONDOWN: usize = 0x0204;
const WM_RBUTTONUP: usize = 0x0205;
const WM_MBUTTONDOWN: usize = 0x0207;
const WM_MOUSEWHEEL: usize = 0x020A;
const WH_MOUSE_LL: i32 = 14;
/// Timer that wakes the hook thread so it can re-check whether the hook
/// should be installed.
const TIMER_ID: usize = 1;

#[link(name = "user32")]
extern "system" {
    fn SetWindowsHookExW(
        idHook: i32,
        lpfn: HOOKPROC,
        hmod: *mut c_void,
        dwThreadId: u32,
    ) -> *mut c_void;
    fn UnhookWindowsHookEx(hhk: *mut c_void) -> BOOL;
    fn CallNextHookEx(hhk: *mut c_void, nCode: i32, wParam: usize, lParam: isize) -> isize;
    fn GetCurrentThreadId() -> u32;
    fn GetWindowLongPtrW(hWnd: HWND, nIndex: i32) -> isize;
    fn SetWindowLongPtrW(hWnd: HWND, nIndex: i32, dwNewLong: isize) -> isize;
    fn SetLayeredWindowAttributes(hwnd: HWND, crKey: u32, bAlpha: u8, dwFlags: u32) -> BOOL;
    fn GetWindowRect(hWnd: HWND, lpRect: *mut RECT) -> BOOL;
    fn SetWindowPos(
        hWnd: HWND,
        hWndInsertAfter: HWND,
        X: i32,
        Y: i32,
        cx: i32,
        cy: i32,
        uFlags: u32,
    ) -> BOOL;
    fn ShowWindowAsync(hWnd: HWND, nCmdShow: i32) -> BOOL;
    fn IsZoomed(hWnd: HWND) -> BOOL;
    fn IsIconic(hWnd: HWND) -> BOOL;
    fn IsWindowVisible(hWnd: HWND) -> BOOL;
    fn WindowFromPoint(Point: POINT) -> HWND;
    fn GetAncestor(hwnd: HWND, gaFlags: u32) -> HWND;
    fn GetClassNameW(hWnd: HWND, lpClassName: *mut u16, nMaxCount: i32) -> i32;
    fn GetCursorPos(lpPoint: *mut POINT) -> BOOL;
    fn PostMessageW(hWnd: HWND, Msg: u32, wParam: WPARAM, lParam: LPARAM) -> BOOL;
    fn GetAsyncKeyState(vKey: i32) -> i16;
    fn SetForegroundWindow(hWnd: HWND) -> BOOL;
    fn GetForegroundWindow() -> HWND;
    fn GetDesktopWindow() -> HWND;
    fn GetWindowPlacement(hWnd: HWND, lpwndpl: *mut WINDOWPLACEMENT) -> BOOL;
    fn EnumWindows(
        lpEnumFunc: unsafe extern "system" fn(HWND, LPARAM) -> BOOL,
        lParam: LPARAM,
    ) -> BOOL;
    fn SetCursor(hCursor: *mut c_void) -> *mut c_void;
    fn LoadCursorW(hInstance: *mut c_void, lpCursorName: usize) -> *mut c_void;
    fn IsWindow(hWnd: HWND) -> BOOL;
    fn PeekMessageW(lpMsg: *mut MSG, hWnd: HWND, min: u32, max: u32, remove: u32) -> BOOL;
    fn SetTimer(hWnd: HWND, id: usize, elapsed: u32, callback: *mut c_void) -> usize;
    fn KillTimer(hWnd: HWND, id: usize) -> BOOL;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(lpModuleName: *const u16) -> *mut c_void;
    fn GetLastError() -> u32;
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct WINDOWPLACEMENT {
    pub length: u32,
    pub flags: u32,
    pub showCmd: u32,
    pub ptMinPosition: POINT,
    pub ptMaxPosition: POINT,
    pub rcNormalPosition: RECT,
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmGetWindowAttribute(
        hwnd: HWND,
        dwAttribute: DWORD,
        pvAttribute: *mut c_void,
        cbAttribute: DWORD,
    ) -> i32;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SnapQuadrant {
    LeftHalf,
    RightHalf,
    TopHalf,
    BottomHalf,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Maximize,
    Minimize,
    Restore,
    Center,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ResizeQuadrant {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Left,
    Right,
    Top,
    Bottom,
}

static ROLLED_WINDOWS: Mutex<Option<HashMap<usize, i32>>> = Mutex::new(None);
static SNAP_TARGET_CACHE: Mutex<Vec<(usize, RECT)>> = Mutex::new(Vec::new());
static WINDOW_OPACITY: Mutex<Option<HashMap<usize, u8>>> = Mutex::new(None);
static HOOK_THREAD_ID: AtomicU32 = AtomicU32::new(0);

pub static ALTSNAP_ENABLED: AtomicBool = AtomicBool::new(true);
/// When false (default) the hook only acts on mouse input this app injected,
/// so the controller drives AltSnap and a physical AltSnap/PowerToys install
/// keeps working. When true the physical mouse drives it too.
pub static ALTSNAP_ALLOW_PHYSICAL: AtomicBool = AtomicBool::new(false);
pub static ALTSNAP_MODIFIER_VK: AtomicU32 = AtomicU32::new(0x12);
pub static ALTSNAP_SNAP_DIST: AtomicI32 = AtomicI32::new(15);
pub static ALTSNAP_SNAP_EDGES: AtomicBool = AtomicBool::new(true);
pub static ALTSNAP_AUTO_MAXIMIZE: AtomicBool = AtomicBool::new(true);
pub static ALTSNAP_TRANSPARENCY_STEP: AtomicU8 = AtomicU8::new(20);
pub static IS_DRAGGING: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug)]
enum MouseDragMode {
    Move {
        hwnd: usize,
        start_cursor: (i32, i32),
        start_window_rect: (i32, i32, i32, i32), // (left, top, width, height)
        borders: (i32, i32, i32, i32), // (border_left, border_top, border_right, border_bottom)
        work_area: (i32, i32, i32, i32), // (wa_x, wa_y, wa_w, wa_h)
        unmaximized: bool,             // whether this drag started from un-maximizing
        last_pos: (i32, i32),
        other_windows: Vec<RECT>,
    },
    Resize {
        hwnd: usize,
        start_cursor: (i32, i32),
        start_window_rect: (i32, i32, i32, i32),
        borders: (i32, i32, i32, i32),
        work_area: (i32, i32, i32, i32),
        quadrant: ResizeQuadrant,
        last_rect: (i32, i32, i32, i32),
        /// Whether the window was maximized when it was picked up.
        was_zoomed: bool,
    },
}

unsafe extern "system" fn enum_snap_windows(w: HWND, lparam: LPARAM) -> BOOL {
    let list = &mut *(lparam as *mut Vec<(usize, RECT)>);
    if IsWindowVisible(w) != 0 && IsIconic(w) == 0 {
        // Filter out cloaked windows (hidden on other Windows 10/11 virtual desktops)
        let mut cloaked: u32 = 0;
        let hr = DwmGetWindowAttribute(
            w,
            14, // DWMWA_CLOAKED
            &mut cloaked as *mut _ as *mut c_void,
            std::mem::size_of::<u32>() as DWORD,
        );
        if hr == 0 && cloaked != 0 {
            return 1;
        }

        // Filter out tool windows, popups, and overlays
        let ex_style = GetWindowLongPtrW(w, GWL_EXSTYLE) as usize;
        if (ex_style & 0x00000080/* WS_EX_TOOLWINDOW */) != 0 {
            return 1;
        }

        // Filter out desktop background and Windows shell components
        let mut class_buf = [0u16; 64];
        let class_len = GetClassNameW(w, class_buf.as_mut_ptr(), class_buf.len() as i32);
        if class_len > 0 {
            let class_name = String::from_utf16_lossy(&class_buf[..class_len as usize]);
            if class_name == "Progman"
                || class_name == "WorkerW"
                || class_name == "Shell_TrayWnd"
                || class_name == "Shell_SecondaryTrayWnd"
                || class_name == "Windows.UI.Core.CoreWindow"
                || class_name == "Xaml_WindowedPopupClass"
                || class_name == "TopLevelWindowForOverflowXamlIsland"
                || class_name == "TaskListThumbnailWnd"
            {
                return 1;
            }
        }

        // Use true DWM visual frame rectangle (excluding invisible drop shadow margins)
        if let Some(r) = get_window_frame_rect(w) {
            if (r.right - r.left) > 120 && (r.bottom - r.top) > 100 {
                list.push((w as usize, r));
            }
        }
    }
    1
}

/// The cursor shape currently shown, so it is only set when it changes.
///
/// The hook runs on every mouse move. Loading and setting the cursor each
/// time is thousands of pointless calls a second, and every one of them
/// makes the cursor redraw.
static DRAG_CURSOR: AtomicU32 = AtomicU32::new(0);

fn set_drag_cursor(mode: Option<&MouseDragMode>) {
    let id = match mode {
        Some(MouseDragMode::Move { .. }) => 32646, // IDC_SIZEALL
        Some(MouseDragMode::Resize { quadrant, .. }) => match quadrant {
            ResizeQuadrant::TopLeft | ResizeQuadrant::BottomRight => 32642, // IDC_SIZENWSE
            ResizeQuadrant::TopRight | ResizeQuadrant::BottomLeft => 32643, // IDC_SIZENESW
            ResizeQuadrant::Left | ResizeQuadrant::Right => 32644,          // IDC_SIZEWE
            ResizeQuadrant::Top | ResizeQuadrant::Bottom => 32645,          // IDC_SIZENS
        },
        None => 32512, // IDC_ARROW
    };
    if DRAG_CURSOR.swap(id, Ordering::Relaxed) == id {
        return; // already showing this one
    }
    unsafe {
        let cur = LoadCursorW(std::ptr::null_mut(), id as usize);
        if !cur.is_null() {
            SetCursor(cur);
        }
    }
}

static ACTIVE_DRAG: Mutex<Option<MouseDragMode>> = Mutex::new(None);

/// Update lock-free atomics from configuration so low-level hooks never block on mutexes.
pub fn update_config(cfg: &crate::config::AltSnapSettings) {
    ALTSNAP_ENABLED.store(cfg.enabled, Ordering::Relaxed);
    ALTSNAP_ALLOW_PHYSICAL.store(cfg.allow_physical_input, Ordering::Relaxed);
    let vk = match cfg.modifier.as_str() {
        "Ctrl" => 0x11,
        "Shift" => 0x10,
        "Win" => 0x5B,
        _ => 0x12,
    };
    ALTSNAP_MODIFIER_VK.store(vk, Ordering::Relaxed);
    ALTSNAP_SNAP_DIST.store(cfg.snap_distance, Ordering::Relaxed);
    ALTSNAP_SNAP_EDGES.store(cfg.snap_to_edges, Ordering::Relaxed);
    ALTSNAP_AUTO_MAXIMIZE.store(cfg.auto_maximize, Ordering::Relaxed);
    ALTSNAP_TRANSPARENCY_STEP.store(cfg.transparency_step, Ordering::Relaxed);
}

pub fn get_hook_thread_id() -> u32 {
    HOOK_THREAD_ID.load(Ordering::SeqCst)
}

/// The horizontal snap to a neighbouring window, if there is one.
///
/// Returns how far the edge that would be snapped is from where it would
/// have to be, and the window's new outer left edge.
///
/// Edges that would leave the two windows touching are preferred over
/// lining one edge up with the other, which is how the drag has always
/// behaved.
fn magnetic_snap_x(
    vis_x: i32,
    vis_w: i32,
    vis_y: i32,
    vis_h: i32,
    other: &RECT,
    border_left: i32,
    snap_dist: i32,
) -> Option<(i32, i32)> {
    // Only windows that overlap vertically can snap horizontally.
    if !(vis_y < other.bottom + snap_dist && vis_y + vis_h > other.top - snap_dist) {
        return None;
    }
    let candidates = [
        // Touching side by side.
        ((vis_x - other.right).abs(), other.right - border_left),
        (
            (vis_x + vis_w - other.left).abs(),
            other.left - vis_w - border_left,
        ),
        // Lined up in a column.
        ((vis_x - other.left).abs(), other.left - border_left),
        (
            (vis_x + vis_w - other.right).abs(),
            other.right - vis_w - border_left,
        ),
    ];
    candidates
        .iter()
        .find(|(distance, _)| *distance <= snap_dist)
        .map(|(distance, value)| (*distance, *value))
}

/// The vertical snap to a neighbouring window, if there is one.
///
/// See [`magnetic_snap_x`] for the shape of the result.
fn magnetic_snap_y(
    vis_y: i32,
    vis_h: i32,
    vis_x: i32,
    vis_w: i32,
    other: &RECT,
    border_top: i32,
    snap_dist: i32,
) -> Option<(i32, i32)> {
    // Only windows that overlap horizontally can snap vertically.
    if !(vis_x < other.right + snap_dist && vis_x + vis_w > other.left - snap_dist) {
        return None;
    }
    let candidates = [
        // Touching one above the other.
        ((vis_y - other.bottom).abs(), other.bottom - border_top),
        (
            (vis_y + vis_h - other.top).abs(),
            other.top - vis_h - border_top,
        ),
        // Lined up in a row.
        ((vis_y - other.top).abs(), other.top - border_top),
        (
            (vis_y + vis_h - other.bottom).abs(),
            other.bottom - vis_h - border_top,
        ),
    ];
    candidates
        .iter()
        .find(|(distance, _)| *distance <= snap_dist)
        .map(|(distance, value)| (*distance, *value))
}

/// The rectangle a window is moved or resized from, as (left, top, width, height).
///
/// A maximized window reports the rectangle of the screen it fills, which is
/// not what it should be moved or resized from — the restored rectangle is.
/// `GetWindowPlacement` holds that, and for a window that is not maximized
/// it is the same as the current one.
fn window_rect_for_drag(hwnd: HWND) -> Option<(i32, i32, i32, i32)> {
    unsafe {
        let mut placement: WINDOWPLACEMENT = std::mem::zeroed();
        placement.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
        if GetWindowPlacement(hwnd, &mut placement) != 0 {
            let r = placement.rcNormalPosition;
            let width = (r.right - r.left).max(1);
            let height = (r.bottom - r.top).max(1);
            return Some((r.left, r.top, width, height));
        }
        let mut rect: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut rect) != 0 {
            let width = (rect.right - rect.left).max(1);
            let height = (rect.bottom - rect.top).max(1);
            return Some((rect.left, rect.top, width, height));
        }
        None
    }
}

/// Detect quadrant from point `(cx, cy)` within window `rect`.
pub fn detect_resize_quadrant(rect: &RECT, cx: i32, cy: i32) -> ResizeQuadrant {
    let w = (rect.right - rect.left).max(1) as f32;
    let h = (rect.bottom - rect.top).max(1) as f32;
    let rx = ((cx - rect.left) as f32 / w).clamp(0.0, 1.0);
    let ry = ((cy - rect.top) as f32 / h).clamp(0.0, 1.0);

    if rx < 0.33 && ry < 0.33 {
        ResizeQuadrant::TopLeft
    } else if rx > 0.66 && ry < 0.33 {
        ResizeQuadrant::TopRight
    } else if rx < 0.33 && ry > 0.66 {
        ResizeQuadrant::BottomLeft
    } else if rx > 0.66 && ry > 0.66 {
        ResizeQuadrant::BottomRight
    } else if rx < 0.33 {
        ResizeQuadrant::Left
    } else if rx > 0.66 {
        ResizeQuadrant::Right
    } else if ry < 0.33 {
        ResizeQuadrant::Top
    } else if ry > 0.66 {
        ResizeQuadrant::Bottom
    } else {
        // The middle of the window is not on any edge. Pick the nearest one,
        // the way AltSnap does, instead of always resizing from the
        // bottom-right corner.
        let to_left = rx;
        let to_right = 1.0 - rx;
        let to_top = ry;
        let to_bottom = 1.0 - ry;
        let nearest = to_left.min(to_right).min(to_top).min(to_bottom);
        if nearest == to_left {
            ResizeQuadrant::Left
        } else if nearest == to_right {
            ResizeQuadrant::Right
        } else if nearest == to_top {
            ResizeQuadrant::Top
        } else {
            ResizeQuadrant::Bottom
        }
    }
}

/// The half/quarter/maximize zone a dragged window has reached, if any.
///
/// Corners are tested before the top edge: a window pulled into the top-left
/// corner is a quarter, not a maximise. The previous order made the corner
/// zones reachable only by stopping 1..40 px short of the top edge.
pub fn drop_quadrant(
    rect: (i32, i32, i32, i32),
    work_area: (i32, i32, i32, i32),
) -> Option<SnapQuadrant> {
    const CORNER_BAND: i32 = 40;
    let (x, y, width, height) = rect;
    let (wa_x, wa_y, wa_w, wa_h) = work_area;
    if wa_w <= 0 || wa_h <= 0 || width <= 0 || height <= 0 {
        return None;
    }
    let wa_right = wa_x + wa_w;
    let wa_bottom = wa_y + wa_h;
    // A window wider (or taller) than the screen has its edge past the screen
    // edge all the time, so it would read as "at the edge" wherever it is.
    // Only a window that fits can snap to that side.
    let fits_w = width < wa_w;
    let fits_h = height < wa_h;
    let at_left = fits_w && x <= wa_x;
    let at_right = fits_w && x + width >= wa_right;
    let near_top = fits_h && y <= wa_y + CORNER_BAND;
    let near_bottom = fits_h && y + height >= wa_bottom - CORNER_BAND;

    if near_top && at_left {
        Some(SnapQuadrant::TopLeft)
    } else if near_top && at_right {
        Some(SnapQuadrant::TopRight)
    } else if near_bottom && at_left {
        Some(SnapQuadrant::BottomLeft)
    } else if near_bottom && at_right {
        Some(SnapQuadrant::BottomRight)
    } else if fits_h && y <= wa_y {
        Some(SnapQuadrant::Maximize)
    } else if at_left {
        Some(SnapQuadrant::LeftHalf)
    } else if at_right {
        Some(SnapQuadrant::RightHalf)
    } else {
        None
    }
}

/// The rectangle a snap quadrant covers inside a work area, for previews.
pub fn snap_quadrant_rect(
    quad: SnapQuadrant,
    work_area: (i32, i32, i32, i32),
) -> Option<(i32, i32, i32, i32)> {
    let (x, y, w, h) = work_area;
    if w <= 0 || h <= 0 {
        return None;
    }
    let half_w = w / 2;
    let half_h = h / 2;
    Some(match quad {
        SnapQuadrant::LeftHalf => (x, y, half_w, h),
        SnapQuadrant::RightHalf => (x + half_w, y, w - half_w, h),
        SnapQuadrant::TopHalf => (x, y, w, half_h),
        SnapQuadrant::BottomHalf => (x, y + half_h, w, h - half_h),
        SnapQuadrant::TopLeft => (x, y, half_w, half_h),
        SnapQuadrant::TopRight => (x + half_w, y, w - half_w, half_h),
        SnapQuadrant::BottomLeft => (x, y + half_h, half_w, h - half_h),
        SnapQuadrant::BottomRight => (x + half_w, y + half_h, w - half_w, h - half_h),
        SnapQuadrant::Maximize => (x, y, w, h),
        SnapQuadrant::Minimize | SnapQuadrant::Restore | SnapQuadrant::Center => return None,
    })
}

/// Get true visible frame rectangle of window (accounting for Windows 10/11 invisible borders).
pub fn get_window_frame_rect(root: HWND) -> Option<RECT> {
    if root.is_null() {
        return None;
    }
    unsafe {
        let mut rect: RECT = std::mem::zeroed();
        let hr = DwmGetWindowAttribute(
            root,
            9, // DWMWA_EXTENDED_FRAME_BOUNDS
            &mut rect as *mut _ as *mut c_void,
            std::mem::size_of::<RECT>() as DWORD,
        );
        if (hr == 0 && (rect.right > rect.left) && (rect.bottom > rect.top))
            || GetWindowRect(root, &mut rect) != 0
        {
            Some(rect)
        } else {
            None
        }
    }
}

/// Get the restored rectangle without waiting for a foreign GUI thread.
/// WINDOWPLACEMENT uses workspace coordinates for ordinary top-level windows.
fn normal_window_rect(root: HWND) -> Option<RECT> {
    use windows::Win32::{
        Foundation::HWND,
        Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        },
    };
    unsafe {
        let mut placement: WINDOWPLACEMENT = std::mem::zeroed();
        placement.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
        if GetWindowPlacement(root, &mut placement) == 0 {
            return None;
        }
        let mut rect = placement.rcNormalPosition;
        if GetWindowLongPtrW(root, GWL_EXSTYLE) & 0x80 == 0 {
            let monitor = MonitorFromWindow(HWND(root), MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return None;
            }
            let (dx, dy) = (
                info.rcWork.left - info.rcMonitor.left,
                info.rcWork.top - info.rcMonitor.top,
            );
            rect.left += dx;
            rect.right += dx;
            rect.top += dy;
            rect.bottom += dy;
        }
        (rect.right > rect.left && rect.bottom > rect.top).then_some(rect)
    }
}

/// How much invisible resize border the window has on each side.
///
/// Returns `(left, top, right, bottom)` in pixels. Windows 10/11 draw a frame
/// with a transparent border (`GetWindowRect` includes it, the visible frame
/// does not). Aligning the outer rectangle with a screen edge — which is what
/// a plain `SetWindowPos` to the work area does — therefore leaves an 8-pixel
/// strip of desktop along that edge. The visible frame is what has to line up.
pub fn window_borders(root: HWND) -> (i32, i32, i32, i32) {
    if root.is_null() {
        return (0, 0, 0, 0);
    }
    unsafe {
        let mut outer: RECT = std::mem::zeroed();
        if GetWindowRect(root, &mut outer) == 0 {
            return (0, 0, 0, 0);
        }
        let frame = match get_window_frame_rect(root) {
            Some(frame) => frame,
            None => return (0, 0, 0, 0),
        };
        (
            (frame.left - outer.left).max(0),
            (frame.top - outer.top).max(0),
            (outer.right - frame.right).max(0),
            (outer.bottom - frame.bottom).max(0),
        )
    }
}

/// Get valid top-level window at screen coordinates `pt`, ignoring desktop and taskbars.
pub fn get_window_at(pt: POINT) -> Option<HWND> {
    unsafe {
        let under = WindowFromPoint(pt);
        if under.is_null() {
            return None;
        }
        let root = GetAncestor(under, GA_ROOT);
        let target = if !root.is_null() { root } else { under };
        if IsWindowVisible(target) == 0 || IsIconic(target) != 0 {
            return None;
        }
        let desktop = GetDesktopWindow();
        if !desktop.is_null() && (target == desktop || under == desktop) {
            return None;
        }
        let ov = crate::platform::overlay_hwnd() as HWND;
        if !ov.is_null() && (target == ov || under == ov) {
            return None;
        }
        let mut buf = [0u16; 64];
        let len = GetClassNameW(target, buf.as_mut_ptr(), 64);
        if len > 0 {
            let class = String::from_utf16_lossy(&buf[..len as usize]);
            if class == "Progman"
                || class == "WorkerW"
                || class == "Shell_TrayWnd"
                || class == "Shell_SecondaryTrayWnd"
            {
                return None;
            }
        }
        Some(target)
    }
}

/// Is this still a window handle that can be acted on?
///
/// Handles are reused, so an action that holds one across a few frames (the
/// window a move or resize picked up) has to check that it is still there
/// before handing it to a window operation.
pub fn window_alive(root: HWND) -> bool {
    !root.is_null() && unsafe { IsWindow(root) != 0 }
}

/// Get valid top-level window under the pointer, ignoring desktop/shell and overlay windows.
pub fn get_window_under_cursor() -> Option<HWND> {
    unsafe {
        let mut pt = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut pt) == 0 {
            return None;
        }
        get_window_at(pt)
    }
}

/// Move window relative to current position with optional magnetic border snapping.
/// (Called by controller actions; mouse drag is handled via anchor tracking in hook).
pub fn move_window_relative(
    root: HWND,
    dx: i32,
    dy: i32,
    snap_distance: i32,
    snap_to_edges: bool,
    auto_maximize: bool,
) {
    if (dx == 0 && dy == 0) || root.is_null() {
        return;
    }
    unsafe {
        if IsZoomed(root) != 0 {
            ShowWindowAsync(root, SW_RESTORE);
        }
        if let Some((left, top, width, height)) = window_rect_for_drag(root) {
            let mut new_x = left + dx;
            let mut new_y = top + dy;

            if snap_to_edges && snap_distance > 0 {
                let cx = left + width / 2;
                let cy = top + height / 2;
                let (wa_x, wa_y, wa_w, wa_h) = crate::platform::work_area_at(cx, cy);
                let wa_right = wa_x + wa_w;
                let wa_bottom = wa_y + wa_h;

                if (new_x - wa_x).abs() <= snap_distance {
                    new_x = wa_x;
                } else if (new_x + width - wa_right).abs() <= snap_distance {
                    new_x = wa_right - width;
                }

                if (new_y - wa_y).abs() <= snap_distance {
                    if auto_maximize && new_y <= wa_y {
                        ShowWindowAsync(root, SW_MAXIMIZE);
                        return;
                    }
                    new_y = wa_y;
                } else if (new_y + height - wa_bottom).abs() <= snap_distance {
                    new_y = wa_bottom - height;
                }
            }

            SetWindowPos(
                root,
                std::ptr::null_mut(),
                new_x,
                new_y,
                width,
                height,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
            );
        }
    }
}

/// How far into the dead zone the stick has to come back before a window
/// that is being moved or resized is put down again.
///
/// Without this, a stick that hovers at the edge of the dead zone makes the
/// window jump: it is put down and picked up again on the next frame, over
/// and over.
const RELEASE_FRACTION: f32 = 0.5;

/// Is the stick still asking for the window to be moved or resized?
///
/// A window that has been picked up is only put down once the stick has
/// come back well inside the dead zone. A stick that is barely past the
/// dead zone would otherwise put the window down and pick it straight back
/// up, and the window would jump with it.
///
/// This is only the threshold; it has to be held for a moment before the
/// gesture ends, so a stick swept across the centre does not let go
/// (`crate::stick::ReleaseTimer`).
pub fn still_held(magnitude: f32, deadzone: f32) -> bool {
    magnitude > deadzone * RELEASE_FRACTION
}

/// The size a window may be resized to.
///
/// A window may not be made smaller than a usable size, and not larger than
/// the screen it is on: a window twice the size of the screen cannot be
/// reached, and cannot be put back.
pub fn resize_limits(work_area: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    const MIN_W: i32 = 160;
    const MIN_H: i32 = 100;
    let (_, _, width, height) = work_area;
    (MIN_W, MIN_H, width.max(MIN_W), height.max(MIN_H))
}

/// How much of a window has to stay on the screen.
const REACHABLE: i32 = 120;

/// Keep a window where it can still be reached.
///
/// A window dragged off the screen cannot be brought back with the
/// controller, because the controller can only pick up the window under the
/// pointer. A strip of it is kept on the screen instead.
pub fn clamp_to_work_area(
    rect: (i32, i32, i32, i32),
    work_area: (i32, i32, i32, i32),
) -> (i32, i32, i32, i32) {
    let (mut left, mut top, width, height) = rect;
    let (wa_x, wa_y, wa_w, wa_h) = work_area;
    let wa_right = wa_x + wa_w;
    let wa_bottom = wa_y + wa_h;

    if width >= wa_w {
        // A window wider than the screen cannot be reached by moving it
        // about, so it is simply kept with an edge on the screen.
        left = left.clamp(wa_x, wa_right.saturating_sub(REACHABLE));
    } else if left > wa_right - REACHABLE {
        left = wa_right - REACHABLE;
    } else if left + width < wa_x + REACHABLE {
        left = wa_x + REACHABLE - width;
    }

    if height >= wa_h {
        top = top.clamp(wa_y, wa_bottom.saturating_sub(REACHABLE));
    } else if top > wa_bottom - REACHABLE {
        top = wa_bottom - REACHABLE;
    } else if top + height < wa_y + REACHABLE {
        top = wa_y + REACHABLE - height;
    }

    (left, top, width, height)
}

/// The smallest and largest size a window may be resized to.
///
/// The limits only bound the *change*: a window that is already larger than
/// its screen, or smaller than the usable minimum, is not snapped back to the
/// limit by the first twitch of the stick. Otherwise picking up such a window
/// would resize it by hundreds of pixels before the stick had even moved.
fn resize_bounds(
    start_width: f32,
    start_height: f32,
    work_area: (i32, i32, i32, i32),
) -> (f32, f32, f32, f32) {
    let (min_w, min_h, max_w, max_h) = resize_limits(work_area);
    (
        (min_w as f32).min(start_width),
        (min_h as f32).min(start_height),
        (max_w as f32).max(start_width),
        (max_h as f32).max(start_height),
    )
}

/// The rectangle a window is resized to.
///
/// `start` is the rectangle the resize began from, `dx` and `dy` how far the
/// stick (or pointer) has moved since then, and `quadrant` which edge or
/// corner the resize is anchored to. `work_area` is the area the window may
/// snap to.
///
/// This is the one place the resize is worked out. The controller keeps the
/// rectangle the resize started from and the whole movement so far; the mouse
/// hook hands it the same thing. Both used to have their own copy of the
/// arithmetic, and they had already drifted apart.
///
/// `borders` is the invisible resize border on each side ([`window_borders`]).
/// The arithmetic is done on the visible frame, so the edge the user sees is
/// what meets the screen; the invisible border is added back afterwards, as
/// Windows itself does for a snapped window.
pub(crate) fn resized_rect_f32(
    start: (f32, f32, f32, f32),
    dx: f32,
    dy: f32,
    quadrant: ResizeQuadrant,
    work_area: (i32, i32, i32, i32),
    snap_distance: i32,
    borders: (i32, i32, i32, i32),
) -> (f32, f32, f32, f32) {
    let border_left = borders.0.max(0) as f32;
    let border_top = borders.1.max(0) as f32;
    let border_right = borders.2.max(0) as f32;
    let border_bottom = borders.3.max(0) as f32;
    let mut left = start.0 + border_left;
    let mut top = start.1 + border_top;
    let mut width = (start.2 - border_left - border_right).max(1.0);
    let mut height = (start.3 - border_top - border_bottom).max(1.0);
    let (min_w, min_h, max_w, max_h) = resize_bounds(width, height, work_area);

    match quadrant {
        ResizeQuadrant::TopLeft => {
            let new_w = (width - dx).clamp(min_w, max_w);
            left += width - new_w;
            width = new_w;
            let new_h = (height - dy).clamp(min_h, max_h);
            top += height - new_h;
            height = new_h;
        }
        ResizeQuadrant::TopRight => {
            width = (width + dx).clamp(min_w, max_w);
            let new_h = (height - dy).clamp(min_h, max_h);
            top += height - new_h;
            height = new_h;
        }
        ResizeQuadrant::BottomLeft => {
            let new_w = (width - dx).clamp(min_w, max_w);
            left += width - new_w;
            width = new_w;
            height = (height + dy).clamp(min_h, max_h);
        }
        ResizeQuadrant::BottomRight => {
            width = (width + dx).clamp(min_w, max_w);
            height = (height + dy).clamp(min_h, max_h);
        }
        ResizeQuadrant::Left => {
            let new_w = (width - dx).clamp(min_w, max_w);
            left += width - new_w;
            width = new_w;
        }
        ResizeQuadrant::Right => {
            width = (width + dx).clamp(min_w, max_w);
        }
        ResizeQuadrant::Top => {
            let new_h = (height - dy).clamp(min_h, max_h);
            top += height - new_h;
            height = new_h;
        }
        ResizeQuadrant::Bottom => {
            height = (height + dy).clamp(min_h, max_h);
        }
    }

    if snap_distance > 0 {
        let (wa_x, wa_y, wa_w, wa_h) = work_area;
        let wa_right = wa_x + wa_w;
        let wa_bottom = wa_y + wa_h;
        let snap = snap_distance as f32;

        if matches!(
            quadrant,
            ResizeQuadrant::TopLeft | ResizeQuadrant::BottomLeft | ResizeQuadrant::Left
        ) && (left - wa_x as f32).abs() <= snap
        {
            width += left - wa_x as f32;
            left = wa_x as f32;
        }
        if matches!(
            quadrant,
            ResizeQuadrant::TopRight | ResizeQuadrant::BottomRight | ResizeQuadrant::Right
        ) && (left + width - wa_right as f32).abs() <= snap
        {
            width = wa_right as f32 - left;
        }
        if matches!(
            quadrant,
            ResizeQuadrant::TopLeft | ResizeQuadrant::TopRight | ResizeQuadrant::Top
        ) && (top - wa_y as f32).abs() <= snap
        {
            height += top - wa_y as f32;
            top = wa_y as f32;
        }
        if matches!(
            quadrant,
            ResizeQuadrant::BottomLeft | ResizeQuadrant::BottomRight | ResizeQuadrant::Bottom
        ) && (top + height - wa_bottom as f32).abs() <= snap
        {
            height = wa_bottom as f32 - top;
        }
    }

    (
        left - border_left,
        top - border_top,
        width + border_left + border_right,
        height + border_top + border_bottom,
    )
}

/// The rectangle a window is resized to, in whole pixels.
fn resized_rect(
    start: (i32, i32, i32, i32),
    dx: i32,
    dy: i32,
    quadrant: ResizeQuadrant,
    work_area: (i32, i32, i32, i32),
    snap_distance: i32,
    borders: (i32, i32, i32, i32),
) -> (i32, i32, i32, i32) {
    let (left, top, width, height) = resized_rect_f32(
        (
            start.0 as f32,
            start.1 as f32,
            start.2 as f32,
            start.3 as f32,
        ),
        dx as f32,
        dy as f32,
        quadrant,
        work_area,
        snap_distance,
        borders,
    );
    (
        left.round() as i32,
        top.round() as i32,
        width.round() as i32,
        height.round() as i32,
    )
}

/// Resize window relative to its nearest corner/edge with optional magnetic snapping.
pub fn resize_window_relative(
    root: HWND,
    dx: i32,
    dy: i32,
    quadrant: ResizeQuadrant,
    snap_distance: i32,
    snap_to_edges: bool,
) {
    if (dx == 0 && dy == 0) || root.is_null() {
        return;
    }
    unsafe {
        if IsZoomed(root) != 0 {
            ShowWindowAsync(root, SW_RESTORE);
        }
        if let Some((rect_left, rect_top, rect_width, rect_height)) = window_rect_for_drag(root) {
            // The work area of the monitor the window is on.
            let cx = rect_left + rect_width / 2;
            let cy = rect_top + rect_height / 2;
            let work_area = crate::platform::work_area_at(cx, cy);
            let (left, top, width, height) = resized_rect(
                (rect_left, rect_top, rect_width, rect_height),
                dx,
                dy,
                quadrant,
                work_area,
                if snap_to_edges { snap_distance } else { 0 },
                window_borders(root),
            );

            SetWindowPos(
                root,
                std::ptr::null_mut(),
                left,
                top,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
            );
        }
    }
}

/// Snap window to a half, quarter, center, or maximize/minimize on current monitor.
pub fn snap_window(root: HWND, quad: SnapQuadrant) {
    if root.is_null() {
        return;
    }
    unsafe {
        let mut rect: RECT = std::mem::zeroed();
        GetWindowRect(root, &mut rect);
        let cx = if rect.right > rect.left {
            (rect.left + rect.right) / 2
        } else {
            0
        };
        let cy = if rect.bottom > rect.top {
            (rect.top + rect.bottom) / 2
        } else {
            0
        };
        let (wa_x, wa_y, wa_w, wa_h) = crate::platform::work_area_at(cx, cy);

        match quad {
            SnapQuadrant::Maximize => {
                ShowWindowAsync(root, SW_MAXIMIZE);
                return;
            }
            SnapQuadrant::Minimize => {
                ShowWindowAsync(root, SW_MINIMIZE);
                return;
            }
            SnapQuadrant::Restore => {
                ShowWindowAsync(root, SW_RESTORE);
                return;
            }
            _ => {}
        }

        if IsZoomed(root) != 0 {
            // Restored synchronously on purpose: the invisible border and the
            // restored size are read straight afterwards, and an asynchronous
            // restore would still report the maximized geometry.
            ShowWindowAsync(root, SW_RESTORE);
        }

        // The visible frame is aligned with the work area; the outer rectangle
        // is offset by the invisible border so the user does not end up with a
        // strip of desktop between the window and the screen edge.
        let (border_left, border_top, border_right, border_bottom) = window_borders(root);

        let (vis_x, vis_y, vis_w, vis_h) = match quad {
            SnapQuadrant::LeftHalf => (wa_x, wa_y, wa_w / 2, wa_h),
            SnapQuadrant::RightHalf => (wa_x + wa_w / 2, wa_y, wa_w - wa_w / 2, wa_h),
            SnapQuadrant::TopHalf => (wa_x, wa_y, wa_w, wa_h / 2),
            SnapQuadrant::BottomHalf => (wa_x, wa_y + wa_h / 2, wa_w, wa_h - wa_h / 2),
            SnapQuadrant::TopLeft => (wa_x, wa_y, wa_w / 2, wa_h / 2),
            SnapQuadrant::TopRight => (wa_x + wa_w / 2, wa_y, wa_w - wa_w / 2, wa_h / 2),
            SnapQuadrant::BottomLeft => (wa_x, wa_y + wa_h / 2, wa_w / 2, wa_h - wa_h / 2),
            SnapQuadrant::BottomRight => (
                wa_x + wa_w / 2,
                wa_y + wa_h / 2,
                wa_w - wa_w / 2,
                wa_h - wa_h / 2,
            ),
            SnapQuadrant::Center => {
                // The restored size, not the maximized one: centring a
                // maximized window used to fill the screen with it instead of
                // giving back the window the user had before maximizing.
                let current = (
                    rect.left,
                    rect.top,
                    (rect.right - rect.left).max(1),
                    (rect.bottom - rect.top).max(1),
                );
                let (_, _, normal_w, normal_h) = window_rect_for_drag(root).unwrap_or(current);
                let vis_w = (normal_w - border_left - border_right)
                    .max(1)
                    .min(wa_w.max(1));
                let vis_h = (normal_h - border_top - border_bottom)
                    .max(1)
                    .min(wa_h.max(1));
                (
                    wa_x + (wa_w - vis_w) / 2,
                    wa_y + (wa_h - vis_h) / 2,
                    vis_w,
                    vis_h,
                )
            }
            _ => return,
        };

        let x = vis_x - border_left;
        let y = vis_y - border_top;
        let w = vis_w + border_left + border_right;
        let h = vis_h + border_top + border_bottom;
        SetWindowPos(
            root,
            std::ptr::null_mut(),
            x,
            y,
            w,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
    }
}

/// Toggle WS_EX_TOPMOST (Pin window on top) with OSD alert.
pub fn toggle_topmost(root: HWND) -> bool {
    if root.is_null() {
        return false;
    }
    unsafe {
        let style = GetWindowLongPtrW(root, GWL_EXSTYLE);
        let is_topmost = (style as usize & WS_EX_TOPMOST) != 0;
        let new_pos = if is_topmost {
            HWND_NOTOPMOST as HWND
        } else {
            HWND_TOPMOST as HWND
        };
        SetWindowPos(
            root,
            new_pos,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
        if is_topmost {
            crate::osd::show_info(
                "📌",
                &crate::osd::tr("Always on Top: OFF", "دائماً في المقدمة: متوقف"),
                &crate::osd::tr("Window is no longer pinned", "النافذة لم تبقَ مثبّتة"),
            );
            false
        } else {
            crate::osd::show_info(
                "📌",
                &crate::osd::tr("Always on Top: ON", "دائماً في المقدمة: مفعّل"),
                &crate::osd::tr(
                    "Window pinned on top of other windows",
                    "النافذة مثبّتة فوق النوافذ الأخرى",
                ),
            );
            true
        }
    }
}

/// Roll up / Shade window to only its titlebar height (~32px) and back.
pub fn toggle_roll_up(root: HWND) {
    if root.is_null() {
        return;
    }
    unsafe {
        let id = root as usize;
        // Never `unwrap()` a mutex here: this runs inside the low-level mouse
        // hook, and a panic in an `extern "system"` callback aborts the
        // process — which would leave the user without a mouse. A poisoned
        // lock still holds the data we need, so recover from it instead.
        let mut rolled_map = ROLLED_WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
        let map = rolled_map.get_or_insert_with(HashMap::new);
        prune_dead_windows(map);

        if let Some(orig_h) = map.remove(&id) {
            let mut rect: RECT = std::mem::zeroed();
            if GetWindowRect(root, &mut rect) != 0 {
                let w = rect.right - rect.left;
                SetWindowPos(
                    root,
                    std::ptr::null_mut(),
                    rect.left,
                    rect.top,
                    w,
                    orig_h,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                );
            }
            crate::osd::show_info(
                "🗔",
                &crate::osd::tr("Unrolled Window", "نافذة مفرودة"),
                &crate::osd::tr(
                    "Restored original window height",
                    "تمت استعادة ارتفاع النافذة الأصلي",
                ),
            );
        } else {
            let mut rect: RECT = std::mem::zeroed();
            if GetWindowRect(root, &mut rect) != 0 {
                let orig_h = rect.bottom - rect.top;
                let w = rect.right - rect.left;
                let titlebar_h = 32;
                map.insert(id, orig_h);
                SetWindowPos(
                    root,
                    std::ptr::null_mut(),
                    rect.left,
                    rect.top,
                    w,
                    titlebar_h,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                );
                crate::osd::show_info(
                    "🗔",
                    &crate::osd::tr("Rolled Up Window", "نافذة مطويّة"),
                    &crate::osd::tr("Shaded to title bar", "طُويت إلى شريط العنوان"),
                );
            }
        }
    }
}

/// Drop the entries whose window has gone.
///
/// Windows reuses window handles, so a window that was closed leaves an
/// entry behind — and a later window that gets the same handle would
/// inherit it, coming up with the transparency or the rolled-up height of
/// a window that has nothing to do with it. The map would also grow for
/// as long as the app runs.
fn prune_dead_windows<T>(map: &mut HashMap<usize, T>) {
    map.retain(|id, _| unsafe { IsWindow(*id as HWND) != 0 });
}

/// Cycle or step window transparency (opacity between 30% and 100%).
pub fn cycle_transparency(root: HWND, step_percent: u8) {
    if root.is_null() {
        return;
    }
    let id = root as usize;
    // Never `unwrap()` a mutex here: this can run inside the low-level mouse
    // hook, and a panic in an `extern "system"` callback aborts the process.
    let mut op_map = WINDOW_OPACITY.lock().unwrap_or_else(|e| e.into_inner());
    let map = op_map.get_or_insert_with(HashMap::new);
    prune_dead_windows(map);
    let cur_alpha = if owns_layered_style(root) {
        *map.get(&id).unwrap_or(&255)
    } else {
        255
    };

    let step = ((step_percent as f32 / 100.0) * 255.0).round() as u8;
    let next_alpha = if cur_alpha <= 76 {
        255
    } else {
        cur_alpha.saturating_sub(step).max(76)
    };

    if !set_window_opacity(root, next_alpha) {
        notify_later(
            "👻",
            crate::osd::tr("Opacity unchanged", "لم تتغير الشفافية"),
            crate::osd::tr(
                "This window manages its own transparency or refused the change",
                "النافذة تدير شفافيتها بنفسها أو رفضت التغيير",
            ),
        );
        return; // Existing app-owned layered surfaces must remain untouched.
    }
    map.insert(id, next_alpha);
    let pct = ((next_alpha as f32 / 255.0) * 100.0).round() as u32;
    notify_later(
        "👻",
        crate::osd::tr(
            &format!("Transparency: {pct}%"),
            &format!("الشفافية: {pct}%"),
        ),
        crate::osd::tr("Window opacity adjusted", "تم تعديل شفافية النافذة"),
    );
}

/// Show a notification from a worker thread.
///
/// The low-level mouse hook runs on the system's input thread: building
/// strings and posting a message there delays every mouse event, and
/// Windows silently removes a hook that overruns its timeout. The HUD has
/// its own thread, so the message is handed over from a short-lived worker.
fn notify_later(icon: &'static str, title: String, subtitle: String) {
    std::thread::Builder::new()
        .name("cc-altsnap-notify".into())
        .spawn(move || crate::osd::show_info(icon, &title, &subtitle))
        .ok();
}

fn layered_owner_property() -> Vec<u16> {
    format!("ReverseController.LayeredOwner.{}", std::process::id())
        .encode_utf16()
        .chain(Some(0))
        .collect()
}
#[link(name = "user32")]
extern "system" {
    fn GetPropW(hwnd: HWND, name: *const u16) -> *mut c_void;
    fn SetPropW(hwnd: HWND, name: *const u16, value: *mut c_void) -> BOOL;
    fn RemovePropW(hwnd: HWND, name: *const u16) -> *mut c_void;
}
fn owns_layered_style(root: HWND) -> bool {
    unsafe { GetPropW(root, layered_owner_property().as_ptr()) as usize == 1 }
}

/// Only modify layered rendering which this process added itself. Window
/// properties disappear on destruction, so a reused HWND cannot inherit ownership.
/// Preexisting layered surfaces (including UpdateLayeredWindow apps) are refused.
pub fn set_window_opacity(root: HWND, alpha: u8) -> bool {
    if root.is_null() {
        return false;
    }
    unsafe {
        let style = GetWindowLongPtrW(root, GWL_EXSTYLE);
        let owned = owns_layered_style(root);
        let layered = style & WS_EX_LAYERED as isize != 0;
        if layered && !owned {
            return false;
        }
        let property = layered_owner_property();
        if alpha == 255 {
            if owned {
                SetWindowLongPtrW(root, GWL_EXSTYLE, style & !(WS_EX_LAYERED as isize));
                if GetWindowLongPtrW(root, GWL_EXSTYLE) & WS_EX_LAYERED as isize != 0 {
                    return false;
                }
                RemovePropW(root, property.as_ptr());
            }
        } else {
            if !owned {
                if SetPropW(root, property.as_ptr(), std::ptr::dangling_mut::<c_void>()) == 0 {
                    return false;
                }
                SetWindowLongPtrW(root, GWL_EXSTYLE, style | WS_EX_LAYERED as isize);
            }
            if SetLayeredWindowAttributes(root, 0, alpha, LWA_ALPHA) == 0 {
                if !owned {
                    SetWindowLongPtrW(root, GWL_EXSTYLE, style);
                    RemovePropW(root, property.as_ptr());
                }
                return false;
            }
        }
        SetWindowPos(
            root,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE
                | SWP_NOSIZE
                | SWP_NOZORDER
                | SWP_NOACTIVATE
                | SWP_FRAMECHANGED
                | SWP_ASYNCWINDOWPOS,
        );
        true
    }
}

/// Lower window to the bottom of the z-order (Send to Back).
pub fn lower_window(root: HWND) {
    if root.is_null() {
        return;
    }
    unsafe {
        SetWindowPos(
            root,
            HWND_BOTTOM as HWND,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
        crate::osd::show_info(
            "⬇",
            &crate::osd::tr("Send to Back", "أُرسلت إلى الخلف"),
            &crate::osd::tr(
                "Window sent to bottom of desktop stack",
                "أُرسلت النافذة إلى أسفل النوافذ",
            ),
        );
    }
}

/// Toggle maximize/restore on window.
pub fn toggle_maximize(root: HWND) {
    if root.is_null() {
        return;
    }
    unsafe {
        if IsZoomed(root) != 0 {
            ShowWindowAsync(root, SW_RESTORE);
        } else {
            ShowWindowAsync(root, SW_MAXIMIZE);
        }
    }
}

/// Minimize window under cursor.
pub fn minimize_window(root: HWND) {
    if root.is_null() {
        return;
    }
    unsafe {
        ShowWindowAsync(root, SW_MINIMIZE);
    }
}

/// Close window gracefully under cursor via WM_CLOSE.
pub fn close_window(root: HWND) {
    if root.is_null() {
        return;
    }
    unsafe {
        PostMessageW(root, WM_CLOSE, 0, 0);
    }
}

fn is_modifier_key_down(vk: u32) -> bool {
    unsafe {
        match vk {
            0x12 => {
                // Alt: check generic VK_MENU (0x12), Left Alt VK_LMENU (0xA4), Right Alt VK_RMENU (0xA5)
                (GetAsyncKeyState(0x12) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(0xA4) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(0xA5) as u16 & 0x8000) != 0
            }
            0x11 => {
                // Ctrl: check VK_CONTROL (0x11), VK_LCONTROL (0xA2), VK_RCONTROL (0xA3)
                (GetAsyncKeyState(0x11) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(0xA2) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(0xA3) as u16 & 0x8000) != 0
            }
            0x10 => {
                // Shift: check VK_SHIFT (0x10), VK_LSHIFT (0xA0), VK_RSHIFT (0xA1)
                (GetAsyncKeyState(0x10) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(0xA0) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(0xA1) as u16 & 0x8000) != 0
            }
            0x5B => {
                // Win: check VK_LWIN (0x5B), VK_RWIN (0x5C)
                (GetAsyncKeyState(0x5B) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(0x5C) as u16 & 0x8000) != 0
            }
            other => (GetAsyncKeyState(other as i32) as u16 & 0x8000) != 0,
        }
    }
}

/// Should the hook act on a mouse event of this origin?
///
/// The hook is only a compatibility layer for a physical mouse, and only once
/// the user opts in: with it off, an installed AltSnap or PowerToys keeps
/// working. Controller window control never goes through the hook — it uses
/// native stick actions — so injected events always pass through untouched.
fn hook_should_handle(from_controller: bool, allow_physical: bool) -> bool {
    allow_physical && !from_controller
}

unsafe extern "system" fn altsnap_mouse_proc(code: i32, wparam: usize, lparam: isize) -> isize {
    if code < 0 || lparam == 0 {
        return CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam);
    }

    if !ALTSNAP_ENABLED.load(Ordering::Relaxed) {
        return CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam);
    }

    let hook_struct = &*(lparam as *const MSLLHOOKSTRUCT);
    // The hook is physical-only. Controller window control is handled natively
    // by the engine, so injected events pass straight through and never start a
    // second, hook-driven drag.
    let from_controller = hook_struct.dw_extra_info == crate::win32::CONTROLLER_EXTRA_INFO;
    if !hook_should_handle(
        from_controller,
        ALTSNAP_ALLOW_PHYSICAL.load(Ordering::Relaxed),
    ) {
        return CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam);
    }

    let is_dragging = IS_DRAGGING.load(Ordering::Relaxed);
    let mod_vk = ALTSNAP_MODIFIER_VK.load(Ordering::Relaxed);
    let mod_down = is_modifier_key_down(mod_vk);

    // Fast-path: If no drag is active and modifier key is not down, immediately pass through.
    if !is_dragging && !mod_down {
        return CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam);
    }

    let pt = hook_struct.pt;

    match wparam {
        WM_LBUTTONDOWN if mod_down => {
            // One gesture at a time: a left click during a resize used to
            // replace the resize with a move, and the resize state was lost.
            if is_dragging {
                return 1;
            }
            if let Some(hwnd) = get_window_at(pt) {
                SetForegroundWindow(hwnd);
                let wa = crate::platform::work_area_at(pt.x, pt.y);
                let (win_x, win_y, win_w, win_h, unmaximized) = if IsZoomed(hwnd) != 0 {
                    let mut wp: WINDOWPLACEMENT = std::mem::zeroed();
                    wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
                    let (mut rw, mut rh) = (960, 600);
                    if GetWindowPlacement(hwnd, &mut wp) != 0 {
                        let nw = wp.rcNormalPosition.right - wp.rcNormalPosition.left;
                        let nh = wp.rcNormalPosition.bottom - wp.rcNormalPosition.top;
                        if nw > 200 && nh > 150 {
                            rw = nw;
                            rh = nh;
                        }
                    }
                    ShowWindowAsync(hwnd, SW_RESTORE);
                    let ratio_x = if wa.2 > 0 {
                        ((pt.x - wa.0) as f32 / wa.2 as f32).clamp(0.05, 0.95)
                    } else {
                        0.5
                    };
                    let x = pt.x - (rw as f32 * ratio_x).round() as i32;
                    let y = (pt.y - 15).max(wa.1);
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        x,
                        y,
                        rw,
                        rh,
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                    );
                    (x, y, rw, rh, true)
                } else {
                    let mut r: RECT = std::mem::zeroed();
                    GetWindowRect(hwnd, &mut r);
                    (
                        r.left,
                        r.top,
                        (r.right - r.left).max(100),
                        (r.bottom - r.top).max(50),
                        false,
                    )
                };

                let frame = get_window_frame_rect(hwnd).unwrap_or(RECT {
                    left: win_x,
                    top: win_y,
                    right: win_x + win_w,
                    bottom: win_y + win_h,
                });
                let border_left = (frame.left - win_x).max(0);
                let border_top = (frame.top - win_y).max(0);
                let border_right = ((win_x + win_w) - frame.right).max(0);
                let border_bottom = ((win_y + win_h) - frame.bottom).max(0);

                // Enumeration and DWM queries run on a worker, never in the hook.
                // A contended cache is skipped rather than delaying mouse input.
                let snap_targets = SNAP_TARGET_CACHE
                    .try_lock()
                    .map(|targets| {
                        targets
                            .iter()
                            .filter(|(id, _)| *id != hwnd as usize)
                            .map(|(_, rect)| *rect)
                            .collect()
                    })
                    .unwrap_or_default();

                let mode = MouseDragMode::Move {
                    hwnd: hwnd as usize,
                    start_cursor: (pt.x, pt.y),
                    start_window_rect: (win_x, win_y, win_w, win_h),
                    borders: (border_left, border_top, border_right, border_bottom),
                    work_area: wa,
                    unmaximized,
                    last_pos: (win_x, win_y),
                    other_windows: snap_targets,
                };
                set_drag_cursor(Some(&mode));
                if let Ok(mut drag) = ACTIVE_DRAG.lock() {
                    *drag = Some(mode);
                    IS_DRAGGING.store(true, Ordering::Relaxed);
                }
                return 1;
            }
        }
        WM_RBUTTONDOWN if mod_down => {
            if is_dragging {
                return 1;
            }
            if let Some(hwnd) = get_window_at(pt) {
                SetForegroundWindow(hwnd);
                let was_zoomed = IsZoomed(hwnd) != 0;
                let mut rect: RECT = std::mem::zeroed();
                if GetWindowRect(hwnd, &mut rect) != 0 {
                    if was_zoomed {
                        let Some(restored) = normal_window_rect(hwnd) else {
                            return CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam);
                        };
                        rect = restored;
                        ShowWindowAsync(hwnd, SW_RESTORE);
                    }
                    let quad = detect_resize_quadrant(&rect, pt.x, pt.y);
                    let w = (rect.right - rect.left).max(100);
                    let h = (rect.bottom - rect.top).max(50);
                    let wa = crate::platform::work_area_at(pt.x, pt.y);
                    let mode = MouseDragMode::Resize {
                        hwnd: hwnd as usize,
                        start_cursor: (pt.x, pt.y),
                        start_window_rect: (rect.left, rect.top, w, h),
                        borders: window_borders(hwnd),
                        work_area: wa,
                        quadrant: quad,
                        last_rect: (rect.left, rect.top, w, h),
                        was_zoomed,
                    };
                    set_drag_cursor(Some(&mode));
                    if let Ok(mut drag) = ACTIVE_DRAG.lock() {
                        *drag = Some(mode);
                        IS_DRAGGING.store(true, Ordering::Relaxed);
                    }
                    return 1;
                }
            }
        }
        WM_MBUTTONDOWN if mod_down => {
            if let Some(hwnd) = get_window_at(pt) {
                toggle_maximize(hwnd);
                return 1;
            }
        }
        WM_MOUSEWHEEL if mod_down => {
            if let Some(hwnd) = get_window_at(pt) {
                let step = ALTSNAP_TRANSPARENCY_STEP.load(Ordering::Relaxed);
                cycle_transparency(hwnd, step);
                return 1;
            }
        }
        WM_MOUSEMOVE => {
            // Cancel drag if Escape key is pressed. Only the move that
            // actually cancelled a drag is swallowed: with a modifier and
            // Escape held (Alt+Esc, for instance) every unrelated mouse move
            // used to be eaten as well.
            if (GetAsyncKeyState(0x1B /* VK_ESCAPE */) as u16 & 0x8000) != 0 {
                let cancelled = if let Ok(mut drag) = ACTIVE_DRAG.lock() {
                    if let Some(mode) = drag.take() {
                        IS_DRAGGING.store(false, Ordering::Relaxed);
                        match mode {
                            MouseDragMode::Move {
                                hwnd,
                                start_window_rect,
                                unmaximized,
                                ..
                            } => {
                                if unmaximized {
                                    // It was maximized when it was picked up:
                                    // put it back maximized, not restored.
                                    ShowWindowAsync(hwnd as HWND, SW_MAXIMIZE);
                                } else {
                                    SetWindowPos(
                                        hwnd as HWND,
                                        std::ptr::null_mut(),
                                        start_window_rect.0,
                                        start_window_rect.1,
                                        start_window_rect.2,
                                        start_window_rect.3,
                                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                                    );
                                }
                            }
                            MouseDragMode::Resize {
                                hwnd,
                                start_window_rect,
                                was_zoomed,
                                ..
                            } => {
                                if was_zoomed {
                                    ShowWindowAsync(hwnd as HWND, SW_MAXIMIZE);
                                } else {
                                    SetWindowPos(
                                        hwnd as HWND,
                                        std::ptr::null_mut(),
                                        start_window_rect.0,
                                        start_window_rect.1,
                                        start_window_rect.2,
                                        start_window_rect.3,
                                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                                    );
                                }
                            }
                        }
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if cancelled {
                    set_drag_cursor(None);
                    return 1;
                }
            }

            if let Ok(mut drag_guard) = ACTIVE_DRAG.lock() {
                if let Some(mode) = drag_guard.as_mut() {
                    set_drag_cursor(Some(mode));
                    let snap_edges = ALTSNAP_SNAP_EDGES.load(Ordering::Relaxed);
                    let snap_dist = ALTSNAP_SNAP_DIST.load(Ordering::Relaxed);

                    match mode {
                        MouseDragMode::Move {
                            hwnd,
                            start_cursor,
                            start_window_rect,
                            borders,
                            work_area,
                            unmaximized,
                            last_pos,
                            other_windows,
                        } => {
                            let raw_dx = pt.x - start_cursor.0;
                            let raw_dy = pt.y - start_cursor.1;

                            let mut outer_x = start_window_rect.0 + raw_dx;
                            let mut outer_y = start_window_rect.1 + raw_dy;
                            let width = start_window_rect.2;
                            let height = start_window_rect.3;

                            if snap_edges && snap_dist > 0 {
                                if pt.x < work_area.0
                                    || pt.x >= work_area.0 + work_area.2
                                    || pt.y < work_area.1
                                    || pt.y >= work_area.1 + work_area.3
                                {
                                    *work_area = crate::platform::work_area_at(pt.x, pt.y);
                                }
                                let wa_x = work_area.0;
                                let wa_y = work_area.1;
                                let wa_right = wa_x + work_area.2;
                                let wa_bottom = wa_y + work_area.3;

                                let vis_x = outer_x + borders.0;
                                let vis_y = outer_y + borders.1;
                                let vis_w = width - borders.0 - borders.2;
                                let vis_h = height - borders.1 - borders.3;

                                // Prevent horizontal edge trap: only snap if window fits with room to spare
                                if vis_w < work_area.2 - snap_dist * 3 {
                                    if (vis_x - wa_x).abs() <= snap_dist {
                                        outer_x = wa_x - borders.0;
                                    } else if (vis_x + vis_w - wa_right).abs() <= snap_dist {
                                        outer_x = wa_right - vis_w - borders.0;
                                    }
                                }

                                // Prevent vertical edge trap: only snap if window fits and not in unmaximize grace zone
                                let in_unmaximize_grace =
                                    *unmaximized && (pt.y - start_cursor.1).abs() < snap_dist * 3;
                                if !in_unmaximize_grace && vis_h < work_area.3 - snap_dist * 3 {
                                    if (vis_y - wa_y).abs() <= snap_dist {
                                        outer_y = wa_y - borders.1;
                                    } else if (vis_y + vis_h - wa_bottom).abs() <= snap_dist {
                                        outer_y = wa_bottom - vis_h - borders.1;
                                    }
                                }

                                // Window-to-window magnetic snapping.
                                //
                                // The nearest neighbour wins. Letting every
                                // window in turn overwrite the position meant
                                // that whichever one Windows happened to
                                // enumerate last decided where the window
                                // went, even with a closer one next to it.
                                if !in_unmaximize_grace {
                                    let mut best_x: Option<(i32, i32)> = None;
                                    let mut best_y: Option<(i32, i32)> = None;
                                    for other in other_windows.iter() {
                                        if let Some((distance, value)) = magnetic_snap_x(
                                            vis_x, vis_w, vis_y, vis_h, other, borders.0, snap_dist,
                                        ) {
                                            if best_x.is_none_or(|(best, _)| distance < best) {
                                                best_x = Some((distance, value));
                                            }
                                        }
                                        if let Some((distance, value)) = magnetic_snap_y(
                                            vis_y, vis_h, vis_x, vis_w, other, borders.1, snap_dist,
                                        ) {
                                            if best_y.is_none_or(|(best, _)| distance < best) {
                                                best_y = Some((distance, value));
                                            }
                                        }
                                    }
                                    if let Some((_, value)) = best_x {
                                        outer_x = value;
                                    }
                                    if let Some((_, value)) = best_y {
                                        outer_y = value;
                                    }
                                }
                            }

                            if outer_x != last_pos.0 || outer_y != last_pos.1 {
                                *last_pos = (outer_x, outer_y);
                                SetWindowPos(
                                    *hwnd as HWND,
                                    std::ptr::null_mut(),
                                    outer_x,
                                    outer_y,
                                    0,
                                    0,
                                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                                );
                            }
                            return 1;
                        }
                        MouseDragMode::Resize {
                            hwnd,
                            start_cursor,
                            start_window_rect,
                            borders,
                            work_area,
                            quadrant,
                            last_rect,
                            ..
                        } => {
                            let raw_dx = pt.x - start_cursor.0;
                            let raw_dy = pt.y - start_cursor.1;

                            if snap_edges && snap_dist > 0 {
                                // The work area follows the pointer to the
                                // monitor it is on.
                                if pt.x < work_area.0
                                    || pt.x >= work_area.0 + work_area.2
                                    || pt.y < work_area.1
                                    || pt.y >= work_area.1 + work_area.3
                                {
                                    *work_area = crate::platform::work_area_at(pt.x, pt.y);
                                }
                            }

                            let (left, top, width, height) = resized_rect(
                                *start_window_rect,
                                raw_dx,
                                raw_dy,
                                *quadrant,
                                *work_area,
                                if snap_edges { snap_dist } else { 0 },
                                *borders,
                            );

                            let cur_rect = (left, top, width, height);
                            if cur_rect != *last_rect {
                                *last_rect = cur_rect;
                                SetWindowPos(
                                    *hwnd as HWND,
                                    std::ptr::null_mut(),
                                    left,
                                    top,
                                    width,
                                    height,
                                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                                );
                            }
                            return 1;
                        }
                    }
                }
            }
        }
        WM_LBUTTONUP => {
            // The left button moves a window, the right button resizes one.
            // Only end the drag this button started: taking any drag here
            // would let a stray click cancel a resize in progress, and
            // clearing the flag for the other button would leave the real
            // gesture running without a drag cursor.
            let was_dragging = if let Ok(mut drag) = ACTIVE_DRAG.lock() {
                if matches!(drag.as_ref(), Some(MouseDragMode::Move { .. })) {
                    drag.take()
                } else {
                    None
                }
            } else {
                None
            };

            if let Some(MouseDragMode::Move {
                hwnd,
                work_area,
                unmaximized,
                start_cursor,
                ..
            }) = was_dragging
            {
                set_drag_cursor(None);
                IS_DRAGGING.store(false, Ordering::Relaxed);
                if ALTSNAP_AUTO_MAXIMIZE.load(Ordering::Relaxed) {
                    let wa_x = work_area.0;
                    let wa_y = work_area.1;
                    let wa_right = wa_x + work_area.2;
                    let wa_bottom = wa_y + work_area.3;
                    // The corner zones are as wide as the snap distance, so
                    // they follow the setting the user chose.
                    let snap_dist = ALTSNAP_SNAP_DIST.load(Ordering::Relaxed).max(1);
                    let corner = snap_dist;

                    let total_moved = (pt.x - start_cursor.0).abs() + (pt.y - start_cursor.1).abs();
                    if !(unmaximized && total_moved < snap_dist * 2) {
                        if pt.y <= wa_y {
                            ShowWindowAsync(hwnd as HWND, SW_MAXIMIZE);
                        } else if pt.x <= wa_x && pt.y <= wa_y + corner {
                            snap_window(hwnd as HWND, SnapQuadrant::TopLeft);
                        } else if pt.x >= wa_right - 1 && pt.y <= wa_y + corner {
                            snap_window(hwnd as HWND, SnapQuadrant::TopRight);
                        } else if pt.x <= wa_x && pt.y >= wa_bottom - corner {
                            snap_window(hwnd as HWND, SnapQuadrant::BottomLeft);
                        } else if pt.x >= wa_right - 1 && pt.y >= wa_bottom - corner {
                            snap_window(hwnd as HWND, SnapQuadrant::BottomRight);
                        } else if pt.x <= wa_x {
                            snap_window(hwnd as HWND, SnapQuadrant::LeftHalf);
                        } else if pt.x >= wa_right - 1 {
                            snap_window(hwnd as HWND, SnapQuadrant::RightHalf);
                        }
                    }
                }
                return 1;
            }
        }
        WM_RBUTTONUP => {
            // The right button resizes a window; the left one moves it. Only
            // the resize is ended here, and only its own cursor is cleared.
            let was_resizing = if let Ok(mut drag) = ACTIVE_DRAG.lock() {
                if matches!(drag.as_ref(), Some(MouseDragMode::Resize { .. })) {
                    drag.take().is_some()
                } else {
                    false
                }
            } else {
                false
            };

            if was_resizing {
                set_drag_cursor(None);
                IS_DRAGGING.store(false, Ordering::Relaxed);
                return 1;
            }
        }
        _ => {}
    }

    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

/// Should the system-wide mouse hook be installed right now?
///
/// The hook exists so a physical mouse can drive the window management. With
/// that opt-in turned off there is nothing for it to do, and leaving it
/// installed routes every mouse event on the machine into this process for
/// nothing — for as long as the app runs.
fn hook_wanted(enabled: bool, allow_physical: bool) -> bool {
    enabled && allow_physical
}

/// Start the background thread that owns the low-level mouse hook.
///
/// The hook is installed only while the feature is actually on. It is a
/// system-wide input hook: leaving it installed while the feature is off
/// means every mouse event on the machine is routed into this process for
/// nothing, for as long as the app runs. Installing and removing it as the
/// setting changes keeps that cost off the machine.
///
/// A timer wakes the message loop regularly so the setting can be
/// re-checked — the loop would otherwise sit in GetMessageW and never
/// notice the change.
pub fn start_mouse_hook(running: Arc<AtomicBool>, config: Arc<Mutex<crate::config::Config>>) {
    let cache_running = running.clone();
    std::thread::Builder::new()
        .name("cc-snap-targets".into())
        .spawn(move || {
            while cache_running.load(Ordering::Relaxed) {
                let mut targets = Vec::new();
                if hook_wanted(
                    ALTSNAP_ENABLED.load(Ordering::Relaxed),
                    ALTSNAP_ALLOW_PHYSICAL.load(Ordering::Relaxed),
                ) {
                    unsafe {
                        EnumWindows(enum_snap_windows, &mut targets as *mut _ as LPARAM);
                    }
                }
                if let Ok(mut cache) = SNAP_TARGET_CACHE.lock() {
                    *cache = targets;
                }
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        })
        .ok();

    if let Ok(cfg) = config.lock() {
        update_config(&cfg.altsnap);
    }
    std::thread::Builder::new()
        .name("cc-altsnap-mouse".into())
        .spawn(move || {
            crate::platform::attach_to_interactive_desktop();
            unsafe {
                HOOK_THREAD_ID.store(GetCurrentThreadId(), Ordering::SeqCst);
                let hmod = GetModuleHandleW(std::ptr::null());
                let mut hook: *mut c_void = std::ptr::null_mut();
                let mut msg: MSG = std::mem::zeroed();

                // The thread needs a message queue before the timer can post
                // to it.
                PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, 0);
                SetTimer(std::ptr::null_mut(), TIMER_ID, 500, std::ptr::null_mut());

                while running.load(Ordering::Relaxed) {
                    let wanted = hook_wanted(
                        ALTSNAP_ENABLED.load(Ordering::Relaxed),
                        ALTSNAP_ALLOW_PHYSICAL.load(Ordering::Relaxed),
                    );
                    if wanted && hook.is_null() {
                        hook = SetWindowsHookExW(WH_MOUSE_LL, altsnap_mouse_proc, hmod, 0);
                        if hook.is_null() {
                            let err = GetLastError();
                            crate::platform::log_debug(&format!(
                                "[altsnap] failed to install WH_MOUSE_LL hook: error {err}"
                            ));
                        } else {
                            crate::platform::log_debug("[altsnap] WH_MOUSE_LL hook installed");
                        }
                    } else if !wanted && !hook.is_null() {
                        UnhookWindowsHookEx(hook);
                        hook = std::ptr::null_mut();
                        crate::platform::log_debug("[altsnap] WH_MOUSE_LL hook removed");
                    }

                    let ret = GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0);
                    if ret <= 0 {
                        break;
                    }
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                KillTimer(std::ptr::null_mut(), TIMER_ID);
                if !hook.is_null() {
                    UnhookWindowsHookEx(hook);
                    crate::platform::log_debug("[altsnap] WH_MOUSE_LL hook unhooked cleanly");
                }
            }
        })
        .ok();
}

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
        // Physical input is ignored by default so an installed AltSnap /
        // PowerToys keeps working, and handled only when opted in.
        assert!(!hook_should_handle(false, false));
        assert!(hook_should_handle(false, true));
    }

    #[test]
    fn the_hook_is_only_installed_while_the_feature_is_on() {
        // The default is a physical-mouse opt-in, so the system-wide hook
        // must not be installed at all until the user asks for it.
        assert!(!hook_wanted(true, false));
        assert!(!hook_wanted(false, false));
        // Both switches on: the hook earns its keep.
        assert!(hook_wanted(true, true));
        // The feature itself turned off: nothing to do.
        assert!(!hook_wanted(false, true));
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
