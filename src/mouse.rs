//! Mouse injection via `SendInput` (mirrors `SendInputMouseMover` /
//! `SendInputMouseClicker`).

use crate::win32 as w32;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, TryLockError};

// Remember only mouse buttons injected by this process. GetAsyncKeyState
// cannot distinguish an injected click from a user's physical mouse button;
// releasing every button that happens to be down would interrupt real input.
static HELD_BUTTONS: Mutex<MouseButtonOwners> = Mutex::new(MouseButtonOwners::new());
// Panic hooks cannot safely wait for a mutex held by the panicking thread.
// Keep a conservative mirror so emergency cleanup can send UP without
// waiting. An in-flight DOWN observes the epoch change and compensates.
static HELD_SHADOW: [AtomicBool; 5] = [const { AtomicBool::new(false) }; 5];
static BUTTON_EPOCH: AtomicU64 = AtomicU64::new(0);
static CLEANING_BUTTONS: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    X1,
    X2,
}

fn button_index(btn: MouseButton) -> usize {
    match btn {
        MouseButton::Left => 0,
        MouseButton::Right => 1,
        MouseButton::Middle => 2,
        MouseButton::X1 => 3,
        MouseButton::X2 => 4,
    }
}

fn button_for_index(index: usize) -> MouseButton {
    match index {
        0 => MouseButton::Left,
        1 => MouseButton::Right,
        2 => MouseButton::Middle,
        3 => MouseButton::X1,
        _ => MouseButton::X2,
    }
}

#[derive(Debug)]
struct MouseButtonOwners {
    count: [u32; 5],
    pending_up: [bool; 5],
    epoch: u64,
}

impl MouseButtonOwners {
    const fn new() -> Self {
        Self {
            count: [0; 5],
            pending_up: [false; 5],
            epoch: 0,
        }
    }

    fn reconcile_epoch(&mut self, current: u64, still_down: [bool; 5]) {
        if self.epoch != current {
            // This includes cleanup between a caller's final epoch check and
            // mutex unlock. Never treat an old logical owner as a new one.
            self.count = [0; 5];
            self.pending_up = still_down;
            self.epoch = current;
        }
    }

    fn down(
        &mut self,
        button: MouseButton,
        mut inject: impl FnMut(MouseButton, bool) -> bool,
    ) -> bool {
        let index = button_index(button);
        let owners = &mut self.count[index];
        if *owners > 0 {
            *owners = owners.saturating_add(1);
            true
        } else {
            if self.pending_up[index] {
                // Never reuse a stale OS DOWN as a fresh click. Releasing it
                // successfully first guarantees a distinct next DOWN edge.
                if !inject(button, true) {
                    return false;
                }
                self.pending_up[index] = false;
            }
            if inject(button, false) {
                *owners = 1;
                true
            } else {
                false
            }
        }
    }

    /// A click needs a fresh OS DOWN edge. A reference borrowed from an
    /// existing drag owner would be balanced without generating a click.
    fn down_unshared(
        &mut self,
        button: MouseButton,
        inject: impl FnMut(MouseButton, bool) -> bool,
    ) -> bool {
        if self.count[button_index(button)] != 0 {
            return false;
        }
        self.down(button, inject)
    }

    fn up(&mut self, button: MouseButton, mut inject: impl FnMut(MouseButton, bool) -> bool) {
        let index = button_index(button);
        let owners = &mut self.count[index];
        match *owners {
            0 => {}
            1 => {
                // The logical owner released even when Windows rejected its
                // UP. Remember the pending OS cleanup separately, or later
                // presses will only increase an abandoned reference count.
                self.pending_up[index] = !inject(button, true);
                *owners = 0;
            }
            _ => *owners -= 1,
        }
    }

    fn release_all(&mut self, mut inject: impl FnMut(MouseButton, bool) -> bool) {
        for (index, owners) in self.count.iter_mut().enumerate() {
            if (*owners != 0 || self.pending_up[index]) && inject(button_for_index(index), true) {
                *owners = 0;
                self.pending_up[index] = false;
            } else if *owners != 0 {
                *owners = 0;
                self.pending_up[index] = true;
            }
        }
    }

    fn retry_pending(&mut self, mut inject: impl FnMut(MouseButton, bool) -> bool) {
        for index in 0..self.pending_up.len() {
            if self.pending_up[index]
                && self.count[index] == 0
                && inject(button_for_index(index), true)
            {
                self.pending_up[index] = false;
            }
        }
    }
}

fn inject_button(button: MouseButton, up: bool) -> bool {
    let (flags, data) = button_flags(button, up);
    let delivered = w32::send_inputs(&[w32::mouse_input(0, 0, data, flags)]) == 1;
    if delivered {
        HELD_SHADOW[button_index(button)].store(!up, Ordering::SeqCst);
    }
    delivered
}

/// Emergency release used by the input watchdog and panic hook. Never probes
/// or releases buttons owned by the physical mouse.
pub fn release_injected_buttons() {
    if CLEANING_BUTTONS.swap(true, Ordering::SeqCst) {
        return;
    }
    let current = BUTTON_EPOCH.fetch_add(1, Ordering::SeqCst) + 1;
    match HELD_BUTTONS.try_lock() {
        Ok(mut owners) => {
            owners.release_all(inject_button);
            owners.epoch = current;
        }
        Err(TryLockError::Poisoned(poison)) => {
            let mut owners = poison.into_inner();
            owners.release_all(inject_button);
            owners.epoch = current;
        }
        Err(TryLockError::WouldBlock) => {
            // A panic can occur while this very thread holds HELD_BUTTONS.
            // Never deadlock the panic hook. A successful in-flight DOWN
            // sees the epoch transition and issues another UP afterwards.
            for (i, shadow) in HELD_SHADOW.iter().enumerate() {
                if shadow.load(Ordering::SeqCst) {
                    inject_button(button_for_index(i), true);
                }
            }
        }
    }
    CLEANING_BUTTONS.store(false, Ordering::SeqCst);
}

/// Retry only rejected UP events after Windows allows normal input again.
pub fn retry_pending_button_releases() {
    if CLEANING_BUTTONS.load(Ordering::SeqCst) {
        return;
    }
    let mut owners = match HELD_BUTTONS.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(poison)) => poison.into_inner(),
        Err(TryLockError::WouldBlock) => return,
    };
    owners.reconcile_epoch(
        BUTTON_EPOCH.load(Ordering::SeqCst),
        std::array::from_fn(|i| HELD_SHADOW[i].load(Ordering::SeqCst)),
    );
    owners.retry_pending(inject_button);
}
pub fn move_relative(dx: i32, dy: i32) {
    if dx == 0 && dy == 0 {
        return;
    }
    let sent = w32::send_inputs(&[w32::mouse_input(dx, dy, 0, w32::MOUSEEVENTF_MOVE)]);
    if sent == 0 {
        // Fallback: If SendInput was blocked by UIPI (e.g. elevated window focused),
        // displace cursor directly via SetCursorPos so mouse control is never lost!
        if let Some((cx, cy)) = w32::get_cursor_pos() {
            w32::set_cursor_pos(cx + dx, cy + dy);
        }
    }
}

/// Vertical wheel scroll. `ticks` is passed straight through as `mouseData`,
/// exactly like the original `MouseMove(0, 0, ticks, absolute: false)`.
pub fn scroll_vertical(ticks: i32) {
    if ticks == 0 {
        return;
    }
    w32::send_inputs(&[w32::mouse_input(0, 0, ticks as u32, w32::MOUSEEVENTF_WHEEL)]);
}

/// Horizontal wheel scroll. The reference profile drives horizontal scroll from
/// the right stick's X axis, which needs `MOUSEEVENTF_HWHEEL`; positive values
/// scroll right, matching Windows' default direction.
pub fn scroll_horizontal(ticks: i32) {
    if ticks == 0 {
        return;
    }
    w32::send_inputs(&[w32::mouse_input(
        0,
        0,
        ticks as u32,
        w32::MOUSEEVENTF_HWHEEL,
    )]);
}

fn button_flags(btn: MouseButton, up: bool) -> (u32, u32) {
    match (btn, up) {
        (MouseButton::Left, false) => (w32::MOUSEEVENTF_LEFTDOWN, 0),
        (MouseButton::Left, true) => (w32::MOUSEEVENTF_LEFTUP, 0),
        (MouseButton::Right, false) => (w32::MOUSEEVENTF_RIGHTDOWN, 0),
        (MouseButton::Right, true) => (w32::MOUSEEVENTF_RIGHTUP, 0),
        (MouseButton::Middle, false) => (w32::MOUSEEVENTF_MIDDLEDOWN, 0),
        (MouseButton::Middle, true) => (w32::MOUSEEVENTF_MIDDLEUP, 0),
        (MouseButton::X1, false) => (w32::MOUSEEVENTF_XDOWN, w32::XBUTTON1),
        (MouseButton::X1, true) => (w32::MOUSEEVENTF_XUP, w32::XBUTTON1),
        (MouseButton::X2, false) => (w32::MOUSEEVENTF_XDOWN, w32::XBUTTON2),
        (MouseButton::X2, true) => (w32::MOUSEEVENTF_XUP, w32::XBUTTON2),
    }
}

/// True only when this press is owned by the app after a successful native
/// transition (or another app-owned press already holds the same button).
pub fn try_button_down(btn: MouseButton) -> bool {
    try_button_down_with_policy(btn, false)
}

/// Acquire a mouse-button press only if it will produce a new native DOWN.
/// Used by one-shot clicks; while another app binding is dragging, claiming
/// a shared reference would create no actual click edge.
pub fn try_button_down_unshared(btn: MouseButton) -> bool {
    try_button_down_with_policy(btn, true)
}

fn try_button_down_with_policy(btn: MouseButton, require_unshared: bool) -> bool {
    if CLEANING_BUTTONS.load(Ordering::SeqCst) {
        return false;
    }
    let epoch = BUTTON_EPOCH.load(Ordering::SeqCst);
    let mut owners = HELD_BUTTONS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let active_epoch = BUTTON_EPOCH.load(Ordering::SeqCst);
    owners.reconcile_epoch(
        active_epoch,
        std::array::from_fn(|i| HELD_SHADOW[i].load(Ordering::SeqCst)),
    );
    if CLEANING_BUTTONS.load(Ordering::SeqCst) || epoch != active_epoch {
        return false;
    }
    let sent = if require_unshared {
        owners.down_unshared(btn, inject_button)
    } else {
        owners.down(btn, inject_button)
    };
    let new_epoch = BUTTON_EPOCH.load(Ordering::SeqCst);
    if active_epoch != new_epoch {
        owners.release_all(inject_button);
        owners.reconcile_epoch(
            new_epoch,
            std::array::from_fn(|i| HELD_SHADOW[i].load(Ordering::SeqCst)),
        );
        return false;
    }
    sent
}

pub fn button_up(btn: MouseButton) {
    let epoch = BUTTON_EPOCH.load(Ordering::SeqCst);
    let mut owners = HELD_BUTTONS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let active_epoch = BUTTON_EPOCH.load(Ordering::SeqCst);
    owners.reconcile_epoch(
        active_epoch,
        std::array::from_fn(|i| HELD_SHADOW[i].load(Ordering::SeqCst)),
    );
    if epoch != active_epoch || CLEANING_BUTTONS.load(Ordering::SeqCst) {
        return;
    }
    owners.up(btn, inject_button);
    let new_epoch = BUTTON_EPOCH.load(Ordering::SeqCst);
    if active_epoch != new_epoch {
        owners.release_all(inject_button);
        owners.reconcile_epoch(
            new_epoch,
            std::array::from_fn(|i| HELD_SHADOW[i].load(Ordering::SeqCst)),
        );
    }
}

#[cfg(test)]
mod ownership_regressions {
    use super::*;

    #[test]
    fn separate_holders_do_not_release_each_others_mouse_button() {
        let mut state = MouseButtonOwners::new();
        let events = std::cell::RefCell::new(Vec::new());
        let mut send = |button, up| {
            events.borrow_mut().push((button, up));
            true
        };
        state.down(MouseButton::Left, &mut send);
        state.down(MouseButton::Left, &mut send);
        state.up(MouseButton::Left, &mut send);
        assert_eq!(*events.borrow(), vec![(MouseButton::Left, false)]);
        state.release_all(&mut send);
        assert_eq!(
            *events.borrow(),
            vec![(MouseButton::Left, false), (MouseButton::Left, true)]
        );
        state.up(MouseButton::Left, &mut send);
        assert_eq!(events.borrow().len(), 2);
    }

    #[test]
    fn one_shot_click_must_not_borrow_an_existing_drag_owner() {
        let mut state = MouseButtonOwners::new();
        let mut events = Vec::new();
        assert!(state.down(MouseButton::Left, |btn, up| {
            events.push((btn, up));
            true
        }));
        assert!(!state.down_unshared(MouseButton::Left, |_, _| {
            panic!("an already-held left button must not emit a click")
        }));
        state.up(MouseButton::Left, |btn, up| {
            events.push((btn, up));
            true
        });
        assert_eq!(
            events,
            vec![(MouseButton::Left, false), (MouseButton::Left, true)]
        );
        assert!(state.down_unshared(MouseButton::Left, |btn, up| {
            events.push((btn, up));
            true
        }));
        state.up(MouseButton::Left, |btn, up| {
            events.push((btn, up));
            true
        });
        assert_eq!(events.len(), 4);
    }

    #[test]
    fn blocked_down_does_not_claim_a_button() {
        let mut state = MouseButtonOwners::new();
        assert!(!state.down(MouseButton::Right, |_, _| false));
        assert_eq!(state.count[button_index(MouseButton::Right)], 0);
        let mut releases = 0;
        state.release_all(|_, _| {
            releases += 1;
            true
        });
        assert_eq!(releases, 0);
        assert!(
            state.down(MouseButton::Right, |btn, up| {
                assert_eq!(btn, MouseButton::Right);
                assert!(!up);
                true
            }),
            "the input core must be able to retry after an injection failure"
        );
        assert_eq!(state.count[button_index(MouseButton::Right)], 1);
        state.up(MouseButton::Right, |_, up| {
            assert!(up);
            true
        });
        assert_eq!(state.count[button_index(MouseButton::Right)], 0);
    }

    #[test]
    fn blocked_up_is_retained_until_successful_retry() {
        let mut state = MouseButtonOwners::new();
        state.down(MouseButton::X1, |_, _| true);
        state.up(MouseButton::X1, |_, _| false);
        assert_eq!(state.count[button_index(MouseButton::X1)], 0);
        assert!(state.pending_up[button_index(MouseButton::X1)]);
        state.release_all(|_, _| false);
        assert!(state.pending_up[button_index(MouseButton::X1)]);
        state.release_all(|button, up| {
            assert_eq!(button, MouseButton::X1);
            assert!(up);
            true
        });
        assert_eq!(state.count[button_index(MouseButton::X1)], 0);
        assert!(!state.pending_up[button_index(MouseButton::X1)]);
    }

    #[test]
    fn failed_release_does_not_poison_the_next_press() {
        let mut state = MouseButtonOwners::new();
        let mut events = Vec::new();
        state.down(MouseButton::Left, |button, up| {
            events.push((button, up));
            true
        });
        state.up(MouseButton::Left, |_, _| false);
        let mut attempts = 0;
        state.down(MouseButton::Left, |button, up| {
            attempts += 1;
            events.push((button, up));
            true
        });
        assert_eq!(attempts, 2, "retry UP and then send a fresh DOWN");
        state.up(MouseButton::Left, |button, up| {
            events.push((button, up));
            true
        });
        assert_eq!(state.count[0], 0);
        assert!(!state.pending_up[0]);
        assert_eq!(
            events,
            vec![
                (MouseButton::Left, false),
                (MouseButton::Left, true),
                (MouseButton::Left, false),
                (MouseButton::Left, true),
            ]
        );
    }

    #[test]
    fn pending_release_retries_without_touching_held_buttons() {
        let mut state = MouseButtonOwners::new();
        state.down(MouseButton::Left, |_, _| true);
        state.down(MouseButton::X2, |_, _| true);
        state.up(MouseButton::Left, |_, _| false);
        let mut events = Vec::new();
        state.retry_pending(|button, up| {
            events.push((button, up));
            true
        });
        assert_eq!(events, vec![(MouseButton::Left, true)]);
        assert_eq!(state.count[button_index(MouseButton::X2)], 1);
        assert!(!state.pending_up[button_index(MouseButton::Left)]);
    }

    #[test]
    fn watchdog_epoch_invalidates_stale_owners_even_after_final_check() {
        let mut state = MouseButtonOwners::new();
        state.down(MouseButton::Left, |_, _| true);
        assert_eq!(state.count[0], 1);
        // Emulate successful lock-free cleanup just after the old caller's
        // final epoch check, while that caller still owns the mutex.
        state.reconcile_epoch(1, [false; 5]);
        let mut fresh_downs = 0;
        state.down(MouseButton::Left, |_, up| {
            if !up {
                fresh_downs += 1;
            }
            true
        });
        assert_eq!(fresh_downs, 1);
        state.up(MouseButton::Left, |_, _| true);
        assert_eq!(state.count[0], 0);
    }

    #[test]
    fn failed_watchdog_release_is_retried_before_new_click() {
        let mut state = MouseButtonOwners::new();
        state.down(MouseButton::Left, |_, _| true);
        let mut still_down = [false; 5];
        still_down[0] = true;
        state.reconcile_epoch(1, still_down);
        let mut edges = Vec::new();
        state.down(MouseButton::Left, |_, up| {
            edges.push(up);
            true
        });
        assert_eq!(edges, vec![true, false]);
        assert_eq!(state.count[0], 1);
    }
}
