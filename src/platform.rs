//! OS-integration helpers ported from the original app's loopers/installers:
//! fullscreen detection (`FullScreenLoopDisabler`) and autostart registration
//! (`StartupTaskInstaller`, non-Steam variant).

#![allow(non_snake_case, non_upper_case_globals)]

use std::ffi::c_void;
use std::time::{Duration, Instant};

#[cfg(feature = "gui")]
mod overlay;
mod registry;
#[cfg(all(test, feature = "gui"))]
use overlay::to_physical;
#[cfg(feature = "gui")]
pub use overlay::*;
#[cfg(feature = "gui")]
use overlay::{find_target_hwnd, DwmSetWindowAttribute};
pub use registry::*;
#[cfg(test)]
use registry::{
    decode_nav_backup, encode_nav_backup, reg_delete_value, reg_read_dword, reg_read_string,
    reg_write_dword, reg_write_string, NavBackup,
};

type HWND = *mut c_void;
type HANDLE = *mut c_void;
type HKEY = *mut c_void;
type HINSTANCE = *mut c_void;
type LPARAM = isize;
type LRESULT = isize;
// LONG: the registry API returns 32 bits; the upper half of the register is
// undefined, so a wider type could misread success as an error.
type LSTATUS = i32;
type DWORD = u32;
type BOOL = i32;
type WPARAM = usize;
type HCURSOR = *mut c_void;

#[repr(C)]
struct RECT {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct MONITORINFO {
    cbSize: DWORD,
    rcMonitor: RECT,
    rcWork: RECT,
    dwFlags: DWORD,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

#[link(name = "user32")]
extern "system" {
    fn RegisterHotKey(hwnd: HWND, id: i32, fsModifiers: u32, vk: u32) -> BOOL;
    fn UnregisterHotKey(hwnd: HWND, id: i32) -> BOOL;
    fn PostThreadMessageW(idThread: DWORD, msg: u32, wParam: WPARAM, lParam: LPARAM) -> BOOL;
    fn PeekMessageW(msg: *mut MSG, hwnd: HWND, min: u32, max: u32, remove: u32) -> BOOL;
    #[cfg(feature = "gui")]
    fn WindowFromPoint(point: POINT) -> HWND;
    fn GetClassNameW(hwnd: HWND, buf: *mut u16, max: i32) -> i32;
    #[cfg(feature = "gui")]
    fn GetAsyncKeyState(vk: i32) -> i16;
}

const WM_HOTKEY: u32 = 0x0312;
const WM_USER_RELOAD_HOTKEY: u32 = 0x0400 + 201;
static HOTKEY_THREAD_ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub const MOD_SHIFT: u32 = 1 << 0;
pub const MOD_CONTROL: u32 = 1 << 1;
pub const MOD_MENU: u32 = 1 << 2;
pub const MOD_WIN: u32 = 1 << 3;

#[cfg(feature = "gui")]
pub const VK_LBUTTON: u32 = 0x01;

/// Set when the configured hotkey fires, so the main loop can act on it.
static HOTKEY_FIRED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Consume the hotkey edge (true at most once per press).
pub fn take_hotkey() -> bool {
    HOTKEY_FIRED.swap(false, std::sync::atomic::Ordering::SeqCst)
}

/// Register the global hotkey chord to watch for (0 = disabled).
static HOTKEY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Pack a chord into the single u64 the atomics can hold.
pub const fn pack_hotkey(mods: u32, vk: u32) -> u64 {
    ((mods as u64) << 32) | vk as u64
}

/// Map internal modifier flags to Win32 RegisterHotKey modifiers.
fn to_register_hotkey_modifiers(mods: u32) -> u32 {
    let mut out = 0x4000; // MOD_NOREPEAT
    if mods & MOD_SHIFT != 0 {
        out |= 0x0004;
    }
    if mods & MOD_CONTROL != 0 {
        out |= 0x0002;
    }
    if mods & MOD_MENU != 0 {
        out |= 0x0001;
    }
    if mods & MOD_WIN != 0 {
        out |= 0x0008;
    }
    out
}

/// Change (or with `None`, disable) the global toggle shortcut at runtime.
///
/// Uses native Win32 `RegisterHotKey` instead of dangerous low-level hooks (`WH_KEYBOARD_LL`).
/// This guarantees 0% chance of blocking or freezing the physical keyboard on the system.
pub fn set_hotkey(chord: Option<(u32, u32)>) {
    use std::sync::atomic::Ordering;
    static THREAD_STARTED: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
    let packed = match chord {
        Some((mods, vk)) => pack_hotkey(mods, vk),
        None => 0,
    };
    HOTKEY.store(packed, Ordering::SeqCst);
    if THREAD_STARTED.swap(true, Ordering::SeqCst) {
        let tid = HOTKEY_THREAD_ID.load(Ordering::SeqCst);
        if tid != 0 {
            unsafe {
                PostThreadMessageW(tid, WM_USER_RELOAD_HOTKEY, 0, 0);
            }
        }
        return;
    }
    std::thread::spawn(|| unsafe {
        attach_thread_to_desktop();
        let tid = GetCurrentThreadId();
        HOTKEY_THREAD_ID.store(tid, Ordering::SeqCst);

        // Force creation of the message queue for this thread
        let mut msg: MSG = std::mem::zeroed();
        PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, 0);

        let mut registered = false;
        let apply = |reg: &mut bool| {
            if *reg {
                UnregisterHotKey(std::ptr::null_mut(), 1);
                *reg = false;
            }
            let want = HOTKEY.load(Ordering::SeqCst);
            let want_mods = (want >> 32) as u32;
            let want_vk = (want & 0xFFFF_FFFF) as u32;
            if want_vk != 0 {
                let win_mods = to_register_hotkey_modifiers(want_mods);
                if RegisterHotKey(std::ptr::null_mut(), 1, win_mods, want_vk) != 0 {
                    *reg = true;
                    log_debug(&format!("[hotkey] Registered chord vk={want_vk:#x} mods={win_mods:#x} via RegisterHotKey"));
                } else {
                    let msg = format!(
                        "[hotkey] RegisterHotKey failed for vk={want_vk:#x} mods={win_mods:#x}"
                    );
                    log_debug(&msg);
                    eprintln!("{msg}");
                    crate::osd::show_info(
                        "⚠",
                        &crate::osd::tr("Shortcut unavailable", "الاختصار غير متاح"),
                        &crate::osd::tr(
                            "Another app may already use this hotkey",
                            "قد يكون برنامج آخر يستخدم هذا الاختصار",
                        ),
                    );
                }
            }
        };

        apply(&mut registered);

        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if msg.message == WM_HOTKEY {
                HOTKEY_FIRED.store(true, Ordering::SeqCst);
            } else if msg.message == WM_USER_RELOAD_HOTKEY {
                apply(&mut registered);
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if registered {
            UnregisterHotKey(std::ptr::null_mut(), 1);
        }
    });
}

/// Window classes that are text inputs in their own right.
///
/// A click on one of these is a click into a text field, so there is no
/// need to ask the accessibility API.
#[cfg(feature = "gui")]
const EDIT_CLASSES: &[&str] = &[
    "Edit",
    "TEdit",
    "TMemo",
    "RichEdit",
    "RICHEDIT",
    "RichEdit20W",
    "RichEdit20A",
    "RICHEDIT50W",
    "ThunderTextBox",
    "RichEditD2DPT",
    "RichEditD2DT",
    "RICHEDIT50",
    "NotepadEdit",
];

/// Classes that *hold* text fields but are not one.
///
/// The Chromium and Electron widget host covers a whole page, and the
/// classic Notepad class is the frame around the edit control, so a click
/// on either of them says nothing on its own. These fall through to the
/// accessibility checks, which look at what is actually under the pointer.
#[cfg(feature = "gui")]
const EDIT_CONTAINER_CLASSES: &[&str] = &[
    "TextEdit",
    "TextEditor",
    "_WwG",
    "Notepad",
    "TextBox",
    "Scintilla",
];

/// Was the last left-click inside a text input?
///
/// Set by the text-click watcher, which decides it on its own thread.
static CLICK_IN_TEXT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static CLICK_WAS_IBEAM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LAST_LCLICK_TIME: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LAST_CONTROLLER_TIME: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LAST_CLICK_WAS_CONTROLLER: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn note_controller_activity() {
    let now_ms = (crate::steady_seconds() * 1000.0) as u64;
    LAST_CONTROLLER_TIME.store(now_ms, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(feature = "gui")]
pub fn controller_used_within_ms(ms: u64) -> bool {
    let last = LAST_CONTROLLER_TIME.load(std::sync::atomic::Ordering::Relaxed);
    if last == 0 {
        return false;
    }
    let now = (crate::steady_seconds() * 1000.0) as u64;
    now.saturating_sub(last) <= ms
}

#[cfg(feature = "gui")]
pub fn last_click_was_controller() -> bool {
    LAST_CLICK_WAS_CONTROLLER.load(std::sync::atomic::Ordering::Relaxed)
        && last_click_within_ms(500)
}

#[cfg(feature = "gui")]
pub fn last_click_within_ms(ms: u64) -> bool {
    let last = LAST_LCLICK_TIME.load(std::sync::atomic::Ordering::SeqCst);
    if last == 0 {
        return false;
    }
    let now = (crate::steady_seconds() * 1000.0) as u64;
    now.saturating_sub(last) <= ms
}

static CONTROLLER_LBUTTON_DOWN: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
/// When the click in progress started, in milliseconds.
static CONTROLLER_LBUTTON_SINCE: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
/// How long a click may be "in progress" before it is treated as forgotten.
#[cfg(any(feature = "gui", test))]
const CONTROLLER_CLICK_MAX_MS: u64 = 2_000;
static CLICK_START_POS: std::sync::Mutex<Option<(i32, i32)>> = std::sync::Mutex::new(None);
static IS_DRAGGING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Record a controller left-click natively in-process. Inspects text-box status
/// immediately without any low-level OS mouse hooks.
pub fn note_controller_left_click() {
    let now_ms = (crate::steady_seconds() * 1000.0) as u64;
    LAST_LCLICK_TIME.store(now_ms, std::sync::atomic::Ordering::SeqCst);
    LAST_CLICK_WAS_CONTROLLER.store(true, std::sync::atomic::Ordering::SeqCst);
    CONTROLLER_LBUTTON_SINCE.store(now_ms, std::sync::atomic::Ordering::SeqCst);
    CONTROLLER_LBUTTON_DOWN.store(true, std::sync::atomic::Ordering::SeqCst);
    IS_DRAGGING.store(false, std::sync::atomic::Ordering::SeqCst);
    CLICK_WAS_IBEAM.store(is_cursor_ibeam(), std::sync::atomic::Ordering::SeqCst);
    push_foreground();
    // Only remember where the click landed. Deciding whether that is a text
    // box can mean a cross-process accessibility query, which blocks while
    // the target app is busy; it runs on the text-click watcher instead of
    // the input thread, so a hung window can never freeze the controller.
    unsafe {
        let mut pt: POINT = std::mem::zeroed();
        if GetCursorPos(&mut pt) != 0 {
            if let Ok(mut pending) = PENDING_CLICK.lock() {
                *pending = Some((pt.x, pt.y));
            }
            if let Ok(mut start) = CLICK_START_POS.lock() {
                *start = Some((pt.x, pt.y));
            }
        }
    }
}

pub fn note_controller_left_release() {
    CONTROLLER_LBUTTON_DOWN.store(false, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(feature = "gui")]
pub fn is_controller_lbutton_down() -> bool {
    if !CONTROLLER_LBUTTON_DOWN.load(std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    // A click that has been "in progress" for seconds is not in progress, it
    // is a flag that was never cleared. While it stays set, every later
    // click is ignored and the on-screen keyboard never appears again.
    let since = CONTROLLER_LBUTTON_SINCE.load(std::sync::atomic::Ordering::Relaxed);
    let now = (crate::steady_seconds() * 1000.0) as u64;
    if click_is_stale(since, now) {
        CONTROLLER_LBUTTON_DOWN.store(false, std::sync::atomic::Ordering::SeqCst);
        return false;
    }
    true
}

/// Has a controller click been "in progress" for too long to be real?
#[cfg(any(feature = "gui", test))]
pub fn click_is_stale(since_ms: u64, now_ms: u64) -> bool {
    now_ms.saturating_sub(since_ms) > CONTROLLER_CLICK_MAX_MS
}

pub fn check_controller_drag() {
    if !CONTROLLER_LBUTTON_DOWN.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    unsafe {
        let mut cur: POINT = std::mem::zeroed();
        if GetCursorPos(&mut cur) != 0 {
            if let Ok(start) = CLICK_START_POS.lock() {
                if let Some((sx, sy)) = *start {
                    let dx = (cur.x - sx).abs();
                    let dy = (cur.y - sy).abs();
                    // If pointer moved more than 8 pixels while holding left click,
                    // the user is selecting text or dragging. Cancel any virtual keyboard popup.
                    if dx > 8 || dy > 8 {
                        IS_DRAGGING.store(true, std::sync::atomic::Ordering::SeqCst);
                        CLICK_IN_TEXT.store(false, std::sync::atomic::Ordering::SeqCst);
                        CLICK_WAS_IBEAM.store(false, std::sync::atomic::Ordering::SeqCst);
                    }
                }
            }
        }
    }
}

#[cfg(feature = "gui")]
pub fn is_controller_dragging() -> bool {
    IS_DRAGGING.load(std::sync::atomic::Ordering::Relaxed)
}

/// Where the last controller click landed, waiting to be classified.
static PENDING_CLICK: std::sync::Mutex<Option<(i32, i32)>> = std::sync::Mutex::new(None);

/// Classify a pending controller click (call from a background thread).
#[cfg(feature = "gui")]
fn classify_pending_click() {
    let pending = PENDING_CLICK.lock().ok().and_then(|mut p| p.take());
    let was_ibeam = CLICK_WAS_IBEAM.swap(false, std::sync::atomic::Ordering::SeqCst);
    if is_controller_dragging() {
        return;
    }
    if let Some((x, y)) = pending {
        if point_is_text_field(POINT { x, y }, was_ibeam) {
            CLICK_IN_TEXT.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

#[cfg(feature = "gui")]
pub fn is_physical_mouse_button_down() -> bool {
    if controller_used_within_ms(300) {
        return false;
    }
    let down = unsafe { GetAsyncKeyState(VK_LBUTTON as i32) < 0 };
    if down {
        LAST_CLICK_WAS_CONTROLLER.store(false, std::sync::atomic::Ordering::Relaxed);
    }
    down
}

#[cfg(feature = "gui")]
pub fn cursor_is_inside_overlay() -> bool {
    let ov = overlay_hwnd() as HWND;
    if ov.is_null() {
        return false;
    }
    unsafe {
        let mut pt: POINT = std::mem::zeroed();
        if GetCursorPos(&mut pt) == 0 {
            return false;
        }
        let under = WindowFromPoint(pt);
        if under.is_null() {
            return false;
        }
        if under == ov || GetAncestor(under, GA_ROOT) == ov || GetParent(under) == ov {
            return true;
        }
        let mut rect: RECT = std::mem::zeroed();
        if GetWindowRect(ov, &mut rect) != 0 {
            return pt.x >= rect.left
                && pt.x <= rect.right
                && pt.y >= rect.top
                && pt.y <= rect.bottom;
        }
        false
    }
}

#[repr(C)]
struct CURSORINFO {
    cbSize: DWORD,
    flags: DWORD,
    hCursor: HCURSOR,
    ptScreenPos: POINT,
}

#[repr(C)]
struct ICONINFO {
    fIcon: BOOL,
    xHotspot: DWORD,
    yHotspot: DWORD,
    hbmMask: *mut c_void,
    hbmColor: *mut c_void,
}

#[link(name = "gdi32")]
extern "system" {
    fn DeleteObject(ho: *mut c_void) -> BOOL;
}

/// Is the pointer showing the hand cursor (a link or button in browsers,
/// Electron apps and many modern programs)? Reading the cursor shape is a
/// cheap local call, unlike accessibility queries, which also make browsers
/// switch on their full accessibility tree and slow down.
pub fn cursor_is_hand() -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn GetCursorInfo(pci: *mut CURSORINFO) -> BOOL;
        fn LoadCursorW(inst: HINSTANCE, name: usize) -> HCURSOR;
    }
    static HAND: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let hand = *HAND.get_or_init(|| unsafe { LoadCursorW(std::ptr::null_mut(), 32649) as usize }); // IDC_HAND
    if hand == 0 {
        return false;
    }
    unsafe {
        let mut ci: CURSORINFO = std::mem::zeroed();
        ci.cbSize = std::mem::size_of::<CURSORINFO>() as DWORD;
        GetCursorInfo(&mut ci) != 0 && ci.flags != 0 && ci.hCursor as usize == hand
    }
}

pub fn is_cursor_ibeam() -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn GetCursorInfo(pci: *mut CURSORINFO) -> BOOL;
        fn LoadCursorW(inst: HINSTANCE, name: usize) -> HCURSOR;
        fn LoadImageW(
            hinst: HINSTANCE,
            lpszName: usize,
            uType: u32,
            cxDesired: i32,
            cyDesired: i32,
            fuLoad: u32,
        ) -> *mut c_void;
        fn GetIconInfo(hIcon: HCURSOR, piconinfo: *mut ICONINFO) -> BOOL;
    }
    unsafe {
        let mut ci: CURSORINFO = std::mem::zeroed();
        ci.cbSize = std::mem::size_of::<CURSORINFO>() as DWORD;
        if GetCursorInfo(&mut ci) != 0 && ci.flags != 0 && !ci.hCursor.is_null() {
            // 1. Direct handle match with system default IDC_IBEAM (32513)
            let ibeam = LoadCursorW(std::ptr::null_mut(), 32513);
            if !ibeam.is_null() && ci.hCursor == ibeam {
                return true;
            }
            // 2. Shared cursor image match (OCR_IBEAM = 32513)
            let ocr_ibeam = LoadImageW(
                std::ptr::null_mut(),
                32513,
                2, // IMAGE_CURSOR
                0,
                0,
                0x00008000, // LR_SHARED
            );
            if !ocr_ibeam.is_null() && std::ptr::eq(ci.hCursor, ocr_ibeam) {
                return true;
            }
            // 3. Hotspot check: standard arrow has hotspot (0, 0), whereas I-beam hotspot is centered
            let mut ii: ICONINFO = std::mem::zeroed();
            if GetIconInfo(ci.hCursor, &mut ii) != 0 {
                if !ii.hbmMask.is_null() {
                    DeleteObject(ii.hbmMask);
                }
                if !ii.hbmColor.is_null() {
                    DeleteObject(ii.hbmColor);
                }
                if ii.xHotspot >= 3
                    && ii.yHotspot >= 4
                    && (ii.xHotspot as i32 - ii.yHotspot as i32).abs() <= 6
                {
                    return true;
                }
            }
        }
        false
    }
}

/// Query Microsoft Active Accessibility (MSAA) at screen coordinates `pt`.
/// Catches text boxes in Discord, Chrome, Edge, WinUI, VS Code, Slack, etc.
#[cfg(feature = "gui")]
pub fn check_accessible_text(pt: POINT) -> bool {
    use windows::{core::VARIANT, Win32::UI::Accessibility::AccessibleObjectFromPoint};
    let Ok(_apartment) = crate::com::Apartment::start() else {
        return false;
    };
    unsafe {
        let mut accessible = None;
        let mut child = VARIANT::default();
        if AccessibleObjectFromPoint(
            windows::Win32::Foundation::POINT { x: pt.x, y: pt.y },
            &mut accessible,
            &mut child,
        )
        .is_err()
        {
            return false;
        }
        let Some(accessible) = accessible else {
            return false;
        };
        let Ok(role) = accessible.get_accRole(&child) else {
            return false;
        };
        let Ok(state) = accessible.get_accState(&child) else {
            return false;
        };
        let (Ok(role), Ok(state)) = (i32::try_from(&role), i32::try_from(&state)) else {
            return false;
        };
        state & (0x40 | 0x01) == 0 && matches!(role, 42 | 46)
    }
}

#[cfg(feature = "gui")]
fn inspect_uia_element(
    el: &windows::Win32::UI::Accessibility::IUIAutomationElement,
) -> Option<bool> {
    use windows::Win32::UI::Accessibility::{IUIAutomationValuePattern, UIA_ValuePatternId};
    unsafe {
        match el.CurrentControlType().ok()?.0 {
            50004 | 50003 => {
                let pattern: IUIAutomationValuePattern =
                    el.GetCurrentPatternAs(UIA_ValuePatternId).ok()?;
                Some(!pattern.CurrentIsReadOnly().ok()?.as_bool())
            }
            50020 | 50000 | 50002 | 50005 | 50006 | 50008 | 50013 | 50014 => Some(false),
            _ => None,
        }
    }
}

/// Query the actual UI Automation interface using SDK-generated bindings.
#[cfg(feature = "gui")]
pub fn check_uia_text(pt: POINT) -> Option<bool> {
    use windows::Win32::{
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
        UI::Accessibility::{CUIAutomation, IUIAutomation},
    };
    let _apartment = crate::com::Apartment::start().ok()?;
    unsafe {
        let uia: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        if let Ok(element) =
            uia.ElementFromPoint(windows::Win32::Foundation::POINT { x: pt.x, y: pt.y })
        {
            if let Some(result) = inspect_uia_element(&element) {
                return Some(result);
            }
        }
        let element = uia.GetFocusedElement().ok()?;
        inspect_uia_element(&element).filter(|result| *result)
    }
}

/// A focus identity is needed even when two fields share the same browser HWND.
#[cfg(feature = "gui")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextFocus {
    pub runtime_id: Vec<i32>,
    pub public_text: bool,
}

#[cfg(feature = "gui")]
#[cfg(all(feature = "gui", not(test)))]
pub fn focused_text_context() -> Option<TextFocus> {
    use windows::Win32::{
        System::{
            Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
            Ole::{SafeArrayDestroy, SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound},
        },
        UI::Accessibility::{
            CUIAutomation, IUIAutomation, UIA_ComboBoxControlTypeId, UIA_EditControlTypeId,
        },
    };
    let _apartment = crate::com::Apartment::start().ok()?;
    unsafe {
        let uia: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let element = uia.GetFocusedElement().ok()?;
        let ct = element.CurrentControlType().ok()?;
        let public_text = !element.CurrentIsPassword().ok()?.as_bool()
            && (ct == UIA_EditControlTypeId || ct == UIA_ComboBoxControlTypeId);
        let array = element.GetRuntimeId().ok()?;
        if array.is_null() {
            return None;
        }
        struct ArrayGuard(*mut windows::Win32::System::Com::SAFEARRAY);
        impl Drop for ArrayGuard {
            fn drop(&mut self) {
                unsafe {
                    let _ = SafeArrayDestroy(self.0);
                }
            }
        }
        let _guard = ArrayGuard(array);
        let lower = SafeArrayGetLBound(array, 1).ok()?;
        let upper = SafeArrayGetUBound(array, 1).ok()?;
        if upper < lower || upper.saturating_sub(lower) > 64 {
            return None;
        }
        let mut runtime_id = Vec::new();
        for i in lower..=upper {
            let mut value = 0i32;
            SafeArrayGetElement(array, &i, &mut value as *mut i32 as _).ok()?;
            runtime_id.push(value);
        }
        Some(TextFocus {
            runtime_id,
            public_text,
        })
    }
}

#[cfg(feature = "gui")]
#[cfg(all(feature = "gui", not(test)))]
pub fn can_erase_before_caret(expected: &str) -> bool {
    use windows::Win32::{
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
        UI::Accessibility::{
            CUIAutomation, IUIAutomation, IUIAutomationTextPattern, TextPatternRangeEndpoint_Start,
            TextUnit_Character, UIA_TextPatternId,
        },
    };
    fn inspect(expected: &str) -> Option<bool> {
        if [0x11, 0x12, 0x5B, 0x5C]
            .into_iter()
            .any(crate::win32::async_key_down)
        {
            return Some(false);
        }
        let count = i32::try_from(expected.chars().count()).ok()?;
        if count == 0 || count > 4096 {
            return Some(false);
        }
        let _apartment = crate::com::Apartment::start().ok()?;
        unsafe {
            let uia: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
            let element = uia.GetFocusedElement().ok()?;
            if element.CurrentIsPassword().ok()?.as_bool() {
                return Some(false);
            }
            let pattern: IUIAutomationTextPattern =
                element.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
            let selections = pattern.GetSelection().ok()?;
            if selections.Length().ok()? != 1 {
                return Some(false);
            }
            let range = selections.GetElement(0).ok()?;
            if !range.GetText(1).ok()?.is_empty() {
                return Some(false);
            }
            if range
                .MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -count)
                .ok()?
                != -count
            {
                return Some(false);
            }
            Some(range.GetText(-1).ok()? == expected)
        }
    }
    inspect(expected).unwrap_or(false)
}

/// Decide whether a click at `pt` landed on something that accepts typed text.
/// Avoids false positives from static text hover, read-only labels, or window backgrounds.
#[cfg(feature = "gui")]
fn point_is_text_field(pt: POINT, was_ibeam: bool) -> bool {
    unsafe {
        let under = WindowFromPoint(pt);
        if under.is_null() {
            return false;
        }
        let ov = overlay_hwnd() as HWND;
        if !ov.is_null()
            && (under == ov || GetAncestor(under, GA_ROOT) == ov || GetParent(under) == ov)
        {
            return false;
        }
        let mut pid: DWORD = 0;
        GetWindowThreadProcessId(under, &mut pid);
        if pid == std::process::id() {
            return false;
        }

        // 1. If click lands inside Windows Taskbar or Desktop (or any of their child controls),
        // strictly require UI Automation or MSAA to verify an editable search field.
        let mut cur = under;
        let mut is_shell = false;
        while !cur.is_null() {
            let mut buf = [0u16; 64];
            let len = GetClassNameW(cur, buf.as_mut_ptr(), 64);
            if len > 0 {
                let c = String::from_utf16_lossy(&buf[..len as usize]);
                if c == "Shell_TrayWnd"
                    || c == "Shell_SecondaryTrayWnd"
                    || c == "TopLevelWindowForOverflowXamlIsland"
                    || c == "TaskListThumbnailWnd"
                    || c == "Progman"
                    || c == "WorkerW"
                {
                    is_shell = true;
                    break;
                }
            }
            let parent = GetParent(cur);
            if parent == cur {
                break;
            }
            cur = parent;
        }
        if is_shell {
            if let Some(is_text) = check_uia_text(pt) {
                return is_text;
            }
            return check_accessible_text(pt);
        }
    }

    let class = window_class_at(pt);
    let class_name = class.as_deref().unwrap_or("");

    // 2. If click lands inside Explorer file list, it's selecting files unless search or rename edit box is open.
    if class_name == "SysListView32"
        || class_name == "SHELLDLL_DefView"
        || class_name == "CabinetWClass"
        || class_name == "ShellTabWindowClass"
        || class_name == "XamlExplorerHostIslandWindow"
    {
        if let Some(is_text) = check_uia_text(pt) {
            return is_text;
        }
        return check_accessible_text(pt);
    }

    // 3. Known native edit class (must not have ES_READONLY style).
    if EDIT_CLASSES.iter().any(|e| class_name.starts_with(e)) {
        unsafe {
            let under = WindowFromPoint(pt);
            if !under.is_null() {
                let style = GetWindowLongPtrW(under, -16) as u32; // GWL_STYLE
                if style & 0x0800 != 0 {
                    // ES_READONLY
                    return false;
                }
            }
        }
        return true;
    }

    // 4. Query UI Automation (UIA) - Catches WinUI 3, XAML, Settings search, Start Menu, Chrome, Edge, Discord
    if let Some(is_text) = check_uia_text(pt) {
        return is_text;
    }

    // 5. Query MSAA fallback
    if check_accessible_text(pt) {
        return true;
    }

    // 6. A class that holds text fields but is not one — a browser page, or
    //    the frame around a classic Notepad editor. Only the accessibility
    //    checks above can say whether this particular spot takes text.
    if EDIT_CONTAINER_CLASSES
        .iter()
        .any(|e| class_name.starts_with(e))
    {
        return false;
    }

    // 6. Blinking text insertion caret on foreground thread belonging to clicked window
    unsafe {
        let mut gi: GUITHREADINFO = std::mem::zeroed();
        gi.cbSize = std::mem::size_of::<GUITHREADINFO>() as DWORD;
        if GetGUIThreadInfo(0, &mut gi) != 0 && !gi.hwndCaret.is_null() {
            let under = WindowFromPoint(pt);
            if !under.is_null() {
                // The control that owns the caret, not the window it is in:
                // comparing whole windows would count a click on the menu
                // bar of an app that has a text field open as a click into
                // that text field.
                let caret_owner = GetAncestor(gi.hwndCaret, GA_PARENT);
                if under == gi.hwndCaret || (!caret_owner.is_null() && under == caret_owner) {
                    let cw = (gi.rcCaret.right - gi.rcCaret.left).abs();
                    let ch = (gi.rcCaret.bottom - gi.rcCaret.top).abs();
                    if cw > 0 && ch > 0 {
                        return true;
                    }
                }
            }
        }
    }

    // 7. Cursor shape fallback:
    // If user clicked inside an application window (not shell, not taskbar, not file list,
    // and not rejected by UIA as button/label) and cursor at click was I-beam, it is a text input.
    was_ibeam || is_cursor_ibeam()
}

#[cfg(feature = "gui")]
fn window_class_at(pt: POINT) -> Option<String> {
    unsafe {
        let hwnd = WindowFromPoint(pt);
        if hwnd.is_null() {
            return None;
        }
        let mut buf = [0u16; 128];
        let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if n <= 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..n as usize]))
    }
}

/// Consume the "clicked inside a text box" edge (true at most once per click).
/// Classifies a pending click first, so call this off the input thread.
#[cfg(feature = "gui")]
pub fn take_text_click() -> bool {
    // If the controller button is still held down, wait until release to confirm
    // whether the user is just clicking or dragging to select text!
    if is_controller_lbutton_down() {
        return false;
    }
    classify_pending_click();
    CLICK_IN_TEXT.swap(false, std::sync::atomic::Ordering::SeqCst)
}

/// Invalidate a text-click edge when desktop control is paused or disabled.
/// It must not reappear later as an automatic keyboard show after fullscreen
/// transitions, even if the click was still pending classification.
#[cfg(feature = "gui")]
pub fn discard_pending_text_click() {
    CLICK_IN_TEXT.store(false, std::sync::atomic::Ordering::SeqCst);
    CLICK_WAS_IBEAM.store(false, std::sync::atomic::Ordering::SeqCst);
    if let Ok(mut pending) = PENDING_CLICK.lock() {
        pending.take();
    }
}

#[repr(C)]
struct MSG {
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    time: DWORD,
    pt: POINT,
    l_private: DWORD,
}

#[link(name = "user32")]
extern "system" {
    fn GetMessageW(msg: *mut MSG, hwnd: HWND, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const MSG) -> i32;
    fn DispatchMessageW(msg: *const MSG) -> LRESULT;
}

#[link(name = "user32")]
extern "system" {
    fn GetForegroundWindow() -> HWND;
    fn GetWindowRect(hwnd: HWND, rect: *mut RECT) -> BOOL;
    fn MonitorFromWindow(hwnd: HWND, flags: DWORD) -> *mut c_void;
    fn GetMonitorInfoW(mon: *mut c_void, info: *mut MONITORINFO) -> BOOL;
    fn GetWindowThreadProcessId(hwnd: HWND, pid: *mut DWORD) -> DWORD;
    fn GetSystemMetrics(index: i32) -> i32;
    fn GetGUIThreadInfo(idThread: DWORD, gui: *mut GUITHREADINFO) -> BOOL;
    #[cfg(feature = "gui")]
    fn FindWindowW(class: *const u16, window: *const u16) -> HWND;
    fn GetCursorPos(point: *mut POINT) -> BOOL;
    #[cfg(feature = "gui")]
    fn GetWindowLongPtrW(hwnd: HWND, index: i32) -> isize;
    #[cfg(feature = "gui")]
    fn SetWindowLongPtrW(hwnd: HWND, index: i32, new: isize) -> isize;
    #[cfg(feature = "gui")]
    fn GetKeyboardLayout(idThread: DWORD) -> usize;
    fn GetWindowTextW(hwnd: HWND, lpString: *mut u16, nMaxCount: i32) -> i32;
}

#[cfg(feature = "gui")]
const GWL_EXSTYLE: i32 = -20;
#[cfg(feature = "gui")]
const WS_EX_TOPMOST: isize = 0x0000_0008;
#[cfg(feature = "gui")]
const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
#[cfg(feature = "gui")]
const WS_EX_NOACTIVATE: isize = 0x0800_0000;

#[cfg(feature = "gui")]
const SW_HIDE: i32 = 0;
#[cfg(feature = "gui")]
const SW_SHOWNOACTIVATE: i32 = 4;
#[cfg(feature = "gui")]
const SWP_NOSIZE: u32 = 0x0001;
#[cfg(feature = "gui")]
const SWP_NOMOVE: u32 = 0x0002;

#[link(name = "user32")]
extern "system" {
    fn GetCurrentThreadId() -> DWORD;
}

#[cfg(feature = "gui")]
#[link(name = "user32")]
extern "system" {
    fn ShowWindow(hwnd: HWND, cmd: i32) -> BOOL;
    fn ShowWindowAsync(hwnd: HWND, cmd: i32) -> BOOL;
    fn IsIconic(hwnd: HWND) -> BOOL;
    fn SetWindowPos(
        hwnd: HWND,
        insert_after: HWND,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> BOOL;
    fn InvalidateRect(hwnd: HWND, rect: *const RECT, erase: BOOL) -> BOOL;
    fn GetAncestor(hwnd: HWND, flags: u32) -> HWND;
}

#[cfg(feature = "gui")]
const SWP_NOZORDER: u32 = 0x0004;
#[cfg(feature = "gui")]
const SWP_NOACTIVATE: u32 = 0x0010;
#[cfg(feature = "gui")]
const SWP_NOOWNERZORDER: u32 = 0x0200;
#[cfg(feature = "gui")]
const SWP_ASYNCWINDOWPOS: u32 = 0x4000;

/// Extra `SetWindowPos` flag when `hwnd` belongs to another thread: the call
/// is posted instead of waiting for that thread, so the input loop, tray and
/// watchers never stall behind a busy window.
#[cfg(feature = "gui")]
fn async_flag(hwnd: HWND) -> u32 {
    let owner = unsafe { GetWindowThreadProcessId(hwnd, std::ptr::null_mut()) };
    if owner != 0 && owner != unsafe { GetCurrentThreadId() } {
        SWP_ASYNCWINDOWPOS
    } else {
        0
    }
}
#[cfg(feature = "gui")]
const GA_ROOT: u32 = 2;
#[cfg(feature = "gui")]
const GA_PARENT: u32 = 1;
#[cfg(feature = "gui")]
const SW_RESTORE: i32 = 9;

/// Give a window the app icon embedded in the executable (title bar and
/// taskbar). Does nothing when the build has no icon resource.
#[cfg(feature = "gui")]
pub fn set_app_icon(hwnd: HWND) {
    #[link(name = "user32")]
    extern "system" {
        fn LoadImageW(
            inst: HINSTANCE,
            name: usize,
            kind: u32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> *mut c_void;
        fn SendMessageW(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> HINSTANCE;
    }
    const IMAGE_ICON: u32 = 1;
    const LR_SHARED: u32 = 0x8000;
    const WM_SETICON: u32 = 0x0080;
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        for (which, size) in [(1usize, 32), (0usize, 16)] {
            // ICON_BIG = 1, ICON_SMALL = 0; resource id 1 (build.rs)
            let icon = LoadImageW(module, 1, IMAGE_ICON, size, size, LR_SHARED);
            if !icon.is_null() {
                SendMessageW(hwnd, WM_SETICON, which, icon as LPARAM);
            }
        }
    }
}

/// Apply Windows 11 immersive dark mode, rounded corners, and Mica backdrop to a standard application window.
#[cfg(feature = "gui")]
pub fn enforce_window_modern_theme(title: &str) -> bool {
    unsafe {
        let hwnd = find_target_hwnd(title);
        if hwnd.is_null() {
            return false;
        }
        set_app_icon(hwnd);
        let dark_mode: BOOL = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            20, // DWMWA_USE_IMMERSIVE_DARK_MODE
            &dark_mode as *const _ as *const c_void,
            std::mem::size_of::<BOOL>() as DWORD,
        );
        let corner_round: u32 = 2; // DWMWCP_ROUND
        let _ = DwmSetWindowAttribute(
            hwnd,
            33, // DWMWA_WINDOW_CORNER_PREFERENCE
            &corner_round as *const _ as *const c_void,
            std::mem::size_of::<u32>() as DWORD,
        );
        // Enable Windows 11 Mica Backdrop (DWMWA_SYSTEMBACKDROP_TYPE = 38, DWMSBT_MAINWINDOW = 2)
        let backdrop_mica: u32 = 2;
        let _ = DwmSetWindowAttribute(
            hwnd,
            38, // DWMWA_SYSTEMBACKDROP_TYPE
            &backdrop_mica as *const _ as *const c_void,
            std::mem::size_of::<u32>() as DWORD,
        );
        true
    }
}

#[repr(C)]
struct GUITHREADINFO {
    cbSize: DWORD,
    flags: DWORD,
    hwndActive: HWND,
    hwndFocus: HWND,
    hwndCapture: HWND,
    hwndMenuOwner: HWND,
    hwndMoveSize: HWND,
    hwndCaret: HWND,
    rcCaret: RECT,
}

pub const SM_CXSCREEN: i32 = 0;
pub const SM_CYSCREEN: i32 = 1;
const SPI_GETWORKAREA: u32 = 0x0030;

#[link(name = "user32")]
extern "system" {
    fn SystemParametersInfoW(
        uiAction: u32,
        uiParam: u32,
        pvParam: *mut c_void,
        fWinIni: u32,
    ) -> BOOL;
}

/// Primary screen size in pixels: `(width, height)`.
pub fn screen_size() -> (i32, i32) {
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}

/// Primary monitor work area in pixels (excluding taskbars and docked toolbars): `(x, y, width, height)`.
pub fn work_area() -> (i32, i32, i32, i32) {
    unsafe {
        let mut rc: RECT = std::mem::zeroed();
        if SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut rc as *mut _ as *mut c_void, 0) != 0 {
            let w = rc.right - rc.left;
            let h = rc.bottom - rc.top;
            if w > 100 && h > 100 {
                return (rc.left, rc.top, w, h);
            }
        }
        let (sw, sh) = screen_size();
        (0, 0, sw, sh)
    }
}

#[link(name = "user32")]
extern "system" {
    fn MonitorFromPoint(pt: POINT, flags: DWORD) -> *mut c_void;
}

fn monitor_work_area(mon: *mut c_void) -> Option<(i32, i32, i32, i32)> {
    if mon.is_null() {
        return None;
    }
    unsafe {
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as DWORD;
        if GetMonitorInfoW(mon, &mut mi) == 0 {
            return None;
        }
        let r = mi.rcWork;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        (w > 100 && h > 100).then_some((r.left, r.top, w, h))
    }
}

/// The monitor the user is working on: the one holding the focused window,
/// else the foreground window, else the one under the cursor.
fn active_monitor() -> *mut c_void {
    let ov = overlay_hwnd();
    let target = FOREGROUND.load(std::sync::atomic::Ordering::SeqCst);
    let fg = foreground_hwnd();
    for hwnd in [target, fg] {
        if hwnd != 0 && hwnd != ov && unsafe { IsWindow(hwnd as HWND) } != 0 {
            let mon = unsafe { MonitorFromWindow(hwnd as HWND, MONITOR_DEFAULTTONEAREST) };
            if !mon.is_null() {
                return mon;
            }
        }
    }
    let point = crate::win32::get_cursor_pos()
        .map(|(x, y)| POINT { x, y })
        .unwrap_or(POINT { x: 0, y: 0 });
    unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) }
}

/// The effective DPI of a monitor: 96 on a display at 100%.
///
/// `GetDpiForMonitor` lives in shcore.dll. It is the only way to ask about a
/// monitor the process has no window on.
fn monitor_dpi(mon: *mut c_void) -> u32 {
    #[link(name = "shcore")]
    extern "system" {
        fn GetDpiForMonitor(
            hmonitor: *mut c_void,
            dpi_type: i32,
            dpi_x: *mut u32,
            dpi_y: *mut u32,
        ) -> i32;
    }
    /// MDT_EFFECTIVE_DPI
    const MDT_EFFECTIVE_DPI: i32 = 0;
    if mon.is_null() {
        return 96;
    }
    let (mut x, mut y) = (96u32, 96u32);
    unsafe {
        if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut x, &mut y) != 0 {
            return 96;
        }
    }
    x.clamp(48, 480)
}

/// The DPI of the monitor the user is working on.
///
/// The process is per-monitor DPI aware, so a window that draws with fixed
/// pixel sizes has to scale them by this factor or it comes out at the
/// wrong size on a display that is not at 100%.
pub fn active_monitor_dpi() -> u32 {
    monitor_dpi(active_monitor())
}

/// Work area of the monitor the user is working on: the one holding the
/// window being typed into, else the foreground window, else the cursor.
/// Work area of the monitor the user is working on, in **physical pixels**.
///
/// The on-screen keyboard is laid out in logical points and needs
/// [`logical_area_active`] instead; this one is for the code that works in
/// pixels, such as the window-management engine.
pub fn work_area_active() -> (i32, i32, i32, i32) {
    if let Some(area) = monitor_work_area(active_monitor()) {
        return area;
    }
    work_area()
}

/// Monitor-specific presentation hint, refreshed on monitor changes and
/// periodically for mode switches. Native integer Hz remains a pacing hint,
/// not a claim of synchronization with a variable-refresh compositor.
pub struct WindowDisplayTiming {
    monitor: isize,
    hz: f32,
    checked: Instant,
}
impl WindowDisplayTiming {
    pub fn new(hwnd: usize) -> Self {
        let mut timing = Self {
            monitor: 0,
            hz: 60.0,
            checked: Instant::now() - Duration::from_secs(1),
        };
        timing.refresh(hwnd);
        timing
    }
    pub fn refresh(&mut self, hwnd: usize) -> f32 {
        use windows::{
            core::PCWSTR,
            Win32::{
                Foundation::HWND,
                Graphics::Gdi::{
                    EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromWindow, DEVMODEW,
                    ENUM_CURRENT_SETTINGS, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST,
                },
            },
        };
        unsafe {
            let monitor = MonitorFromWindow(HWND(hwnd as *mut _), MONITOR_DEFAULTTONEAREST);
            if monitor.0 as isize != self.monitor
                || self.checked.elapsed() >= Duration::from_millis(500)
            {
                self.monitor = monitor.0 as isize;
                self.checked = Instant::now();
                let mut info = MONITORINFOEXW::default();
                info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
                let mut mode = DEVMODEW {
                    dmSize: std::mem::size_of::<DEVMODEW>() as u16,
                    ..Default::default()
                };
                self.hz = if GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool()
                    && EnumDisplaySettingsW(
                        PCWSTR(info.szDevice.as_ptr()),
                        ENUM_CURRENT_SETTINGS,
                        &mut mode,
                    )
                    .as_bool()
                    && (30..=360).contains(&mode.dmDisplayFrequency)
                {
                    mode.dmDisplayFrequency as f32
                } else {
                    60.0
                };
            }
        }
        self.hz
    }
    pub fn hz(&self) -> f32 {
        self.hz
    }
}

/// UI zoom the overlay draws at (1.0 = 100%). Stored as `f32` bits so the
/// placement code that runs on the UI thread and the helpers that run before
/// the window exists agree without locking.
#[cfg(feature = "gui")]
static OVERLAY_ZOOM: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000); // 1.0f32

/// Set the overlay UI zoom. The keyboard keeps its layout in points and egui
/// magnifies everything by this factor, so a point covers `dpi/96 * zoom`
/// physical pixels. Clamped to the range a config may carry so a hand-edited
/// file cannot produce a degenerate factor.
#[cfg(feature = "gui")]
pub fn set_overlay_zoom(zoom: f32) {
    OVERLAY_ZOOM.store(
        clamp_zoom(zoom).to_bits(),
        std::sync::atomic::Ordering::SeqCst,
    );
}

/// Effective fit zoom may be smaller than the user's configurable minimum.
#[cfg(feature = "gui")]
pub fn set_overlay_fit_zoom(zoom: f32) {
    let zoom = if zoom.is_finite() {
        zoom.clamp(0.05, crate::config::KB_SCALE_MAX)
    } else {
        1.0
    };
    OVERLAY_ZOOM.store(zoom.to_bits(), std::sync::atomic::Ordering::SeqCst);
}

#[cfg(any(feature = "gui", test))]
fn clamp_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() {
        zoom.clamp(crate::config::KB_SCALE_MIN, crate::config::KB_SCALE_MAX)
    } else {
        1.0
    }
}

#[cfg(feature = "gui")]
pub(crate) fn overlay_zoom() -> f32 {
    f32::from_bits(OVERLAY_ZOOM.load(std::sync::atomic::Ordering::SeqCst))
}

/// A monitor's work area in logical points, with the factor that converts
/// logical points to physical pixels on that monitor.
///
/// The overlay is laid out in logical points — the unit egui works in — and
/// Windows places windows in physical pixels. Carrying the factor along
/// keeps the two apart: at 96 DPI it is 1.0 and the two units are the same.
/// The factor includes the overlay UI zoom, because egui applies that zoom
/// on top of the monitor DPI (`pixels_per_point = zoom * dpi_scale`).
#[cfg(feature = "gui")]
pub fn logical_area_of(mon: *mut c_void) -> ((i32, i32, i32, i32), f32) {
    let dpi = (monitor_dpi(mon) as f32 / 96.0).clamp(0.25, 8.0);
    let scale = (dpi * overlay_zoom()).clamp(0.0125, 24.0);
    let Some(area) = monitor_work_area(mon) else {
        return ((0, 0, 0, 0), scale);
    };
    let logical = (
        (area.0 as f32 / scale).round() as i32,
        (area.1 as f32 / scale).round() as i32,
        (area.2 as f32 / scale).round() as i32,
        (area.3 as f32 / scale).round() as i32,
    );
    (logical, scale)
}

/// The active monitor's work area in logical points, and its scale factor
/// (monitor DPI times the overlay UI zoom).
#[cfg(feature = "gui")]
pub fn logical_area_active() -> ((i32, i32, i32, i32), f32) {
    logical_area_of(active_monitor())
}

/// The work area of the monitor holding a **physical** point, in logical
/// points, with the factor that converts logical points to physical pixels on
/// that monitor (monitor DPI times the overlay UI zoom).
///
/// Remembered window positions are kept in physical pixels, so they can be
/// looked up here directly — without guessing a scale for the whole desktop,
/// which is wrong as soon as two monitors have different DPI.
#[cfg(feature = "gui")]
pub fn logical_area_at_physical(x: i32, y: i32) -> ((i32, i32, i32, i32), f32) {
    logical_area_of(unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) })
}

/// Every monitor's work area, ordered left to right, then top to bottom.
pub fn monitor_work_areas() -> Vec<(i32, i32, i32, i32)> {
    #[link(name = "user32")]
    extern "system" {
        fn EnumDisplayMonitors(
            hdc: *mut c_void,
            clip: *const RECT,
            callback: unsafe extern "system" fn(
                *mut c_void,
                *mut c_void,
                *mut RECT,
                LPARAM,
            ) -> BOOL,
            data: LPARAM,
        ) -> BOOL;
    }
    unsafe extern "system" fn collect(
        mon: *mut c_void,
        _: *mut c_void,
        _: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let out = &mut *(data as *mut Vec<(i32, i32, i32, i32)>);
        if let Some(area) = monitor_work_area(mon) {
            out.push(area);
        }
        1
    }
    let mut areas: Vec<(i32, i32, i32, i32)> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            collect,
            &mut areas as *mut _ as LPARAM,
        );
    }
    areas.sort_by_key(|a| (a.0, a.1));
    areas
}

/// The monitor after the one containing `(x, y)`, wrapping around; `None`
/// with a single monitor.
pub fn next_monitor_area(
    areas: &[(i32, i32, i32, i32)],
    x: i32,
    y: i32,
) -> Option<(i32, i32, i32, i32)> {
    if areas.len() < 2 {
        return None;
    }
    let inside = |a: &(i32, i32, i32, i32)| x >= a.0 && x < a.0 + a.2 && y >= a.1 && y < a.1 + a.3;
    let current = areas.iter().position(inside).unwrap_or(0);
    Some(areas[(current + 1) % areas.len()])
}

/// Jump the pointer to the centre of the next monitor.
pub fn cursor_to_next_monitor() {
    let Some((x, y)) = crate::win32::get_cursor_pos() else {
        return;
    };
    if let Some((ax, ay, aw, ah)) = next_monitor_area(&monitor_work_areas(), x, y) {
        crate::win32::set_cursor_pos(ax + aw / 2, ay + ah / 2);
    }
}

/// Put the pointer in the middle of the active window (or the current
/// monitor when no window has focus).
pub fn center_cursor_on_foreground() {
    let fg = foreground_hwnd();
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    if fg != 0 && fg != overlay_hwnd() && unsafe { GetWindowRect(fg as HWND, &mut rc) } != 0 {
        crate::win32::set_cursor_pos((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2);
        return;
    }
    let (ax, ay, aw, ah) = work_area_active();
    crate::win32::set_cursor_pos(ax + aw / 2, ay + ah / 2);
}

/// Work area of the monitor nearest to the screen point `(x, y)`.
pub fn work_area_at(x: i32, y: i32) -> (i32, i32, i32, i32) {
    let mon = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
    monitor_work_area(mon).unwrap_or_else(work_area)
}

/// The current foreground window handle (as usize) — changes when focus moves.
pub fn foreground_hwnd() -> usize {
    unsafe { GetForegroundWindow() as usize }
}

/// Remember the app that owns keyboard focus, then restore it if the overlay ever
/// took activation.
pub fn push_foreground() -> usize {
    let h = unsafe { GetForegroundWindow() as usize };
    if h == 0 {
        return 0;
    }
    if overlay_hwnd() != h {
        FOREGROUND.store(h, std::sync::atomic::Ordering::SeqCst);
    }
    h
}

#[cfg(feature = "gui")]
#[link(name = "user32")]
extern "system" {
    fn GetParent(hwnd: HWND) -> HWND;
}

/// Cached handle of the on-screen keyboard window, so focus bookkeeping can skip
/// it without a `FindWindow` call on every keystroke.
#[cfg(feature = "gui")]
static OVERLAY_HWND: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(feature = "gui")]
const OVERLAY_ID_PROPERTY: &str = "ReverseController.NativeOverlayIdentity";
#[cfg(feature = "gui")]
#[link(name = "user32")]
extern "system" {
    fn SetPropW(hwnd: HWND, name: *const u16, data: HANDLE) -> BOOL;
    fn GetPropW(hwnd: HWND, name: *const u16) -> HANDLE;
}

#[cfg(feature = "gui")]
fn is_our_overlay_window(hwnd: HWND) -> bool {
    if hwnd.is_null() || unsafe { IsWindow(hwnd) } == 0 {
        return false;
    }
    let mut owner_pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut owner_pid) };
    if owner_pid != std::process::id() {
        return false;
    }
    // Win32 GetWindowTextW on another thread of *our own* process sends a
    // synchronous message. During a show/hide that thread may be waiting for
    // VISIBILITY_LOCK, deadlocking the request. Native window properties can
    // be read without sending a window-procedure message. They also disappear
    // automatically when Windows destroys and later reuses an HWND.
    unsafe { GetPropW(hwnd, to_wide(OVERLAY_ID_PROPERTY).as_ptr()) as usize == 1 }
}

/// Called only from the native eframe creator's window thread, *after* its
/// HWND exists. This is the sole place where a title lookup is permitted.
/// No external thread is allowed to select an arbitrary window by title.
#[cfg(feature = "gui")]
pub fn register_native_overlay() -> bool {
    unsafe {
        let title = to_wide("CCVKbd");
        let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if hwnd.is_null() || IsWindow(hwnd) == 0 {
            return false;
        }
        let mut owner_pid = 0;
        let owner_thread = GetWindowThreadProcessId(hwnd, &mut owner_pid);
        if owner_pid != std::process::id() || owner_thread != GetCurrentThreadId() {
            return false;
        }
        if SetPropW(
            hwnd,
            to_wide(OVERLAY_ID_PROPERTY).as_ptr(),
            1usize as HANDLE,
        ) == 0
        {
            return false;
        }
        OVERLAY_HWND.store(hwnd as usize, std::sync::atomic::Ordering::SeqCst);
        true
    }
}

/// Handle of the registered native overlay (never a foreign same-title HWND).
#[cfg(feature = "gui")]
pub fn overlay_hwnd() -> usize {
    let cached = OVERLAY_HWND.load(std::sync::atomic::Ordering::SeqCst);
    if is_our_overlay_window(cached as HWND) {
        return cached;
    }
    // Clear the invalid cache only if no other thread has installed a newer
    // HWND in the meantime.
    let _ = OVERLAY_HWND.compare_exchange(
        cached,
        0,
        std::sync::atomic::Ordering::SeqCst,
        std::sync::atomic::Ordering::SeqCst,
    );
    0
}

#[cfg(not(feature = "gui"))]
pub fn overlay_hwnd() -> usize {
    0
}

/// Update the tracked typing target window.
#[cfg(feature = "gui")]
pub fn set_foreground_target(hwnd: usize) {
    if hwnd != 0 && hwnd != overlay_hwnd() {
        FOREGROUND.store(hwnd, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Give focus back to the window captured by [`push_foreground`] or [`set_foreground_target`].
#[cfg(feature = "gui")]
pub fn restore_foreground() {
    let h = FOREGROUND.load(std::sync::atomic::Ordering::SeqCst);
    if h == 0 {
        return;
    }
    unsafe {
        let fg = GetForegroundWindow();
        let fg_usize = fg as usize;
        let ov = overlay_hwnd();
        if (fg_usize == 0 || (ov != 0 && fg_usize == ov) || fg_usize != h)
            && IsWindow(h as HWND) != 0
        {
            let cur_thread = GetCurrentThreadId();
            let fg_thread = if !fg.is_null() {
                GetWindowThreadProcessId(fg, std::ptr::null_mut())
            } else {
                0
            };
            if cur_thread != 0 && fg_thread != 0 && cur_thread != fg_thread {
                AttachThreadInput(cur_thread, fg_thread, 1);
            }
            SetForegroundWindow(h as HWND);
            if cur_thread != 0 && fg_thread != 0 && cur_thread != fg_thread {
                AttachThreadInput(cur_thread, fg_thread, 0);
            }
        }
    }
}

static FOREGROUND: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Query the currently active Windows keyboard layout / input language for the foreground window.
/// Returns `Some(Lang::Ar)` if an Arabic layout is active, or `Some(Lang::En)` if English / Latin.
#[cfg(feature = "gui")]
pub fn active_input_language() -> Option<crate::vkeyboard::Lang> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        let mut pid: DWORD = 0;
        let tid = GetWindowThreadProcessId(hwnd, &mut pid);
        if tid == 0 {
            return None;
        }
        let hkl = GetKeyboardLayout(tid);
        if hkl == 0 {
            return None;
        }
        // The layout id does not identify Arabic on its own — Windows
        // numbers the Arabic layouts by sublanguage — so the layout itself
        // is asked.
        if crate::vkeyboard::layout::layout_is_arabic(hkl) {
            Some(crate::vkeyboard::Lang::Ar)
        } else {
            Some(crate::vkeyboard::Lang::En)
        }
    }
}

/// Query the currently active Windows keyboard layout handle (HKL) for the foreground window or current thread.
#[cfg(feature = "gui")]
pub fn active_input_hkl() -> usize {
    unsafe {
        let hwnd = GetForegroundWindow();
        if !hwnd.is_null() {
            let mut pid: DWORD = 0;
            let tid = GetWindowThreadProcessId(hwnd, &mut pid);
            if tid != 0 {
                let hkl = GetKeyboardLayout(tid);
                if hkl != 0 {
                    return hkl;
                }
            }
        }
        GetKeyboardLayout(0)
    }
}

/// The primary language id of an installed keyboard layout handle.
///
/// An HKL's low word is the LANGID and the low 10 bits of that are the
/// primary language: `0x01` Arabic, `0x09` English.
fn hkl_primary_language(hkl: usize) -> u16 {
    (hkl as u16) & 0x03FF
}

/// Pick the best installed layout for `arabic`, or `None` when there is no
/// matching layout.
///
/// Preferring English over "any non-Arabic layout" keeps a user who has both
/// English and, say, French installed from being switched to French when they
/// ask for English.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
fn pick_input_language(list: &[usize], arabic: bool) -> Option<usize> {
    if arabic {
        list.iter()
            .copied()
            .find(|&h| hkl_primary_language(h) == 0x01)
    } else {
        list.iter()
            .copied()
            .find(|&h| hkl_primary_language(h) == 0x09)
            .or_else(|| {
                list.iter()
                    .copied()
                    .find(|&h| hkl_primary_language(h) != 0x01)
            })
    }
}

/// Ask `target` to switch to an installed layout for Arabic or for a
/// non-Arabic language.
///
/// This is the message the taskbar's own language indicator posts; unlike
/// tapping Win+Space it names the exact layout, so a machine with three or
/// more languages installed never cycles through the wrong one. `target` is
/// the control that has focus, or `0` for the foreground window.
///
/// Returns false when nothing installed matches. The caller must then leave
/// the OS layout alone: the overlay types with Unicode injection, so its own
/// Arabic layout still produces Arabic characters.
#[cfg(feature = "gui")]
pub fn request_input_language(arabic: bool, target: usize) -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn GetKeyboardLayoutList(count: i32, list: *mut usize) -> i32;
        fn PostMessageW(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> BOOL;
    }
    const WM_INPUTLANGCHANGEREQUEST: u32 = 0x0050;

    let count = unsafe { GetKeyboardLayoutList(0, std::ptr::null_mut()) };
    if count <= 0 {
        return false;
    }
    let mut list = vec![0usize; count as usize];
    let got = unsafe { GetKeyboardLayoutList(count, list.as_mut_ptr()) };
    if got <= 0 {
        return false;
    }
    list.truncate(got as usize);
    let Some(hkl) = pick_input_language(&list, arabic) else {
        return false;
    };
    let hwnd = if target != 0 {
        target as HWND
    } else {
        unsafe { GetForegroundWindow() }
    };
    if hwnd.is_null() {
        return false;
    }
    unsafe { PostMessageW(hwnd, WM_INPUTLANGCHANGEREQUEST, 0, hkl as LPARAM) != 0 }
}

#[link(name = "user32")]
extern "system" {
    fn IsWindow(hwnd: HWND) -> BOOL;
    #[cfg(feature = "gui")]
    fn SetForegroundWindow(hwnd: HWND) -> BOOL;
    #[cfg(feature = "gui")]
    fn AttachThreadInput(id_attach: DWORD, id_attach_to: DWORD, f_attach: BOOL) -> BOOL;
}

/// Heuristic: is a text caret (insertion point) currently active on the
/// foreground thread? A visible caret strongly implies a focused text box.
pub fn caret_active() -> bool {
    unsafe {
        let mut gi: GUITHREADINFO = std::mem::zeroed();
        gi.cbSize = std::mem::size_of::<GUITHREADINFO>() as DWORD;
        if GetGUIThreadInfo(0, &mut gi) == 0 {
            return false;
        }
        !gi.hwndCaret.is_null()
            && (gi.rcCaret.right - gi.rcCaret.left).abs() > 0
            && (gi.rcCaret.bottom - gi.rcCaret.top).abs() > 0
    }
}

#[cfg(feature = "gui")]
#[link(name = "user32")]
extern "system" {
    fn ClientToScreen(hwnd: HWND, point: *mut POINT) -> BOOL;
}

/// Retrieve the screen-space (x, y) coordinates of the active text caret if available.
#[cfg(feature = "gui")]
pub fn caret_screen_pos() -> Option<(i32, i32)> {
    unsafe {
        let mut gi: GUITHREADINFO = std::mem::zeroed();
        gi.cbSize = std::mem::size_of::<GUITHREADINFO>() as DWORD;

        // Try querying foreground thread directly
        let mut has_caret = GetGUIThreadInfo(0, &mut gi) != 0 && !gi.hwndCaret.is_null();
        if !has_caret {
            let fg = GetForegroundWindow();
            if !fg.is_null() {
                let tid = GetWindowThreadProcessId(fg, std::ptr::null_mut());
                if tid != 0 && GetGUIThreadInfo(tid, &mut gi) != 0 && !gi.hwndCaret.is_null() {
                    has_caret = true;
                }
            }
        }

        if !has_caret || gi.hwndCaret.is_null() {
            return None;
        }

        let mut pt = POINT {
            x: gi.rcCaret.left,
            y: gi.rcCaret.top,
        };
        if ClientToScreen(gi.hwndCaret, &mut pt) != 0 {
            Some((pt.x, pt.y))
        } else {
            None
        }
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: DWORD, inherit: BOOL, pid: DWORD) -> HANDLE;
    fn CloseHandle(h: HANDLE) -> BOOL;
    fn QueryFullProcessImageNameW(h: HANDLE, flags: DWORD, exe: *mut u16, size: *mut DWORD)
        -> BOOL;
}

#[link(name = "advapi32")]
extern "system" {
    fn RegCreateKeyExW(
        root: HKEY,
        subkey: *const u16,
        reserved: DWORD,
        class: *mut u16,
        options: DWORD,
        samDesired: DWORD,
        security: *mut c_void,
        result: *mut HKEY,
        disposition: *mut DWORD,
    ) -> LSTATUS;
    fn RegSetValueExW(
        key: HKEY,
        value: *const u16,
        reserved: DWORD,
        kind: DWORD,
        data: *const u8,
        cbData: DWORD,
    ) -> LSTATUS;
    fn RegDeleteValueW(key: HKEY, value: *const u16) -> LSTATUS;
    fn RegCloseKey(key: HKEY) -> LSTATUS;
    fn RegOpenKeyExW(
        root: HKEY,
        subkey: *const u16,
        options: DWORD,
        access: DWORD,
        result: *mut HKEY,
    ) -> LSTATUS;
    fn RegQueryValueExW(
        key: HKEY,
        value: *const u16,
        reserved: *mut DWORD,
        kind: *mut DWORD,
        data: *mut u8,
        size: *mut DWORD,
    ) -> LSTATUS;
}

const PROCESS_QUERY_LIMITED_INFORMATION: DWORD = 0x1000;
const MONITOR_DEFAULTTONEAREST: DWORD = 2;
const HKEY_CURRENT_USER: HKEY = 0x8000_0001 as HKEY;
const KEY_WRITE: DWORD = 0x20006;
const REG_SZ: DWORD = 1;
const REG_DWORD: DWORD = 4;
const ERROR_SUCCESS: LSTATUS = 0;

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Best-effort foreground-process executable file name (lowercased), or None.
pub fn foreground_process_name() -> Option<String> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        let mut pid: DWORD = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return None;
        }
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if proc.is_null() {
            return None;
        }
        let mut buf = [0u16; 512];
        let mut size = buf.len() as DWORD;
        let ok = QueryFullProcessImageNameW(proc, 0, buf.as_mut_ptr(), &mut size);
        CloseHandle(proc);
        if ok == 0 {
            return None;
        }
        let s = String::from_utf16_lossy(&buf[..size as usize]);
        let name = std::path::Path::new(&s)
            .file_name()
            .map(|f| f.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if name.is_empty() {
            None
        } else {
            Some(name)
        }
    }
}

/// [`foreground_process_name`], cached for ~250ms so the 125Hz loop can ask
/// every frame without opening a process handle each time.
pub fn foreground_process_name_cached() -> Option<String> {
    use std::sync::Mutex;
    type Entry = (Instant, usize, Option<String>);
    static CACHE: Mutex<Option<Entry>> = Mutex::new(None);
    let hwnd = foreground_hwnd();
    let Ok(mut g) = CACHE.lock() else {
        return foreground_process_name();
    };
    if let Some((at, h, name)) = g.as_ref() {
        if *h == hwnd && at.elapsed() < Duration::from_millis(250) {
            return name.clone();
        }
    }
    let name = foreground_process_name();
    *g = Some((Instant::now(), hwnd, name.clone()));
    name
}

/// True when the foreground app is fullscreen. Refresh as soon as focus
/// changes, and at most every 100ms while the same window stays foreground:
/// neither entering a game nor Alt+Tabbing out should reuse the previous
/// window's cached answer.
pub fn is_fullscreen_cached() -> bool {
    use std::sync::Mutex;
    use std::sync::OnceLock;
    struct Cache {
        at: Instant,
        hwnd: usize,
        value: bool,
    }
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let cell = CACHE.get_or_init(|| {
        Mutex::new(Cache {
            at: Instant::now() - Duration::from_secs(10),
            hwnd: 0,
            value: false,
        })
    });
    let Ok(mut g) = cell.lock() else {
        return compute_fullscreen();
    };
    let hwnd = foreground_hwnd();
    if g.hwnd != hwnd || g.at.elapsed() > Duration::from_millis(100) {
        g.value = compute_fullscreen();
        g.at = Instant::now();
        g.hwnd = hwnd;
    }
    g.value
}

#[link(name = "shell32")]
extern "system" {
    fn SHQueryUserNotificationState(pquns: *mut i32) -> i32;
    fn ShellExecuteW(
        hwnd: HWND,
        operation: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show_cmd: i32,
    ) -> HINSTANCE;
}

const QUNS_RUNNING_D3D_FULL_SCREEN: i32 = 3;

/// True when the foreground window covers the entire monitor it sits on
/// (fullscreen game or video).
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

fn compute_fullscreen() -> bool {
    // Method 1: Exclusive D3D fullscreen (SHQueryUserNotificationState).
    let d3d_fs = unsafe {
        let mut state: i32 = 0;
        SHQueryUserNotificationState(&mut state) == 0 && state == QUNS_RUNNING_D3D_FULL_SCREEN
    };
    if d3d_fs {
        return true;
    }
    // Method 2: Borderless fullscreen — the foreground window covers its entire
    // monitor. This catches the majority of modern games that use borderless
    // windowed mode rather than exclusive fullscreen.
    is_fullscreen()
}

/// True when Windows Alt+Tab or Task View switcher is the active foreground window.
/// Cached for ~60ms to keep the 125Hz loop cheap while remaining ultra-responsive.
pub fn is_task_switcher_cached() -> bool {
    use std::sync::Mutex;
    use std::sync::OnceLock;
    struct Cache {
        at: Instant,
        value: bool,
    }
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let cell = CACHE.get_or_init(|| {
        Mutex::new(Cache {
            at: Instant::now() - Duration::from_secs(10),
            value: false,
        })
    });
    let Ok(mut g) = cell.lock() else {
        return compute_task_switcher();
    };
    if g.at.elapsed() > Duration::from_millis(60) {
        g.value = compute_task_switcher();
        g.at = Instant::now();
    }
    g.value
}

fn is_task_switcher_window(exe: Option<&str>, class_name: &str, title: &str) -> bool {
    if matches!(
        class_name,
        "MultitaskingViewFrame" | "TaskSwitcherWnd" | "TaskSwitcherOverlayWnd"
    ) {
        return true;
    }
    if matches!(
        exe.map(|s| s.to_ascii_lowercase()).as_deref(),
        Some("startmenuexperiencehost.exe" | "searchhost.exe" | "shellexperiencehost.exe")
    ) {
        return false;
    }
    if matches!(
        class_name,
        "XamlExplorerHostIslandWindow" | "Windows.UI.Core.CoreWindow" | "ApplicationFrameWindow"
    ) {
        return title.contains("Task View")
            || title.contains("Task Switching")
            || title.contains("Switch to")
            || title.contains("AltTab")
            || title.contains("تبديل المهام");
    }
    false
}

fn compute_task_switcher() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return false;
        }
        let exe = foreground_process_name();
        let mut class_buf = [0u16; 128];
        let len = GetClassNameW(hwnd, class_buf.as_mut_ptr(), class_buf.len() as i32);
        if len <= 0 {
            return false;
        }
        let class_name = String::from_utf16_lossy(&class_buf[..len as usize]);
        let title = if matches!(
            class_name.as_str(),
            "XamlExplorerHostIslandWindow"
                | "Windows.UI.Core.CoreWindow"
                | "ApplicationFrameWindow"
        ) {
            let mut title_buf = [0u16; 128];
            let tlen = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
            if tlen > 0 {
                String::from_utf16_lossy(&title_buf[..tlen as usize])
            } else {
                String::new()
            }
        } else {
            String::new()
        };
        is_task_switcher_window(exe.as_deref(), &class_name, &title)
    }
}

const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const VALUE_NAME: &str = "ReverseController";
// Kept only to remove an owned startup entry from pre-rename installations.
const LEGACY_RUN_VALUE: &str = "ControllerCompanionRust";

/// Add or remove an HKCU\\...\\Run entry so the app starts with Windows.
/// `exe_path` should be quoted if it contains spaces.
pub fn set_autostart(enable: bool, exe_path: &str) -> Result<(), String> {
    let subkey = to_wide(RUN_SUBKEY);
    let value_name = to_wide(VALUE_NAME);
    let wide_path = to_wide(exe_path);
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        let mut disp: DWORD = 0;
        let st = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            std::ptr::null_mut(),
            0,
            KEY_WRITE,
            std::ptr::null_mut(),
            &mut hkey,
            &mut disp,
        );
        if st != ERROR_SUCCESS {
            return Err(format!("RegCreateKeyExW failed: {st}"));
        }
        if enable {
            let bytes = wide_path.len() as u32 * 2;
            let st2 = RegSetValueExW(
                hkey,
                value_name.as_ptr(),
                0,
                REG_SZ,
                wide_path.as_ptr() as *const u8,
                bytes,
            );
            if st2 != ERROR_SUCCESS {
                RegCloseKey(hkey);
                return Err(format!("RegSetValueExW failed: {st2}"));
            }
            // Migration is create-first: a failed write leaves the old entry
            // untouched. Only after the new entry exists may we remove the
            // exact legacy value to avoid duplicate sign-in launches.
            let legacy = RegDeleteValueW(hkey, to_wide(LEGACY_RUN_VALUE).as_ptr());
            RegCloseKey(hkey);
            if legacy != ERROR_SUCCESS && legacy != 2 {
                return Err(format!(
                    "could not retire previous startup Run entry: Windows error {legacy}"
                ));
            }
        } else {
            let current = RegDeleteValueW(hkey, value_name.as_ptr());
            let legacy = RegDeleteValueW(hkey, to_wide(LEGACY_RUN_VALUE).as_ptr());
            RegCloseKey(hkey);
            // Deleting a missing value is fine.
            for (name, status) in [(VALUE_NAME, current), (LEGACY_RUN_VALUE, legacy)] {
                if status != ERROR_SUCCESS && status != 2 {
                    return Err(format!(
                        "could not remove startup Run entry {name}: Windows error {status}"
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Connect the current process and calling thread to the interactive desktop (WinSta0\default).
///
/// On Windows, processes launched by background runners, tasks, or subshells can inherit a
/// non-interactive window station or null desktop, causing `GetForegroundWindow()` to return NULL,
/// `Shell_NotifyIcon` to return 0x80004005, and `SendInput` to fail with ERROR_ACCESS_DENIED (5).
/// Calling this ensures input injection and tray notification work smoothly.
/// Make this process per-monitor DPI aware.
///
/// The window-management code mixes two coordinate spaces: the cursor
/// position reported by the low-level mouse hook, which is in physical
/// pixels, and the window rectangles from `GetWindowRect`, which a
/// DPI-unaware process gets in virtualised (96 DPI) units. On a display
/// that is not at 100% the two do not match, and a window slides away
/// from the cursor instead of following it.
///
/// The call has to happen before the first window exists and it applies to
/// the whole process. The virtual keyboard's winit event loop sets the same
/// context, but that runs on its own thread and after the overlay window
/// has already been created, so the order cannot be relied on.
///
/// Failing to set it is not fatal: the app still works, the pointer just
/// drifts on scaled displays.
pub fn set_dpi_awareness() {
    #[link(name = "user32")]
    extern "system" {
        fn SetProcessDpiAwarenessContext(value: isize) -> i32;
    }
    #[link(name = "shcore")]
    extern "system" {
        fn SetProcessDpiAwareness(value: i32) -> i32;
    }
    // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2
    const PER_MONITOR_AWARE_V2: isize = -4;
    // PROCESS_PER_MONITOR_DPI_AWARE
    const PROCESS_PER_MONITOR_DPI_AWARE: i32 = 2;

    unsafe {
        // S_OK (0) means it was set, S_FALSE (1) means the process was
        // already aware; anything else means the call was refused.
        let result = SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2);
        if result == 0 {
            // Windows 8.1 and older, or a process that already created a
            // window: fall back to the older, less precise mode.
            let fallback = SetProcessDpiAwareness(PROCESS_PER_MONITOR_DPI_AWARE);
            if fallback < 0 {
                log_debug(&format!(
                    "[dpi] could not become per-monitor aware (0x{result:X}/0x{fallback:X}); \
                     window dragging may drift on scaled displays"
                ));
            }
        }
    }
}

pub fn attach_to_interactive_desktop() {
    #[link(name = "user32")]
    extern "system" {
        fn OpenWindowStationW(
            lpszWinSta: *const u16,
            fInherit: i32,
            dwDesiredAccess: u32,
        ) -> *mut std::ffi::c_void;
        fn SetProcessWindowStation(hWinSta: *mut std::ffi::c_void) -> i32;
        fn CloseWindowStation(hWinSta: *mut std::ffi::c_void) -> i32;
        fn OpenDesktopW(
            lpszDesktop: *const u16,
            dwFlags: u32,
            fInherit: i32,
            dwDesiredAccess: u32,
        ) -> *mut std::ffi::c_void;
        fn SetThreadDesktop(hDesktop: *mut std::ffi::c_void) -> i32;
        fn CloseDesktop(hDesktop: *mut std::ffi::c_void) -> i32;
    }

    let winsta_name: Vec<u16> = "WinSta0\0".encode_utf16().collect();
    let hwinsta = unsafe { OpenWindowStationW(winsta_name.as_ptr(), 0, 0x000F037F) };
    if !hwinsta.is_null() {
        unsafe {
            SetProcessWindowStation(hwinsta);
            CloseWindowStation(hwinsta);
        }
    }

    let desk_name: Vec<u16> = "default\0".encode_utf16().collect();
    let hdesk = unsafe { OpenDesktopW(desk_name.as_ptr(), 0, 0, 0x000F01FF) };
    if !hdesk.is_null() {
        unsafe {
            SetThreadDesktop(hdesk);
            CloseDesktop(hdesk);
        }
    }
}

/// Connect the calling thread to the interactive "default" desktop.
pub fn attach_thread_to_desktop() {
    #[link(name = "user32")]
    extern "system" {
        fn OpenDesktopW(
            lpszDesktop: *const u16,
            dwFlags: u32,
            fInherit: i32,
            dwDesiredAccess: u32,
        ) -> *mut std::ffi::c_void;
        fn SetThreadDesktop(hDesktop: *mut std::ffi::c_void) -> i32;
        fn CloseDesktop(hDesktop: *mut std::ffi::c_void) -> i32;
    }

    let desk_name: Vec<u16> = "default\0".encode_utf16().collect();
    let hdesk = unsafe { OpenDesktopW(desk_name.as_ptr(), 0, 0, 0x000F01FF) };
    if !hdesk.is_null() {
        unsafe {
            SetThreadDesktop(hdesk);
            CloseDesktop(hdesk);
        }
    }
}

/// Verify that `hwnd` belongs to an instance of our own executable so a foreign
/// window with a spoofed title cannot hijack focus or receive privileged messages.
#[cfg(feature = "gui")]
pub(crate) fn hwnd_belongs_to_our_exe(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid == 0 {
        return false;
    }
    if pid == std::process::id() {
        return true;
    }
    let Ok(our_exe) = std::env::current_exe() else {
        return false;
    };
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn QueryFullProcessImageNameW(
            proc_handle: *mut c_void,
            flags: u32,
            buf: *mut u16,
            size: *mut u32,
        ) -> i32;
        fn CloseHandle(h: *mut c_void) -> i32;
    }
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut buf = [0u16; 32768];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(h);
        if !ok {
            return false;
        }
        let other_exe = std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]));
        other_exe == our_exe
    }
}

/// Bring an existing top-level window with exactly this title to the front.
/// Returns false when no such window exists or belongs to another program.
#[cfg(feature = "gui")]
pub fn focus_window_titled(title: &str) -> bool {
    let wide = to_wide(title);
    let hwnd = unsafe { FindWindowW(std::ptr::null(), wide.as_ptr()) };
    if hwnd.is_null() || !hwnd_belongs_to_our_exe(hwnd) {
        return false;
    }
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindowAsync(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
    }
    true
}

/// Initialise COM on the calling thread (needed for accessibility queries).
#[cfg(feature = "gui")]
pub fn com_init_thread() {
    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, coinit: u32) -> i32;
    }
    unsafe {
        CoInitializeEx(std::ptr::null_mut(), 0x2); // COINIT_APARTMENTTHREADED
    }
}

/// Uninitialise COM on the calling thread.
#[cfg(feature = "gui")]
pub fn com_uninit_thread() {
    #[link(name = "ole32")]
    extern "system" {
        fn CoUninitialize();
    }
    unsafe {
        CoUninitialize();
    }
}

/// Release keys injected by this process.
///
/// Physical input has no reliable owner information in GetAsyncKeyState:
/// synthesizing a key-up for a physically held Ctrl, Shift or mouse button
/// would interfere with the user. Only release our own tracked injections.
pub fn release_stuck_input() {
    // Release any key this process injected and never let go. This covers
    // ordinary keys (W, Space, Enter, ...), not just modifiers, and needs no
    // engine lock, so it works from a panic hook or the stalled-loop watchdog.
    crate::keys::release_held_keys();
    crate::mouse::release_injected_buttons();
    crate::win32::global_stop_all_vibration();
}

/// Write a line to %APPDATA%\ControllerCompanionRust\debug.log for live diagnostics.
pub fn log_debug(msg: &str) {
    use std::io::Write;
    // Tests must not write into the user's real log.
    if cfg!(test) {
        return;
    }
    let path = crate::config::default_config_path()
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("debug.log");
    // Refuse to follow symlinks or directory junctions when writing from an
    // elevated process into user-writable %APPDATA%.
    if is_reparse_point_or_missing_dir(&path) {
        return;
    }
    // Keep one previous log and start a fresh one past 1 MB, so the log can
    // never grow without bound on a machine that runs for months.
    if std::fs::symlink_metadata(&path)
        .is_ok_and(|m| !m.file_type().is_symlink() && m.len() > 1024 * 1024)
    {
        let _ = std::fs::rename(&path, path.with_extension("old.log"));
    }
    use std::os::windows::fs::OpenOptionsExt as _;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&path)
    {
        if !handle_is_reparse_point(&f) {
            let _ = writeln!(f, "[{:.3}] {msg}", crate::steady_seconds());
        }
    }
}

pub(crate) fn is_reparse_point_or_missing_dir(path: &std::path::Path) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    if let Some(parent) = path.parent() {
        if let Ok(meta) = std::fs::symlink_metadata(parent) {
            if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
                return true;
            }
        }
    }
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

pub(crate) fn handle_is_reparse_point(file: &std::fs::File) -> bool {
    use std::os::windows::io::AsRawHandle as _;
    #[repr(C)]
    #[allow(non_snake_case)]
    struct ByHandleFileInformation {
        dwFileAttributes: u32,
        ftCreationTime: [u32; 2],
        ftLastAccessTime: [u32; 2],
        ftLastWriteTime: [u32; 2],
        dwVolumeSerialNumber: u32,
        nFileSizeHigh: u32,
        nFileSizeLow: u32,
        nNumberOfLinks: u32,
        nFileIndexHigh: u32,
        nFileIndexLow: u32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetFileInformationByHandle(
            hFile: *mut c_void,
            lpFileInformation: *mut ByHandleFileInformation,
        ) -> BOOL;
    }
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    let mut info = unsafe { std::mem::zeroed::<ByHandleFileInformation>() };
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
    ok == 0 || (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

static ALLOW_RISKY_ELEVATED_CLI: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Record an explicit `--allow-risky-elevated-combos` CLI opt-in passed when
/// launching this process.
pub fn set_allow_risky_elevated_combos_cli(allow: bool) {
    ALLOW_RISKY_ELEVATED_CLI.store(allow, std::sync::atomic::Ordering::Relaxed);
}

/// Check the admin-protected machine policy
/// `HKLM\SOFTWARE\ReverseController\AllowRiskyElevatedCombos` (REG_DWORD = 1).
/// Unlike `%APPDATA%\...\config.json`, a standard non-elevated user cannot
/// modify `HKLM\SOFTWARE`.
pub fn elevated_risky_combos_policy_allowed() -> bool {
    const HKEY_LOCAL_MACHINE: *mut c_void = 0x8000_0002u32 as usize as *mut c_void;
    const RRF_RT_REG_DWORD: DWORD = 0x0000_0010;
    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            hkey: *mut c_void,
            sub_key: *const u16,
            value: *const u16,
            flags: DWORD,
            value_type: *mut DWORD,
            data: *mut c_void,
            data_len: *mut DWORD,
        ) -> i32;
    }
    let sub: Vec<u16> = "SOFTWARE\\ReverseController\0".encode_utf16().collect();
    let name: Vec<u16> = "AllowRiskyElevatedCombos\0".encode_utf16().collect();
    let mut data: u32 = 0;
    let mut len: DWORD = std::mem::size_of::<u32>() as DWORD;
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            sub.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut data as *mut _ as *mut c_void,
            &mut len,
        )
    };
    rc == 0 && data == 1
}

/// Effective opt-in for privileged system-shell shortcuts while elevated.
/// Deliberately ignores user-writable `config.json`.
pub fn elevated_risky_combos_allowed() -> bool {
    ALLOW_RISKY_ELEVATED_CLI.load(std::sync::atomic::Ordering::Relaxed)
        || elevated_risky_combos_policy_allowed()
}

/// Check if current process has Administrator privileges (High Integrity token).
pub fn is_elevated() -> bool {
    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(
            process_handle: HANDLE,
            desired_access: DWORD,
            token_handle: *mut HANDLE,
        ) -> BOOL;
        fn GetTokenInformation(
            token_handle: HANDLE,
            token_information_class: u32,
            token_information: *mut c_void,
            token_information_length: DWORD,
            return_length: *mut DWORD,
        ) -> BOOL;
        fn CloseHandle(handle: HANDLE) -> BOOL;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> HANDLE;
    }

    const TOKEN_QUERY: DWORD = 0x0008;
    const TOKEN_ELEVATION: u32 = 20;

    #[repr(C)]
    struct TokenElevation {
        token_is_elevated: DWORD,
    }

    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TokenElevation {
            token_is_elevated: 0,
        };
        let mut return_length: DWORD = 0;
        let success = GetTokenInformation(
            token,
            TOKEN_ELEVATION,
            &mut elevation as *mut _ as *mut c_void,
            std::mem::size_of::<TokenElevation>() as DWORD,
            &mut return_length,
        );
        CloseHandle(token);
        success != 0 && elevation.token_is_elevated != 0
    }
}

/// True when the current non-elevated process holds a filtered UAC token
/// (`TokenElevationTypeLimited`), meaning the signed-in user itself is a
/// member of Administrators and can approve UAC without a second admin account.
pub fn can_elevate_same_user() -> bool {
    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(
            process_handle: HANDLE,
            desired_access: DWORD,
            token_handle: *mut HANDLE,
        ) -> BOOL;
        fn GetTokenInformation(
            token_handle: HANDLE,
            token_information_class: u32,
            token_information: *mut c_void,
            token_information_length: DWORD,
            return_length: *mut DWORD,
        ) -> BOOL;
        fn CloseHandle(handle: HANDLE) -> BOOL;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> HANDLE;
    }

    const TOKEN_QUERY: DWORD = 0x0008;
    const TOKEN_ELEVATION_TYPE: u32 = 18;
    const TOKEN_ELEVATION_TYPE_LIMITED: DWORD = 3;

    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation_type: DWORD = 0;
        let mut return_length: DWORD = 0;
        let success = GetTokenInformation(
            token,
            TOKEN_ELEVATION_TYPE,
            &mut elevation_type as *mut _ as *mut c_void,
            std::mem::size_of::<DWORD>() as DWORD,
            &mut return_length,
        );
        CloseHandle(token);
        success != 0 && elevation_type == TOKEN_ELEVATION_TYPE_LIMITED
    }
}

/// Trim process working set to free unused physical memory back to Windows.
pub fn trim_working_set() {
    unsafe {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> HANDLE;
            fn SetProcessWorkingSetSize(
                hProcess: HANDLE,
                dwMinimumWorkingSetSize: usize,
                dwMaximumWorkingSetSize: usize,
            ) -> BOOL;
        }
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// Relaunch this process elevated using ShellExecute "runas" (mirrors AdminElevator.cs).
pub fn relaunch_elevated(args: &[String]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("{e}"))?;
    let exe_wide: Vec<u16> = exe
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let op_wide: Vec<u16> = "runas\0".encode_utf16().collect();
    let params = join_command_line(args);
    let params_wide: Vec<u16> = params.encode_utf16().chain(std::iter::once(0)).collect();

    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op_wide.as_ptr(),
            exe_wide.as_ptr(),
            params_wide.as_ptr(),
            std::ptr::null_mut(),
            1, // SW_SHOWNORMAL
        )
    };
    if res as usize > 32 {
        Ok(())
    } else {
        Err(format!("ShellExecute runas returned error code {:?}", res))
    }
}

/// Relaunch this process elevated via UAC and wait for it to exit, returning
/// its exit code. Used by the installer so a standard user who approves UAC
/// with another administrator's password can launch the installed program
/// from their own signed-in account after the elevated install finishes.
pub fn relaunch_elevated_and_wait(args: &[String]) -> Result<u32, String> {
    const SEE_MASK_NOCLOSEPROCESS: DWORD = 0x0000_0040;
    const INFINITE: DWORD = 0xFFFF_FFFF;

    #[repr(C)]
    #[allow(non_snake_case)]
    struct SHELLEXECUTEINFOW {
        cbSize: DWORD,
        fMask: DWORD,
        hwnd: HWND,
        lpVerb: *const u16,
        lpFile: *const u16,
        lpParameters: *const u16,
        lpDirectory: *const u16,
        nShow: i32,
        hInstApp: *mut c_void,
        lpIDList: *mut c_void,
        lpClass: *const u16,
        hkeyClass: *mut c_void,
        dwHotKey: DWORD,
        hIcon: *mut c_void,
        hProcess: HANDLE,
    }

    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteExW(info: *mut SHELLEXECUTEINFOW) -> BOOL;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn WaitForSingleObject(handle: HANDLE, ms: DWORD) -> DWORD;
        fn GetExitCodeProcess(handle: HANDLE, exit_code: *mut DWORD) -> BOOL;
        fn CloseHandle(handle: HANDLE) -> BOOL;
    }

    let exe = std::env::current_exe().map_err(|e| format!("{e}"))?;
    let exe_wide: Vec<u16> = exe
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let op_wide: Vec<u16> = "runas\0".encode_utf16().collect();
    let params = join_command_line(args);
    let params_wide: Vec<u16> = params.encode_utf16().chain(std::iter::once(0)).collect();

    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as DWORD,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        hwnd: std::ptr::null_mut(),
        lpVerb: op_wide.as_ptr(),
        lpFile: exe_wide.as_ptr(),
        lpParameters: params_wide.as_ptr(),
        lpDirectory: std::ptr::null(),
        nShow: 1, // SW_SHOWNORMAL
        hInstApp: std::ptr::null_mut(),
        lpIDList: std::ptr::null_mut(),
        lpClass: std::ptr::null(),
        hkeyClass: std::ptr::null_mut(),
        dwHotKey: 0,
        hIcon: std::ptr::null_mut(),
        hProcess: std::ptr::null_mut(),
    };

    unsafe {
        if ShellExecuteExW(&mut info) == 0 {
            return Err(format!(
                "ShellExecuteExW runas failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        if info.hProcess.is_null() {
            return Err("elevated installer process handle was null".to_string());
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut exit_code: DWORD = 1;
        let ok = GetExitCodeProcess(info.hProcess, &mut exit_code);
        CloseHandle(info.hProcess);
        if ok == 0 {
            return Err(format!(
                "could not read installer exit code: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(exit_code)
    }
}

/// Join arguments into one Windows command line, quoting any that contain
/// spaces, tabs or quotes so a path like `C:\My Settings\config.json`
/// survives the relaunch intact.
pub fn join_command_line(args: &[String]) -> String {
    args.iter()
        .map(|a| {
            if !a.is_empty() && !a.contains([' ', '\t', '"']) {
                return a.clone();
            }
            let mut out = String::from('"');
            let mut backslashes = 0;
            for c in a.chars() {
                match c {
                    '\\' => backslashes += 1,
                    '"' => {
                        out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                        out.push('"');
                        backslashes = 0;
                    }
                    _ => {
                        out.extend(std::iter::repeat_n('\\', backslashes));
                        out.push(c);
                        backslashes = 0;
                    }
                }
            }
            out.extend(std::iter::repeat_n('\\', backslashes * 2));
            out.push('"');
            out
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Start a program.
///
/// The standard library does the work here: it starts the program directly,
/// with no shell in between, and it quotes the arguments the way the C
/// runtime expects, so a path with a space or a quote in it cannot be read
/// as something else.
pub fn spawn_program(program: &std::path::Path, args: &[String]) -> Result<(), String> {
    let mut command = quiet_command(program);
    command.args(args);
    command
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("could not start {}: {e}", program.display()))
}

/// Start another copy of this program.
#[cfg(feature = "gui")]
pub fn spawn_self(args: &[String]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("could not find this program: {e}"))?;
    spawn_program(&exe, args)
}

fn safe_shell_open_target(target: &str) -> bool {
    let trimmed = target.trim();
    !trimmed.is_empty()
        && !trimmed.starts_with('/')
        && !trimmed.starts_with('-')
        && !trimmed.starts_with(',')
        && !trimmed.contains('\0')
}

fn explorer_exe_path() -> Option<std::path::PathBuf> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetWindowsDirectoryW(buffer: *mut u16, size: u32) -> u32;
    }
    use std::os::windows::ffi::OsStringExt;
    let mut buf = [0u16; 32768];
    let len = unsafe { GetWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    Some(std::path::PathBuf::from(std::ffi::OsString::from_wide(&buf[..len])).join("explorer.exe"))
}

/// Open a folder, a file or a link with the shell.
///
/// This is the Windows way of saying "show this to the user": the shell
/// decides which program handles it. When this process is elevated, the target
/// is handed to the Windows Explorer executable so the browser, editor or
/// folder opens under the signed-in user's normal rights rather than as admin.
pub fn shell_open(target: &str) -> bool {
    if !safe_shell_open_target(target) {
        log_debug(&format!("[shell_open] rejected unsafe target: {target:?}"));
        return false;
    }
    if is_elevated() {
        let Some(explorer) = explorer_exe_path() else {
            log_debug("[shell_open] could not locate explorer.exe for de-elevated open");
            return false;
        };
        return match std::process::Command::new(&explorer).arg(target).spawn() {
            Ok(_) => true,
            Err(error) => {
                log_debug(&format!(
                    "[shell_open] explorer.exe failed for {target:?}: {error}"
                ));
                false
            }
        };
    }
    const SW_SHOWNORMAL: i32 = 1;
    let operation = to_wide("open");
    let file = to_wide(target);
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // Anything above 32 is a handle to the thing that was opened.
    (result as isize) > 32
}

/// Open a folder with the shell.
#[cfg(feature = "gui")]
pub fn shell_open_folder(path: &std::path::Path) -> bool {
    shell_open(&path.to_string_lossy())
}

/// Open a file with whatever program the shell has for it.
pub fn shell_open_file(path: &std::path::Path) -> bool {
    shell_open(&path.to_string_lossy())
}

/// Start a program without letting it open a console window.
///
/// This program is a windowed one, so it has no console of its own. When
/// it starts one of Windows' command line programs, that program would
/// otherwise be given a console of its own and flash it on the screen.
/// The flag only affects command line programs; a windowed program started
/// this way behaves exactly as before.
pub fn quiet_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    /// Do not give the program a console window.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut command = std::process::Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

/// Remove the elevated logon task, if one exists. Best effort: deleting it
/// needs administrator rights, and a missing task is not an error.
pub fn remove_scheduled_task() -> Result<(), String> {
    crate::taskscheduler::remove()
}

/// Reconcile the logon entries with the autostart setting.
///
/// The elevated Scheduled Task is the single logon entry, and only when the
/// binary lives in a protected install folder (so a standard user cannot swap
/// it for their own executable). Otherwise a per-user Run value is used, which
/// never elevates. Both entries are never active at once: they race at sign-in
/// and the losing copy used to trigger a UAC prompt.
pub fn sync_autostart(enable: bool, exe_path: &str, elevated: bool) -> Result<(), String> {
    static SYNC: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = SYNC.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let run_command = format!("\"{exe_path}\" --autostart --no-elevate");

    let protected = crate::install::path_is_protected(std::path::Path::new(exe_path));
    // Disabling autostart should still remove the Run entry if Task Scheduler
    // is inaccessible. No task query is necessary for the Remove plan.
    let task_exists = if enable && !elevated && protected {
        crate::taskscheduler::exists_checked()?
    } else {
        false
    };
    match logon_plan(enable, elevated, protected, task_exists) {
        LogonPlan::Remove => {
            // Always try both removals; report any failure so the next pass
            // retries instead of claiming that startup is disabled.
            let run = set_autostart(false, &run_command);
            let task = remove_scheduled_task();
            match (run, task) {
                (Ok(()), Ok(())) => Ok(()),
                (Err(a), Err(b)) => Err(format!("{a}; {b}")),
                (Err(a), _) | (_, Err(a)) => Err(a),
            }
        }
        LogonPlan::Run => {
            // Never create a per-user Run entry alongside a leftover task.
            // Failing closed avoids launching two copies at sign-in.
            remove_scheduled_task()?;
            set_autostart(true, &run_command)
        }
        LogonPlan::KeepTask => {
            // A task already owns sign-in and cannot be changed without
            // elevation, but the redundant Run value can: remove it so the
            // two entries never race.
            if let Err(error) = set_autostart(false, &run_command) {
                log_debug(&format!(
                    "[autostart] could not remove the per-user entry: {error}"
                ));
                return Err(error);
            }
            Ok(())
        }
        LogonPlan::Task => match install_scheduled_task(exe_path) {
            Ok(()) => {
                // The task replaces the Run value, so sign-in starts exactly
                // one copy, already elevated, without a consent prompt.
                if let Err(error) = set_autostart(false, &run_command) {
                    // A failed Run-value removal would leave two startup
                    // mechanisms. Undo the new task before reporting failure.
                    return match remove_scheduled_task() {
                        Ok(()) => Err(format!(
                            "could not disable per-user startup; scheduled task was rolled back: {error}"
                        )),
                        Err(rollback) => Err(format!(
                            "could not disable per-user startup: {error}; task rollback also failed: {rollback}"
                        )),
                    };
                }
                Ok(())
            }
            Err(error) => {
                log_debug(&format!(
                    "[autostart] scheduled task failed, using a per-user entry instead: {error}"
                ));
                // A failed update can leave a previous task behind. Remove it
                // first; if that fails, let the caller retry and report it.
                remove_scheduled_task()?;
                set_autostart(true, &run_command)
            }
        },
    }
}

/// Which startup entries should exist. Kept separate from the Windows calls so
/// the policy can be unit tested.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LogonPlan {
    /// Autostart is off: both entries belong gone.
    Remove,
    /// Use the per-user Run value, which never elevates.
    Run,
    /// A task exists but cannot be managed without elevation: keep the task,
    /// remove the redundant per-user entry.
    KeepTask,
    /// Use the elevated Scheduled Task as the single logon entry.
    Task,
}

fn logon_plan(enable: bool, elevated: bool, protected: bool, task_exists: bool) -> LogonPlan {
    if !enable {
        return LogonPlan::Remove;
    }
    if !protected {
        return LogonPlan::Run;
    }
    if !elevated {
        // A task already owns sign-in; the enum name says the rest. With no
        // task (for example `--no-elevate` on an installed copy) the per-user
        // entry is the only way autostart can work at all.
        return if task_exists {
            LogonPlan::KeepTask
        } else {
            LogonPlan::Run
        };
    }
    LogonPlan::Task
}

/// Register an elevated Scheduled Task at logon (using the requested TaskRunLevel.Highest)
pub fn install_scheduled_task(exe_path: &str) -> Result<(), String> {
    // The task runs this program with --autostart. The path of the program
    // and the argument are given to the task scheduler as they are, so
    // nothing is run from a command line and a path with a space in it stays
    // one path.
    crate::taskscheduler::install(exe_path)
}

// Test-only checks kept separate from the runtime platform implementation.
#[cfg(test)]
mod validation;
