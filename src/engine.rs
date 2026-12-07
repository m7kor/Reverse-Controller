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

    /// The dead zone of the stick a binding is attached to, so rescaling or
    /// rebinding window control to the left stick still respects its own zone.
    fn stick_dead_zone(&self, input: Input) -> f32 {
        match input {
            Input::LeftStick => self.config.controller.left_stick_dead_zone as f32,
            _ => self.config.controller.right_stick_dead_zone as f32,
        }
    }

    /// Enter the window layer: release anything the normal bindings held so no
    /// key or mouse button can stick, then take over until a bumper is released.
    fn enter_window_layer(&mut self, buttons: u16) {
        // Drag lock holds the real left button down; window mode must not start
        // with a click in flight.
        if self.drag_locked {
            mouse::button_up(mouse::MouseButton::Left);
            self.drag_locked = false;
        }
        self.release_layer_entry();
        self.window_layer = true;
        self.window_prev_buttons = buttons;
        self.window_suppress_buttons = 0;
        self.window_drag_armed = false;
        self.window_resize_armed = false;
        self.rumble_pulse(12000, 14000, 0.05);
        crate::osd::show_info(
            "▣",
            &crate::osd::tr("Window mode", "وضع النوافذ"),
            &crate::osd::tr(
                "R stick moves · L stick resizes · D-pad snaps",
                "اليمنى تحريك · اليسرى تحجيم · الأسهم محاذاة",
            ),
        );
    }

    /// Leave the window layer, putting down any window being moved or resized
    /// before the stick is let go, and ignoring whatever is held until it is
    /// released.
    fn exit_window_layer(&mut self, buttons: u16) {
        // Dropping the gesture here rather than feeding it a centred stick:
        // the release is deliberately delayed (see `ReleaseTimer`), and a
        // gesture that outlived the layer would be picked up again, still
        // holding the old window, on the next entry.
        self.end_window_gesture();
        crate::snap_overlay::hide();
        self.release_layer_entry();
        self.window_layer = false;
        self.window_prev_buttons = 0;
        self.window_suppress_buttons = buttons;
    }

    fn release_layer_entry(&mut self) {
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
    }

    /// Put a moved or resized window back where it was picked up and drop the
    /// gesture. Unlike letting the stick go, this does not snap.
    fn cancel_window_gesture(&mut self) -> bool {
        fn restore(hwnd: usize, rect: (i32, i32, i32, i32)) {
            unsafe {
                #[link(name = "user32")]
                extern "system" {
                    fn SetWindowPos(
                        hWnd: *mut std::ffi::c_void,
                        after: *mut std::ffi::c_void,
                        x: i32,
                        y: i32,
                        cx: i32,
                        cy: i32,
                        flags: u32,
                    ) -> i32;
                }
                SetWindowPos(
                    hwnd as _,
                    std::ptr::null_mut(),
                    rect.0,
                    rect.1,
                    rect.2.max(1),
                    rect.3.max(1),
                    0x0004 /* SWP_NOZORDER */ | 0x0010 /* SWP_NOACTIVATE */
                        | 0x4000, /* SWP_ASYNCWINDOWPOS */
                );
            }
        }

        /// A window that was maximized when it was picked up has nothing to
        /// restore to a rectangle: put it back maximized instead.
        fn put_back(hwnd: usize, was_zoomed: bool, rect: (i32, i32, i32, i32)) {
            if was_zoomed {
                crate::altsnap::snap_window(hwnd as _, crate::altsnap::SnapQuadrant::Maximize);
            } else {
                restore(hwnd, rect);
            }
        }

        self.recent_window = None;
        if let Some(state) = self.stick_drag_state.take() {
            put_back(state.hwnd, state.was_zoomed, state.start);
            // Require the stick to be centred again, or the still-deflected
            // one would pick a window straight back up.
            self.window_drag_armed = false;
            self.window_resize_armed = false;
            crate::snap_overlay::hide();
            crate::osd::show_info(
                "↺",
                &crate::osd::tr("Move cancelled", "أُلغي التحريك"),
                &crate::osd::tr("Window put back", "أُعيدت النافذة"),
            );
            return true;
        }
        if let Some(state) = self.stick_resize_state.take() {
            put_back(state.hwnd, state.was_zoomed, state.origin);
            self.window_drag_armed = false;
            self.window_resize_armed = false;
            crate::snap_overlay::hide();
            crate::osd::show_info(
                "↺",
                &crate::osd::tr("Resize cancelled", "أُلغي تغيير الحجم"),
                &crate::osd::tr("Window put back", "أُعيدت النافذة"),
            );
            return true;
        }
        false
    }

    /// The window the layer is working on, if there is one.
    ///
    /// A gesture wins over the pointer: while a window is being resized, the
    /// edge moves away from the pointer, and an action meant for that window
    /// must not land on whatever happens to be under the pointer by then.
    fn window_layer_target(&self) -> Option<usize> {
        self.stick_drag_state
            .as_ref()
            .map(|state| state.hwnd)
            .or_else(|| self.stick_resize_state.as_ref().map(|state| state.hwnd))
            .or_else(|| crate::altsnap::get_window_under_cursor().map(|hwnd| hwnd as usize))
    }

    /// Drop a stick gesture without putting the window back.
    ///
    /// Used when another action has just moved or closed the window: the
    /// held rectangle is stale, and the gesture would drag the window back.
    /// The stick has to be centred again before it can pick a window up.
    fn end_window_gesture(&mut self) {
        let active = self.stick_drag_state.is_some() || self.stick_resize_state.is_some();
        self.stick_drag_state = None;
        self.stick_resize_state = None;
        self.recent_window = None;
        self.window_drag_armed = false;
        self.window_resize_armed = false;
        if active {
            crate::snap_overlay::hide();
        }
    }

    /// While the layer is held: sticks move/resize, face buttons and D-pad act.
    #[allow(clippy::too_many_arguments)]
    fn feed_window_layer(
        &mut self,
        buttons: u16,
        lx: f32,
        ly: f32,
        rx: f32,
        ry: f32,
        now: f64,
        dt: f64,
    ) {
        let pressed = buttons & !self.window_prev_buttons;
        self.window_prev_buttons = buttons;
        let idx = self.config.controller.controller_index;
        // Only look for a window when a button was actually pressed: the
        // layer is fed every frame, and the pointer lookup is a system call.
        let target = if pressed != 0 {
            self.window_layer_target()
        } else {
            None
        };
        for bit in [
            B_A,
            B_B,
            B_X,
            B_Y,
            B_START,
            B_DPAD_LEFT,
            B_DPAD_RIGHT,
            B_DPAD_UP,
            B_DPAD_DOWN,
        ] {
            if pressed & bit != 0 {
                if let Some(action) = window_layer_action(bit) {
                    on_pressed(&action, &mut self.key, &self.xinput, idx, now, None, target);
                    if window_action_changes_geometry(&action) {
                        self.end_window_gesture();
                    }
                }
            }
        }
        if pressed & B_BACK != 0 {
            self.cancel_window_gesture();
        }
        let left_zone = self.stick_dead_zone(Input::LeftStick);
        let right_zone = self.stick_dead_zone(Input::RightStick);
        if !self.window_drag_armed && (rx * rx + ry * ry).sqrt() <= right_zone {
            self.window_drag_armed = true;
        }
        if !self.window_resize_armed && (lx * lx + ly * ly).sqrt() <= left_zone {
            self.window_resize_armed = true;
        }
        // A stick that has not been centred yet is fed nothing, so it cannot
        // grab a window; the other stick is unaffected.
        let drag = if self.window_drag_armed {
            (rx, ry)
        } else {
            (0.0, 0.0)
        };
        let resize = if self.window_resize_armed {
            (lx, ly)
        } else {
            (0.0, 0.0)
        };
        // Only one window is handled at a time. Both sticks used to feed
        // their own window state every frame: moving and resizing then
        // fought over the same window, and after a move the resize picked
        // its edge from the cursor, which the move had parked on the
        // title bar. Whichever stick picked a window up first keeps it
        // until it is let go.
        if self.stick_drag_state.is_some() {
            self.window_drag(drag, dt, right_zone);
            self.window_resize((0.0, 0.0), dt, left_zone);
        } else if self.stick_resize_state.is_some() {
            self.window_resize(resize, dt, left_zone);
            self.window_drag((0.0, 0.0), dt, right_zone);
        } else {
            self.window_drag(drag, dt, right_zone);
            if self.stick_drag_state.is_none() {
                self.window_resize(resize, dt, left_zone);
            }
        }
    }

    fn feed_stick(&mut self, action: &Action, axes: (f32, f32), dt: f64, input: Input) {
        match action {
            Action::MouseMove { inverted } => {
                let inverted = *inverted;
                self.mouse_move(axes, dt, inverted);
            }
            Action::MouseScroll { flip_y } => {
                // Either the binding or the global override may request the flip.
                self.mouse_scroll(axes, dt, *flip_y != self.config.mouse.scroll_flip_y)
            }
            Action::WindowDrag => {
                // The same one-window rule as the window layer: when both
                // sticks are bound to window actions, the first one to pick a
                // window up keeps it.
                let axes = if self.stick_resize_state.is_some() {
                    (0.0, 0.0)
                } else {
                    axes
                };
                self.window_drag(axes, dt, self.stick_dead_zone(input));
            }
            Action::WindowResize => {
                let axes = if self.stick_drag_state.is_some() {
                    (0.0, 0.0)
                } else {
                    axes
                };
                self.window_resize(axes, dt, self.stick_dead_zone(input));
            }
            _ => {}
        }
    }

    /// Where a window is now, as (left, top, width, height).
    fn window_rect_of(hwnd: usize) -> Option<(i32, i32, i32, i32)> {
        unsafe {
            #[link(name = "user32")]
            extern "system" {
                fn GetWindowRect(
                    hWnd: *mut std::ffi::c_void,
                    lpRect: *mut crate::altsnap::RECT,
                ) -> i32;
            }
            let mut rect = crate::altsnap::RECT::default();
            if GetWindowRect(hwnd as _, &mut rect) == 0 {
                return None;
            }
            Some((
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
            ))
        }
    }

    /// The window an action was aimed at by the caller, if it is still alive.
    ///
    /// While a window is being moved or resized, the pointer can drift off it
    /// (a resize grows away from the pointer), so the layer hands the actions
    /// the window it is working on instead of looking under the pointer.
    fn explicit_window(target: Option<usize>) -> Option<*mut std::ffi::c_void> {
        target
            .map(|hwnd| hwnd as *mut std::ffi::c_void)
            .filter(|hwnd| crate::altsnap::window_alive(*hwnd))
    }

    /// The window an action should act on: the one it was aimed at, or the
    /// one under the pointer.
    fn action_window(target: Option<usize>) -> Option<*mut std::ffi::c_void> {
        Self::explicit_window(target).or_else(crate::altsnap::get_window_under_cursor)
    }

    /// Is the pointer inside a window's outer rectangle?
    fn pointer_is_over(hwnd: usize) -> bool {
        let Some((px, py)) = crate::win32::get_cursor_pos() else {
            return false;
        };
        Self::window_rect_of(hwnd)
            .is_some_and(|(x, y, w, h)| px >= x && px < x + w && py >= y && py < y + h)
    }

    /// The window a stick should pick up now.
    ///
    /// The window worked on last wins while it is still alive and the pointer
    /// is still on it: letting go leaves the pointer there, so the next push
    /// means "carry on with this one". Only then is the window under the
    /// pointer consulted, which is what a fresh look at the screen should do.
    fn window_to_grab(&self) -> Option<usize> {
        if let Some(hwnd) = recently_used(self.recent_window, std::time::Instant::now()) {
            if Self::window_is_live(hwnd) && Self::pointer_is_over(hwnd) {
                return Some(hwnd);
            }
        }
        crate::altsnap::get_window_under_cursor().map(|hwnd| hwnd as usize)
    }

    /// Put the pointer back on the window it was working on, if it drifted off.
    fn keep_pointer_on(hwnd: usize) {
        if Self::pointer_is_over(hwnd) {
            return;
        }
        if let Some((x, y, w, h)) = Self::window_rect_of(hwnd) {
            crate::win32::set_cursor_pos(x + w / 2, y + h / 2);
        }
    }

    /// Is the window exactly where the gesture wants it, and was that already
    /// the last thing it was asked for?
    ///
    /// A window that is being held still would otherwise be sent a
    /// `SetWindowPos` on every frame, which is a context switch into the
    /// window's process for no change at all.
    fn window_is_already_there(
        actual: (i32, i32, i32, i32),
        intent: (i32, i32, i32, i32),
        asked: (i32, i32, i32, i32),
    ) -> bool {
        actual == intent && asked == intent
    }

    /// The free position after the screen clamp has had its say.
    ///
    /// The drawn position is a whole pixel, but the free position is not: the
    /// fraction is what makes a slow stick move the window smoothly instead
    /// of in one-pixel steps. Only the clamp's correction is carried back.
    fn clamp_free_position(
        free: (f32, f32),
        display: (i32, i32),
        clamped: (i32, i32),
    ) -> (f32, f32) {
        (
            free.0 + (clamped.0 - display.0) as f32,
            free.1 + (clamped.1 - display.1) as f32,
        )
    }

    /// Is this still a window that can be moved or resized?
    fn window_is_live(hwnd: usize) -> bool {
        unsafe {
            #[link(name = "user32")]
            extern "system" {
                fn IsWindow(hWnd: *mut std::ffi::c_void) -> i32;
                fn IsIconic(hWnd: *mut std::ffi::c_void) -> i32;
                fn IsZoomed(hWnd: *mut std::ffi::c_void) -> i32;
            }
            // A window that became maximized mid-gesture would ignore the
            // move/resize requests and keep the sync loop waiting forever.
            IsWindow(hwnd as _) != 0 && IsIconic(hwnd as _) == 0 && IsZoomed(hwnd as _) == 0
        }
    }

    /// Where the magnet puts a window edge, if it is holding.
    ///
    /// `pos` and `size` are the visible rectangle, and `leading` selects the
    /// left/top edge rather than the right/bottom one. The magnet holds while
    /// the edge is inside the band and the stick is not pulling away from the
    /// edge. It is only ever applied to the frame that is drawn: the free
    /// position keeps moving underneath, so pushing on takes the window past
    /// the edge to the next monitor.
    ///
    /// `held` says that the edge was already lined up on the last frame. A
    /// held edge uses `hold_band` instead of `band` and keeps its grip even
    /// while the stick pulls away, so the window has to be pulled out a
    /// little before it comes off; a fresh edge still only grips when the
    /// window is pushed into it.
    #[allow(clippy::too_many_arguments)]
    fn magnet_edge(
        pos: f32,
        size: f32,
        work_start: f32,
        work_end: f32,
        delta: f32,
        band: f32,
        hold_band: f32,
        leading: bool,
        held: bool,
    ) -> Option<f32> {
        let reach = if held { hold_band } else { band };
        if leading {
            let near = pos >= work_start && pos - work_start <= reach;
            (near && (delta <= 0.0 || held)).then_some(work_start)
        } else {
            let end = pos + size;
            let near = end <= work_end && work_end - end <= reach;
            (near && (delta >= 0.0 || held)).then_some(work_end - size)
        }
    }

    /// The visible frame with the screen edges it has gripped applied.
    ///
    /// `vis` is the free visible rectangle, `work` the work area and `delta`
    /// the movement of this frame. The band grows with the movement, because
    /// a window can travel further in one frame than a fixed band is wide,
    /// and it would be jumped over at speed. Once one axis is gripped the
    /// other is caught from a wider corner band, so a window aimed at a
    /// corner sticks there instead of sliding past it.
    ///
    /// `held` says which axes were already lined up with an edge; those are
    /// only released once the free position is pulled a little further out
    /// (see `magnet_edge`), which is what makes the grip feel like a plug
    /// that needs a real pull rather than a nudge.
    fn magnet_frame(
        vis: (f32, f32, f32, f32),
        work: (f32, f32, f32, f32),
        delta: (f32, f32),
        snap: f32,
        held: (bool, bool),
    ) -> (f32, f32) {
        let (vx, vy, vw, vh) = vis;
        let (wx, wy, ww, wh) = work;
        let (dx, dy) = delta;
        let (wr, wb) = (wx + ww, wy + wh);
        let band_x = snap.max(dx.abs() * 1.5).max(1.0);
        let band_y = snap.max(dy.abs() * 1.5).max(1.0);
        let corner_x = (snap * 2.5).max(band_x * 1.5);
        let corner_y = (snap * 2.5).max(band_y * 1.5);
        // How far a lined-up edge lets the free position be pulled away
        // before it lets go. Relative to the snap distance, so a wide band is
        // not held by a narrow one, but never so small that a single nudge
        // frame tears the window off.
        let hold_band = snap + (snap * 0.8).max(6.0);
        let axis =
            |pos: f32, size: f32, start: f32, end: f32, delta: f32, band: f32, held: bool| {
                Self::magnet_edge(pos, size, start, end, delta, band, hold_band, true, held)
                    .or_else(|| {
                        Self::magnet_edge(
                            pos, size, start, end, delta, band, hold_band, false, held,
                        )
                    })
            };
        let x = axis(vx, vw, wx, wr, dx, band_x, held.0);
        let y = axis(vy, vh, wy, wb, dy, band_y, held.1);
        let x = match (x, y) {
            (None, Some(_)) => axis(vx, vw, wx, wr, dx, corner_x, held.0),
            _ => x,
        };
        let y = match (x, y) {
            (Some(_), None) => axis(vy, vh, wy, wb, dy, corner_y, held.1),
            _ => y,
        };
        (x.unwrap_or(vx), y.unwrap_or(vy))
    }

    /// Continuous window drag / move driven by stick (native AltSnap replacement).
    fn window_drag(&mut self, axes: (f32, f32), dt: f64, deadzone: f32) {
        let (x, y) = axes;
        let mag = (x * x + y * y).sqrt();
        // The window may have been closed (or minimised) while it was being
        // dragged. Continuing would send requests nowhere and keep warping
        // the pointer to a window that is no longer there.
        if self
            .stick_drag_state
            .as_ref()
            .is_some_and(|state| !Self::window_is_live(state.hwnd))
        {
            self.stick_drag_state = None;
            self.recent_window = None;
            self.window_grab_blocked_until =
                std::time::Instant::now() + std::time::Duration::from_millis(400);
        }
        // A window that has been picked up is only put down once the stick
        // has come back well inside the dead zone, and stayed there for a
        // moment. A stick hovering at the edge of the dead zone would
        // otherwise put the window down and pick it straight back up, and a
        // stick swept across the centre on the way to the other direction
        // dips there for only a few frames: letting go then dropped the
        // window mid-move, and the next frame picked up whatever was under
        // the lagging pointer instead of the window being moved.
        let picked_up = self.stick_drag_state.is_some();
        let mut grab_target = None;
        if !picked_up {
            if mag <= deadzone {
                return;
            }
            if std::time::Instant::now() < self.window_grab_blocked_until {
                return;
            }
            grab_target = self.window_to_grab();
        } else if let Some(state) = self.stick_drag_state.as_mut() {
            let held = crate::altsnap::still_held(mag, deadzone);
            if state.release.update(held, dt.max(0.0) as f32) {
                let hwnd = state.hwnd;
                self.stick_drag_state = None;
                Self::keep_pointer_on(hwnd);
                self.recent_window = Some((hwnd, std::time::Instant::now()));
                crate::platform::log_debug(&format!(
                    "[window] released 0x{hwnd:X} (stick centred)"
                ));
                return;
            }
        }

        let speed = 1200.0f32; // pixels/s at full deflection
        let (dx, dy) = window_stick_delta((x, y), deadzone, speed, dt);

        let state = match self.stick_drag_state.as_mut() {
            Some(s) => s,
            None => {
                let Some(hwnd) = grab_target else {
                    return;
                };
                let hwnd = hwnd as *mut std::ffi::c_void;
                crate::platform::log_debug(&format!("[window] grabbed 0x{:X}", hwnd as usize));
                unsafe {
                    #[link(name = "user32")]
                    extern "system" {
                        fn SetForegroundWindow(hWnd: *mut std::ffi::c_void) -> i32;
                        fn IsZoomed(hWnd: *mut std::ffi::c_void) -> i32;
                        fn ShowWindow(hWnd: *mut std::ffi::c_void, nCmdShow: i32) -> i32;
                        fn GetWindowRect(
                            hWnd: *mut std::ffi::c_void,
                            lpRect: *mut crate::altsnap::RECT,
                        ) -> i32;
                        fn GetWindowPlacement(
                            hWnd: *mut std::ffi::c_void,
                            lpwndpl: *mut crate::altsnap::WINDOWPLACEMENT,
                        ) -> i32;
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
                    SetForegroundWindow(hwnd);
                    let zoomed = IsZoomed(hwnd) != 0;
                    let (win_x, win_y, win_w, win_h) = if zoomed {
                        let mut wp: crate::altsnap::WINDOWPLACEMENT = std::mem::zeroed();
                        wp.length = std::mem::size_of::<crate::altsnap::WINDOWPLACEMENT>() as u32;
                        let (mut rw, mut rh) = (960, 600);
                        if GetWindowPlacement(hwnd, &mut wp) != 0 {
                            let nw = wp.rcNormalPosition.right - wp.rcNormalPosition.left;
                            let nh = wp.rcNormalPosition.bottom - wp.rcNormalPosition.top;
                            if nw > 200 && nh > 150 {
                                rw = nw;
                                rh = nh;
                            }
                        }
                        ShowWindow(hwnd, 9 /* SW_RESTORE */);
                        let pt = crate::win32::get_cursor_pos().unwrap_or((500, 300));
                        let (wa_x, wa_y, wa_w, _wa_h) = crate::platform::work_area_at(pt.0, pt.1);
                        let ratio_x = if wa_w > 0 {
                            ((pt.0 - wa_x) as f32 / wa_w as f32).clamp(0.05, 0.95)
                        } else {
                            0.5
                        };
                        let x = pt.0 - (rw as f32 * ratio_x).round() as i32;
                        let y = (pt.1 - 20).max(wa_y);
                        SetWindowPos(
                            hwnd,
                            std::ptr::null_mut(),
                            x,
                            y,
                            rw,
                            rh,
                            0x0004 /* SWP_NOZORDER */ | 0x0010 /* SWP_NOACTIVATE */ | 0x4000, /* SWP_ASYNCWINDOWPOS */
                        );
                        (x, y, rw, rh)
                    } else {
                        let mut rect = crate::altsnap::RECT::default();
                        if GetWindowRect(hwnd, &mut rect) == 0 {
                            return;
                        }
                        (
                            rect.left,
                            rect.top,
                            rect.right - rect.left,
                            rect.bottom - rect.top,
                        )
                    };

                    let display_timing = crate::platform::WindowDisplayTiming::new(hwnd as usize);
                    let motion = crate::window_motion::WindowMotion::new(display_timing.hz());
                    self.stick_drag_state = Some(StickDragState {
                        hwnd: hwnd as usize,
                        motion,
                        display_timing,
                        start: (win_x, win_y, win_w, win_h),
                        was_zoomed: zoomed,
                        pos_x: win_x as f32,
                        pos_y: win_y as f32,
                        width: win_w,
                        height: win_h,
                        borders: crate::altsnap::window_borders(hwnd),
                        last_warp: Some((win_x, win_y)),
                        release: crate::stick::ReleaseTimer::default(),
                        magnet_hold: (false, false),
                        sync: WindowSync::new((win_x, win_y, win_w, win_h)),
                    });
                    // Put the pointer on the window straight away, so that
                    // letting go at once still leaves it inside and the next
                    // push picks this window up again.
                    let anchor =
                        crate::window_motion::title_anchor((win_x, win_y, win_w, win_h), 0);
                    crate::win32::set_cursor_pos(anchor.0, anchor.1);
                }
                match self.stick_drag_state.as_mut() {
                    Some(state) => state,
                    None => return,
                }
            }
        };

        state
            .motion
            .set_refresh(state.display_timing.refresh(state.hwnd));
        let (dx, dy) = state.motion.step((dx, dy), dt);
        let actual = Self::window_rect_of(state.hwnd).unwrap_or(state.sync.asked);
        // Follow the acknowledged window every time it actually moves. A
        // distance threshold made the hardware pointer jump by dozens of pixels.
        if let Some(anchor) = crate::window_motion::changed_title_anchor(
            &mut state.last_warp,
            actual,
            state.borders.1,
        ) {
            crate::win32::set_cursor_pos(anchor.0, anchor.1);
        }
        // Free movement with a light grip at the screen edges and corners:
        // there is no zone to snap to on release, and the D-pad is what snaps
        // and maximizes. The grip is applied to the drawn position only (see
        // `magnet_frame`), never written back into the free position.
        let bounded = state
            .motion
            .bound_lead((state.pos_x + dx, state.pos_y + dy), (actual.0, actual.1));
        state.pos_x = bounded.0;
        state.pos_y = bounded.1;

        let mut display_x = state.pos_x.round() as i32;
        let mut display_y = state.pos_y.round() as i32;

        // A window that is dragged off the screen cannot be picked up
        // again, so a strip of it is kept on the screen. The work area is
        // taken at the window's centre, so the window can be carried to
        // another monitor and is then kept on that one. The clamp is a hard
        // limit, so its correction is applied to the free position as well;
        // a frame that the clamp leaves alone must not be rounded into the
        // free position, or slow movement would lose its fraction every
        // frame and the window would step a pixel at a time instead of
        // gliding.
        let (wa_x, wa_y, wa_w, wa_h) = crate::platform::work_area_at(
            display_x + state.width / 2,
            display_y + state.height / 2,
        );
        let (clamped_x, clamped_y, _, _) = crate::altsnap::clamp_to_work_area(
            (display_x, display_y, state.width, state.height),
            (wa_x, wa_y, wa_w, wa_h),
        );
        let (free_x, free_y) = Self::clamp_free_position(
            (state.pos_x, state.pos_y),
            (display_x, display_y),
            (clamped_x, clamped_y),
        );
        state.pos_x = free_x;
        state.pos_y = free_y;
        display_x = clamped_x;
        display_y = clamped_y;

        // Grip the screen's edges: a window that comes up to an edge is
        // lined up with it, and stays lined up while the stick is still.
        // Pushing on carries the window past the edge to the next monitor,
        // because the magnet is only ever applied to what is drawn, never
        // written back as the window's position. A window that is already
        // lined up needs a real pull before it comes off, so a nudge does not
        // undo the line-up.
        let snap_edges = self.config.altsnap.snap_to_edges;
        let snap_dist = self.config.altsnap.snap_distance;
        if snap_edges && snap_dist > 0 {
            let (border_left, border_top, border_right, border_bottom) = state.borders;
            let vis_w = (state.width - border_left - border_right).max(1);
            let vis_h = (state.height - border_top - border_bottom).max(1);
            let free = (
                (display_x + border_left) as f32,
                (display_y + border_top) as f32,
                vis_w as f32,
                vis_h as f32,
            );
            let (mx, my) = Self::magnet_frame(
                free,
                (wa_x as f32, wa_y as f32, wa_w as f32, wa_h as f32),
                (dx, dy),
                snap_dist as f32,
                state.magnet_hold,
            );
            // Remember what is lined up now, so the next frame holds it
            // against a nudge instead of letting go at once.
            let flush = |pos: f32, size: f32, start: f32, end: f32| {
                (pos - start).abs() < 0.5 || (pos + size - end).abs() < 0.5
            };
            state.magnet_hold = (
                flush(mx, vis_w as f32, wa_x as f32, (wa_x + wa_w) as f32),
                flush(my, vis_h as f32, wa_y as f32, (wa_y + wa_h) as f32),
            );
            // A window that is already wider or taller than the screen has
            // no inside to line up from; leave that axis alone.
            if vis_w < wa_w - snap_dist * 3 {
                display_x = mx.round() as i32 - border_left;
            }
            if vis_h < wa_h - snap_dist * 3 {
                display_y = my.round() as i32 - border_top;
            }
        } else {
            state.magnet_hold = (false, false);
        }

        // The window is only asked to move once it has got there. A program
        // that is slow to move its window would otherwise be given a
        // request every frame, and it would fall further and further behind
        // while the window is being dragged.
        if (state.width, state.height) != (actual.2, actual.3) {
            // Moving a window to a monitor with a different scaling factor
            // resizes it (Windows' own DPI change), and a program may resize
            // itself too. The drag never sets the size, so follow the window;
            // otherwise the clamp, the magnet and the border compensation
            // would all work from the size it used to be.
            state.width = actual.2;
            state.height = actual.3;
            state.borders = crate::altsnap::window_borders(state.hwnd as _);
        }
        // Holding the stick still used to send the window the same position
        // every frame, a context switch into the window's process for nothing.
        let intent = (display_x, display_y, state.width, state.height);
        if Self::window_is_already_there(actual, intent, state.sync.asked) {
            return;
        }
        let (ready, stalled) = state.sync.ready(actual);
        if stalled {
            // The window is not going where it is asked to go. Take it where
            // it actually is and carry on from there.
            state.pos_x = actual.0 as f32;
            state.pos_y = actual.1 as f32;
            state.width = actual.2;
            state.height = actual.3;
            state.sync.asked = actual;
            state.sync.asked_once = false;
            return;
        }
        if !ready || !state.motion.take_frame() {
            return;
        }

        unsafe {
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
            SetWindowPos(
                state.hwnd as _,
                std::ptr::null_mut(),
                display_x,
                display_y,
                0,
                0,
                0x0001 /* SWP_NOSIZE */ | 0x0004 /* SWP_NOZORDER */ | 0x0010 /* SWP_NOACTIVATE */ | 0x4000, /* SWP_ASYNCWINDOWPOS */
            );
            state.sync.asked = (display_x, display_y, state.width, state.height);
            state.sync.asked_once = true;
        }
    }

    /// Say which side a resize grabbed, and how to grow or shrink it.
    ///
    /// The outline colours the grabbed sides, but a colour alone does not
    /// tell a first-time user which way the window will move. A short toast
    /// names the side and the two directions.
    fn announce_resize(edges: ResizeEdges) {
        let side = if crate::osd::is_arabic() {
            match (edges.left, edges.top, edges.right, edges.bottom) {
                (true, true, _, _) => "الزاوية العلوية اليسرى",
                (true, _, _, true) => "الزاوية السفلية اليسرى",
                (_, true, true, _) => "الزاوية العلوية اليمنى",
                (_, _, true, true) => "الزاوية السفلية اليمنى",
                (true, _, _, _) => "الحافة اليسرى",
                (_, true, _, _) => "الحافة العليا",
                (_, _, true, _) => "الحافة اليمنى",
                _ => "الحافة السفلى",
            }
        } else {
            match (edges.left, edges.top, edges.right, edges.bottom) {
                (true, true, _, _) => "Top-left corner",
                (true, _, _, true) => "Bottom-left corner",
                (_, true, true, _) => "Top-right corner",
                (_, _, true, true) => "Bottom-right corner",
                (true, _, _, _) => "Left edge",
                (_, true, _, _) => "Top edge",
                (_, _, true, _) => "Right edge",
                _ => "Bottom edge",
            }
        };
        crate::osd::show_info(
            "⤢",
            side,
            &crate::osd::tr("Away grows · back shrinks", "بعيداً يكبّر · للخلف يصغّر"),
        );
    }

    /// Continuous window resize from the left stick, worked the way a mouse
    /// works a border.
    ///
    /// The direction the stick is first pushed grabs a side, or the corner
    /// between two: that side stays grabbed for the gesture. Pushing the
    /// stick away from the window grows it; pulling it back shrinks it, so
    /// the window can be made smaller as easily as larger. A side stops dead
    /// at the edge of the screen it is on and cannot be pushed past it, and
    /// the window never drops below a usable minimum. Snapping and
    /// maximizing are the D-pad's job.
    fn window_resize(&mut self, axes: (f32, f32), dt: f64, deadzone: f32) {
        let (x, y) = axes;
        let mag = (x * x + y * y).sqrt();
        let release = deadzone.max(1.0) * 0.55;
        // The window may have been closed (or minimised) while it was being
        // resized; a stale handle would keep sending requests nowhere.
        if self
            .stick_resize_state
            .as_ref()
            .is_some_and(|state| !Self::window_is_live(state.hwnd))
        {
            if self
                .stick_resize_state
                .as_ref()
                .is_some_and(|s| s.outline.is_some())
            {
                crate::snap_overlay::hide();
            }
            self.stick_resize_state = None;
            self.recent_window = None;
            self.window_grab_blocked_until =
                std::time::Instant::now() + std::time::Duration::from_millis(400);
        }
        let picked_up = self.stick_resize_state.is_some();
        let mut grab_target = None;
        if !picked_up {
            if mag <= deadzone || mag == 0.0 {
                return;
            }
            if std::time::Instant::now() < self.window_grab_blocked_until {
                return;
            }
            grab_target = self.window_to_grab();
        } else if let Some(state) = self.stick_resize_state.as_mut() {
            // Both axes came back to the middle: the stick has been let go.
            // Like a move, a sweep through the centre must not let go: the
            // stick has to stay there for a moment (see `ReleaseTimer`).
            let held = !(x.abs() < release && y.abs() < release);
            let had_outline = state.outline.is_some();
            if state.release.update(held, dt.max(0.0) as f32) {
                let hwnd = state.hwnd;
                if had_outline {
                    crate::snap_overlay::hide();
                }
                self.stick_resize_state = None;
                Self::keep_pointer_on(hwnd);
                self.recent_window = Some((hwnd, std::time::Instant::now()));
                crate::platform::log_debug(&format!(
                    "[window] resize released 0x{hwnd:X} (stick centred)"
                ));
                return;
            }
        }

        // Resizing is a one-to-one drag with a mouse: at full stick the edge
        // has to cross a screen quickly, or it feels like the window is not
        // keeping up.
        let speed = 1500.0f32;
        let (dx, dy) = window_stick_delta((x, y), deadzone, speed, dt);

        if !picked_up {
            let Some(hwnd) = grab_target else {
                return;
            };
            let hwnd = hwnd as *mut std::ffi::c_void;
            unsafe {
                #[link(name = "user32")]
                extern "system" {
                    fn SetForegroundWindow(hWnd: *mut std::ffi::c_void) -> i32;
                    fn IsZoomed(hWnd: *mut std::ffi::c_void) -> i32;
                    fn ShowWindow(hWnd: *mut std::ffi::c_void, nCmdShow: i32) -> i32;
                    fn GetWindowRect(
                        hWnd: *mut std::ffi::c_void,
                        lpRect: *mut crate::altsnap::RECT,
                    ) -> i32;
                }
                SetForegroundWindow(hwnd);
                let zoomed = IsZoomed(hwnd) != 0;
                if zoomed {
                    ShowWindow(hwnd, 9 /* SW_RESTORE */);
                }
                let mut rect = crate::altsnap::RECT::default();
                if GetWindowRect(hwnd, &mut rect) == 0 {
                    return;
                }
                let rect_now = (
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                );
                let borders = crate::altsnap::window_borders(hwnd);
                let (wa_x, wa_y, wa_w, wa_h) = crate::platform::work_area_at(
                    rect_now.0 + rect_now.2 / 2,
                    rect_now.1 + rect_now.3 / 2,
                );
                // The visible frame is what meets the screen. A side that
                // already sits inside the screen may not be pushed past its
                // edge; a side already outside (a window larger than the
                // screen) may be pulled in but not pushed further out.
                let vis_left = rect_now.0 + borders.0;
                let vis_top = rect_now.1 + borders.1;
                let vis_right = rect_now.0 + rect_now.2 - borders.2;
                let vis_bottom = rect_now.1 + rect_now.3 - borders.3;
                let wa_right = wa_x + wa_w;
                let wa_bottom = wa_y + wa_h;
                let limits = (
                    (if vis_left >= wa_x { wa_x } else { vis_left }) as f32,
                    (if vis_top >= wa_y { wa_y } else { vis_top }) as f32,
                    (if vis_right <= wa_right {
                        wa_right
                    } else {
                        vis_right
                    }) as f32,
                    (if vis_bottom <= wa_bottom {
                        wa_bottom
                    } else {
                        vis_bottom
                    }) as f32,
                );
                let Some(edges) = ResizeEdges::from_stick(x, y) else {
                    return;
                };
                self.stick_resize_state = Some(StickResizeState {
                    hwnd: hwnd as usize,
                    rect: (
                        rect_now.0 as f32,
                        rect_now.1 as f32,
                        rect_now.2 as f32,
                        rect_now.3 as f32,
                    ),
                    edges,
                    limits,
                    origin: rect_now,
                    was_zoomed: zoomed,
                    borders,
                    outline: None,
                    next_outline: std::time::Instant::now(),
                    release: crate::stick::ReleaseTimer::default(),
                    sync: WindowSync::new(rect_now),
                });
                Self::announce_resize(edges);
            }
        }

        let state = match self.stick_resize_state.as_mut() {
            Some(state) => state,
            None => return,
        };

        // Work in the visible frame: the outer rectangle includes Windows'
        // invisible resize border, and the visible edge is what the user sees
        // meet the screen.
        let border_left = state.borders.0.max(0) as f32;
        let border_top = state.borders.1.max(0) as f32;
        let border_right = state.borders.2.max(0) as f32;
        let border_bottom = state.borders.3.max(0) as f32;
        let mut left = state.rect.0 + border_left;
        let mut top = state.rect.1 + border_top;
        let mut width = (state.rect.2 - border_left - border_right).max(1.0);
        let mut height = (state.rect.3 - border_top - border_bottom).max(1.0);

        // Move only the grabbed sides, each around the side opposite it.
        // Pulling the stick the other way moves the same side back inward,
        // which shrinks the window.
        if state.edges.right {
            width += dx;
        }
        if state.edges.left {
            left += dx;
            width -= dx;
        }
        if state.edges.bottom {
            height += dy;
        }
        if state.edges.top {
            top += dy;
            height -= dy;
        }

        let mut right = left + width;
        let mut bottom = top + height;

        // A grabbed side stops dead at the screen edge it is on. The side
        // opposite it does not move, so this only ever makes the window
        // smaller. A window that was already bigger than the screen cannot
        // be pushed further out, only pulled in.
        if state.edges.left {
            left = left.max(state.limits.0);
        }
        if state.edges.top {
            top = top.max(state.limits.1);
        }
        if state.edges.right {
            right = right.min(state.limits.2);
        }
        if state.edges.bottom {
            bottom = bottom.min(state.limits.3);
        }

        // Never shrink below a usable window: the grabbed side stops
        // instead, leaving the opposite side where it is.
        const MIN_W: f32 = 160.0;
        const MIN_H: f32 = 100.0;
        if right - left < MIN_W {
            if state.edges.left {
                left = right - MIN_W;
            } else if state.edges.right {
                right = left + MIN_W;
            }
        }
        if bottom - top < MIN_H {
            if state.edges.top {
                top = bottom - MIN_H;
            } else if state.edges.bottom {
                bottom = top + MIN_H;
            }
        }
        // The screen edge wins over the minimum on a screen too small to
        // hold a window; the window must never be pushed off the screen.
        if state.edges.left {
            left = left.max(state.limits.0);
        }
        if state.edges.right {
            right = right.min(state.limits.2);
        }
        if state.edges.top {
            top = top.max(state.limits.1);
        }
        if state.edges.bottom {
            bottom = bottom.min(state.limits.3);
        }

        let width = right - left;
        let height = bottom - top;

        let outer_left = left - border_left;
        let outer_top = top - border_top;
        let outer_width = width + border_left + border_right;
        let outer_height = height + border_top + border_bottom;
        state.rect = (outer_left, outer_top, outer_width, outer_height);

        let display_x = outer_left.round() as i32;
        let display_y = outer_top.round() as i32;
        let display_w = outer_width.round() as i32;
        let display_h = outer_height.round() as i32;

        // The window is only asked to resize once it has got there. A
        // program that is slow to redraw its window would otherwise be
        // given a request every frame, and it would fall further and
        // further behind while the window is being resized.
        let actual = Self::window_rect_of(state.hwnd).unwrap_or(state.sync.asked);
        let intent = (display_x, display_y, display_w, display_h);
        let (ready, stalled) = state.sync.ready(actual);
        if stalled {
            // The window is not going where it is asked to go. Take it where
            // it actually is and carry on from there.
            state.rect = (
                actual.0 as f32,
                actual.1 as f32,
                actual.2 as f32,
                actual.3 as f32,
            );
            state.sync.asked = actual;
            state.sync.asked_once = false;
            return;
        }

        // Outline what the window is actually doing, with the sides that
        // were grabbed picked out. Drawing the requested frame instead made
        // the outline lead the window by however far the window was behind.
        // The overlay repaints a whole window, so it is fed at ~60 Hz and
        // only when the frame actually changed.
        let (ax, ay, aw, ah) = actual;
        let frame = (
            ax + state.borders.0,
            ay + state.borders.1,
            (aw - state.borders.0 - state.borders.2).max(1),
            (ah - state.borders.1 - state.borders.3).max(1),
        );
        let now = std::time::Instant::now();
        if state.outline != Some(frame) && now >= state.next_outline {
            state.outline = Some(frame);
            state.next_outline = now + std::time::Duration::from_millis(16);
            if crate::osd::is_osd_enabled() {
                crate::snap_overlay::show_outline(frame, state.edges.overlay());
            }
        }
        if !ready {
            return;
        }
        // Holding the stick still used to send the window the same rectangle
        // every frame, a context switch into the window's process for nothing.
        if Self::window_is_already_there(actual, intent, state.sync.asked) {
            return;
        }

        unsafe {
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
            SetWindowPos(
                state.hwnd as _,
                std::ptr::null_mut(),
                display_x,
                display_y,
                display_w,
                display_h,
                0x0004 /* SWP_NOZORDER */ | 0x0010 /* SWP_NOACTIVATE */ | 0x4000, /* SWP_ASYNCWINDOWPOS */
            );
            state.sync.asked = (display_x, display_y, display_w, display_h);
            state.sync.asked_once = true;
        }
    }

    /// `axes` are raw XInput units (see `shape_stick`). Movement is computed as
    /// pixels-per-second × `dt`, which is what `speed` is defined as, with the
    /// sub-pixel remainder carried in `leftover_*` so slow walks do not get
    /// rounded away to nothing.
    fn mouse_move(&mut self, axes: (f32, f32), dt: f64, inverted: bool) {
        if axes.0 == 0.0 && axes.1 == 0.0 {
            self.move_state.accel_accum = 0.0;
            self.move_state.cruise_time = 0.0;
            self.move_state.leftover_x = 0.0;
            self.move_state.leftover_y = 0.0;
            return;
        }
        let mut m = self.config.mouse.clone();
        let mut factor = 1.0;
        if m.sniper_enabled && self.current_lt > 0 {
            let trigger_ratio = (self.current_lt as f32) / 255.0;
            factor *= 1.0 - (1.0 - m.sniper_scale) * trigger_ratio;
        }
        // Smart pointer: ease off over links and buttons.
        let norm = ((axes.0 * axes.0 + axes.1 * axes.1).sqrt() / 32767.0).min(1.0);
        let over_target =
            m.smart_pointer && self.injected.is_none() && crate::platform::cursor_is_hand();
        self.move_state.target_slow = ease_toward(
            self.move_state.target_slow,
            target_slowdown(norm, over_target),
            dt,
        );
        factor *= 1.0 - (1.0 - m.smart_pointer_speed.clamp(0.1, 1.0)) * self.move_state.target_slow;
        if factor < 1.0 {
            m.speed *= factor;
            if m.speed_x > 0.0 {
                m.speed_x *= factor;
            }
            if m.speed_y > 0.0 {
                m.speed_y *= factor;
            }
            m.acceleration *= factor;
        }
        let (px, py) = pointer_delta(
            axes,
            &m,
            &mut self.move_state.accel_accum,
            &mut self.move_state.cruise_time,
            dt,
            self.move_state.leftover_x,
            self.move_state.leftover_y,
        );
        self.move_state.leftover_x = px.fract();
        self.move_state.leftover_y = py.fract();

        // Screen Y grows downwards; stick Y grows upwards, so the default
        // (`inverted == false`) negates it. The remainder is carried *after*
        // this sign is applied, otherwise a slow vertical walk alternates
        // between rounding up and rounding down and can stall.
        let y_scalar: f32 = if inverted { 1.0 } else { -1.0 };
        let (ix, iy) = (px.trunc() as i32, (py * y_scalar).trunc() as i32);
        if ix != 0 || iy != 0 {
            mouse::move_relative(ix, iy);
            crate::platform::check_controller_drag();
        }
    }

    /// Right stick → wheel. `axes` are raw XInput units.
    /// Accumulates sub-pixel ticks in `scroll_accum_*` so slow micro-deflection
    /// scrolling is butter-smooth and never dropped.
    fn mouse_scroll(&mut self, axes: (f32, f32), dt: f64, flip_y: bool) {
        let (ticks_x, ticks_y) = scroll_ticks(
            axes,
            &self.config.mouse,
            self.config.controller.right_stick_dead_zone as f32,
            dt,
            flip_y,
        );
        if ticks_x == 0.0 && ticks_y == 0.0 {
            // Stick released: drop the leftover fraction so the next touch
            // does not fire a stray wheel tick.
            self.move_state.scroll_accum_x = 0.0;
            self.move_state.scroll_accum_y = 0.0;
            return;
        }
        self.move_state.scroll_accum_y += ticks_y;
        self.move_state.scroll_accum_x += ticks_x;

        let step_y = self.move_state.scroll_accum_y.trunc() as i32;
        if step_y != 0 {
            self.move_state.scroll_accum_y -= step_y as f32;
            mouse::scroll_vertical(step_y);
        }

        let step_x = self.move_state.scroll_accum_x.trunc() as i32;
        if step_x != 0 {
            self.move_state.scroll_accum_x -= step_x as f32;
            mouse::scroll_horizontal(step_x);
        }
    }

    /// Feed controller input to the virtual keyboard while it is visible.
    /// The engine is in "keyboard mode": no normal bindings run this frame.
    fn feed_nav(&mut self, gp: &w32::XINPUT_GAMEPAD, dt: f64, split: bool, radial: bool) {
        #[cfg(feature = "gui")]
        crate::platform::bring_to_top(crate::vkeyboard::WINDOW_TITLE);

        let b = gp.wButtons;
        let newly = b & !self.nav_prev_buttons;
        const STICK_TH: i16 = 16000;

        let cur_pos = crate::win32::get_cursor_pos();
        let physical_mouse_moved = match (cur_pos, self.last_cursor_pos) {
            (Some(cur), Some(prev)) => (cur.0 - prev.0).abs() > 1 || (cur.1 - prev.1).abs() > 1,
            _ => false,
        };
        if cur_pos.is_some() {
            self.last_cursor_pos = cur_pos;
        }

        // Direction from D-pad arrows vs Mouse stick motion or physical mouse movement
        let dpad_moving = (b & (B_DPAD_RIGHT | B_DPAD_LEFT | B_DPAD_DOWN | B_DPAD_UP)) != 0;
        const MOUSE_STICK_DEADZONE: i32 = 4000;
        let mouse_moving = (gp.sThumbLX as i32).abs() > MOUSE_STICK_DEADZONE
            || (gp.sThumbLY as i32).abs() > MOUSE_STICK_DEADZONE
            || physical_mouse_moved;

        if split || radial || dpad_moving {
            // Split mode always shows both cursors, radial mode navigates the pie menu:
            // the sticks never drive the pointer there, so they cannot mean "the user went back to the mouse".
            self.nav_grid_active = true;
        } else if mouse_moving {
            self.nav_grid_active = false;
        }

        let mut dx: i32 = 0;
        let mut dy: i32 = 0;
        if b & B_DPAD_RIGHT != 0 || (split && gp.sThumbLX > STICK_TH) {
            dx += 1;
        }
        if b & B_DPAD_LEFT != 0 || (split && gp.sThumbLX < -STICK_TH) {
            dx -= 1;
        }
        if b & B_DPAD_DOWN != 0 || (split && gp.sThumbLY < -STICK_TH) {
            dy += 1;
        }
        if b & B_DPAD_UP != 0 || (split && gp.sThumbLY > STICK_TH) {
            dy -= 1;
        }
        let (dx, dy) = (dx.clamp(-1, 1), dy.clamp(-1, 1));

        // Movement with first-step-immediate + hold-repeat.
        let moving = dx != 0 || dy != 0;
        let step = if moving {
            if !self.nav_was_moving {
                self.nav_was_moving = true;
                self.nav_cooldown = 0.28;
                true
            } else if self.nav_cooldown <= 0.0 {
                self.nav_cooldown = 0.09;
                true
            } else {
                false
            }
        } else {
            self.nav_was_moving = false;
            self.nav_cooldown = 0.0;
            false
        };
        if moving && !step {
            // Count down only while holding a direction.
            self.nav_cooldown -= dt;
        }

        // Right stick discrete movement (for Dual-Stick Split Keyboard mode only).
        let mut rdx: i32 = 0;
        let mut rdy: i32 = 0;
        if split {
            if gp.sThumbRX > STICK_TH {
                rdx = 1;
            } else if gp.sThumbRX < -STICK_TH {
                rdx = -1;
            }
            if gp.sThumbRY > STICK_TH {
                rdy = -1;
            } else if gp.sThumbRY < -STICK_TH {
                rdy = 1;
            }
        }

        let moving_r = split && (rdx != 0 || rdy != 0);
        let step_r = if moving_r {
            if !self.nav_was_moving_right {
                self.nav_was_moving_right = true;
                self.nav_right_cooldown = 0.28;
                true
            } else if self.nav_right_cooldown <= 0.0 {
                self.nav_right_cooldown = 0.09;
                true
            } else {
                false
            }
        } else {
            self.nav_was_moving_right = false;
            self.nav_right_cooldown = 0.0;
            false
        };
        if moving_r && !step_r {
            self.nav_right_cooldown -= dt;
        }

        if let Some(nav_arc) = self.vk_nav.clone() {
            if let Ok(mut nav) = nav_arc.lock() {
                nav.stick_x = gp.sThumbLX as f32;
                nav.stick_y = gp.sThumbLY as f32;
                nav.right_stick_x = gp.sThumbRX as f32;
                nav.right_stick_y = gp.sThumbRY as f32;
                nav.right_stick_dead_zone = self.stick_dead_zone(Input::RightStick);
                if step {
                    nav.dx += dx;
                    nav.dy += dy;
                }
                if step_r {
                    nav.rx += rdx;
                    nav.ry += rdy;
                }
                // Two-way sync: if GUI or pointer interaction set grid_nav_active to false,
                // and user is not actively pressing D-pad, sync Engine state to false!
                if !nav.grid_nav_active && !dpad_moving && !split {
                    self.nav_grid_active = false;
                }
                nav.grid_nav_active = self.nav_grid_active;
                // Face buttons, mapped from the original `GetKeyboardModeBindings`:
                // If D-pad navigation or Radial mode is active: Button A selects the highlighted key/slice.
                // If mouse pointer is being used: Button A sends native mouse left-click!
                if newly & B_A != 0 {
                    if self.nav_grid_active || radial {
                        nav.select += 1;
                    } else {
                        crate::platform::note_controller_left_click();
                        mouse::button_down(mouse::MouseButton::Left);
                        self.nav_mouse_down = true;
                    }
                }
                if self.nav_mouse_down && (b & B_A == 0) {
                    mouse::button_up(mouse::MouseButton::Left);
                    self.nav_mouse_down = false;
                    // The click is over. Without this the "a click is in
                    // progress" flag stays set, and the text watcher then
                    // refuses to look at any later click — so the keyboard
                    // would stop appearing on its own for the rest of the
                    // session.
                    crate::platform::note_controller_left_release();
                }
                let now = crate::steady_seconds();
                const TRIGGER_TH: u8 = 40;
                // In split mode RT types the right-hand key, so it is not a modifier.
                let rt_held = !split && gp.bRightTrigger > TRIGGER_TH;

                // X button = Backspace (or Delete Whole Word if RT is held!)
                if newly & B_X != 0 {
                    if rt_held {
                        nav.delete_word += 1;
                    } else {
                        nav.backspace += 1;
                        self.nav_backspace_down = now;
                        self.nav_backspace_next = now + 0.40;
                    }
                } else if b & B_X != 0 && !rt_held {
                    if self.nav_backspace_down > 0.0 && now >= self.nav_backspace_next {
                        nav.backspace += 1;
                        self.nav_backspace_next = now + 0.065; // ~15 chars per sec clean deletion
                    }
                } else {
                    self.nav_backspace_down = 0.0;
                    self.nav_backspace_next = 0.0;
                }

                // Y button = Space (or Accept Top Prediction if RT is held!)
                if newly & B_Y != 0 {
                    if rt_held {
                        nav.accept_prediction += 1;
                    } else {
                        nav.space += 1;
                        self.nav_space_down = now;
                        self.nav_space_next = now + 0.40;
                    }
                } else if b & B_Y != 0 && !rt_held {
                    if self.nav_space_down > 0.0 && now >= self.nav_space_next {
                        nav.space += 1;
                        self.nav_space_next = now + 0.080;
                    }
                } else {
                    self.nav_space_down = 0.0;
                    self.nav_space_next = 0.0;
                }
                // PlayStation's circle button reports as B over XInput. The user
                // asked for it to close the keyboard, which is also the natural
                // "cancel" action.
                if newly & B_B != 0 {
                    nav.close += 1;
                    self.nav_suppress_buttons |= B_B;
                    if let Some(f) = &self.vk_visible {
                        #[cfg(feature = "gui")]
                        crate::vkeyboard::hide_keyboard(f);
                        #[cfg(not(feature = "gui"))]
                        f.store(false, Ordering::SeqCst);
                    }
                }
                // Shoulders: L1 (LB) moves caret left, R1 (RB) moves caret right
                // L1 (LB): Move caret left with continuous hold-to-repeat
                if newly & B_LEFT_SHOULDER != 0 {
                    nav.caret_left += 1;
                    self.nav_caret_left_down = now;
                    self.nav_caret_left_next = now + 0.35;
                } else if b & B_LEFT_SHOULDER != 0 {
                    if self.nav_caret_left_down > 0.0 && now >= self.nav_caret_left_next {
                        nav.caret_left += 1;
                        self.nav_caret_left_next = now + 0.065;
                    }
                } else {
                    self.nav_caret_left_down = 0.0;
                    self.nav_caret_left_next = 0.0;
                }

                // R1 (RB): Move caret right with continuous hold-to-repeat
                if newly & B_RIGHT_SHOULDER != 0 {
                    nav.caret_right += 1;
                    self.nav_caret_right_down = now;
                    self.nav_caret_right_next = now + 0.35;
                } else if b & B_RIGHT_SHOULDER != 0 {
                    if self.nav_caret_right_down > 0.0 && now >= self.nav_caret_right_next {
                        nav.caret_right += 1;
                        self.nav_caret_right_next = now + 0.065;
                    }
                } else {
                    self.nav_caret_right_down = 0.0;
                    self.nav_caret_right_next = 0.0;
                }

                // Analogue triggers. Normally L2 (LT) opens numbers and symbols
                // and R2 (RT) is Shift; in split mode they type the key under the
                // left and right cursor, like a Steam Deck.
                let lt_edge =
                    gp.bLeftTrigger > TRIGGER_TH && self.nav_prev_left_trigger <= TRIGGER_TH;
                let rt_edge =
                    gp.bRightTrigger > TRIGGER_TH && self.nav_prev_right_trigger <= TRIGGER_TH;
                if split {
                    if lt_edge {
                        nav.select_left += 1;
                    }
                    if rt_edge {
                        nav.select_right += 1;
                    }
                } else {
                    if lt_edge {
                        nav.layer += 1;
                    }
                    if rt_edge {
                        nav.shift += 1;
                    }
                }
                if radial && (rt_edge || (newly & B_RIGHT_SHOULDER != 0)) {
                    nav.select += 1;
                }

                // Start types Enter, or Shift+Enter if RT (Shift trigger) is held!
                if newly & B_START != 0 {
                    if rt_held {
                        nav.shift_enter += 1;
                    } else {
                        nav.enter += 1;
                    }
                }
                // Back (Select) switches language (EN <-> Arabic).
                if newly & B_BACK != 0 {
                    nav.lang += 1;
                }
                // Defer individual stick actions until the chord is resolved.
                if let Some(action) = self.nav_stick_chord.update(b, newly, dt) {
                    if action == B_LEFT_THUMB | B_RIGHT_THUMB {
                        nav.toggle_split += 1;
                        self.nav_suppress_buttons |= action;
                    } else if action == B_LEFT_THUMB {
                        nav.hide += 1;
                        self.nav_suppress_buttons |= action;
                        if let Some(f) = &self.vk_visible {
                            #[cfg(feature = "gui")]
                            crate::vkeyboard::hide_keyboard(f);
                            #[cfg(not(feature = "gui"))]
                            f.store(false, Ordering::SeqCst);
                        }
                    } else {
                        nav.reposition_toggle += 1;
                    }
                }
                nav.right_stick_x = gp.sThumbRX as f32;
                nav.right_stick_y = gp.sThumbRY as f32;
                nav.right_stick_dead_zone = self.stick_dead_zone(Input::RightStick);
            }
        }
        self.nav_prev_left_trigger = gp.bLeftTrigger;
        self.nav_prev_right_trigger = gp.bRightTrigger;

        self.nav_was_moving = moving;
        self.nav_prev_buttons = b;
    }

    /// Windows Task Switcher (Alt+Tab / Task View) controller navigation assist.
    /// Maps D-Pad, Left Stick, and shoulder buttons to arrow keys with repeat rate and haptic feedback.
    /// Maps A to Enter, B to Escape, X to Delete.
    fn feed_task_switcher(&mut self, gp: &w32::XINPUT_GAMEPAD, _now: f64, dt: f64) -> bool {
        let b = gp.wButtons;
        let newly = b & !self.switcher_prev_buttons;
        self.switcher_prev_buttons = b;

        const STICK_TH: i16 = 16000;
        let mut dx: i32 = 0;
        let mut dy: i32 = 0;

        if b & B_DPAD_RIGHT != 0 || gp.sThumbLX > STICK_TH {
            dx += 1;
        }
        if b & B_DPAD_LEFT != 0 || gp.sThumbLX < -STICK_TH {
            dx -= 1;
        }
        if b & B_DPAD_DOWN != 0 || gp.sThumbLY < -STICK_TH {
            dy += 1;
        }
        if b & B_DPAD_UP != 0 || gp.sThumbLY > STICK_TH {
            dy -= 1;
        }

        // Shoulder bumpers also step left/right
        if newly & B_LEFT_SHOULDER != 0 {
            dx -= 1;
        }
        if newly & B_RIGHT_SHOULDER != 0 {
            dx += 1;
        }

        let moving = dx != 0 || dy != 0;
        let step = if moving {
            if !self.switcher_was_moving {
                self.switcher_was_moving = true;
                self.switcher_cooldown = 0.28;
                true
            } else if self.switcher_cooldown <= 0.0 {
                self.switcher_cooldown = 0.16;
                true
            } else {
                false
            }
        } else {
            self.switcher_was_moving = false;
            self.switcher_cooldown = 0.0;
            false
        };
        if moving && !step {
            self.switcher_cooldown -= dt;
        }

        if step {
            if dx > 0 {
                w32::send_tap(0x27, 0x4D); // VK_RIGHT
                crate::sound::play_sfx(crate::sound::SoundEffect::RadialSnap);
                self.rumble_pulse(4000, 6000, 0.02);
            } else if dx < 0 {
                w32::send_tap(0x25, 0x4B); // VK_LEFT
                crate::sound::play_sfx(crate::sound::SoundEffect::RadialSnap);
                self.rumble_pulse(4000, 6000, 0.02);
            } else if dy > 0 {
                w32::send_tap(0x28, 0x50); // VK_DOWN
                crate::sound::play_sfx(crate::sound::SoundEffect::RadialSnap);
                self.rumble_pulse(4000, 6000, 0.02);
            } else if dy < 0 {
                w32::send_tap(0x26, 0x48); // VK_UP
                crate::sound::play_sfx(crate::sound::SoundEffect::RadialSnap);
                self.rumble_pulse(4000, 6000, 0.02);
            }
        }

        // Face buttons:
        // A = Select / Switch to window (VK_RETURN)
        if newly & B_A != 0 {
            w32::send_tap(0x0D, 0x1C);
            self.rumble_pulse(12000, 15000, 0.04);
            return true;
        }

        // B = Cancel / Dismiss (VK_ESCAPE)
        if newly & B_B != 0 {
            w32::send_tap(0x1B, 0x01);
            self.rumble_pulse(8000, 10000, 0.03);
            return true;
        }

        // X = Close window (VK_DELETE)
        if newly & B_X != 0 {
            w32::send_tap(0x2E, 0x53);
            self.rumble_pulse(16000, 20000, 0.05);
            return true;
        }

        true // Consume input and block mouse movement while in task switcher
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::MouseSettings;

    /// A configuration for tests that drive the engine.
    ///
    /// The engine pauses itself whenever the foreground window looks
    /// fullscreen, and that heuristic also matches a maximised window — so
    /// an engine test silently stops processing input depending on which
    /// window happens to be focused when the suite runs. Turning the check
    /// off keeps the tests hermetic: they exercise the input pipeline, not
    /// the state of the desktop underneath it.
    fn test_config() -> Config {
        Config {
            disable_in_fullscreen: false,
            ..Config::default()
        }
    }

    #[test]
    fn window_layer_maps_face_buttons_and_dpad_to_window_actions() {
        assert_eq!(window_layer_action(B_A), Some(Action::WindowToggleTopmost));
        assert_eq!(
            window_layer_action(B_B),
            Some(Action::WindowCloseUnderCursor)
        );
        assert_eq!(window_layer_action(B_X), Some(Action::WindowToggleRoll));
        assert_eq!(
            window_layer_action(B_Y),
            Some(Action::WindowCycleTransparency)
        );
        assert_eq!(
            window_layer_action(B_START),
            Some(Action::WindowToggleMaximizeUnderCursor)
        );
        assert_eq!(
            window_layer_action(B_DPAD_LEFT),
            Some(Action::SnapWindowLeft)
        );
        assert_eq!(
            window_layer_action(B_DPAD_RIGHT),
            Some(Action::SnapWindowRight)
        );
        assert_eq!(window_layer_action(B_DPAD_UP), Some(Action::MaximizeWindow));
        assert_eq!(
            window_layer_action(B_DPAD_DOWN),
            Some(Action::MinimizeWindow)
        );
        // The bumpers are the layer producers, not actions.
        assert_eq!(window_layer_action(B_LEFT_SHOULDER), None);
        assert_eq!(window_layer_action(B_RIGHT_SHOULDER), None);
        assert_eq!(window_layer_action(0), None);
    }

    #[test]
    fn a_window_action_that_moves_the_window_ends_the_stick_gesture() {
        // These move, roll up or close the window: a live gesture still holds
        // the rectangle from before and would pull the window straight back.
        for action in [
            Action::SnapWindowLeft,
            Action::SnapWindowRight,
            Action::MaximizeWindow,
            Action::MinimizeWindow,
            Action::WindowCloseUnderCursor,
            Action::WindowToggleRoll,
            Action::WindowToggleMaximizeUnderCursor,
            Action::WindowMinimizeUnderCursor,
            Action::WindowSnapTopLeft,
            Action::WindowSnapTopRight,
            Action::WindowSnapBottomLeft,
            Action::WindowSnapBottomRight,
        ] {
            assert!(
                window_action_changes_geometry(&action),
                "{action:?} changes the window and must end the gesture"
            );
        }
        // These leave the rectangle alone, so the gesture carries on.
        for action in [
            Action::WindowToggleTopmost,
            Action::WindowCycleTransparency,
            Action::WindowLower,
        ] {
            assert!(
                !window_action_changes_geometry(&action),
                "{action:?} does not move the window"
            );
        }
    }

    #[test]
    fn a_window_that_is_already_there_is_not_asked_again() {
        let rect = (100, 100, 400, 300);
        assert!(Engine::window_is_already_there(rect, rect, rect));
        // The window has not reached the requested rectangle yet.
        assert!(!Engine::window_is_already_there(
            rect,
            (101, 100, 400, 300),
            rect
        ));
        // The window happens to be there, but the last request was another
        // rectangle: the request is made again rather than assumed.
        assert!(!Engine::window_is_already_there(
            rect,
            rect,
            (99, 100, 400, 300)
        ));
    }

    #[test]
    fn a_window_starts_from_a_standstill_and_reaches_full_speed() {
        let zone = 8689.0;
        let dt = 1.0 / 125.0;
        // Inside the dead zone nothing moves.
        assert_eq!(
            window_stick_delta((zone, 0.0), zone, 1200.0, dt),
            (0.0, 0.0)
        );
        // Just outside it the window creeps instead of setting off at a
        // quarter of its top speed.
        let creep = window_stick_delta((zone + 60.0, 0.0), zone, 1200.0, dt).0;
        assert!(creep > 0.0 && creep < 0.6, "creep was {creep}");
        // Full deflection gives the full speed.
        let full = window_stick_delta((32767.0, 0.0), zone, 1200.0, dt).0;
        assert!((full - 1200.0 * dt as f32).abs() < 0.01, "full was {full}");
        // Up on the stick is up on the screen, and a diagonal push is no
        // faster than a straight one.
        let (dx, dy) = window_stick_delta((16384.0, 16384.0), zone, 1200.0, dt);
        assert!(dx > 0.0 && dy < 0.0);
        let len = (dx * dx + dy * dy).sqrt();
        let mag = (16384.0f32 * 16384.0 * 2.0).sqrt();
        let push = ((mag - zone) / (32767.0 - zone)).powf(1.35);
        let expected = 1200.0 * push * dt as f32;
        assert!(
            (len - expected).abs() < 0.01,
            "diagonal was {len}, expected {expected}"
        );
    }

    #[test]
    fn slow_movement_keeps_its_fraction() {
        // At a third of a pixel a frame the drawn position stays put for two
        // frames, but the free position has to keep the fraction: rounding it
        // back would leave the window stuck.
        let mut free = 0.0f32;
        for _ in 0..10 {
            free += 0.3;
            let display = free.round() as i32;
            free = Engine::clamp_free_position((free, 0.0), (display, 0), (display, 0)).0;
        }
        assert!(
            (free - 3.0).abs() < 0.001,
            "free position drifted to {free}"
        );
        // A clamp that moves the window takes the free position with it, so
        // pulling away from the edge moves at once instead of after a run-up.
        let (x, y) = Engine::clamp_free_position((10.4, 10.6), (10, 11), (7, 11));
        assert!((x - 7.4).abs() < 0.001, "clamped free x was {x}");
        assert!((y - 10.6).abs() < 0.001, "clamped free y was {y}");
    }

    #[test]
    fn profile_names_cannot_escape_the_profiles_folder() {
        assert!(profile_stem_is_safe("Default"));
        assert!(profile_stem_is_safe("my profile"));
        assert!(profile_stem_is_safe("game.v2"));
        assert!(!profile_stem_is_safe(""));
        assert!(!profile_stem_is_safe("."));
        assert!(!profile_stem_is_safe(".."));
        assert!(!profile_stem_is_safe("../evil"));
        assert!(!profile_stem_is_safe("nested/profile"));
        assert!(!profile_stem_is_safe(r"nested\profile"));
        assert!(!profile_stem_is_safe(r"C:\Windows\evil"));
        assert!(!profile_stem_is_safe(r"\\server\share\evil"));
    }

    #[test]
    fn auto_repeat_resyncs_after_a_stall_instead_of_bursting() {
        let step = 1.0 + 0.033;
        // On cadence: one step past the last repeat.
        assert_eq!(next_repeat_time(1.0, 1.033, 0.033), step);
        // A slightly late frame keeps the steady cadence.
        assert_eq!(next_repeat_time(1.0, 1.040, 0.033), step);
        // A long stall (test paused, pad reconnected) resyncs to now.
        assert_eq!(next_repeat_time(1.0, 3.0, 0.033), 3.0);
    }

    fn ms() -> MouseSettings {
        MouseSettings::default()
    }

    #[test]
    fn disconnect_releases_digital_state_after_hardware_flag_clears() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(xinput, test_config());
        let entry = engine
            .digital
            .first_mut()
            .expect("default profile has buttons");
        entry.def.action = Action::DoNothing;
        entry.is_down = true;
        entry.was_pressed = true;
        engine.was_connected = false;

        engine.release_all_if_needed();

        assert!(engine
            .digital
            .iter()
            .all(|entry| !entry.is_down && !entry.was_pressed));
    }

    #[test]
    fn back_start_recovers_control_when_disabled_without_repeating() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut config = Config {
            enabled: false,
            ..test_config()
        };
        config.controller.haptic_feedback = false;
        let mut engine = Engine::new(xinput, config);
        let mut pad = w32::XINPUT_GAMEPAD {
            wButtons: B_BACK | B_START,
            ..Default::default()
        };
        engine.set_injected_gamepad(Some(pad));
        engine.update(0.0, 0.008);
        assert!(engine.is_enabled());
        engine.update(0.008, 0.008);
        assert!(
            engine.is_enabled(),
            "holding the chord must toggle only once"
        );

        pad.wButtons = 0;
        engine.set_injected_gamepad(Some(pad));
        engine.update(0.016, 0.008);
        pad.wButtons = B_BACK | B_START;
        engine.set_injected_gamepad(Some(pad));
        engine.update(0.024, 0.008);
        assert!(!engine.is_enabled());
    }

    #[test]
    fn smart_pointer_slows_fine_aim_but_not_a_full_sweep() {
        assert_eq!(target_slowdown(0.3, false), 0.0, "no target, no slowdown");
        assert_eq!(
            target_slowdown(0.3, true),
            1.0,
            "gentle aim over a link is slowed fully"
        );
        assert_eq!(
            target_slowdown(1.0, true),
            0.0,
            "a full push sweeps past at full speed"
        );
        let mid = target_slowdown(0.8, true);
        assert!(mid > 0.0 && mid < 1.0);
        let mut last = 2.0;
        for i in 0..=20 {
            let v = target_slowdown(i as f32 / 20.0, true);
            assert!(v <= last + 1e-6, "slowdown never grows with deflection");
            last = v;
        }
    }

    #[test]
    fn smart_pointer_eases_in_instead_of_jumping() {
        let after_one_frame = ease_toward(0.0, 1.0, 0.008);
        assert!(
            after_one_frame > 0.0 && after_one_frame < 0.25,
            "{after_one_frame}"
        );
        let mut v = 0.0;
        for _ in 0..40 {
            v = ease_toward(v, 1.0, 0.008);
        }
        assert!(v > 0.95, "settles within a third of a second");
        assert_eq!(
            ease_toward(0.5, 1.0, 1.0),
            1.0,
            "a long frame never overshoots"
        );
    }

    #[test]
    fn window_layer_takes_over_and_keeps_held_buttons_quiet_on_exit() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(xinput, test_config());
        let bumpers = B_LEFT_SHOULDER | B_RIGHT_SHOULDER;

        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: bumpers,
            ..Default::default()
        }));
        engine.update(0.0, 0.008);
        assert!(engine.window_layer, "both bumpers enter the window layer");

        // Release RB: the layer closes and the bumper still held stays quiet.
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_SHOULDER,
            ..Default::default()
        }));
        engine.update(0.008, 0.008);
        assert!(!engine.window_layer, "releasing a bumper leaves the layer");
        assert_ne!(engine.window_suppress_buttons & B_LEFT_SHOULDER, 0);

        // Release the second bumper: suppression clears.
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        engine.update(0.016, 0.008);
        assert_eq!(engine.window_suppress_buttons, 0);
    }

    #[test]
    fn window_layer_waits_for_the_sticks_to_centre_before_moving_a_window() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(xinput, test_config());
        let bumpers = B_LEFT_SHOULDER | B_RIGHT_SHOULDER;

        // Both bumpers down with the right stick already pushed.
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: bumpers,
            sThumbRX: 20000,
            ..Default::default()
        }));
        engine.update(0.0, 0.008);
        assert!(engine.window_layer);
        assert!(
            !engine.window_drag_armed,
            "a deflected stick must not arm the layer"
        );
        assert!(
            engine.stick_drag_state.is_none(),
            "no window is grabbed on entry"
        );

        // Centring the stick arms it.
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: bumpers,
            ..Default::default()
        }));
        engine.update(0.008, 0.008);
        assert!(engine.window_drag_armed, "centring arms the layer");
    }

    #[test]
    fn steering_the_pointer_with_the_left_stick_does_not_stop_a_window_move() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(xinput, test_config());
        let bumpers = B_LEFT_SHOULDER | B_RIGHT_SHOULDER;

        // Entering the layer while the mouse stick is held over: the right
        // stick still has to be able to move a window, and the held left
        // stick must not be able to resize one.
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: bumpers,
            sThumbLX: 20000,
            ..Default::default()
        }));
        engine.update(0.0, 0.008);
        assert!(engine.window_layer);
        assert!(
            engine.window_drag_armed,
            "the resting right stick may move a window"
        );
        assert!(
            !engine.window_resize_armed,
            "the held left stick must not resize one"
        );

        // Centring the left stick arms the resize too.
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: bumpers,
            ..Default::default()
        }));
        engine.update(0.008, 0.008);
        assert!(engine.window_resize_armed);
    }

    #[test]
    fn a_window_that_was_just_let_go_is_picked_up_again_before_the_one_under_the_pointer() {
        let now = std::time::Instant::now();
        assert_eq!(recently_used(Some((42, now)), now), Some(42));
        assert_eq!(
            recently_used(
                Some((42, now - std::time::Duration::from_millis(1400))),
                now
            ),
            Some(42)
        );
        assert_eq!(
            recently_used(
                Some((42, now - std::time::Duration::from_millis(1600))),
                now
            ),
            None
        );
        assert_eq!(recently_used(None, now), None);
    }

    #[test]
    fn the_magnet_grips_edges_corners_and_keeps_up_with_the_stick() {
        let work = (0.0, 0.0, 1920.0, 1080.0);
        let free = (false, false);
        let mid = (100.0, 100.0, 800.0, 600.0);
        // Nothing near an edge: the frame is left alone.
        assert_eq!(
            Engine::magnet_frame(mid, work, (-7.0, 7.0), 15.0, free),
            (100.0, 100.0)
        );
        // Coming up to the left edge.
        let near = (9.0, 100.0, 800.0, 600.0);
        assert_eq!(
            Engine::magnet_frame(near, work, (-7.0, 0.0), 15.0, free).0,
            0.0
        );
        // Standing still just inside the band: still lined up.
        assert_eq!(
            Engine::magnet_frame(near, work, (0.0, 0.0), 15.0, free).0,
            0.0
        );
        // A window that was not lined up is not caught while pulling away.
        assert_eq!(
            Engine::magnet_frame(near, work, (7.0, 0.0), 15.0, free).0,
            9.0
        );
        // One frame can be wider than a fixed band. 30 px inside at 20 px a
        // frame is still caught, because the band grows with the movement.
        let fast = (30.0, 100.0, 800.0, 600.0);
        assert_eq!(
            Engine::magnet_frame(fast, work, (-20.0, 0.0), 15.0, free).0,
            0.0
        );
        // Far enough that even a fast frame is not a snap.
        let far = (80.0, 100.0, 800.0, 600.0);
        assert_eq!(
            Engine::magnet_frame(far, work, (-20.0, 0.0), 15.0, free).0,
            80.0
        );
        // Near the corner: the top is gripped, so the left catches from the
        // wider corner band instead of sliding past.
        let corner = (35.0, 3.0, 800.0, 600.0);
        assert_eq!(
            Engine::magnet_frame(corner, work, (-7.0, -7.0), 15.0, free),
            (0.0, 0.0)
        );
        // The same 35 px without the other axis near an edge is not a corner.
        let edge = (35.0, 300.0, 800.0, 600.0);
        assert_eq!(
            Engine::magnet_frame(edge, work, (-7.0, 0.0), 15.0, free),
            (35.0, 300.0)
        );
    }

    #[test]
    fn a_lined_up_window_has_to_be_pulled_out_of_the_grip() {
        let work = (0.0, 0.0, 1920.0, 1080.0);
        // Lined up on the left edge, with the free position 9 px inside.
        let near = (9.0, 100.0, 800.0, 600.0);
        // A 7 px pull used to let go on the first frame; once the edge is
        // held it stays lined up.
        assert_eq!(
            Engine::magnet_frame(near, work, (7.0, 0.0), 15.0, (true, false)).0,
            0.0
        );
        // A gentle pull keeps holding for a few frames...
        let nudged = (20.0, 100.0, 800.0, 600.0);
        assert_eq!(
            Engine::magnet_frame(nudged, work, (3.0, 0.0), 15.0, (true, false)).0,
            0.0
        );
        // ...and further out than the band plus the plug it lets go.
        let pulled = (30.0, 100.0, 800.0, 600.0);
        assert_eq!(
            Engine::magnet_frame(pulled, work, (7.0, 0.0), 15.0, (true, false)).0,
            30.0
        );
        // Pushing on still carries the window past the edge at once.
        let over = (-3.0, 100.0, 800.0, 600.0);
        assert_eq!(
            Engine::magnet_frame(over, work, (-7.0, 0.0), 15.0, (true, false)).0,
            -3.0
        );
        // The right edge resists a pull in the same way.
        let right = (1105.0, 100.0, 800.0, 600.0);
        assert_eq!(
            Engine::magnet_frame(right, work, (-7.0, 0.0), 15.0, (true, false)).0,
            1120.0
        );
    }

    #[test]
    fn the_resize_grabs_the_corner_the_stick_pushes_toward() {
        // A cardinal push grabs one side, and the side matches the push.
        assert_eq!(
            ResizeEdges::from_stick(20_000.0, 0.0),
            Some(ResizeEdges {
                right: true,
                ..Default::default()
            })
        );
        assert_eq!(
            ResizeEdges::from_stick(-20_000.0, 0.0),
            Some(ResizeEdges {
                left: true,
                ..Default::default()
            })
        );
        // Raw XInput Y grows upwards, so pushing up grabs the top.
        assert_eq!(
            ResizeEdges::from_stick(0.0, 20_000.0),
            Some(ResizeEdges {
                top: true,
                ..Default::default()
            })
        );
        assert_eq!(
            ResizeEdges::from_stick(0.0, -20_000.0),
            Some(ResizeEdges {
                bottom: true,
                ..Default::default()
            })
        );
        // A little noise does not turn a side into a corner.
        assert_eq!(
            ResizeEdges::from_stick(20_000.0, 5_000.0),
            Some(ResizeEdges {
                right: true,
                ..Default::default()
            })
        );
        // Roughly diagonal: the corner between the two pushes.
        assert_eq!(
            ResizeEdges::from_stick(20_000.0, 20_000.0),
            Some(ResizeEdges {
                top: true,
                right: true,
                ..Default::default()
            })
        );
        assert_eq!(
            ResizeEdges::from_stick(-20_000.0, -20_000.0),
            Some(ResizeEdges {
                bottom: true,
                left: true,
                ..Default::default()
            })
        );
        // Nothing pushed: nothing to grab.
        assert_eq!(ResizeEdges::from_stick(0.0, 0.0), None);
        // The overlay is told about exactly the grabbed sides.
        let edges = ResizeEdges::from_stick(15_000.0, -15_000.0).unwrap();
        assert_eq!(edges.overlay(), (false, false, true, true));
    }

    #[test]
    fn releasing_input_lets_go_of_the_keyboard_pointer_click() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(xinput, test_config());
        engine.nav_mouse_down = true;
        engine.drag_locked = true;
        engine.release_all_if_needed();
        assert!(
            !engine.nav_mouse_down,
            "a disconnect while holding A must not leave the left button down"
        );
        assert!(!engine.drag_locked);
    }

    #[test]
    fn releasing_the_scroll_stick_drops_the_leftover_tick() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(xinput, test_config());
        engine.move_state.scroll_accum_y = 0.9;
        engine.mouse_scroll((0.0, 0.0), 0.008, false);
        assert_eq!(engine.move_state.scroll_accum_y, 0.0);
    }

    #[test]
    fn status_snapshot_uses_cached_connection_and_battery() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(xinput, test_config());
        engine.was_connected = true;
        engine.battery_cache = Some((0x02, 0x01));
        let status = engine.runtime_status();
        assert!(status.connected);
        assert_eq!(status.battery_level, Some(1));
        engine.battery_cache = Some((0xFF, 0x00)); // unknown type: no level, not "empty"
        assert_eq!(engine.runtime_status().battery_level, None);
    }

    #[test]
    fn the_keyboard_pointer_click_is_released_so_the_watcher_keeps_working() {
        // A click that is "in progress" stops the text watcher from looking
        // at any later click, and the on-screen keyboard then never appears
        // on its own again. The flag has to be cleared when the button goes
        // up.
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(xinput, test_config());
        engine.nav_mouse_down = true;
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_A,
            ..Default::default()
        }));
        engine.set_vk_nav(Arc::new(Mutex::new(crate::vknav::VkNav::default())));
        engine.set_vk_handle(Arc::new(AtomicBool::new(true)));
        engine.nav_active = true;
        // A press, then the button up: the click must be over.
        engine.update(0.0, 0.008);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: 0,
            ..Default::default()
        }));
        engine.update(0.008, 0.008);
        assert!(
            !engine.nav_mouse_down,
            "the pointer click must not stay in progress after the button is up"
        );
    }

    /// A click that was never released must not count for ever.
    #[test]
    fn a_click_that_was_never_released_stops_counting_after_a_while() {
        let now = 1_000_000u64;
        assert!(!crate::platform::click_is_stale(now, now));
        assert!(!crate::platform::click_is_stale(now, now + 1_999));
        assert!(crate::platform::click_is_stale(now, now + 2_001));
    }

    #[cfg(feature = "gui")]
    #[test]
    fn the_l3_and_r3_chord_is_not_lost_to_the_frame_timing() {
        // L3 and R3 are almost never pressed inside the same 8 ms frame, so
        // the chord has to be recognised across two of them: L3 on its own
        // waits one frame to see whether R3 joins it.
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let nav = Arc::new(Mutex::new(crate::vknav::VkNav::default()));
        let mut engine = Engine::new(xinput, test_config());
        engine.set_vk_nav(nav.clone());
        // The navigation feed only runs while the keyboard is on screen.
        engine.set_vk_handle(Arc::new(AtomicBool::new(true)));
        engine.nav_active = true;

        // L3 alone, then R3 joins it a frame later.
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_THUMB,
            ..Default::default()
        }));
        engine.update(0.0, 0.008);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_THUMB | B_RIGHT_THUMB,
            ..Default::default()
        }));
        engine.update(0.008, 0.008);

        let drained = nav.lock().unwrap().drain();
        assert_eq!(
            drained.toggle_split, 1,
            "L3 and R3 together switch the split mode"
        );
        assert_eq!(
            drained.hide, 0,
            "the chord must not also close the keyboard"
        );
    }

    #[cfg(feature = "gui")]
    #[test]
    fn l3_on_its_own_still_closes_the_keyboard() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let nav = Arc::new(Mutex::new(crate::vknav::VkNav::default()));
        let mut engine = Engine::new(xinput, test_config());
        engine.set_vk_nav(nav.clone());
        engine.set_vk_handle(Arc::new(AtomicBool::new(true)));
        engine.nav_active = true;

        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: B_LEFT_THUMB,
            ..Default::default()
        }));
        engine.update(0.0, 0.008);
        // The next frame, with R3 nowhere near it.
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            wButtons: 0,
            ..Default::default()
        }));
        engine.update(0.008, 0.008);

        let drained = nav.lock().unwrap().drain();
        assert_eq!(drained.hide, 1, "L3 on its own closes the keyboard");
        assert_eq!(drained.toggle_split, 0);
    }

    #[test]
    fn profile_cycling_wraps_in_both_directions() {
        let stems: Vec<String> = ["Default", "Browser", "Games"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(step_profile(&stems, "Default", true), "Browser");
        assert_eq!(
            step_profile(&stems, "games", true),
            "Default",
            "matching ignores case"
        );
        assert_eq!(step_profile(&stems, "Default", false), "Games");
        assert_eq!(step_profile(&stems, "Deleted", true), "Default");
        assert_eq!(step_profile(&[], "x", true), crate::profiles::DEFAULT_NAME);
    }

    #[test]
    fn triggers_release_below_the_press_threshold() {
        // Pressing needs the full threshold; holding survives a small dip.
        assert!(!input_active(Input::LeftTrigger, 0, 25, 0, 30, false));
        assert!(input_active(Input::LeftTrigger, 0, 30, 0, 30, false));
        assert!(input_active(Input::LeftTrigger, 0, 25, 0, 30, true));
        assert!(!input_active(Input::LeftTrigger, 0, 21, 0, 30, true));
        // Buttons are digital and unaffected.
        assert!(input_active(Input::A, B_A, 0, 0, 30, true));
        assert!(!input_active(Input::A, 0, 0, 0, 30, true));
    }

    #[cfg(feature = "gui")] // the keyboard overlay only exists with the GUI
    fn keyboard_engine(split: bool) -> (Engine, Arc<Mutex<VkNav>>) {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut config = test_config();
        config.controller.haptic_feedback = false;
        let mut engine = Engine::new(xinput, config);
        let nav = Arc::new(Mutex::new(VkNav {
            split_mode: split,
            ..Default::default()
        }));
        engine.set_vk_nav(nav.clone());
        engine.set_vk_handle(Arc::new(AtomicBool::new(true)));
        (engine, nav)
    }

    #[cfg(feature = "gui")] // the keyboard overlay only exists with the GUI
    #[test]
    fn split_keyboard_types_with_the_triggers_instead_of_shift_and_symbols() {
        let (mut engine, nav) = keyboard_engine(true);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        engine.update(0.0, 0.008);
        let pull = w32::XINPUT_GAMEPAD {
            bLeftTrigger: 200,
            bRightTrigger: 200,
            ..Default::default()
        };
        engine.set_injected_gamepad(Some(pull));
        engine.update(0.008, 0.008);
        let fed = nav.lock().unwrap().drain();
        assert_eq!((fed.select_left, fed.select_right), (1, 1));
        assert_eq!((fed.layer, fed.shift), (0, 0));
        assert!(fed.grid_nav_active, "split cursors are always shown");
    }

    #[cfg(feature = "gui")] // the keyboard overlay only exists with the GUI
    #[test]
    fn split_keyboard_moves_the_left_cursor_with_the_left_stick() {
        let (mut engine, nav) = keyboard_engine(true);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        engine.update(0.0, 0.008);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            sThumbLX: 30000,
            ..Default::default()
        }));
        engine.update(0.008, 0.008);
        assert_eq!(nav.lock().unwrap().drain().dx, 1);
    }

    #[cfg(feature = "gui")] // the keyboard overlay only exists with the GUI
    #[test]
    fn normal_keyboard_keeps_triggers_as_symbols_and_shift() {
        let (mut engine, nav) = keyboard_engine(false);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        engine.update(0.0, 0.008);
        let pull = w32::XINPUT_GAMEPAD {
            bLeftTrigger: 200,
            bRightTrigger: 200,
            ..Default::default()
        };
        engine.set_injected_gamepad(Some(pull));
        engine.update(0.008, 0.008);
        let fed = nav.lock().unwrap().drain();
        assert_eq!((fed.layer, fed.shift), (1, 1));
        assert_eq!((fed.select_left, fed.select_right), (0, 0));
    }

    #[cfg(feature = "gui")]
    #[test]
    fn normal_keyboard_right_stick_does_not_generate_grid_steps() {
        let (mut engine, nav) = keyboard_engine(false);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        engine.update(0.0, 0.008);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            sThumbRX: 30000,
            sThumbRY: 30000,
            ..Default::default()
        }));
        engine.update(0.008, 0.008);
        let fed = nav.lock().unwrap().drain();
        assert_eq!(
            (fed.rx, fed.ry),
            (0, 0),
            "Right stick must not generate discrete grid steps in normal mode"
        );
    }

    #[cfg(feature = "gui")]
    #[test]
    fn split_keyboard_right_stick_generates_grid_steps() {
        let (mut engine, nav) = keyboard_engine(true);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        engine.update(0.0, 0.008);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
            sThumbRX: 30000,
            ..Default::default()
        }));
        engine.update(0.008, 0.008);
        assert_eq!(
            nav.lock().unwrap().drain().rx,
            1,
            "Right stick moves right cursor in split mode"
        );
    }

    #[test]
    fn disabled_engine_releases_once_and_then_stays_quiet() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut config = Config {
            enabled: false,
            ..test_config()
        };
        config.controller.haptic_feedback = false;
        let mut engine = Engine::new(xinput, config);
        engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD::default()));
        engine.quiesced = false;
        engine.update(0.0, 0.008);
        assert!(engine.quiesced, "first disabled frame releases held input");
        engine.digital[0].is_down = true; // would be cleared by a repeated release
        engine.update(0.008, 0.008);
        assert!(
            engine.digital[0].is_down,
            "later frames do not repeat the release"
        );
    }

    #[test]
    fn auto_profile_returns_to_the_users_choice() {
        let xinput = w32::XInputApi::load().expect("Windows XInput is available");
        let mut engine = Engine::new(
            xinput,
            Config {
                active_profile: "Mine".into(),
                ..test_config()
            },
        );
        engine.set_auto_profile("Game", Vec::new());
        assert_eq!(engine.config().active_profile, "Game");
        assert!(
            engine.changed_base_profile().is_none(),
            "an auto switch is never saved"
        );
        engine.clear_auto_profile();
        assert_eq!(engine.config().active_profile, "Mine");
        assert_eq!(engine.config().bindings.len(), default_profile().len());
        engine.set_profile("Other", Vec::new());
        assert_eq!(
            engine.changed_base_profile().map(|(s, _)| s),
            Some("Other".into())
        );
    }

    #[test]
    fn dead_zone_blocks_everything_below_it() {
        let m = ms();
        let dz = 7849.0;
        // Straight down the dead zone, and just inside it.
        assert_eq!(shape_stick(dz - 1.0, 0.0, &m, dz), (0.0, 0.0));
        assert_eq!(shape_stick(dz * 0.5, dz * 0.5, &m, dz), (0.0, 0.0));
        // Exactly at the edge it starts to move.
        let (x, _) = shape_stick(dz + 500.0, 0.0, &m, dz);
        assert!(x > 0.0, "movement must begin past the dead zone, got {x}");
    }

    #[test]
    fn shaped_output_is_in_raw_xinput_units() {
        // Regression guard: this used to return a 0..1 ratio, which made the
        // acceleration threshold meaningless and starved the pointer of speed.
        let m = ms();
        let (x, y) = shape_stick(32767.0, 0.0, &m, 7849.0);
        assert!(x > 30000.0, "full right must stay in raw units, got {x}");
        assert!(y.abs() < 1.0);
    }

    #[test]
    fn diagonal_gate_snaps_near_centre_to_eight_ways() {
        let mut m = ms();
        m.diagonal_range = 12.0;
        // A tiny off-axis nudge must come out as a pure axis, not a diagonal.
        let (x, y) = shape_stick(3000.0, 400.0, &m, 100.0);
        assert!(
            y.abs() < 0.01 || x.abs() < 0.01,
            "expected a cardinal direction, got ({x}, {y})"
        );
        // Well past the gate the true angle is preserved again.
        let (x2, y2) = shape_stick(20000.0, 20000.0, &m, 100.0);
        assert!(
            (x2 - y2).abs() < 1.0,
            "diagonal must stay diagonal: {x2},{y2}"
        );
    }

    #[test]
    fn diagonal_default_is_pure_free_analog() {
        let m = ms();
        let (_x, y) = shape_stick(3000.0, 400.0, &m, 100.0);
        assert!(y > 350.0, "true analog angle must be preserved: {y}");
    }

    #[test]
    fn max_zone_saturates_instead_of_climbing_to_the_rail() {
        let mut m = ms();
        m.max_zone = 20000.0;
        // Beyond max_zone the magnitude must stop growing.
        let (x1, _) = shape_stick(20000.0, 0.0, &m, 1000.0);
        let (x2, _) = shape_stick(32767.0, 0.0, &m, 1000.0);
        assert!((x1 - x2).abs() < 1.0, "saturated: {x1} vs {x2}");
    }

    #[test]
    fn pointer_follows_the_stick_in_all_eight_directions() {
        // The regression that started all of this: `atan2` was called as
        // atan2(x, y), rotating every snapped direction by 90 degrees, so
        // "push right" moved the pointer up.
        let m = ms();
        let mut accel = 0.0;
        let dt = 1.0 / 125.0;
        // Past the default gate, so the 8-way snap is not applied and the true
        // angle must be preserved.
        let push = 32000.0f32;
        let d = std::f32::consts::FRAC_1_SQRT_2;
        let cases: [(f32, f32, &str); 8] = [
            (1.0, 0.0, "right"),
            (-1.0, 0.0, "left"),
            (0.0, 1.0, "up"),
            (0.0, -1.0, "down"),
            (d, d, "up-right"),
            (-d, d, "up-left"),
            (d, -d, "down-right"),
            (-d, -d, "down-left"),
        ];
        for (dx, dy, name) in cases {
            let mut cruise = 0.0;
            let (px, py) = pointer_delta(
                (dx * push, dy * push),
                &m,
                &mut accel,
                &mut cruise,
                dt,
                0.0,
                0.0,
            );
            // Compare the direction only: AltSnap and the cruise curve scale
            // the magnitude, never the direction.
            let got = (px.signum(), py.signum());
            let want = (dx.signum(), dy.signum());
            assert_eq!(got, want, "{name}: wrong direction");
        }
    }

    #[test]
    fn screen_y_inversion_makes_up_go_up() {
        // `inverted == false` is the default, and it must send a stick-up push
        // to a *negative* screen delta because screen Y grows downward.
        let m = ms();
        let mut accel = 0.0;
        let mut cruise = 0.0;
        let (_px, py) = pointer_delta(
            (0.0, 30000.0),
            &m,
            &mut accel,
            &mut cruise,
            1.0 / 125.0,
            0.0,
            0.0,
        );
        assert!(py > 0.0, "stick up must produce positive stick-space Y");
        let iy = (-py).trunc() as i32;
        assert!(
            iy <= 0,
            "stick up must move the cursor up (negative screen Y), got {iy}"
        );
        // And `inverted == true` does the opposite.
        let iy2 = (py * 1.0f32).trunc() as i32;
        assert!(
            iy2 >= 0,
            "inverted=true should move the cursor down, got {iy2}"
        );
    }

    #[test]
    fn leftover_carries_sub_pixel_motion_instead_of_losing_it() {
        // At a low speed each frame is a fraction of a pixel; without the carry
        // the pointer would round to zero and never move.
        let mut m = ms();
        m.speed = 30.0; // 30 px/s at 125 Hz = 0.24 px/frame
        m.acceleration = 0.0;
        let dt = 1.0 / 125.0;
        let mut accel = 0.0;
        let mut cruise = 0.0;
        let mut lx = 0.0f32;
        let mut ly = 0.0f32;
        let mut moved = 0i32;
        for _ in 0..25 {
            let (px, py) = pointer_delta((20000.0, 0.0), &m, &mut accel, &mut cruise, dt, lx, ly);
            moved += px.trunc() as i32;
            lx = px.fract();
            ly = py.fract();
        }
        assert!(
            moved > 0,
            "slow movement rounded away to nothing over 25 frames"
        );
    }

    #[test]
    fn leftover_is_stable_for_vertical_walks() {
        // The remainder used to be stored before the Y sign flip, so a slow
        // vertical walk oscillated between +0 and -0 and could stall.
        let mut m = ms();
        m.speed = 60.0;
        m.acceleration = 0.0;
        m.altsnap_enabled = false; // keep the per-frame step constant
        let dt = 1.0 / 125.0;
        let mut accel = 0.0;
        let mut cruise = 0.0;
        let mut ly = 0.0f32;
        let mut total = 0.0f32;
        for _ in 0..25 {
            let (px, py) = pointer_delta((0.0, 30000.0), &m, &mut accel, &mut cruise, dt, 0.0, ly);
            let screen_y = -py; // default: not inverted
            total += screen_y.trunc();
            ly = py.fract();
            let _ = px;
        }
        assert!(
            total < 0.0,
            "a sustained upward push must accumulate upward screen motion, got {total}"
        );
    }

    #[test]
    fn temporal_cruise_acceleration_scales_speed_over_time() {
        let m = ms();
        let mut accel = 0.0;
        let mut cruise = 0.0;
        let dt = 0.01;

        // Frame 1: Initial push past modifier_zone (30000 > 10000)
        let (p1, _) = pointer_delta((30000.0, 0.0), &m, &mut accel, &mut cruise, dt, 0.0, 0.0);

        // Simulate holding stick for 1.5 seconds
        for _ in 0..150 {
            let _ = pointer_delta((30000.0, 0.0), &m, &mut accel, &mut cruise, dt, 0.0, 0.0);
        }
        let (p2, _) = pointer_delta((30000.0, 0.0), &m, &mut accel, &mut cruise, dt, 0.0, 0.0);

        assert!(
            p2 > p1 * 1.3,
            "sustained stick hold must progressively cruise faster: p1={p1}, p2={p2}"
        );
    }

    #[test]
    fn scroll_up_is_positive_ticks() {
        // MOUSEEVENTF_WHEEL scrolls up for positive ticks and the stick's Y is
        // positive when pushed up. Negating made "push up" scroll down.
        let m = ms();
        let (_, up) = scroll_ticks((0.0, 30000.0), &m, 8689.0, 1.0 / 125.0, false);
        let (_, down) = scroll_ticks((0.0, -30000.0), &m, 8689.0, 1.0 / 125.0, false);
        assert!(
            up > 0.0,
            "pushing up must scroll up (positive ticks), got {up}"
        );
        assert!(down < 0.0, "pushing down must scroll down, got {down}");
        assert!((up + down).abs() < 0.01, "up and down must be symmetric");
    }

    #[test]
    fn scroll_flip_y_reverses_only_the_vertical_axis() {
        let m = ms();
        let a = scroll_ticks((0.0, 30000.0), &m, 8689.0, 0.1, false);
        let b = scroll_ticks((0.0, 30000.0), &m, 8689.0, 0.1, true);
        assert_eq!(a.1, -b.1, "flip_y must invert vertical scroll");
        assert_eq!(a.0, b.0, "flip_y must leave horizontal scroll alone");
    }

    #[test]
    fn scroll_dead_zone_blocks_the_wheel() {
        let m = ms();
        let zone = 8689.0;
        assert_eq!(
            scroll_ticks((0.0, zone - 1.0), &m, zone, 0.1, false),
            (0.0, 0.0)
        );
        assert_eq!(scroll_ticks((0.0, 0.0), &m, zone, 0.1, false), (0.0, 0.0));
    }

    #[test]
    fn four_way_scroll_kills_the_drift_axis() {
        let mut m = ms();
        m.scroll_four_way = true;
        m.wheel_speed_x = 4800.0;
        let zone = 8689.0;
        // Mostly vertical: no horizontal component may leak out.
        let (hx, vy) = scroll_ticks((2000.0, 30000.0), &m, zone, 0.1, false);
        assert_eq!(hx, 0.0, "vertical push must not scroll sideways");
        assert!(vy > 0.0);
        // Mostly horizontal: no vertical component.
        let (hx2, vy2) = scroll_ticks((30000.0, 2000.0), &m, zone, 0.1, false);
        assert_eq!(vy2, 0.0, "horizontal push must not scroll vertically");
        assert!(hx2 > 0.0);
    }

    #[test]
    fn scroll_accumulator_emits_sub_pixel_ticks_smoothly() {
        let m = ms();
        let zone = 8689.0;
        let dt = 1.0 / 120.0;
        // Gentle micro-push just above deadzone: produces tiny fractional ticks per frame
        let (_, tiny_tick) = scroll_ticks((0.0, 8900.0), &m, zone, dt, false);
        assert!(
            tiny_tick > 0.0 && tiny_tick < 1.0,
            "tiny micro-push must be fractional, got {tiny_tick}"
        );

        let mut accum_y = 0.0f32;
        let mut emitted_ticks = 0;
        for _ in 0..120 {
            accum_y += tiny_tick;
            let step = accum_y.trunc() as i32;
            if step != 0 {
                accum_y -= step as f32;
                emitted_ticks += step;
            }
        }
        assert!(
            emitted_ticks > 0,
            "sub-pixel ticks must accumulate and emit integer wheel steps over 1 second"
        );
    }

    #[test]
    fn diagonal_gate_preserves_direction() {
        // Regression guard: atan2 was called as atan2(x, y), which rotated every
        // snapped direction by 90 degrees — pushing right moved the pointer up.
        let m = ms();
        // Force the gate wide so a moderate push is inside it.
        let d = std::f32::consts::FRAC_1_SQRT_2;
        let cases: [(f32, f32, &str); 8] = [
            (1.0, 0.0, "right"),
            (-1.0, 0.0, "left"),
            (0.0, 1.0, "up"),
            (0.0, -1.0, "down"),
            (d, d, "up-right"),
            (-d, d, "up-left"),
            (d, -d, "down-right"),
            (-d, -d, "down-left"),
        ];
        let push = 5000.0; // inside the default gate
        for (dx, dy, name) in cases {
            let (x, y) = shape_stick(dx * push, dy * push, &m, 100.0);
            let dot = (x * dx + y * dy) / (push.max(1.0));
            assert!(
                dot > 0.99,
                "{name}: snapped to the wrong direction ({x:.0}, {y:.0})"
            );
        }
    }

    #[test]
    fn altsnap_is_continuous_at_its_zone() {
        let mut m = ms();
        m.altsnap_enabled = true;
        m.altsnap_speed = 0.35;
        let z = m.altsnap_zone;
        let below = altsnap_factor(z - 100.0, &m);
        let at = altsnap_factor(z, &m);
        let just_above = altsnap_factor(z + 100.0, &m);
        assert!((below - 1.0).abs() < 1e-6);
        assert!((at - 1.0).abs() < 1e-6, "must be exactly 1.0 at the zone");
        // No visible jump as the stick crosses the threshold.
        assert!(
            (just_above - at).abs() < 0.01,
            "jump of {} at the zone",
            (just_above - at).abs()
        );
    }

    #[test]
    fn altsnap_never_speeds_the_pointer_up() {
        let mut m = ms();
        m.altsnap_enabled = true;
        m.altsnap_speed = 0.35;
        let mut prev = f32::INFINITY;
        for mag in (0..=32767).step_by(500) {
            let f = altsnap_factor(mag as f32, &m);
            assert!(
                f <= 1.0 + 1e-6,
                "AltSnap must only slow down, got {f} at {mag}"
            );
            assert!(f >= m.altsnap_speed - 1e-3, "must not drop below the floor");
            assert!(f <= prev + 1e-6, "curve must be monotonic");
            prev = f;
        }
    }

    #[test]
    fn altsnap_reaches_its_floor_at_full_deflection() {
        let mut m = ms();
        m.altsnap_enabled = true;
        m.altsnap_speed = 0.35;
        let full = altsnap_factor(32767.0, &m);
        assert!(
            (full - m.altsnap_speed).abs() < 1e-3,
            "full deflection should hit the floor, got {full} want {}",
            m.altsnap_speed
        );
    }

    #[test]
    fn altsnap_can_be_switched_off() {
        let mut m = ms();
        m.altsnap_enabled = false;
        assert_eq!(altsnap_factor(32767.0, &m), 1.0);
    }

    #[test]
    fn default_curve_is_monotonic_across_the_whole_range() {
        let m = ms();
        let mut prev_mag = -1.0;
        for mag in (0..=32767).step_by(1000) {
            let (x, y) = shape_stick(mag as f32, 0.0, &m, 7849.0);
            let got = (x * x + y * y).sqrt();
            assert!(got >= prev_mag - 0.01, "response must not go backwards");
            prev_mag = got;
        }
    }

    #[test]
    fn sniper_mode_scaling_reduces_speed() {
        let mut m = ms();
        m.sniper_enabled = true;
        m.sniper_scale = 0.25;
        let lt = 255u8;
        let trigger_ratio = (lt as f32) / 255.0;
        let factor = 1.0 - (1.0 - m.sniper_scale) * trigger_ratio;
        assert!(
            (factor - 0.25).abs() < 1e-4,
            "at full trigger press factor must be 0.25"
        );

        let lt_half = 128u8;
        let trigger_half_ratio = (lt_half as f32) / 255.0;
        let factor_half = 1.0 - (1.0 - m.sniper_scale) * trigger_half_ratio;
        assert!(
            factor_half > 0.25 && factor_half < 1.0,
            "half squeeze must interpolate smoothly"
        );
    }
}

#[cfg(test)]
mod audit_regressions {
    use super::*;

    fn engine(config: Config) -> Engine {
        Engine::new(w32::XInputApi::load().unwrap(), config)
    }
    #[test]
    fn a_connected_generic_pad_is_not_debounced_as_missing_xinput() {
        for frame in 0..1000 {
            assert!(!debounce_xinput(true, true, frame % 125));
        }
        assert!(debounce_xinput(true, false, 10));
        assert!(!debounce_xinput(true, false, 125));
    }
    #[test]
    fn acceleration_changes_actual_pointer_travel() {
        let m = crate::config::MouseSettings {
            modifier_zone: 32767.0,
            ..Default::default()
        };
        let (mut a, mut t) = (0.0, 0.0);
        let first = pointer_delta((32700.0, 0.0), &m, &mut a, &mut t, 0.008, 0.0, 0.0).0;
        for _ in 0..125 {
            pointer_delta((32700.0, 0.0), &m, &mut a, &mut t, 0.008, 0.0, 0.0);
        }
        let later = pointer_delta((32700.0, 0.0), &m, &mut a, &mut t, 0.008, 0.0, 0.0).0;
        assert!(later > first * 1.5);
    }
    #[test]
    fn reordered_sticks_keep_back_priority_and_duplicates_do_not_fire() {
        let b = |input, modifier, action| PadBindingDef {
            input,
            modifier,
            action,
        };
        let config = Config {
            bindings: vec![
                b(
                    Input::LeftStick,
                    None,
                    Action::MouseMove { inverted: false },
                ),
                b(Input::LeftStick, Some(Modifier::Back), Action::WindowResize),
                b(Input::A, None, Action::DoNothing),
                b(Input::A, None, Action::CloseActiveWindow),
            ],
            ..Default::default()
        };
        let e = engine(config);
        assert_eq!(e.left_stick[0].def.modifier, Some(Modifier::Back));
        assert_eq!(e.digital.len(), 1);
        assert_eq!(e.digital[0].def.action, Action::DoNothing);
    }
    #[test]
    fn unrelated_disk_edits_preserve_live_toggle_and_manual_profile() {
        let before = Config::default();
        let mut e = engine(before.clone());
        e.set_enabled(false);
        e.set_profile(
            "Mine",
            vec![PadBindingDef {
                input: Input::A,
                modifier: None,
                action: Action::DoNothing,
            }],
        );
        let mut fresh = before.clone();
        fresh.gui_language = "ar".into();
        e.apply_disk_config(fresh, &before);
        assert!(!e.is_enabled());
        assert_eq!(e.config.active_profile, "Mine");
        assert!(e.changed_base_profile().is_some());
        let old = e.config.clone();
        let mut explicit = old.clone();
        explicit.enabled = true;
        e.apply_disk_config(explicit, &old);
        assert!(e.is_enabled());
    }
    #[test]
    fn active_axes_accept_the_negative_xinput_limit() {
        assert!(i16::MIN.unsigned_abs() > 4000);
        let m = crate::config::MouseSettings::default();
        assert!(shape_stick(i16::MIN as f32, 0.0, &m, 7849.0).0 < 0.0);
    }
}

#[cfg(test)]
mod explicit_command_tests {
    use super::*;
    #[test]
    fn explicit_on_command_is_applied_even_if_disk_already_said_on() {
        let disk = Config::default();
        let mut e = Engine::new(w32::XInputApi::load().unwrap(), disk.clone());
        e.set_enabled(false);
        let mut command = disk.clone();
        command.enabled_revision += 1;
        e.apply_disk_config(command, &disk);
        assert!(e.is_enabled());
    }
    #[test]
    fn explicit_profile_command_can_reselect_the_saved_profile() {
        let disk = Config::default();
        let mut e = Engine::new(w32::XInputApi::load().unwrap(), disk.clone());
        e.set_profile("Temporary", vec![]);
        let mut command = disk.clone();
        command.profile_revision += 1;
        e.apply_disk_config(command, &disk);
        assert!(e.config.active_profile.is_empty());
    }
}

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

#[cfg(all(test, feature = "gui"))]
mod keyboard_repairs {

    use super::*;
    #[test]
    fn stick_chord_accepts_either_order_with_human_timing_and_fires_once() {
        let both = B_LEFT_THUMB | B_RIGHT_THUMB;
        for first in [B_LEFT_THUMB, B_RIGHT_THUMB] {
            let mut chord = KeyboardStickChord::default();
            assert_eq!(chord.update(first, first, 0.008), None);
            for _ in 0..8 {
                assert_eq!(chord.update(first, 0, 0.008), None);
            }
            assert_eq!(chord.update(both, both & !first, 0.008), Some(both));
            for _ in 0..30 {
                assert_eq!(chord.update(both, 0, 0.008), None);
            }
            assert_eq!(chord.update(0, 0, 0.008), None);
            assert_eq!(chord.update(both, both, 0.008), Some(both));
        }
    }
    #[test]
    fn individual_stick_taps_and_holds_still_work() {
        for button in [B_LEFT_THUMB, B_RIGHT_THUMB] {
            let mut chord = KeyboardStickChord::default();
            assert_eq!(chord.update(button, button, 0.008), None);
            assert_eq!(chord.update(0, 0, 0.008), Some(button));
            assert_eq!(chord.update(button, button, 0.008), None);
            let mut actions = Vec::new();
            for _ in 0..40 {
                if let Some(action) = chord.update(button, 0, 0.008) {
                    actions.push(action);
                }
            }
            assert_eq!(actions, vec![button]);
        }
    }
    #[test]
    fn kb_probe_split_chord_r3_then_l3() {
        let nav = Arc::new(Mutex::new(crate::vknav::VkNav::default()));
        let mut engine = Engine::new(
            w32::XInputApi::load().unwrap(),
            Config {
                disable_in_fullscreen: false,
                ..Config::default()
            },
        );
        let visible = Arc::new(AtomicBool::new(true));
        engine.set_vk_nav(nav.clone());
        engine.set_vk_handle(visible.clone());
        engine.nav_active = true;
        for (i, buttons) in [
            B_RIGHT_THUMB,
            B_LEFT_THUMB | B_RIGHT_THUMB,
            B_LEFT_THUMB | B_RIGHT_THUMB,
        ]
        .into_iter()
        .enumerate()
        {
            engine.set_injected_gamepad(Some(w32::XINPUT_GAMEPAD {
                wButtons: buttons,
                ..Default::default()
            }));
            engine.update(i as f64 * 0.008, 0.008);
        }
        let n = nav.lock().unwrap().drain();
        println!(
            "R3 then L3: split={}, hide={}, reposition={}, visible={}",
            n.toggle_split,
            n.hide,
            n.reposition_toggle,
            visible.load(Ordering::SeqCst)
        );
        assert_eq!(n.toggle_split, 1);
        assert_eq!(n.hide, 0);
    }
}

#[cfg(test)]
mod move_acknowledgement_tests {
    use super::*;
    #[test]
    fn waits_for_the_last_command_instead_of_the_next_desired_position() {
        let mut sync = WindowSync::new((0, 0, 800, 600));
        sync.asked = (20, 10, 800, 600);
        sync.asked_once = true;
        assert!(!sync.ready((0, 0, 800, 600)).0);
        assert!(!sync.ready((10, 5, 800, 600)).0);
        assert!(sync.ready((20, 10, 800, 600)).0);
    }
}

#[cfg(test)]
mod auto_reload_regressions {
    use super::*;
    #[test]
    fn unrelated_disk_save_preserves_auto_profile_and_live_bindings() {
        let cfg = Config {
            disable_in_fullscreen: false,
            ..Config::default()
        };
        let mut e = Engine::new(w32::XInputApi::load().unwrap(), cfg.clone());
        let game = vec![PadBindingDef {
            input: Input::A,
            modifier: None,
            action: Action::DoNothing,
        }];
        e.set_auto_profile("Game", game.clone());
        let mut fresh = cfg.clone();
        fresh.mouse.speed += 1.0;
        e.apply_disk_config(fresh, &cfg);
        assert_eq!(e.auto_profile(), Some("Game"));
        assert_eq!(e.config.bindings, game);
        e.clear_auto_profile();
        assert_eq!(e.config.bindings, cfg.bindings);
        assert_eq!(e.config.mouse.speed, cfg.mouse.speed + 1.0);
    }
    #[test]
    fn explicit_profile_change_replaces_auto_profile() {
        let cfg = Config::default();
        let mut e = Engine::new(w32::XInputApi::load().unwrap(), cfg.clone());
        e.set_auto_profile("Game", Vec::new());
        let mut fresh = cfg.clone();
        fresh.active_profile = "Manual".into();
        fresh.profile_revision += 1;
        e.apply_disk_config(fresh, &cfg);
        assert_eq!(e.auto_profile(), None);
        assert_eq!(e.config.active_profile, "Manual");
    }
}
