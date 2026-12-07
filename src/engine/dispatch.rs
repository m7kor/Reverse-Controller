//! Input dispatch boundary: executes digital edges and one-shot actions.
//! Only this module talks to native keyboard/mouse APIs for bound actions.

use super::input_core::{abort_failed_press, advance_digital, DigitalTransition, RepeatPolicy};
use super::*;

/// Dispatch the pure digital transition to the native backend.  Only this
/// function and the one-shot window-layer caller may perform an edge action.
/// The state machine itself never sends input to Windows.
#[allow(clippy::too_many_arguments)]
pub(super) fn step_digital(
    entry: &mut DigitalEntry,
    action: &Action,
    should: bool,
    now: f64,
    key: &mut KeyPresser,
    xinput: &w32::XInputApi,
    index: u32,
    vk: Option<&Arc<AtomicBool>>,
) -> DigitalTransition {
    let timing = w32::RepeatTiming::default();
    let transition = advance_digital(
        entry,
        action,
        should,
        now,
        RepeatPolicy {
            delay: timing.delay,
            interval: timing.speed,
        },
    );
    match transition {
        DigitalTransition::Press => {
            if !on_pressed(action, key, xinput, index, now, vk, None) {
                // A failed native DOWN never owns an OS key or mouse button.
                // Retry while the physical button remains held, without
                // synthesizing an UP for an event Windows never received.
                abort_failed_press(entry);
                return DigitalTransition::None;
            }
        }
        DigitalTransition::Release => on_released(action, key, xinput, index),
        DigitalTransition::Repeat => {
            if let Action::Key { key: pressed, .. } = action {
                key.repeat_tick(*pressed);
            }
        }
        DigitalTransition::None => {}
    }
    transition
}

pub(super) fn on_pressed(
    action: &Action,
    key: &mut KeyPresser,
    xinput: &w32::XInputApi,
    idx: u32,
    now: f64,
    vk: Option<&Arc<AtomicBool>>,
    target: Option<usize>,
) -> bool {
    let mut accepted = true;
    match action {
        Action::Key { key: k, repeat } => {
            if *k == crate::keys::Key::VolumeUp
                || *k == crate::keys::Key::VolumeDown
                || *k == crate::keys::Key::VolumeMute
            {
                crate::osd::trigger_volume_feedback();
            }
            accepted = key.try_down(*k);
            let _ = repeat;
            let _ = now;
        }
        Action::MouseClick(btn) => {
            accepted = mouse::try_button_down(*btn);
            if accepted && *btn == mouse::MouseButton::Left {
                crate::platform::note_controller_left_click();
            }
        }
        Action::Combo(keys) => {
            for k in keys {
                key.down(*k);
            }
            for k in keys.iter().rev() {
                key.up(*k);
            }
        }
        Action::DisplaySwitch(mode) => {
            // Changing the display setup can take tens of milliseconds; keep
            // it off the engine lock that also serves window dragging and
            // key release.
            //
            // Windows is asked for the layout by name and works out which
            // screens that means, so nothing from the user reaches a
            // command line.
            let mode = *mode;
            let _ = std::thread::Builder::new()
                .name("cc-display-switch".into())
                .spawn(move || {
                    if let Err(error) = crate::displayconfig::apply(mode) {
                        crate::platform::log_debug(&format!("[display] {error}"));
                    }
                });
        }
        Action::TurnOffController => xinput.power_off_controller(idx),
        Action::ShowDesktop => {
            // `Win+D`, the same combo the reference profile uses.
            key.down(crate::keys::Key::LWin);
            key.down(crate::keys::Key::D);
            key.up(crate::keys::Key::D);
            key.up(crate::keys::Key::LWin);
        }
        Action::CursorNextMonitor => crate::platform::cursor_to_next_monitor(),
        Action::CenterCursor => crate::platform::center_cursor_on_foreground(),
        Action::DoubleClick => {
            crate::platform::note_controller_left_click();
            for _ in 0..2 {
                mouse::button_down(mouse::MouseButton::Left);
                mouse::button_up(mouse::MouseButton::Left);
            }
            crate::platform::note_controller_left_release();
        }
        // `Win+H`: Windows voice typing.
        Action::VoiceDictation => tap_combo(key, &[crate::keys::Key::LWin, crate::keys::Key::H]),
        Action::NextVirtualDesktop => tap_combo(
            key,
            &[
                crate::keys::Key::LWin,
                crate::keys::Key::LControl,
                crate::keys::Key::Right,
            ],
        ),
        Action::PrevVirtualDesktop => tap_combo(
            key,
            &[
                crate::keys::Key::LWin,
                crate::keys::Key::LControl,
                crate::keys::Key::Left,
            ],
        ),
        Action::TaskView => {
            // `Win+Tab`: open Windows Task View
            key.down(crate::keys::Key::LWin);
            key.down(crate::keys::Key::Tab);
            key.up(crate::keys::Key::Tab);
            key.up(crate::keys::Key::LWin);
        }
        Action::SnapWindowLeft => {
            if let Some(hwnd) = Engine::explicit_window(target) {
                crate::altsnap::snap_window(hwnd, crate::altsnap::SnapQuadrant::LeftHalf);
                crate::osd::show_snap("Left Half");
                return true;
            }
            // `Win+Left`: snap window to left half
            key.down(crate::keys::Key::LWin);
            key.down(crate::keys::Key::Left);
            key.up(crate::keys::Key::Left);
            key.up(crate::keys::Key::LWin);
            crate::osd::show_snap("Left Half");
        }
        Action::SnapWindowRight => {
            if let Some(hwnd) = Engine::explicit_window(target) {
                crate::altsnap::snap_window(hwnd, crate::altsnap::SnapQuadrant::RightHalf);
                crate::osd::show_snap("Right Half");
                return true;
            }
            // `Win+Right`: snap window to right half
            key.down(crate::keys::Key::LWin);
            key.down(crate::keys::Key::Right);
            key.up(crate::keys::Key::Right);
            key.up(crate::keys::Key::LWin);
            crate::osd::show_snap("Right Half");
        }
        Action::MaximizeWindow => {
            if let Some(hwnd) = Engine::explicit_window(target) {
                crate::altsnap::snap_window(hwnd, crate::altsnap::SnapQuadrant::Maximize);
                crate::osd::show_snap("Maximized");
                return true;
            }
            // `Win+Up`: maximize window
            key.down(crate::keys::Key::LWin);
            key.down(crate::keys::Key::Up);
            key.up(crate::keys::Key::Up);
            key.up(crate::keys::Key::LWin);
            crate::osd::show_snap("Maximized");
        }
        Action::MinimizeWindow => {
            if let Some(hwnd) = Engine::explicit_window(target) {
                crate::altsnap::snap_window(hwnd, crate::altsnap::SnapQuadrant::Minimize);
                crate::osd::show_snap("Minimized");
                return true;
            }
            // `Win+Down`: minimize window
            key.down(crate::keys::Key::LWin);
            key.down(crate::keys::Key::Down);
            key.up(crate::keys::Key::Down);
            key.up(crate::keys::Key::LWin);
            crate::osd::show_snap("Minimized");
        }
        Action::CloseActiveWindow => {
            // `Alt+F4`: close current active window
            key.down(crate::keys::Key::LMenu);
            key.down(crate::keys::Key::F4);
            key.up(crate::keys::Key::F4);
            key.up(crate::keys::Key::LMenu);
        }
        // `ToggleEnabled` / `ActivateProfile` / `ToggleDragLock` are engine-level commands: they
        // mutate state the engine owns, so they are dispatched from `update`
        // via `pending_command` rather than being executed here.
        Action::ToggleVirtualKeyboard => {
            #[cfg(feature = "gui")]
            crate::vkeyboard::toggle_keyboard(vk.cloned());
            #[cfg(not(feature = "gui"))]
            let _ = vk;
        }
        Action::WindowToggleTopmost => {
            if let Some(hwnd) = Engine::action_window(target) {
                crate::altsnap::toggle_topmost(hwnd);
            }
        }
        Action::WindowToggleRoll => {
            if let Some(hwnd) = Engine::action_window(target) {
                crate::altsnap::toggle_roll_up(hwnd);
            }
        }
        Action::WindowCycleTransparency => {
            if let Some(hwnd) = Engine::action_window(target) {
                let step = crate::altsnap::ALTSNAP_TRANSPARENCY_STEP.load(Ordering::Relaxed);
                crate::altsnap::cycle_transparency(hwnd, step);
            }
        }
        Action::WindowLower => {
            if let Some(hwnd) = Engine::action_window(target) {
                crate::altsnap::lower_window(hwnd);
            }
        }
        Action::WindowCloseUnderCursor => {
            if let Some(hwnd) = Engine::action_window(target) {
                crate::altsnap::close_window(hwnd);
            }
        }
        Action::WindowToggleMaximizeUnderCursor => {
            if let Some(hwnd) = Engine::action_window(target) {
                crate::altsnap::toggle_maximize(hwnd);
            }
        }
        Action::WindowMinimizeUnderCursor => {
            if let Some(hwnd) = Engine::action_window(target) {
                crate::altsnap::minimize_window(hwnd);
            }
        }
        Action::WindowSnapTopLeft => {
            if let Some(hwnd) = Engine::action_window(target) {
                crate::altsnap::snap_window(hwnd, crate::altsnap::SnapQuadrant::TopLeft);
            }
        }
        Action::WindowSnapTopRight => {
            if let Some(hwnd) = Engine::action_window(target) {
                crate::altsnap::snap_window(hwnd, crate::altsnap::SnapQuadrant::TopRight);
            }
        }
        Action::WindowSnapBottomLeft => {
            if let Some(hwnd) = Engine::action_window(target) {
                crate::altsnap::snap_window(hwnd, crate::altsnap::SnapQuadrant::BottomLeft);
            }
        }
        Action::WindowSnapBottomRight => {
            if let Some(hwnd) = Engine::action_window(target) {
                crate::altsnap::snap_window(hwnd, crate::altsnap::SnapQuadrant::BottomRight);
            }
        }
        Action::RadialMenu => {
            #[cfg(feature = "gui")]
            crate::vkeyboard::toggle_radial_menu(vk.cloned());
            #[cfg(not(feature = "gui"))]
            let _ = vk;
        }
        // Modifier / DoNothing / MouseMove / MouseScroll / Excluded / ToggleDragLock: no edge action.
        _ => {}
    }
    accepted
}

/// Press `keys` in order and release them in reverse, as one shortcut.
fn tap_combo(key: &mut KeyPresser, keys: &[crate::keys::Key]) {
    for k in keys {
        key.down(*k);
    }
    for k in keys.iter().rev() {
        key.up(*k);
    }
}

pub(super) fn on_released(
    action: &Action,
    key: &mut KeyPresser,
    _xinput: &w32::XInputApi,
    _idx: u32,
) {
    match action {
        Action::Key { key: k, .. } => key.up(*k),
        Action::MouseClick(btn) => {
            if *btn == mouse::MouseButton::Left {
                crate::platform::note_controller_left_release();
            }
            mouse::button_up(*btn);
        }
        _ => {}
    }
}
