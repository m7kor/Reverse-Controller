//! On-screen virtual keyboard — Windows 11 Fluent 2 style.
//!
//! Submodules:
//!   * `layout`: Key definitions, layer structures, language builders (Windows dynamic & Arabic).
//!   * `nav`: Grid navigation algorithms, cursor clamping, visual column tracking.
//!   * `render`: Fluent 2 keycaps, colors, vector glyphs, and chrome headers.
//!   * `toolbar`: Live typing capsule and word prediction suggestions.
//!   * `radial`: Rapid 8-slice circular pie menu for controller actions.

#![cfg(feature = "gui")]

pub mod layout;
pub mod nav;
pub mod radial;
pub mod render;
pub mod toolbar;

#[allow(unused_imports)]
pub use layout::{
    align_rows, build_layout, ch_str, intern, key_px_w, layout_px, layout_units, repeatable,
    resolve_char, row_px, shown_alt, shown_label, trailing_word, Act, Glyph, KDef, Lang, Layer,
    ShiftState, CHROME_H, GAP, KEY_H, PAD, ROUNDING, ROW_GAP, TOOLBAR_H, UNIT,
};
pub use nav::*;
pub use radial::*;
pub use render::*;
pub use toolbar::*;

use crate::keys::{Key as NavKey, KeyPresser};
use crate::platform;
use crate::vknav::VkNav;
use eframe::egui;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const WINDOW_TITLE: &str = "CCVKbd";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OverlayMode {
    Keyboard,
    RadialMenu,
}

static OVERLAY_MODE: AtomicU8 = AtomicU8::new(0); // 0 = Keyboard, 1 = RadialMenu
static EGUI_CTX: Mutex<Option<egui::Context>> = Mutex::new(None);
// Multiple threads may request visibility changes, but only the eframe
// window thread is allowed to size/position the HWND. Requests serialize
// their *nonblocking* native visibility wakeups; Win32 must never synchronously
// wait for the eframe thread while this lock is held.
static VISIBILITY_LOCK: Mutex<()> = Mutex::new(());

/// Called only with VISIBILITY_LOCK held. All requesters use this one
/// transition: Win32 is woken/hidden immediately (an invisible winit window
/// does not reliably schedule an egui frame), but geometry is NEVER written
/// here. Only the eframe owner thread may size or position the overlay.
fn publish_visibility_locked(flag: &Arc<AtomicBool>, visible: bool, mode: OverlayMode) {
    if visible {
        OVERLAY_MODE.store(
            if mode == OverlayMode::Keyboard { 0 } else { 1 },
            Ordering::SeqCst,
        );
        SHOW_GENERATION.fetch_add(1, Ordering::SeqCst);
        platform::push_foreground();
    }
    flag.store(visible, Ordering::SeqCst);
    // On hide this cloaks the DWM surface before the asynchronous Win32 hide,
    // so even a delayed window message cannot expose a grey retained frame.
    // On show it wakes winit so the UI thread can recalculate native geometry.
    platform::queue_window_visibility(WINDOW_TITLE, visible);
}

fn reconcile_native_visibility(flag: &Arc<AtomicBool>, expected: bool) -> bool {
    let _guard = VISIBILITY_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    if flag.load(Ordering::SeqCst) != expected {
        return false;
    }
    let applied = platform::set_window_visible(WINDOW_TITLE, expected);
    if !expected {
        platform::move_window(WINDOW_TITLE, -4000, -4000);
    }
    applied
}

/// Wake up the virtual keyboard UI immediately from any thread.
pub fn request_vkeyboard_repaint() {
    if let Ok(guard) = EGUI_CTX.lock() {
        if let Some(ctx) = &*guard {
            ctx.request_repaint();
        }
    }
}

fn natural_window_size(rows: &[Vec<KDef>]) -> (f32, f32) {
    let (w, h) = layout_px(rows);
    (w + PAD * 2.0, h + PAD * 2.0)
}

fn fitting_zoom(requested: f32, native_area: (f32, f32), size: (f32, f32)) -> f32 {
    requested
        .clamp(crate::config::KB_SCALE_MIN, crate::config::KB_SCALE_MAX)
        .min((native_area.0 - 16.0).max(1.0) / size.0)
        .min((native_area.1 - 16.0).max(1.0) / size.1)
        .max(0.05)
}

/// Where the user last dragged or moved the keyboard, in **physical**
/// virtual-desktop pixels, saved on exit.
///
/// Physical pixels are the only unit that survives a mixed-DPI desktop: a
/// logical position measured on a 150% monitor means something else on a 100%
/// one, and egui's logical rectangle even changes scale while the window is
/// dragged across monitors. Readers resolve the monitor from the physical
/// point and convert with that monitor's factor.
static LAST_POSITION: Mutex<Option<(i32, i32)>> = Mutex::new(None);

/// The position the user last moved the keyboard to in this session.
pub fn last_position() -> Option<(i32, i32)> {
    LAST_POSITION.lock().ok().and_then(|g| *g)
}

fn note_last_position(pos: (i32, i32)) {
    if let Ok(mut g) = LAST_POSITION.lock() {
        *g = Some(pos);
    }
}

/// Where the keyboard opens: the remembered spot (kept on its own monitor) or
/// the configured edge of the monitor the user is working on.
///
/// `remembered` is in physical pixels, like everything the config stores; the
/// origin is in logical points, the unit the overlay is laid out in. The scale
/// factor of that monitor comes with it, because the window itself is placed
/// in physical pixels.
pub fn opening_origin(
    prefs: &crate::config::KeyboardPrefs,
    remembered: Option<(i32, i32)>,
) -> ((i32, i32), f32) {
    match remembered.filter(|_| prefs.remember_position) {
        Some((px, py)) => {
            // Resolve the monitor from the saved pixel position, then clamp in
            // *its* logical units: the same logical size covers more pixels on
            // a denser display, so mixing the units would push the keyboard
            // off the screen.
            let (area, scale) = platform::logical_area_at_physical(px, py);
            let logical = (
                (px as f32 / scale).round() as i32,
                (py as f32 / scale).round() as i32,
            );
            let origin = crate::config::KeyboardPrefs {
                position: crate::config::KeyboardPosition::Custom,
                ..prefs.clone()
            }
            .anchor(area, Some(logical));
            (origin, scale)
        }
        None => {
            let (area, scale) = platform::logical_area_active();
            (prefs.anchor(area, None), scale)
        }
    }
}

/// Show the on-screen keyboard at its preferred size and place.
pub fn show_keyboard(flag: &Arc<AtomicBool>) {
    {
        let _guard = VISIBILITY_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        publish_visibility_locked(flag, true, OverlayMode::Keyboard);
    }
    // Send only the desired state from non-UI threads. The owner of the
    // eframe window does all Win32 placement/show operations in update().
    request_vkeyboard_repaint();
}

/// Hide the overlay (keyboard or radial menu).
pub fn hide_keyboard(flag: &Arc<AtomicBool>) {
    {
        let _guard = VISIBILITY_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        publish_visibility_locked(flag, false, OverlayMode::Keyboard);
    }
    request_vkeyboard_repaint();
}

/// Toggle the on-screen virtual keyboard.
pub fn toggle_keyboard(flag: Option<Arc<AtomicBool>>) {
    if let Some(f) = flag {
        {
            let _guard = VISIBILITY_LOCK
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            let cur_vis = f.load(Ordering::SeqCst);
            let cur_mode = OVERLAY_MODE.load(Ordering::SeqCst);
            if cur_vis && cur_mode == 0 {
                publish_visibility_locked(&f, false, OverlayMode::Keyboard);
            } else {
                publish_visibility_locked(&f, true, OverlayMode::Keyboard);
            }
        }
        request_vkeyboard_repaint();
    }
}

/// Toggle the quick radial / pie menu.
pub fn toggle_radial_menu(flag: Option<Arc<AtomicBool>>) {
    if let Some(f) = flag {
        {
            let _guard = VISIBILITY_LOCK
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            let cur_vis = f.load(Ordering::SeqCst);
            let cur_mode = OVERLAY_MODE.load(Ordering::SeqCst);
            if cur_vis && cur_mode == 1 {
                publish_visibility_locked(&f, false, OverlayMode::RadialMenu);
            } else {
                publish_visibility_locked(&f, true, OverlayMode::RadialMenu);
            }
        }
        request_vkeyboard_repaint();
    }
}

static TRACE: AtomicBool = AtomicBool::new(false);

static LIVE_PREFS: Mutex<Option<crate::config::KeyboardPrefs>> = Mutex::new(None);

/// Bumped by [`show_keyboard`] and [`toggle_radial_menu`]. The app cannot see
/// that the window was made visible from another thread, so a show that is
/// undone before the next frame would otherwise stay on screen.
static SHOW_GENERATION: AtomicU32 = AtomicU32::new(0);

pub fn update_prefs(prefs: crate::config::KeyboardPrefs) {
    crate::platform::set_overlay_zoom(prefs.scale);
    if let Ok(mut lock) = LIVE_PREFS.lock() {
        *lock = Some(prefs);
    }
}

pub fn set_trace(on: bool) {
    TRACE.store(on, Ordering::Relaxed);
}

// Reference maximum geometry, used by the layout acceptance tests only.
#[cfg(test)]
pub const BASE_W: f32 = crate::config::KB_BASE_W;
#[cfg(test)]
pub const BASE_H: f32 = crate::config::KB_BASE_H;

// Timing
pub const REPEAT_DELAY: Duration = Duration::from_millis(320);
pub const REPEAT_RATE: Duration = Duration::from_millis(30);
pub const DOUBLE_TAP: Duration = Duration::from_millis(350);
pub const FLASH: Duration = Duration::from_millis(140);
pub const IDLE_REPAINT: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy)]
struct Repeat {
    pos: (usize, usize),
    act: Act,
    next: Instant,
}

#[derive(Clone, Copy)]
struct DragAnchor {
    cursor: (f32, f32),
    origin: (f32, f32),
}

/// New top-left for a keyboard drag, in **physical** virtual-desktop pixels.
///
/// Every argument is physical: the window rectangle and the pointer are
/// converted once, at the egui boundary. Keeping the drag in physical pixels
/// means the window keeps following the pointer when it crosses onto a
/// monitor with a different DPI, where the logical scale changes mid-drag.
fn dragged_origin(
    anchor: DragAnchor,
    cursor: (f32, f32),
    min: (f32, f32),
    max: (f32, f32),
) -> (i32, i32) {
    let nx = (anchor.origin.0 + cursor.0 - anchor.cursor.0).clamp(min.0, max.0);
    let ny = (anchor.origin.1 + cursor.1 - anchor.cursor.1).clamp(min.1, max.1);
    (nx.round() as i32, ny.round() as i32)
}

/// How far to move the keyboard this frame while the user repositions it with
/// the stick, in logical points.
///
/// The feel is the window mover's, so the keyboard responds to the same stick
/// push: the dead zone is the configured one, sent with the axes. The speed is
/// in points, not pixels, so the overlay covers about its own width per second
/// at any display scale.
fn reposition_delta(rx: f32, ry: f32, deadzone: f32, dt: f32) -> (f32, f32) {
    const SPEED: f32 = 900.0;
    crate::stick::delta((rx, ry), deadzone, SPEED, dt as f64)
}

pub struct VKbdApp {
    visible: Arc<AtomicBool>,
    nav: Arc<Mutex<VkNav>>,
    demo: bool,
    prefs: crate::config::KeyboardPrefs,
    lang: Lang,
    last_sys_hkl: usize,
    layer: Layer,
    shift: ShiftState,
    last_shift_tap: Option<Instant>,
    cursor: (usize, usize),
    goal_x: f32,
    rows: Vec<Vec<KDef>>,
    dirty: bool,
    key: KeyPresser,
    shown: bool,
    /// One full eframe pass has laid out the current generation behind DWM's
    /// cloak. Only the next pass can expose it to the desktop compositor.
    prepared_open_frame: bool,
    sized: (f32, f32),
    screen: (f32, f32),
    ctrl: bool,
    alt: bool,
    altgr: bool,
    caps: bool,
    hints: bool,
    repeat: Option<Repeat>,
    flash: Option<((usize, usize), Instant)>,
    drag_anchor: Option<DragAnchor>,
    parked: bool,
    show_generation: u32,
    dragged_in_session: bool,
    frame: u32,
    mode: OverlayMode,
    radial_selected_slice: Option<usize>,
    window_pos: Option<(i32, i32)>,
    typing_target: usize,
    text_focus: Option<platform::TextFocus>,
    public_text: bool,
    typed_buffer: String,
    typed_word: String,
    toolbar_focused: bool,
    toolbar_col: usize,
    split_mode: bool,
    left_cursor: (usize, usize),
    right_cursor: (usize, usize),
    goal_x_left: f32,
    goal_x_right: f32,
    last_cursor_moved: u8,
    repositioning: bool,
    reposition_rx: f32,
    reposition_ry: f32,
    /// The configured right-stick dead zone the engine sends with the axes.
    /// Shared with window movement, so both start moving at the same push.
    reposition_deadzone: f32,
    last_mouse_down_pos: Option<egui::Pos2>,
    grid_nav_active: bool,
    last_placed_pos: Option<(i32, i32)>,
    running: Arc<AtomicBool>,
}

impl VKbdApp {
    pub fn new(
        visible: Arc<AtomicBool>,
        nav: Arc<Mutex<VkNav>>,
        lang: Lang,
        demo: bool,
        prefs: crate::config::KeyboardPrefs,
        running: Arc<AtomicBool>,
    ) -> Self {
        let (screen_w, screen_h) = platform::screen_size();
        let rows = build_layout(lang, Layer::Abc);
        let goal_x = if rows.len() > 1 {
            key_center(&rows[1], 0)
        } else {
            0.0
        };
        let left_cursor = (1, 0);
        let right_col = if rows.len() > 1 && rows[1].len() > 7 {
            7
        } else {
            0
        };
        let right_cursor = (1, right_col);
        let goal_x_left = if rows.len() > 1 {
            key_center(&rows[1], left_cursor.1)
        } else {
            0.0
        };
        let goal_x_right = if rows.len() > 1 {
            key_center(&rows[1], right_cursor.1)
        } else {
            0.0
        };
        let split_mode = prefs.split_mode;
        let window_pos = prefs.last_position.filter(|_| prefs.remember_position);
        Self {
            visible,
            nav,
            demo,
            prefs,
            lang,
            last_sys_hkl: platform::active_input_hkl(),
            layer: Layer::Abc,
            shift: ShiftState::Off,
            last_shift_tap: None,
            cursor: (2, 4),
            goal_x,
            rows,
            dirty: false,
            key: KeyPresser::new(),
            shown: false,
            prepared_open_frame: false,
            sized: (0.0, 0.0),
            screen: (screen_w as f32, screen_h as f32),
            ctrl: false,
            alt: false,
            altgr: false,
            caps: false,
            hints: false,
            repeat: None,
            flash: None,
            drag_anchor: None,
            // The window is created hidden or parked off-screen, so the first
            // hidden frame may skip the park. A show that happens before the
            // first visible frame still has to be undone, and `show_generation`
            // catches every later one too.
            parked: false,
            show_generation: 0,
            dragged_in_session: false,
            frame: 0,
            mode: OverlayMode::Keyboard,
            radial_selected_slice: None,
            window_pos,
            typing_target: 0,
            text_focus: None,
            public_text: false,
            typed_buffer: String::new(),
            typed_word: String::new(),
            toolbar_focused: false,
            toolbar_col: 0,
            split_mode,
            left_cursor,
            right_cursor,
            goal_x_left,
            goal_x_right,
            last_cursor_moved: 0,
            repositioning: false,
            reposition_rx: 0.0,
            reposition_ry: 0.0,
            reposition_deadzone: 0.0,
            last_mouse_down_pos: None,
            grid_nav_active: false,
            last_placed_pos: None,
            running,
        }
    }

    fn rebuild(&mut self) {
        self.rows = build_layout(self.lang, self.layer);
        self.sized = (0.0, 0.0);
        self.dirty = false;
        self.clamp_cursor();
    }

    fn clamp_cursor(&mut self) {
        let nrows = self.rows.len();
        if nrows == 0 {
            self.cursor = (0, 0);
            return;
        }
        let r = self.cursor.0.min(nrows - 1);
        let c = nearest_col(&self.rows[r], self.goal_x);
        self.cursor = (r, c);
    }

    pub fn sync_typing_target(&mut self, hwnd: usize) {
        if hwnd != 0 && hwnd != platform::overlay_hwnd() && hwnd != self.typing_target {
            self.typing_target = hwnd;
            platform::set_foreground_target(hwnd);
            self.typed_buffer.clear();
            self.typed_word.clear();
        }
    }

    fn sync_text_focus(&mut self, focus: Option<platform::TextFocus>) {
        let allowed = focus.as_ref().is_some_and(|f| f.public_text);
        if focus != self.text_focus || !allowed {
            self.typed_buffer.clear();
            self.typed_word.clear();
        }
        self.public_text = allowed;
        self.text_focus = focus;
    }

    fn set_cursor(&mut self, r: usize, c: usize) {
        if let Some(row) = self.rows.get(r) {
            if c < row.len() {
                self.cursor = (r, c);
                self.goal_x = key_center(row, c);
            }
        }
    }

    fn hide(&mut self) {
        hide_keyboard(&self.visible);
        // We are already on the eframe thread: apply the requested hide
        // before returning to the painter, not one frame later.
        reconcile_native_visibility(&self.visible, false);
        self.reset_transient();
    }

    fn reset_transient(&mut self) {
        self.ctrl = false;
        self.alt = false;
        self.altgr = false;
        self.shift = ShiftState::Off;
        self.hints = false;
        self.repeat = None;
        self.flash = None;
        self.drag_anchor = None;
        self.dragged_in_session = false;
        self.toolbar_focused = false;
        self.toolbar_col = 0;
        self.cursor = (2, 4);
        self.radial_selected_slice = None;
        self.key.release_all();
        if let Ok(mut nav) = self.nav.lock() {
            nav.clear_pending_input();
        }
        self.typed_buffer.clear();
        self.typed_word.clear();
        if self.layer != Layer::Abc {
            self.layer = Layer::Abc;
            self.dirty = true;
        }
    }

    fn apply_live_prefs(&mut self, prefs: crate::config::KeyboardPrefs) {
        if self.split_mode != prefs.split_mode {
            self.split_mode = prefs.split_mode;
            self.toolbar_focused = false;
            self.repeat = None;
            if let Ok(mut nav) = self.nav.lock() {
                nav.clear_pending_input();
                nav.split_mode = self.split_mode;
            }
        }
        self.prefs = prefs;
        self.dirty = true;
        self.sized = (0.0, 0.0);
    }

    /// eframe's logic callback also runs while its native window is hidden.
    /// Keep cancellation, preferences and shutdown independent of painting.
    fn background_tick(&mut self, ctx: &egui::Context) {
        if !self.running.load(Ordering::Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let prefs = LIVE_PREFS.lock().ok().and_then(|mut prefs| prefs.take());
        if let Some(prefs) = prefs {
            self.apply_live_prefs(prefs);
            let zoom = self
                .prefs
                .scale
                .clamp(crate::config::KB_SCALE_MIN, crate::config::KB_SCALE_MAX);
            if (ctx.zoom_factor() - zoom).abs() > 0.001 {
                ctx.set_zoom_factor(zoom);
                platform::set_overlay_fit_zoom(zoom);
                self.invalidate_open_geometry();
            }
            ctx.request_repaint();
        }
        if !self.visible.load(Ordering::SeqCst) {
            // Enforce the hide on the native window's own thread even if a
            // queued external show arrived after a previous hide.
            reconcile_native_visibility(&self.visible, false);
            if self.shown || !self.parked {
                self.reset_transient();
                self.shown = false;
                self.parked = true;
                self.sized = (0.0, 0.0);
            }
            if let Ok(mut nav) = self.nav.lock() {
                nav.split_mode = false;
                nav.radial_active = false;
                nav.grid_nav_active = false;
            }
            ctx.request_repaint_after(IDLE_REPAINT);
        }
    }

    fn key_state(&self, act: Act) -> (bool, bool) {
        match act {
            Act::Shift => (self.shift.on(), self.shift == ShiftState::Locked),
            Act::Ctrl => (self.ctrl, false),
            Act::Alt => (self.alt, false),
            Act::AltGr => (self.altgr, false),
            Act::Caps => (self.caps, self.caps),
            Act::Hints => (self.hints, false),
            _ => (false, false),
        }
    }

    fn tap_key(&mut self, k: NavKey) {
        crate::sound::play_sfx(crate::sound::SoundEffect::KeyClick);
        crate::engine::trigger_haptic(7500, 9500, 0.022);
        let mods = self.physical_mods();
        for m in &mods {
            self.key.down(*m);
        }
        self.key.down(k);
        self.key.up(k);
        for m in mods.iter().rev() {
            self.key.up(*m);
        }
        self.release_oneshots();
    }

    fn type_char(&mut self, ch: char) {
        crate::sound::play_sfx(crate::sound::SoundEffect::KeyClick);
        crate::engine::trigger_haptic(7500, 9500, 0.022);
        let mods = self.armed_mods();
        if !mods.is_empty() {
            if let Some(vk) = layout::char_to_nav_key(ch) {
                let mods = self.physical_mods();
                for m in &mods {
                    self.key.down(*m);
                }
                self.key.down(vk);
                self.key.up(vk);
                for m in mods.iter().rev() {
                    self.key.up(*m);
                }
                self.release_oneshots();
                return;
            }
        }
        for m in &mods {
            self.key.down(*m);
        }
        self.key.send_char(ch);
        for m in mods.iter().rev() {
            self.key.up(*m);
        }
        self.release_oneshots();
    }

    /// Remember the word just finished, if the user allows learning.
    fn commit_word(&mut self) {
        if self.public_text && self.prefs.learn_words && !self.typed_word.is_empty() {
            crate::predict::learn(&self.typed_word);
        }
    }

    pub fn execute_action(&mut self, act: Act) {
        if !self.public_text && matches!(act, Act::ClearTyped | Act::AcceptPrediction(_)) {
            return;
        }
        let ends_word = match act {
            Act::Space | Act::Enter | Act::ShiftEnter | Act::Tab => true,
            Act::Char(c, _) => !c.is_alphabetic() && c != '\'',
            _ => false,
        };
        if ends_word {
            self.commit_word();
        }
        if matches!(
            act,
            Act::Key(_)
                | Act::WinKey
                | Act::Copy
                | Act::Cut
                | Act::Undo
                | Act::Redo
                | Act::DeleteWord
                | Act::SelectAll
                | Act::Paste
                | Act::TaskView
                | Act::ShowDesktop
                | Act::CloseActiveWindow
        ) || ((self.ctrl || self.alt || self.altgr)
            && matches!(
                act,
                Act::Char(..) | Act::CharOrStr(..) | Act::Backspace | Act::Space | Act::Str(_)
            ))
        {
            self.typed_word.clear();
            self.typed_buffer.clear();
        }
        let shortcut = self.ctrl || self.alt || self.altgr;
        match act {
            Act::Char(c, shifted) => {
                let ch = resolve_char(c, shifted, self.shift.on(), self.caps);
                self.type_char(ch);
                if !shortcut {
                    self.typed_buffer.push(ch);
                    self.typed_word = trailing_word(&self.typed_buffer);
                }
            }
            Act::CharOrStr(c, shifted) => {
                if self.shift.on() && !shortcut {
                    self.key.send_str(shifted);
                    self.release_oneshots();
                    self.typed_buffer.push_str(shifted);
                } else {
                    self.type_char(c);
                    if !shortcut {
                        self.typed_buffer.push(c);
                    }
                }
                self.typed_word = trailing_word(&self.typed_buffer);
            }
            Act::Str(s) => {
                let mods = self.armed_mods();
                if !mods.is_empty() && (s == "لا" || s == "لآ") {
                    self.tap_key(NavKey::B);
                } else {
                    let out = if self.shift.on() && s == "لا" {
                        "لآ"
                    } else {
                        s
                    };
                    self.key.send_str(out);
                    self.release_oneshots();
                    self.typed_buffer.push_str(out);
                    self.typed_word = trailing_word(&self.typed_buffer);
                }
            }
            Act::Key(k) => self.tap_key(k),
            Act::WinKey => self.tap_key(NavKey::LWin),
            Act::Backspace => {
                self.tap_key(NavKey::Backspace);
                self.typed_buffer.pop();
                self.typed_word = trailing_word(&self.typed_buffer);
            }
            Act::Enter => {
                self.tap_key(NavKey::Enter);
                self.typed_buffer.clear();
                self.typed_word.clear();
            }
            Act::ShiftEnter => {
                crate::sound::play_sfx(crate::sound::SoundEffect::KeyClick);
                crate::engine::trigger_haptic(7500, 9500, 0.022);
                let mods = self.armed_mods();
                for m in &mods {
                    self.key.down(*m);
                }
                self.key.down(NavKey::LShift);
                self.key.down(NavKey::Enter);
                self.key.up(NavKey::Enter);
                self.key.up(NavKey::LShift);
                for m in mods.iter().rev() {
                    self.key.up(*m);
                }
                self.release_oneshots();
                self.typed_buffer.push('\n');
                self.typed_word.clear();
            }
            Act::Tab => {
                self.tap_key(NavKey::Tab);
                self.typed_buffer.clear();
                self.typed_word.clear();
            }
            Act::Space => {
                self.type_char(' ');
                self.typed_buffer.push(' ');
                self.typed_word.clear();
            }
            Act::Shift => self.tap_shift(),
            Act::Ctrl => {
                self.ctrl = !self.ctrl;
                self.dirty = true;
            }
            Act::Alt => {
                self.alt = !self.alt;
                self.dirty = true;
            }
            Act::AltGr => {
                self.altgr = !self.altgr;
                self.dirty = true;
            }
            Act::Caps => {
                self.caps = !self.caps;
                self.dirty = true;
            }
            Act::Hints => {
                self.hints = !self.hints;
                self.dirty = true;
            }
            Act::Lang => {
                let to_arabic = self.lang != Lang::Ar;
                // Name the layout the user wants instead of tapping Win+Space,
                // which cycles through every installed language and can land
                // on a third one. If none matches, the OS layout is left
                // alone; `send_char` injects Unicode, so the overlay's own
                // Arabic keys still type Arabic.
                crate::platform::request_input_language(to_arabic, self.typing_target);
                self.lang = if to_arabic { Lang::Ar } else { Lang::En };
                self.typed_word.clear();
                self.dirty = true;
            }
            Act::ToggleLayer => {
                self.layer = match self.layer {
                    Layer::Abc => Layer::Num,
                    Layer::Num => Layer::Abc,
                    Layer::Edit => Layer::Abc,
                };
                self.dirty = true;
            }
            Act::Paste => {
                crate::sound::play_sfx(crate::sound::SoundEffect::RadialSnap);
                crate::engine::trigger_haptic(9000, 12000, 0.03);
                self.press_with(NavKey::LControl, NavKey::V);
                self.typed_word.clear();
            }
            Act::Copy => {
                crate::sound::play_sfx(crate::sound::SoundEffect::KeyClick);
                crate::engine::trigger_haptic(7500, 9500, 0.022);
                self.press_with(NavKey::LControl, NavKey::C);
            }
            Act::Cut => {
                crate::sound::play_sfx(crate::sound::SoundEffect::KeyClick);
                crate::engine::trigger_haptic(7500, 9500, 0.022);
                self.press_with(NavKey::LControl, NavKey::X);
            }
            Act::Undo => {
                crate::sound::play_sfx(crate::sound::SoundEffect::KeyClick);
                crate::engine::trigger_haptic(7500, 9500, 0.022);
                self.press_with(NavKey::LControl, NavKey::Z);
            }
            Act::Redo | Act::DeleteWord => {
                let key = if act == Act::Redo {
                    NavKey::Y
                } else {
                    NavKey::Backspace
                };
                self.press_with(NavKey::LControl, key);
            }
            Act::EditTools => {
                self.layer = if self.layer == Layer::Edit {
                    Layer::Abc
                } else {
                    Layer::Edit
                };
                self.dirty = true;
            }
            Act::SelectAll => {
                crate::sound::play_sfx(crate::sound::SoundEffect::KeyClick);
                self.press_with(NavKey::LControl, NavKey::A);
            }
            Act::TaskView => {
                crate::sound::play_sfx(crate::sound::SoundEffect::RadialSnap);
                self.press_with(NavKey::LWin, NavKey::Tab);
            }
            Act::ShowDesktop => {
                crate::sound::play_sfx(crate::sound::SoundEffect::RadialSnap);
                self.press_with(NavKey::LWin, NavKey::D);
            }
            Act::CloseActiveWindow => {
                crate::sound::play_sfx(crate::sound::SoundEffect::RadialSnap);
                self.press_with(NavKey::LMenu, NavKey::F4);
            }
            Act::ClearTyped => {
                let count = self.typed_buffer.chars().count();
                if count == 0 {
                    return;
                }
                // One batch, one click: the user is erasing a run of text, not
                // typing. A per-character loop also flooded the input queue on
                // long runs.
                crate::sound::play_sfx(crate::sound::SoundEffect::KeyClick);
                crate::engine::trigger_haptic(7500, 9500, 0.022);
                self.key.tap_repeated(NavKey::Backspace, count);
                self.typed_buffer.clear();
                self.typed_word.clear();
            }
            Act::AcceptPrediction(token) => {
                if self.typed_word.is_empty() {
                    return;
                }
                let Some(word) = crate::predict::resolve_prediction(
                    &self.typed_word,
                    self.lang == Lang::Ar,
                    token,
                ) else {
                    return;
                };
                self.release_oneshots();
                if self.prefs.learn_words {
                    crate::predict::learn(&word);
                }
                let count = self.typed_word.chars().count();
                if count > 0 {
                    crate::sound::play_sfx(crate::sound::SoundEffect::KeyClick);
                    crate::engine::trigger_haptic(7500, 9500, 0.022);
                    self.key.tap_repeated(NavKey::Backspace, count);
                }
                self.key.send_str(&word);
                for _ in 0..count {
                    self.typed_buffer.pop();
                }
                self.typed_buffer.push_str(&word);
                self.typed_word.clear();
            }
            Act::ToggleSplitMode => {
                self.split_mode = !self.split_mode;
                self.prefs.split_mode = self.split_mode;
                crate::vkeyboard::update_prefs(self.prefs.clone());
                crate::sound::play_sfx(crate::sound::SoundEffect::RadialSnap);
                crate::engine::trigger_haptic(10000, 14000, 0.04);
            }
        }
        if !self.public_text || self.typed_buffer.len() > 16384 {
            self.typed_buffer.clear();
            self.typed_word.clear();
        }
    }

    /// Put the overlay away and forget everything about the last showing.
    ///
    /// The window is parked off-screen rather than destroyed, so the next
    /// showing does not have to build it again.
    fn dismiss_overlay(&mut self) {
        // On the eframe owner thread, hide before the frame is submitted.
        // No other thread may independently re-show or reposition this HWND.
        hide_keyboard(&self.visible);
        reconcile_native_visibility(&self.visible, false);
        self.parked = true;
        self.shown = false;
        self.sized = (0.0, 0.0);
        self.reset_transient();
        // A close/hide that arrived just as the keyboard went away must not
        // fire again and dismiss the next showing in its first frame.
        if let Ok(mut g) = self.nav.lock() {
            g.clear_close_and_hide();
        }
        crate::platform::trim_working_set();
    }

    /// Press a key with a modifier held down, then let go of both.
    ///
    /// Most of the editing shortcuts are one of these — Ctrl+C, Ctrl+V,
    /// Win+D, Alt+F4 — and writing each of them out in full is a lot of
    /// near-identical code.
    fn press_with(&mut self, modifier: NavKey, key: NavKey) {
        self.key.down(modifier);
        self.key.tap(key);
        self.key.up(modifier);
        self.release_oneshots();
    }

    fn perform_in_context(&mut self, act: Act) {
        // Check again immediately before a key: focus may change between frames.
        #[cfg(not(test))]
        self.sync_text_focus(platform::focused_text_context());
        #[cfg(not(test))]
        {
            let expected = match act {
                Act::ClearTyped => Some(self.typed_buffer.as_str()),
                Act::AcceptPrediction(_) => Some(self.typed_word.as_str()),
                _ => None,
            };
            if let Some(text) = expected {
                if !platform::can_erase_before_caret(text) {
                    self.typed_buffer.clear();
                    self.typed_word.clear();
                    return;
                }
            }
        }
        let sends_input = matches!(
            act,
            Act::Char(_, _)
                | Act::Str(_)
                | Act::CharOrStr(..)
                | Act::Key(_)
                | Act::WinKey
                | Act::Backspace
                | Act::Enter
                | Act::ShiftEnter
                | Act::Space
                | Act::Tab
                | Act::Paste
                | Act::Copy
                | Act::Cut
                | Act::Undo
                | Act::Redo
                | Act::DeleteWord
                | Act::ClearTyped
                | Act::SelectAll
                | Act::TaskView
                | Act::ShowDesktop
                | Act::CloseActiveWindow
                | Act::AcceptPrediction(_)
                | Act::Lang
        );
        if sends_input {
            let cur = platform::foreground_hwnd();
            let ov = platform::overlay_hwnd();
            if cur == 0
                || (ov != 0 && cur == ov)
                || (self.typing_target != 0 && cur != self.typing_target)
            {
                platform::restore_foreground();
            }
        }
        self.execute_action(act);
        if TRACE.load(Ordering::Relaxed) {
            eprintln!(
                "[vkeyboard] input dispatched -> fg={}",
                platform::foreground_hwnd()
            );
        }
    }

    fn release_oneshots(&mut self) {
        if self.shift == ShiftState::Once {
            self.shift = ShiftState::Off;
        }
        self.ctrl = false;
        self.alt = false;
        self.altgr = false;
    }

    fn physical_mods(&self) -> Vec<NavKey> {
        let mut mods = self.armed_mods();
        if self.shift.on() {
            mods.push(NavKey::LShift);
        }
        mods
    }

    fn armed_mods(&self) -> Vec<NavKey> {
        let mut v = Vec::with_capacity(3);
        if self.ctrl {
            v.push(NavKey::LControl);
        }
        if self.alt {
            v.push(NavKey::LMenu);
        }
        if self.altgr {
            v.push(NavKey::RMenu);
        }
        v
    }

    fn tap_shift(&mut self) {
        let now = Instant::now();
        let double = self
            .last_shift_tap
            .map(|t| now.duration_since(t) <= DOUBLE_TAP)
            .unwrap_or(false);
        self.shift = self.shift.tap(double);
        self.last_shift_tap = Some(now);
        self.dirty = true;
    }

    pub fn get_toolbar_actions(&self) -> Vec<Act> {
        // Same ordered list the toolbar paints, including the clear button's
        // extra column, so the controller can never activate a different
        // suggestion than the one the user sees highlighted.
        let (has_clear, items) = action_items(&self.typed_buffer, &self.typed_word, self.lang);
        let mut acts = Vec::with_capacity(items.len() + 1);
        if has_clear {
            acts.push(Act::ClearTyped);
        }
        acts.extend(items.into_iter().map(|item| item.act));
        acts
    }

    fn activate_toolbar_focused(&mut self) {
        let acts = self.get_toolbar_actions();
        if let Some(&act) = acts.get(self.toolbar_col) {
            self.perform_in_context(act);
            if matches!(act, Act::AcceptPrediction(_) | Act::Enter | Act::ClearTyped) {
                self.toolbar_focused = false;
            }
        }
    }

    fn accept_top_prediction(&mut self) {
        if !self.typed_word.is_empty() {
            let is_ar = self.lang == Lang::Ar;
            let preds = crate::predict::predict(&self.typed_word, is_ar, 1);
            if let Some(top) = preds.first() {
                self.perform_in_context(Act::AcceptPrediction(crate::predict::prediction_token(
                    top,
                )));
                self.perform_in_context(Act::Space);
            }
        }
    }

    fn invalidate_open_geometry(&mut self) {
        self.parked = false;
        self.shown = false;
        self.prepared_open_frame = false;
        self.sized = (0.0, 0.0);
        self.last_placed_pos = None;
    }

    fn switch_to_keyboard(&mut self, ctx: &egui::Context) {
        OVERLAY_MODE.store(0, Ordering::SeqCst);
        self.mode = OverlayMode::Keyboard;
        self.dirty = true;
        if self.dirty {
            self.rebuild();
        }
        let (w, h) = natural_window_size(&self.rows);
        let remembered = self.window_pos.or(self.prefs.last_position);
        let ((ox, oy), scale) = opening_origin(&self.prefs, remembered);
        self.sized = (w, h);
        platform::place_window_logical(
            WINDOW_TITLE,
            scale,
            ox,
            oy,
            w.round() as i32,
            h.round() as i32,
        );
        let _ = platform::enforce_overlay_style(WINDOW_TITLE, true);
        platform::bring_to_top(WINDOW_TITLE);
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
            ox as f32, oy as f32,
        )));
        self.shown = true;
        self.prepared_open_frame = false;
        self.parked = false;
        if let Ok(mut g) = self.nav.lock() {
            g.radial_active = false;
            g.grid_nav_active = false;
            g.select = 0;
        }
        ctx.request_repaint();
    }

    fn consume_radial_nav(&mut self, ctx: &egui::Context) -> bool {
        let nav = match self.nav.lock() {
            Ok(mut g) => g.drain(),
            Err(_) => return false,
        };
        let (sx, sy) = (nav.stick_x, nav.stick_y);
        let d = (sx * sx + sy * sy).sqrt();

        let (rx, ry) = (nav.right_stick_x, nav.right_stick_y);
        let d_r = (rx * rx + ry * ry).sqrt();

        // Check left stick, then right stick, then D-pad discrete steps
        let (active_x, active_y, has_dir) = if d > 10000.0 {
            (sx, sy, true)
        } else if d_r > 10000.0 {
            (rx, ry, true)
        } else if nav.dx != 0 || nav.dy != 0 {
            (nav.dx as f32, -nav.dy as f32, true)
        } else {
            (0.0, 0.0, false)
        };

        if has_dir {
            let two_pi = std::f32::consts::PI * 2.0;
            let step = two_pi / 8.0;
            let phi = (-active_y).atan2(active_x);
            let mut theta = phi + std::f32::consts::FRAC_PI_2;
            while theta < 0.0 {
                theta += two_pi;
            }
            while theta >= two_pi {
                theta -= two_pi;
            }
            let s = (((theta + step * 0.5) / step).floor() as usize) % 8;
            self.radial_selected_slice = Some(s);
        }

        if nav.select > 0 {
            if let Some(s) = self.radial_selected_slice {
                if s == 0 {
                    self.switch_to_keyboard(ctx);
                    return false;
                }
                self.trigger_radial_action(s);
                // Slices 1 and 3 are Volume Up / Down: keep the menu open for continuous adjustment!
                // Slice 0 switches the overlay to keyboard mode.
                // Every other slice is a one-shot action that closes the menu.
                return s != 1 && s != 3;
            }
        }
        if nav.close > 0 || nav.hide > 0 {
            return true;
        }
        false
    }

    fn trigger_radial_action(&mut self, slice: usize) {
        // Slice 0 ("keyboard") is handled by both callers with
        // `switch_to_keyboard`, which also resizes the viewport; it must not
        // fall through to this one-shot path.
        match slice {
            1 => {
                crate::sound::play_sfx(crate::sound::SoundEffect::KeyClick);
                self.tap_key(NavKey::VolumeUp);
                crate::osd::trigger_volume_feedback();
            }
            2 => {
                crate::platform::restore_foreground();
                self.perform_in_context(Act::TaskView);
            }
            3 => {
                crate::sound::play_sfx(crate::sound::SoundEffect::KeyClick);
                self.tap_key(NavKey::VolumeDown);
                crate::osd::trigger_volume_feedback();
            }
            4 => {
                crate::platform::restore_foreground();
                self.perform_in_context(Act::ShowDesktop);
            }
            5 => {
                crate::platform::restore_foreground();
                self.perform_in_context(Act::Paste);
            }
            6 => {
                crate::platform::restore_foreground();
                self.perform_in_context(Act::CloseActiveWindow);
            }
            7 => {
                crate::platform::restore_foreground();
                crate::sound::play_sfx(crate::sound::SoundEffect::RadialSnap);
                self.key.down(NavKey::LWin);
                self.key.down(NavKey::LShift);
                self.key.tap(NavKey::S);
                self.key.up(NavKey::LShift);
                self.key.up(NavKey::LWin);
                self.release_oneshots();
            }
            _ => {}
        }
    }

    fn consume_controller_nav(&mut self) -> bool {
        let n = match self.nav.lock() {
            Ok(mut g) => g.drain(),
            Err(_) => return false,
        };
        // The engine owns this flag: it knows whether the user is on the D-pad
        // or the stick, has gone back to the mouse, or is in split/radial
        // mode. Guessing from the steps in this one drain missed button-only
        // frames (a press with no movement) and disagreed with the engine
        // after a pointer click.
        self.grid_nav_active = n.grid_nav_active;

        if self.demo {
            return false;
        }

        let nrows = self.rows.len() as i32;
        if nrows == 0 {
            return false;
        }
        let (mut r, mut c) = self.cursor;

        if n.close > 0 || n.hide > 0 {
            self.hide();
            return true;
        }
        if n.toggle_split > 0 {
            if n.toggle_split % 2 == 1 {
                self.execute_action(Act::ToggleSplitMode);
            }
            self.toolbar_focused = false;
            self.repositioning = false;
            if let Ok(mut nav) = self.nav.lock() {
                nav.is_repositioning = false;
                nav.split_mode = self.split_mode;
            }
        }

        if n.reposition_toggle % 2 == 1 && n.toggle_split == 0 {
            self.repositioning = !self.repositioning;
            crate::sound::play_sfx(crate::sound::SoundEffect::RadialSnap);
            crate::engine::trigger_haptic(8000, 11000, 0.03);
            if let Ok(mut g) = self.nav.lock() {
                g.is_repositioning = self.repositioning;
            }
        }

        if self.repositioning {
            // The window itself is moved once per frame in `update`.
            self.reposition_rx = n.right_stick_x;
            self.reposition_ry = n.right_stick_y;
            self.reposition_deadzone = n.right_stick_dead_zone;
            if n.select > 0 || n.close > 0 || n.hide > 0 {
                self.repositioning = false;
                if let Ok(mut g) = self.nav.lock() {
                    g.is_repositioning = false;
                }
                crate::sound::play_sfx(crate::sound::SoundEffect::RadialSnap);
            }
            return !self.visible.load(Ordering::SeqCst);
        }

        if self.toolbar_focused {
            let max_cols = self.get_toolbar_actions().len();
            if max_cols == 0 {
                self.toolbar_focused = false;
            } else {
                self.toolbar_col = self.toolbar_col.min(max_cols - 1);
                if n.dx != 0 {
                    self.toolbar_col =
                        wrap(self.toolbar_col as i32 + n.dx, max_cols as i32) as usize;
                }
                if n.dy > 0 {
                    // Leave the toolbar and land on the row below it. These
                    // are locals: the old code wrote `self.cursor` here and the
                    // unconditional assignment at the end of the function then
                    // overwrote it with the cursor from *before* the move.
                    self.toolbar_focused = false;
                    r = 0;
                    c = nearest_col(&self.rows[0], self.goal_x);
                }
                if n.select > 0 && self.grid_nav_active {
                    self.activate_toolbar_focused();
                }
            }
        } else if r == 0 && n.dy < 0 {
            self.toolbar_focused = true;
            let max_cols = self.get_toolbar_actions().len();
            if max_cols == 0 {
                self.toolbar_focused = false;
            } else {
                let wanted =
                    if !self.typed_word.is_empty() && !self.typed_buffer.is_empty() && max_cols > 1
                    {
                        1
                    } else {
                        0
                    };
                self.toolbar_col = wanted.min(max_cols - 1);
            }
        } else {
            if self.split_mode {
                let (mut lr, mut lc) = self.left_cursor;
                let (mut rr, mut rc) = self.right_cursor;
                lr = lr.min((nrows - 1) as usize);
                rr = rr.min((nrows - 1) as usize);
                let left_mid = (self.rows[lr].len() / 2).max(1);
                let right_mid = self.rows[rr].len() / 2;
                lc = lc.min(left_mid.saturating_sub(1));
                rc = rc.clamp(right_mid, self.rows[rr].len().saturating_sub(1));

                if n.dx != 0 {
                    let span = left_mid as i32;
                    if span > 0 {
                        lc = wrap(lc as i32 + n.dx, span) as usize;
                        self.goal_x_left = key_center(&self.rows[lr], lc);
                        self.last_cursor_moved = 0;
                    }
                }
                if n.dy != 0 {
                    lr = wrap(lr as i32 + n.dy, nrows) as usize;
                    let mid = (self.rows[lr].len() / 2).max(1);
                    lc = nearest_col_clamped(&self.rows[lr], self.goal_x_left, 0, mid);
                    self.last_cursor_moved = 0;
                }

                if n.rx != 0 {
                    let span = (self.rows[rr].len() - right_mid) as i32;
                    if span > 0 {
                        rc = right_mid + wrap((rc - right_mid) as i32 + n.rx, span) as usize;
                        self.goal_x_right = key_center(&self.rows[rr], rc);
                        self.last_cursor_moved = 1;
                    }
                }
                if n.ry != 0 {
                    rr = wrap(rr as i32 + n.ry, nrows) as usize;
                    let mid = self.rows[rr].len() / 2;
                    rc = nearest_col_clamped(
                        &self.rows[rr],
                        self.goal_x_right,
                        mid,
                        self.rows[rr].len(),
                    );
                    self.last_cursor_moved = 1;
                }

                self.left_cursor = (lr, lc);
                self.right_cursor = (rr, rc);

                let select_left = n
                    .select_left
                    .saturating_add(if self.last_cursor_moved == 0 {
                        n.select
                    } else {
                        0
                    });
                let select_right = n
                    .select_right
                    .saturating_add(if self.last_cursor_moved == 1 {
                        n.select
                    } else {
                        0
                    });
                for _ in 0..select_left {
                    if let Some(kd) = self.rows.get(lr).and_then(|row| row.get(lc)) {
                        let a = kd.act;
                        self.flash = Some(((lr, lc), Instant::now()));
                        self.perform_in_context(a);
                    }
                }
                for _ in 0..select_right {
                    if let Some(kd) = self.rows.get(rr).and_then(|row| row.get(rc)) {
                        let a = kd.act;
                        self.flash = Some(((rr, rc), Instant::now()));
                        self.perform_in_context(a);
                    }
                }
            } else {
                let row_len = self.rows[r].len() as i32;
                if n.dx != 0 && row_len > 0 {
                    c = wrap(c as i32 + n.dx, row_len) as usize;
                    self.goal_x = key_center(&self.rows[r], c);
                }
                if n.dy != 0 {
                    r = wrap(r as i32 + n.dy, nrows) as usize;
                    c = nearest_col(&self.rows[r], self.goal_x);
                }

                if n.select > 0 && self.grid_nav_active {
                    let (fr, fc) = (r, c);
                    if let Some(kd) = self.rows.get(fr).and_then(|row| row.get(fc)) {
                        let a = kd.act;
                        // The engine counts the presses, because it runs
                        // faster than the overlay does and two taps can land
                        // in one frame. Each of them is a press, so each of
                        // them types a character. Holding down a modifier
                        // must not latch it on and off once per queued press,
                        // though: only keys that repeat on the grid do.
                        let presses = if repeatable(a) {
                            n.select
                        } else {
                            n.select.min(1)
                        };
                        for _ in 0..presses {
                            self.flash = Some(((fr, fc), Instant::now()));
                            self.perform_in_context(a);
                        }
                    }
                }
            }
        }

        // Global controller shortcuts — active everywhere on the keyboard:
        for _ in 0..n.layer {
            crate::sound::play_sfx(crate::sound::SoundEffect::RadialSnap);
            crate::engine::trigger_haptic(8000, 11000, 0.03);
            self.layer = match self.layer {
                Layer::Abc => Layer::Num,
                Layer::Num => Layer::Abc,
                Layer::Edit => Layer::Abc,
            };
            self.dirty = true;
        }
        for _ in 0..n.shift {
            crate::sound::play_sfx(crate::sound::SoundEffect::KeyClick);
            crate::engine::trigger_haptic(7500, 9500, 0.025);
            self.tap_shift();
        }
        for _ in 0..n.lang {
            self.perform_in_context(Act::Lang);
            crate::sound::play_sfx(crate::sound::SoundEffect::RadialSnap);
            crate::engine::trigger_haptic(10000, 14000, 0.04);
        }
        if n.caret_left > 0 || n.caret_right > 0 {
            // The caret is moving through text the overlay may not have typed,
            // so the next "clear typed" must not delete unrelated characters.
            self.typed_buffer.clear();
            self.typed_word.clear();
        }
        for _ in 0..n.caret_left {
            crate::sound::play_sfx(crate::sound::SoundEffect::KeyClick);
            crate::engine::trigger_haptic(6000, 8000, 0.02);
            self.perform_in_context(Act::Key(NavKey::Left));
        }
        for _ in 0..n.caret_right {
            crate::sound::play_sfx(crate::sound::SoundEffect::KeyClick);
            crate::engine::trigger_haptic(6000, 8000, 0.02);
            self.perform_in_context(Act::Key(NavKey::Right));
        }
        for _ in 0..n.backspace {
            self.perform_in_context(Act::Backspace);
        }
        for _ in 0..n.delete_word {
            self.perform_in_context(Act::DeleteWord);
        }
        for _ in 0..n.space {
            self.perform_in_context(Act::Space);
        }
        for _ in 0..n.accept_prediction {
            self.accept_top_prediction();
        }
        for _ in 0..n.enter {
            self.perform_in_context(Act::Enter);
        }
        for _ in 0..n.shift_enter {
            self.perform_in_context(Act::ShiftEnter);
        }
        if n.close > 0 || n.hide > 0 {
            self.hide();
        }
        self.cursor = (r, c);
        !self.visible.load(Ordering::SeqCst)
    }
}

impl eframe::App for VKbdApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.background_tick(ctx);
    }

    /// Fully transparent, so only the painted panel or circle is visible
    /// (eframe's default is a translucent dark grey that fills the window).
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, root_ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &root_ui.ctx().clone();
        if !self.running.load(Ordering::Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        self.sync_typing_target(platform::foreground_hwnd());
        if self.visible.load(Ordering::SeqCst) {
            self.sync_text_focus(platform::focused_text_context());
        } else {
            self.sync_text_focus(None);
        }
        let pointer_delta = ctx.input(|i| i.pointer.delta().length());
        let pointer_down = ctx.input(|i| {
            i.pointer.primary_pressed()
                || i.pointer.primary_down()
                || i.pointer.any_pressed()
                || i.pointer.any_down()
        });
        if platform::is_physical_mouse_button_down() {
            self.typed_buffer.clear();
            self.typed_word.clear();
        }
        if pointer_delta > 0.2 || pointer_down {
            self.grid_nav_active = false;
            if let Ok(mut g) = self.nav.lock() {
                g.grid_nav_active = false;
            }
        }
        self.frame = self.frame.wrapping_add(1);
        if self.frame <= 3 {
            crate::platform::log_debug(&format!(
                "[vkeyboard] VKbdApp::update frame={} vis={}",
                self.frame,
                self.visible.load(Ordering::SeqCst)
            ));
        }

        let current_hkl = platform::active_input_hkl();
        if self.last_sys_hkl != current_hkl {
            self.last_sys_hkl = current_hkl;
            let sys_lang = if layout::layout_is_arabic(current_hkl) {
                Lang::Ar
            } else {
                Lang::En
            };
            if self.lang != sys_lang {
                self.lang = sys_lang;
                self.dirty = true;
            }
        }

        if self.dirty {
            self.rebuild();
        }

        let cur_mode = match OVERLAY_MODE.load(Ordering::SeqCst) {
            1 => OverlayMode::RadialMenu,
            _ => OverlayMode::Keyboard,
        };
        if self.mode != cur_mode {
            self.mode = cur_mode;
            self.sized = (0.0, 0.0);
        }

        // `show_keyboard` runs on another thread and cannot clear `parked`, so a
        // show that is undone before this frame has to be noticed here: the
        // latch would otherwise leave the window it just made visible alone.
        let generation = SHOW_GENERATION.load(Ordering::SeqCst);
        if generation != self.show_generation {
            self.show_generation = generation;
            self.invalidate_open_geometry();
        }

        let vis = self.visible.load(Ordering::SeqCst);
        let _ = platform::enforce_overlay_style(WINDOW_TITLE, self.mode == OverlayMode::Keyboard);
        if let Ok(mut g) = self.nav.lock() {
            g.radial_active = vis && self.mode == OverlayMode::RadialMenu;
            g.split_mode = vis && self.mode == OverlayMode::Keyboard && self.split_mode;
        }

        if !vis {
            // `parked` also covers a `show_keyboard` that has not had a visible
            // frame yet: otherwise the keyboard could be shown and hidden
            // between two frames and stay on screen.
            if !self.parked {
                reconcile_native_visibility(&self.visible, false);
                self.parked = true;
                self.shown = false;
                self.prepared_open_frame = false;
                self.sized = (0.0, 0.0);
                self.reset_transient();
                crate::platform::trim_working_set();
                if let Ok(mut g) = self.nav.lock() {
                    g.clear_close_and_hide();
                }
            }
            ctx.request_repaint_after(IDLE_REPAINT);
            return;
        }
        self.parked = false;

        // A placed keyboard stays on its own monitor; otherwise it follows the
        // monitor of the window being typed into.
        //
        // `window_pos` is in physical pixels (that is what survives a DPI
        // change); `wx/wy/ww/wh` are the same monitor's work area in logical
        // points, the unit the overlay is laid out in. `scale` converts
        // between them and includes the UI zoom, matching egui's
        // `pixels_per_point`.
        //
        // A drag only holds for the session unless the user asked to remember
        // it, so a keyboard opened after a drag on a non-remembering setup
        // starts at its configured edge again.
        let keeps_position =
            self.prefs.remember_position || self.repositioning || self.dragged_in_session;
        let stored_pos = self.window_pos.filter(|_| keeps_position);
        let ((wx, wy, ww, wh), scale) = match stored_pos {
            Some((x, y)) => platform::logical_area_at_physical(x, y),
            None => platform::logical_area_active(),
        };
        // A saved size can be larger than this monitor (or become too large
        // after a DPI change). Fit the complete layout, keeping the saved
        // preference so it can be restored on a larger monitor.
        let current_zoom = ctx.zoom_factor();
        let area_zoom = platform::overlay_zoom();
        let desired_size = if self.mode == OverlayMode::Keyboard {
            natural_window_size(&self.rows)
        } else {
            (430.0, 430.0)
        };
        let zoom = fitting_zoom(
            self.prefs.scale,
            (ww as f32 * area_zoom, wh as f32 * area_zoom),
            desired_size,
        );
        if (zoom - current_zoom).abs() > 0.001 || (zoom - area_zoom).abs() > 0.001 {
            platform::set_overlay_fit_zoom(zoom);
            ctx.set_zoom_factor(zoom);
            self.invalidate_open_geometry();
            ctx.request_repaint();
            return;
        }
        let (sw, sh) = (ww as f32, wh as f32);
        if (sw, sh) != self.screen {
            self.screen = (sw, sh);
            self.sized = (0.0, 0.0);
            // A Windows scaling or monitor change is otherwise invisible in the
            // log, and it moves every number the overlay places itself with.
            let zoom = self.prefs.scale.max(0.01);
            platform::log_debug(&format!(
                "[vkeyboard] display: dpi={} area=({wx},{wy}) {ww}x{wh} scale={scale:.3} zoom={zoom:.2} ppp={:.3}",
                (scale / zoom * 96.0).round() as u32,
                ctx.pixels_per_point()
            ));
        }

        if self.mode == OverlayMode::RadialMenu {
            if self.consume_radial_nav(ctx) {
                self.dismiss_overlay();
                ctx.request_repaint_after(IDLE_REPAINT);
                return;
            }
            if self.mode == OverlayMode::Keyboard {
                // Slice 0 transitioned immediately to keyboard mode!
                ctx.request_repaint();
                return;
            }

            let want = (430.0, 430.0);
            let origin = (
                (wx as f32 + (sw - want.0) / 2.0).round() as i32,
                (wy as f32 + (sh - want.1) / 2.0).round() as i32,
            );
            if (!self.shown || self.sized != want || self.frame.is_multiple_of(90))
                && platform::place_window_logical(
                    WINDOW_TITLE,
                    scale,
                    origin.0,
                    origin.1,
                    want.0 as i32,
                    want.1 as i32,
                )
            {
                self.sized = want;
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(want.0, want.1)));
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                    origin.0 as f32,
                    origin.1 as f32,
                )));
            }
            if !self.prepared_open_frame {
                self.prepared_open_frame = true;
                ctx.request_repaint();
            } else if reconcile_native_visibility(&self.visible, true) {
                self.shown = true;
                platform::bring_to_top(WINDOW_TITLE);
            }

            let mut radial_choice = None;
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::NONE
                        .fill(egui::Color32::TRANSPARENT)
                        .inner_margin(egui::Margin::same(0)),
                )
                .show_inside(root_ui, |ui| {
                    radial_choice =
                        paint_radial_menu(ui, ui.max_rect(), self.radial_selected_slice);
                });

            if let Some(slice) = radial_choice {
                if slice == 0 {
                    self.switch_to_keyboard(ctx);
                    return;
                }
                self.trigger_radial_action(slice);
                if slice != 1 && slice != 3 {
                    // One-shot actions and the centre "cancel" close the menu.
                    self.dismiss_overlay();
                    ctx.request_repaint();
                    return;
                }
            }
            ctx.request_repaint_after(Duration::from_millis(30));
            return;
        }

        if self.consume_controller_nav() {
            self.dismiss_overlay();
            ctx.request_repaint_after(IDLE_REPAINT);
            return;
        }

        let (win_w, win_h) = natural_window_size(&self.rows);
        // The window is sized in points. `scale` is applied as a UI zoom by
        // egui, so the layout must stay at its natural size here; multiplying
        // it again would make a larger window that still draws small keys.
        let want = (win_w, win_h);

        let max_x = (wx as f32 + sw - want.0).max(wx as f32);
        let max_y = (wy as f32 + sh - want.1).max(wy as f32);

        let origin = match stored_pos {
            Some((px, py)) => (
                // The stored origin is physical; the clamp is in the monitor's
                // logical points.
                (px as f32 / scale).clamp(wx as f32, max_x).round() as i32,
                (py as f32 / scale).clamp(wy as f32, max_y).round() as i32,
            ),
            None => {
                // Smart Caret Collision Avoidance:
                // Automatically place keyboard opposite the active text cursor so it never covers it!
                let auto_pos = if self.prefs.smart_caret_avoidance {
                    if let Some((_cx, cy)) = platform::caret_screen_pos() {
                        // The caret comes from `ClientToScreen`, which is in
                        // physical pixels; the work area is in logical points.
                        // Compare both in physical pixels, threshold included.
                        let mid_y = (wy + wh / 2) as f32 * scale;
                        if cy as f32 > mid_y - 30.0 * scale {
                            crate::config::KeyboardPosition::Top
                        } else {
                            self.prefs.position
                        }
                    } else {
                        self.prefs.position
                    }
                } else {
                    self.prefs.position
                };
                let mut dynamic_prefs = self.prefs.clone();
                dynamic_prefs.position = auto_pos;
                dynamic_prefs.anchor((wx, wy, ww, wh), None)
            }
        };

        if self.repositioning {
            // Frame-time scaled, so the move speed does not depend on whether
            // the overlay is running at 60 or 144 Hz. A stalled frame is capped
            // by the shared stick step.
            let dt = ctx.input(|i| i.stable_dt);
            let (dx, dy) = reposition_delta(
                self.reposition_rx,
                self.reposition_ry,
                self.reposition_deadzone,
                dt,
            );
            if dx != 0.0 || dy != 0.0 {
                // `last_placed_pos` is logical and on this monitor; mixing the
                // physical `window_pos` in here would fight the DPI conversion.
                let cur = self.last_placed_pos.unwrap_or(origin);
                let nx = ((cur.0 as f32 + dx).clamp(wx as f32, max_x)).round() as i32;
                let ny = ((cur.1 as f32 + dy).clamp(wy as f32, max_y)).round() as i32;
                if (nx, ny) != cur {
                    let physical = (
                        (nx as f32 * scale).round() as i32,
                        (ny as f32 * scale).round() as i32,
                    );
                    self.window_pos = Some(physical);
                    // A manual move keeps the new spot for the session even
                    // when the user did not ask to remember it across
                    // restarts; forcing `remember_position` on also changed
                    // a preference the user had set.
                    self.dragged_in_session = true;
                    note_last_position(physical);
                    platform::place_window_logical(
                        WINDOW_TITLE,
                        scale,
                        nx,
                        ny,
                        want.0.round() as i32,
                        want.1.round() as i32,
                    );
                    self.last_placed_pos = Some((nx, ny));
                    ctx.request_repaint();
                }
            }
        }

        let pos_changed = self.last_placed_pos != Some(origin);
        if self.drag_anchor.is_none()
            && !self.repositioning
            && (!self.shown || self.sized != want || pos_changed || self.frame.is_multiple_of(90))
        {
            let ok = platform::place_window_logical(
                WINDOW_TITLE,
                scale,
                origin.0,
                origin.1,
                want.0.round() as i32,
                want.1.round() as i32,
            );
            if ok {
                self.sized = want;
                self.last_placed_pos = Some(origin);
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(want.0, want.1)));
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                    origin.0 as f32,
                    origin.1 as f32,
                )));
            }
        }

        if !self.shown && want.0 > 0.0 {
            if !self.prepared_open_frame {
                // Retain DWM's cloak through this first geometry/paint pass.
                // Showing a saved WGPU image before DPI reflow was complete
                // could expose a grey or wrongly sized keyboard rectangle.
                self.prepared_open_frame = true;
                ctx.request_repaint();
            } else if reconcile_native_visibility(&self.visible, true) {
                self.shown = true;
                self.hints = self.prefs.show_hints_on_open;
            }
        }

        if self.shown && self.mode == OverlayMode::Keyboard {
            platform::bring_to_top(WINDOW_TITLE);
        }

        let now = Instant::now();
        let flash_pos = self
            .flash
            .filter(|(_, t)| now.duration_since(*t) < FLASH)
            .map(|(p, _)| p);
        if flash_pos.is_none() {
            self.flash = None;
        }

        let mut pressed_key = None;
        let mut held_key = None;
        let mut switch_to_radial = false;
        let mut drag_state = None;

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(C_PANEL)
                    .stroke(egui::Stroke::new(1.0_f32, C_PANEL_BORDER))
                    .corner_radius(egui::CornerRadius::same(14))
                    .inner_margin(egui::Margin::same(PAD as i8)),
            )
            .show_inside(root_ui, |ui| {
                let area = ui.max_rect();
                let chrome = paint_chrome(
                    ui,
                    area,
                    &ChromeStatus {
                        shift: self.shift,
                        caps: self.caps,
                        ctrl: self.ctrl,
                        alt: self.alt,
                        altgr: self.altgr,
                        hints_on: self.hints,
                    },
                );

                if chrome.close {
                    // Hide and park right away. Only flipping the flag here
                    // left the window on screen until the next idle frame,
                    // which is 1.5 s away.
                    self.dismiss_overlay();
                    return;
                }
                if chrome.help || chrome.radial || chrome.drag.dragged() || chrome.drag.clicked() {
                    self.grid_nav_active = false;
                    if let Ok(mut g) = self.nav.lock() {
                        g.grid_nav_active = false;
                        g.select = 0;
                    }
                }
                if chrome.help {
                    self.hints = !self.hints;
                }
                if chrome.radial {
                    switch_to_radial = true;
                }
                drag_state = Some(chrome.drag);

                let toolbar_rect = egui::Rect::from_min_size(
                    egui::pos2(area.left(), area.top() + CHROME_H + 2.0),
                    egui::vec2(area.width(), TOOLBAR_H),
                );
                let (tb_event, _) = paint_toolbar(
                    ui,
                    toolbar_rect,
                    &self.typed_buffer,
                    &self.typed_word,
                    self.lang,
                    self.split_mode,
                    self.toolbar_focused,
                    self.toolbar_col,
                );
                if let Some(action) = tb_event.action {
                    self.grid_nav_active = false;
                    if let Ok(mut g) = self.nav.lock() {
                        g.grid_nav_active = false;
                        g.select = 0;
                    }
                    self.perform_in_context(action);
                }

                let keys_top = area.top() + CHROME_H + TOOLBAR_H + 6.0;
                let enabled = !self.hints;
                let mut y = keys_top;

                for (ri, row) in self.rows.iter().enumerate() {
                    let mut x = area.left();
                    for (ci, kd) in row.iter().enumerate() {
                        let w = key_px_w(kd.w);
                        let rect =
                            egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, KEY_H));
                        let (active, locked) = self.key_state(kd.act);
                        let is_cursor =
                            self.grid_nav_active && !self.split_mode && self.cursor == (ri, ci);
                        let split_left =
                            self.grid_nav_active && self.split_mode && self.left_cursor == (ri, ci);
                        let split_right = self.grid_nav_active
                            && self.split_mode
                            && self.right_cursor == (ri, ci);

                        let kv = KeyView {
                            label: shown_label(kd, self.shift.on(), self.caps),
                            alt: shown_alt(kd, self.shift.on()),
                            act: kd.act,
                            glyph: kd.glyph,
                            special: kd.special,
                            focused: is_cursor,
                            split_left,
                            split_right,
                            active,
                            locked,
                            flash: flash_pos == Some((ri, ci)),
                            enabled,
                        };
                        let ev = paint_key(ui, egui::Id::new((ri, ci)), rect, &kv);

                        if ev.hovered && !self.grid_nav_active {
                            self.cursor = (ri, ci);
                            self.goal_x = key_center(&self.rows[ri], ci);
                        }
                        if ev.down_now {
                            pressed_key = Some((ri, ci, kd.act));
                        }
                        if ev.held {
                            held_key = Some((ri, ci));
                        }
                        x += w + GAP;
                    }
                    y += KEY_H + ROW_GAP;
                }

                if self.hints && paint_hints(ui, area, self.lang) {
                    self.hints = false;
                }
            });

        if switch_to_radial {
            OVERLAY_MODE.store(1, Ordering::SeqCst);
            self.mode = OverlayMode::RadialMenu;
            self.sized = (430.0, 430.0);
            self.prepared_open_frame = false;
            let want = (430.0f32, 430.0f32);
            let ((wx, wy, ww, wh), scale) = platform::logical_area_active();
            let origin = (
                (wx as f32 + (ww as f32 - want.0) / 2.0).round() as i32,
                (wy as f32 + (wh as f32 - want.1) / 2.0).round() as i32,
            );
            platform::place_window_logical(
                WINDOW_TITLE,
                scale,
                origin.0,
                origin.1,
                want.0 as i32,
                want.1 as i32,
            );
            let _ = platform::enforce_overlay_style(WINDOW_TITLE, false);
            platform::bring_to_top(WINDOW_TITLE);
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(want.0, want.1)));
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                origin.0 as f32,
                origin.1 as f32,
            )));
            if let Ok(mut g) = self.nav.lock() {
                g.radial_active = true;
                g.grid_nav_active = false;
                g.select = 0;
            }
            ctx.request_repaint();
            return;
        }

        // At most one action is pending: either the key that was pressed or
        // the repeat of the one that is being held.
        let mut pending: Option<Act> = None;
        let mouse_down = ctx.input(|i| i.pointer.primary_down());
        let mouse_pos = ctx.input(|i| i.pointer.hover_pos());

        if mouse_down {
            if let Some(pos) = mouse_pos {
                if let Some(last_pos) = self.last_mouse_down_pos {
                    if (pos - last_pos).length() > 6.0 {
                        self.repeat = None;
                    }
                } else {
                    self.last_mouse_down_pos = Some(pos);
                }
            }
        } else {
            self.last_mouse_down_pos = None;
        }

        if let Some((r, c, act)) = pressed_key {
            self.grid_nav_active = false;
            if let Ok(mut g) = self.nav.lock() {
                g.grid_nav_active = false;
                g.select = 0;
            }
            self.set_cursor(r, c);
            self.flash = Some(((r, c), now));
            pending = Some(act);
            self.repeat = if repeatable(act) && mouse_down {
                Some(Repeat {
                    pos: (r, c),
                    act,
                    next: now + REPEAT_DELAY,
                })
            } else {
                None
            };
        } else if let Some(mut rep) = self.repeat {
            if held_key == Some(rep.pos) && mouse_down {
                if now >= rep.next {
                    pending = Some(rep.act);
                    rep.next = now + REPEAT_RATE;
                }
                self.repeat = Some(rep);
            } else {
                self.repeat = None;
            }
        }
        if let Some(act) = pending {
            self.perform_in_context(act);
        }
        if !self.visible.load(Ordering::SeqCst) {
            ctx.request_repaint_after(IDLE_REPAINT);
            return;
        }

        // egui reports the window rectangle and the pointer in logical points;
        // convert both to physical once. Keeping the drag in physical pixels
        // means the window keeps following the pointer when the drag crosses
        // onto a monitor with another DPI, where `ppp` (and therefore the
        // logical coordinates) change mid-drag.
        let ppp = ctx.pixels_per_point();
        let win_origin = ctx
            .input(|i| i.viewport().outer_rect)
            .map(|r| (r.min.x * ppp, r.min.y * ppp))
            .unwrap_or((origin.0 as f32 * scale, origin.1 as f32 * scale));
        let ptr = ctx.input(|i| i.pointer.interact_pos());
        if let Some(drag) = drag_state {
            if drag.drag_started() {
                if let Some(p) = ptr {
                    self.drag_anchor = Some(DragAnchor {
                        cursor: (win_origin.0 + p.x * ppp, win_origin.1 + p.y * ppp),
                        origin: win_origin,
                    });
                }
            }
            if drag.dragged() {
                if let (Some(a), Some(p)) = (self.drag_anchor, ptr) {
                    let cur = (win_origin.0 + p.x * ppp, win_origin.1 + p.y * ppp);
                    // Clamp against the monitor under the pointer, in physical
                    // pixels: that is the screen the window is being taken to.
                    let (ax, ay, aw, ah) = platform::work_area_at(cur.0 as i32, cur.1 as i32);
                    let max_px = (ax as f32 + aw as f32 - want.0 * ppp).max(ax as f32);
                    let max_py = (ay as f32 + ah as f32 - want.1 * ppp).max(ay as f32);
                    let (nx, ny) = dragged_origin(a, cur, (ax as f32, ay as f32), (max_px, max_py));
                    if self.window_pos != Some((nx, ny)) {
                        self.window_pos = Some((nx, ny));
                        // A click on the title bar without movement is not a
                        // drag: the keyboard should still open at its edge.
                        self.dragged_in_session = true;
                        note_last_position((nx, ny));
                        platform::move_window(WINDOW_TITLE, nx, ny);
                    }
                }
            } else {
                self.drag_anchor = None;
            }
        } else {
            self.drag_anchor = None;
        }

        let busy = self.repeat.is_some()
            || flash_pos.is_some()
            || self.drag_anchor.is_some()
            || self.repositioning;
        ctx.request_repaint_after(Duration::from_millis(if busy { 16 } else { 33 }));
    }
}

pub fn spawn(
    nav: Arc<Mutex<VkNav>>,
    prefs: crate::config::KeyboardPrefs,
    start_visible: bool,
    demo: bool,
    running: Arc<AtomicBool>,
) -> (Arc<AtomicBool>, std::thread::JoinHandle<()>) {
    let flag = Arc::new(AtomicBool::new(start_visible));
    let arabic = prefs.start_arabic;
    let opening_size = natural_window_size(&build_layout(lang_of(arabic), Layer::Abc));
    crate::platform::set_overlay_zoom(prefs.scale);
    crate::platform::log_debug(&format!(
        "[vkeyboard] spawn() called: start_visible={start_visible} demo={demo} ui_access={}",
        crate::file_security::has_ui_access()
    ));
    let handle = {
        let flag = flag.clone();
        let run_clone = running.clone();
        std::thread::spawn(move || {
            crate::platform::attach_to_interactive_desktop();
            crate::platform::log_debug("[vkeyboard] thread started, configuring eframe...");
            let options = eframe::NativeOptions {
                renderer: crate::gui::graphics_renderer(),
                viewport: egui::ViewportBuilder::default()
                    .with_title(WINDOW_TITLE)
                    .with_inner_size([opening_size.0, opening_size.1])
                    .with_position([-4000.0, -4000.0])
                    .with_always_on_top()
                    .with_visible(start_visible)
                    .with_active(false)
                    .with_decorations(false)
                    .with_transparent(true)
                    .with_taskbar(false),
                event_loop_builder: Some(Box::new(|builder| {
                    use winit::platform::windows::EventLoopBuilderExtWindows;
                    builder.with_any_thread(true);
                })),
                ..Default::default()
            };
            crate::platform::log_debug("[vkeyboard] calling eframe::run_native...");
            let res = eframe::run_native(
                WINDOW_TITLE,
                options,
                Box::new(move |cc| {
                    crate::platform::log_debug("[vkeyboard] eframe creator closure invoked!");
                    if !crate::platform::register_native_overlay() {
                        crate::platform::log_debug(
                            "[vkeyboard] could not register owned native overlay HWND",
                        );
                    }
                    if let Ok(mut g) = EGUI_CTX.lock() {
                        *g = Some(cc.egui_ctx.clone());
                    }
                    install_fonts(&cc.egui_ctx);
                    // Apply the configured size as a zoom before the first
                    // frame so the opening geometry is already the scaled one.
                    cc.egui_ctx.set_zoom_factor(
                        prefs
                            .scale
                            .clamp(crate::config::KB_SCALE_MIN, crate::config::KB_SCALE_MAX),
                    );
                    let _ = crate::platform::enforce_overlay_style(WINDOW_TITLE, false);
                    Ok(Box::new(VKbdApp::new(
                        flag.clone(),
                        nav.clone(),
                        lang_of(arabic),
                        demo,
                        prefs.clone(),
                        run_clone,
                    )))
                }),
            );
            crate::platform::log_debug(&format!(
                "[vkeyboard] eframe::run_native finished: {res:?}"
            ));
            if let Err(e) = res {
                eprintln!("[vkeyboard] eframe error: {e}");
            }
        })
    };
    (flag, handle)
}

fn lang_of(arabic: bool) -> Lang {
    if arabic {
        Lang::Ar
    } else {
        platform::active_input_language().unwrap_or(Lang::En)
    }
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut loaded: Vec<String> = Vec::new();
    for (name, path) in [
        ("segoe-ui", "C:\\Windows\\Fonts\\segoeui.ttf"),
        ("tahoma", "C:\\Windows\\Fonts\\tahoma.ttf"),
        ("segoe-sym", "C:\\Windows\\Fonts\\seguisym.ttf"),
        ("arial", "C:\\Windows\\Fonts\\arial.ttf"),
    ] {
        if let Ok(data) = std::fs::read(path) {
            fonts
                .font_data
                .insert(name.to_string(), egui::FontData::from_owned(data).into());
            loaded.push(name.to_string());
        }
    }
    if loaded.is_empty() {
        return;
    }
    if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        let mut next: Vec<String> = loaded;
        next.extend(fam.iter().cloned());
        *fam = next;
    }
    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn a_drag_moves_the_keyboard_by_the_pointer_delta() {
        // Everything is in physical pixels. A 10-pixel pointer move may only
        // move the window 10 pixels. The earlier code mixed in the display
        // scale, so on a scaled display the window jumped by its own origin on
        // the first frame and then ran away from the pointer.
        let anchor = DragAnchor {
            cursor: (140.0, 300.0),
            origin: (100.0, 600.0),
        };
        assert_eq!(
            dragged_origin(anchor, (150.0, 290.0), (0.0, 0.0), (1530.0, 1000.0)),
            (110, 590)
        );
        // It cannot leave the monitor's work area.
        assert_eq!(
            dragged_origin(anchor, (-500.0, -800.0), (0.0, 0.0), (1530.0, 1000.0)),
            (0, 0)
        );
        assert_eq!(
            dragged_origin(anchor, (9000.0, 9000.0), (0.0, 0.0), (1530.0, 1000.0)),
            (1530, 1000)
        );
    }

    #[test]
    fn repositioning_is_time_based_and_ignores_a_resting_stick() {
        let zone = 4000.0;
        // Inside the dead zone the window must not creep.
        assert_eq!(reposition_delta(2000.0, -2500.0, zone, 0.016), (0.0, 0.0));
        assert_eq!(reposition_delta(0.0, 0.0, zone, 0.016), (0.0, 0.0));

        // The distance covered in a second must not depend on the frame rate:
        // one second of 100 Hz frames and one second of 50 Hz frames end at
        // the same place.
        let fast: f32 = (0..100)
            .map(|_| reposition_delta(32767.0, 0.0, zone, 0.01).0)
            .sum();
        let slow: f32 = (0..50)
            .map(|_| reposition_delta(32767.0, 0.0, zone, 0.02).0)
            .sum();
        assert!(
            (fast - slow).abs() < 1.0,
            "frame rate changed the speed: {fast} vs {slow}"
        );
        assert!(
            (fast - 900.0).abs() < 5.0,
            "full push should be ~900 points/s, got {fast}"
        );

        // A long stall must not teleport the keyboard across the screen.
        assert_eq!(
            reposition_delta(32767.0, 0.0, zone, 2.0),
            reposition_delta(32767.0, 0.0, zone, 0.05)
        );
        assert_eq!(reposition_delta(32767.0, 0.0, zone, 0.0), (0.0, 0.0));

        // XInput Y grows upwards, screen Y grows downwards: pushing up moves
        // the window towards the top (negative logical Y).
        assert!(reposition_delta(0.0, 20000.0, zone, 0.016).1 < 0.0);

        // The push that starts the keyboard moving is the configured one, so
        // it matches moving a window rather than starting at half of it.
        assert_eq!(reposition_delta(5000.0, 0.0, 8689.0, 0.016), (0.0, 0.0));
        assert!(reposition_delta(9000.0, 0.0, 8689.0, 0.016).0 > 0.0);
    }

    #[test]
    fn toolbar_columns_match_the_actions_the_controller_runs() {
        // The painter and the controller build the same list; a mismatch here
        // means the highlighted button and the executed button differ.
        for (buffer, word) in [("", ""), ("hel", "hel"), ("hello ", ""), ("مرحبا", "مرحبا")]
        {
            for lang in [Lang::En, Lang::Ar] {
                let (has_clear, items) = action_items(buffer, word, lang);
                let mut app = VKbdApp::new(
                    Arc::new(AtomicBool::new(false)),
                    Arc::new(Mutex::new(VkNav::default())),
                    lang,
                    false,
                    crate::config::KeyboardPrefs::default(),
                    Arc::new(AtomicBool::new(true)),
                );
                // These tests never paint, so setting the fields directly is
                // enough to reproduce the toolbar state.
                app.typed_buffer = buffer.to_string();
                app.typed_word = word.to_string();
                let offset = usize::from(has_clear);
                if has_clear {
                    assert_eq!(app.get_toolbar_actions().first(), Some(&Act::ClearTyped));
                }
                for (i, item) in items.iter().enumerate() {
                    assert_eq!(
                        app.get_toolbar_actions().get(offset + i),
                        Some(&item.act),
                        "column {} does not match the painted action {item:?}",
                        offset + i
                    );
                }
            }
        }
    }

    #[test]
    fn arabic_prediction_context_handles_ligatures_marks_and_punctuation() {
        assert_eq!(trailing_word("مرحبا لا"), "لا");
        assert_eq!(trailing_word("كَتَبَ"), "كَتَبَ");
        assert_eq!(trailing_word("مرحبا،"), "");
        assert_eq!(trailing_word("مرحبا؟"), "");
        assert_eq!(trailing_word("hello wor"), "wor");
        assert_eq!(trailing_word("hello "), "");
        let mut text = "hello ".to_string();
        text.pop();
        assert_eq!(trailing_word(&text), "hello");
    }

    #[test]
    fn the_window_is_the_layout_plus_its_padding() {
        // The window is created and clamped against `BASE` before the first
        // frame draws, and the Abc layer is what opens first, so the default
        // layout must match it exactly or the window visibly resizes on open.
        // Key widths are fractions of a pixel, so allow the rounding the
        // drawing code also sees. Both languages now use the same canvas.
        for layer in [Layer::Abc, Layer::Num, Layer::Edit] {
            let (w, h) = layout_px(&build_layout(Lang::En, layer));
            let (w, h) = (w + PAD * 2.0, h + PAD * 2.0);
            assert!(
                w <= BASE_W + 0.1 && h <= BASE_H + 0.1,
                "English {layer:?} is {w}x{h}, larger than {BASE_W}x{BASE_H}"
            );
            if layer == Layer::Abc {
                assert!(
                    (w - BASE_W).abs() < 0.1,
                    "width {w} does not match {BASE_W}"
                );
                assert!(
                    (h - BASE_H).abs() < 0.1,
                    "height {h} does not match {BASE_H}"
                );
            }
        }
    }

    #[test]
    fn editing_layout_exposes_tools_in_both_languages_and_fits() {
        for lang in [Lang::En, Lang::Ar] {
            let rows = build_layout(lang, Layer::Edit);
            assert_eq!(rows.len(), 5);
            let actions: Vec<_> = rows.iter().flatten().map(|key| key.act).collect();
            for act in [
                Act::Copy,
                Act::Paste,
                Act::Cut,
                Act::Undo,
                Act::Redo,
                Act::DeleteWord,
                Act::SelectAll,
                Act::EditTools,
            ] {
                assert!(actions.contains(&act), "missing {act:?}");
            }
            let (width, height) = layout_px(&rows);
            assert!(width <= BASE_W && height <= BASE_H);
            let sizes = layout::widths(&rows);
            assert!(sizes.iter().all(|size| (*size - sizes[0]).abs() < 0.001));
            assert!(!repeatable(Act::DeleteWord));
        }
    }

    #[test]
    fn switching_target_discards_old_predictions_and_preview() {
        let mut app = VKbdApp::new(
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(VkNav::default())),
            Lang::En,
            false,
            crate::config::KeyboardPrefs::default(),
            Arc::new(AtomicBool::new(true)),
        );
        app.typing_target = 10;
        app.typed_word = "hel".into();
        app.typed_buffer = "hel".into();
        app.sync_typing_target(10);
        assert_eq!(app.typed_word, "hel");
        app.sync_typing_target(11);
        assert!(app.typed_word.is_empty());
        assert!(app.typed_buffer.is_empty());
        app.execute_action(Act::EditTools);
        assert_eq!(app.layer, Layer::Edit);
        app.execute_action(Act::EditTools);
        assert_eq!(app.layer, Layer::Abc);
    }

    const ALL: [(Lang, Layer); 4] = [
        (Lang::En, Layer::Abc),
        (Lang::En, Layer::Num),
        (Lang::Ar, Layer::Abc),
        (Lang::Ar, Layer::Num),
    ];

    #[test]
    fn every_row_has_the_same_width() {
        for (lang, layer) in ALL {
            let rows = build_layout(lang, layer);
            let w = layout::widths(&rows);
            let first = w[0];
            for x in w {
                assert!(
                    (x - first).abs() < 0.001,
                    "{lang:?}/{layer:?}: row width {x} != {first}"
                );
            }
        }
    }

    #[test]
    fn every_row_has_the_same_pixel_width() {
        for (lang, layer) in ALL {
            let rows = build_layout(lang, layer);
            let first = row_px(&rows[0]);
            for r in &rows {
                assert!(
                    (row_px(r) - first).abs() < 0.01,
                    "{lang:?}/{layer:?} px width mismatch"
                );
            }
            assert!((layout_px(&rows).0 - first).abs() < 0.01);
        }
    }

    #[test]
    fn the_features_the_controller_cannot_reach_still_have_a_key() {
        // The cheat sheet and the AltGr latch are no longer fed straight
        // from the controller — every button is spoken for. They are still
        // reachable through the key grid, so the keys that do them have to
        // stay on the layout.
        let editing = layout::editing_layer(Lang::En);
        assert!(
            editing
                .iter()
                .flatten()
                .any(|k| matches!(k.act, Act::Hints)),
            "the editing layer must keep a key that shows the cheat sheet"
        );
        let bottom = layout::bottom_row(Lang::En, false);
        assert!(
            bottom.iter().any(|k| matches!(k.act, Act::AltGr)),
            "the bottom row must keep a key that latches AltGr"
        );
    }

    #[test]
    fn layout_has_five_rows_and_no_empty_keys() {
        for (lang, layer) in ALL {
            let rows = build_layout(lang, layer);
            assert_eq!(rows.len(), 5, "{lang:?}/{layer:?} should have 5 rows");
            for (ri, row) in rows.iter().enumerate() {
                assert!(!row.is_empty(), "{lang:?} row {ri} is empty");
                for k in row {
                    assert!(k.w > 0.0, "{lang:?} row {ri} has a zero-width key");
                }
            }
        }
    }

    /// The Windows Arabic (101) layout as (letter, physical key) pairs.
    ///
    /// This is the spec the virtual keyboard has to match: every Arabic
    /// letter sits on one specific physical key, and the small corner hint
    /// drawn on each key shows that key. Asserting the whole table keeps the
    /// layout honest — an earlier version had ذ at the head of row 4, which
    /// pushed every other row-4 letter one key to the left and left ذ
    /// unreachable from the keyboard.
    const ARABIC_101: &[(&str, &str)] = &[
        // Number row: ذ is the leftmost key of the row (OEM_3), left of "1".
        ("\u{0630}", "`"),
        // Row 2.
        ("\u{0636}", "q"),
        ("\u{0635}", "w"),
        ("\u{062B}", "e"),
        ("\u{0642}", "r"),
        ("\u{0641}", "t"),
        ("\u{063A}", "y"),
        ("\u{0639}", "u"),
        ("\u{0647}", "i"),
        ("\u{062E}", "o"),
        ("\u{062D}", "p"),
        ("\u{062C}", "["),
        ("\u{062F}", "]"),
        // Row 3.
        ("\u{0634}", "a"),
        ("\u{0633}", "s"),
        ("\u{064A}", "d"),
        ("\u{0628}", "f"),
        ("\u{0644}", "g"),
        ("\u{0627}", "h"),
        ("\u{062A}", "j"),
        ("\u{0646}", "k"),
        ("\u{0645}", "l"),
        ("\u{0643}", ";"),
        ("\u{0637}", "'"),
        // Row 4.
        ("\u{0626}", "z"),
        ("\u{0621}", "x"),
        ("\u{0624}", "c"),
        ("\u{0631}", "v"),
        ("\u{0644}\u{0627}", "b"),
        ("\u{0649}", "n"),
        ("\u{0629}", "m"),
        ("\u{0648}", ","),
        ("\u{0632}", "."),
        ("\u{0638}", "/"),
    ];

    /// The Arabic letter keys of a layout, in reading order.
    fn arabic_letter_keys(rows: &[Vec<layout::KDef>]) -> Vec<(&'static str, Option<&'static str>)> {
        rows.iter()
            .flatten()
            .filter(|k| matches!(k.act, Act::Char(..) | Act::CharOrStr(..) | Act::Str(..)))
            .filter(|k| {
                k.label
                    .chars()
                    .any(|c| ('\u{0600}'..='\u{06FF}').contains(&c))
            })
            .map(|k| (k.label, k.alt))
            .collect()
    }

    #[test]
    fn arabic_layout_matches_the_windows_arabic_101_letter_positions() {
        let rows = layout::ar_abc();
        let expected: Vec<(&str, Option<&str>)> = ARABIC_101
            .iter()
            .map(|(letter, hint)| (*letter, Some(*hint)))
            .collect();
        assert_eq!(
            arabic_letter_keys(&rows),
            expected,
            "the Arabic layout must place every letter on its Windows Arabic (101) key"
        );
    }

    #[test]
    fn arabic_corner_hints_agree_with_the_virtual_key_map() {
        // The corner hint and the physical virtual key have to be the same
        // key, otherwise a shortcut like Ctrl+ذ would act on a different
        // letter than the one the user pointed at.
        for (letter, hint) in ARABIC_101 {
            // The lam-alef ligature is emitted as a string, so it never goes
            // through the virtual-key map; only single letters do.
            let mut chars = letter.chars();
            let (Some(ch), None) = (chars.next(), chars.next()) else {
                continue;
            };
            let Some(expected) = layout::char_to_nav_key(hint.chars().next().unwrap()) else {
                continue;
            };
            let Some(actual) = layout::char_to_nav_key(ch) else {
                continue;
            };
            assert_eq!(
                actual, expected,
                "{letter} is drawn on the {hint} key but maps to a different virtual key"
            );
        }
    }

    #[test]
    fn arabic_row4_has_the_ten_letters_of_the_windows_layout() {
        let rows = layout::ar_abc();
        let r4 = &rows[3];
        assert_eq!(
            r4.len(),
            12,
            "Arabic row 4 is Shift + 10 letters + Shift on the Windows Arabic (101) layout"
        );
    }

    #[test]
    fn every_row_of_every_layout_has_the_same_total_width() {
        for (lang, layer) in ALL {
            let rows = build_layout(lang, layer);
            let target = layout_units(&rows);
            for (ri, row) in rows.iter().enumerate() {
                let have: f32 = row.iter().map(|k| k.w).sum();
                assert!(
                    (have - target).abs() < 0.01,
                    "{lang:?}/{layer:?} row {ri} is {have} units, expected {target}"
                );
            }
        }
    }

    #[test]
    fn bottom_row_has_the_toggle_keys_and_space() {
        let rows = layout::en_abc();
        let bottom = rows.last().unwrap();
        let acts: Vec<Act> = bottom.iter().map(|k| k.act).collect();
        for needed in [
            Act::Lang,
            Act::ToggleLayer,
            Act::Space,
            Act::Ctrl,
            Act::WinKey,
            Act::AltGr,
        ] {
            assert!(acts.contains(&needed), "bottom row is missing {needed:?}");
        }
    }

    #[test]
    fn digits_layer_can_backspace() {
        for lang in [Lang::En, Lang::Ar] {
            let rows = build_layout(lang, Layer::Num);
            assert!(
                rows.iter().flatten().any(|k| k.act == Act::Backspace),
                "{lang:?} ?123 layer has no Backspace"
            );
        }
    }

    #[test]
    fn symbols_layer_is_reachable_and_complete() {
        for lang in [Lang::En, Lang::Ar] {
            let rows = build_layout(lang, Layer::Num);
            assert!(
                rows[4].iter().any(|k| k.act == Act::ToggleLayer),
                "{lang:?}: no layer toggle"
            );
            let top: String = rows[0]
                .iter()
                .filter_map(|k| match k.act {
                    Act::Char(c, _) => Some(c),
                    _ => None,
                })
                .collect();
            for d in "0123456789".chars() {
                assert!(top.contains(d), "{lang:?} ?123 row is missing {d}");
            }
            assert!(rows[4].iter().any(|k| k.act == Act::Space));
            assert!(rows[4].iter().any(|k| k.act == Act::Ctrl));
        }
    }

    #[test]
    fn every_layout_fits_a_reasonable_screen() {
        let (w, h) = layout_px(&build_layout(Lang::En, Layer::Abc));
        let (sw, sh) = platform::screen_size();
        assert!(
            w + PAD * 2.0 <= sw as f32,
            "keyboard {w} wider than screen {sw}"
        );
        assert!(
            h + PAD * 2.0 <= sh as f32,
            "keyboard {h} taller than screen {sh}"
        );
    }

    #[test]
    fn layer_key_label_reflects_the_current_layer() {
        let abc = build_layout(Lang::En, Layer::Abc);
        let num = build_layout(Lang::En, Layer::Num);
        let label = |rows: &Vec<Vec<KDef>>| {
            rows[4]
                .iter()
                .find(|k| k.act == Act::ToggleLayer)
                .unwrap()
                .label
        };
        assert_eq!(label(&abc), "?123");
        assert_eq!(label(&num), "abc");
    }

    #[test]
    fn arabic_layout_has_digit_row() {
        let rows = layout::ar_abc();
        let first = &rows[0];
        assert!(!first.is_empty());
        let digits: String = first
            .iter()
            .filter_map(|k| match k.act {
                Act::Char(c, _) if c.is_ascii_digit() => Some(c),
                _ => None,
            })
            .collect();
        for d in "1234567890".chars() {
            assert!(digits.contains(d), "Arabic layout missing digit {d}");
        }
    }

    #[test]
    fn arabic_shift_lam_alef_sends_real_letters_not_presentation_forms() {
        let rows = layout::ar_abc();
        for (base, want) in [
            ('\u{0641}', "\u{0644}\u{0625}"),
            ('\u{0644}', "\u{0644}\u{0623}"),
        ] {
            let k = rows
                .iter()
                .flatten()
                .find(|k| matches!(k.act, Act::CharOrStr(c, _) if c == base))
                .unwrap();
            assert_eq!(k.act, Act::CharOrStr(base, want));
            assert_eq!(k.shifted, Some(want));
        }
        for k in rows.iter().flatten() {
            for s in [k.label].into_iter().chain(k.shifted) {
                assert!(
                    !s.chars().any(|c| ('\u{FB50}'..='\u{FEFF}').contains(&c)),
                    "presentation form in {s:?}"
                );
            }
        }
    }

    #[test]
    fn toolbar_offers_only_the_editing_shortcuts() {
        let app = VKbdApp::new(
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(VkNav::default())),
            Lang::En,
            true,
            crate::config::KeyboardPrefs::default(),
            Arc::new(AtomicBool::new(true)),
        );
        assert_eq!(
            app.get_toolbar_actions(),
            vec![Act::Copy, Act::Paste, Act::ShiftEnter]
        );
    }

    #[test]
    fn edit_tools_are_reachable_from_every_letter_layout() {
        for lang in [Lang::En, Lang::Ar] {
            for layer in [Layer::Abc, Layer::Num] {
                let rows = build_layout(lang, layer);
                assert!(
                    rows.iter().flatten().any(|k| k.act == Act::EditTools),
                    "{lang:?}/{layer:?} has no Edit key"
                );
            }
        }
    }

    #[test]
    fn arabic_ligature_is_a_string_action() {
        let rows = layout::ar_abc();
        assert!(
            rows.iter()
                .flatten()
                .any(|k| matches!(k.act, Act::Str("لا"))),
            "the لا ligature should be emitted as a string"
        );
    }

    #[test]
    fn arabic_layout_has_the_full_alphabet_with_no_duplicates() {
        let rows = layout::ar_abc();
        let mut seen = HashSet::new();
        for k in rows.iter().flatten() {
            if let Act::Char(c, _) | Act::CharOrStr(c, _) = k.act {
                assert!(
                    seen.insert(c),
                    "duplicate key for {c:?} in the Arabic layout"
                );
            }
        }
        for c in "ضصثقفغعهخحجدشسيبلاتنمكطذئءؤرىةوزظ".chars() {
            assert!(seen.contains(&c), "missing Arabic letter {c}");
        }
    }

    #[test]
    fn shift_swaps_every_letter_label() {
        let rows = layout::en_abc();
        let b = rows[1].iter().find(|k| k.label == "q").unwrap();
        assert_eq!(b.shifted, Some("Q"));
        assert_eq!(shown_label(b, true, false), "Q");
        assert_eq!(shown_label(b, false, true), "Q");
        assert_eq!(shown_label(b, true, true), "q");
    }

    #[test]
    fn shift_also_swaps_punctuation_labels() {
        let rows = layout::en_abc();
        let k = rows[1].iter().find(|k| k.label == "[").unwrap();
        assert_eq!(shown_label(k, true, false), "{");
        assert_eq!(
            shown_label(k, false, true),
            "[",
            "Caps must not affect punctuation"
        );
    }

    #[test]
    fn displayed_label_always_matches_the_emitted_char() {
        for (lang, layer) in ALL {
            for k in build_layout(lang, layer).iter().flatten() {
                if let Act::Char(c, s) = k.act {
                    for (shift, caps) in
                        [(false, false), (true, false), (false, true), (true, true)]
                    {
                        let out = resolve_char(c, s, shift, caps);
                        if k.shifted.is_some() {
                            assert_eq!(shown_label(k, shift, caps), out.to_string());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn caps_and_shift_combine_like_a_real_keyboard() {
        assert_eq!(resolve_char('a', Some('A'), false, false), 'a');
        assert_eq!(resolve_char('a', Some('A'), true, false), 'A');
        assert_eq!(resolve_char('a', Some('A'), false, true), 'A');
        assert_eq!(resolve_char('a', Some('A'), true, true), 'a');
        assert_eq!(resolve_char('1', Some('!'), false, true), '1');
        assert_eq!(resolve_char('1', Some('!'), true, false), '!');
        assert_eq!(resolve_char('\u{0628}', None, true, true), '\u{0628}');
    }

    #[test]
    fn shift_state_machine() {
        assert_eq!(ShiftState::Off.tap(false), ShiftState::Once);
        assert_eq!(ShiftState::Once.tap(true), ShiftState::Locked);
        assert_eq!(ShiftState::Once.tap(false), ShiftState::Off);
        assert_eq!(ShiftState::Locked.tap(false), ShiftState::Off);
        assert_eq!(ShiftState::Locked.tap(true), ShiftState::Off);
        assert!(!ShiftState::Off.on());
        assert!(ShiftState::Once.on() && ShiftState::Locked.on());
    }

    #[test]
    fn vertical_navigation_follows_the_visual_column() {
        let rows = build_layout(Lang::En, Layer::Abc);
        let right = key_center(&rows[0], rows[0].len() - 1);
        assert_eq!(nearest_col(&rows[4], right), rows[4].len() - 1);
        let left = key_center(&rows[0], 0);
        assert_eq!(nearest_col(&rows[4], left), 0);
        for (ci, _) in rows[1].iter().enumerate() {
            let x = key_center(&rows[1], ci);
            let below = nearest_col(&rows[2], x);
            let dist = (key_center(&rows[2], below) - x).abs();
            assert!(dist <= UNIT * 1.5, "col {ci}: landed {dist}px away");
        }
    }

    #[test]
    fn key_geometry_fits_inside_the_row() {
        for (lang, layer) in ALL {
            let rows = build_layout(lang, layer);
            for row in &rows {
                let last = row.len() - 1;
                let right = key_x(row, last) + key_px_w(row[last].w);
                assert!((right - row_px(row)).abs() < 0.01);
            }
        }
    }

    #[test]
    fn only_typing_keys_repeat() {
        assert!(repeatable(Act::Backspace));
        assert!(repeatable(Act::Space));
        assert!(repeatable(Act::Char('a', None)));
        for act in [
            Act::Shift,
            Act::Ctrl,
            Act::Alt,
            Act::AltGr,
            Act::Caps,
            Act::Enter,
            Act::ShiftEnter,
            Act::Lang,
            Act::ToggleLayer,
        ] {
            assert!(!repeatable(act), "{act:?} must not auto-repeat");
        }
    }

    #[test]
    fn align_rows_gives_a_synthetic_deficit_to_the_space_bar() {
        let mut rows = vec![
            vec![
                KDef::new("a", Act::Char('a', None)),
                KDef::new("b", Act::Char('b', None)),
            ],
            vec![
                KDef::spec("Ctrl", Act::Ctrl, 1.0),
                KDef::spec("Space", Act::Space, 2.0),
                KDef::spec("Alt", Act::Alt, 1.0),
            ],
        ];
        align_rows(&mut rows, 8.0);
        assert!((rows[1].iter().find(|k| k.act == Act::Space).unwrap().w - 6.0).abs() < 0.001);
        assert!((rows[1].iter().find(|k| k.act == Act::Ctrl).unwrap().w - 1.0).abs() < 0.001);
        assert!((rows[0][0].w - 4.0).abs() < 0.001);
        assert!((rows[0][1].w - 4.0).abs() < 0.001);
    }

    #[test]
    fn space_is_the_widest_key_of_every_layout() {
        for (lang, layer) in ALL {
            let rows = build_layout(lang, layer);
            let bottom = rows.last().unwrap();
            let space = bottom.iter().find(|k| k.act == Act::Space).unwrap();
            let widest = bottom.iter().map(|k| k.w).fold(0.0f32, f32::max);
            assert!(
                (space.w - widest).abs() < 0.001,
                "{lang:?}/{layer:?}: Space {:?} is not the widest key ({widest})",
                space.w
            );
            assert!(
                space.w >= 4.0,
                "{lang:?}/{layer:?}: Space got squeezed to {}",
                space.w
            );
        }
    }

    #[test]
    fn interning_does_not_leak_on_rebuild() {
        let a = intern("unique-test-label");
        let b = intern("unique-test-label");
        assert!(
            std::ptr::eq(a, b),
            "same text must reuse the same allocation"
        );
        let first = build_layout(Lang::En, Layer::Abc)[1][1].label;
        for _ in 0..50 {
            let again = build_layout(Lang::En, Layer::Abc)[1][1].label;
            assert!(std::ptr::eq(first, again));
        }
    }

    #[test]
    fn radial_menu_sector_math_covers_all_cardinal_and_diagonal_directions() {
        let two_pi = std::f32::consts::PI * 2.0;
        let step = two_pi / 8.0;
        let sector_of = |sx: f32, sy: f32| -> usize {
            let phi = (-sy).atan2(sx);
            let mut theta = phi + std::f32::consts::FRAC_PI_2;
            while theta < 0.0 {
                theta += two_pi;
            }
            while theta >= two_pi {
                theta -= two_pi;
            }
            (((theta + step * 0.5) / step).floor() as usize) % 8
        };

        assert_eq!(sector_of(0.0, 30000.0), 0);
        assert_eq!(sector_of(20000.0, 20000.0), 1);
        assert_eq!(sector_of(30000.0, 0.0), 2);
        assert_eq!(sector_of(20000.0, -20000.0), 3);
        assert_eq!(sector_of(0.0, -30000.0), 4);
        assert_eq!(sector_of(-20000.0, -20000.0), 5);
        assert_eq!(sector_of(-30000.0, 0.0), 6);
        assert_eq!(sector_of(-20000.0, 20000.0), 7);
    }

    #[test]
    fn test_nearest_col_clamped_left_and_right() {
        let rows = layout::en_abc();
        let r1 = &rows[1];
        let mid = r1.len() / 2;
        let left_idx = nearest_col_clamped(r1, 5000.0, 0, mid);
        assert!(left_idx < mid);
        let right_idx = nearest_col_clamped(r1, 0.0, mid, r1.len());
        assert!(right_idx >= mid);
    }

    #[test]
    fn test_essential_toolbar_actions_exist() {
        let app = VKbdApp::new(
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(VkNav::default())),
            Lang::En,
            false,
            crate::config::KeyboardPrefs::default(),
            Arc::new(AtomicBool::new(true)),
        );
        let acts = app.get_toolbar_actions();
        assert!(acts.contains(&Act::Copy));
        assert!(acts.contains(&Act::Paste));
        assert!(acts.contains(&Act::ShiftEnter));
    }

    #[test]
    fn test_accept_top_prediction() {
        let mut app = VKbdApp::new(
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(VkNav::default())),
            Lang::En,
            false,
            crate::config::KeyboardPrefs::default(),
            Arc::new(AtomicBool::new(true)),
        );
        app.public_text = true;
        app.typed_word = "hel".to_string();
        app.accept_top_prediction();
        assert!(app.typed_word.is_empty());
        assert!(app.typed_buffer.starts_with("help"));
        assert!(app.typed_buffer.ends_with(' '));
    }
}

#[cfg(test)]
mod audit_regressions {
    use super::*;

    fn app() -> VKbdApp {
        VKbdApp::new(
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(VkNav::default())),
            Lang::En,
            true,
            crate::config::KeyboardPrefs {
                learn_words: false,
                ..Default::default()
            },
            Arc::new(AtomicBool::new(true)),
        )
    }
    fn focus(id: i32, public_text: bool) -> Option<platform::TextFocus> {
        Some(platform::TextFocus {
            runtime_id: vec![id],
            public_text,
        })
    }
    #[test]
    fn reopening_before_a_hidden_frame_forces_the_arabic_geometry_again() {
        let mut a = app();
        a.lang = Lang::Ar;
        a.rebuild();
        let want = natural_window_size(&a.rows);
        a.shown = true;
        a.sized = want;
        a.last_placed_pos = Some((100, 100));
        // An external hide/show can happen without update observing the hidden
        // frame. A cached natural size does not prove the native window has it.
        a.invalidate_open_geometry();
        assert!(!a.shown);
        assert_eq!(a.sized, (0.0, 0.0));
        assert_eq!(a.last_placed_pos, None);
        assert_eq!(natural_window_size(&a.rows), want);
        assert!((want.0 - BASE_W).abs() < 0.1);
    }
    #[test]
    fn password_and_unknown_fields_never_retain_a_preview() {
        let mut a = app();
        for state in [focus(1, false), None] {
            a.sync_text_focus(state);
            for c in "Secretword".chars() {
                a.execute_action(Act::Char(c, None));
            }
            assert!(a.typed_buffer.is_empty());
            assert!(a.typed_word.is_empty());
            a.execute_action(Act::Enter);
        }
    }
    #[test]
    fn moving_between_fields_in_one_window_discards_old_text() {
        let mut a = app();
        a.sync_text_focus(focus(1, true));
        a.execute_action(Act::Char('a', None));
        assert_eq!(a.typed_buffer, "a");
        a.sync_text_focus(focus(2, true));
        assert!(a.typed_buffer.is_empty());
        a.execute_action(Act::Char('b', None));
        a.execute_action(Act::Tab);
        assert!(a.typed_buffer.is_empty());
    }
    #[test]
    fn closing_the_keyboard_forgets_sensitive_context() {
        let mut a = app();
        a.sync_text_focus(focus(1, true));
        a.execute_action(Act::Char('a', None));
        a.reset_transient();
        assert!(a.typed_buffer.is_empty());
        assert!(a.typed_word.is_empty());
    }
}

#[cfg(test)]
mod reopening_geometry_tests {
    use super::*;
    #[test]
    fn large_saved_zoom_fits_the_entire_arabic_layout_on_small_monitors() {
        let size = natural_window_size(&build_layout(Lang::Ar, Layer::Abc));
        for area in [(1280.0, 720.0), (1920.0, 1040.0), (960.0, 520.0)] {
            let zoom = fitting_zoom(3.0, area, size);
            assert!(size.0 * zoom <= area.0);
            assert!(size.1 * zoom <= area.1);
        }
        assert_eq!(fitting_zoom(1.0, (2560.0, 1392.0), size), 1.0);
    }
    #[test]
    fn all_layouts_include_every_keys_right_and_bottom_edges() {
        for lang in [Lang::En, Lang::Ar] {
            for layer in [Layer::Abc, Layer::Num, Layer::Edit] {
                let rows = build_layout(lang, layer);
                let (w, h) = natural_window_size(&rows);
                for row in &rows {
                    assert!(row_px(row) + 2.0 * PAD <= w + 0.01);
                }
                assert!(
                    CHROME_H
                        + TOOLBAR_H
                        + 6.0
                        + rows.len() as f32 * KEY_H
                        + (rows.len() - 1) as f32 * ROW_GAP
                        + 2.0 * PAD
                        <= h
                );
            }
        }
        assert!((natural_window_size(&build_layout(Lang::Ar, Layer::Abc)).0 - BASE_W).abs() < 0.1);
    }
}

#[cfg(test)]
mod keyboard_repairs {

    use super::*;
    #[test]
    fn shift_is_applied_to_arrows_and_ctrl_shortcuts_but_not_unicode_twice() {
        let mut a = app();
        let _ = crate::win32::take_test_key_events();
        a.shift = ShiftState::Once;
        a.execute_action(Act::Key(NavKey::Left));
        let arrow = crate::win32::take_test_key_events();
        assert!(arrow
            .iter()
            .any(|&(vk, flags)| vk == NavKey::LShift.vk()
                && flags & crate::win32::KEYEVENTF_KEYUP == 0));
        assert_eq!(a.shift, ShiftState::Off);
        a.shift = ShiftState::Once;
        a.ctrl = true;
        a.execute_action(Act::Char('c', Some('C')));
        let shortcut = crate::win32::take_test_key_events();
        for key in [NavKey::LShift, NavKey::LControl, NavKey::C] {
            assert!(shortcut
                .iter()
                .any(|&(vk, flags)| vk == key.vk() && flags & crate::win32::KEYEVENTF_KEYUP == 0));
        }
        a.shift = ShiftState::Once;
        a.execute_action(Act::Char('a', Some('A')));
        let unicode = crate::win32::take_test_key_events();
        assert!(!unicode.iter().any(|&(vk, _)| vk == NavKey::LShift.vk()));
        assert!(a.typed_buffer.ends_with('A'));
    }
    #[test]
    fn cancel_clears_queued_typing_before_the_next_opening() {
        let mut a = app();
        {
            let mut nav = a.nav.lock().unwrap();
            nav.select = 80;
            nav.grid_nav_active = true;
            nav.close = 1;
        }
        assert!(a.consume_controller_nav());
        assert!(a.typed_buffer.is_empty());
        assert_eq!(a.nav.lock().unwrap().drain().select, 0);
    }
    fn app() -> VKbdApp {
        let mut a = VKbdApp::new(
            Arc::new(AtomicBool::new(true)),
            Arc::new(Mutex::new(VkNav::default())),
            Lang::En,
            false,
            crate::config::KeyboardPrefs {
                learn_words: false,
                ..Default::default()
            },
            Arc::new(AtomicBool::new(true)),
        );
        a.public_text = true;
        a
    }
    #[test]
    fn kb_probe_shift_tab_must_send_shift() {
        let mut a = app();
        let _ = crate::win32::take_test_key_events();
        a.execute_action(Act::Shift);
        a.execute_action(Act::Tab);
        let events = crate::win32::take_test_key_events();
        println!("Shift+Tab events={events:?}");
        assert!(events
            .iter()
            .any(|(vk, flags)| *vk == NavKey::LShift.vk()
                && flags & crate::win32::KEYEVENTF_KEYUP == 0));
    }
    #[test]
    fn kb_probe_split_preserves_three_queued_presses() {
        let mut a = app();
        a.split_mode = true;
        a.left_cursor = (1, 1);
        {
            let mut n = a.nav.lock().unwrap();
            n.split_mode = true;
            n.select_left = 3;
        }
        a.consume_controller_nav();
        println!("3 split presses yielded {:?}", a.typed_buffer);
        assert_eq!(a.typed_buffer.chars().count(), 3);
    }
    #[test]
    fn kb_probe_backspace_preserves_five_queued_presses() {
        let mut a = app();
        a.typed_buffer = "abcdef".into();
        a.nav.lock().unwrap().backspace = 5;
        a.consume_controller_nav();
        println!("5 backspaces on abcdef yielded {:?}", a.typed_buffer);
        assert_eq!(a.typed_buffer, "a");
    }
    #[test]
    fn kb_probe_split_shortcut_works_on_toolbar() {
        let mut a = app();
        a.toolbar_focused = true;
        a.nav.lock().unwrap().toggle_split = 1;
        a.consume_controller_nav();
        assert!(a.split_mode, "Split shortcut was discarded on toolbar");
    }
    #[test]
    fn kb_probe_control_normal_grid_preserves_three_presses() {
        let mut a = app();
        a.cursor = (1, 1);
        {
            let mut n = a.nav.lock().unwrap();
            n.grid_nav_active = true;
            n.select = 3;
        }
        a.consume_controller_nav();
        assert_eq!(a.typed_buffer.chars().count(), 3);
    }
    #[test]
    fn kb_probe_control_split_shortcut_works_on_grid() {
        let mut a = app();
        a.nav.lock().unwrap().toggle_split = 1;
        a.consume_controller_nav();
        assert!(a.split_mode);
    }
    #[test]
    fn kb_probe_control_shift_enter_really_emits_shift() {
        let mut a = app();
        let _ = crate::win32::take_test_key_events();
        a.execute_action(Act::ShiftEnter);
        assert!(crate::win32::take_test_key_events()
            .iter()
            .any(|(vk, flags)| *vk == NavKey::LShift.vk()
                && flags & crate::win32::KEYEVENTF_KEYUP == 0));
    }
    #[test]
    fn kb_probe_control_typical_monitor_fits() {
        let size = natural_window_size(&build_layout(Lang::Ar, Layer::Abc));
        let area = (1920.0, 1040.0);
        let zoom = fitting_zoom(3.0, area, size);
        assert!(size.0 * zoom <= area.0 && size.1 * zoom <= area.1);
    }
    #[test]
    fn kb_probe_keyboard_fits_high_dpi_small_work_area() {
        let size = natural_window_size(&build_layout(Lang::Ar, Layer::Abc));
        let area = (1280.0 / 3.0, 680.0 / 3.0);
        let zoom = fitting_zoom(3.0, area, size);
        println!("native logical work area={area:?}, layout={size:?}, chosen zoom={zoom}, drawn width={}",size.0*zoom);
        assert!(size.0 * zoom <= area.0 && size.1 * zoom <= area.1);
    }
}

#[cfg(test)]
mod fixed_language_geometry_tests {
    use super::*;
    #[test]
    fn languages_and_presets_keep_the_same_keyboard_geometry() {
        for layer in [Layer::Abc, Layer::Num, Layer::Edit] {
            let en = natural_window_size(&build_layout(Lang::En, layer));
            let ar = natural_window_size(&build_layout(Lang::Ar, layer));
            assert!((en.0 - ar.0).abs() < 0.1 && (en.1 - ar.1).abs() < 0.1);
            for scale in [0.75, 1.0, 1.25, 1.5] {
                assert!((en.0 * scale - ar.0 * scale).abs() < 0.1);
            }
        }
    }
}

#[cfg(test)]
mod live_split_regressions {
    use super::*;
    #[test]
    fn settings_switch_split_mode_both_ways_and_cancel_pending_keys() {
        let flag = Arc::new(AtomicBool::new(false));
        let nav = Arc::new(Mutex::new(VkNav::default()));
        let mut a = VKbdApp::new(
            flag,
            nav.clone(),
            Lang::En,
            false,
            crate::config::KeyboardPrefs::default(),
            Arc::new(AtomicBool::new(true)),
        );
        for on in [true, false, true] {
            nav.lock().unwrap().select = 3;
            a.apply_live_prefs(crate::config::KeyboardPrefs {
                split_mode: on,
                ..a.prefs.clone()
            });
            assert_eq!(a.split_mode, on);
            let n = nav.lock().unwrap();
            assert_eq!(n.split_mode, on);
            assert_eq!(n.select, 0);
        }
    }
}

#[cfg(test)]
mod hidden_lifecycle_regressions {
    use super::*;
    #[test]
    fn hidden_frames_clear_transients_and_receive_live_preferences() {
        let visible = Arc::new(AtomicBool::new(false));
        let nav = Arc::new(Mutex::new(VkNav::default()));
        let mut app = VKbdApp::new(
            visible,
            nav.clone(),
            Lang::En,
            false,
            crate::config::KeyboardPrefs::default(),
            Arc::new(AtomicBool::new(true)),
        );
        app.shown = true;
        app.parked = false;
        app.ctrl = true;
        app.typed_buffer = "test".into();
        nav.lock().unwrap().select = 4;
        update_prefs(crate::config::KeyboardPrefs {
            split_mode: true,
            ..app.prefs.clone()
        });
        app.background_tick(&egui::Context::default());
        assert!(app.split_mode);
        assert!(!app.ctrl);
        assert!(app.typed_buffer.is_empty());
        assert_eq!(nav.lock().unwrap().select, 0);
        assert!(!nav.lock().unwrap().split_mode);
        assert!(app.parked);
        assert!(!app.shown);
    }
}
