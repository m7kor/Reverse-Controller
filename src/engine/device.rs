//! Controller input source normalization and connection lifecycle.
//!
//! WinMM devices are translated into XInput-compatible readings in
//! `gamepads::to_gamepad`. From this boundary onward the engine always
//! receives the same gamepad-shaped snapshot and knows which device produced
//! it. This module does not inject OS input.

use super::*;
use std::borrow::Cow;

/// Identity for the current **process session**, not a permanent device ID.
/// A WinMM slot is paired with VID/PID because Windows may recycle slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DeviceSource {
    Injected,
    XInput(u32),
    WinMM { id: u32, vendor: u16, product: u16 },
}

#[derive(Clone, Debug)]
pub(super) struct DeviceSnapshot {
    pub source: DeviceSource,
    pub slot: u32,
    pub gamepad: w32::XINPUT_GAMEPAD,
    /// Cheap borrowed text for XInput's 125 Hz hot path; WinMM uses the
    /// allocated Windows device name only when it is selected.
    pub name: Cow<'static, str>,
}

impl DeviceSnapshot {
    pub fn injected(gamepad: w32::XINPUT_GAMEPAD, slot: u32) -> Self {
        Self {
            source: DeviceSource::Injected,
            slot,
            gamepad,
            name: Cow::Borrowed("Injected controller (test mode)"),
        }
    }

    pub fn xinput(gamepad: w32::XINPUT_GAMEPAD, slot: u32) -> Self {
        Self {
            source: DeviceSource::XInput(slot),
            slot,
            gamepad,
            name: Cow::Borrowed("Xbox controller (XInput)"),
        }
    }

    pub fn winmm(
        gamepad: w32::XINPUT_GAMEPAD,
        slot: u32,
        id: u32,
        vendor: u16,
        product: u16,
        name: String,
    ) -> Self {
        Self {
            source: DeviceSource::WinMM {
                id,
                vendor,
                product,
            },
            slot,
            gamepad,
            name: Cow::Owned(name),
        }
    }
}

/// Temporary poll misses do not count as disconnect events.
pub(super) enum DevicePoll {
    Snapshot(DeviceSnapshot),
    Waiting,
    Disconnected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DeviceEvent {
    Connected,
    Unchanged,
    Switched,
    Disconnected,
}

/// Inputs that were already physically held when a different controller
/// took over must not become fresh actions. Each control remains suppressed
/// until it is observed neutral once; subsequent presses are normal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct DeviceSuppression {
    buttons: u16,
    left_trigger: bool,
    right_trigger: bool,
    left_stick: bool,
    right_stick: bool,
}

impl DeviceSuppression {
    fn trigger_released(value: u8, threshold: u8) -> bool {
        let base = threshold.max(10);
        let release = base.saturating_sub(base / 4).max(5);
        value < release
    }

    fn stick_neutral(x: i16, y: i16, dead_zone: u16) -> bool {
        (x as f32).hypot(y as f32) <= dead_zone as f32
    }

    pub fn on_switch(
        sample: &w32::XINPUT_GAMEPAD,
        threshold: u8,
        left_dead_zone: u16,
        right_dead_zone: u16,
    ) -> Self {
        Self {
            buttons: sample.wButtons,
            left_trigger: !Self::trigger_released(sample.bLeftTrigger, threshold),
            right_trigger: !Self::trigger_released(sample.bRightTrigger, threshold),
            left_stick: !Self::stick_neutral(sample.sThumbLX, sample.sThumbLY, left_dead_zone),
            right_stick: !Self::stick_neutral(sample.sThumbRX, sample.sThumbRY, right_dead_zone),
        }
    }

    pub fn filter(
        &mut self,
        mut sample: w32::XINPUT_GAMEPAD,
        threshold: u8,
        left_dead_zone: u16,
        right_dead_zone: u16,
    ) -> w32::XINPUT_GAMEPAD {
        self.buttons &= sample.wButtons;
        sample.wButtons &= !self.buttons;
        if self.left_trigger {
            if Self::trigger_released(sample.bLeftTrigger, threshold) {
                self.left_trigger = false;
            } else {
                sample.bLeftTrigger = 0;
            }
        }
        if self.right_trigger {
            if Self::trigger_released(sample.bRightTrigger, threshold) {
                self.right_trigger = false;
            } else {
                sample.bRightTrigger = 0;
            }
        }
        if self.left_stick {
            if Self::stick_neutral(sample.sThumbLX, sample.sThumbLY, left_dead_zone) {
                self.left_stick = false;
            } else {
                sample.sThumbLX = 0;
                sample.sThumbLY = 0;
            }
        }
        if self.right_stick {
            if Self::stick_neutral(sample.sThumbRX, sample.sThumbRY, right_dead_zone) {
                self.right_stick = false;
            } else {
                sample.sThumbRX = 0;
                sample.sThumbRY = 0;
            }
        }
        sample
    }
}

pub(super) fn device_event(
    previous: Option<DeviceSource>,
    current: Option<DeviceSource>,
) -> DeviceEvent {
    match (previous, current) {
        (None, None) => DeviceEvent::Unchanged,
        (None, Some(_)) => DeviceEvent::Connected,
        (Some(_), None) => DeviceEvent::Disconnected,
        (Some(a), Some(b)) if a == b => DeviceEvent::Unchanged,
        (Some(_), Some(_)) => DeviceEvent::Switched,
    }
}

impl Engine {
    /// Poll one source without leaking its native representation into the
    /// action router. Preserve the existing 125-miss debounce for brief
    /// wireless drops, and the 10-miss hold-release safety threshold.
    pub(super) fn poll_device(&mut self, now: f64) -> DevicePoll {
        let idx = self.config.controller.controller_index;
        if let Some(gamepad) = self.injected {
            self.missed_polls = 0;
            return DevicePoll::Snapshot(DeviceSnapshot::injected(gamepad, idx));
        }
        if let Some(state) = self.xinput.get_state(idx) {
            self.missed_polls = 0;
            self.quiesced = false;
            return DevicePoll::Snapshot(DeviceSnapshot::xinput(state.Gamepad, idx));
        }

        if debounce_xinput(
            self.was_connected,
            self.generic.is_active(),
            self.missed_polls,
        ) {
            self.missed_polls += 1;
            if self.missed_polls > 10 {
                // The old held owners have now been released. If the same
                // XInput slot comes back later, its first held sample must
                // pass the same neutral barrier as a source switch.
                self.rearm_device_on_resume = true;
                self.quiesce();
            }
            return DevicePoll::Waiting;
        }
        self.missed_polls = 0;

        // Polling unplugged XInput slots is expensive, so retry at most
        // twice per second unless the previous device just disappeared.
        let scan_due =
            now >= self.next_slot_scan || (self.was_connected && !self.generic.is_active());
        if scan_due {
            self.next_slot_scan = now + 0.5;
        }
        for slot in (0..4).filter(|_| scan_due) {
            if slot != idx {
                if let Some(state) = self.xinput.get_state(slot) {
                    self.quiesced = false;
                    return DevicePoll::Snapshot(DeviceSnapshot::xinput(state.Gamepad, slot));
                }
            }
        }
        if let Some(gamepad) = (scan_due || self.generic.is_active())
            .then(|| self.generic.poll(now))
            .flatten()
        {
            if let Some((id, vendor, product)) = self.generic.active_identity() {
                self.quiesced = false;
                return DevicePoll::Snapshot(DeviceSnapshot::winmm(
                    gamepad,
                    idx,
                    id,
                    vendor,
                    product,
                    self.generic.active_name().unwrap_or_default(),
                ));
            }
        }
        DevicePoll::Disconnected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_sample_repeat_switch_and_disconnect_are_distinct() {
        let xbox0 = DeviceSource::XInput(0);
        let xbox1 = DeviceSource::XInput(1);
        let ps = DeviceSource::WinMM {
            id: 2,
            vendor: 0x054c,
            product: 0x0ce6,
        };
        assert_eq!(device_event(None, None), DeviceEvent::Unchanged);
        assert_eq!(device_event(None, Some(xbox0)), DeviceEvent::Connected);
        assert_eq!(
            device_event(Some(xbox0), Some(xbox0)),
            DeviceEvent::Unchanged
        );
        assert_eq!(
            device_event(Some(xbox0), Some(xbox1)),
            DeviceEvent::Switched
        );
        assert_eq!(device_event(Some(xbox1), Some(ps)), DeviceEvent::Switched);
        assert_eq!(device_event(Some(ps), None), DeviceEvent::Disconnected);
    }

    #[test]
    fn winmm_slot_reuse_with_new_model_is_not_the_same_controller() {
        let old = DeviceSource::WinMM {
            id: 0,
            vendor: 0x054c,
            product: 0x05c4,
        };
        let new = DeviceSource::WinMM {
            id: 0,
            vendor: 0x057e,
            product: 0x2009,
        };
        assert_eq!(device_event(Some(old), Some(new)), DeviceEvent::Switched);
    }

    #[test]
    fn same_physical_axes_are_preserved_across_normalized_sources() {
        let input = w32::XINPUT_GAMEPAD {
            wButtons: B_A | B_START,
            bLeftTrigger: 167,
            sThumbLX: -12345,
            sThumbRY: 25000,
            ..Default::default()
        };
        let a = DeviceSnapshot::xinput(input, 1);
        let b = DeviceSnapshot::winmm(input, 1, 2, 0x054c, 0x0ce6, "Controller".into());
        let c = DeviceSnapshot::injected(input, 1);
        for snapshot in [a, b, c] {
            assert_eq!(snapshot.gamepad.wButtons, B_A | B_START);
            assert_eq!(snapshot.gamepad.bLeftTrigger, 167);
            assert_eq!(snapshot.gamepad.sThumbLX, -12345);
            assert_eq!(snapshot.gamepad.sThumbRY, 25000);
        }
    }

    #[test]
    fn controller_handoff_suppresses_buttons_until_release() {
        let held = w32::XINPUT_GAMEPAD {
            wButtons: B_A | B_BACK | B_START,
            ..Default::default()
        };
        let mut guard = DeviceSuppression::on_switch(&held, 30, 7849, 8689);
        assert_eq!(guard.filter(held, 30, 7849, 8689).wButtons, 0);
        let partially_released = w32::XINPUT_GAMEPAD {
            wButtons: B_A,
            ..Default::default()
        };
        assert_eq!(guard.filter(partially_released, 30, 7849, 8689).wButtons, 0);
        assert_eq!(
            guard
                .filter(w32::XINPUT_GAMEPAD::default(), 30, 7849, 8689)
                .wButtons,
            0
        );
        assert_eq!(
            guard.filter(held, 30, 7849, 8689).wButtons,
            B_A | B_BACK | B_START
        );
    }

    #[test]
    fn controller_handoff_waits_for_sticks_and_triggers_to_return_to_neutral() {
        let held = w32::XINPUT_GAMEPAD {
            bLeftTrigger: 200,
            bRightTrigger: 240,
            sThumbLX: 32000,
            sThumbRX: -28000,
            ..Default::default()
        };
        let mut guard = DeviceSuppression::on_switch(&held, 30, 7849, 8689);
        let suppressed = guard.filter(held, 30, 7849, 8689);
        assert_eq!((suppressed.bLeftTrigger, suppressed.bRightTrigger), (0, 0));
        assert_eq!((suppressed.sThumbLX, suppressed.sThumbRX), (0, 0));
        // A tiny fluctuation doesn't count as releasing a held trigger.
        let still_held = w32::XINPUT_GAMEPAD {
            bLeftTrigger: 25,
            bRightTrigger: 25,
            ..held
        };
        let filtered = guard.filter(still_held, 30, 7849, 8689);
        assert_eq!(filtered.bLeftTrigger, 0);
        assert_eq!(filtered.bRightTrigger, 0);
        let near_center = w32::XINPUT_GAMEPAD {
            bLeftTrigger: 0,
            bRightTrigger: 0,
            sThumbLX: 0,
            sThumbRX: 0,
            ..held
        };
        guard.filter(near_center, 30, 7849, 8689);
        let fresh = guard.filter(held, 30, 7849, 8689);
        assert_eq!((fresh.bLeftTrigger, fresh.bRightTrigger), (200, 240));
        assert_eq!((fresh.sThumbLX, fresh.sThumbRX), (32000, -28000));
    }
}
