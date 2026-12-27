//! Raw Win32 FFI surface used by the core engine.
//!
//! The functions and struct layouts here mirror the P/Invoke boundary that REA
//! implemented for Windows interoperation
//! (`inspect-managed-native-boundaries`): `SendInput`, `MapVirtualKeyW`,
//! `GetAsyncKeyState`, `SystemParametersInfoW` from user32, plus the XInput
//! family loaded dynamically by name (1.4 -> 1.3 -> 9.1.0), matching the probe
//! order of the original `XInput.Instance` getter.

#![allow(non_snake_case, non_camel_case_types)]

use std::mem::size_of;
use std::sync::{Arc, Mutex, Once};

struct OwnedPulse {
    _library: Arc<libloading::Library>,
    set_state: FnSetState,
    slot: u32,
    until: std::time::Instant,
    pause_fullscreen: bool,
    exceptions: Vec<String>,
}
static OWNED_PULSE: Mutex<Option<OwnedPulse>> = Mutex::new(None);
fn game_owns_rumble(pulse: &OwnedPulse) -> bool {
    pulse.pause_fullscreen
        && crate::platform::is_fullscreen_cached()
        && crate::platform::foreground_process_name_cached().is_none_or(|exe| {
            !pulse
                .exceptions
                .iter()
                .any(|e| e.eq_ignore_ascii_case(&exe))
        })
}
fn finish_pulse(pulse: OwnedPulse) {
    if !game_owns_rumble(&pulse) {
        let zero = XINPUT_VIBRATION::default();
        unsafe {
            (pulse.set_state)(pulse.slot, &zero);
        }
    }
}

pub const INPUT_KEYBOARD: u32 = 1;
pub const INPUT_MOUSE: u32 = 0;

// Mouse event flags
pub const MOUSEEVENTF_MOVE: u32 = 0x0001;
pub const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
pub const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
pub const MOUSEEVENTF_RIGHTDOWN: u32 = 0x0008;
pub const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;
pub const MOUSEEVENTF_MIDDLEDOWN: u32 = 0x0020;
pub const MOUSEEVENTF_MIDDLEUP: u32 = 0x0040;
pub const MOUSEEVENTF_XDOWN: u32 = 0x0080;
pub const MOUSEEVENTF_XUP: u32 = 0x0100;
pub const MOUSEEVENTF_WHEEL: u32 = 0x0800;
pub const MOUSEEVENTF_HWHEEL: u32 = 0x1000;
pub const XBUTTON1: u32 = 0x0001;
pub const XBUTTON2: u32 = 0x0002;

// Keyboard event flags
pub const KEYEVENTF_EXTENDEDKEY: u32 = 0x0001;
pub const KEYEVENTF_KEYUP: u32 = 0x0002;
pub const KEYEVENTF_UNICODE: u32 = 0x0004;
pub const MAPVK_VK_TO_VSC: u32 = 0;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MOUSEINPUT {
    pub dx: i32,
    pub dy: i32,
    pub mouseData: u32,
    pub dwFlags: u32,
    pub time: u32,
    pub dwExtraInfo: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct KEYBDINPUT {
    pub wVk: u16,
    pub wScan: u16,
    pub dwFlags: u32,
    pub time: u32,
    pub dwExtraInfo: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct HARDWAREINPUT {
    pub uMsg: u32,
    pub wParamL: u16,
    pub wParamH: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union INPUT_UNION {
    pub mi: MOUSEINPUT,
    pub ki: KEYBDINPUT,
    pub hi: HARDWAREINPUT,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct INPUT {
    pub kind: u32,
    pub u: INPUT_UNION,
}

// Verify the x64 INPUT layout matches Win32 (40 bytes) at compile time.
const _: () = assert!(size_of::<INPUT>() == 40, "INPUT must be 40 bytes on x64");

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

#[link(name = "user32")]
extern "system" {
    pub fn SendInput(nInputs: u32, pInputs: *const INPUT, cbSize: i32) -> u32;
    pub fn MapVirtualKeyW(uCode: u32, uMapType: u32) -> u32;
    #[cfg(any(feature = "gui", test))]
    pub fn MapVirtualKeyExW(uCode: u32, uMapType: u32, dwhkl: usize) -> u32;
    #[cfg(any(feature = "gui", test))]
    pub fn ToUnicodeEx(
        wVirtKey: u32,
        wScanCode: u32,
        lpKeyState: *const u8,
        pwszBuff: *mut u16,
        cchBuff: i32,
        wFlags: u32,
        dwhkl: usize,
    ) -> i32;
    #[cfg(test)]
    pub fn GetKeyboardLayout(idThread: u32) -> usize;
    #[cfg(all(feature = "gui", not(test)))]
    pub fn GetAsyncKeyState(nVirtKey: i32) -> i16;
    pub fn SystemParametersInfoW(
        uiAction: u32,
        uiParam: u32,
        pvParam: *mut std::ffi::c_void,
        fWinIni: u32,
    ) -> i32;
    pub fn GetCursorPos(lpPoint: *mut POINT) -> i32;
    pub fn SetCursorPos(x: i32, y: i32) -> i32;
}

#[cfg(any(feature = "gui", test))]
pub const MAPVK_VSC_TO_VK_EX: u32 = 3;

/// Query the character produced by a scan code under a specific Windows keyboard layout (HKL).
/// `shift`: whether Shift is held.
#[cfg(any(feature = "gui", test))]
pub fn scancode_to_char(scan: u32, shift: bool, hkl: usize) -> Option<char> {
    unsafe {
        let vk = MapVirtualKeyExW(scan, MAPVK_VSC_TO_VK_EX, hkl);
        if vk == 0 {
            return None;
        }
        let mut key_state = [0u8; 256];
        if shift {
            key_state[0x10] = 0x80; // VK_SHIFT
        }
        let mut buf = [0u16; 8];
        // wFlags = 4 (TM_NO_INVERT: do not alter keyboard state/dead keys)
        let ret = ToUnicodeEx(
            vk,
            scan,
            key_state.as_ptr(),
            buf.as_mut_ptr(),
            buf.len() as i32,
            4,
            hkl,
        );
        if ret > 0 {
            let ch = char::decode_utf16(buf[..ret as usize].iter().copied())
                .next()
                .and_then(|r| r.ok());
            // Filter out non-printable ASCII control characters (e.g. 0x00..0x1F)
            ch.filter(|&c| c >= ' ' && c != '\x7f')
        } else {
            None
        }
    }
}

pub fn get_cursor_pos() -> Option<(i32, i32)> {
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) } != 0 {
        Some((pt.x, pt.y))
    } else {
        None
    }
}

pub fn set_cursor_pos(x: i32, y: i32) -> bool {
    unsafe { SetCursorPos(x, y) != 0 }
}

#[link(name = "kernel32")]
extern "system" {
    fn GetProcAddress(
        hModule: *mut std::ffi::c_void,
        lpProcName: *const u8,
    ) -> *mut std::ffi::c_void;
    pub fn CreateMutexW(
        lpMutexAttributes: *mut std::ffi::c_void,
        bInitialOwner: i32,
        lpName: *const u16,
    ) -> *mut std::ffi::c_void;
    pub fn GetLastError() -> u32;
    pub fn CloseHandle(hObject: *mut std::ffi::c_void) -> i32;
    pub fn GetUserDefaultUILanguage() -> u16;
}

/// Query the primary Windows UI language ID (e.g. 0x01 for Arabic, 0x09 for English).
pub fn user_ui_primary_language() -> u16 {
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    lang_id & 0x03FF
}

pub const ERROR_ALREADY_EXISTS: u32 = 183;

/// Holds the named instance object only for the process that created it.
pub struct InstanceGuard(*mut std::ffi::c_void);
impl Drop for InstanceGuard {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
pub fn acquire_named_instance(
    name: &str,
    retries: u32,
    delay: std::time::Duration,
) -> std::io::Result<Option<InstanceGuard>> {
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    for attempt in 0..=retries {
        unsafe {
            let handle = CreateMutexW(std::ptr::null_mut(), 0, wide.as_ptr());
            if handle.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            if GetLastError() != ERROR_ALREADY_EXISTS {
                return Ok(Some(InstanceGuard(handle)));
            }
            // Keeping this probe handle would keep the old object alive even
            // after its actual owner has exited. Close before waiting/retrying.
            CloseHandle(handle);
        }
        if attempt < retries {
            std::thread::sleep(delay);
        }
    }
    Ok(None)
}

pub const SPI_GETKEYBOARDSPEED: u32 = 0x001A;
pub const SPI_GETKEYBOARDDELAY: u32 = 0x0016;

/// Keyboard repeat timing (seconds), read once from the OS like the original
/// `SendInputKeyPresser.GetKeyboardDelay/GetKeyboardRepeat`.
#[derive(Clone, Copy)]
pub struct RepeatTiming {
    pub delay: f64,
    pub speed: f64,
}

impl Default for RepeatTiming {
    fn default() -> Self {
        static CACHED: std::sync::OnceLock<RepeatTiming> = std::sync::OnceLock::new();
        *CACHED.get_or_init(|| {
            let (mut delay, mut speed) = (2u32, 31u32);
            unsafe {
                let mut d: u32 = 0;
                if SystemParametersInfoW(SPI_GETKEYBOARDDELAY, 0, &mut d as *mut u32 as _, 0) != 0 {
                    delay = d.min(3);
                }
                let mut s: u32 = 0;
                if SystemParametersInfoW(SPI_GETKEYBOARDSPEED, 0, &mut s as *mut u32 as _, 0) != 0 {
                    speed = s.min(31);
                }
            }
            let delay_secs = match delay {
                1 => 0.30,
                2 => 0.35,
                3 => 0.45,
                _ => 0.25,
            };
            let cps = (18.0 + (speed as f64 / 31.0) * 16.0).max(18.0);
            RepeatTiming {
                delay: delay_secs,
                speed: 1.0 / cps,
            }
        })
    }
}

#[cfg(test)]
thread_local! { static TEST_KEY_EVENTS:std::cell::RefCell<Vec<(u16,u32)>>=const{std::cell::RefCell::new(Vec::new())}; }
#[cfg(test)]
thread_local! { static TEST_UNICODE_EVENTS:std::cell::RefCell<Vec<(u16,u32)>>=const{std::cell::RefCell::new(Vec::new())}; }
#[cfg(test)]
thread_local! {
    static TEST_SEND_RESULTS: std::cell::RefCell<std::collections::VecDeque<u32>> =
        const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
}

/// Replace individual SendInput results in the calling unit-test thread.
/// The hook only exists in test builds; no injected input reaches Windows.
#[cfg(test)]
pub struct TestSendResultsGuard;

#[cfg(test)]
pub fn test_send_input_results(results: &[u32]) -> TestSendResultsGuard {
    TEST_SEND_RESULTS.with(|queue| {
        let mut queue = queue.borrow_mut();
        assert!(
            queue.is_empty(),
            "previous test injection plan was not consumed"
        );
        queue.extend(results);
    });
    TestSendResultsGuard
}

#[cfg(test)]
impl Drop for TestSendResultsGuard {
    fn drop(&mut self) {
        TEST_SEND_RESULTS.with(|queue| queue.borrow_mut().clear());
    }
}
#[cfg(test)]
pub fn take_test_key_events() -> Vec<(u16, u32)> {
    TEST_KEY_EVENTS.with(|events| std::mem::take(&mut *events.borrow_mut()))
}

#[cfg(test)]
pub fn take_test_unicode_events() -> Vec<(u16, u32)> {
    TEST_UNICODE_EVENTS.with(|events| std::mem::take(&mut *events.borrow_mut()))
}

pub fn send_inputs(inputs: &[INPUT]) -> u32 {
    if inputs.is_empty() {
        return 0;
    }
    // Unit tests exercise the whole input pipeline; they must never type or
    // click into whatever window happens to be focused while they run.
    #[cfg(test)]
    {
        let accepted = TEST_SEND_RESULTS
            .with(|queue| queue.borrow_mut().pop_front())
            .unwrap_or(inputs.len() as u32)
            .min(inputs.len() as u32);
        TEST_KEY_EVENTS.with(|events| {
            let mut events = events.borrow_mut();
            for input in inputs.iter().take(accepted as usize) {
                if input.kind == 1 {
                    let key = unsafe { input.u.ki };
                    events.push((key.wVk, key.dwFlags));
                    if key.dwFlags & KEYEVENTF_UNICODE != 0 {
                        TEST_UNICODE_EVENTS.with(|unicode| {
                            unicode.borrow_mut().push((key.wScan, key.dwFlags));
                        });
                    }
                }
            }
        });
        accepted
    }
    #[cfg(not(test))]
    unsafe {
        // One attempt only: GetLastError does not reliably identify UIPI,
        // and sleeping/retrying on the input thread turns a denial into lag.
        let sent = SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        );
        let err = if sent == 0 { GetLastError() } else { 0 };
        if sent == 0 {
            log_send_input_failure(inputs.len(), err);
        }
        sent
    }
}

/// Log a `SendInput` failure at most once every few seconds.
///
/// A blocked foreground window makes every call fail; logging each one would
/// write to disk on the input thread ~125 times a second and churn the log.
#[cfg(not(test))]
fn log_send_input_failure(count: usize, err: u32) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST_LOG_MS: AtomicU64 = AtomicU64::new(0);
    let now = (crate::steady_seconds() * 1000.0) as u64;
    let last = LAST_LOG_MS.load(Ordering::Relaxed);
    if now.saturating_sub(last) < 5000 {
        return;
    }
    if LAST_LOG_MS
        .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
        .is_ok()
    {
        crate::platform::log_debug(&format!(
            "[SendInput] FAILED: count={count} err={err} (0x{err:X})"
        ));
    }
}

pub fn map_vk_to_scancode(vk: u16) -> u16 {
    let generic_vk = match vk {
        0xA0 | 0xA1 => 0x10, // VK_SHIFT
        0xA2 | 0xA3 => 0x11, // VK_CONTROL
        0xA4 | 0xA5 => 0x12, // VK_MENU
        other => other,
    };
    let scan = unsafe { MapVirtualKeyW(generic_vk as u32, MAPVK_VK_TO_VSC) as u16 };
    if scan != 0 {
        scan
    } else {
        unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16 }
    }
}

#[cfg(all(feature = "gui", not(test)))]
pub fn async_key_down(vk: i32) -> bool {
    unsafe { GetAsyncKeyState(vk) as u16 & 0x8000 != 0 }
}

// ---------------------------------------------------------------------------
// XInput (loaded dynamically by name, probing 1.4 -> 1.3 -> 9.1.0)
// ---------------------------------------------------------------------------

pub const XINPUT_DEVSUBTYPE_GAMEPAD: u8 = 0x01;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct XINPUT_GAMEPAD {
    pub wButtons: u16,
    pub bLeftTrigger: u8,
    pub bRightTrigger: u8,
    pub sThumbLX: i16,
    pub sThumbLY: i16,
    pub sThumbRX: i16,
    pub sThumbRY: i16,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct XINPUT_STATE {
    pub dwPacketNumber: u32,
    pub Gamepad: XINPUT_GAMEPAD,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct XINPUT_VIBRATION {
    pub wLeftMotorSpeed: u16,
    pub wRightMotorSpeed: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct XINPUT_BATTERY_INFORMATION {
    pub BatteryType: u8,
    pub BatteryLevel: u8,
}

type FnGetState = unsafe extern "system" fn(u32, *mut XINPUT_STATE) -> u32;
type FnSetState = unsafe extern "system" fn(u32, *const XINPUT_VIBRATION) -> u32;
type FnGetBattery = unsafe extern "system" fn(u32, u8, *mut XINPUT_BATTERY_INFORMATION) -> u32;
/// `XInputGetStateEx` (ordinal #100) — includes the Guide button in bit 0x0400.
type FnGetStateEx = unsafe extern "system" fn(u32, *mut XINPUT_STATE) -> u32;
/// `XInputPowerOffController` (ordinal #103) — powers off a wireless controller.
type FnPowerOff = unsafe extern "system" fn(u32) -> u32;

pub struct XInputApi {
    _lib: Arc<libloading::Library>,
    get_state: FnGetState,
    get_state_ex: Option<FnGetStateEx>,
    set_state: Option<FnSetState>,
    get_battery: Option<FnGetBattery>,
    power_off: Option<FnPowerOff>,
    pub dll_name: &'static str,
}

/// Resolve an XInput export by ordinal number.
///
/// Mirrors the original C# `NativeMethods.GetProcAddress(handle, new IntPtr(ordinal))`.
/// `MAKEINTRESOURCE(n)` sets the pointer to `n` with the high bits zero, which
/// `GetProcAddress` interprets as an ordinal lookup rather than a name lookup.
unsafe fn resolve_ordinal<T: Copy>(system_copy_wide: &[u16], ordinal: u16) -> Option<T> {
    const {
        assert!(std::mem::size_of::<T>() == std::mem::size_of::<*mut std::ffi::c_void>());
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lpModuleName: *const u16) -> *mut std::ffi::c_void;
    }
    let hmod = GetModuleHandleW(system_copy_wide.as_ptr());
    if hmod.is_null() {
        return None;
    }
    // MAKEINTRESOURCE(ordinal): pointer whose value IS the ordinal number.
    let proc = GetProcAddress(hmod, ordinal as usize as *const u8);
    if proc.is_null() {
        None
    } else {
        Some(std::mem::transmute_copy(&proc))
    }
}

impl XInputApi {
    /// Probe XInput DLLs in the same order the original `XInput.Instance` does.
    /// Uses named exports only (`XInputGetState`, `XInputSetState`,
    /// `XInputGetBatteryInformation`) for maximum robustness.
    ///
    /// Ordinal-only entry points (`GetStateEx` #100 / `PowerOffController` #103)
    /// are resolved on a best-effort basis.  When available (xinput1_4.dll and
    /// xinput1_3.dll), the Guide button reads correctly and power-off works
    /// natively.  When unavailable, Guide reads as not-pressed and power-off
    /// falls back to a sustained rumble.
    pub fn load() -> Result<XInputApi, Box<dyn std::error::Error>> {
        let candidates: [&str; 3] = ["xinput1_4.dll", "xinput1_3.dll", "xinput9_1_0.dll"];
        let mut last_err = String::from("no xinput dll found");
        for name in candidates {
            // Load the system copy by absolute path. A bare name searches the
            // application directory and the current directory, so a planted
            // xinput*.dll next to a portable copy (or in the shell's folder)
            // would run inside this process — which may be elevated.
            #[link(name = "kernel32")]
            extern "system" {
                fn GetSystemDirectoryW(buffer: *mut u16, length: u32) -> u32;
            }
            let mut directory = [0u16; 32768];
            let length =
                unsafe { GetSystemDirectoryW(directory.as_mut_ptr(), directory.len() as u32) }
                    as usize;
            if length == 0 || length >= directory.len() {
                return Err("could not locate the Windows system directory".into());
            }
            use std::os::windows::ffi::OsStringExt;
            let system_copy =
                std::path::PathBuf::from(std::ffi::OsString::from_wide(&directory[..length]))
                    .join(name);
            let lib = match unsafe { libloading::Library::new(&system_copy) } {
                Ok(l) => l,
                Err(e) => {
                    last_err = format!("{name}: {e}");
                    continue;
                }
            };
            let get_state: FnGetState = match unsafe { lib.get(b"XInputGetState\0") } {
                Ok(g) => *g,
                Err(e) => {
                    last_err = format!("{name}: XInputGetState missing ({e})");
                    continue;
                }
            };
            let set_state: Option<FnSetState> =
                unsafe { lib.get(b"XInputSetState\0").ok().map(|g| *g) };
            let get_battery: Option<FnGetBattery> =
                unsafe { lib.get(b"XInputGetBatteryInformation\0").ok().map(|g| *g) };
            use std::os::windows::ffi::OsStrExt;
            let system_copy_wide: Vec<u16> = system_copy
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            // Undocumented ordinal exports — best-effort, not all DLLs export
            // these.  xinput1_4.dll and xinput1_3.dll typically do.
            let get_state_ex: Option<FnGetStateEx> =
                unsafe { resolve_ordinal(&system_copy_wide, 100) };
            let power_off: Option<FnPowerOff> = unsafe { resolve_ordinal(&system_copy_wide, 103) };
            if get_state_ex.is_some() {
                eprintln!("[xinput] ordinal #100 (GetStateEx / Guide button) resolved from {name}");
            }
            if power_off.is_some() {
                eprintln!("[xinput] ordinal #103 (PowerOffController) resolved from {name}");
            }

            return Ok(XInputApi {
                _lib: Arc::new(lib),
                get_state,
                get_state_ex,
                set_state,
                get_battery,
                power_off,
                dll_name: name,
            });
        }
        Err(format!("failed to load XInput ({last_err})").into())
    }

    pub fn get_state(&self, user: u32) -> Option<XINPUT_STATE> {
        let mut st = XINPUT_STATE::default();
        // Prefer GetStateEx (ordinal #100) which includes the Guide button
        // (bit 0x0400 in wButtons).  Fall back to the named export.
        let rc = if let Some(f) = self.get_state_ex {
            unsafe { f(user, &mut st) }
        } else {
            unsafe { (self.get_state)(user, &mut st) }
        };
        if rc == 0 {
            Some(st)
        } else {
            None
        }
    }

    /// Raw `XInputGetState` return code, for diagnostics.
    ///
    /// 0 = success, 2 = ERROR_FILE_NOT_FOUND, 1167 = ERROR_DEVICE_NOT_CONNECTED.
    pub fn state_rc(&self, user: u32) -> u32 {
        let mut st = XINPUT_STATE::default();
        if let Some(f) = self.get_state_ex {
            unsafe { f(user, &mut st) }
        } else {
            unsafe { (self.get_state)(user, &mut st) }
        }
    }

    /// Only the pulse this application started may be stopped, never other slots.
    pub fn pulse_vibration(
        &self,
        user: u32,
        left: u16,
        right: u16,
        duration: f64,
        pause_fullscreen: bool,
        exceptions: &[String],
    ) {
        if cfg!(test) {
            return;
        }
        let Some(set_state) = self.set_state else {
            return;
        };
        let mut guard = OWNED_PULSE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(previous) = guard.take() {
            if previous.slot != user {
                finish_pulse(previous);
            }
        }
        let pulse = OwnedPulse {
            _library: self._lib.clone(),
            set_state,
            slot: user,
            until: std::time::Instant::now()
                + std::time::Duration::from_secs_f64(duration.clamp(0.01, 1.0)),
            pause_fullscreen,
            exceptions: exceptions.to_vec(),
        };
        if game_owns_rumble(&pulse) {
            return;
        }
        let vibration = XINPUT_VIBRATION {
            wLeftMotorSpeed: left,
            wRightMotorSpeed: right,
        };
        if unsafe { set_state(user, &vibration) } != 0 {
            return;
        }
        *guard = Some(pulse);
        drop(guard);
        static WATCHDOG: Once = Once::new();
        WATCHDOG.call_once(|| {
            std::thread::spawn(|| loop {
                std::thread::sleep(std::time::Duration::from_millis(15));
                let mut guard = OWNED_PULSE.lock().unwrap_or_else(|e| e.into_inner());
                if guard
                    .as_ref()
                    .is_some_and(|p| std::time::Instant::now() >= p.until || game_owns_rumble(p))
                {
                    if let Some(pulse) = guard.take() {
                        finish_pulse(pulse);
                    }
                }
            });
        });
    }

    pub fn stop_all_vibration(&self) {
        global_stop_all_vibration();
    }

    /// Power-off is available only when Windows exports the dedicated operation.
    pub fn power_off_controller(&self, user: u32) {
        if cfg!(test) {
            return;
        }
        if let Some(f) = self.power_off {
            unsafe {
                f(user);
            }
        }
    }

    pub fn battery(&self, user: u32) -> Option<XINPUT_BATTERY_INFORMATION> {
        let f = self.get_battery?;
        let mut b = XINPUT_BATTERY_INFORMATION::default();
        if unsafe { f(user, XINPUT_DEVSUBTYPE_GAMEPAD, &mut b) } == 0 {
            Some(b)
        } else {
            None
        }
    }
}

/// Cancel only our pulse. Holding its Arc keeps the DLL alive through the call.
pub fn global_stop_all_vibration() {
    let mut guard = OWNED_PULSE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(pulse) = guard.take() {
        finish_pulse(pulse);
    }
}

/// A game has taken ownership: discard our deadline without touching its motors.
pub fn abandon_vibration() {
    let mut guard = OWNED_PULSE.lock().unwrap_or_else(|e| e.into_inner());
    guard.take();
}

/// Magic signature set on all inputs injected by Reverse Controller,
/// allowing the mouse hook to distinguish physical mouse clicks from controller clicks.
pub const CONTROLLER_EXTRA_INFO: usize = 0x5842_4F58; // "XBOX"

// Helpers to build INPUT records.
#[inline]
pub fn mouse_input(dx: i32, dy: i32, data: u32, flags: u32) -> INPUT {
    INPUT {
        kind: INPUT_MOUSE,
        u: INPUT_UNION {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: CONTROLLER_EXTRA_INFO,
            },
        },
    }
}

#[inline]
pub fn key_input(vk: u16, scan: u16, flags: u32) -> INPUT {
    INPUT {
        kind: INPUT_KEYBOARD,
        u: INPUT_UNION {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: CONTROLLER_EXTRA_INFO,
            },
        },
    }
}

// Raw taps are reserved for VKs that have no KeyPresser representation (the
// synthetic 0xE8 key used to prevent a lone Win release opening Start). They
// still need their own pending-UP recovery when Windows accepts only DOWN.
static PENDING_RAW_TAP_UPS: std::sync::Mutex<Vec<(u16, u16)>> = std::sync::Mutex::new(Vec::new());

/// Send a quick raw virtual-key tap with acknowledgement and a compensating
/// UP on a partially accepted SendInput batch.
pub fn send_tap(vk: u16, scan: u16) -> bool {
    let mut pending = PENDING_RAW_TAP_UPS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let up = key_input(vk, scan, KEYEVENTF_KEYUP);
    if let Some(index) = pending
        .iter()
        .position(|&(key, code)| key == vk && code == scan)
    {
        if send_inputs(&[up]) != 1 {
            return false;
        }
        pending.swap_remove(index);
    }
    let down = key_input(vk, scan, 0);
    match send_inputs(&[down, up]) {
        2 => true,
        1 => {
            if send_inputs(&[up]) != 1 {
                pending.push((vk, scan));
            }
            false
        }
        _ => false,
    }
}

/// Called by the input watchdog after Windows permits injection again.
pub fn retry_pending_tap_releases() {
    let mut pending = match PENDING_RAW_TAP_UPS.try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::Poisoned(poison)) => poison.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return,
    };
    pending.retain(|&(vk, scan)| send_inputs(&[key_input(vk, scan, KEYEVENTF_KEYUP)]) != 1);
}

pub const SWP_NOSIZE: u32 = 0x0001;
pub const SWP_NOZORDER: u32 = 0x0004;
pub const SWP_NOACTIVATE: u32 = 0x0010;
pub const SWP_ASYNCWINDOWPOS: u32 = 0x4000;
pub const HWND_TOPMOST: *mut std::ffi::c_void = -1isize as *mut std::ffi::c_void;

/// Shared `user32::SetWindowPos` wrapper to avoid repeating raw extern blocks.
pub fn set_window_pos(
    hwnd: *mut std::ffi::c_void,
    insert_after: *mut std::ffi::c_void,
    x: i32,
    y: i32,
    cx: i32,
    cy: i32,
    flags: u32,
) -> bool {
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
    unsafe { SetWindowPos(hwnd, insert_after, x, y, cx, cy, flags) != 0 }
}

pub fn is_window(hwnd: *mut std::ffi::c_void) -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn IsWindow(hWnd: *mut std::ffi::c_void) -> i32;
    }
    unsafe { IsWindow(hwnd) != 0 }
}

pub fn is_iconic(hwnd: *mut std::ffi::c_void) -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn IsIconic(hWnd: *mut std::ffi::c_void) -> i32;
    }
    unsafe { IsIconic(hwnd) != 0 }
}

/// Shared `user32::GetWindowRect` wrapper returning `(left, top, right, bottom)`.
pub fn get_window_rect(hwnd: *mut std::ffi::c_void) -> Option<(i32, i32, i32, i32)> {
    #[repr(C)]
    #[derive(Default)]
    struct RawRect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }
    #[link(name = "user32")]
    extern "system" {
        fn GetWindowRect(hwnd: *mut std::ffi::c_void, rect: *mut RawRect) -> i32;
    }
    let mut rect = RawRect::default();
    if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
        None
    } else {
        Some((rect.left, rect.top, rect.right, rect.bottom))
    }
}

/// Shared `user32::GetWindowThreadProcessId` wrapper returning `(thread_id, pid)`.
pub fn get_window_thread_process_id(hwnd: *mut std::ffi::c_void) -> (u32, u32) {
    #[link(name = "user32")]
    extern "system" {
        fn GetWindowThreadProcessId(hwnd: *mut std::ffi::c_void, pid: *mut u32) -> u32;
    }
    let mut pid: u32 = 0;
    let tid = unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    (tid, pid)
}

/// Shared `user32::SetForegroundWindow` wrapper to avoid repeating raw extern blocks.
pub fn set_foreground_window(hwnd: *mut std::ffi::c_void) -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn SetForegroundWindow(hwnd: *mut std::ffi::c_void) -> i32;
    }
    unsafe { SetForegroundWindow(hwnd) != 0 }
}

/// Shared `user32::PostMessageW` wrapper to avoid repeating raw extern blocks.
pub fn post_message(hwnd: *mut std::ffi::c_void, msg: u32, wparam: usize, lparam: isize) -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn PostMessageW(hwnd: *mut std::ffi::c_void, msg: u32, w: usize, l: isize) -> i32;
    }
    unsafe { PostMessageW(hwnd, msg, wparam, lparam) != 0 }
}

/// Shared `kernel32::OpenProcess` wrapper to avoid repeating raw extern blocks.
pub fn open_process(access: u32, inherit: bool, pid: u32) -> *mut std::ffi::c_void {
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
    }
    unsafe { OpenProcess(access, i32::from(inherit), pid) }
}

/// Shared `kernel32::GetCurrentProcess` wrapper returning the current process pseudo-handle.
pub fn get_current_process() -> *mut std::ffi::c_void {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
    }
    unsafe { GetCurrentProcess() }
}

/// Shared `kernel32::CloseHandle` wrapper to avoid repeating raw extern blocks.
pub fn close_handle(handle: *mut std::ffi::c_void) -> bool {
    unsafe { CloseHandle(handle) != 0 }
}

pub fn is_zoomed(hwnd: *mut std::ffi::c_void) -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn IsZoomed(hWnd: *mut std::ffi::c_void) -> i32;
    }
    unsafe { IsZoomed(hwnd) != 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_tap_retries_an_up_that_windows_rejected_after_down() {
        take_test_key_events();
        {
            let _reject = test_send_input_results(&[1, 0]);
            assert!(!send_tap(0xE8, 0));
            assert_eq!(take_test_key_events(), [(0xE8, 0)]);
        }
        retry_pending_tap_releases();
        assert_eq!(take_test_key_events(), [(0xE8, KEYEVENTF_KEYUP)]);
        assert!(send_tap(0xE8, 0));
        assert_eq!(take_test_key_events(), [(0xE8, 0), (0xE8, KEYEVENTF_KEYUP)]);
    }

    #[test]
    #[ignore = "interactive desktop test: moves the real pointer; run explicitly with --ignored"]
    fn test_send_input_mouse() {
        crate::platform::attach_to_interactive_desktop();
        let mut pt_before = POINT::default();
        let mut pt_after = POINT::default();
        unsafe {
            GetCursorPos(&mut pt_before);
        }
        let inp = mouse_input(20, 20, 0, MOUSEEVENTF_MOVE);
        let ret = unsafe { SendInput(1, &inp, std::mem::size_of::<INPUT>() as i32) };
        std::thread::sleep(std::time::Duration::from_millis(20));
        unsafe {
            GetCursorPos(&mut pt_after);
        }
        println!(
            "test_send_input_mouse: ret={ret} before=({},{}) after=({},{})",
            pt_before.x, pt_before.y, pt_after.x, pt_after.y
        );
        assert_eq!(ret, 1);
    }

    #[test]
    fn test_probe_all_slots() {
        let xinput = XInputApi::load().unwrap();
        for i in 0..4 {
            let st = xinput.get_state(i);
            let bat = xinput.battery(i);
            println!("Slot {i}: state={st:?}, battery={bat:?}");
        }
    }

    #[test]
    fn test_scancode_to_char_active_layout() {
        let hkl = unsafe { GetKeyboardLayout(0) };
        println!("Active thread HKL: {hkl:#x}");
        // Scan 0x10 is typically 'q' (or 'a' on azerty, 'ض' on arabic)
        let c_base = scancode_to_char(0x10, false, hkl);
        let c_shift = scancode_to_char(0x10, true, hkl);
        println!("Scan 0x10 -> base: {c_base:?}, shift: {c_shift:?}");
        assert!(
            c_base.is_some(),
            "scancode_to_char should resolve on standard desktop layouts"
        );
    }
}

#[cfg(test)]
mod instance_retry_regressions {
    use super::*;
    #[test]
    fn retry_succeeds_when_the_actual_owner_exits_and_drop_releases_it() {
        let name = format!(
            "Local\\ReverseController-Fixed-Retry-{}",
            std::process::id()
        );
        let owner_name = name.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let owner = std::thread::spawn(move || {
            let _guard = acquire_named_instance(&owner_name, 0, std::time::Duration::ZERO)
                .unwrap()
                .unwrap();
            tx.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(40));
        });
        rx.recv().unwrap();
        let guard = acquire_named_instance(&name, 30, std::time::Duration::from_millis(5)).unwrap();
        owner.join().unwrap();
        assert!(guard.is_some());
        assert!(acquire_named_instance(&name, 0, std::time::Duration::ZERO)
            .unwrap()
            .is_none());
        drop(guard);
        assert!(acquire_named_instance(&name, 0, std::time::Duration::ZERO)
            .unwrap()
            .is_some());
    }
}
