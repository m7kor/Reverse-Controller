//! Application settings and profile persistence (JSON).
//!
//! Defaults are taken directly from the decompiled `MouseSettings`,
//! `ControllerSettings` (dead zones from `XInput.Gamepad`), and the default
//! binding table.

use crate::bindings::{default_profile, PadBindingDef};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MouseSettings {
    #[serde(default = "d_speed")]
    pub speed: f32,
    #[serde(default = "d_accel")]
    pub acceleration: f32,
    #[serde(default = "d_accel_threshold")]
    pub acceleration_threshold: f32,
    #[serde(default = "d_wheel_speed")]
    pub wheel_speed: f32,
    /// Horizontal / vertical pointer speed. Zero means "mirror `speed`", so
    /// older configs keep working.
    #[serde(default)]
    pub speed_x: f32,
    #[serde(default)]
    pub speed_y: f32,
    /// Magnitude above which the radial "cruise" curve engages.
    #[serde(default = "d_modifier_zone")]
    pub modifier_zone: f32,
    /// Saturate the stick response at this magnitude instead of 32767, which
    /// is what makes a full push reach max speed without a hard stop.
    #[serde(default = "d_max_zone")]
    pub max_zone: f32,
    /// Inner angle (percent) treated as a pure 8-way direction. Kills the
    /// diagonal drift you get when a stick is nudged slightly off-axis.
    #[serde(default = "d_diagonal_range")]
    pub diagonal_range: f32,
    // ---- AltSnap: fine positioning ----
    /// Magnitude above which the stick is treated as "hugging" its maximum
    /// deflection. This is what the reference profile calls a
    /// `stickmodifierbutton` (AltSnap): the outer ring becomes precise
    /// movement so a pixel can be placed exactly, while the inner region
    /// stays fast.
    ///
    /// This is *separate* from `modifier_zone`, which drives the cruise
    /// speed-up curve: AltSnap is about precision, cruise is about pace.
    #[serde(default = "d_precision_zone", alias = "altsnap_zone")]
    pub precision_zone: f32,
    /// Enable fine movement in the outer deflection ring. Disabled by default so
    /// stick deflection provides full, responsive speed across modern displays.
    #[serde(default, alias = "altsnap_enabled")]
    pub precision_enabled: bool,
    /// Speed multiplier applied inside the fine-movement ring. The reference uses
    /// 55 against a base of 68 — roughly 0.8×.
    #[serde(default = "d_precision_speed", alias = "altsnap_speed")]
    pub precision_speed: f32,
    /// Quantise the right (scroll) stick to the four cardinal directions.
    #[serde(default = "d_true")]
    pub scroll_four_way: bool,
    /// Override: invert the scroll stick's Y. Needed for pads whose driver
    /// already reports that axis inverted, so "push up" scrolls up.
    #[serde(default)]
    pub scroll_flip_y: bool,
    /// Separate horizontal and vertical scroll rates.
    #[serde(default)]
    pub wheel_speed_x: f32,
    #[serde(default)]
    pub wheel_speed_y: f32,
    /// Smooth sniper precision scaling when Left Trigger (LT) is squeezed.
    #[serde(default = "d_true")]
    pub sniper_enabled: bool,
    /// Minimum mouse speed multiplier at full trigger press (0.25 = 4x finer precision).
    #[serde(default = "d_sniper_scale")]
    pub sniper_scale: f32,
    /// Smart pointer: slow down over links and buttons so small targets are
    /// easy to stop on. A full stick push still sweeps past at full speed.
    #[serde(default = "d_true")]
    pub smart_pointer: bool,
    /// Pointer speed multiplier over a link or button (0.45 = a little under
    /// half speed).
    #[serde(default = "d_smart_pointer_speed")]
    pub smart_pointer_speed: f32,
}
fn d_smart_pointer_speed() -> f32 {
    0.45
}
fn d_sniper_scale() -> f32 {
    0.25
}
fn d_speed() -> f32 {
    1100.0
}
fn d_modifier_zone() -> f32 {
    10000.0
}
fn d_max_zone() -> f32 {
    32700.0
}
fn d_diagonal_range() -> f32 {
    // 0.0 = True 360-degree analog freedom with zero quantization or glitching.
    0.0
}
fn d_precision_zone() -> f32 {
    24000.0
}
fn d_precision_speed() -> f32 {
    1.0
}
fn d_accel() -> f32 {
    800.0
}
fn d_accel_threshold() -> f32 {
    0.95
}
fn d_wheel_speed() -> f32 {
    3600.0
}
impl Default for MouseSettings {
    fn default() -> Self {
        MouseSettings {
            speed: d_speed(),
            acceleration: d_accel(),
            acceleration_threshold: d_accel_threshold(),
            wheel_speed: d_wheel_speed(),
            speed_x: 0.0,
            speed_y: 0.0,
            modifier_zone: d_modifier_zone(),
            max_zone: d_max_zone(),
            diagonal_range: d_diagonal_range(),
            precision_zone: d_precision_zone(),
            precision_enabled: false,
            precision_speed: d_precision_speed(),
            scroll_four_way: true,
            scroll_flip_y: false,
            wheel_speed_x: 0.0,
            wheel_speed_y: 0.0,
            sniper_enabled: true,
            sniper_scale: d_sniper_scale(),
            smart_pointer: true,
            smart_pointer_speed: d_smart_pointer_speed(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ControllerSettings {
    #[serde(default = "d_lz")]
    pub left_stick_dead_zone: u16,
    #[serde(default = "d_rz")]
    pub right_stick_dead_zone: u16,
    /// Trigger value (0..255) at which a trigger counts as "pressed".
    #[serde(default = "d_trigger")]
    pub trigger_threshold: u8,
    /// Which XInput user slot (0..3) to read.
    #[serde(default)]
    pub controller_index: u32,
    /// Enable subtle tactile rumble haptic feedback on clicks and shortcuts.
    #[serde(default = "d_true")]
    pub haptic_feedback: bool,
}
fn d_lz() -> u16 {
    7849
}
fn d_rz() -> u16 {
    8689
}
fn d_trigger() -> u8 {
    30
}
impl Default for ControllerSettings {
    fn default() -> Self {
        ControllerSettings {
            left_stick_dead_zone: d_lz(),
            right_stick_dead_zone: d_rz(),
            trigger_threshold: d_trigger(),
            controller_index: 0,
            haptic_feedback: true,
        }
    }
}

/// Native AltSnap window management settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AltSnapSettings {
    /// Enable AltSnap desktop mouse window operations (Alt+Drag, Alt+Resize).
    #[serde(default = "d_true")]
    pub enabled: bool,
    /// Physical keyboard modifier (Alt, Win, Ctrl, Shift).
    #[serde(default = "d_altsnap_modifier")]
    pub modifier: String,
    /// Magnetic snap distance in pixels to monitor borders (0 = disabled).
    #[serde(default = "d_snap_threshold")]
    pub snap_distance: i32,
    /// Snap to monitor edges during window move / resize.
    #[serde(default = "d_true")]
    pub snap_to_edges: bool,
    /// Dragging window to top monitor edge maximizes it.
    #[serde(default = "d_true")]
    pub auto_maximize: bool,
    /// Transparency step percentage for cycling (e.g. 20%).
    #[serde(default = "d_transparency_step")]
    pub transparency_step: u8,
    /// Let the physical mouse and keyboard drive AltSnap too.
    ///
    /// Off (the default) means the app's AltSnap responds only to the
    /// controller, so it never fights an installed AltSnap or PowerToys. Turn
    /// it on only when this app is the sole window-management tool.
    #[serde(default)]
    pub allow_physical_input: bool,
}

fn d_altsnap_modifier() -> String {
    "Alt".to_string()
}
fn d_snap_threshold() -> i32 {
    15
}
fn d_transparency_step() -> u8 {
    20
}

impl Default for AltSnapSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            modifier: d_altsnap_modifier(),
            snap_distance: d_snap_threshold(),
            snap_to_edges: true,
            auto_maximize: true,
            transparency_step: d_transparency_step(),
            allow_physical_input: false,
        }
    }
}

/// Persisted on-screen-keyboard preferences.
///
/// Lives here rather than in `vkeyboard` because the whole point is that the
/// layout survives a restart, and the config is compiled even without the GUI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyboardPrefs {
    /// Remember the on-screen position so the keyboard reopens where the user
    /// dragged it. When false it reopens bottom-centre.
    #[serde(default = "d_true")]
    pub remember_position: bool,
    /// Start in the Arabic layout instead of English.
    #[serde(default)]
    pub start_arabic: bool,
    /// Where the keyboard appears on screen.
    #[serde(default = "d_pos_bottom")]
    pub position: KeyboardPosition,
    /// UI zoom applied to the keyboard. Keys, text and padding scale
    /// together; the layout size in points does not change.
    #[serde(default = "d_one")]
    pub scale: f32,
    /// Show the controller cheat-sheet when the keyboard opens.
    #[serde(default)]
    pub show_hints_on_open: bool,
    /// Start in Steam Deck-style Dual-Stick Split Mode by default.
    #[serde(default)]
    pub split_mode: bool,
    /// Automatically move keyboard opposite the text caret to avoid covering text input.
    #[serde(default = "d_true")]
    pub smart_caret_avoidance: bool,
    /// Subtle tactile/mechanical audio feedback on keystrokes.
    #[serde(default = "d_true")]
    pub mechanical_sfx: bool,
    /// Where the user last dragged or moved the keyboard, in **physical**
    /// virtual-desktop pixels.
    ///
    /// Physical pixels are the only unit that means the same thing on a
    /// desktop with monitors at different DPI; the overlay converts to logical
    /// points using the factor of the monitor the point falls on. Used on the
    /// next start when `remember_position` is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_position: Option<(i32, i32)>,
    /// Learn words typed on the keyboard so suggestions improve. Stored only in
    /// the local settings folder.
    #[serde(default = "d_true")]
    pub learn_words: bool,
}

fn d_pos_bottom() -> KeyboardPosition {
    KeyboardPosition::Bottom
}
fn d_one() -> f32 {
    1.0
}
fn d_default_hotkey() -> String {
    String::new()
}

/// Parse a `"Ctrl+Shift+K"`-style chord into (modifier flags, virtual key).
///
/// Lives next to the config so the settings window and the Win32 hook agree on
/// one spelling, and so an unparseable chord is rejected when it is saved
/// rather than silently never firing.
pub fn parse_hotkey(text: &str) -> Option<(u32, u32)> {
    let mut mods = 0u32;
    let mut key = None;
    for part in text
        .split(['+', '-'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        let lower = part.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "control" => mods |= crate::platform::MOD_CONTROL,
            "shift" => mods |= crate::platform::MOD_SHIFT,
            "alt" | "menu" => mods |= crate::platform::MOD_MENU,
            "win" | "windows" | "lwin" => mods |= crate::platform::MOD_WIN,
            // A single character is the trigger key. Virtual-key codes for
            // letters are the *uppercase* ASCII value, so normalise here.
            other if other.chars().count() == 1 => {
                let c = other.chars().next().expect("len checked");
                key = Some(c.to_ascii_uppercase() as u32);
            }
            // Named function keys F1..F12.
            _ if lower.starts_with('f') && lower.len() >= 2 && lower.len() <= 3 => {
                let num_str = &lower[1..];
                let n: u32 = match num_str.parse::<u32>() {
                    Ok(v) if (1..=12).contains(&v) => v,
                    _ => return None,
                };
                // VK_F1 = 0x70, VK_F2 = 0x71, ..., VK_F12 = 0x7B
                key = Some(0x70 + n - 1);
            }
            _ => return None,
        }
    }
    if mods == 0 {
        return None;
    }
    key.map(|vk| (mods, vk))
}

/// Shared keyboard canvas in logical points. Every language and layer fits
/// its rows to this width, so switching language does not resize the window.
pub const KB_BASE_W: f32 = 960.0;
pub const KB_BASE_H: f32 = 355.0;

/// The range the Size setting and the config validation agree on.
///
/// One definition keeps the slider, the validator and the overlay's zoom clamp
/// from drifting apart: a value the slider cannot reach would otherwise be
/// rejected on load, or a zoom the overlay cannot draw would be accepted.
pub const KB_SCALE_MIN: f32 = 0.5;
pub const KB_SCALE_MAX: f32 = 3.0;

impl KeyboardPrefs {
    /// The keyboard's layout size in points.
    ///
    /// `scale` is applied by the overlay as a UI zoom, so the layout itself
    /// stays at the base geometry and every key, glyph and margin grows
    /// together when egui draws it. Placement therefore needs no arithmetic
    /// on this size; the window's physical size follows from the zoom.
    pub fn window_size(&self) -> (f32, f32) {
        (KB_BASE_W, KB_BASE_H)
    }

    /// Where the keyboard should sit for a given work area, honouring the
    /// configured edge and a remembered custom origin.
    ///
    /// `area` and `remembered` are both in logical points, the unit the
    /// overlay is laid out in; callers holding a physical position convert it
    /// first (see `vkeyboard::opening_origin`). `remembered` is the last origin
    /// the user dragged the window to; it is only consulted for `Custom` (and
    /// as the fallback when the chosen edge would place the window off-screen).
    pub fn anchor(&self, area: (i32, i32, i32, i32), remembered: Option<(i32, i32)>) -> (i32, i32) {
        let (ax, ay, aw, ah) = area;
        let (w, h) = self.window_size();
        let w = w as i32;
        let h = h as i32;
        let margin = 12;

        // A remembered position wins only when the user asked to keep it.
        if self.remember_position && self.position == KeyboardPosition::Custom {
            if let Some((x, y)) = remembered {
                return clamp_to_area(x, y, w, h, area);
            }
        }

        let fallback = || {
            let x = ax + (aw - w) / 2;
            let y = ay + ah - h - margin;
            clamp_to_area(x, y, w, h, area)
        };
        match self.position {
            KeyboardPosition::Bottom => {
                // The margin is a preference, not a hard offset: clamping still
                // applies, so an oversized window lands where it can.
                let x = ax + (aw - w) / 2;
                let y = (ay + ah - h - margin).max(ay);
                clamp_to_area(x, y, w, h, area)
            }
            KeyboardPosition::FloatBottom => {
                let x = ax + (aw - w) / 2;
                let float_margin = 110;
                let y = (ay + ah - h - float_margin).max(ay);
                clamp_to_area(x, y, w, h, area)
            }
            KeyboardPosition::Top => {
                let x = ax + (aw - w) / 2;
                clamp_to_area(x, ay + margin, w, h, area)
            }
            KeyboardPosition::Left => {
                let y = ay + (ah - h) / 2;
                clamp_to_area(ax + margin, y, w, h, area)
            }
            KeyboardPosition::Right => {
                let y = ay + (ah - h) / 2;
                clamp_to_area(ax + aw - w - margin, y, w, h, area)
            }
            // Custom without a usable remembered origin degrades to the default
            // edge rather than to whatever the caller happened to pass in.
            KeyboardPosition::Custom => match (self.remember_position, remembered) {
                (true, Some(p)) => clamp_to_area(p.0, p.1, w, h, area),
                _ => fallback(),
            },
        }
    }
}

/// Keep a window of `w`×`h` at `(x, y)` fully inside the work area. A window
/// larger than the area is pinned to its top-left rather than pushed negative.
fn clamp_to_area(x: i32, y: i32, w: i32, h: i32, area: (i32, i32, i32, i32)) -> (i32, i32) {
    let (ax, ay, aw, ah) = area;
    let max_x = ax + aw - w;
    let max_y = ay + ah - h;
    let cx = if max_x <= ax { ax } else { x.clamp(ax, max_x) };
    let cy = if max_y <= ay { ay } else { y.clamp(ay, max_y) };
    (cx, cy)
}

impl Default for KeyboardPrefs {
    fn default() -> Self {
        KeyboardPrefs {
            remember_position: true,
            start_arabic: false,
            position: KeyboardPosition::Bottom,
            scale: 1.0,
            show_hints_on_open: false,
            split_mode: false,
            smart_caret_avoidance: true,
            mechanical_sfx: true,
            last_position: None,
            learn_words: true,
        }
    }
}

/// Preferred edge for the on-screen keyboard. `Custom` means "wherever the
/// user last dragged it", and is only valid with `remember_position`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyboardPosition {
    Bottom,
    Top,
    Left,
    Right,
    Custom,
    #[serde(rename = "floatbottom")]
    FloatBottom,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// Revisions distinguish explicit UI commands from unrelated disk saves.
    #[serde(default)]
    pub enabled_revision: u64,
    #[serde(default)]
    pub profile_revision: u64,
    #[serde(default = "d_true")]
    pub enabled: bool,
    /// Temporarily disable input while a borderless-fullscreen app has focus
    /// (port of `FullScreenLoopDisabler`).
    #[serde(default = "d_true")]
    pub disable_in_fullscreen: bool,
    /// Start automatically with Windows (HKCU Run key).
    #[serde(default)]
    pub autostart: bool,
    /// Auto-show the on-screen virtual keyboard when a text field/search box is clicked.
    #[serde(default = "d_true")]
    pub vk_auto_show: bool,
    /// File stem of the profile to activate at startup. Empty = built-in
    /// default bindings from `Config::bindings`.
    #[serde(default)]
    pub active_profile: String,
    /// Automatically switch profiles when a matching process gains focus.
    #[serde(default = "d_true")]
    pub auto_profile_switch: bool,
    /// System-wide hotkey that toggles input on and off. Empty means "off" (default).
    #[serde(default = "d_default_hotkey")]
    pub toggle_hotkey: String,
    /// Tracks whether the one-time legacy `Ctrl+K` default migration has run.
    #[serde(default)]
    pub hotkey_ctrl_k_migrated: bool,
    /// Minimalist floating OSD / HUD overlay for volume, battery, profiles, and snapping.
    #[serde(default = "d_true")]
    pub osd_enabled: bool,
    /// Deprecated legacy field kept only for backwards-compatible JSON loading.
    /// Ignored while elevated: privileged shell-shortcut opt-in is controlled
    /// exclusively by the admin-only HKLM policy
    /// (`HKLM\SOFTWARE\ReverseController\AllowRiskyElevatedCombos = 1`) or
    /// the `--allow-risky-elevated-combos` CLI flag so a standard user cannot
    /// bypass blocking by editing `config.json`.
    #[serde(default)]
    pub allow_risky_elevated_combos: bool,
    /// Keep the on-screen keyboard geometry between sessions.
    #[serde(default)]
    pub keyboard: KeyboardPrefs,
    #[serde(default)]
    pub mouse: MouseSettings,
    #[serde(default)]
    pub controller: ControllerSettings,
    /// AltSnap native window management settings.
    #[serde(default)]
    pub altsnap: AltSnapSettings,
    /// Settings GUI language ("auto", "en", or "ar", default "auto").
    #[serde(default = "d_gui_language")]
    pub gui_language: String,
    /// Executables that keep desktop control while fullscreen, such as
    /// browsers and video players. Lowercase file names, e.g. `chrome.exe`.
    #[serde(default = "d_fullscreen_exceptions")]
    pub fullscreen_exceptions: Vec<String>,
    /// Show a notification and a short rumble once when a wireless
    /// controller's battery drops to Low or Empty.
    #[serde(default = "d_true")]
    pub low_battery_warning: bool,
    /// Button layouts taught with the mapping wizard, per controller model.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_pad_layouts: Vec<PadLayoutOverride>,
    /// The binding table. Missing => built-in default profile.
    #[serde(default = "default_profile")]
    pub bindings: Vec<PadBindingDef>,
}
fn d_true() -> bool {
    true
}
fn d_gui_language() -> String {
    "auto".to_string()
}
/// Whether the settings window, tray and on-screen messages should speak Arabic.
///
/// Mirrors the GUI's own resolution: `ar` always, `en` never, and anything else
/// (including `auto`) follows the Windows display language.
pub fn gui_language_is_arabic(setting: &str) -> bool {
    if setting.eq_ignore_ascii_case("ar") {
        true
    } else if setting.eq_ignore_ascii_case("en") {
        false
    } else {
        crate::win32::user_ui_primary_language() == 0x01
    }
}
pub fn d_fullscreen_exceptions() -> Vec<String> {
    [
        "chrome.exe",
        "msedge.exe",
        "firefox.exe",
        "brave.exe",
        "opera.exe",
        "vivaldi.exe",
        "vlc.exe",
        "mpv.exe",
        "mpc-hc64.exe",
        "mpc-be64.exe",
        "potplayermini64.exe",
        "wmplayer.exe",
        "microsoft.media.player.exe",
        "kodi.exe",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

impl Default for Config {
    fn default() -> Self {
        Config {
            enabled_revision: 0,
            profile_revision: 0,
            enabled: true,
            disable_in_fullscreen: true,
            autostart: false,
            vk_auto_show: true,
            active_profile: String::new(),
            auto_profile_switch: true,
            toggle_hotkey: d_default_hotkey(),
            hotkey_ctrl_k_migrated: true,
            osd_enabled: true,
            allow_risky_elevated_combos: false,
            keyboard: KeyboardPrefs::default(),
            mouse: MouseSettings::default(),
            controller: ControllerSettings::default(),
            altsnap: AltSnapSettings::default(),
            gui_language: d_gui_language(),
            fullscreen_exceptions: d_fullscreen_exceptions(),
            low_battery_warning: true,
            custom_pad_layouts: Vec::new(),
            bindings: default_profile(),
        }
    }
}

impl Config {
    pub fn try_load(path: &std::path::Path) -> Result<Config, String> {
        let config = Self::parse_file(path)?;
        config.validate()?;
        Ok(config)
    }

    /// Load a configuration for startup, sanitizing legacy out-of-range or
    /// modifierless-hotkey values instead of discarding the user's whole file.
    pub fn try_load_sanitized(path: &std::path::Path) -> Result<(Config, Vec<String>), String> {
        let mut config = Self::parse_file(path)?;
        let notes = config.sanitize_legacy();
        config.validate()?;
        Ok((config, notes))
    }

    fn parse_file(path: &std::path::Path) -> Result<Config, String> {
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("amgp"))
        {
            return crate::amgp::load_amgp_file(path);
        }
        let text = crate::storage::read_to_string_bounded(path, 4 * 1024 * 1024)
            .map_err(|error| format!("read {}: {error}", path.display()))?;
        let clean_text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        match serde_json::from_str(clean_text) {
            Ok(config) => Ok(config),
            Err(error) => {
                // Older imports can contain the original XML under a .json name.
                if text.contains("<gamecontroller") {
                    if let Ok(config) = crate::amgp::parse_amgp_xml(&text) {
                        return Ok(config);
                    }
                }
                Err(format!("parse {}: {error}", path.display()))
            }
        }
    }

    /// Sanitize values from older versions that are rejected by newer strict
    /// validation rules, keeping all other user preferences and bindings intact.
    pub fn sanitize_legacy(&mut self) -> Vec<String> {
        let mut notes = Vec::new();
        if !self.toggle_hotkey.trim().is_empty() && parse_hotkey(&self.toggle_hotkey).is_none() {
            notes.push(format!(
                "cleared invalid legacy toggle_hotkey {:?}",
                self.toggle_hotkey
            ));
            self.toggle_hotkey.clear();
        }
        let clamped_snap = self.altsnap.snap_distance.clamp(0, 200);
        if clamped_snap != self.altsnap.snap_distance {
            notes.push(format!(
                "clamped altsnap.snap_distance from {} to {clamped_snap}",
                self.altsnap.snap_distance
            ));
            self.altsnap.snap_distance = clamped_snap;
        }
        let clamped_step = self.altsnap.transparency_step.clamp(1, 100);
        if clamped_step != self.altsnap.transparency_step {
            notes.push(format!(
                "clamped altsnap.transparency_step from {} to {clamped_step}",
                self.altsnap.transparency_step
            ));
            self.altsnap.transparency_step = clamped_step;
        }
        let clamped_trigger = self.controller.trigger_threshold.clamp(1, 255);
        if clamped_trigger != self.controller.trigger_threshold {
            notes.push(format!(
                "clamped controller.trigger_threshold from {} to {clamped_trigger}",
                self.controller.trigger_threshold
            ));
            self.controller.trigger_threshold = clamped_trigger;
        }
        notes
    }

    /// Load a configuration, never silently discarding a damaged file.
    ///
    /// A valid file is returned as-is. A damaged one is moved aside (so nothing
    /// overwrites it) and the last known good backup — or failing that, the
    /// defaults — is used, matching the resilience of the main startup path.
    pub fn load(path: &std::path::Path) -> Config {
        let (config, outcome) = load_resilient(path);
        match outcome {
            LoadOutcome::RestoredBackup { broken } => eprintln!(
                "[config] config.json was damaged; restored the last good settings; the damaged file was kept at {}",
                broken.display()
            ),
            LoadOutcome::ResetToDefaults { broken } => eprintln!(
                "[config] config.json was damaged and no backup was usable; using defaults; the damaged file was kept at {}",
                broken.display()
            ),
            LoadOutcome::RecoveryDeferred { original, error } => eprintln!("[config] original left untouched at {}: {error}", original.display()),
            _ => {}
        }
        config
    }

    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        self.validate()
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
        let text = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        crate::storage::write_atomic(path, &text)
    }

    /// One-time migration: clears the old default `Ctrl+K` global hotkey so it
    /// stops hijacking browsers and editors. Returns `true` if cleared.
    /// Once marked migrated, a user who deliberately re-selects `Ctrl+K` keeps it.
    pub fn migrate_legacy_hotkey(&mut self) -> bool {
        if self.hotkey_ctrl_k_migrated {
            return false;
        }
        self.hotkey_ctrl_k_migrated = true;
        if self.toggle_hotkey.trim().eq_ignore_ascii_case("ctrl+k") {
            self.toggle_hotkey.clear();
            return true;
        }
        false
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.toggle_hotkey.trim().is_empty() && parse_hotkey(&self.toggle_hotkey).is_none() {
            return Err(
                "toggle_hotkey must be empty or a chord with Ctrl, Alt, Shift, or Win (such as Ctrl+Alt+F8)"
                    .into(),
            );
        }
        let m = &self.mouse;
        for (name, value, max) in [
            ("speed", m.speed, 100000.0),
            ("acceleration", m.acceleration, 100000.0),
            ("speed_x", m.speed_x, 100000.0),
            ("speed_y", m.speed_y, 100000.0),
            ("wheel_speed", m.wheel_speed, 100000.0),
            ("wheel_speed_x", m.wheel_speed_x, 100000.0),
            ("wheel_speed_y", m.wheel_speed_y, 100000.0),
            ("acceleration_threshold", m.acceleration_threshold, 1.0),
            ("modifier_zone", m.modifier_zone, 32767.0),
            ("max_zone", m.max_zone, 32767.0),
            ("precision_zone", m.precision_zone, 32767.0),
            ("diagonal_range", m.diagonal_range, 100.0),
            ("precision_speed", m.precision_speed, 1.0),
            ("sniper_scale", m.sniper_scale, 1.0),
            ("smart_pointer_speed", m.smart_pointer_speed, 1.0),
        ] {
            if !value.is_finite() || !(0.0..=max).contains(&value) {
                return Err(format!(
                    "mouse.{name} must be finite and between 0 and {max}"
                ));
            }
        }
        if !self.keyboard.scale.is_finite()
            || !(KB_SCALE_MIN..=KB_SCALE_MAX).contains(&self.keyboard.scale)
        {
            return Err(format!(
                "keyboard.scale must be between {KB_SCALE_MIN} and {KB_SCALE_MAX}"
            ));
        }
        if self.controller.controller_index > 3 {
            return Err("controller.controller_index must be between 0 and 3".into());
        }
        if self.controller.trigger_threshold == 0 {
            return Err("controller.trigger_threshold must be between 1 and 255".into());
        }
        if self.controller.left_stick_dead_zone > 32767
            || self.controller.right_stick_dead_zone > 32767
        {
            return Err("controller dead zones must be between 0 and 32767".into());
        }
        if !(0..=200).contains(&self.altsnap.snap_distance) {
            return Err("altsnap.snap_distance must be between 0 and 200".into());
        }
        if !(1..=100).contains(&self.altsnap.transparency_step) {
            return Err("altsnap.transparency_step must be between 1 and 100".into());
        }
        if let Some(bad) = self
            .custom_pad_layouts
            .iter()
            .find(|o| !o.layout.is_valid())
        {
            return Err(format!(
                "custom_pad_layouts: the layout for {:04X}:{:04X} has a button outside 1..32",
                bad.vendor, bad.product
            ));
        }
        for name in &self.fullscreen_exceptions {
            let name = name.trim();
            if name.is_empty() || name.contains(['/', '\\', ':']) {
                return Err(format!("fullscreen_exceptions entry {name:?} must be a program file name such as chrome.exe"));
            }
        }
        Ok(())
    }

    /// Is `exe` (a lowercase process file name) allowed to keep desktop
    /// control while it is fullscreen?
    pub fn is_fullscreen_exception(&self, exe: &str) -> bool {
        let trimmed = exe.trim();
        let lower = trimmed.to_lowercase();
        if lower == "reversecontroller.exe" || lower == "reverse-controller.exe" {
            return true;
        }
        self.fullscreen_exceptions
            .iter()
            .any(|e| e.trim().eq_ignore_ascii_case(trimmed))
    }
}

/// Identify privileged system-shell / launcher / task-manager chords that can
/// spawn elevated processes or system-admin dialogs when injected from a
/// high-integrity process. Ordinary desktop navigation (`Win+D`, `Win+Tab`,
/// `Win+Arrows`, `Alt+Tab`) stays allowed.
pub fn risky_elevated_combo_label(keys: &[crate::keys::Key]) -> Option<&'static str> {
    use crate::keys::Key;
    let has_win = keys.iter().any(|k| matches!(k, Key::LWin | Key::RWin));
    if has_win {
        if keys.contains(&Key::R) {
            return Some("Win+R");
        } else if keys.contains(&Key::X) {
            return Some("Win+X");
        } else if keys.contains(&Key::Pause) {
            return Some("Win+Pause");
        } else if keys.contains(&Key::E) {
            return Some("Win+E");
        } else if keys.contains(&Key::S) {
            return Some("Win+S");
        } else if keys.contains(&Key::Q) {
            return Some("Win+Q");
        } else if keys.contains(&Key::I) {
            return Some("Win+I");
        } else if keys.contains(&Key::U) {
            return Some("Win+U");
        }
    }
    let has_ctrl = keys
        .iter()
        .any(|k| matches!(k, Key::LControl | Key::RControl));
    let has_shift = keys.iter().any(|k| matches!(k, Key::LShift | Key::RShift));
    if has_ctrl && has_shift && keys.contains(&Key::Escape) {
        return Some("Ctrl+Shift+Esc");
    }
    None
}

/// Return bindings that trigger privileged system shell chords (`Win+R`,
/// `Win+X`, `Win+Pause`, `Win+E`, `Win+S`, `Win+Q`, `Win+I`, `Win+U`,
/// `Ctrl+Shift+Esc`) — useful for auditing user-writable configs when the
/// engine runs elevated.
pub fn risky_elevated_combos(bindings: &[PadBindingDef]) -> Vec<String> {
    use crate::actions::Action;
    let mut found = Vec::new();
    for b in bindings {
        if let Action::Combo(keys) = &b.action {
            if let Some(label) = risky_elevated_combo_label(keys) {
                found.push(format!("{:?} -> {label}", b.input));
            }
        }
    }
    found
}

/// Bindings that share an input and layer. Only the first one in the table
/// ever fires, so later duplicates silently do nothing.
pub fn binding_conflicts(
    bindings: &[PadBindingDef],
) -> Vec<(crate::bindings::Input, Option<crate::actions::Modifier>)> {
    let mut seen = std::collections::HashSet::new();
    let mut conflicts = Vec::new();
    for b in bindings {
        let key = (b.input, b.modifier);
        if !seen.insert(key) && !conflicts.contains(&key) {
            conflicts.push(key);
        }
    }
    conflicts
}

/// A button layout the user taught for one controller model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PadLayoutOverride {
    pub vendor: u16,
    pub product: u16,
    /// Shown in the settings, e.g. "Gamepad (2DC8:6001)".
    #[serde(default)]
    pub name: String,
    pub layout: crate::gamepads::Layout,
}

/// How the startup configuration was obtained.
#[derive(Debug, PartialEq, Eq)]
pub enum LoadOutcome {
    /// config.json was valid.
    Loaded,
    /// No config.json yet; defaults are used.
    Fresh,
    /// Could not preserve the original; defaults/backup are used in memory only.
    RecoveryDeferred { original: PathBuf, error: String },
    /// config.json was damaged; the last good copy was used instead.
    RestoredBackup { broken: PathBuf },
    /// config.json was damaged and there was no usable backup.
    ResetToDefaults { broken: PathBuf },
}

/// Path of the "last known good" copy of a settings file.
pub fn backup_path(path: &std::path::Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".bak");
    path.with_file_name(name)
}

/// Load the startup configuration without ever refusing to start.
///
/// A valid file is also copied to `config.json.bak`, the last known good
/// version. A damaged file is moved aside (so nothing overwrites it and it can
/// be inspected), and the backup — or failing that, the defaults — is used.
pub fn load_resilient(path: &std::path::Path) -> (Config, LoadOutcome) {
    if !path.exists() {
        return (Config::default(), LoadOutcome::Fresh);
    }
    match Config::try_load_sanitized(path) {
        Ok((config, notes)) => {
            for note in &notes {
                let msg = format!("[config] {note}");
                crate::platform::log_debug(&msg);
                eprintln!("{msg}");
            }
            if notes.is_empty() {
                let _ = std::fs::read(path)
                    .and_then(|data| crate::storage::write_atomic(&backup_path(path), &data));
            } else {
                // Keep one untouched copy of the legacy file, then persist the
                // sanitized config so GUI saves, the config watcher, and exit
                // saves all see a strictly valid file.
                let legacy_copy = {
                    let mut name = path.file_name().unwrap_or_default().to_os_string();
                    name.push(".legacy.bak");
                    path.with_file_name(name)
                };
                if !legacy_copy.exists() {
                    let _ = std::fs::read(path)
                        .and_then(|data| crate::storage::write_atomic(&legacy_copy, &data));
                }
                match config.save(path) {
                    Ok(()) => {
                        let _ = std::fs::read(path).and_then(|data| {
                            crate::storage::write_atomic(&backup_path(path), &data)
                        });
                    }
                    Err(error) => {
                        let msg = format!(
                            "[config] could not persist sanitized legacy config to {}: {error}",
                            path.display()
                        );
                        crate::platform::log_debug(&msg);
                        eprintln!("{msg}");
                    }
                }
            }
            (config, LoadOutcome::Loaded)
        }
        Err(_) => {
            let broken = match crate::storage::preserve_damaged_file(path) {
                Ok(copy) => copy,
                Err(error) => {
                    return (
                        Config::try_load_sanitized(&backup_path(path))
                            .map(|(c, _)| c)
                            .unwrap_or_default(),
                        LoadOutcome::RecoveryDeferred {
                            original: path.to_path_buf(),
                            error: error.to_string(),
                        },
                    )
                }
            };
            let backup = backup_path(path);
            match Config::try_load_sanitized(&backup) {
                Ok((config, notes)) => {
                    for note in &notes {
                        let msg = format!("[config] (backup) {note}");
                        crate::platform::log_debug(&msg);
                        eprintln!("{msg}");
                    }
                    if let Err(error) = config.save(path) {
                        return (
                            config,
                            LoadOutcome::RecoveryDeferred {
                                original: path.to_path_buf(),
                                error: format!(
                                    "recovery copy at {}; could not restore settings: {error}",
                                    broken.display()
                                ),
                            },
                        );
                    }
                    (config, LoadOutcome::RestoredBackup { broken })
                }
                Err(_) => {
                    let config = Config::default();
                    if let Err(error) = config.save(path) {
                        return (
                            config,
                            LoadOutcome::RecoveryDeferred {
                                original: path.to_path_buf(),
                                error: format!(
                                    "recovery copy at {}; could not write defaults: {error}",
                                    broken.display()
                                ),
                            },
                        );
                    }
                    (config, LoadOutcome::ResetToDefaults { broken })
                }
            }
        }
    }
}

/// State the running app may change and must write back on exit. Everything
/// else in config.json belongs to the user and the Settings window.
pub struct RuntimeChanges {
    pub enabled: bool,
    /// A profile the user switched to from the controller: stem and bindings.
    pub profile: Option<(String, Vec<PadBindingDef>)>,
    pub keyboard_position: Option<(i32, i32)>,
}

impl RuntimeChanges {
    pub fn apply_to(self, mut saved: Config) -> Config {
        saved.enabled = self.enabled;
        if let Some((stem, bindings)) = self.profile {
            saved.active_profile = stem;
            saved.bindings = bindings;
        }
        if let Some(pos) = self.keyboard_position {
            saved.keyboard.last_position = Some(pos);
        }
        saved
    }
}

const APP_DATA_FOLDER: &str = "ReverseController";
/// Former storage folder, recognized for lossless upgrades. Never delete the
/// original directory: installed versions from before the rename may still
/// need its backups, prediction dictionary, and profiles.
const LEGACY_APP_DATA_FOLDER: &str = "ControllerCompanionRust";

fn app_data_roots() -> Option<(PathBuf, PathBuf)> {
    let root = PathBuf::from(std::env::var_os("APPDATA")?);
    Some((
        root.join(APP_DATA_FOLDER),
        root.join(LEGACY_APP_DATA_FOLDER),
    ))
}

/// Copy a complete user-owned tree without following junctions or replacing
/// user data already present in the destination. With no destination,
/// callers copy into a sibling staging folder and publish it atomically.
fn copy_legacy_tree_safely(
    source: &std::path::Path,
    destination: &std::path::Path,
) -> std::io::Result<()> {
    use std::os::windows::fs::MetadataExt;
    let metadata = std::fs::symlink_metadata(source)?;
    if metadata.file_attributes() & 0x400 != 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "refusing reparse point in settings migration: {}",
                source.display()
            ),
        ));
    }
    if let Ok(existing) = std::fs::symlink_metadata(destination) {
        if existing.file_attributes() & 0x400 != 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "refusing destination reparse point in settings migration: {}",
                    destination.display()
                ),
            ));
        }
    }
    if metadata.is_dir() {
        std::fs::create_dir_all(destination)?;
        for entry in std::fs::read_dir(source)? {
            let entry = entry?;
            copy_legacy_tree_safely(&entry.path(), &destination.join(entry.file_name()))?;
        }
    } else if metadata.is_file() {
        if destination.exists() {
            if std::fs::read(source)? != std::fs::read(destination)? {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    format!(
                        "settings migration conflict: {} (original retained)",
                        destination.display()
                    ),
                ));
            }
        } else {
            use std::io::Write;
            let mut input = std::fs::File::open(source)?;
            let mut output = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(destination)?;
            let result = (|| {
                std::io::copy(&mut input, &mut output)?;
                output.flush()?;
                output.sync_all()
            })();
            if result.is_err() {
                drop(output);
                let _ = std::fs::remove_file(destination);
            }
            result?;
        }
    } else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("unsupported settings entry: {}", source.display()),
        ));
    }
    Ok(())
}

/// Run only after the existing application's single-instance mutex is held.
/// Never modify or remove the legacy tree. A first migration is staged and
/// atomically published; incomplete migrations are retried safely.
pub fn migrate_legacy_user_data() -> std::io::Result<bool> {
    let Some((target, source)) = app_data_roots() else {
        return Ok(false);
    };
    migrate_legacy_data_tree(&source, &target)
}

fn migrate_legacy_data_tree(
    source: &std::path::Path,
    target: &std::path::Path,
) -> std::io::Result<bool> {
    if !source.exists() || target.join(".migration-complete").exists() {
        return Ok(false);
    }
    if target.exists() {
        copy_legacy_tree_safely(source, target)?;
        crate::storage::write_atomic(&target.join(".migration-complete"), b"1")?;
        return Ok(true);
    }
    let parent = target
        .parent()
        .ok_or_else(|| std::io::Error::other("invalid settings root"))?;
    let stage = parent.join(format!(
        ".ReverseController-migration-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let result = (|| {
        copy_legacy_tree_safely(source, &stage)?;
        crate::storage::write_atomic(&stage.join(".migration-complete"), b"1")?;
        std::fs::rename(&stage, target)
    })();
    if result.is_err() {
        // Only this unique staging path is disposable; never delete source.
        let _ = std::fs::remove_dir_all(&stage);
    }
    result.map(|_| true)
}

/// Default settings file under the new app name. Before successful migration,
/// transparently read the old config instead of resetting it to defaults.
pub fn default_config_path() -> PathBuf {
    if let Some((target, legacy)) = app_data_roots() {
        let new_config = target.join("config.json");
        if !new_config.exists()
            && !target.join(".migration-complete").exists()
            && legacy.join("config.json").exists()
        {
            return legacy.join("config.json");
        }
        return new_config;
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("config.json")))
        .unwrap_or_else(|| PathBuf::from("config.json"))
}

/// The profiles live alongside the chosen settings file (including a
/// pre-migration compatibility fallback).
pub fn profiles_dir() -> PathBuf {
    if let Some(parent) = default_config_path().parent() {
        let p = parent.join("profiles");
        let _ = std::fs::create_dir_all(&p);
        return p;
    }
    let p = PathBuf::from("profiles");
    let _ = std::fs::create_dir_all(&p);
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::Action;
    use crate::bindings::Input;

    #[test]
    fn legacy_user_data_migrates_entire_tree_once_without_losing_originals() {
        let root = temp_dir("legacy-migrate");
        let old = root.join("old-user-data");
        let new = root.join("new-user-data");
        std::fs::create_dir_all(old.join("profiles")).unwrap();
        std::fs::write(old.join("config.json"), br#"{"enabled":true}"#).unwrap();
        std::fs::write(
            old.join("profiles").join("custom.json"),
            br#"{"user":"profile"}"#,
        )
        .unwrap();
        std::fs::write(old.join("portable.flag"), b"portable").unwrap();
        std::fs::write(old.join("learned_words.json"), br#"{"remembered":1}"#).unwrap();

        assert!(migrate_legacy_data_tree(&old, &new).unwrap());
        for relative in [
            "config.json",
            "profiles/custom.json",
            "portable.flag",
            "learned_words.json",
        ] {
            assert_eq!(
                std::fs::read(old.join(relative)).unwrap(),
                std::fs::read(new.join(relative)).unwrap(),
                "migration must copy the entire user state, not only config"
            );
        }
        assert!(
            old.join("config.json").exists(),
            "legacy originals are kept"
        );
        assert!(!migrate_legacy_data_tree(&old, &new).unwrap());

        // Changes made by the new build must never be replaced by an older
        // persisted copy if another version starts later.
        std::fs::write(new.join("config.json"), br#"{"enabled":false}"#).unwrap();
        assert!(!migrate_legacy_data_tree(&old, &new).unwrap());
        assert_eq!(
            std::fs::read(new.join("config.json")).unwrap(),
            br#"{"enabled":false}"#
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_migration_detects_conflicting_existing_config_and_preserves_both() {
        let root = temp_dir("legacy-conflict");
        let old = root.join("old-user-data");
        let new = root.join("new-user-data");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(old.join("config.json"), b"older user settings").unwrap();
        std::fs::write(new.join("config.json"), b"newer user settings").unwrap();
        let error = migrate_legacy_data_tree(&old, &new).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(
            std::fs::read(old.join("config.json")).unwrap(),
            b"older user settings"
        );
        assert_eq!(
            std::fs::read(new.join("config.json")).unwrap(),
            b"newer user settings"
        );
        assert!(!new.join(".migration-complete").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_invalid_numeric_settings_before_saving() {
        let mut cfg = Config::default();
        assert!(cfg.validate().is_ok());
        cfg.mouse.speed = f32::NAN;
        assert!(cfg.validate().unwrap_err().contains("speed"));
        cfg.mouse.speed = -1.0;
        assert!(cfg.validate().is_err());
        cfg.mouse.speed = 1100.0;
        cfg.controller.controller_index = 4;
        assert!(cfg.validate().unwrap_err().contains("controller_index"));
        cfg.controller.controller_index = 0;
        cfg.keyboard.scale = 0.0;
        assert!(cfg.validate().unwrap_err().contains("scale"));
    }

    #[test]
    fn the_language_setting_chooses_arabic_only_when_asked_to() {
        assert!(gui_language_is_arabic("ar"));
        assert!(gui_language_is_arabic("AR"));
        assert!(!gui_language_is_arabic("en"));
        assert_eq!(
            gui_language_is_arabic("auto"),
            crate::win32::user_ui_primary_language() == 0x01
        );
    }

    #[test]
    fn risky_elevated_combos_flags_shell_and_launcher_chords() {
        use crate::actions::Action;
        use crate::bindings::Input;
        use crate::keys::Key;
        let bindings = vec![
            PadBindingDef {
                input: Input::A,
                modifier: None,
                action: Action::Combo(vec![Key::LWin, Key::R]),
            },
            PadBindingDef {
                input: Input::X,
                modifier: None,
                action: Action::Combo(vec![Key::LWin, Key::E]),
            },
            PadBindingDef {
                input: Input::Y,
                modifier: None,
                action: Action::Combo(vec![Key::LControl, Key::LShift, Key::Escape]),
            },
            PadBindingDef {
                input: Input::B,
                modifier: None,
                action: Action::Combo(vec![Key::LWin, Key::D]),
            },
            PadBindingDef {
                input: Input::Back,
                modifier: None,
                action: Action::Combo(vec![Key::LWin, Key::Left]),
            },
        ];
        let found = risky_elevated_combos(&bindings);
        assert_eq!(found.len(), 3);
        assert!(found[0].contains("Win+R"));
        assert!(found[1].contains("Win+E"));
        assert!(found[2].contains("Ctrl+Shift+Esc"));
    }

    #[test]
    fn load_resilient_sanitizes_legacy_values_instead_of_discarding_config() {
        let dir = std::env::temp_dir().join(format!("cc-sanitize-legacy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let mut raw = Config {
            osd_enabled: false,
            toggle_hotkey: "F1".into(),
            ..Config::default()
        };
        raw.altsnap.snap_distance = 500;
        raw.altsnap.transparency_step = 0;
        raw.controller.trigger_threshold = 0;
        std::fs::write(&path, serde_json::to_vec_pretty(&raw).unwrap()).unwrap();

        let (loaded, outcome) = load_resilient(&path);
        assert!(matches!(outcome, LoadOutcome::Loaded));
        assert!(
            !loaded.osd_enabled,
            "unrelated user preference must be preserved"
        );
        assert!(loaded.toggle_hotkey.is_empty());
        assert_eq!(loaded.altsnap.snap_distance, 200);
        assert_eq!(loaded.altsnap.transparency_step, 1);
        assert_eq!(loaded.controller.trigger_threshold, 1);
        assert!(loaded.validate().is_ok());
        assert!(
            Config::try_load(&path).is_ok(),
            "load_resilient must persist the sanitized config so strict saves succeed"
        );
        let legacy_bak = dir.join("config.json.legacy.bak");
        assert!(
            legacy_bak.exists(),
            "original legacy config must be preserved before rewriting"
        );
        let legacy_raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&legacy_bak).unwrap()).unwrap();
        assert_eq!(legacy_raw["toggle_hotkey"], "F1");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn configuration_validates_altsnap_and_trigger_bounds() {
        let mut cfg = Config::default();
        cfg.altsnap.snap_distance = i32::MAX;
        assert!(cfg.validate().unwrap_err().contains("snap_distance"));
        cfg.altsnap.snap_distance = -1;
        assert!(cfg.validate().unwrap_err().contains("snap_distance"));
        cfg.altsnap.snap_distance = 201;
        assert!(cfg.validate().unwrap_err().contains("snap_distance"));
        cfg.altsnap.snap_distance = 200;
        assert!(cfg.validate().is_ok());

        cfg.altsnap.transparency_step = 0;
        assert!(cfg.validate().unwrap_err().contains("transparency_step"));
        cfg.altsnap.transparency_step = 101;
        assert!(cfg.validate().unwrap_err().contains("transparency_step"));
        cfg.altsnap.transparency_step = 1;
        assert!(cfg.validate().is_ok());

        cfg.controller.trigger_threshold = 0;
        assert!(cfg.validate().unwrap_err().contains("trigger_threshold"));
        cfg.controller.trigger_threshold = 1;
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn configuration_rejects_invalid_recovery_hotkey_but_allows_disabling_it() {
        let mut cfg = Config {
            toggle_hotkey: "Hyper+K".into(),
            ..Config::default()
        };
        assert!(cfg.validate().unwrap_err().contains("toggle_hotkey"));
        cfg.toggle_hotkey.clear();
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn fullscreen_exceptions_default_to_browsers_and_match_case_insensitively() {
        let cfg = Config::default();
        assert!(cfg.is_fullscreen_exception("chrome.exe"));
        assert!(cfg.is_fullscreen_exception("MSEDGE.EXE"));
        assert!(!cfg.is_fullscreen_exception("eldenring.exe"));
        let old: Config = serde_json::from_str("{}").expect("old configs still load");
        assert!(old.is_fullscreen_exception("vlc.exe"));
    }

    #[test]
    fn fullscreen_exceptions_reject_paths() {
        let mut cfg = Config::default();
        cfg.fullscreen_exceptions.push("C:\\Games\\game.exe".into());
        assert!(cfg
            .validate()
            .unwrap_err()
            .contains("fullscreen_exceptions"));
        cfg.fullscreen_exceptions.pop();
        cfg.fullscreen_exceptions.push("  ".into());
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn default_profile_has_no_binding_conflicts_and_duplicates_are_reported() {
        let mut bindings = default_profile();
        assert!(binding_conflicts(&bindings).is_empty());
        bindings.push(PadBindingDef {
            input: Input::A,
            modifier: None,
            action: Action::DoNothing,
        });
        bindings.push(PadBindingDef {
            input: Input::A,
            modifier: None,
            action: Action::DoNothing,
        });
        assert_eq!(binding_conflicts(&bindings), vec![(Input::A, None)]);
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "cc-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn startup_survives_a_damaged_settings_file() {
        let dir = temp_dir("resilient");
        let path = dir.join("config.json");

        // First a good file: it loads and becomes the backup.
        let good = Config {
            active_profile: "Mine".into(),
            ..Config::default()
        };
        good.save(&path).unwrap();
        let (cfg, outcome) = load_resilient(&path);
        assert_eq!(outcome, LoadOutcome::Loaded);
        assert_eq!(cfg.active_profile, "Mine");
        assert!(backup_path(&path).exists());

        // Then damage it: the backup comes back and the bad file is kept aside.
        std::fs::write(&path, b"{\"enabled\": tru").unwrap();
        let (cfg, outcome) = load_resilient(&path);
        assert_eq!(cfg.active_profile, "Mine");
        let LoadOutcome::RestoredBackup { broken } = outcome else {
            panic!("expected the backup")
        };
        assert!(
            broken.exists(),
            "the damaged file is preserved for inspection"
        );
        assert!(
            Config::try_load(&path).is_ok(),
            "config.json is valid again"
        );

        // With no usable backup either, defaults are used instead of exiting.
        std::fs::write(&path, b"not json").unwrap();
        std::fs::write(backup_path(&path), b"not json either").unwrap();
        let (cfg, outcome) = load_resilient(&path);
        assert!(matches!(outcome, LoadOutcome::ResetToDefaults { .. }));
        assert_eq!(cfg.active_profile, "");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn exit_save_keeps_saved_bindings_unless_the_user_switched_profiles() {
        let mut saved = Config {
            active_profile: "Browser".into(),
            ..Config::default()
        };
        saved.mouse.speed = 640.0;
        let untouched = RuntimeChanges {
            enabled: false,
            profile: None,
            keyboard_position: None,
        }
        .apply_to(saved.clone());
        assert!(!untouched.enabled);
        assert_eq!(untouched.active_profile, "Browser");
        assert_eq!(untouched.bindings.len(), saved.bindings.len());
        assert_eq!(untouched.mouse.speed, 640.0);

        let switched = RuntimeChanges {
            enabled: true,
            profile: Some(("Games".into(), Vec::new())),
            keyboard_position: Some((40, 50)),
        }
        .apply_to(saved);
        assert_eq!(switched.active_profile, "Games");
        assert!(switched.bindings.is_empty());
        assert_eq!(switched.keyboard.last_position, Some((40, 50)));
    }

    #[test]
    fn learned_controller_layouts_round_trip_and_are_validated() {
        let mut cfg = Config::default();
        let layout = crate::gamepads::Layout::for_family(crate::gamepads::Family::SwitchPro);
        cfg.custom_pad_layouts.push(PadLayoutOverride {
            vendor: 0x2DC8,
            product: 0x6001,
            name: "8BitDo".into(),
            layout,
        });
        let back: Config = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
        assert_eq!(back.custom_pad_layouts, cfg.custom_pad_layouts);
        cfg.custom_pad_layouts[0].layout.start = 40;
        assert!(cfg.validate().unwrap_err().contains("custom_pad_layouts"));
        let plain = serde_json::to_string(&Config::default()).unwrap();
        assert!(
            !plain.contains("custom_pad_layouts"),
            "no clutter when unused"
        );
    }

    #[test]
    fn keyboard_position_survives_a_round_trip() {
        let mut cfg = Config::default();
        cfg.keyboard.last_position = Some((-1200, 640));
        let back: Config = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
        assert_eq!(back.keyboard.last_position, Some((-1200, 640)));
        assert!(back.keyboard.learn_words);
    }

    #[test]
    fn config_json_roundtrip() {
        let cfg = Config::default();
        let s = serde_json::to_string(&cfg).expect("serialize");
        let back: Config = serde_json::from_str(&s).expect("deserialize");
        assert_eq!(back.mouse.speed, cfg.mouse.speed);
        assert_eq!(back.controller.left_stick_dead_zone, 7849);
        assert_eq!(back.bindings.len(), cfg.bindings.len());
        assert!(back.enabled);
        assert!(back.vk_auto_show);
    }

    #[test]
    fn corrupt_config_is_rejected_for_live_reload() {
        let path = std::env::temp_dir().join(format!(
            "cc-corrupt-config-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&path, b"{\"enabled\":").unwrap();
        assert!(Config::try_load(&path).is_err());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn partial_json_falls_back_to_defaults() {
        // A minimal/older config must still parse with sensible defaults.
        let back: Config = serde_json::from_str(r#"{"mouse":{"speed":123.0}}"#).expect("parse");
        assert_eq!(back.mouse.speed, 123.0);
        assert_eq!(back.mouse.acceleration, 800.0); // default
        assert_eq!(back.controller.right_stick_dead_zone, 8689); // default
        assert!(!back.bindings.is_empty()); // default profile
    }

    #[test]
    fn the_real_shipped_config_shape_still_parses() {
        // This is the exact spelling an older build wrote: `MouseScroll` was a
        // unit variant, so it saved as a bare string. If that stops parsing,
        // the *whole* binding list is discarded and the mouse goes dead with
        // no error shown.
        let json = r#"{
          "enabled": true,
          "mouse": { "speed": 600.0, "acceleration": 1500.0,
                     "acceleration_threshold": 0.95, "wheel_speed": 4800.0 },
          "controller": { "left_stick_dead_zone": 7849, "right_stick_dead_zone": 8689,
                          "trigger_threshold": 30, "controller_index": 0 },
          "bindings": [
            { "input": "LeftStick",  "action": { "MouseMove": { "inverted": false } } },
            { "input": "RightStick", "action": "MouseScroll" },
            { "input": "A",          "action": { "MouseClick": "Left" } },
            { "input": "B",          "action": { "Key": { "key": "Backspace", "repeat": true } } },
            { "input": "Guide",      "action": "TurnOffController" },
            { "input": "RightThumb", "action": { "Excluded": "help overlay (not ported)" } }
          ]
        }"#;
        let cfg: Config = serde_json::from_str(json).expect("shipped config must parse");
        assert_eq!(cfg.bindings.len(), 6, "every binding must survive");
        // The two that matter for the reported "mouse does not work" symptom.
        let move_b = cfg
            .bindings
            .iter()
            .find(|b| b.input == Input::LeftStick)
            .expect("LeftStick binding");
        assert!(matches!(
            move_b.action,
            Action::MouseMove { inverted: false }
        ));
        let scroll_b = cfg
            .bindings
            .iter()
            .find(|b| b.input == Input::RightStick)
            .expect("RightStick binding");
        assert_eq!(scroll_b.action, Action::MouseScroll { flip_y: false });
    }

    #[test]
    fn hotkey_chords_parse_into_modifier_flags_and_a_key() {
        use crate::platform::{MOD_CONTROL, MOD_MENU, MOD_SHIFT, MOD_WIN};
        assert_eq!(parse_hotkey("Ctrl+K"), Some((MOD_CONTROL, 'K' as u32)));
        assert_eq!(parse_hotkey("ctrl+k"), Some((MOD_CONTROL, 'K' as u32)));
        assert_eq!(
            parse_hotkey("Ctrl+Shift+A"),
            Some((MOD_CONTROL | MOD_SHIFT, 'A' as u32))
        );
        assert_eq!(parse_hotkey("Win+F5"), Some((MOD_WIN, 0x74)));
        assert_eq!(parse_hotkey("Alt-F1"), Some((MOD_MENU, 0x70)));
        assert_eq!(
            parse_hotkey("Ctrl+Alt+Shift+Win+Q"),
            Some((MOD_CONTROL | MOD_MENU | MOD_SHIFT | MOD_WIN, 'Q' as u32))
        );
    }

    #[test]
    fn an_empty_hotkey_disables_it() {
        assert_eq!(parse_hotkey(""), None);
        assert_eq!(parse_hotkey("   "), None);
    }

    #[test]
    fn nonsense_hotkeys_are_rejected_rather_than_half_parsed() {
        // A typo must not silently register a different key.
        assert_eq!(parse_hotkey("Ctrl"), None, "no trigger key");
        assert_eq!(parse_hotkey("Hyper+K"), None, "unknown modifier");
        assert_eq!(parse_hotkey("Ctrl+F13"), None, "no F13");
        assert_eq!(parse_hotkey("Ctrl+KK"), None, "two trigger keys");
    }

    #[test]
    fn legacy_altsnap_zone_and_speed_aliases_still_load() {
        let cfg: Config = serde_json::from_str(
            r#"{"mouse": {"altsnap_enabled": true, "altsnap_zone": 18000.0, "altsnap_speed": 0.4}}"#,
        )
        .expect("legacy mouse precision fields must deserialize");
        assert!(cfg.mouse.precision_enabled);
        assert_eq!(cfg.mouse.precision_zone, 18000.0);
        assert_eq!(cfg.mouse.precision_speed, 0.4);
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn legacy_ctrl_k_hotkey_migrates_once_and_respects_user_reselection() {
        let mut old: Config =
            serde_json::from_str(r#"{"toggle_hotkey": "Ctrl+K"}"#).expect("old config parses");
        assert!(!old.hotkey_ctrl_k_migrated);
        assert!(old.migrate_legacy_hotkey());
        assert!(old.toggle_hotkey.is_empty());
        assert!(old.hotkey_ctrl_k_migrated);

        // User explicitly sets Ctrl+K again after migration: must be kept.
        old.toggle_hotkey = "Ctrl+K".into();
        assert!(!old.migrate_legacy_hotkey());
        assert_eq!(old.toggle_hotkey, "Ctrl+K");

        // Fresh config starts already migrated.
        let fresh = Config::default();
        assert!(fresh.hotkey_ctrl_k_migrated);
        assert!(fresh.toggle_hotkey.is_empty());

        // Custom old hotkey is left untouched.
        let mut custom: Config =
            serde_json::from_str(r#"{"toggle_hotkey": "Ctrl+Alt+F8"}"#).unwrap();
        assert!(!custom.migrate_legacy_hotkey());
        assert_eq!(custom.toggle_hotkey, "Ctrl+Alt+F8");
        assert!(custom.hotkey_ctrl_k_migrated);
    }

    #[test]
    fn hotkeys_without_a_modifier_are_rejected() {
        assert_eq!(parse_hotkey("K"), None, "bare letter");
        assert_eq!(parse_hotkey("k"), None, "bare lowercase letter");
        assert_eq!(parse_hotkey("1"), None, "bare digit");
        assert_eq!(parse_hotkey("F1"), None, "bare function key");
    }

    #[test]
    fn the_default_hotkey_is_disabled() {
        let cfg = Config::default();
        assert!(cfg.toggle_hotkey.is_empty());
        assert_eq!(parse_hotkey(&cfg.toggle_hotkey), None);
    }

    #[test]
    fn the_live_config_file_on_disk_still_parses() {
        // Proves the fix against the user's actual saved config rather than a
        // hand-written fixture. Skipped when the file is absent (CI, fresh
        // install).
        let path = crate::config::default_config_path();
        let Ok(text) = std::fs::read_to_string(&path) else {
            eprintln!("skipping: no config at {}", path.display());
            return;
        };
        match serde_json::from_str::<Config>(&text) {
            Ok(c) => {
                assert!(!c.bindings.is_empty(), "live config lost every binding");
                assert!(
                    c.bindings.iter().any(|b| b.input == Input::LeftStick),
                    "live config has no LeftStick binding — the mouse cannot move"
                );
            }
            Err(e) => panic!("live config {} failed to parse: {e}", path.display()),
        }
    }

    /// A 1920×1080 monitor with no taskbar inset.
    const AREA: (i32, i32, i32, i32) = (0, 0, 1920, 1080);

    #[test]
    fn keyboard_default_sits_centred_along_the_bottom() {
        let p = KeyboardPrefs::default();
        let (w, h) = p.window_size();
        let (x, y) = p.anchor(AREA, None);
        assert_eq!(
            x,
            (1920 - w as i32) / 2,
            "bottom means centred horizontally"
        );
        assert!(y + h as i32 <= 1080, "must stay on screen");
        assert_eq!(y, 1080 - h as i32 - 12);
    }

    #[test]
    fn the_keyboard_stays_centred_on_a_scaled_display() {
        // The overlay is laid out in logical points and the window is placed
        // in physical pixels. Both the work area and the keyboard size have
        // to be in the same unit, or the keyboard ends up off-centre and
        // the wrong size on a display that is not at 100%.
        let scale = 1.5f32;
        // A 1920x1080 monitor at 150%: 2880x1620 physical pixels.
        let physical = (0i32, 0i32, 2880i32, 1620i32);
        let logical = (
            (physical.0 as f32 / scale).round() as i32,
            (physical.1 as f32 / scale).round() as i32,
            (physical.2 as f32 / scale).round() as i32,
            (physical.3 as f32 / scale).round() as i32,
        );
        let p = KeyboardPrefs::default();
        let (ox, _) = p.anchor(logical, None);
        let (lw, lh) = p.window_size();
        // The window ends up at the scaled position, sized by the scaled
        // layout.
        let px = (ox as f32 * scale).round() as i32;
        let pw = (lw * scale).round() as i32;
        let ph = (lh * scale).round() as i32;
        assert_eq!(
            px + pw / 2,
            physical.2 / 2,
            "the keyboard must be centred horizontally on a scaled display"
        );
        assert!(
            ph < physical.3,
            "the keyboard must fit on the screen it is scaled for"
        );
    }

    #[test]
    fn keyboard_honours_every_configured_edge() {
        let (w, h) = KeyboardPrefs::default().window_size();
        let w = w as i32;
        let h = h as i32;
        // Top and Left still centre on the perpendicular axis, so a keyboard
        // never sticks out awkwardly.
        for (pos, want) in [
            (KeyboardPosition::Top, ((1920 - w) / 2, 12)),
            (
                KeyboardPosition::FloatBottom,
                ((1920 - w) / 2, 1080 - h - 110),
            ),
            (KeyboardPosition::Left, (12, (1080 - h) / 2)),
            (KeyboardPosition::Right, (1920 - w - 12, (1080 - h) / 2)),
        ] {
            let p = KeyboardPrefs {
                position: pos,
                ..KeyboardPrefs::default()
            };
            let (x, y) = p.anchor(AREA, None);
            assert_eq!((x, y), want, "{pos:?} anchored wrong");
        }
    }

    #[test]
    fn keyboard_respects_a_multi_monitor_work_area_origin() {
        // A second monitor at x=1920 must not place the keyboard at 0.
        let area = (1920, 0, 1280, 1024);
        let p = KeyboardPrefs::default();
        let (_w, _) = p.window_size();
        let (x, _) = p.anchor(area, None);
        assert!(x >= 1920, "keyboard escaped onto the primary monitor: {x}");
    }

    #[test]
    fn keyboard_never_lands_off_screen_when_remembered_position_is_stale() {
        // A position saved on a monitor that is no longer attached.
        let p = KeyboardPrefs {
            remember_position: true,
            position: KeyboardPosition::Custom,
            ..KeyboardPrefs::default()
        };
        let (w, h) = p.window_size();
        let (x, y) = p.anchor(AREA, Some((-5000, -5000)));
        assert!(x >= 0 && y >= 0, "stale position was not clamped: {x},{y}");
        assert!(x + w as i32 <= 1920 && y + h as i32 <= 1080);
    }

    #[test]
    fn keyboard_custom_position_is_ignored_when_not_remembering() {
        let p = KeyboardPrefs {
            remember_position: false,
            position: KeyboardPosition::Custom,
            ..KeyboardPrefs::default()
        };
        let (x, y) = p.anchor(AREA, Some((10, 10)));
        assert_ne!((x, y), (10, 10), "must fall back to the default edge");
    }

    #[test]
    fn keyboard_scale_is_a_zoom_not_a_larger_layout() {
        // The overlay magnifies the whole composition with egui's zoom, so the
        // layout keeps its base size in points; scaling it here as well would
        // double-apply the factor (a bigger window drawing the same small
        // keys) and the placement code would divide by the zoom twice.
        for scale in [KB_SCALE_MIN, 0.75, 1.0, 1.5, KB_SCALE_MAX] {
            let p = KeyboardPrefs {
                scale,
                ..KeyboardPrefs::default()
            };
            assert_eq!(p.window_size(), (KB_BASE_W, KB_BASE_H));
        }
    }

    #[test]
    fn the_size_setting_accepts_exactly_the_range_the_slider_offers() {
        // The slider, the validator and the overlay's zoom clamp all read
        // `KB_SCALE_MIN/MAX`, so a value the user can pick is always a value
        // that loads again, and a hand-edited value the validator accepts is
        // one the overlay can draw.
        for scale in [KB_SCALE_MIN, 0.75, 1.0, 1.5, KB_SCALE_MAX] {
            let mut cfg = Config::default();
            cfg.keyboard.scale = scale;
            assert!(cfg.validate().is_ok(), "{scale} must be accepted");
        }
        for scale in [0.0f32, KB_SCALE_MIN - 0.01, KB_SCALE_MAX + 0.01, f32::NAN] {
            let mut cfg = Config::default();
            cfg.keyboard.scale = scale;
            assert!(cfg.validate().is_err(), "{scale} must be rejected");
        }
    }

    #[test]
    fn keyboard_too_large_for_the_screen_pins_to_the_origin() {
        // Wider than an 800×600 display: the window cannot be centred
        // horizontally, so it must start at the left edge instead of going
        // negative.
        let small = (0, 0, 800, 600);
        let p = KeyboardPrefs {
            position: KeyboardPosition::Bottom,
            ..KeyboardPrefs::default()
        };
        let (w, h) = p.window_size();
        assert!(w > 800.0, "precondition: keyboard must overflow the width");
        let (x, y) = p.anchor(small, None);
        assert_eq!(x, 0, "overflowing width should pin to the left edge");
        // Height still fits, so bottom anchoring keeps its 12px margin.
        assert_eq!(y, 600 - h as i32 - 12);
    }
}

#[cfg(test)]
mod audit_regressions {
    use super::*;

    #[test]
    fn similar_program_names_are_not_implicit_fullscreen_exceptions() {
        let c = Config::default();
        assert!(!c.is_fullscreen_exception("reverse-game.exe"));
        assert!(!c.is_fullscreen_exception("my-companion-game.exe"));
        assert!(c.is_fullscreen_exception("chrome.exe"));
    }
}

#[cfg(test)]
mod recovery_failure_regressions {
    use super::*;
    #[test]
    fn refused_restore_is_reported_as_deferred_and_retains_original() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("cc-restore-refused-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        std::fs::write(&path, b"{original").unwrap();
        Config::default().save(&backup_path(&path)).unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        let (_, outcome) = load_resilient(&path);
        assert!(matches!(outcome, LoadOutcome::RecoveryDeferred { .. }));
        drop(held);
        assert_eq!(std::fs::read(&path).unwrap(), b"{original");
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn quarantine_collisions_do_not_lose_original_bytes() {
        let dir = std::env::temp_dir().join(format!("cc-preserve-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let bad = b"{damaged original";
        std::fs::write(&path, bad).unwrap();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        std::fs::create_dir(path.with_extension(format!("broken-{stamp}.json"))).unwrap();
        let (_, outcome) = load_resilient(&path);
        let LoadOutcome::ResetToDefaults { broken } = outcome else {
            panic!("expected preserved recovery")
        };
        assert_eq!(std::fs::read(broken).unwrap(), bad);
        assert!(Config::try_load(&path).is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn unreadable_original_is_never_overwritten_or_claimed_as_copied() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("cc-deferred-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let bad = b"{keep me";
        std::fs::write(&path, bad).unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let (_, outcome) = load_resilient(&path);
        assert!(matches!(outcome, LoadOutcome::RecoveryDeferred { .. }));
        drop(held);
        assert_eq!(std::fs::read(&path).unwrap(), bad);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
