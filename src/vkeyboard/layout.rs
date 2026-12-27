//! Keyboard layout representations, key definitions, and language builders.

use crate::keys::Key as NavKey;
use crate::platform;
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

pub const UNIT: f32 = 52.0;
pub const KEY_H: f32 = 47.0;
pub const GAP: f32 = 5.0;
pub const ROW_GAP: f32 = 6.0;
pub const PAD: f32 = 10.0;
pub const CHROME_H: f32 = 28.0;
pub const TOOLBAR_H: f32 = 36.0;
pub const ROUNDING: f32 = 7.5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    En,
    Ar,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layer {
    Abc,
    Num,
    Edit,
}

/// Shift is tri-state, like the Windows touch keyboard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShiftState {
    Off,
    /// Applies to the next key only.
    Once,
    /// Stays on until tapped again.
    Locked,
}

impl ShiftState {
    /// `double` = this tap followed the previous one within the double-tap window.
    pub fn tap(self, double: bool) -> Self {
        match self {
            ShiftState::Off => ShiftState::Once,
            ShiftState::Once if double => ShiftState::Locked,
            ShiftState::Once => ShiftState::Off,
            ShiftState::Locked => ShiftState::Off,
        }
    }
    pub fn on(self) -> bool {
        self != ShiftState::Off
    }
}

/// How a key face is drawn. Glyphs that no system font renders consistently
/// (Windows logo, gamepad, return arrow, backspace) are vector-drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Glyph {
    Text,
    Win,
    Enter,
    Backspace,
    Globe,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    /// Emit a character; the second is produced while Shift is held.
    Char(char, Option<char>),
    /// Emit a multi-codepoint string (Arabic ligature "لا").
    Str(&'static str),
    /// A letter whose Shift variant is a two-letter sequence, like Arabic
    /// ف → لإ and ل → لأ on the Windows Arabic (101) layout.
    CharOrStr(char, &'static str),
    /// Press a physical/virtual key.
    Key(NavKey),
    /// The Windows logo key, drawn as a glyph rather than typed.
    WinKey,
    Shift,
    Backspace,
    Enter,
    ShiftEnter,
    Space,
    Tab,
    Lang,
    /// Toggle the digits/symbols layer.
    ToggleLayer,
    /// Latched modifiers: pressing the key arms it, the next key uses it.
    Ctrl,
    Alt,
    AltGr,
    /// Toggle the on-screen button hints (R3).
    Hints,
    /// Latch caps-lock (software), so whole words can be typed in upper case.
    Caps,
    /// Quick action toolbar items
    Paste,
    Copy,
    Cut,
    Undo,
    Redo,
    DeleteWord,
    EditTools,
    SelectAll,
    TaskView,
    ShowDesktop,
    CloseActiveWindow,
    ClearTyped,
    AcceptPrediction(u64),
    ToggleSplitMode,
    /// Trigger Windows voice dictation (`Win+H`) into the focused target window.
    Dictate,
}

/// Keys that auto-repeat while held.
pub fn repeatable(act: Act) -> bool {
    matches!(
        act,
        Act::Char(..) | Act::Str(..) | Act::CharOrStr(..) | Act::Backspace | Act::Space
    )
}

#[derive(Clone, Copy)]
pub struct KDef {
    pub label: &'static str,
    /// Small glyph in the upper-right corner (shifted symbol, digit, ...).
    pub alt: Option<&'static str>,
    /// Label shown while Shift is held.
    pub shifted: Option<&'static str>,
    pub act: Act,
    pub w: f32,
    pub special: bool,
    pub glyph: Glyph,
}

/// Intern a string so layouts can be rebuilt any number of times without
/// leaking a fresh allocation per key per rebuild.
pub fn intern(s: &str) -> &'static str {
    static POOL: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let pool = POOL.get_or_init(|| Mutex::new(HashSet::new()));
    let mut g = pool.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&hit) = g.get(s) {
        return hit;
    }
    let leaked: &'static str = Box::leak(s.to_owned().into_boxed_str());
    g.insert(leaked);
    leaked
}

pub fn ch_str(c: char) -> &'static str {
    let mut buf = [0u8; 4];
    intern(c.encode_utf8(&mut buf))
}

impl KDef {
    pub fn new(label: &'static str, act: Act) -> Self {
        Self {
            label,
            alt: None,
            shifted: None,
            act,
            w: 1.0,
            special: false,
            glyph: Glyph::Text,
        }
    }
    pub fn wide(label: &'static str, act: Act, w: f32) -> Self {
        Self {
            w,
            ..Self::new(label, act)
        }
    }
    pub fn spec(label: &'static str, act: Act, w: f32) -> Self {
        Self {
            special: true,
            ..Self::wide(label, act, w)
        }
    }
    pub fn with_glyph(mut self, glyph: Glyph) -> Self {
        self.glyph = glyph;
        self
    }
    /// A character key with a Shift variant (letters, digits, punctuation).
    pub fn shiftable(base: char, shifted: char) -> Self {
        Self {
            shifted: Some(ch_str(shifted)),
            ..Self::new(ch_str(base), Act::Char(base, Some(shifted)))
        }
    }
    pub fn letter(lower: char, upper: char) -> Self {
        Self::shiftable(lower, upper)
    }
    pub fn digit(d: char, shift: char) -> Self {
        Self::shiftable(d, shift)
    }
    /// A plain symbol with no Shift variant.
    pub fn sym(c: char) -> Self {
        Self::new(ch_str(c), Act::Char(c, None))
    }
    /// Arabic letter with shift variant: big Arabic glyph + shifted variant + small Latin in corner.
    pub fn ar_shift(arabic: char, shifted: char, corner: char) -> Self {
        Self {
            alt: Some(ch_str(corner)),
            shifted: Some(ch_str(shifted)),
            ..Self::new(ch_str(arabic), Act::Char(arabic, Some(shifted)))
        }
    }
    /// Arabic letter whose Shift variant is a lam-alef sequence.
    pub fn ar_lam_alef(arabic: char, shifted: &'static str, corner: char) -> Self {
        Self {
            alt: Some(ch_str(corner)),
            shifted: Some(shifted),
            ..Self::new(ch_str(arabic), Act::CharOrStr(arabic, shifted))
        }
    }
    /// Arabic letter that emits the ligature "لا".
    pub fn ar_ligature(corner: char) -> Self {
        Self {
            alt: Some(ch_str(corner)),
            ..Self::new("لا", Act::Str("لا"))
        }
    }
}

// ============================ Layout Builders =============================

/// Row 5 is shared by both languages: language, layer, modifiers, space, hints.
pub fn bottom_row(lang: Lang, on_num: bool) -> Vec<KDef> {
    let (lang_label, space_label) = match lang {
        Lang::En => ("EN / \u{0639}", "Space"),
        Lang::Ar => ("\u{0639} / EN", "\u{0645}\u{0633}\u{0627}\u{0641}\u{0629}"), // مسافة
    };
    let layer_label = if on_num { "abc" } else { "?123" };
    let edit_label = match lang {
        Lang::En => "\u{2702} Edit",
        Lang::Ar => "\u{2702} \u{062A}\u{062D}\u{0631}\u{064A}\u{0631}", // ✂ تحرير
    };
    vec![
        KDef::spec(layer_label, Act::ToggleLayer, 1.35),
        KDef::spec("Ctrl", Act::Ctrl, 1.2),
        KDef::spec("", Act::WinKey, 1.2).with_glyph(Glyph::Win),
        KDef::spec("Alt", Act::Alt, 1.2),
        KDef::spec(space_label, Act::Space, 5.25),
        KDef::spec("AltGr", Act::AltGr, 1.2),
        KDef::spec(lang_label, Act::Lang, 1.5).with_glyph(Glyph::Globe),
        // Opens the editing panel (copy, paste, undo, word delete, Home/End).
        KDef::spec(edit_label, Act::EditTools, 1.35),
    ]
}

/// Is the given Windows keyboard layout an Arabic one?
///
/// The layout id does not say so on its own. Windows numbers the Arabic
/// layouts by sublanguage, so the low bits of the id are 1 for Saudi
/// Arabia and something else for Egypt, Iraq, Morocco and the rest — the
/// old check only ever recognised Saudi Arabia.
///
/// Asking the layout itself works for every variant: on an Arabic layout
/// the letter keys produce Arabic letters.
pub fn layout_is_arabic(hkl: usize) -> bool {
    if hkl == 0 {
        return false;
    }
    // The Q key produces an Arabic letter on an Arabic layout.
    matches!(
        crate::win32::scancode_to_char(0x10, false, hkl),
        Some(c) if is_arabic_letter(c)
    )
}

/// Is this a letter that an Arabic layout produces?
fn is_arabic_letter(c: char) -> bool {
    ('\u{0600}'..='\u{06FF}').contains(&c)
}

/// Dynamically query Windows for the active keyboard layout (HKL) via ToUnicodeEx and MapVirtualKeyExW.
/// This adapts the virtual keyboard automatically to any layout installed on the user's Windows system
/// (e.g. German QWERTZ, French AZERTY, Russian, Spanish, Turkish, etc.) without downloading any files.
pub fn windows_abc(hkl: usize) -> Vec<Vec<KDef>> {
    let get_char = |scan: u32, shift: bool| crate::win32::scancode_to_char(scan, shift, hkl);

    let r1 = {
        let mut v = vec![KDef::spec("Esc", Act::Key(NavKey::Escape), 1.35)];
        for (scan, def_base, def_shift) in [
            (0x02, '1', '!'),
            (0x03, '2', '@'),
            (0x04, '3', '#'),
            (0x05, '4', '$'),
            (0x06, '5', '%'),
            (0x07, '6', '^'),
            (0x08, '7', '&'),
            (0x09, '8', '*'),
            (0x0A, '9', '('),
            (0x0B, '0', ')'),
            (0x0C, '-', '_'),
            (0x0D, '=', '+'),
        ] {
            let base = get_char(scan, false).unwrap_or(def_base);
            let shifted = get_char(scan, true).unwrap_or(def_shift);
            v.push(KDef::digit(base, shifted));
        }
        v.push(KDef::spec("\u{232B}", Act::Backspace, 2.0).with_glyph(Glyph::Backspace));
        v
    };

    let r2 = {
        let mut v = vec![KDef::spec("Tab", Act::Tab, 1.5)];
        for (scan, def_base, def_shift) in [
            (0x10, 'q', 'Q'),
            (0x11, 'w', 'W'),
            (0x12, 'e', 'E'),
            (0x13, 'r', 'R'),
            (0x14, 't', 'T'),
            (0x15, 'y', 'Y'),
            (0x16, 'u', 'U'),
            (0x17, 'i', 'I'),
            (0x18, 'o', 'O'),
            (0x19, 'p', 'P'),
            (0x1A, '[', '{'),
            (0x1B, ']', '}'),
            (0x2B, '\\', '|'),
        ] {
            let base = get_char(scan, false).unwrap_or(def_base);
            let shifted = get_char(scan, true).unwrap_or(def_shift);
            v.push(KDef::shiftable(base, shifted));
        }
        v
    };

    let r3 = {
        let mut v = vec![KDef::spec("Caps", Act::Caps, 1.75)];
        for (scan, def_base, def_shift) in [
            (0x1E, 'a', 'A'),
            (0x1F, 's', 'S'),
            (0x20, 'd', 'D'),
            (0x21, 'f', 'F'),
            (0x22, 'g', 'G'),
            (0x23, 'h', 'H'),
            (0x24, 'j', 'J'),
            (0x25, 'k', 'K'),
            (0x26, 'l', 'L'),
            (0x27, ';', ':'),
            (0x28, '\'', '"'),
        ] {
            let base = get_char(scan, false).unwrap_or(def_base);
            let shifted = get_char(scan, true).unwrap_or(def_shift);
            v.push(KDef::shiftable(base, shifted));
        }
        v.push(KDef::spec("\u{23CE}", Act::Enter, 2.2).with_glyph(Glyph::Enter));
        v
    };

    let r4 = {
        let mut v = vec![KDef::spec("Shift", Act::Shift, 2.25)];
        for (scan, def_base, def_shift) in [
            (0x2C, 'z', 'Z'),
            (0x2D, 'x', 'X'),
            (0x2E, 'c', 'C'),
            (0x2F, 'v', 'V'),
            (0x30, 'b', 'B'),
            (0x31, 'n', 'N'),
            (0x32, 'm', 'M'),
            (0x33, ',', '<'),
            (0x34, '.', '>'),
            (0x35, '/', '?'),
        ] {
            let base = get_char(scan, false).unwrap_or(def_base);
            let shifted = get_char(scan, true).unwrap_or(def_shift);
            v.push(KDef::shiftable(base, shifted));
        }
        v.push(KDef::spec("Shift", Act::Shift, 2.75));
        v
    };

    vec![r1, r2, r3, r4, bottom_row(Lang::En, false)]
}

pub fn en_abc() -> Vec<Vec<KDef>> {
    let r1 = vec![
        KDef::spec("Esc", Act::Key(NavKey::Escape), 1.35),
        KDef::digit('1', '!'),
        KDef::digit('2', '@'),
        KDef::digit('3', '#'),
        KDef::digit('4', '$'),
        KDef::digit('5', '%'),
        KDef::digit('6', '^'),
        KDef::digit('7', '&'),
        KDef::digit('8', '*'),
        KDef::digit('9', '('),
        KDef::digit('0', ')'),
        KDef::digit('-', '_'),
        KDef::digit('=', '+'),
        KDef::spec("\u{232B}", Act::Backspace, 2.0).with_glyph(Glyph::Backspace),
    ];
    let r2 = {
        let mut v = vec![KDef::spec("Tab", Act::Tab, 1.5)];
        for c in "qwertyuiop".chars() {
            v.push(KDef::letter(c, c.to_ascii_uppercase()));
        }
        v.push(KDef::shiftable('[', '{'));
        v.push(KDef::shiftable(']', '}'));
        v.push(KDef::shiftable('\\', '|'));
        v
    };
    let r3 = {
        let mut v = vec![KDef::spec("Caps", Act::Caps, 1.75)];
        for c in "asdfghjkl".chars() {
            v.push(KDef::letter(c, c.to_ascii_uppercase()));
        }
        v.push(KDef::shiftable(';', ':'));
        v.push(KDef::shiftable('\'', '"'));
        v.push(KDef::spec("\u{23CE}", Act::Enter, 2.2).with_glyph(Glyph::Enter));
        v
    };
    let r4 = {
        let mut v = vec![KDef::spec("Shift", Act::Shift, 2.25)];
        for c in "zxcvbnm".chars() {
            v.push(KDef::letter(c, c.to_ascii_uppercase()));
        }
        v.push(KDef::shiftable(',', '<'));
        v.push(KDef::shiftable('.', '>'));
        v.push(KDef::shiftable('/', '?'));
        v.push(KDef::spec("Shift", Act::Shift, 2.75));
        v
    };
    vec![r1, r2, r3, r4, bottom_row(Lang::En, false)]
}

/// `?123` — digits row plus a symbols block, mirroring the Windows OSK.
pub fn num_layer(lang: Lang) -> Vec<Vec<KDef>> {
    let r1: Vec<KDef> = {
        let mut v: Vec<KDef> = "1234567890".chars().map(KDef::sym).collect();
        v.push(KDef::spec("\u{232B}", Act::Backspace, 1.6).with_glyph(Glyph::Backspace));
        v
    };
    let r2 = {
        let mut v = vec![KDef {
            shifted: Some("~"),
            ..KDef::spec("`", Act::Char('`', Some('~')), 1.35)
        }];
        v.extend("!@#$%^&*()".chars().map(KDef::sym));
        v
    };
    let r3 = {
        let mut v = vec![KDef::spec("-", Act::Char('-', None), 1.35)];
        v.extend("_+=[]{}\\|".chars().map(KDef::sym));
        v
    };
    let r4 = {
        let mut v = vec![KDef::spec("Tab", Act::Tab, 1.35)];
        v.extend("<>?:;',\"/".chars().map(KDef::sym));
        v
    };
    vec![r1, r2, r3, r4, bottom_row(lang, true)]
}

/// Arabic layout (clean 60% ANSI mechanical PC layout with dedicated numbers row)
pub fn ar_abc() -> Vec<Vec<KDef>> {
    let r1 = vec![
        KDef::spec("Esc", Act::Key(NavKey::Escape), 1.35),
        // ذ is the leftmost key of the number row on the Windows Arabic (101)
        // layout — the OEM_3 key, immediately left of "1" — which is also
        // where char_to_nav_key expects it. It belongs here, not further down.
        KDef::ar_shift('\u{0630}', '\u{0651}', '`'), // ذ -> ّ (Shadda)
        KDef::digit('1', '!'),
        KDef::digit('2', '@'),
        KDef::digit('3', '#'),
        KDef::digit('4', '$'),
        KDef::digit('5', '%'),
        KDef::digit('6', '^'),
        KDef::digit('7', '&'),
        KDef::digit('8', '*'),
        KDef::digit('9', '('),
        KDef::digit('0', ')'),
        KDef::digit('-', '_'),
        KDef::digit('=', '+'),
        KDef::spec("\u{232B}", Act::Backspace, 2.0).with_glyph(Glyph::Backspace),
    ];
    let r2 = {
        let mut v = vec![KDef::spec("Tab", Act::Tab, 1.5)];
        for (a, s, l) in [
            ('\u{0636}', '\u{064E}', 'q'), // ض -> َ (Fatha)
            ('\u{0635}', '\u{064B}', 'w'), // ص -> ً (Tanwin Fath)
            ('\u{062B}', '\u{064F}', 'e'), // ث -> ُ (Damma)
            ('\u{0642}', '\u{064C}', 'r'), // ق -> ٌ (Tanwin Damm)
        ] {
            v.push(KDef::ar_shift(a, s, l));
        }
        v.push(KDef::ar_lam_alef('\u{0641}', "\u{0644}\u{0625}", 't')); // ف -> لإ
        for (a, s, l) in [
            ('\u{063A}', '\u{0625}', 'y'), // غ -> إ
            ('\u{0639}', '‘', 'u'),        // ع -> ‘
            ('\u{0647}', '÷', 'i'),        // ه -> ÷
            ('\u{062E}', '×', 'o'),        // خ -> ×
            ('\u{062D}', '\u{061B}', 'p'), // ح -> ؛
            ('\u{062C}', '<', '['),        // ج -> <
            ('\u{062F}', '>', ']'),        // د -> >
        ] {
            v.push(KDef::ar_shift(a, s, l));
        }
        v.push(KDef::shiftable('\\', '|'));
        v
    };
    let r3 = {
        let mut v = vec![KDef::spec("Caps", Act::Caps, 1.75)];
        for (a, s, l) in [
            ('\u{0634}', '\u{0650}', 'a'), // ش -> ِ (Kasra)
            ('\u{0633}', '\u{064D}', 's'), // س -> ٍ (Tanwin Kasr)
            ('\u{064A}', ']', 'd'),        // ي -> ]
            ('\u{0628}', '[', 'f'),        // ب -> [
        ] {
            v.push(KDef::ar_shift(a, s, l));
        }
        v.push(KDef::ar_lam_alef('\u{0644}', "\u{0644}\u{0623}", 'g')); // ل -> لأ
        for (a, s, l) in [
            ('\u{0627}', '\u{0623}', 'h'), // ا -> أ
            ('\u{062A}', '\u{0640}', 'j'), // ت -> ـ (Tatweel)
            ('\u{0646}', '\u{060C}', 'k'), // ن -> ، (Arabic comma)
            ('\u{0645}', '/', 'l'),        // م -> /
            ('\u{0643}', ':', ';'),        // ك -> :
            ('\u{0637}', '"', '\''),       // ط -> "
        ] {
            v.push(KDef::ar_shift(a, s, l));
        }
        v.push(KDef::spec("\u{23CE}", Act::Enter, 2.2).with_glyph(Glyph::Enter));
        v
    };
    let r4 = {
        let mut v = vec![KDef::spec("Shift", Act::Shift, 2.25)];
        for (a, s, l) in [
            ('\u{0626}', '~', 'z'),        // ئ -> ~
            ('\u{0621}', '\u{0652}', 'x'), // ء -> ْ (Sukun)
            ('\u{0624}', '}', 'c'),        // ؤ -> }
            ('\u{0631}', '{', 'v'),        // ر -> {
        ] {
            v.push(KDef::ar_shift(a, s, l));
        }
        v.push(KDef {
            shifted: Some("لآ"),
            ..KDef::ar_ligature('b')
        }); // لا -> لآ
        for (a, s, l) in [
            ('\u{0649}', '\u{0622}', 'n'), // ى -> آ (Alif with Madda)
            ('\u{0629}', '\'', 'm'),       // ة -> '
            ('\u{0648}', ',', ','),        // و -> ,
            ('\u{0632}', '.', '.'),        // ز -> .
            ('\u{0638}', '\u{061F}', '/'), // ظ -> ؟ (Arabic question mark)
        ] {
            v.push(KDef::ar_shift(a, s, l));
        }
        v.push(KDef::spec("Shift", Act::Shift, 2.75));
        v
    };
    vec![r1, r2, r3, r4, bottom_row(Lang::Ar, false)]
}

pub fn editing_layer(lang: Lang) -> Vec<Vec<KDef>> {
    let ar = lang == Lang::Ar;
    let key = |en, arabic, act| KDef::spec(if ar { arabic } else { en }, act, 3.5);
    vec![
        vec![
            key("Copy", "نسخ", Act::Copy),
            key("Paste", "لصق", Act::Paste),
            key("Cut", "قص", Act::Cut),
            key("Select all", "تحديد الكل", Act::SelectAll),
        ],
        vec![
            key("Undo", "تراجع", Act::Undo),
            key("Redo", "إعادة", Act::Redo),
            key("Delete word", "حذف كلمة", Act::DeleteWord),
            key("Delete", "حذف", Act::Key(NavKey::Delete)),
        ],
        vec![
            key("Home", "بداية السطر", Act::Key(NavKey::Home)),
            key("Left", "يسار", Act::Key(NavKey::Left)),
            key("Right", "يمين", Act::Key(NavKey::Right)),
            key("End", "نهاية السطر", Act::Key(NavKey::End)),
        ],
        vec![
            key("Shift", "Shift", Act::Shift),
            key("Up", "أعلى", Act::Key(NavKey::Up)),
            key("Down", "أسفل", Act::Key(NavKey::Down)),
            key("Backspace", "مسح للخلف", Act::Backspace),
        ],
        vec![
            key("ABC", "أبجد", Act::EditTools),
            key("Space", "مسافة", Act::Space),
            key("? Help", "؟ تعليمات", Act::Hints),
            key("Enter", "إدخال", Act::Enter),
        ],
    ]
}

/// Brings every row to exactly `target_units` so the right edge is straight.
pub fn align_rows(rows: &mut [Vec<KDef>], target_units: f32) {
    for row in rows.iter_mut() {
        let n = row.len() as f32;
        if n == 0.0 {
            continue;
        }
        let have: f32 = row.iter().map(|k| k.w).sum();
        let deficit = target_units - have;
        if deficit <= 0.005 {
            continue;
        }
        let mut space_found = false;
        for k in row.iter_mut() {
            if k.act == Act::Space {
                k.w += deficit;
                space_found = true;
                break;
            }
        }
        if !space_found {
            let extra = deficit / n;
            for k in row.iter_mut() {
                k.w += extra;
            }
        }
    }
}

/// Fit each row to the same physical width while retaining key proportions.
/// Invert key_px_w exactly, including its sub-unit gap rule.
fn fit_rows_to_width(rows: &mut [Vec<KDef>], width: f32) {
    let units_for = |px: f32| {
        if px <= UNIT {
            px / UNIT
        } else {
            (px + GAP) / (UNIT + GAP)
        }
    };
    for row in rows {
        if row.is_empty() {
            continue;
        }
        let gaps = (row.len() - 1) as f32 * GAP;
        let sum = row.iter().map(|key| key_px_w(key.w)).sum::<f32>();
        let factor = (width - gaps).max(1.0) / sum.max(1.0);
        for key in row.iter_mut() {
            key.w = units_for(key_px_w(key.w) * factor);
        }
        let correction = width - row_px(row);
        if let Some(last) = row.last_mut() {
            last.w = units_for(key_px_w(last.w) + correction);
        }
    }
}

pub fn build_layout(lang: Lang, layer: Layer) -> Vec<Vec<KDef>> {
    let mut rows = match (lang, layer) {
        (Lang::En, Layer::Abc) => {
            let hkl = platform::active_input_hkl();
            if hkl != 0 && !layout_is_arabic(hkl) {
                windows_abc(hkl)
            } else {
                en_abc()
            }
        }
        (Lang::Ar, Layer::Abc) => ar_abc(),
        (lang, Layer::Num) => num_layer(lang),
        (lang, Layer::Edit) => editing_layer(lang),
    };
    let target = layout_units(&rows);
    align_rows(&mut rows, target);
    fit_rows_to_width(&mut rows, crate::config::KB_BASE_W - PAD * 2.0);
    rows
}

/// Only the trailing word belongs to the prediction context.
pub fn trailing_word(text: &str) -> String {
    text.chars()
        .rev()
        .take_while(|c| c.is_alphabetic() || *c == '\'' || ('\u{064B}'..='\u{065F}').contains(c))
        .collect::<String>()
        .chars()
        .rev()
        .collect()
}

pub fn layout_units(rows: &[Vec<KDef>]) -> f32 {
    rows.iter()
        .map(|r| r.iter().map(|k| k.w).sum::<f32>())
        .fold(0.0, f32::max)
}

pub fn key_px_w(w: f32) -> f32 {
    w * UNIT + (w - 1.0).max(0.0) * GAP
}

pub fn row_px(row: &[KDef]) -> f32 {
    let n = row.len() as f32;
    row.iter().map(|k| key_px_w(k.w)).sum::<f32>() + (n - 1.0).max(0.0) * GAP
}

pub fn layout_px(rows: &[Vec<KDef>]) -> (f32, f32) {
    let w = rows.iter().map(|r| row_px(r)).fold(0.0, f32::max);
    let n = rows.len() as f32;
    let h = CHROME_H + TOOLBAR_H + 6.0 + n * KEY_H + (n - 1.0).max(0.0) * ROW_GAP + 6.0;
    (w, h)
}

#[cfg(test)]
pub fn widths(rows: &[Vec<KDef>]) -> Vec<f32> {
    rows.iter()
        .map(|r| r.iter().map(|k| k.w).sum::<f32>())
        .collect()
}

pub fn resolve_char(base: char, shifted: Option<char>, shift: bool, caps: bool) -> char {
    match shifted {
        Some(s) if base.is_ascii_alphabetic() => {
            if shift ^ caps {
                s
            } else {
                base
            }
        }
        Some(s) if shift => s,
        _ => base,
    }
}

pub fn shown_label(kd: &KDef, shift: bool, caps: bool) -> &'static str {
    match (kd.act, kd.shifted) {
        (Act::Char(c, Some(_)), Some(s)) if c.is_ascii_alphabetic() => {
            if shift ^ caps {
                s
            } else {
                kd.label
            }
        }
        (_, Some(s)) if shift => s,
        _ => kd.label,
    }
}

pub fn shown_alt(kd: &KDef, _shift: bool) -> Option<&'static str> {
    kd.alt
}

/// Map any Latin or Arabic character directly to its physical Windows virtual key.
/// This allows shortcuts (Ctrl+C, Ctrl+V, Ctrl+A, Ctrl+Z, etc.) to trigger native
/// system commands properly regardless of whether English or Arabic layout is active.
pub fn char_to_nav_key(c: char) -> Option<NavKey> {
    match c {
        'a' | 'A' | '\u{0634}' => Some(NavKey::A), // ش
        'b' | 'B' => Some(NavKey::B),              // لا
        'c' | 'C' | '\u{0624}' => Some(NavKey::C), // ؤ
        'd' | 'D' | '\u{064A}' => Some(NavKey::D), // ي
        'e' | 'E' | '\u{062B}' => Some(NavKey::E), // ث
        'f' | 'F' | '\u{0628}' => Some(NavKey::F), // ب
        'g' | 'G' | '\u{0644}' => Some(NavKey::G), // ل
        'h' | 'H' | '\u{0627}' => Some(NavKey::H), // ا
        'i' | 'I' | '\u{0647}' => Some(NavKey::I), // ه
        'j' | 'J' | '\u{062A}' => Some(NavKey::J), // ت
        'k' | 'K' | '\u{0646}' => Some(NavKey::K), // ن
        'l' | 'L' | '\u{0645}' => Some(NavKey::L), // م
        'm' | 'M' | '\u{0629}' => Some(NavKey::M), // ة
        'n' | 'N' | '\u{0649}' => Some(NavKey::N), // ى
        'o' | 'O' | '\u{062E}' => Some(NavKey::O), // خ
        'p' | 'P' | '\u{062D}' => Some(NavKey::P), // ح
        'q' | 'Q' | '\u{0636}' => Some(NavKey::Q), // ض
        'r' | 'R' | '\u{0642}' => Some(NavKey::R), // ق
        's' | 'S' | '\u{0633}' => Some(NavKey::S), // س
        't' | 'T' | '\u{0641}' => Some(NavKey::T), // ف
        'u' | 'U' | '\u{0639}' => Some(NavKey::U), // ع
        'v' | 'V' | '\u{0631}' => Some(NavKey::V), // ر
        'w' | 'W' | '\u{0635}' => Some(NavKey::W), // ص
        'x' | 'X' | '\u{0621}' => Some(NavKey::X), // ء
        'y' | 'Y' | '\u{063A}' => Some(NavKey::Y), // غ
        'z' | 'Z' | '\u{0626}' => Some(NavKey::Z), // ئ
        '0' => Some(NavKey::D0),
        '1' => Some(NavKey::D1),
        '2' => Some(NavKey::D2),
        '3' => Some(NavKey::D3),
        '4' => Some(NavKey::D4),
        '5' => Some(NavKey::D5),
        '6' => Some(NavKey::D6),
        '7' => Some(NavKey::D7),
        '8' => Some(NavKey::D8),
        '9' => Some(NavKey::D9),
        '`' | '~' | '\u{0630}' => Some(NavKey::Oemtilde), // ذ
        ';' | ':' | '\u{0643}' => Some(NavKey::OemSemicolon), // ك
        '\'' | '"' | '\u{0637}' => Some(NavKey::OemQuotes), // ط
        ',' | '<' | '\u{0648}' => Some(NavKey::OemComma), // و
        '.' | '>' | '\u{0632}' => Some(NavKey::OemPeriod), // ز
        '/' | '?' | '\u{0638}' => Some(NavKey::OemQuestion), // ظ
        '[' | '{' | '\u{062C}' => Some(NavKey::OemOpenBrackets), // ج
        ']' | '}' | '\u{062F}' => Some(NavKey::OemCloseBrackets), // د
        '\\' | '|' => Some(NavKey::OemPipe),
        '-' | '_' => Some(NavKey::OemMinus),
        '=' | '+' => Some(NavKey::OemPlus),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The primary layout of a locale has the locale id in both halves of
    /// the handle.
    const ARABIC_SAUDI: usize = 0x0401_0401;
    const ENGLISH_US: usize = 0x0409_0409;
    const HEBREW: usize = 0x040D_040D;

    #[link(name = "user32")]
    extern "system" {
        fn LoadKeyboardLayoutW(id: *const u16, flags: u32) -> usize;
        fn UnloadKeyboardLayout(hkl: usize) -> i32;
        fn GetKeyboardLayoutList(count: i32, list: *mut usize) -> i32;
    }

    /// Takes a layout this test loaded back out when it is dropped, even if
    /// the check fails.
    struct AddedLayout(usize);

    impl Drop for AddedLayout {
        fn drop(&mut self) {
            unsafe {
                UnloadKeyboardLayout(self.0);
            }
        }
    }

    /// Run `check` with the Arabic (Saudi Arabia) layout loaded.
    ///
    /// Windows only answers for a layout that is loaded. A developer's
    /// machine usually has Arabic ready, but a build machine may not, so
    /// the layout is asked for by name. If it was already there it is used
    /// as it is; if this test loaded it, it is taken away again, so running
    /// the tests does not change the computer's list of input languages.
    fn with_arabic_layout(check: impl FnOnce(usize)) {
        let count = unsafe { GetKeyboardLayoutList(0, std::ptr::null_mut()) };
        if count > 0 {
            let mut loaded = vec![0usize; count as usize];
            let filled = unsafe { GetKeyboardLayoutList(count, loaded.as_mut_ptr()) };
            if filled > 0 && loaded[..filled as usize].contains(&ARABIC_SAUDI) {
                check(ARABIC_SAUDI);
                return;
            }
        }

        let mut id: Vec<u16> = "00000401".encode_utf16().collect();
        id.push(0);
        let hkl = unsafe { LoadKeyboardLayoutW(id.as_ptr(), 0) };
        if hkl == 0 {
            eprintln!("the Arabic (Saudi Arabia) layout is not available here");
            return;
        }
        let _added = AddedLayout(hkl);
        check(hkl);
    }

    #[test]
    fn arabic_letters_are_told_apart_from_latin_ones() {
        assert!(is_arabic_letter('\u{0636}'), "ض is an Arabic letter");
        assert!(is_arabic_letter('\u{0623}'), "أ is an Arabic letter");
        assert!(!is_arabic_letter('q'));
        assert!(!is_arabic_letter('Q'));
        assert!(!is_arabic_letter('7'));
    }

    #[test]
    fn a_hebrew_letter_is_not_an_arabic_one() {
        // The Hebrew layout is right-to-left too, but it is not Arabic.
        assert!(!is_arabic_letter('\u{05E7}'), "ק is a Hebrew letter");
        assert!(!is_arabic_letter('\u{05D0}'), "א is a Hebrew letter");
        assert!(!is_arabic_letter('\u{05B0}'), "ְ is a Hebrew point");
    }

    #[test]
    fn an_arabic_layout_is_recognised_as_arabic() {
        // The old check read the low bits of the layout id, which are the
        // sublanguage: only Saudi Arabia has 1 there, so every other Arabic
        // variant was mistaken for a Latin one. The detection asks the
        // layout what it produces instead.
        with_arabic_layout(|hkl| {
            assert!(
                layout_is_arabic(hkl),
                "the Arabic (Saudi Arabia) layout must be recognised as Arabic"
            );
        });
        assert!(
            !layout_is_arabic(ENGLISH_US),
            "the English (United States) layout must not be taken for Arabic"
        );
        // Hebrew is right-to-left too, but it is not Arabic.
        assert!(
            !layout_is_arabic(HEBREW),
            "a right-to-left layout is not necessarily an Arabic one"
        );
        // A layout that is not there at all is not Arabic either.
        assert!(!layout_is_arabic(0));
    }
}
