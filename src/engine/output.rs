//! Acknowledged, compensating output for composite desktop actions.
//!
//! Windows SendInput is not a database transaction: events already accepted
//! by the foreground application cannot be undone. This module guarantees
//! the narrower and essential invariant that Reverse Controller *releases*
//! every key/button it successfully claimed, including on partial failure
//! and Rust unwinding, and does not blindly retry partial shortcuts.

use crate::keys::{Key, KeyPresser};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Delivery {
    /// Nothing was accepted by the backend; the next physical poll may retry.
    Rejected,
    /// A prefix was accepted and has been compensated. Do not auto-retry:
    /// the target app might already have observed a side effect.
    Partial,
    /// Every requested press was accepted and its release attempted.
    Complete,
}

impl Delivery {
    pub fn should_consume_press(self) -> bool {
        self != Self::Rejected
    }
}

/// Tests can use a backend that rejects any chosen press without injecting
/// OS input. The live backend retains the existing reference-counted owner.
pub(super) trait ChordSink {
    /// A terminal key must generate its own native press, not borrow another
    /// presser's held key and accidentally swallow the shortcut.
    fn can_press_terminal(&mut self, _key: Key) -> bool {
        true
    }
    /// `Some(true)` = an OS DOWN edge was accepted, `Some(false)` = a logical
    /// reference was shared with another holder, `None` = rejected.
    fn press(&mut self, key: Key) -> Option<bool>;
    fn release(&mut self, key: Key);
}

impl ChordSink for KeyPresser {
    fn can_press_terminal(&mut self, key: Key) -> bool {
        self.can_press_chord_terminal(key)
    }

    fn press(&mut self, key: Key) -> Option<bool> {
        self.try_down_with_edge(key)
    }

    fn release(&mut self, key: Key) {
        self.up(key);
    }
}

struct ChordRollback<'a, S: ChordSink> {
    sink: &'a mut S,
    owned: Vec<Key>,
}

impl<S: ChordSink> Drop for ChordRollback<'_, S> {
    fn drop(&mut self) {
        // The last successful press is the first release. This runs whether
        // the chord completed, hit a rejected DOWN or unwound after a panic.
        for key in self.owned.drain(..).rev() {
            self.sink.release(key);
        }
    }
}

pub(super) fn deliver_chord<S: ChordSink>(sink: &mut S, keys: &[Key]) -> Delivery {
    // The entire chord, including its compensating UPs, is one serialized
    // dispatch transaction. Otherwise Unicode typing on the overlay thread
    // could land between Win DOWN and D DOWN on the controller thread.
    crate::keys::with_key_dispatch(|| deliver_chord_locked(sink, keys))
}

fn deliver_chord_locked<S: ChordSink>(sink: &mut S, keys: &[Key]) -> Delivery {
    let Some(&terminal) = keys.last() else {
        return Delivery::Rejected;
    };
    if !sink.can_press_terminal(terminal) {
        return Delivery::Rejected;
    }
    let mut rollback = ChordRollback {
        sink,
        owned: Vec::with_capacity(keys.len()),
    };
    let mut emitted_native_edge = false;
    for &key in keys {
        match rollback.sink.press(key) {
            Some(emitted) => emitted_native_edge |= emitted,
            None => {
                return if emitted_native_edge {
                    Delivery::Partial
                } else {
                    Delivery::Rejected
                };
            }
        }
        rollback.owned.push(key);
    }
    Delivery::Complete
}

pub(super) trait ClickSink {
    fn press(&mut self) -> bool;
    fn release(&mut self);
}

pub(super) struct NativeLeftClick;

impl ClickSink for NativeLeftClick {
    fn press(&mut self) -> bool {
        if !crate::mouse::try_button_down_unshared(crate::mouse::MouseButton::Left) {
            return false;
        }
        crate::platform::note_controller_left_click();
        true
    }

    fn release(&mut self) {
        crate::mouse::button_up(crate::mouse::MouseButton::Left);
        crate::platform::note_controller_left_release();
    }
}

struct ClickRelease<'a, S: ClickSink>(&'a mut S);

impl<S: ClickSink> Drop for ClickRelease<'_, S> {
    fn drop(&mut self) {
        self.0.release();
    }
}

/// A first rejected press can be retried, but a partially delivered
/// double-click cannot be retried automatically without a duplicate click.
pub(super) fn deliver_clicks<S: ClickSink>(sink: &mut S, count: usize) -> Delivery {
    for completed in 0..count {
        if !sink.press() {
            return if completed == 0 {
                Delivery::Rejected
            } else {
                Delivery::Partial
            };
        }
        let release = ClickRelease(sink);
        drop(release);
    }
    Delivery::Complete
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct FakeChord {
        log: Vec<(Key, bool)>,
        reject_at: Option<usize>,
        panic_at: Option<usize>,
        presses: usize,
        held: Vec<Key>,
    }

    impl ChordSink for FakeChord {
        fn press(&mut self, key: Key) -> Option<bool> {
            let attempt = self.presses;
            self.presses += 1;
            if self.panic_at == Some(attempt) {
                panic!("simulated backend unwind");
            }
            if self.reject_at == Some(attempt) {
                return None;
            }
            self.held.push(key);
            self.log.push((key, true));
            Some(true)
        }

        fn release(&mut self, key: Key) {
            assert_eq!(self.held.pop(), Some(key), "releases must be LIFO");
            self.log.push((key, false));
        }
    }

    #[test]
    fn completed_chord_releases_all_keys_in_reverse_order() {
        let mut fake = FakeChord::default();
        let chord = [Key::LWin, Key::LControl, Key::Right];
        assert_eq!(deliver_chord(&mut fake, &chord), Delivery::Complete);
        assert!(fake.held.is_empty());
        assert_eq!(
            fake.log,
            [
                (Key::LWin, true),
                (Key::LControl, true),
                (Key::Right, true),
                (Key::Right, false),
                (Key::LControl, false),
                (Key::LWin, false),
            ]
        );
    }

    #[test]
    fn each_rejected_position_is_compensated_and_classified_correctly() {
        let chord = [Key::LWin, Key::LControl, Key::Right, Key::D];
        for failed_at in 0..chord.len() {
            let mut fake = FakeChord {
                reject_at: Some(failed_at),
                ..FakeChord::default()
            };
            let expected = if failed_at == 0 {
                Delivery::Rejected
            } else {
                Delivery::Partial
            };
            let outcome = deliver_chord(&mut fake, &chord);
            assert_eq!(outcome, expected, "failed position: {failed_at}");
            assert!(fake.held.is_empty());
            assert_eq!(fake.presses, failed_at + 1);
            assert_eq!(fake.log.len(), failed_at * 2);
            assert_eq!(outcome.should_consume_press(), failed_at != 0);
        }
    }

    #[test]
    fn duplicate_keys_are_each_released_exactly_once() {
        let chord = [Key::LShift, Key::LShift, Key::A];
        let mut fake = FakeChord::default();
        assert_eq!(deliver_chord(&mut fake, &chord), Delivery::Complete);
        assert!(fake.held.is_empty());
        assert_eq!(fake.log.len(), 6);
    }

    #[test]
    fn backend_unwind_still_releases_every_accepted_key() {
        let mut fake = FakeChord {
            panic_at: Some(2),
            ..FakeChord::default()
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            deliver_chord(&mut fake, &[Key::LWin, Key::LControl, Key::D]);
        }));
        assert!(result.is_err());
        assert!(fake.held.is_empty());
        assert_eq!(fake.log.len(), 4);
        // The transaction's thread-local reentrancy marker must also reset
        // during unwinding; otherwise later keys could bypass the mutex.
        let mut after = KeyPresser::new();
        assert!(after.try_down(Key::F10));
        after.up(Key::F10);
        crate::win32::take_test_key_events();
    }

    #[test]
    fn live_keypresser_chord_respects_other_keyboard_owners() {
        // The Win32 adapter records key events rather than injecting them
        // during a unit test. This checks the real reference-counting layer.
        let mut other = KeyPresser::new();
        assert!(other.try_down(Key::LWin));
        crate::win32::take_test_key_events();

        let mut shortcut = KeyPresser::new();
        assert_eq!(
            deliver_chord(&mut shortcut, &[Key::LWin, Key::D]),
            Delivery::Complete
        );
        let events = crate::win32::take_test_key_events();
        assert_eq!(
            events,
            [
                (Key::D.vk(), 0),
                (Key::D.vk(), crate::win32::KEYEVENTF_KEYUP)
            ],
            "the chord must not inject a second Win DOWN or release the other owner's Win"
        );

        other.up(Key::LWin);
        let events = crate::win32::take_test_key_events();
        assert_eq!(
            events,
            [(
                Key::LWin.vk(),
                crate::win32::KEYEVENTF_KEYUP | crate::win32::KEYEVENTF_EXTENDEDKEY
            )],
            "only the other owner may release the Win key"
        );
    }

    #[test]
    fn shared_modifier_then_rejected_terminal_is_not_a_partially_injected_chord() {
        let mut other = KeyPresser::new();
        assert!(other.try_down(Key::LWin));
        crate::win32::take_test_key_events();
        let mut shortcut = KeyPresser::new();
        {
            let _reject = crate::win32::test_send_input_results(&[0]);
            assert_eq!(
                deliver_chord(&mut shortcut, &[Key::LWin, Key::D]),
                Delivery::Rejected,
                "a shared modifier is not a new native press or a partial action"
            );
        }
        assert!(
            crate::win32::take_test_key_events().is_empty(),
            "neither the shared modifier nor rejected terminal should create an OS event"
        );
        other.up(Key::LWin);
        let events = crate::win32::take_test_key_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].0, Key::LWin.vk());
        assert_ne!(events[0].1 & crate::win32::KEYEVENTF_KEYUP, 0);
    }

    #[test]
    fn already_held_terminal_cannot_silently_complete_a_shortcut() {
        let mut other = KeyPresser::new();
        assert!(other.try_down(Key::D));
        crate::win32::take_test_key_events();
        let mut shortcut = KeyPresser::new();
        assert_eq!(
            deliver_chord(&mut shortcut, &[Key::LWin, Key::D]),
            Delivery::Rejected,
            "a previously held terminal produces no new DOWN and must not consume the action"
        );
        assert!(
            crate::win32::take_test_key_events().is_empty(),
            "preflight must not flash an unrelated Win key"
        );
        other.up(Key::D);
        crate::win32::take_test_key_events();
        assert_eq!(
            deliver_chord(&mut shortcut, &[Key::LWin, Key::D]),
            Delivery::Complete
        );
        assert_eq!(crate::win32::take_test_key_events().len(), 4);
    }

    #[test]
    fn full_shortcut_transaction_excludes_concurrent_unicode_typing() {
        use std::sync::mpsc;
        use std::time::Duration;

        struct BlockingChord {
            entered: mpsc::SyncSender<()>,
            resume: mpsc::Receiver<()>,
            first: bool,
        }
        impl ChordSink for BlockingChord {
            fn press(&mut self, _key: Key) -> Option<bool> {
                if !self.first {
                    self.first = true;
                    self.entered.send(()).unwrap();
                    self.resume.recv().unwrap();
                }
                Some(true)
            }
            fn release(&mut self, _key: Key) {}
        }

        let (entered_tx, entered_rx) = mpsc::sync_channel(0);
        let (resume_tx, resume_rx) = mpsc::sync_channel(0);
        let chord = std::thread::spawn(move || {
            let mut sink = BlockingChord {
                entered: entered_tx,
                resume: resume_rx,
                first: false,
            };
            deliver_chord(&mut sink, &[Key::LWin, Key::D])
        });
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();

        let (typing_ready_tx, typing_ready_rx) = mpsc::sync_channel(0);
        let (typing_done_tx, typing_done_rx) = mpsc::sync_channel(0);
        let typing = std::thread::spawn(move || {
            let presser = KeyPresser::new();
            typing_ready_tx.send(()).unwrap();
            presser.send_char('س');
            typing_done_tx.send(()).unwrap();
        });
        typing_ready_rx
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        assert!(
            typing_done_rx
                .recv_timeout(Duration::from_millis(50))
                .is_err(),
            "Unicode typing cannot finish while the chord owns its dispatch transaction"
        );
        resume_tx.send(()).unwrap();
        assert_eq!(chord.join().unwrap(), Delivery::Complete);
        typing_done_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        typing.join().unwrap();
    }

    #[test]
    fn first_native_sendinput_rejection_can_retry_without_leaking_a_key() {
        let mut presser = KeyPresser::new();
        crate::win32::take_test_key_events();
        {
            let _reject = crate::win32::test_send_input_results(&[0]);
            assert_eq!(
                deliver_chord(&mut presser, &[Key::LWin, Key::D]),
                Delivery::Rejected
            );
            assert!(
                crate::win32::take_test_key_events().is_empty(),
                "a refused first DOWN must not synthesize an UP"
            );
        }
        assert_eq!(
            deliver_chord(&mut presser, &[Key::LWin, Key::D]),
            Delivery::Complete,
            "a new poll must be able to retry after a fully rejected chord"
        );
        let flags = crate::win32::take_test_key_events();
        assert_eq!(flags.len(), 4);
        assert_eq!(flags[0].0, Key::LWin.vk());
        assert_eq!(flags[1], (Key::D.vk(), 0));
        assert_eq!(flags[2], (Key::D.vk(), crate::win32::KEYEVENTF_KEYUP));
        assert_eq!(flags[3].0, Key::LWin.vk());
        assert_ne!(flags[3].1 & crate::win32::KEYEVENTF_KEYUP, 0);
    }

    #[test]
    fn later_native_sendinput_rejection_rolls_back_previously_owned_modifiers() {
        let mut presser = KeyPresser::new();
        crate::win32::take_test_key_events();
        {
            // Accepted Win DOWN, rejected D DOWN, accepted Win UP.
            let _reject = crate::win32::test_send_input_results(&[1, 0, 1]);
            assert_eq!(
                deliver_chord(&mut presser, &[Key::LWin, Key::D]),
                Delivery::Partial
            );
            let log = crate::win32::take_test_key_events();
            assert_eq!(log.len(), 2);
            assert_eq!(log[0].0, Key::LWin.vk());
            assert_eq!(log[1].0, Key::LWin.vk());
            assert_ne!(log[1].1 & crate::win32::KEYEVENTF_KEYUP, 0);
            assert!(
                log.iter().all(|(vk, _)| *vk != Key::D.vk()),
                "the rejected key must not generate phantom events"
            );
        }
        assert_eq!(
            deliver_chord(&mut presser, &[Key::LWin, Key::D]),
            Delivery::Complete,
            "a later explicit press must not inherit the prior modifier"
        );
        assert_eq!(crate::win32::take_test_key_events().len(), 4);
    }

    #[test]
    fn rejected_native_key_up_is_retried_without_releasing_other_owners() {
        let mut presser = KeyPresser::new();
        crate::win32::take_test_key_events();
        {
            // Both DOWN events accepted; D UP refused; Win UP accepted.
            let _reject = crate::win32::test_send_input_results(&[1, 1, 0, 1]);
            assert_eq!(
                deliver_chord(&mut presser, &[Key::LWin, Key::D]),
                Delivery::Complete
            );
            let events = crate::win32::take_test_key_events();
            assert_eq!(events.len(), 3);
            assert_eq!(events[0].0, Key::LWin.vk());
            assert_eq!(events[1].0, Key::D.vk());
            assert_eq!(events[2].0, Key::LWin.vk());
        }
        crate::keys::retry_pending_key_releases();
        assert_eq!(
            crate::win32::take_test_key_events(),
            [(Key::D.vk(), crate::win32::KEYEVENTF_KEYUP)],
            "the pending UP must be retried only after no owner holds D"
        );
    }

    #[test]
    fn actual_engine_combo_dispatch_retries_only_a_fully_rejected_press() {
        // Exercise the Action dispatcher, real KeyPresser ownership, and
        // simulated Win32 SendInput failure together. No OS input is sent.
        let api = crate::win32::XInputApi::load().expect("Windows XInput is installed");
        let mut presser = KeyPresser::new();
        let action = crate::engine::Action::Combo(vec![Key::LControl, Key::C]);
        crate::win32::take_test_key_events();
        {
            let _reject = crate::win32::test_send_input_results(&[0]);
            assert!(!crate::engine::dispatch::on_pressed(
                &action,
                &mut presser,
                &api,
                0,
                0.0,
                None,
                None
            ));
            assert!(crate::win32::take_test_key_events().is_empty());
        }
        assert!(crate::engine::dispatch::on_pressed(
            &action,
            &mut presser,
            &api,
            0,
            0.008,
            None,
            None
        ));
        let events = crate::win32::take_test_key_events();
        assert_eq!(events.len(), 4);
        assert_eq!(events[0].0, Key::LControl.vk());
        assert_eq!(events[1].0, Key::C.vk());
        assert_eq!(events[2].0, Key::C.vk());
        assert_eq!(events[3].0, Key::LControl.vk());
        assert_ne!(events[2].1 & crate::win32::KEYEVENTF_KEYUP, 0);
        assert_ne!(events[3].1 & crate::win32::KEYEVENTF_KEYUP, 0);
    }

    #[derive(Default)]
    struct FakeClick {
        attempts: usize,
        fail_on: Option<usize>,
        pressed: bool,
        completed: usize,
    }

    impl ClickSink for FakeClick {
        fn press(&mut self) -> bool {
            let index = self.attempts;
            self.attempts += 1;
            if self.fail_on == Some(index) {
                return false;
            }
            assert!(!self.pressed);
            self.pressed = true;
            true
        }

        fn release(&mut self) {
            assert!(self.pressed);
            self.pressed = false;
            self.completed += 1;
        }
    }

    #[test]
    fn double_click_rejection_never_leaves_a_pressed_button() {
        for (reject, expected, completed) in [
            (Some(0), Delivery::Rejected, 0),
            (Some(1), Delivery::Partial, 1),
            (None, Delivery::Complete, 2),
        ] {
            let mut fake = FakeClick {
                fail_on: reject,
                ..FakeClick::default()
            };
            assert_eq!(deliver_clicks(&mut fake, 2), expected);
            assert_eq!(fake.completed, completed);
            assert!(!fake.pressed);
        }
    }

    #[test]
    fn native_double_click_does_not_consume_a_held_drag_owner() {
        use crate::mouse::{self, MouseButton};
        assert!(mouse::try_button_down(MouseButton::Left));
        assert_eq!(
            deliver_clicks(&mut NativeLeftClick, 2),
            Delivery::Rejected,
            "two borrowed references would generate no native click edges"
        );
        mouse::button_up(MouseButton::Left);
        assert_eq!(deliver_clicks(&mut NativeLeftClick, 2), Delivery::Complete);
    }
}
