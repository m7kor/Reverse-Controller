//! Virtual-key abstraction and the `SendInput`-based key presser.
//!
//! `KeyPresser::key_event` reproduces the original `SendInputKeyPresser.KeyEvent`:
//! set the VK, resolve the scan code via `MapVirtualKeyW`, add `SCANCODE`, and
//! add `EXTENDEDKEY` (with the 0xE000 scan prefix) for extended keys.

use crate::win32 as w32;
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub enum Key {
    // Letters
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    // Digits
    D0,
    D1,
    D2,
    D3,
    D4,
    D5,
    D6,
    D7,
    D8,
    D9,
    // Function keys
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    // Navigation / editing
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    // Whitespace / control
    Enter,
    Escape,
    Space,
    Tab,
    Backspace,
    // Locks
    CapsLock,
    NumLock,
    ScrollLock,
    PrintScreen,
    Pause,
    // Modifiers (left variants, as used by the original defaults)
    LShift,
    RShift,
    LControl,
    RControl,
    LMenu,
    RMenu,
    LWin,
    RWin,
    Apps,
    // OEM
    OemPeriod,
    OemComma,
    OemMinus,
    OemPlus,
    OemSemicolon,
    OemQuestion,
    Oemtilde,
    OemOpenBrackets,
    OemCloseBrackets,
    OemPipe,
    OemQuotes,
    // Volume / media
    VolumeUp,
    VolumeDown,
    VolumeMute,
    MediaNextTrack,
    MediaPreviousTrack,
    MediaStop,
    MediaPlayPause,
    // Launch / browser
    LaunchMail,
    LaunchApp1,
    LaunchApp2,
    BrowserBack,
    BrowserForward,
    BrowserHome,
    BrowserRefresh,
    BrowserStop,
    BrowserSearch,
    BrowserFavorites,
    Sleep,
    Zoom,
}

impl Key {
    /// Windows virtual-key code.
    pub fn vk(self) -> u16 {
        use Key::*;
        match self {
            A => 0x41,
            B => 0x42,
            C => 0x43,
            D => 0x44,
            E => 0x45,
            F => 0x46,
            G => 0x47,
            H => 0x48,
            I => 0x49,
            J => 0x4A,
            K => 0x4B,
            L => 0x4C,
            M => 0x4D,
            N => 0x4E,
            O => 0x4F,
            P => 0x50,
            Q => 0x51,
            R => 0x52,
            S => 0x53,
            T => 0x54,
            U => 0x55,
            V => 0x56,
            W => 0x57,
            X => 0x58,
            Y => 0x59,
            Z => 0x5A,
            D0 => 0x30,
            D1 => 0x31,
            D2 => 0x32,
            D3 => 0x33,
            D4 => 0x34,
            D5 => 0x35,
            D6 => 0x36,
            D7 => 0x37,
            D8 => 0x38,
            D9 => 0x39,
            F1 => 0x70,
            F2 => 0x71,
            F3 => 0x72,
            F4 => 0x73,
            F5 => 0x74,
            F6 => 0x75,
            F7 => 0x76,
            F8 => 0x77,
            F9 => 0x78,
            F10 => 0x79,
            F11 => 0x7A,
            F12 => 0x7B,
            Left => 0x25,
            Right => 0x27,
            Up => 0x26,
            Down => 0x28,
            Home => 0x24,
            End => 0x23,
            PageUp => 0x21,
            PageDown => 0x22,
            Insert => 0x2D,
            Delete => 0x2E,
            Enter => 0x0D,
            Escape => 0x1B,
            Space => 0x20,
            Tab => 0x09,
            Backspace => 0x08,
            CapsLock => 0x14,
            NumLock => 0x90,
            ScrollLock => 0x91,
            PrintScreen => 0x2C,
            Pause => 0x13,
            LShift => 0xA0,
            RShift => 0xA1,
            LControl => 0xA2,
            RControl => 0xA3,
            LMenu => 0xA4,
            RMenu => 0xA5,
            LWin => 0x5B,
            RWin => 0x5C,
            Apps => 0x5D,
            OemPeriod => 0xBE,
            OemComma => 0xBC,
            OemMinus => 0xBD,
            OemPlus => 0xBB,
            OemSemicolon => 0xBA,
            OemQuestion => 0xBF,
            Oemtilde => 0xC0,
            OemOpenBrackets => 0xDB,
            OemCloseBrackets => 0xDD,
            OemPipe => 0xDC,
            OemQuotes => 0xDE,
            VolumeUp => 0xAF,
            VolumeDown => 0xAE,
            VolumeMute => 0xAD,
            MediaNextTrack => 0xB0,
            MediaPreviousTrack => 0xB1,
            MediaStop => 0xB2,
            MediaPlayPause => 0xB3,
            LaunchMail => 0xB4,
            LaunchApp1 => 0xB6,
            LaunchApp2 => 0xB7,
            BrowserBack => 0xA6,
            BrowserForward => 0xA7,
            BrowserStop => 0xA8,
            BrowserRefresh => 0xA9,
            BrowserFavorites => 0xAA,
            BrowserHome => 0xAB,
            BrowserSearch => 0xAC,
            Sleep => 0x5F,
            Zoom => 0xFB,
        }
    }

    /// Whether the VK needs the EXTENDEDKEY flag (mirrors
    /// `SendInputKeyPresser.IsExtendedKey`).
    pub fn is_extended(self) -> bool {
        use Key::*;
        matches!(
            self,
            Left | Up
                | Right
                | Down
                | Home
                | End
                | PageUp
                | PageDown
                | Insert
                | Delete
                | PrintScreen
                | LWin
                | RWin
                | Apps
                | RControl
                | RMenu
                | VolumeUp
                | VolumeDown
                | VolumeMute
                | MediaNextTrack
                | MediaPreviousTrack
                | MediaStop
                | MediaPlayPause
                | BrowserBack
                | BrowserForward
                | BrowserStop
                | BrowserRefresh
                | BrowserSearch
                | BrowserFavorites
                | BrowserHome
                | LaunchMail
                | LaunchApp1
                | LaunchApp2
                | Sleep
                | Zoom
                | Pause
        )
    }

    #[allow(dead_code)] // used by the virtual-keyboard / chatpad layers
    pub fn is_modifier(self) -> bool {
        use Key::*;
        matches!(
            self,
            LShift | RShift | LControl | RControl | LMenu | RMenu | LWin | RWin
        )
    }
}

/// How many times each VK was injected down and not yet released.
///
/// This is process-global and lock-free on purpose: the panic hook and the
/// input watchdog must be able to release exactly the keys we injected even
/// while the engine lock is held or poisoned. A release build aborts right
/// after the panic hook, so the engine's own bookkeeping is not reachable.
/// Counts (not a bitmask) keep a one-shot tap from clearing a key another
/// binding is still holding.
static KEY_EPOCH: AtomicU64 = AtomicU64::new(0);
static CLEANING_KEYS: AtomicBool = AtomicBool::new(false);
static KEY_DISPATCH: Mutex<()> = Mutex::new(());
thread_local! { static DISPATCH_ON_THIS_THREAD: Cell<bool> = const { Cell::new(false) }; }
static HELD_VKS: [AtomicU32; 256] = [const { AtomicU32::new(0) }; 256];
// A failed OS key-up is not a logical holder: otherwise a later down/up pair
// only increments and decrements a ghost reference forever.
static PENDING_KEY_UP: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];
// Failed Unicode KEYUPs are not ordinary VKs (wVk == 0), and must be tracked
// by UTF-16 scan unit. Store only the minimum outstanding units in memory;
// never log their contents because the virtual keyboard may type secrets.
static PENDING_UNICODE_UPS: Mutex<Vec<u16>> = Mutex::new(Vec::new());

/// Serialize a *complete* desktop shortcut or Unicode batch against every
/// other KeyPresser. Nested per-key calls on the same thread may reuse the
/// transaction; concurrent threads must wait until its final release.
/// The thread-local marker is reset even if the closure unwinds.
pub(crate) fn with_key_dispatch<R>(operation: impl FnOnce() -> R) -> R {
    if DISPATCH_ON_THIS_THREAD.with(Cell::get) {
        return operation();
    }
    let _guard = KEY_DISPATCH.lock().unwrap_or_else(|e| e.into_inner());
    struct DispatchMarker;
    impl Drop for DispatchMarker {
        fn drop(&mut self) {
            DISPATCH_ON_THIS_THREAD.with(|active| active.set(false));
        }
    }
    DISPATCH_ON_THIS_THREAD.with(|active| active.set(true));
    let _marker = DispatchMarker;
    operation()
}

fn unicode_up_input(unit: u16) -> w32::INPUT {
    w32::key_input(0, unit, w32::KEYEVENTF_UNICODE | w32::KEYEVENTF_KEYUP)
}

/// Requires KEY_DISPATCH. Do not permit any new Unicode DOWN while a prior
/// accepted Unicode DOWN still has a rejected compensating UP.
fn retry_pending_unicode_locked() -> bool {
    let mut pending = PENDING_UNICODE_UPS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    while let Some(&unit) = pending.last() {
        if w32::send_inputs(&[unicode_up_input(unit)]) != 1 {
            return false;
        }
        pending.pop();
    }
    true
}

#[cfg(test)]
fn mark_held(vk: u16) {
    if let Some(slot) = HELD_VKS.get(vk as usize) {
        slot.fetch_add(1, Ordering::SeqCst);
    }
}

fn mark_released(vk: u16) {
    if let Some(slot) = HELD_VKS.get(vk as usize) {
        let _ = slot.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1));
    }
}

/// Send a key-up for every key this process injected and never released.
///
/// Never blocks, so it is safe from a panic hook or another thread. Each count
/// is drained with a swap; a key-up for an already-up key is harmless.
pub fn release_held_keys() {
    if CLEANING_KEYS.swap(true, Ordering::SeqCst) {
        return;
    }
    // Normal cleanup can serialize against in-flight key injection. If this
    // is a panic in the thread already holding the dispatcher, try_lock
    // avoids deadlocking the panic hook and the epoch still invalidates the
    // interrupted owner's bookkeeping.
    let _dispatch = KEY_DISPATCH.try_lock().ok();
    KEY_EPOCH.fetch_add(1, Ordering::SeqCst);
    for (vk, slot) in HELD_VKS.iter().enumerate() {
        let pending = &PENDING_KEY_UP[vk];
        if slot.load(Ordering::SeqCst) != 0 || pending.load(Ordering::SeqCst) {
            if let Some(key) = key_from_vk(vk as u16) {
                if send_key_up(key) {
                    slot.store(0, Ordering::SeqCst);
                    pending.store(false, Ordering::SeqCst);
                } else {
                    slot.store(0, Ordering::SeqCst);
                    pending.store(true, Ordering::SeqCst);
                }
            }
        }
    }
    // If this cleanup raced with a live Unicode transaction, that owner
    // handles its own partial batch on return. Never emit a premature UP.
    if _dispatch.is_some() {
        let _ = retry_pending_unicode_locked();
    }
    CLEANING_KEYS.store(false, Ordering::SeqCst);
}

/// Periodic low-cost retry for key-up events that Windows rejected while an
/// elevated or protected desktop had focus. Never releases an active owner.
pub fn retry_pending_key_releases() {
    let _dispatch = match KEY_DISPATCH.try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::Poisoned(poison)) => poison.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return,
    };
    if CLEANING_KEYS.load(Ordering::SeqCst) {
        return;
    }
    for (vk, pending) in PENDING_KEY_UP.iter().enumerate() {
        if pending.load(Ordering::SeqCst)
            && HELD_VKS[vk].load(Ordering::SeqCst) == 0
            && key_from_vk(vk as u16).is_some_and(send_key_up)
        {
            pending.store(false, Ordering::SeqCst);
        }
    }
    let _ = retry_pending_unicode_locked();
}

fn key_down_input(key: Key) -> w32::INPUT {
    let flags = if key.is_extended() {
        w32::KEYEVENTF_EXTENDEDKEY
    } else {
        0
    };
    w32::key_input(key.vk(), w32::map_vk_to_scancode(key.vk()), flags)
}

fn send_key_up(key: Key) -> bool {
    let vk = key.vk();
    let mut flags = w32::KEYEVENTF_KEYUP;
    if key.is_extended() {
        flags |= w32::KEYEVENTF_EXTENDEDKEY;
    }
    w32::send_inputs(&[w32::key_input(vk, w32::map_vk_to_scancode(vk), flags)]) == 1
}

/// Requires KEY_DISPATCH to be held in production. Record ownership only for
/// successfully injected events; keep the last owner if Windows rejects UP.
fn apply_key_transition(
    slot: &AtomicU32,
    pending: &AtomicBool,
    up: bool,
    mut inject: impl FnMut(bool) -> bool,
) -> bool {
    if up {
        match slot.load(Ordering::SeqCst) {
            0 => true,
            1 => {
                let delivered = inject(true);
                let _ = slot.compare_exchange(1, 0, Ordering::SeqCst, Ordering::SeqCst);
                pending.store(!delivered, Ordering::SeqCst);
                delivered
            }
            _ => {
                // Emergency cleanup may clear the slot while a caller holds
                // the dispatch lock; never underflow to u32::MAX.
                let _ = slot.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                    n.checked_sub(1).filter(|&remaining| remaining > 0)
                });
                true
            }
        }
    } else if slot.load(Ordering::SeqCst) == 0 {
        if pending.load(Ordering::SeqCst) {
            if !inject(true) {
                return false;
            }
            pending.store(false, Ordering::SeqCst);
        }
        if inject(false) {
            slot.store(1, Ordering::SeqCst);
            true
        } else {
            false
        }
    } else {
        let _ = slot.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
            (n != 0).then_some(n.saturating_add(1))
        });
        true
    }
}

/// Tracks how many bindings currently hold each virtual key down, so a release
/// only fires when the last holder lets go (mirrors `isPressed` in
/// `ButtonKeyBinding`, but reference-counted). Without the count, two bindings
/// on the same key — e.g. `LT` and a `Ctrl+…` combo — would release it while
/// the other is still held.
pub struct KeyPresser {
    epoch: u64,
    down: HashMap<u16, u32>,
}

/// Record one more holder of `vk`. Returns `true` when this is the first, i.e.
/// the key must actually be sent down.
fn count_press(down: &mut HashMap<u16, u32>, vk: u16) -> bool {
    let count = down.entry(vk).or_insert(0);
    *count += 1;
    *count == 1
}

/// Drop one holder of `vk`. Returns `true` when the last holder left, i.e. the
/// key must actually be sent up. An unknown or already-released key returns
/// `false`, so defensive releases are harmless.
fn count_release(down: &mut HashMap<u16, u32>, vk: u16) -> bool {
    let Some(count) = down.get_mut(&vk) else {
        return false;
    };
    *count = count.saturating_sub(1);
    if *count > 0 {
        return false;
    }
    down.remove(&vk);
    true
}

impl KeyPresser {
    pub fn new() -> Self {
        KeyPresser {
            epoch: KEY_EPOCH.load(Ordering::SeqCst),
            down: HashMap::new(),
        }
    }

    fn synchronize_epoch(&mut self) {
        let epoch = KEY_EPOCH.load(Ordering::SeqCst);
        if self.epoch != epoch {
            self.down.clear();
            self.epoch = epoch;
        }
    }

    fn send_key(&self, key: Key, up: bool) -> bool {
        // Serialize the ownership transition and its OS event across pressers.
        // Emergency cleanup still drains the atomics without taking this lock.
        with_key_dispatch(|| {
            if CLEANING_KEYS.load(Ordering::SeqCst)
                || self.epoch != KEY_EPOCH.load(Ordering::SeqCst)
            {
                return false;
            }
            // An accepted Unicode DOWN whose UP was rejected must be
            // released before any fresh VK DOWN may change the target state.
            // Existing VK owners can always release their keys.
            if !up && !retry_pending_unicode_locked() {
                return false;
            }
            let slot = &HELD_VKS[key.vk() as usize];
            let pending = &PENDING_KEY_UP[key.vk() as usize];
            let delivered = apply_key_transition(slot, pending, up, |up| {
                if up {
                    send_key_up(key)
                } else {
                    w32::send_inputs(&[key_down_input(key)]) == 1
                }
            });
            if self.epoch != KEY_EPOCH.load(Ordering::SeqCst) {
                // Emergency cleanup may have run before this in-flight DOWN was
                // accepted. The old presser no longer owns the key even when its
                // compensating UP is refused: retire the ghost reference and let
                // the normal pending-UP retry finish the native release.
                let released = send_key_up(key);
                slot.store(0, Ordering::SeqCst);
                pending.store(!released, Ordering::SeqCst);
            }
            delivered
        })
    }

    /// A one-shot chord terminal requires an actual native DOWN edge. If
    /// another presser still holds it, sharing ownership would silently turn
    /// the shortcut into a no-op, so refuse before emitting any modifiers.
    pub(crate) fn can_press_chord_terminal(&mut self, key: Key) -> bool {
        self.synchronize_epoch();
        !self.down.contains_key(&key.vk())
            && HELD_VKS[key.vk() as usize].load(Ordering::SeqCst) == 0
    }

    /// On successful logical acquisition, distinguish a native DOWN edge
    /// from a shared reference. This gives chord rollback an exact answer as
    /// to whether Windows might have observed a partial shortcut.
    pub(crate) fn try_down_with_edge(&mut self, key: Key) -> Option<bool> {
        with_key_dispatch(|| {
            self.synchronize_epoch();
            let native_edge = !self.down.contains_key(&key.vk())
                && HELD_VKS[key.vk() as usize].load(Ordering::SeqCst) == 0;
            self.try_down(key).then_some(native_edge)
        })
    }

    /// Legacy convenience wrapper used by the virtual keyboard's existing
    /// direct key paths. Engine composite actions use acknowledged delivery.
    #[cfg_attr(not(feature = "gui"), allow(dead_code))]
    pub fn down(&mut self, key: Key) {
        let _ = self.try_down(key);
    }

    /// Return whether the key-down is logically owned by this presser.
    ///
    /// A rejected SendInput must not become a successful binding press in
    /// the engine: it should be retried on the next controller sample instead
    /// of silently swallowing the action until the button is released.
    pub fn try_down(&mut self, key: Key) -> bool {
        self.synchronize_epoch();
        if CLEANING_KEYS.load(Ordering::SeqCst) {
            return false;
        }
        let starting_epoch = self.epoch;
        if count_press(&mut self.down, key.vk()) && !self.send_key(key, false) {
            count_release(&mut self.down, key.vk());
            return false;
        }
        if KEY_EPOCH.load(Ordering::SeqCst) != starting_epoch {
            // A watchdog or panic cleanup invalidated the ownership while
            // this press was in flight. The next poll will retry it.
            self.synchronize_epoch();
            return false;
        }
        if CLEANING_KEYS.load(Ordering::SeqCst) {
            // Cleanup has started but may not have advanced its epoch yet.
            // Roll back this local claim rather than leaving a phantom owner.
            count_release(&mut self.down, key.vk());
            return false;
        }
        true
    }

    pub fn up(&mut self, key: Key) {
        self.synchronize_epoch();
        if count_release(&mut self.down, key.vk()) {
            self.send_key(key, true);
        }
    }

    /// A single tap (down then up) — used for combos' final key and for
    /// one-shot commands.
    #[allow(dead_code)] // used by the virtual-keyboard / chatpad layers
    pub fn tap(&mut self, key: Key) {
        self.tap_repeated(key, 1);
    }

    /// Tap `key` `count` times in one `SendInput` batch.
    ///
    /// Erasing a whole word one `SendInput` per character floods the input
    /// queue and makes the target application process a burst of separate
    /// presses. A single down/up pair per character in one batch is
    /// indistinguishable to the target and much cheaper.
    #[cfg_attr(not(feature = "gui"), allow(dead_code))] // the overlay is the only caller
    pub fn tap_repeated(&mut self, key: Key, count: usize) {
        self.synchronize_epoch();
        if count == 0 {
            return;
        }
        with_key_dispatch(|| self.tap_repeated_locked(key, count));
    }

    fn tap_repeated_locked(&mut self, key: Key, count: usize) {
        if CLEANING_KEYS.load(Ordering::SeqCst) || count == 0 || !retry_pending_unicode_locked() {
            return;
        }
        let epoch = KEY_EPOCH.load(Ordering::SeqCst);
        let held = HELD_VKS[key.vk() as usize].load(Ordering::SeqCst) != 0;
        // This batch path bypasses try_down; it must still honor an earlier
        // rejected compensating UP before it can emit a fresh DOWN.
        let pending = &PENDING_KEY_UP[key.vk() as usize];
        if !held && pending.load(Ordering::SeqCst) {
            if !send_key_up(key) {
                return;
            }
            pending.store(false, Ordering::SeqCst);
        }
        // Repeated KEYDOWN is the native auto-repeat signal. An UP would let
        // go of a key another binding or another presser still owns.
        let down = key_down_input(key);
        let mut inputs = Vec::with_capacity(count.saturating_mul(2));
        for _ in 0..count {
            inputs.push(down);
            if !held {
                let mut up = down;
                unsafe {
                    up.u.ki.dwFlags |= w32::KEYEVENTF_KEYUP;
                }
                inputs.push(up);
            }
        }
        let sent = w32::send_inputs(&inputs);
        // A partially accepted batch must not leave its final down held.
        // A watchdog may also have invalidated a held key while its repeat
        // was being injected. In either case a rejected compensating UP must
        // be retried; it is no longer represented by a logical key owner.
        let interrupted = epoch != KEY_EPOCH.load(Ordering::SeqCst);
        let unmatched_down = if held {
            sent > 0 && interrupted
        } else {
            sent > 0 && sent % 2 == 1
        };
        if unmatched_down {
            let released = send_key_up(key);
            if !released {
                PENDING_KEY_UP[key.vk() as usize].store(true, Ordering::SeqCst);
            }
        }
    }

    /// Windows represents auto-repeat as another key-down without a release.
    pub fn repeat_tick(&mut self, key: Key) {
        self.synchronize_epoch();
        with_key_dispatch(|| self.repeat_tick_locked(key));
    }

    fn repeat_tick_locked(&mut self, key: Key) {
        if CLEANING_KEYS.load(Ordering::SeqCst) || !retry_pending_unicode_locked() {
            return;
        }
        let epoch = KEY_EPOCH.load(Ordering::SeqCst);
        if self.down.contains_key(&key.vk())
            && HELD_VKS[key.vk() as usize].load(Ordering::SeqCst) != 0
        {
            let sent = w32::send_inputs(&[key_down_input(key)]);
            if sent == 1 && epoch != KEY_EPOCH.load(Ordering::SeqCst) {
                // The old ownership epoch vanished while this repeat was in
                // flight. Its accepted DOWN needs an independent release.
                if !send_key_up(key) {
                    PENDING_KEY_UP[key.vk() as usize].store(true, Ordering::SeqCst);
                }
            }
        }
    }

    /// Inject a single character via `KEYEVENTF_UNICODE` (layout-independent).
    /// Used by the on-screen virtual keyboard for letters, digits, punctuation
    /// and non-Latin scripts such as Arabic.
    #[allow(dead_code)]
    pub fn send_char(&self, c: char) -> bool {
        let mut buf = [0u16; 2];
        let units = c.encode_utf16(&mut buf).len();
        self.send_unicode_units(&buf[..units])
    }

    /// Inject a string as one serialized SendInput batch (layout-independent
    /// Unicode). Partial acceptance cannot be undone, so never auto-retype
    /// the suffix: callers must decide if they want to retry explicitly.
    #[allow(dead_code)]
    pub fn send_str(&self, s: &str) -> bool {
        let wide: Vec<u16> = s.encode_utf16().collect();
        self.send_unicode_units(&wide)
    }

    /// Keep the Unicode scan unit private, even in error messages and logs.
    /// A partial SendInput batch ending in DOWN needs one matching UP;
    /// if Windows rejects that UP, the watchdog keeps retrying it.
    fn send_unicode_units(&self, wide: &[u16]) -> bool {
        if wide.is_empty() {
            return true;
        }
        with_key_dispatch(|| {
            if CLEANING_KEYS.load(Ordering::SeqCst) || !retry_pending_unicode_locked() {
                return false;
            }
            let mut inputs = Vec::with_capacity(wide.len() * 2);
            for &u in wide {
                inputs.push(w32::key_input(0, u, w32::KEYEVENTF_UNICODE));
                inputs.push(unicode_up_input(u));
            }
            let sent = w32::send_inputs(&inputs) as usize;
            if sent % 2 == 1 {
                let unfinished_unit = wide[sent / 2];
                if w32::send_inputs(&[unicode_up_input(unfinished_unit)]) != 1 {
                    PENDING_UNICODE_UPS
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push(unfinished_unit);
                }
            }
            if sent != inputs.len() {
                // Deliberately do not print the actual character(s). Text
                // entered here may include passwords or other secrets.
                crate::platform::log_debug("[keys] Unicode batch partially accepted or rejected");
            }
            sent == inputs.len()
        })
    }

    /// Release everything we are holding (used on disconnect / disable).
    pub fn release_all(&mut self) {
        self.synchronize_epoch();
        let held: Vec<u16> = self.down.keys().copied().collect();
        for vk in held {
            if let Some(key) = key_from_vk(vk) {
                self.send_key(key, true);
            } else {
                mark_released(vk);
            }
        }
        self.down.clear();
    }
}

impl Drop for KeyPresser {
    fn drop(&mut self) {
        self.release_all();
    }
}

fn key_from_vk(vk: u16) -> Option<Key> {
    // Small reverse lookup for release_all.
    use Key::*;
    const ALL: &[Key] = &[
        A,
        B,
        C,
        D,
        E,
        F,
        G,
        H,
        I,
        J,
        K,
        L,
        M,
        N,
        O,
        P,
        Q,
        R,
        S,
        T,
        U,
        V,
        W,
        X,
        Y,
        Z,
        D0,
        D1,
        D2,
        D3,
        D4,
        D5,
        D6,
        D7,
        D8,
        D9,
        F1,
        F2,
        F3,
        F4,
        F5,
        F6,
        F7,
        F8,
        F9,
        F10,
        F11,
        F12,
        Left,
        Right,
        Up,
        Down,
        Home,
        End,
        PageUp,
        PageDown,
        Insert,
        Delete,
        Enter,
        Escape,
        Space,
        Tab,
        Backspace,
        CapsLock,
        NumLock,
        ScrollLock,
        PrintScreen,
        Pause,
        LShift,
        RShift,
        LControl,
        RControl,
        LMenu,
        RMenu,
        LWin,
        RWin,
        Apps,
        OemPeriod,
        OemComma,
        OemMinus,
        OemPlus,
        OemSemicolon,
        OemQuestion,
        Oemtilde,
        OemOpenBrackets,
        OemCloseBrackets,
        OemPipe,
        OemQuotes,
        VolumeUp,
        VolumeDown,
        VolumeMute,
        MediaNextTrack,
        MediaPreviousTrack,
        MediaStop,
        MediaPlayPause,
        LaunchMail,
        LaunchApp1,
        LaunchApp2,
        BrowserBack,
        BrowserForward,
        BrowserStop,
        BrowserRefresh,
        BrowserSearch,
        BrowserFavorites,
        BrowserHome,
        Sleep,
        Zoom,
    ];
    ALL.iter().copied().find(|k| k.vk() == vk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejected_key_down_does_not_create_a_phantom_owner() {
        let slot = AtomicU32::new(0);
        let pending = AtomicBool::new(false);
        assert!(!apply_key_transition(&slot, &pending, false, |_| false));
        assert_eq!(slot.load(Ordering::SeqCst), 0);
        assert!(apply_key_transition(&slot, &pending, false, |_| true));
        assert_eq!(slot.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn failed_key_up_remains_releasable_and_shared_owners_are_preserved() {
        let slot = AtomicU32::new(0);
        let pending = AtomicBool::new(false);
        assert!(apply_key_transition(&slot, &pending, false, |_| true));
        assert!(apply_key_transition(&slot, &pending, false, |_| panic!(
            "no second physical DOWN"
        )));
        assert_eq!(slot.load(Ordering::SeqCst), 2);
        assert!(apply_key_transition(&slot, &pending, true, |_| panic!(
            "another owner holds the key"
        )));
        assert_eq!(slot.load(Ordering::SeqCst), 1);
        assert!(!apply_key_transition(&slot, &pending, true, |_| false));
        assert_eq!(slot.load(Ordering::SeqCst), 0);
        assert!(pending.load(Ordering::SeqCst));
        let mut events = Vec::new();
        assert!(apply_key_transition(&slot, &pending, false, |up| {
            events.push(up);
            true
        }));
        assert_eq!(
            events,
            vec![true, false],
            "retry stale UP before a fresh DOWN"
        );
        assert_eq!(slot.load(Ordering::SeqCst), 1);
        assert!(apply_key_transition(&slot, &pending, true, |_| true));
        assert_eq!(slot.load(Ordering::SeqCst), 0);
        assert!(!pending.load(Ordering::SeqCst));
    }

    #[test]
    fn a_shared_key_is_released_only_when_the_last_holder_lets_go() {
        let mut down = HashMap::new();
        let ctrl = Key::LControl.vk();

        // Two bindings hold Ctrl (e.g. LT and a Ctrl+… combo).
        assert!(count_press(&mut down, ctrl), "first press sends key down");
        assert!(!count_press(&mut down, ctrl), "second press is silent");

        // The first holder releases: Ctrl must stay down for the second.
        assert!(!count_release(&mut down, ctrl), "not the last holder yet");
        assert_eq!(down.get(&ctrl), Some(&1));

        // The last holder releases: the key finally goes up.
        assert!(count_release(&mut down, ctrl), "last holder sends key up");
        assert!(down.is_empty());
    }

    #[test]
    fn releasing_a_key_we_never_pressed_is_a_no_op() {
        let mut down = HashMap::new();
        assert!(!count_release(&mut down, Key::LControl.vk()));
        assert!(down.is_empty());
    }

    #[test]
    fn repeated_release_after_the_key_is_up_is_harmless() {
        let mut down = HashMap::new();
        let vk = Key::A.vk();
        assert!(count_press(&mut down, vk));
        assert!(count_release(&mut down, vk));
        assert!(!count_release(&mut down, vk));
    }

    #[test]
    fn the_held_key_registry_survives_without_the_engine() {
        // An unassigned VK, so no other test can touch this counter.
        let vk = 0xE8u16;
        let slot = &HELD_VKS[vk as usize];
        let before = slot.load(Ordering::SeqCst);

        mark_held(vk);
        mark_held(vk);
        assert_eq!(slot.load(Ordering::SeqCst), before + 2);

        mark_released(vk);
        assert_eq!(
            slot.load(Ordering::SeqCst),
            before + 1,
            "a tap must not clear a held key"
        );

        mark_released(vk);
        assert_eq!(slot.load(Ordering::SeqCst), before);

        mark_released(vk);
        assert_eq!(
            slot.load(Ordering::SeqCst),
            before,
            "release saturates at zero"
        );
    }
}

#[cfg(test)]
mod ownership_regressions {
    use super::*;
    #[test]
    fn tap_and_repeat_never_release_another_holder() {
        let mut held = KeyPresser::new();
        let mut tap = KeyPresser::new();
        w32::take_test_key_events();
        held.down(Key::A);
        w32::take_test_key_events();
        tap.tap(Key::A);
        tap.tap_repeated(Key::A, 3);
        held.repeat_tick(Key::A);
        let events = w32::take_test_key_events();
        assert_eq!(events.len(), 5);
        assert!(events
            .iter()
            .all(|&(vk, flags)| vk == Key::A.vk() && flags & w32::KEYEVENTF_KEYUP == 0));
        held.up(Key::A);
        assert_ne!(
            w32::take_test_key_events().last().unwrap().1 & w32::KEYEVENTF_KEYUP,
            0
        );
    }
    #[test]
    fn separate_pressers_share_modifiers_and_drop_only_their_ownership() {
        let (mut a, mut b) = (KeyPresser::new(), KeyPresser::new());
        w32::take_test_key_events();
        a.down(Key::LControl);
        b.down(Key::LControl);
        w32::take_test_key_events();
        drop(b);
        assert!(w32::take_test_key_events().is_empty());
        a.up(Key::LControl);
        let events = w32::take_test_key_events();
        assert_eq!(events.len(), 1);
        assert_ne!(events[0].1 & w32::KEYEVENTF_KEYUP, 0);
    }
}

#[cfg(test)]
mod cleanup_epoch_regressions {
    use super::*;
    #[test]
    fn watchdog_cleanup_invalidates_stale_owners_without_releasing_new_owners() {
        let mut old = KeyPresser::new();
        let mut new = KeyPresser::new();
        old.down(Key::A);
        release_held_keys();
        w32::take_test_key_events();
        new.down(Key::A);
        w32::take_test_key_events();
        old.up(Key::A);
        assert!(w32::take_test_key_events().is_empty());
        new.up(Key::A);
        let events = w32::take_test_key_events();
        assert_eq!(events.len(), 1);
        assert_ne!(events[0].1 & w32::KEYEVENTF_KEYUP, 0);
    }
}

#[cfg(test)]
mod repeated_tap_recovery_regressions {
    use super::*;

    #[test]
    fn rejected_compensation_after_partial_tap_is_retried() {
        let mut presser = KeyPresser::new();
        w32::take_test_key_events();
        {
            // The batch accepts only its initial DOWN; the immediate
            // compensation is also rejected by Windows.
            let _reject = w32::test_send_input_results(&[1, 0]);
            presser.tap_repeated(Key::Backspace, 3);
            assert_eq!(w32::take_test_key_events(), [(Key::Backspace.vk(), 0)]);
        }
        retry_pending_key_releases();
        assert_eq!(
            w32::take_test_key_events(),
            [(Key::Backspace.vk(), w32::KEYEVENTF_KEYUP)]
        );
    }

    #[test]
    fn tap_batch_must_clear_stale_up_before_new_down() {
        let mut presser = KeyPresser::new();
        w32::take_test_key_events();
        {
            let _reject = w32::test_send_input_results(&[1, 0]);
            presser.tap_repeated(Key::Delete, 2);
        }
        w32::take_test_key_events();
        {
            // The pending UP is refused again. A new tap batch must stop
            // before emitting any of its fresh DOWN events.
            let _reject = w32::test_send_input_results(&[0]);
            presser.tap_repeated(Key::Delete, 2);
            assert!(w32::take_test_key_events().is_empty());
        }
        presser.tap_repeated(Key::Delete, 1);
        let events = w32::take_test_key_events();
        assert_eq!(events.len(), 3);
        assert!(events.iter().all(|&(vk, _)| vk == Key::Delete.vk()));
        assert_ne!(events[0].1 & w32::KEYEVENTF_KEYUP, 0);
        assert_eq!(events[1].1 & w32::KEYEVENTF_KEYUP, 0);
        assert_ne!(events[2].1 & w32::KEYEVENTF_KEYUP, 0);
    }
}

#[cfg(test)]
mod unicode_delivery_regressions {
    use super::*;

    #[test]
    fn partially_accepted_arabic_text_compensates_the_unmatched_down() {
        let presser = KeyPresser::new();
        w32::take_test_key_events();
        w32::take_test_unicode_events();
        let word = "سلام";
        let units: Vec<u16> = word.encode_utf16().collect();
        {
            // One complete Arabic code unit and the next unit's DOWN; its
            // UP never made it into the batch and must be emitted explicitly.
            let _partial = w32::test_send_input_results(&[3, 1]);
            presser.send_str(word);
        }
        let events = w32::take_test_unicode_events();
        assert_eq!(
            events,
            [
                (units[0], w32::KEYEVENTF_UNICODE),
                (units[0], w32::KEYEVENTF_UNICODE | w32::KEYEVENTF_KEYUP),
                (units[1], w32::KEYEVENTF_UNICODE),
                (units[1], w32::KEYEVENTF_UNICODE | w32::KEYEVENTF_KEYUP),
            ],
            "the accepted prefix must end with the exact UTF-16 unit's matching UP"
        );
        assert!(PENDING_UNICODE_UPS.lock().unwrap().is_empty());
    }

    #[test]
    fn refused_unicode_compensation_is_retried_before_more_text() {
        let presser = KeyPresser::new();
        w32::take_test_key_events();
        w32::take_test_unicode_events();
        {
            // First Arabic character DOWN accepted, immediate UP rejected.
            let _partial = w32::test_send_input_results(&[1, 0]);
            presser.send_char('م');
        }
        assert_eq!(
            PENDING_UNICODE_UPS.lock().unwrap().as_slice(),
            &['م' as u16]
        );
        assert_eq!(
            w32::take_test_unicode_events(),
            [('م' as u16, w32::KEYEVENTF_UNICODE)]
        );

        {
            // Refusing the stale UP must prevent any new Unicode DOWN.
            let _reject = w32::test_send_input_results(&[0]);
            presser.send_char('ن');
        }
        assert!(w32::take_test_unicode_events().is_empty());
        assert_eq!(
            PENDING_UNICODE_UPS.lock().unwrap().as_slice(),
            &['م' as u16]
        );

        retry_pending_key_releases();
        assert_eq!(
            w32::take_test_unicode_events(),
            [('م' as u16, w32::KEYEVENTF_UNICODE | w32::KEYEVENTF_KEYUP)]
        );
        assert!(PENDING_UNICODE_UPS.lock().unwrap().is_empty());

        presser.send_char('ن');
        assert_eq!(
            w32::take_test_unicode_events(),
            [
                ('ن' as u16, w32::KEYEVENTF_UNICODE),
                ('ن' as u16, w32::KEYEVENTF_UNICODE | w32::KEYEVENTF_KEYUP),
            ]
        );
    }

    #[test]
    fn supplementary_unicode_codepoint_uses_exact_surrogate_for_compensation() {
        let presser = KeyPresser::new();
        w32::take_test_unicode_events();
        let high_surrogate = '😀'.encode_utf16(&mut [0; 2])[0];
        {
            let _partial = w32::test_send_input_results(&[1, 1]);
            presser.send_char('😀');
        }
        assert_eq!(
            w32::take_test_unicode_events(),
            [
                (high_surrogate, w32::KEYEVENTF_UNICODE),
                (
                    high_surrogate,
                    w32::KEYEVENTF_UNICODE | w32::KEYEVENTF_KEYUP
                ),
            ]
        );
        assert!(PENDING_UNICODE_UPS.lock().unwrap().is_empty());
    }

    #[test]
    fn stale_unicode_down_blocks_new_shortcuts_until_matching_up_succeeds() {
        let presser = KeyPresser::new();
        let mut shortcut = KeyPresser::new();
        w32::take_test_key_events();
        w32::take_test_unicode_events();
        {
            let _partial = w32::test_send_input_results(&[1, 0]);
            assert!(!presser.send_char('ع'));
        }
        w32::take_test_key_events();
        w32::take_test_unicode_events();
        {
            let _blocked = w32::test_send_input_results(&[0]);
            assert!(
                !shortcut.try_down(Key::C),
                "a pending Unicode UP blocks fresh native key strokes"
            );
        }
        assert!(w32::take_test_key_events().is_empty());
        retry_pending_key_releases();
        assert_eq!(
            w32::take_test_unicode_events(),
            [('ع' as u16, w32::KEYEVENTF_UNICODE | w32::KEYEVENTF_KEYUP)]
        );
        w32::take_test_key_events();
        assert!(shortcut.try_down(Key::C));
        shortcut.up(Key::C);
        assert_eq!(
            w32::take_test_key_events(),
            [(Key::C.vk(), 0), (Key::C.vk(), w32::KEYEVENTF_KEYUP),]
        );
    }
}
