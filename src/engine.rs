//! The controller -> mouse/keyboard engine: a faithful Rust port of the
//! per-frame `ControllerLoop` / `BindingSet` / `MouseMovementBinding` logic.

use crate::actions::{Action, Modifier};
use crate::bindings::{default_profile, Input, PadBindingDef};
use crate::config::Config;
use crate::keys::{Key, KeyPresser};
use crate::mouse;
use crate::vknav::VkNav;
use crate::win32::{self as w32, RepeatTiming};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

// Functional subsystems share the same Engine state machine.
mod keyboard;
mod pointer;
mod window;

// XInput button bit flags (mirror `XInput.Buttons`).
const B_DPAD_UP: u16 = 0x0001;
const B_DPAD_DOWN: u16 = 0x0002;
const B_DPAD_LEFT: u16 = 0x0004;
const B_DPAD_RIGHT: u16 = 0x0008;
const B_START: u16 = 0x0010;
const B_BACK: u16 = 0x0020;
const B_LEFT_THUMB: u16 = 0x0040;
const B_RIGHT_THUMB: u16 = 0x0080;
const B_LEFT_SHOULDER: u16 = 0x0100;
const B_RIGHT_SHOULDER: u16 = 0x0200;
const B_GUIDE: u16 = 0x0400;
const B_A: u16 = 0x1000;
const B_B: u16 = 0x2000;
const B_X: u16 = 0x4000;
const B_Y: u16 = 0x8000;

// A live joystick is not a temporarily disconnected XInput controller.
fn debounce_xinput(connected: bool, generic_active: bool, missed: u32) -> bool {
    connected && !generic_active && missed < 125
}

fn button_flag(input: Input) -> u16 {
    match input {
        Input::DPadUp => B_DPAD_UP,
        Input::DPadDown => B_DPAD_DOWN,
        Input::DPadLeft => B_DPAD_LEFT,
        Input::DPadRight => B_DPAD_RIGHT,
        Input::Start => B_START,
        Input::Back => B_BACK,
        Input::LeftThumb => B_LEFT_THUMB,
        Input::RightThumb => B_RIGHT_THUMB,
        Input::LeftShoulder => B_LEFT_SHOULDER,
        Input::RightShoulder => B_RIGHT_SHOULDER,
        Input::Guide => B_GUIDE,
        Input::A => B_A,
        Input::B => B_B,
        Input::X => B_X,
        Input::Y => B_Y,
        _ => 0,
    }
}

fn modifier_bit(m: Option<Modifier>) -> u8 {
    match m {
        None => 0,
        Some(Modifier::Back) => 1,
    }
}

/// Is `input` pressed this frame? `held` is whether it was pressed last frame.
///
/// Analog triggers release a quarter below the press threshold, so a trigger
/// resting right at the threshold cannot chatter a held Ctrl or Shift.
fn input_active(
    input: Input,
    buttons: u16,
    lt: u8,
    rt: u8,
    trigger_threshold: u8,
    held: bool,
) -> bool {
    let base = trigger_threshold.max(10);
    let threshold = if held {
        base.saturating_sub(base / 4).max(5)
    } else {
        base
    };
    match input {
        Input::LeftTrigger => lt >= threshold,
        Input::RightTrigger => rt >= threshold,
        _ => (buttons & button_flag(input)) != 0,
    }
}

/// The learned controller layouts in the form the joystick reader takes.
fn pad_overrides(config: &Config) -> Vec<(u16, u16, crate::gamepads::Layout)> {
    config
        .custom_pad_layouts
        .iter()
        .map(|o| (o.vendor, o.product, o.layout))
        .collect()
}

/// Human-readable XInput battery level, as used in OSD notifications.
fn battery_desc(level: u8) -> &'static str {
    match level {
        0x03 => "Full",
        0x02 => "Medium",
        0x01 => "Low",
        _ => "Empty",
    }
}

const BATTERY_TYPE_WIRED: u8 = 0x01;
/// XInput battery types that report a real charge level (alkaline, NiMH).
/// Third-party pads often report "unknown" with level 0, which is not "empty".
fn battery_has_level(kind: u8) -> bool {
    matches!(kind, 0x02 | 0x03)
}
const BATTERY_LEVEL_LOW: u8 = 0x01;
/// How often a connected controller's battery is polled for the low warning.
const BATTERY_POLL_SECS: f64 = 30.0;

/// Radial dead-zone plus the shaping the reference `v39 Smooth Native Scroll`
/// profile applies, in raw XInput units (0..32767):
///
///   * dead zone      — below `dead_zone` the stick is exactly zero.
///   * diagonal gate  — inside `diagonal_range` percent the stick is snapped
///     to one of 8 directions, so a slightly off-axis nudge does not creep
///     diagonally.
///   * max zone       — magnitude is clamped to `max_zone` so a full push
///     saturates smoothly instead of hitting a wall.
///   * return value is **raw units**, not a 0..1 ratio. Callers multiply by
///     pixels-per-unit and `dt`; normalising here made the acceleration
///     threshold (0.95) meaningless and starved the pointer of speed.
fn shape_stick(lx: f32, ly: f32, m: &crate::config::MouseSettings, dead_zone: f32) -> (f32, f32) {
    let raw = (lx * lx + ly * ly).sqrt();
    if raw <= dead_zone || raw == 0.0 {
        return (0.0, 0.0);
    }
    // Direction from the *raw* reading, before any clamping, so the unit vector
    // is genuinely unit length. Deriving it from a clamped magnitude instead
    // inflates the result back past the clamp (32767 instead of max_zone).
    let mut ux = lx / raw;
    let mut uy = ly / raw;
    // Saturate at the configured max zone.
    let max_zone = if m.max_zone > 0.0 {
        m.max_zone.min(32767.0)
    } else {
        32767.0
    };
    let mag = raw.min(max_zone);

    // 8-way gate near the centre.
    let gate = (m.diagonal_range.max(0.0) / 100.0) * max_zone;
    if gate > 0.0 && mag < gate {
        // Snap to the nearest of 8 directions, preserving magnitude.
        // NOTE: atan2 takes (y, x) — passing (x, y) rotated every direction by
        // 90 degrees, so pushing the stick right moved the pointer up.
        let octant = (uy.atan2(ux) / std::f32::consts::FRAC_PI_4).round();
        let a = octant * std::f32::consts::FRAC_PI_4;
        ux = a.cos();
        uy = a.sin();
    }
    (ux * mag, uy * mag)
}

/// Pointer displacement for one frame, in pixels, in *stick* orientation.
///
/// The caller applies the screen-Y sign and the leftover bookkeeping. Kept
/// separate from `mouse_move` so stick direction, the cruise curve, AltSnap and
/// the legacy acceleration ramp can all be tested without a mouse or a
/// controller.
///
/// `accel` and `cruise_time` are read and updated in place; the returned value already includes
/// the carried `leftover` from the previous frame.
fn pointer_delta(
    axes: (f32, f32),
    m: &crate::config::MouseSettings,
    accel: &mut f32,
    cruise_time: &mut f64,
    dt: f64,
    leftover_x: f32,
    leftover_y: f32,
) -> (f32, f32) {
    let (x, y) = axes;
    let mag = (x * x + y * y).sqrt();
    if mag == 0.0 {
        *accel = 0.0;
        *cruise_time = 0.0;
        return (leftover_x, leftover_y);
    }
    let norm = (mag / 32767.0).min(1.0);

    // Radial cruise & sustained hold cruise curve (mirrors & enhances AMGP cruise acceleration).
    let zone = if m.modifier_zone > 0.0 {
        m.modifier_zone.min(32767.0)
    } else {
        32767.0
    };

    // Temporal cruise: holding stick deflection continuously ramps velocity
    // up to 1.6x over ~1.5s after an initial 350ms dead-time.
    let time_mult = if mag > zone {
        *cruise_time += dt;
        if *cruise_time > 0.35 {
            let t = ((*cruise_time - 0.35) / 1.5).min(1.0) as f32;
            1.0 + 0.6 * t * t * (3.0 - 2.0 * t) // smoothstep ramp from 1.0 up to 1.6x
        } else {
            1.0
        }
    } else {
        *cruise_time = (*cruise_time - dt * 2.5).max(0.0);
        1.0
    };

    // AltSnap: once the stick is pushed hard it becomes a precision tool.
    let snap = altsnap_factor(mag, m);

    // Smooth linear acceleration ramp when pushed past threshold.
    if norm > m.acceleration_threshold {
        *accel = (*accel + m.acceleration * dt as f32).min(m.acceleration);
    } else {
        *accel = (*accel - m.acceleration * 3.0 * dt as f32).max(0.0);
    }

    let base = m.speed + *accel;
    let total = base * time_mult * snap;
    let sx = if m.speed_x > 0.0 { m.speed_x } else { m.speed };
    let sy = if m.speed_y > 0.0 { m.speed_y } else { m.speed };
    // Per-axis speed: scale each component by its own speed ratio.
    let rx = (sx / m.speed.max(1.0)) * (x / 32767.0);
    let ry = (sy / m.speed.max(1.0)) * (y / 32767.0);

    (
        rx * total * dt as f32 + leftover_x,
        ry * total * dt as f32 + leftover_y,
    )
}

#[cfg(feature = "gui")]
pub(crate) fn pointer_preview_speed(
    deflection: f32,
    settings: &crate::config::MouseSettings,
    dead_zone: u16,
) -> f32 {
    let axes = shape_stick(deflection, 0.0, settings, dead_zone as f32);
    let mut accel = settings.acceleration;
    let mut cruise_time = 2.0;
    pointer_delta(axes, settings, &mut accel, &mut cruise_time, 1.0, 0.0, 0.0).0
}

/// Wheel ticks `(horizontal, vertical)` for one frame of scroll-stick input.
///
/// `MOUSEEVENTF_WHEEL` scrolls *up* for a positive value, and a normal stick
/// reports positive Y when pushed up, so the Y component passes straight
/// through. `flip_y` covers pads whose driver reports that axis already
/// inverted — without it, "push up" scrolls down.
///
/// Split out from the engine so the direction can be tested without a
/// controller, a mouse, or a window.
fn scroll_ticks(
    axes: (f32, f32),
    m: &crate::config::MouseSettings,
    zone: f32,
    dt: f64,
    flip_y: bool,
) -> (f32, f32) {
    let (x, y) = axes;
    let mag = (x * x + y * y).sqrt();
    if mag <= zone || mag == 0.0 {
        return (0.0, 0.0);
    }
    // Map the post-dead-zone deflection onto 0..1 so `wheel_speed` means
    // "ticks per second at full deflection".
    let mag = mag.min(32767.0);
    let norm = ((mag - zone) / (32767.0 - zone).max(1.0)).min(1.0);
    let mut ux = x / mag;
    let mut uy = y / mag;
    if m.scroll_four_way {
        // Snap to the nearest cardinal with 1.6:1 hysteresis to prevent diagonal drift
        if ux.abs() > uy.abs() * 1.6 {
            uy = 0.0;
        } else if uy.abs() > ux.abs() * 1.6 {
            ux = 0.0;
        }
    }
    let vx = if m.wheel_speed_x > 0.0 {
        m.wheel_speed_x
    } else {
        m.wheel_speed * 0.8
    };
    let vy = if m.wheel_speed_y > 0.0 {
        m.wheel_speed_y
    } else {
        m.wheel_speed
    };
    let ticks_y = if flip_y { -uy } else { uy } * norm * vy * dt as f32;
    let ticks_x = ux * norm * vx * dt as f32;
    (ticks_x, ticks_y)
}

/// The movement of a window, or of one of its sides, in one frame of stick
/// input. The feel (dead zone, curve, frame-time cap) is shared with the
/// on-screen keyboard; see [`crate::stick::delta`].
fn window_stick_delta(axes: (f32, f32), deadzone: f32, speed: f32, dt: f64) -> (f32, f32) {
    crate::stick::delta(axes, deadzone, speed, dt)
}

/// The window the layer worked on last, while it is still "the one being
/// handled". After a while the user has had time to aim at something else.
fn recently_used(
    recent: Option<(usize, std::time::Instant)>,
    now: std::time::Instant,
) -> Option<usize> {
    const STICKY_FOR: std::time::Duration = std::time::Duration::from_millis(1500);
    recent
        .filter(|(_, at)| now.saturating_duration_since(*at) < STICKY_FOR)
        .map(|(hwnd, _)| hwnd)
}

/// AltSnap speed multiplier for a given raw stick magnitude.
/// Pushing the stick hard turns it into a precision tool: the per-frame step
/// shrinks as deflection grows, so a fast drag stays smooth but can no longer
/// skip past a small target. The curve is continuous — exactly `1.0` at
/// `altsnap_zone` — so engaging AltSnap never causes a jump in pointer speed,
/// and it eases down to `altsnap_speed` at full deflection.
fn altsnap_factor(mag: f32, m: &crate::config::MouseSettings) -> f32 {
    if !m.altsnap_enabled || m.altsnap_zone <= 0.0 {
        return 1.0;
    }
    let z = m.altsnap_zone.min(32767.0);
    if mag <= z {
        return 1.0;
    }
    let t = ((mag - z) / (32767.0 - z).max(1.0)).clamp(0.0, 1.0);
    let s = t * t * (3.0 - 2.0 * t); // smoothstep: no kink at either end
    1.0 + (m.altsnap_speed.clamp(0.05, 1.0) - 1.0) * s
}

#[derive(Clone)]
struct DigitalEntry {
    def: PadBindingDef,
    is_down: bool,
    was_pressed: bool,
    repeat_down_tick: f64,
    repeat_last: f64,
}

#[derive(Clone)]
struct StickEntry {
    def: PadBindingDef,
}

#[derive(Default)]
struct MoveState {
    leftover_x: f32,
    leftover_y: f32,
    accel_accum: f32,
    cruise_time: f64,
    scroll_accum_x: f32,
    scroll_accum_y: f32,
    /// Smart-pointer slowdown currently applied, 0 (none) to 1 (full); eased
    /// so the pointer never jerks when it enters or leaves a target.
    target_slow: f32,
}

/// How much the smart pointer should slow down, 0..1, for a stick deflection
/// `norm` (0..1). Fine aiming over a target gets the full slowdown; it fades
/// out as the stick nears full tilt, so a deliberate sweep is never held back.
fn target_slowdown(norm: f32, over_target: bool) -> f32 {
    if !over_target {
        return 0.0;
    }
    let t = ((norm - 0.6) / 0.35).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// Move `current` toward `target` with a ~60 ms time constant.
fn ease_toward(current: f32, target: f32, dt: f64) -> f32 {
    let k = (dt as f32 / 0.06).clamp(0.0, 1.0);
    current + (target - current) * k
}

/// A command a binding can raise for the engine to apply on the next frame.
#[derive(Clone, Debug)]
pub enum PendingCommand {
    ToggleEnabled,
    ActivateProfile(String),
    /// `true` = next profile, `false` = previous.
    CycleProfile(bool),
    ToggleDragLock,
}

/// The engine-level command an action implies, if any. Everything else is
/// handled immediately inside `on_pressed`.
fn command_for(action: &Action) -> Option<PendingCommand> {
    match action {
        Action::ToggleEnabled => Some(PendingCommand::ToggleEnabled),
        Action::ActivateProfile(name) => Some(PendingCommand::ActivateProfile(name.clone())),
        Action::NextProfile => Some(PendingCommand::CycleProfile(true)),
        Action::PrevProfile => Some(PendingCommand::CycleProfile(false)),
        Action::ToggleDragLock => Some(PendingCommand::ToggleDragLock),
        _ => None,
    }
}

/// What a button does while the window layer is held (both bumpers down).
/// Pure so the mapping is unit-tested without a controller.
fn window_layer_action(button: u16) -> Option<Action> {
    Some(match button {
        B_A => Action::WindowToggleTopmost,
        B_B => Action::WindowCloseUnderCursor,
        B_X => Action::WindowToggleRoll,
        B_Y => Action::WindowCycleTransparency,
        B_START => Action::WindowToggleMaximizeUnderCursor,
        B_DPAD_LEFT => Action::SnapWindowLeft,
        B_DPAD_RIGHT => Action::SnapWindowRight,
        B_DPAD_UP => Action::MaximizeWindow,
        B_DPAD_DOWN => Action::MinimizeWindow,
        _ => return None,
    })
}

/// Does this window action move, resize, roll up or close the window?
///
/// Such an action cannot be combined with a stick gesture: the gesture state
/// still holds the old rectangle and would ask the window straight back to
/// where it was. The gesture is ended instead, so the action wins.
fn window_action_changes_geometry(action: &Action) -> bool {
    matches!(
        action,
        Action::SnapWindowLeft
            | Action::SnapWindowRight
            | Action::MaximizeWindow
            | Action::MinimizeWindow
            | Action::WindowCloseUnderCursor
            | Action::WindowToggleRoll
            | Action::WindowToggleMaximizeUnderCursor
            | Action::WindowMinimizeUnderCursor
            | Action::WindowSnapTopLeft
            | Action::WindowSnapTopRight
            | Action::WindowSnapBottomLeft
            | Action::WindowSnapBottomRight
    )
}

/// A saved profile is addressed by a bare file stem. Anything that could escape
/// the profiles folder (a separator, `..`, a drive letter or an absolute path)
/// is rejected, since names come from bindings and profile files.
fn profile_stem_is_safe(stem: &str) -> bool {
    let mut parts = std::path::Path::new(stem).components();
    matches!(parts.next(), Some(std::path::Component::Normal(_))) && parts.next().is_none()
}

/// The profile after (or before) `current` in `stems`, wrapping around.
/// An unknown current profile starts from the first entry.
fn step_profile<'a>(stems: &'a [String], current: &str, forward: bool) -> &'a str {
    if stems.is_empty() {
        return crate::profiles::DEFAULT_NAME;
    }
    let n = stems.len();
    let next = match stems.iter().position(|s| s.eq_ignore_ascii_case(current)) {
        Some(i) if forward => (i + 1) % n,
        Some(i) => (i + n - 1) % n,
        None => 0,
    };
    &stems[next]
}

pub struct Engine {
    xinput: w32::XInputApi,
    key: KeyPresser,
    config: Config,
    /// `--trace-pad`: print a diagnostic line about once a second.
    trace_pad: bool,
    last_trace: std::time::Instant,
    /// Engine-level commands raised by a binding (enable toggle, profile
    /// activation). Applied at the top of `update` so the rest of the frame
    /// sees consistent state.
    pending_command: Option<PendingCommand>,
    /// The profile the user chose (from config.json, Settings or a profile
    /// button). Auto-switching overrides it temporarily and always returns here.
    base_profile: String,
    base_bindings: Vec<PadBindingDef>,
    /// The profile selected by a process rule, while one is in effect.
    auto_profile: Option<String>,
    /// The user switched profiles from the controller since the last load, so
    /// the choice must be written back on exit.
    manual_profile_changed: bool,
    /// Held inputs are already released; skips repeating the release on every
    /// frame while disabled, paused or disconnected.
    quiesced: bool,
    /// Lowest battery level already warned about for this connection.
    battery_warned: bool,
    next_battery_check: f64,
    /// Earliest time to look for a controller on another XInput slot.
    next_slot_scan: f64,
    /// PlayStation, Switch Pro and generic controllers, used while no XInput
    /// pad is connected.
    generic: crate::gamepads::GenericPads,
    /// Name of the controller in use, for status displays.
    pad_name: String,
    /// Last battery reading `(type, level)`, refreshed by the input loop so
    /// status readers never query the controller while holding the lock.
    battery_cache: Option<(u8, u8)>,
    digital: Vec<DigitalEntry>,
    left_stick: Vec<StickEntry>,
    right_stick: Vec<StickEntry>,
    current_mods: u8,
    next_mods: u8,
    move_state: MoveState,
    was_connected: bool,
    /// Shared show/hide flag for the on-screen virtual keyboard overlay.
    vk_visible: Option<Arc<AtomicBool>>,
    /// Shared controller -> keyboard navigation feed (used when the OSK is up).
    vk_nav: Option<Arc<Mutex<VkNav>>>,
    // Navigation-mode edge/repeat state.
    nav_active: bool,
    nav_prev_buttons: u16,
    nav_suppress_buttons: u16,
    nav_was_moving: bool,
    nav_cooldown: f64,
    nav_was_moving_right: bool,
    nav_right_cooldown: f64,
    /// Whether the task switcher is taking the input over right now.
    switcher_active: bool,
    /// Previous analog trigger values, so a pull past the threshold is one edge.
    nav_prev_left_trigger: u8,
    nav_prev_right_trigger: u8,
    /// Pending stick press, allowing L3+R3 in either order within 120 ms.
    nav_stick_chord: KeyboardStickChord,
    /// Overrides the real gamepad when set (`--inject-pad`).
    ///
    /// This exists so the input pipeline can be verified end-to-end on a
    /// machine with no controller attached, and so a regression in stick
    /// direction is caught by a test instead of by the user noticing.
    injected: Option<w32::XINPUT_GAMEPAD>,
    /// Mouse left-click drag-lock state.
    pub drag_locked: bool,
    /// Active haptic rumble expiration timestamp (steady seconds).
    rumble_until: f64,
    /// Guide button hold timer for wireless power off.
    guide_press_start: Option<f64>,
    guide_hold_powered_off: bool,
    /// Current frame Left Trigger analog value (0..255).
    current_lt: u8,
    /// Navigation mode hold-to-repeat tracking for Backspace and Space
    nav_backspace_down: f64,
    nav_backspace_next: f64,
    nav_space_down: f64,
    nav_space_next: f64,
    nav_caret_left_down: f64,
    nav_caret_left_next: f64,
    nav_caret_right_down: f64,
    nav_caret_right_next: f64,
    switcher_prev_buttons: u16,
    switcher_was_moving: bool,
    switcher_cooldown: f64,
    /// Both bumpers held: the pad temporarily becomes a window-management
    /// layer (right stick moves, left stick resizes, face buttons act).
    window_layer: bool,
    window_prev_buttons: u16,
    /// Buttons held when the layer closed, ignored until released so they
    /// cannot leak into the normal bindings.
    window_suppress_buttons: u16,
    /// Each stick must return to centre once after entering the layer, so a
    /// stick already deflected cannot grab a window the instant the bumpers
    /// go down. They are tracked apart: steering the pointer with the left
    /// stick while entering must not stop the right stick from moving a
    /// window (and the other way round).
    window_drag_armed: bool,
    window_resize_armed: bool,
    toggle_chord_down: bool,
    nav_grid_active: bool,
    nav_mouse_down: bool,
    last_cursor_pos: Option<(i32, i32)>,
    was_fullscreen_paused: bool,
    stick_drag_state: Option<StickDragState>,
    stick_resize_state: Option<StickResizeState>,
    /// After a window disappears mid-gesture, the stick is usually still
    /// deflected. Refuse new grabs briefly so it cannot instantly latch onto
    /// whatever window is now under the parked pointer.
    window_grab_blocked_until: std::time::Instant,
    /// The window the layer worked on last, and when it was let go.
    ///
    /// Letting go leaves the pointer on that window, so the next stick push
    /// almost always means "carry on with this one". Looking under the pointer
    /// again would pick whatever window is on top at that point, which can be
    /// a different one, and the drag would appear to jump to it.
    recent_window: Option<(usize, std::time::Instant)>,
    missed_polls: u32,
}

/// How the requests to a window are kept in step with the window.
///
/// A window that belongs to another program is asked to move through a
/// posted request, so the request is carried out when that program next
/// looks at its messages. Asking every frame would pile requests up
/// behind a program that is slow to move its window, and the window would
/// fall further and further behind while it was being dragged.
///
/// So the window is only asked again once it has got there.
#[derive(Clone, Debug)]
struct WindowSync {
    /// The rectangle the window was last asked to be at.
    asked: (i32, i32, i32, i32),
    /// The rectangle the window was last seen at.
    seen: (i32, i32, i32, i32),
    /// Whether anything has been asked for yet.
    asked_once: bool,
    /// When the window last failed to move.
    waiting_since: Option<std::time::Instant>,
}

impl WindowSync {
    fn new(rect: (i32, i32, i32, i32)) -> WindowSync {
        WindowSync {
            asked: rect,
            seen: rect,
            asked_once: false,
            waiting_since: None,
        }
    }

    /// Has the window caught up with the last request?
    ///
    /// Returns true when the window may be asked again. A window that
    /// has not moved for a quarter of a second is taken to be refusing:
    /// either the program will not move it, or it will not take a size
    /// that big. The caller then takes the window where it actually is
    /// and carries on from there, so that the request does not run away
    /// from the window.
    fn ready(&mut self, actual: (i32, i32, i32, i32)) -> (bool, bool) {
        let changed = actual != self.seen;
        self.seen = actual;
        if changed {
            self.waiting_since = None;
        } else if self.waiting_since.is_none() {
            self.waiting_since = Some(std::time::Instant::now());
        }
        let stalled = self
            .waiting_since
            .map(|since| since.elapsed() > std::time::Duration::from_millis(250))
            .unwrap_or(false);
        // The window is where it was asked to be: it is ready for the
        // next request.
        let caught_up = actual == self.asked;
        (!self.asked_once || caught_up || stalled, stalled)
    }
}

struct StickDragState {
    hwnd: usize,
    motion: crate::window_motion::WindowMotion,
    display_timing: crate::platform::WindowDisplayTiming,
    /// Where the window was when it was picked up, so Back can put it back.
    start: (i32, i32, i32, i32),
    /// A maximized window is restored to be moved; Back puts it back.
    was_zoomed: bool,
    pos_x: f32,
    pos_y: f32,
    width: i32,
    height: i32,
    /// Invisible resize border of the window, per side. Snapping the outer
    /// rectangle to a screen edge would leave a gap; the visible edge is
    /// what has to line up.
    borders: (i32, i32, i32, i32),
    /// Where the pointer was last warped to while the window was moved.
    /// Warping it on every frame churns the whole desktop's mouse input;
    /// it only has to stay near the window.
    last_warp: Option<(i32, i32)>,
    /// How long the stick has been inside the release threshold, so a
    /// sweep through the centre does not put the window down.
    release: crate::stick::ReleaseTimer,
    /// Whether each axis was lined up with a screen edge on the last frame.
    /// A held edge has to be pulled out a little further than a fresh one,
    /// so a nudge does not tear the window off the edge.
    magnet_hold: (bool, bool),
    /// How the requests to the window are kept in step with it.
    sync: WindowSync,
}

/// The sides of a window that a controller resize is moving.
///
/// They are chosen when the window is picked up, from the direction the
/// stick was pushed, and then stay put for the gesture: the window is
/// grabbed by a corner or an edge the way a border is grabbed with a
/// mouse. Pushing the stick away from the window grows it, pulling back
/// shrinks it. Returning the stick to the middle lets go; a new push picks
/// a new corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ResizeEdges {
    left: bool,
    top: bool,
    right: bool,
    bottom: bool,
}

impl ResizeEdges {
    fn any(self) -> bool {
        self.left || self.top || self.right || self.bottom
    }

    /// The overlay's order: left, top, right, bottom.
    fn overlay(self) -> (bool, bool, bool, bool) {
        (self.left, self.top, self.right, self.bottom)
    }

    /// Which sides the initial push grabs.
    ///
    /// A cardinal push takes one side. A diagonal push (neither axis more
    /// than 1.5 times the other) takes the corner between them. Raw XInput
    /// Y grows upwards, so pushing up grabs the top side.
    fn from_stick(x: f32, y: f32) -> Option<Self> {
        let ax = x.abs();
        let ay = y.abs();
        if ax == 0.0 && ay == 0.0 {
            return None;
        }
        let horizontal = ay <= ax * 1.5;
        let vertical = ax <= ay * 1.5;
        let mut edges = Self::default();
        if horizontal {
            edges.right = x > 0.0;
            edges.left = x < 0.0;
        }
        if vertical {
            edges.top = y > 0.0;
            edges.bottom = y < 0.0;
        }
        edges.any().then_some(edges)
    }
}

#[derive(Clone, Debug)]
struct StickResizeState {
    hwnd: usize,
    /// The window's outer rectangle as the last request left it.
    rect: (f32, f32, f32, f32),
    /// The sides the stick grabbed, fixed for the gesture.
    edges: ResizeEdges,
    /// The farthest each visible side may travel: the screen edge, or
    /// where the side already was if the window arrived larger than the
    /// screen. A side may always be pulled inward from this.
    limits: (f32, f32, f32, f32),
    /// Where the window was before the resize, for Back.
    origin: (i32, i32, i32, i32),
    /// A maximized window is restored to be resized; Back puts it back.
    was_zoomed: bool,
    /// The invisible resize border, so the visible frame is what meets the
    /// screen and what the outline draws.
    borders: (i32, i32, i32, i32),
    /// The outline last sent, and when the next one may be sent. The
    /// overlay repaints a whole window, so it is not fed at 125 Hz.
    outline: Option<(i32, i32, i32, i32)>,
    next_outline: std::time::Instant,
    /// How long the stick has been inside the release threshold, so a
    /// sweep through the centre does not put the window down.
    release: crate::stick::ReleaseTimer,
    /// How the requests to the window are kept in step with it.
    sync: WindowSync,
}

static PENDING_RUMBLE: Mutex<Option<(u16, u16, f64)>> = Mutex::new(None);

/// Trigger a brief tactile rumble pulse from any thread (keyboard, voice, radial menu).
#[allow(dead_code)]
pub fn trigger_haptic(left: u16, right: u16, duration_secs: f64) {
    if let Ok(mut lock) = PENDING_RUMBLE.lock() {
        *lock = Some((left, right, duration_secs));
    }
}

impl Engine {
    pub fn new(xinput: w32::XInputApi, config: Config) -> Engine {
        let base_profile = config.active_profile.clone();
        let base_bindings = config.bindings.clone();
        let mut eng = Engine {
            xinput,
            key: KeyPresser::new(),
            config,
            trace_pad: false,
            last_trace: std::time::Instant::now() - std::time::Duration::from_secs(10),
            pending_command: None,
            base_profile,
            base_bindings,
            auto_profile: None,
            manual_profile_changed: false,
            quiesced: true,
            battery_warned: false,
            next_battery_check: 0.0,
            battery_cache: None,
            next_slot_scan: 0.0,
            generic: crate::gamepads::GenericPads::default(),
            pad_name: String::new(),
            digital: Vec::new(),
            left_stick: Vec::new(),
            right_stick: Vec::new(),
            current_mods: 0,
            next_mods: 0,
            move_state: MoveState::default(),
            was_connected: false,
            vk_visible: None,
            vk_nav: None,
            nav_active: false,
            nav_prev_buttons: 0,
            nav_suppress_buttons: 0,
            nav_was_moving: false,
            nav_cooldown: 0.0,
            switcher_active: false,
            nav_was_moving_right: false,
            nav_right_cooldown: 0.0,
            nav_prev_left_trigger: 0,
            nav_prev_right_trigger: 0,
            nav_stick_chord: KeyboardStickChord::default(),
            injected: None,
            drag_locked: false,
            rumble_until: 0.0,
            guide_press_start: None,
            guide_hold_powered_off: false,
            current_lt: 0,
            nav_backspace_down: 0.0,
            nav_backspace_next: 0.0,
            nav_space_down: 0.0,
            nav_space_next: 0.0,
            nav_caret_left_down: 0.0,
            nav_caret_left_next: 0.0,
            nav_caret_right_down: 0.0,
            nav_caret_right_next: 0.0,
            switcher_prev_buttons: 0,
            switcher_was_moving: false,
            switcher_cooldown: 0.0,
            window_layer: false,
            window_prev_buttons: 0,
            window_suppress_buttons: 0,
            window_drag_armed: false,
            window_resize_armed: false,
            window_grab_blocked_until: std::time::Instant::now(),
            recent_window: None,
            toggle_chord_down: false,
            nav_grid_active: false,
            nav_mouse_down: false,
            last_cursor_pos: None,
            was_fullscreen_paused: false,
            stick_drag_state: None,
            stick_resize_state: None,
            missed_polls: 0,
        };
        eng.generic.set_overrides(pad_overrides(&eng.config));
        eng.rebuild_bindings();
        eng
    }

    /// Provide the shared virtual-keyboard visibility flag (set by main).
    #[allow(dead_code)]
    pub fn set_vk_handle(&mut self, flag: Arc<AtomicBool>) {
        self.vk_visible = Some(flag);
    }

    /// Enable the `--trace-pad` diagnostic.
    pub fn set_trace_pad(&mut self, on: bool) {
        self.trace_pad = on;
    }

    /// Replace the real gamepad with a fixed synthetic state.
    ///
    /// Used by `--inject-pad` and by tests: it lets the whole input pipeline be
    /// exercised with no controller attached, so a direction regression shows
    /// up as a failing test rather than as "the mouse is the wrong way round".
    pub fn set_injected_gamepad(&mut self, gp: Option<w32::XINPUT_GAMEPAD>) {
        self.injected = gp;
    }

    /// Provide the shared keyboard-navigation feed (set by main).
    #[allow(dead_code)]
    pub fn set_vk_nav(&mut self, nav: Arc<Mutex<VkNav>>) {
        self.vk_nav = Some(nav);
    }

    /// (Re)build the runtime binding tables from `self.config.bindings`.
    fn rebuild_bindings(&mut self) {
        let mut bindings = if self.config.bindings.is_empty() {
            default_profile()
        } else {
            self.config.bindings.clone()
        };
        bindings.sort_by_key(|b| std::cmp::Reverse(b.modifier.is_some()));
        // Compatibility with old files: the first binding in each layer wins.
        let mut seen = std::collections::HashSet::new();
        bindings.retain(|b| seen.insert((b.input, b.modifier)));
        let mut digital: Vec<DigitalEntry> = bindings
            .iter()
            .filter(|b| !b.input.is_stick())
            .cloned()
            .map(|def| DigitalEntry {
                def,
                is_down: false,
                was_pressed: false,
                repeat_down_tick: 0.0,
                repeat_last: 0.0,
            })
            .collect();
        // Sort by (input, modifier descending) — matches the original ordering.
        digital.sort_by_key(|e| {
            let rank = if e.def.modifier.is_some() { 0u8 } else { 1u8 };
            (e.def.input as u8, rank)
        });
        self.digital = digital;
        self.left_stick = bindings
            .iter()
            .filter(|b| b.input == Input::LeftStick)
            .cloned()
            .map(|def| StickEntry { def })
            .collect();
        self.right_stick = bindings
            .iter()
            .filter(|b| b.input == Input::RightStick)
            .cloned()
            .map(|def| StickEntry { def })
            .collect();
    }

    /// Replace the active config (from the settings UI) and rebuild bindings.
    pub fn apply_config(&mut self, config: Config) {
        // Release anything currently held so state matches the new config.
        self.release_all_if_needed();
        self.generic.set_overrides(pad_overrides(&config));
        self.base_profile = config.active_profile.clone();
        self.base_bindings = config.bindings.clone();
        self.auto_profile = None;
        self.manual_profile_changed = false;
        self.config = config;
        self.rebuild_bindings();
        crate::altsnap::update_config(&self.config.altsnap);
        crate::osd::set_language(&self.config.gui_language);
        #[cfg(feature = "gui")]
        crate::vkeyboard::update_prefs(self.config.keyboard.clone());
    }

    pub fn apply_disk_config(&mut self, mut fresh: Config, previous: &Config) {
        let keep_profile = fresh.active_profile == previous.active_profile
            && fresh.bindings == previous.bindings
            && fresh.profile_revision == previous.profile_revision;
        let manually_changed = self.manual_profile_changed;
        let automatic = keep_profile
            .then(|| {
                self.auto_profile
                    .clone()
                    .map(|name| (name, self.config.bindings.clone()))
            })
            .flatten();
        if fresh.enabled == previous.enabled && fresh.enabled_revision == previous.enabled_revision
        {
            fresh.enabled = self.config.enabled;
        }
        if keep_profile {
            fresh.active_profile = self.base_profile.clone();
            fresh.bindings = self.base_bindings.clone();
        }
        self.apply_config(fresh);
        if keep_profile {
            self.manual_profile_changed = manually_changed;
            if let Some((name, bindings)) = automatic {
                self.set_auto_profile(&name, bindings);
            }
        }
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Swap the live bindings, keeping every other setting.
    fn load_bindings(&mut self, stem: &str, bindings: Vec<PadBindingDef>) {
        self.release_all_if_needed();
        self.config.active_profile = stem.to_string();
        self.config.bindings = bindings;
        self.rebuild_bindings();
    }

    /// Make `stem` the user's chosen profile, keeping the rest of the settings.
    ///
    /// Only the bindings and the recorded profile name change, so mouse speed,
    /// dead zones and keyboard preferences survive a switch.
    pub fn set_profile(&mut self, stem: &str, bindings: Vec<PadBindingDef>) {
        let stem = if stem == crate::profiles::DEFAULT_NAME {
            ""
        } else {
            stem
        };
        self.base_profile = stem.to_string();
        self.base_bindings = bindings.clone();
        self.auto_profile = None;
        self.manual_profile_changed = true;
        self.load_bindings(stem, bindings);
    }

    /// Temporarily use a profile selected by a process rule.
    pub fn set_auto_profile(&mut self, stem: &str, bindings: Vec<PadBindingDef>) {
        self.auto_profile = Some(stem.to_string());
        self.load_bindings(stem, bindings);
    }

    /// Leave the process-rule profile and return to the user's choice.
    pub fn clear_auto_profile(&mut self) {
        if self.auto_profile.take().is_some() {
            let (stem, bindings) = (self.base_profile.clone(), self.base_bindings.clone());
            self.load_bindings(&stem, bindings);
        }
    }

    /// The process-rule profile currently in effect, if any.
    pub fn auto_profile(&self) -> Option<&str> {
        self.auto_profile.as_deref()
    }

    /// The user's chosen profile when it was changed from the controller since
    /// the configuration was loaded; `None` when config.json is already right.
    pub fn changed_base_profile(&self) -> Option<(String, Vec<PadBindingDef>)> {
        self.manual_profile_changed
            .then(|| (self.base_profile.clone(), self.base_bindings.clone()))
    }

    /// Switch to a saved profile by file stem, as the user's choice.
    fn activate_named_profile(&mut self, stem: &str) -> Result<(), String> {
        if stem.is_empty() || stem == crate::profiles::DEFAULT_NAME {
            self.set_profile("", default_profile());
            return Ok(());
        }
        if !profile_stem_is_safe(stem) {
            return Err(format!("invalid profile name '{stem}'"));
        }
        let path = crate::config::profiles_dir().join(format!("{stem}.json"));
        let profile = crate::profiles::load(&path)?;
        self.set_profile(stem, profile.bindings);
        Ok(())
    }

    /// Step through Default and the saved profiles in file-name order.
    fn cycle_profile(&mut self, forward: bool) {
        let mut stems: Vec<String> = crate::profiles::list(&crate::config::profiles_dir())
            .into_iter()
            .filter(|p| !p.legacy)
            .filter_map(|p| p.path.file_stem().map(|s| s.to_string_lossy().to_string()))
            .collect();
        stems.sort_by_key(|s| s.to_lowercase());
        stems.insert(0, crate::profiles::DEFAULT_NAME.to_string());
        let current = if self.base_profile.is_empty() {
            crate::profiles::DEFAULT_NAME
        } else {
            self.base_profile.as_str()
        };
        let next = step_profile(&stems, current, forward).to_string();
        match self.activate_named_profile(&next) {
            Ok(()) => crate::osd::show_profile(&next),
            Err(error) => {
                crate::platform::log_debug(&format!("[engine] profile switch failed: {error}"))
            }
        }
    }

    pub fn set_enabled(&mut self, on: bool) {
        if self.config.enabled != on {
            self.config.enabled = on;
            if !on {
                self.xinput.stop_all_vibration();
                self.rumble_until = 0.0;
                self.release_all_if_needed();
            }
        }
    }

    pub fn toggle_enabled(&mut self) -> bool {
        let next = !self.config.enabled;
        self.set_enabled(next);
        self.rumble_pulse(20000, 25000, 0.12);
        crate::osd::show_engine_status(next);
        next
    }

    pub fn is_enabled(&self) -> bool {
        self.config.enabled
    }

    #[cfg_attr(not(feature = "gui"), allow(dead_code))] // used by the settings window
    pub fn is_connected(&self) -> bool {
        self.xinput
            .get_state(self.config.controller.controller_index)
            .is_some()
    }

    /// (battery_type, battery_level) for the active controller, if available.
    #[cfg_attr(not(feature = "gui"), allow(dead_code))] // used by the settings window
    pub fn battery_info(&self) -> Option<(u8, u8)> {
        self.xinput
            .battery(self.config.controller.controller_index)
            .map(|b| (b.BatteryType, b.BatteryLevel))
    }

    /// Read raw gamepad state for the settings visualizer. Its controller slot
    /// comes from the background process snapshot, which may have auto-scanned
    /// to another slot since this process started.
    #[allow(dead_code)]
    pub fn gamepad_state_for(&self, index: u32) -> Option<w32::XINPUT_GAMEPAD> {
        self.xinput.get_state(index).map(|s| s.Gamepad)
    }

    /// Live state of whichever controller is connected — XInput first, else a
    /// PlayStation, Switch Pro or generic pad — with its name (settings view).
    #[cfg_attr(not(feature = "gui"), allow(dead_code))]
    pub fn preview_pad(&mut self, index: u32) -> Option<(w32::XINPUT_GAMEPAD, String)> {
        if let Some(s) = self.xinput.get_state(index) {
            return Some((s.Gamepad, "Xbox controller (XInput)".to_string()));
        }
        let gp = self.generic.poll(crate::steady_seconds())?;
        Some((gp, self.generic.active_name().unwrap_or_default()))
    }

    /// An XInput pad is in use: hand back any non-XInput controller.
    fn use_xinput_pad(&mut self) {
        if self.pad_name != "Xbox controller (XInput)" {
            self.generic.release();
            self.pad_name = "Xbox controller (XInput)".to_string();
        }
    }

    /// Connection state as last seen by the input loop (no controller query).
    pub fn connected_cached(&self) -> bool {
        self.was_connected
    }

    pub fn runtime_status(&self) -> crate::runtime_status::RuntimeStatus {
        // Cached values only: this runs on the status thread every 250 ms, and
        // querying the controller here would stall the input loop meanwhile.
        let connected = self.was_connected;
        let enabled = self.is_enabled();
        let fullscreen_paused = self.fullscreen_paused();
        let active_profile = if self.config.active_profile.is_empty() {
            crate::profiles::DEFAULT_NAME.to_string()
        } else {
            self.config.active_profile.clone()
        };
        crate::runtime_status::RuntimeStatus {
            mode: crate::runtime_status::RuntimeMode::from_state(
                connected,
                enabled,
                fullscreen_paused,
            ),
            enabled,
            connected,
            controller_index: self.config.controller.controller_index,
            active_profile,
            battery_level: self
                .battery_cache
                .filter(|(kind, _)| battery_has_level(*kind))
                .map(|(_, level)| level),
            battery_wired: self
                .battery_cache
                .is_some_and(|(kind, _)| kind == BATTERY_TYPE_WIRED),
            controller_name: if connected {
                self.pad_name.clone()
            } else {
                String::new()
            },
        }
    }

    /// Reload settings+bindings from disk and apply them.
    pub fn reload_from_disk(&mut self, path: &std::path::Path) -> Result<(), String> {
        let fresh = Config::try_load(path)?;
        self.apply_config(fresh);
        Ok(())
    }

    /// Trigger a brief haptic rumble pulse if haptic feedback is enabled.
    pub fn rumble_pulse(&mut self, left: u16, right: u16, duration: f64) {
        if !self.config.controller.haptic_feedback
            || !self.config.enabled
            || self.fullscreen_paused()
            || self.generic.is_active()
            || self.injected.is_some()
        {
            return;
        }
        let idx = self.config.controller.controller_index;
        self.xinput.pulse_vibration(
            idx,
            left,
            right,
            duration,
            self.config.disable_in_fullscreen,
            &self.config.fullscreen_exceptions,
        );
        self.rumble_until = crate::steady_seconds() + duration;
    }

    /// Apply a command raised by a binding during the previous frame.
    ///
    /// `ToggleEnabled` is deliberately honoured even while the engine is
    /// disabled, which is what makes the reference profile's Select+Start
    /// chord able to switch the profile back on.
    fn apply_pending_command(&mut self) {
        let Some(cmd) = self.pending_command.take() else {
            return;
        };
        match cmd {
            PendingCommand::ToggleEnabled => {
                self.toggle_enabled();
            }
            PendingCommand::ActivateProfile(name) => match self.activate_named_profile(&name) {
                Ok(()) => {
                    crate::osd::show_profile(&name);
                    self.rumble_pulse(15000, 15000, 0.06);
                }
                Err(error) => {
                    crate::osd::show_info(
                        "⚠",
                        &crate::osd::tr("Profile not found", "الملف غير موجود"),
                        &name,
                    );
                    crate::platform::log_debug(&format!(
                        "[engine] activate '{name}' failed: {error}"
                    ));
                }
            },
            PendingCommand::CycleProfile(forward) => {
                self.cycle_profile(forward);
                self.rumble_pulse(15000, 15000, 0.06);
            }
            PendingCommand::ToggleDragLock => {
                self.drag_locked = !self.drag_locked;
                if self.drag_locked {
                    mouse::button_down(crate::mouse::MouseButton::Left);
                    self.rumble_pulse(18000, 22000, 0.08);
                } else {
                    mouse::button_up(crate::mouse::MouseButton::Left);
                    self.rumble_pulse(10000, 12000, 0.04);
                }
                crate::osd::show_drag_lock(self.drag_locked);
            }
        }
    }

    /// `--trace-pad`: report, once per second, *why* input is or is not
    /// reaching the bindings. Every gate that can silently swallow input is
    /// named, because "the mouse does nothing" is otherwise undiagnosable.
    fn trace_gate(&mut self) {
        if !self.trace_pad || self.last_trace.elapsed() < std::time::Duration::from_secs(1) {
            return;
        }
        self.last_trace = std::time::Instant::now();
        let idx = self.config.controller.controller_index;
        let fs = crate::platform::is_fullscreen_cached();
        let rc = self.xinput.state_rc(idx);
        let state = self.xinput.get_state(idx);
        match state {
            Some(s) => {
                let g = s.Gamepad;
                (g.wButtons, g.sThumbLX, g.sThumbLY)
            }
            None => {
                // rc 0 = success, 1167 = ERROR_DEVICE_NOT_CONNECTED.
                println!(
                    "[pad] slot {idx} via {}: rc={rc} ({}) enabled={} fullscreen={} -> input blocked",
                    self.xinput.dll_name,
                    if rc == 1167 { "device not connected" } else { "see XInput docs" },
                    self.config.enabled,
                    fs
                );
                return;
            }
        };
        let dz = self.config.controller.left_stick_dead_zone;
        let dz2 = self.config.controller.right_stick_dead_zone;
        // The match above already succeeded, so this cannot be None.
        let g = self
            .xinput
            .get_state(idx)
            .map(|s| s.Gamepad)
            .unwrap_or_default();
        let mag = ((g.sThumbLX as f32).powi(2) + (g.sThumbLY as f32).powi(2)).sqrt();
        let rmag = ((g.sThumbRX as f32).powi(2) + (g.sThumbRY as f32).powi(2)).sqrt();
        println!(
            "[pad] slot {idx} via {}: enabled={} fullscreen={fs} buttons=0x{:04X} \
             L=({},{}) magL={mag:.0}/dz={dz}  R=({},{}) magR={rmag:.0}/dz={dz2} \
             binds L={} R={}",
            self.xinput.dll_name,
            self.config.enabled,
            g.wButtons,
            g.sThumbLX,
            g.sThumbLY,
            g.sThumbRX,
            g.sThumbRY,
            self.left_stick.len(),
            self.right_stick.len(),
        );
    }

    /// Run one frame. Returns quickly if no pad is connected/enabled.
    pub fn update(&mut self, now: f64, dt: f64) {
        self.apply_pending_command();
        self.trace_gate();

        if self.fullscreen_paused() {
            w32::abandon_vibration();
            self.rumble_until = 0.0;
        }
        // Process thread-safe haptic rumble requests
        if let Ok(mut pending) = PENDING_RUMBLE.lock() {
            if let Some((l, r, d)) = pending.take() {
                self.rumble_pulse(l, r, d);
            }
        }

        // Handle active haptic rumble pulse timer
        if self.rumble_until > 0.0 && now >= self.rumble_until {
            self.xinput.stop_all_vibration();
            self.rumble_until = 0.0;
        }

        let mut idx = self.config.controller.controller_index;
        let gp = match self.injected {
            Some(g) => {
                self.missed_polls = 0;
                g
            }
            None => match self.xinput.get_state(idx) {
                Some(s) => {
                    self.missed_polls = 0;
                    self.quiesced = false;
                    self.use_xinput_pad();
                    s.Gamepad
                }
                None => {
                    // Debounce transient wireless / Bluetooth packet dropouts:
                    // If we were connected, tolerate up to 125 consecutive missed polls (~1000ms)
                    // before declaring the pad disconnected or scanning other slots.
                    // To prevent runaway mouse or stuck keys during a brief dropout, release held
                    // inputs after 10 polls (~80ms), but keep was_connected = true.
                    if debounce_xinput(
                        self.was_connected,
                        self.generic.is_active(),
                        self.missed_polls,
                    ) {
                        self.missed_polls += 1;
                        if self.missed_polls > 10 {
                            self.quiesce();
                        }
                        return;
                    }
                    self.missed_polls = 0;

                    // Auto-scan the other slots for a replacement pad. Polling an
                    // empty XInput slot is slow, so scan at most twice a second.
                    let mut found = None;
                    let scan_due = now >= self.next_slot_scan
                        || (self.was_connected && !self.generic.is_active());
                    if scan_due {
                        self.next_slot_scan = now + 0.5;
                    }
                    for slot in (0..4).filter(|_| scan_due) {
                        if slot != idx {
                            if let Some(s) = self.xinput.get_state(slot) {
                                found = Some((slot, s.Gamepad));
                                break;
                            }
                        }
                    }
                    if let Some((new_slot, g)) = found {
                        // A replacement pad must not inherit held inputs or a
                        // recovery chord from the controller that disappeared.
                        self.release_all_if_needed();
                        self.quiesced = false;
                        self.toggle_chord_down = false;
                        self.config.controller.controller_index = new_slot;
                        idx = new_slot;
                        self.use_xinput_pad();
                        g
                    } else if let Some(g) = (scan_due || self.generic.is_active())
                        .then(|| self.generic.poll(now))
                        .flatten()
                    {
                        self.quiesced = false;
                        // No XInput pad on any slot: a PlayStation, Switch Pro
                        // or generic controller drives the same pipeline. A
                        // third-party Xbox-mode pad is also visible to the
                        // joystick API, so this waits for a full XInput scan
                        // that found nothing rather than grabbing that pad
                        // with the wrong layout between scans.
                        if let Some(name) = self.generic.active_name() {
                            if self.pad_name != name {
                                crate::platform::log_debug(&format!("[engine] using {name}"));
                                self.pad_name = name;
                            }
                        }
                        g
                    } else {
                        if self.was_connected {
                            crate::platform::log_debug("[engine] All controllers disconnected");
                            self.was_connected = false;
                            self.pad_name.clear();
                            self.battery_cache = None;
                            self.rumble_until = 0.0;
                            self.xinput.stop_all_vibration();
                        }
                        self.quiesce();
                        self.toggle_chord_down = false;
                        return;
                    }
                }
            },
        };
        if !self.was_connected {
            self.was_connected = true;
            crate::platform::log_debug(&format!("[engine] Controller connected on slot {idx}"));
            self.rumble_pulse(15000, 20000, 0.15);
            self.battery_warned = false;
            self.next_battery_check = now + BATTERY_POLL_SECS;
            self.battery_cache = None;
            if self.injected.is_none() {
                if let Some(b) = self.xinput.battery(idx) {
                    self.battery_cache = Some((b.BatteryType, b.BatteryLevel));
                    if b.BatteryType == BATTERY_TYPE_WIRED || battery_has_level(b.BatteryType) {
                        crate::osd::show_battery(
                            battery_desc(b.BatteryLevel),
                            b.BatteryType == BATTERY_TYPE_WIRED,
                        );
                    }
                }
            }
        }
        if self.injected.is_none() && now >= self.next_battery_check {
            self.next_battery_check = now + BATTERY_POLL_SECS;
            self.check_low_battery(idx);
        }
        let mut buttons = gp.wButtons;

        // Dedicated Xbox Guide button hold-to-power-off (hold for 2.5s -> power off wireless pad)
        if buttons & B_GUIDE != 0 {
            if self.guide_press_start.is_none() {
                self.guide_press_start = Some(now);
            } else if let Some(start) = self.guide_press_start {
                if now - start >= 2.5 && !self.guide_hold_powered_off {
                    self.guide_hold_powered_off = true;
                    self.rumble_pulse(35000, 35000, 0.4);
                    // Guide is bound to the Windows key by default. Releasing a
                    // lone Win key opens Start, so tap an unassigned key first:
                    // Windows then treats Win as part of a shortcut and stays put.
                    w32::send_tap(0xE8, 0);
                    self.release_all_if_needed();
                    self.xinput.power_off_controller(idx);
                }
            }
        } else {
            self.guide_press_start = None;
            self.guide_hold_powered_off = false;
        }
        if self.guide_hold_powered_off {
            buttons &= !B_GUIDE;
        }

        // --- Hardware Universal Toggle Chord: Back + Start ---
        // Pressing Back + Start toggles Reverse Controller ON and OFF.
        // This is always active, even when disabled, so the user can freely toggle at any time!
        let chord_active = (buttons & (B_BACK | B_START)) == (B_BACK | B_START);
        if chord_active {
            if !self.toggle_chord_down {
                self.toggle_chord_down = true;
                let next = self.toggle_enabled();
                crate::platform::log_debug(&format!(
                    "[engine] Back+Start toggle chord -> enabled={next}"
                ));
            }
            // Suppress Back and Start buttons while held so they don't fire secondary actions
            buttons &= !(B_BACK | B_START);
        } else {
            self.toggle_chord_down = false;
        }

        if !self.config.enabled {
            self.quiesce();
            return;
        }
        // Fullscreen auto-disable (port of FullScreenLoopDisabler).
        // Automatically pauses desktop bindings and returns the gamepad to its native
        // controller behavior when a fullscreen game/app is in focus. Browsers and
        // video players on the exception list keep desktop control.
        if self.fullscreen_paused() {
            if !self.was_fullscreen_paused {
                self.was_fullscreen_paused = true;
                crate::platform::log_debug("[engine] Fullscreen game detected -> desktop control paused (native gamepad mode)");
                #[cfg(feature = "gui")]
                if let Some(f) = &self.vk_visible {
                    crate::vkeyboard::hide_keyboard(f);
                }
                if self.nav_mouse_down {
                    mouse::button_up(mouse::MouseButton::Left);
                    self.nav_mouse_down = false;
                }
            }
            // Never touch the motors here: the game owns the rumble now.
            self.quiesce();
            return;
        } else if self.was_fullscreen_paused {
            self.was_fullscreen_paused = false;
            crate::platform::log_debug(
                "[engine] Fullscreen game exited -> desktop control resumed",
            );
        }
        self.quiesced = false;

        let (lx, ly) = shape_stick(
            gp.sThumbLX as f32,
            gp.sThumbLY as f32,
            &self.config.mouse,
            self.config.controller.left_stick_dead_zone as f32,
        );
        let (rx, ry) = shape_stick(
            gp.sThumbRX as f32,
            gp.sThumbRY as f32,
            &self.config.mouse,
            self.config.controller.right_stick_dead_zone as f32,
        );
        let lt = gp.bLeftTrigger;
        let rt = gp.bRightTrigger;
        self.current_lt = lt;

        let controller_active = gp.sThumbLX.unsigned_abs() > 4000
            || gp.sThumbLY.unsigned_abs() > 4000
            || gp.sThumbRX.unsigned_abs() > 4000
            || gp.sThumbRY.unsigned_abs() > 4000
            || buttons != 0
            || lt > 20
            || rt > 20;
        if controller_active {
            crate::platform::note_controller_activity();
        }

        // --- Keyboard navigation mode: active ONLY when OSK is actually rendered on screen ---
        #[cfg(feature = "gui")]
        let vk_up = self
            .vk_visible
            .as_ref()
            .map(|f| f.load(Ordering::SeqCst))
            .unwrap_or(false);
        #[cfg(not(feature = "gui"))]
        let vk_up = false;

        if vk_up {
            if !self.nav_active {
                // Entering nav mode: release anything the normal bindings hold.
                for e in &mut self.digital {
                    if e.is_down {
                        let action = e.def.action.clone();
                        on_released(
                            &action,
                            &mut self.key,
                            &self.xinput,
                            self.config.controller.controller_index,
                        );
                        e.is_down = false;
                        e.was_pressed = false;
                    }
                }
                self.key.release_all();
                self.move_state = MoveState::default();
                self.current_mods = 0;
                self.next_mods = 0;
                self.nav_active = true;
                self.nav_grid_active = false;
                self.last_cursor_pos = crate::win32::get_cursor_pos();
                if let Some(nav_arc) = &self.vk_nav {
                    if let Ok(mut nav) = nav_arc.lock() {
                        nav.clear_pending_input();
                        nav.grid_nav_active = false;
                    }
                }
                self.nav_prev_buttons = buttons;
                self.nav_suppress_buttons = buttons;
                self.nav_was_moving = false;
                self.nav_cooldown = 0.0;
                self.nav_was_moving_right = false;
                self.nav_right_cooldown = 0.0;
                // Seed the trigger edges too, the same way the buttons are
                // seeded: a trigger that is already held when the keyboard
                // opens must not read as a fresh pull, or the layer would
                // jump to the symbols and shift would latch on.
                self.nav_prev_left_trigger = gp.bLeftTrigger;
                self.nav_prev_right_trigger = gp.bRightTrigger;
                self.nav_stick_chord = KeyboardStickChord::default();
            }
            let (repositioning, split, radial) = self
                .vk_nav
                .as_ref()
                .and_then(|n| {
                    n.lock()
                        .ok()
                        .map(|n| (n.is_repositioning, n.split_mode, n.radial_active))
                })
                .unwrap_or((false, false, false));
            self.feed_nav(&gp, dt, split, radial);

            // While the keyboard is visible the pointer and wheel keep working,
            // except where a stick has been given to the overlay: both sticks
            // steer the split keyboard, the left and right sticks steer the radial menu,
            // and the right stick moves the keyboard in move mode.
            let left = std::mem::take(&mut self.left_stick);
            let left_axes = if split || radial {
                (0.0, 0.0)
            } else {
                (lx, ly)
            };
            self.update_stick(&left, left_axes, now, dt, true);
            self.left_stick = left;

            let right = std::mem::take(&mut self.right_stick);
            let right_axes = if split || repositioning || radial {
                (0.0, 0.0)
            } else {
                (rx, ry)
            };
            self.update_stick(&right, right_axes, now, dt, false);
            self.right_stick = right;
            return;
        } else if self.nav_active {
            // Leaving nav mode: suppress any buttons still physically held down
            // (e.g. L3 or B used to close the keyboard) until the user releases them!
            if self.nav_mouse_down {
                mouse::button_up(mouse::MouseButton::Left);
                self.nav_mouse_down = false;
            }
            self.nav_grid_active = false;
            if let Some(nav_arc) = &self.vk_nav {
                if let Ok(mut nav) = nav_arc.lock() {
                    nav.clear_close_and_hide();
                    nav.grid_nav_active = false;
                }
            }
            self.reset_nav_state(buttons);
            for e in &mut self.digital {
                e.is_down = false;
                e.was_pressed = false;
            }
            self.key.release_all();
            self.move_state = MoveState::default();
            self.current_mods = 0;
            self.next_mods = 0;
        }
        // Keep suppressing buttons held during keyboard exit until released.
        self.nav_suppress_buttons &= buttons;
        let buttons = buttons & !self.nav_suppress_buttons;
        // --- /keyboard navigation mode ---

        // --- Windows Task Switcher Assist mode ---
        if crate::platform::is_task_switcher_cached() {
            if !self.switcher_active {
                self.switcher_active = true;
                // The switcher takes the input over. Anything the engine is
                // still holding would stay held for as long as it is open —
                // a modifier the user let go of would keep acting on
                // whatever window comes up. Let go of it now.
                self.release_all_if_needed();
            }
            if self.feed_task_switcher(&gp, now, dt) {
                return;
            }
        } else {
            self.switcher_active = false;
            self.switcher_prev_buttons = 0;
            self.switcher_was_moving = false;
            self.switcher_cooldown = 0.0;
        }

        // --- Window layer: hold both bumpers ---
        self.window_suppress_buttons &= buttons;
        let buttons = buttons & !self.window_suppress_buttons;
        let bumpers = B_LEFT_SHOULDER | B_RIGHT_SHOULDER;
        let window_control = self.config.altsnap.enabled;
        if self.window_layer {
            if window_control && buttons & bumpers == bumpers {
                self.feed_window_layer(buttons, lx, ly, rx, ry, now, dt);
            } else {
                self.exit_window_layer(buttons);
            }
            return;
        }
        if window_control && buttons & bumpers == bumpers {
            self.enter_window_layer(buttons);
            self.feed_window_layer(buttons, lx, ly, rx, ry, now, dt);
            return;
        }

        // --- Modifier production (double-buffered, 1-frame delay) ---
        self.current_mods = self.next_mods;
        let trigger_threshold = self.config.controller.trigger_threshold;
        let mut produced: u8 = 0;
        for e in &self.digital {
            if let Action::Modifier(m) = &e.def.action {
                let active =
                    input_active(e.def.input, buttons, lt, rt, trigger_threshold, e.is_down);
                let gate = modifier_bit(e.def.modifier);
                if active && (gate == 0 || (self.current_mods & gate) == gate) {
                    produced |= modifier_bit(Some(*m));
                }
            }
        }
        self.next_mods = produced;

        // --- Digital (buttons + triggers) ---
        // Matches exact ButtonBindingEntries.Update logic from the legacy application:
        // Entries are ordered by (input, modifier descending). When a modified binding matches,
        // it consumes that button for the frame so the base binding does not fire.
        let mut consumed_button: Option<Input> = None;
        let mut consumed_mod: u8 = 255;
        for e in &mut self.digital {
            let this_mod = modifier_bit(e.def.modifier);
            let not_consumed_yet = consumed_button != Some(e.def.input) || consumed_mod == this_mod;
            let active = input_active(e.def.input, buttons, lt, rt, trigger_threshold, e.is_down);
            let gate_ok = this_mod == 0 || (self.current_mods & this_mod) != 0;
            let should = not_consumed_yet && active && gate_ok;
            if should {
                consumed_button = Some(e.def.input);
                consumed_mod = this_mod;
            }
            let action = e.def.action.clone();
            // A binding that fires on this frame may ask the engine to change
            // global state; capture it before the (borrowing) step below.
            // Engine-level commands are edge triggered: only on the press edge,
            // otherwise a toggle would fire again on release and cancel itself.
            let raised = if !e.is_down && should {
                command_for(&action)
            } else {
                None
            };
            step_digital(
                e,
                &action,
                should,
                now,
                dt,
                &mut self.key,
                &self.xinput,
                idx,
                self.vk_visible.as_ref(),
            );
            if let Some(c) = raised {
                self.pending_command = Some(c);
            }
        }

        // --- Sticks (continuous) ---
        // Temporarily take ownership to avoid cloning on every frame.
        let left = std::mem::take(&mut self.left_stick);
        self.update_stick(&left, (lx, ly), now, dt, true);
        self.left_stick = left;

        let right = std::mem::take(&mut self.right_stick);
        self.update_stick(&right, (rx, ry), now, dt, false);
        self.right_stick = right;
    }

    fn update_stick(
        &mut self,
        entries: &[StickEntry],
        axes: (f32, f32),
        _now: f64,
        dt: f64,
        _is_left: bool,
    ) {
        if entries.is_empty() {
            return;
        }
        let mut flag = false;
        let mut last_mod: u8 = 0;
        for e in entries {
            let this_mod = modifier_bit(e.def.modifier);
            let gate_ok = this_mod == 0 || (self.current_mods & this_mod) == this_mod;
            let active = (!flag || last_mod == this_mod) && gate_ok;
            if active {
                flag = true;
                last_mod = this_mod;
                self.feed_stick(&e.def.action, axes, dt, e.def.input);
            } else {
                self.feed_stick(&e.def.action, (0.0, 0.0), dt, e.def.input);
            }
        }
    }

    /// Release held input once when control stops (disabled, paused for a
    /// fullscreen app, or disconnected) instead of on every frame.
    fn quiesce(&mut self) {
        if !self.quiesced {
            self.release_all_if_needed();
            self.quiesced = true;
        }
    }

    /// Is desktop control paused because a fullscreen app has focus?
    pub(crate) fn fullscreen_paused(&self) -> bool {
        if !self.config.disable_in_fullscreen || !crate::platform::is_fullscreen_cached() {
            return false;
        }
        match crate::platform::foreground_process_name_cached() {
            Some(exe) => {
                let lower = exe.to_lowercase();
                if lower == "reversecontroller.exe" || lower == "reverse-controller.exe" {
                    return false;
                }
                !self.config.is_fullscreen_exception(&exe)
            }
            None => true,
        }
    }

    /// Warn once per connection when a wireless pad reaches Low or Empty.
    fn check_low_battery(&mut self, idx: u32) {
        let Some(b) = self.xinput.battery(idx) else {
            return;
        };
        self.battery_cache = Some((b.BatteryType, b.BatteryLevel));
        if !battery_has_level(b.BatteryType) {
            self.battery_warned = false;
            return;
        }
        if b.BatteryLevel > BATTERY_LEVEL_LOW {
            // Charged again (or swapped batteries): warn again next time.
            self.battery_warned = false;
        } else if !self.battery_warned && self.config.low_battery_warning {
            self.battery_warned = true;
            crate::platform::log_debug(&format!("[engine] low battery on slot {idx}"));
            crate::osd::show_battery(battery_desc(b.BatteryLevel), false);
            self.rumble_pulse(9000, 9000, 0.25);
        }
    }

    /// Put the keyboard-navigation state back the way it is before the
    /// keyboard opens.
    ///
    /// Both leaving the keyboard normally and tearing the engine down go
    /// through here. The auto-repeat deadlines in particular must not
    /// survive one of them: a deadline left behind fires straight away in
    /// the next session, so a key that was being repeated would repeat
    /// again the moment the keyboard came back.
    ///
    /// `suppress` is the set of buttons that are still physically held and
    /// must not act again until they are released.
    fn reset_nav_state(&mut self, suppress: u16) {
        self.nav_active = false;
        self.nav_grid_active = false;
        self.nav_prev_buttons = 0;
        self.nav_suppress_buttons = suppress;
        self.nav_was_moving = false;
        self.nav_was_moving_right = false;
        self.nav_cooldown = 0.0;
        self.nav_right_cooldown = 0.0;
        self.nav_backspace_down = 0.0;
        self.nav_backspace_next = 0.0;
        self.nav_space_down = 0.0;
        self.nav_space_next = 0.0;
        self.nav_caret_left_down = 0.0;
        self.nav_caret_left_next = 0.0;
        self.nav_caret_right_down = 0.0;
        self.nav_caret_right_next = 0.0;
        self.nav_stick_chord = KeyboardStickChord::default();
        self.nav_prev_left_trigger = 0;
        self.nav_prev_right_trigger = 0;
    }

    fn release_all_if_needed(&mut self) {
        // Motors are deliberately left alone: rumble ends through its own timer,
        // and stopping it here would also cancel a game's rumble every frame
        // while it runs fullscreen.
        // This also runs after a disconnect has already cleared was_connected.
        // Held input must be released regardless of the hardware flag.
        for e in &mut self.digital {
            if e.is_down {
                let action = e.def.action.clone();
                on_released(
                    &action,
                    &mut self.key,
                    &self.xinput,
                    self.config.controller.controller_index,
                );
                e.is_down = false;
            }
            e.was_pressed = false;
        }
        self.key.release_all();
        self.move_state = MoveState::default();
        self.current_mods = 0;
        self.next_mods = 0;
        self.reset_nav_state(0);
        self.window_layer = false;
        self.window_prev_buttons = 0;
        self.window_suppress_buttons = 0;
        self.window_drag_armed = false;
        self.window_resize_armed = false;
        if self.drag_locked {
            mouse::button_up(crate::mouse::MouseButton::Left);
            self.drag_locked = false;
        }
        // A held in keyboard pointer mode presses the real left button.
        if self.nav_mouse_down {
            mouse::button_up(crate::mouse::MouseButton::Left);
            self.nav_mouse_down = false;
        }
        // Abandon any in-progress stick-driven window move/resize. Dropping the
        // state intentionally skips the release-path snap/maximise logic, so a
        // disable, disconnect or fullscreen pause cannot move the window after
        // the user let go.
        self.stick_drag_state = None;
        self.stick_resize_state = None;
        self.recent_window = None;
        crate::snap_overlay::hide();
        crate::platform::note_controller_left_release();
    }

    /// Graceful shutdown: release keys and stop all rumble.
    pub fn shutdown(&mut self) {
        self.xinput.stop_all_vibration();
        self.rumble_until = 0.0;
        self.release_all_if_needed();
        self.key.release_all();
        // Also covers keys held by other pressers (the on-screen keyboard).
        crate::keys::release_held_keys();
    }
}

/// The next auto-repeat deadline. Normally one `speed` after the last repeat,
/// but if the loop was stalled (paused, disconnected, a long frame) we resync to
/// `now` instead of catching up, which would otherwise fire a burst of repeats.
fn next_repeat_time(last: f64, now: f64, speed: f64) -> f64 {
    if now - last > speed * 2.0 {
        now
    } else {
        last + speed
    }
}

#[allow(clippy::too_many_arguments)]
fn step_digital(
    e: &mut DigitalEntry,
    action: &Action,
    should: bool,
    now: f64,
    _dt: f64,
    key: &mut KeyPresser,
    xinput: &w32::XInputApi,
    idx: u32,
    vk: Option<&Arc<AtomicBool>>,
) {
    if e.was_pressed && should {
        // Held.
        if let Action::Key {
            key: k,
            repeat: true,
        } = action
        {
            let t = RepeatTiming::default();
            if now - e.repeat_down_tick >= t.delay && now - e.repeat_last >= t.speed {
                e.repeat_last = next_repeat_time(e.repeat_last, now, t.speed);
                key.repeat_tick(*k);
            }
        }
    } else if e.is_down && !should {
        if e.was_pressed {
            on_released(action, key, xinput, idx);
        }
        e.is_down = false;
        e.was_pressed = false;
    } else if !e.is_down && should {
        on_pressed(action, key, xinput, idx, now, vk, None);
        e.is_down = true;
        e.was_pressed = true;
        e.repeat_down_tick = now;
        e.repeat_last = now;
    }
}

fn on_pressed(
    action: &Action,
    key: &mut KeyPresser,
    xinput: &w32::XInputApi,
    idx: u32,
    now: f64,
    vk: Option<&Arc<AtomicBool>>,
    target: Option<usize>,
) {
    match action {
        Action::Key { key: k, repeat } => {
            if *k == crate::keys::Key::VolumeUp
                || *k == crate::keys::Key::VolumeDown
                || *k == crate::keys::Key::VolumeMute
            {
                crate::osd::trigger_volume_feedback();
            }
            key.down(*k);
            let _ = repeat;
            let _ = now;
        }
        Action::MouseClick(btn) => {
            if *btn == mouse::MouseButton::Left {
                crate::platform::note_controller_left_click();
            }
            mouse::button_down(*btn);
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
                return;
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
                return;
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
                return;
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
                return;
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

fn on_released(action: &Action, key: &mut KeyPresser, _xinput: &w32::XInputApi, _idx: u32) {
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

// Referenced so `Key` import is used even if defaults change.
#[allow(dead_code)]
fn _unused(_: Key) {}

#[derive(Default)]
struct KeyboardStickChord {
    pending: u16,
    elapsed: f64,
    wait_release: bool,
}
impl KeyboardStickChord {
    fn update(&mut self, buttons: u16, newly: u16, dt: f64) -> Option<u16> {
        let both = B_LEFT_THUMB | B_RIGHT_THUMB;
        let held = buttons & both;
        if self.wait_release {
            if held == 0 {
                self.wait_release = false;
            }
            return None;
        }
        if self.pending == 0 {
            let pressed = newly & both;
            if pressed == 0 {
                return None;
            }
            self.pending = pressed;
            self.elapsed = 0.0;
        } else {
            self.elapsed += dt.max(0.0);
        }
        if held == both {
            self.pending = 0;
            self.wait_release = true;
            return Some(both);
        }
        if held & self.pending == 0 || self.elapsed >= 0.12 {
            let action = self.pending;
            self.pending = 0;
            self.wait_release = held != 0;
            return Some(action);
        }
        None
    }
}

// Keep exhaustive engine regression suites out of the runtime engine.
#[cfg(test)]
mod validation;
