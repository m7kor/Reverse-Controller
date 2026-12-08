//! Platform-independent digital input state transitions.
//!
//! A controller sample must first become an explicit edge before any
//! SendInput, mouse, window, or UI command is executed. Keeping the decision
//! pure lets us test delayed polls, disconnects and mode changes without a
//! physical controller or a live Windows desktop.

use super::{Action, DigitalEntry};

/// Exactly one decision per bound digital input and polling frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DigitalTransition {
    None,
    Press,
    Repeat,
    Release,
}

/// Controller input timing policy, supplied by the native boundary.
/// The reducer does not look up Windows keyboard settings on its own.
#[derive(Clone, Copy)]
pub(super) struct RepeatPolicy {
    pub delay: f64,
    pub interval: f64,
}

/// Advance *only the logical state* of a binding.
///
/// The original ordering is deliberate: a held key can repeat, a released
/// binding can release its own pressed edge, and a newly active binding can
/// press exactly once. In particular, a release must not be synthesized when
/// a binding was only suppressed and never sent a DOWN.
pub(super) fn advance_digital(
    entry: &mut DigitalEntry,
    action: &Action,
    should: bool,
    now: f64,
    repeat: RepeatPolicy,
) -> DigitalTransition {
    if entry.was_pressed && should {
        if matches!(action, Action::Key { repeat: true, .. })
            && now - entry.repeat_down_tick >= repeat.delay
            && now - entry.repeat_last >= repeat.interval
        {
            entry.repeat_last = next_repeat_time(entry.repeat_last, now, repeat.interval);
            return DigitalTransition::Repeat;
        }
        DigitalTransition::None
    } else if entry.is_down && !should {
        let release = entry.was_pressed;
        entry.is_down = false;
        entry.was_pressed = false;
        if release {
            DigitalTransition::Release
        } else {
            DigitalTransition::None
        }
    } else if !entry.is_down && should {
        entry.is_down = true;
        entry.was_pressed = true;
        entry.repeat_down_tick = now;
        entry.repeat_last = now;
        DigitalTransition::Press
    } else {
        DigitalTransition::None
    }
}

/// A backend failure is not a physical release: undo only the tentative
/// ownership edge, so the next poll retries DOWN and no ghost UP is emitted.
pub(super) fn abort_failed_press(entry: &mut DigitalEntry) {
    entry.is_down = false;
    entry.was_pressed = false;
}

/// Resynchronize after a long poll stall instead of generating a burst of
/// auto-repeat events when the app returns from sleep or resumes after UAC.
pub(super) fn next_repeat_time(last: f64, now: f64, speed: f64) -> f64 {
    if now - last > speed * 2.0 {
        now
    } else {
        last + speed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bindings::{Input, PadBindingDef};
    use crate::keys::Key;

    const TEST_TIMING: RepeatPolicy = RepeatPolicy {
        delay: 0.5,
        interval: 0.033,
    };

    fn advance(
        entry: &mut DigitalEntry,
        action: &Action,
        should: bool,
        now: f64,
    ) -> DigitalTransition {
        advance_digital(entry, action, should, now, TEST_TIMING)
    }

    fn entry(action: Action) -> DigitalEntry {
        DigitalEntry {
            def: PadBindingDef {
                input: Input::A,
                modifier: None,
                action,
            },
            is_down: false,
            was_pressed: false,
            repeat_down_tick: 0.0,
            repeat_last: 0.0,
        }
    }

    #[test]
    fn one_down_one_up_even_after_many_held_polls() {
        let action = Action::Key {
            key: Key::A,
            repeat: false,
        };
        let mut state = entry(action.clone());
        assert_eq!(
            advance(&mut state, &action, false, 0.0),
            DigitalTransition::None
        );
        assert_eq!(
            advance(&mut state, &action, true, 1.0),
            DigitalTransition::Press
        );
        for step in 1..200 {
            assert_eq!(
                advance(&mut state, &action, true, 1.0 + step as f64 / 125.0),
                DigitalTransition::None
            );
        }
        assert_eq!(
            advance(&mut state, &action, false, 5.0),
            DigitalTransition::Release
        );
        assert_eq!(
            advance(&mut state, &action, false, 5.1),
            DigitalTransition::None
        );
        assert!(!state.was_pressed && !state.is_down);
    }

    #[test]
    fn repeat_is_never_a_new_press_and_resyncs_after_stall() {
        let action = Action::Key {
            key: Key::Backspace,
            repeat: true,
        };
        let mut state = entry(action.clone());
        assert_eq!(
            advance(&mut state, &action, true, 1.0),
            DigitalTransition::Press
        );
        let timing = TEST_TIMING;
        let due = 1.0 + timing.delay.max(timing.interval) + timing.interval;
        assert_eq!(
            advance(&mut state, &action, true, due),
            DigitalTransition::Repeat
        );
        assert_eq!(state.repeat_last, due);
        assert_eq!(
            advance(&mut state, &action, true, due),
            DigitalTransition::None
        );
        assert_eq!(
            advance(&mut state, &action, true, due + 20.0),
            DigitalTransition::Repeat
        );
        assert_eq!(state.repeat_last, due + 20.0);
        assert_eq!(
            advance(&mut state, &action, true, due + 20.0),
            DigitalTransition::None
        );
        assert_eq!(
            advance(&mut state, &action, false, due + 21.0),
            DigitalTransition::Release
        );
    }

    #[test]
    fn suppressed_or_canceled_binding_never_releases_an_unowned_key() {
        let action = Action::Key {
            key: Key::LControl,
            repeat: false,
        };
        let mut state = entry(action.clone());
        // A mode transition may mark a binding logically occupied without
        // having dispatched an OS key-down. The reducer must not send UP.
        state.is_down = true;
        assert!(!state.was_pressed);
        assert_eq!(
            advance(&mut state, &action, false, 0.5),
            DigitalTransition::None
        );
        assert_eq!(
            advance(&mut state, &action, true, 0.6),
            DigitalTransition::Press
        );
        assert_eq!(
            advance(&mut state, &action, false, 0.7),
            DigitalTransition::Release
        );
    }

    #[test]
    fn nonrepeat_actions_cannot_accidentally_autorepeat_after_long_stall() {
        let action = Action::ToggleEnabled;
        let mut state = entry(action.clone());
        assert_eq!(
            advance(&mut state, &action, true, 0.0),
            DigitalTransition::Press
        );
        assert_eq!(
            advance(&mut state, &action, true, 300.0),
            DigitalTransition::None
        );
        assert_eq!(
            advance(&mut state, &action, false, 301.0),
            DigitalTransition::Release
        );
        assert_eq!(
            advance(&mut state, &action, true, 302.0),
            DigitalTransition::Press
        );
    }

    #[test]
    fn rejected_native_press_retries_without_ghost_release() {
        let action = Action::Key {
            key: Key::LShift,
            repeat: true,
        };
        let mut state = entry(action.clone());
        assert_eq!(
            advance(&mut state, &action, true, 0.0),
            DigitalTransition::Press
        );
        abort_failed_press(&mut state);
        assert!(!state.is_down && !state.was_pressed);
        assert_eq!(
            advance(&mut state, &action, false, 0.1),
            DigitalTransition::None,
            "do not release a key that the OS never received"
        );
        assert_eq!(
            advance(&mut state, &action, true, 0.2),
            DigitalTransition::Press,
            "next physical poll is allowed to retry"
        );
        assert_eq!(
            advance(&mut state, &action, false, 0.3),
            DigitalTransition::Release
        );
    }

    #[test]
    fn long_mixed_input_sequence_preserves_press_release_ownership() {
        let action = Action::Key {
            key: Key::LControl,
            repeat: false,
        };
        let mut state = entry(action.clone());
        let mut held_by_backend = false;
        let mut random = 0xA57E_4CA9u32;
        let mut presses = 0u32;
        let mut releases = 0u32;
        let mut denied = 0u32;
        // Reproducible fuzz-style sequence: changes of physical input,
        // repeated polling and native SendInput rejection.
        for tick in 0..10_000u32 {
            random ^= random << 13;
            random ^= random >> 17;
            random ^= random << 5;
            let physically_down = !random.is_multiple_of(7);
            match advance(&mut state, &action, physically_down, tick as f64 / 125.0) {
                DigitalTransition::Press if random.is_multiple_of(11) => {
                    abort_failed_press(&mut state);
                    denied += 1;
                }
                DigitalTransition::Press => {
                    assert!(!held_by_backend, "double press without a release");
                    held_by_backend = true;
                    presses += 1;
                }
                DigitalTransition::Release => {
                    assert!(held_by_backend, "released an unowned key");
                    held_by_backend = false;
                    releases += 1;
                }
                DigitalTransition::None => {}
                DigitalTransition::Repeat => {
                    panic!("non-repeat binding issued a repeat");
                }
            }
            assert_eq!(state.is_down, held_by_backend);
            assert_eq!(state.was_pressed, held_by_backend);
        }
        assert!(presses > 100 && denied > 100 && releases > 100);
        assert!(presses == releases || presses == releases + 1);
    }
}
