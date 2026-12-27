//! Native settings window built with egui/eframe.
//!
//! Lets you edit every tunable (mouse speed/acceleration/wheel, stick dead
//! zones, trigger threshold, controller slot), toggle enable, view controller
//! status/battery, and view the full binding table. Save applies live to the
//! running engine and persists to disk.

#![cfg(feature = "gui")]

use crate::actions::{Action, DisplayMode, Modifier};
use crate::bindings::{Input, PadBindingDef};
use crate::config::Config;
use crate::engine::Engine;
use crate::keys::Key;
use crate::mouse::MouseButton;
use eframe::egui;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// Settings pages are kept separate from the application state, shared widgets,
// and native window lifecycle. Each page owns only its view and interactions.
mod blueprint;
mod catalog;
use blueprint::*;
mod widgets;
use catalog::*;
use widgets::*;
mod advance;
mod buttons;
mod controller;
mod dashboard;
mod general;
mod keyboard;
mod pointer;
mod profiles;

/// Helper to reshape Arabic text so egui renders cursive Arabic correctly from right to left.
fn ar(text: &str) -> String {
    crate::arabic::reshape_ar(text)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum GuiLang {
    #[default]
    En,
    Ar,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ControllerStyle {
    Xbox,
    PlayStation,
    SwitchPro,
}

impl ControllerStyle {
    fn from_live(live: &Live) -> Self {
        let lower = live.name.to_ascii_lowercase();
        if lower.contains("playstation")
            || lower.contains("dualsense")
            || lower.contains("dualshock")
            || lower.contains("sony")
        {
            Self::PlayStation
        } else if lower.contains("switch") || lower.contains("nintendo") {
            Self::SwitchPro
        } else {
            Self::Xbox
        }
    }
}

/// Localized string helper: returns `en` when in English mode, or reshaped `ar_str` when in Arabic mode.
fn t(en: &str, ar_str: &str, lang: GuiLang) -> String {
    match lang {
        GuiLang::En => en.to_string(),
        GuiLang::Ar => ar(ar_str),
    }
}

/// Localized string helper for longer paragraphs that wrap across lines.
/// Wraps Arabic text in logical order before reshaping and BiDi reordering each line.
fn t_wrapped(en: &str, ar_str: &str, lang: GuiLang, max_chars: usize) -> String {
    match lang {
        GuiLang::En => en.to_string(),
        GuiLang::Ar => crate::arabic::reshape_ar_wrapped(ar_str, max_chars),
    }
}

/// Keep settings changed by the background process while this window was open.
/// A whole binding array is one edit; nested settings objects merge by field.
fn merge_edits(
    baseline: &serde_json::Value,
    edited: &serde_json::Value,
    current: &serde_json::Value,
) -> serde_json::Value {
    if edited == baseline {
        return current.clone();
    }
    match (baseline, edited, current) {
        (
            serde_json::Value::Object(before),
            serde_json::Value::Object(changes),
            serde_json::Value::Object(latest),
        ) => {
            let mut result = latest.clone();
            for (key, value) in changes {
                let old = before.get(key).unwrap_or(&serde_json::Value::Null);
                let now = latest.get(key).unwrap_or(&serde_json::Value::Null);
                result.insert(key.clone(), merge_edits(old, value, now));
            }
            for (key, old_val) in before {
                if !changes.contains_key(key) && latest.get(key) == Some(old_val) {
                    result.remove(key);
                }
            }
            serde_json::Value::Object(result)
        }
        _ => edited.clone(),
    }
}

fn centered_container(ui: &mut egui::Ui, max_width: f32, add_contents: impl FnOnce(&mut egui::Ui)) {
    let avail = ui.available_width();
    let width = avail.min(max_width);
    let pad = ((avail - width) * 0.5).max(0.0);
    ui.horizontal_top(|ui| {
        if pad > 0.0 {
            ui.add_space(pad);
        }
        ui.vertical(|ui| {
            ui.set_width(width);
            add_contents(ui);
        });
    });
}

fn stick_preview(ui: &mut egui::Ui, title: &str, x: i16, y: i16, dead_zone: u16, lang: GuiLang) {
    ui.vertical(|ui| {
        ui.set_min_width(170.0);
        ui.label(egui::RichText::new(title).strong());
        let size = egui::vec2(132.0, 132.0);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let center = rect.center();
        let radius = 58.0;
        let painter = ui.painter_at(rect);
        painter.circle_filled(center, radius, egui::Color32::from_rgb(24, 31, 42));
        painter.circle_stroke(
            center,
            radius,
            egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(95, 111, 130)),
        );
        let threshold = radius * (dead_zone as f32 / 32767.0);
        if threshold > 1.0 {
            painter.circle_stroke(
                center,
                threshold,
                egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(225, 169, 78)),
            );
        }
        painter.line_segment(
            [
                egui::pos2(center.x - radius, center.y),
                egui::pos2(center.x + radius, center.y),
            ],
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(55, 68, 82)),
        );
        painter.line_segment(
            [
                egui::pos2(center.x, center.y - radius),
                egui::pos2(center.x, center.y + radius),
            ],
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(55, 68, 82)),
        );
        let nx = (x as f32 / 32767.0).clamp(-1.0, 1.0);
        let ny = (y as f32 / 32767.0).clamp(-1.0, 1.0);
        let dot = center + egui::vec2(nx * radius, -ny * radius);
        let deflection = ((x as f32).hypot(y as f32) / 32767.0 * 100.0).clamp(0.0, 100.0);
        let in_dead_zone = ((x as f32).hypot(y as f32)) < dead_zone as f32;
        let color = if in_dead_zone {
            egui::Color32::from_rgb(225, 169, 78)
        } else {
            egui::Color32::from_rgb(91, 217, 167)
        };
        painter.circle_filled(dot, 6.0, color);
        ui.label(if in_dead_zone {
            format!(
                "{deflection:.0}% · {}",
                t("Inside dead zone", "داخل منطقة الخمول", lang)
            )
        } else {
            format!(
                "{deflection:.0}% · {}",
                t("Active input", "إدخال نشط", lang)
            )
        });
    });
}

fn format_input(input: Input, lang: GuiLang) -> String {
    match lang {
        GuiLang::En => match input {
            Input::A => "A".into(),
            Input::B => "B".into(),
            Input::X => "X".into(),
            Input::Y => "Y".into(),
            Input::DPadUp => "D-Pad Up".into(),
            Input::DPadDown => "D-Pad Down".into(),
            Input::DPadLeft => "D-Pad Left".into(),
            Input::DPadRight => "D-Pad Right".into(),
            Input::LeftShoulder => "LB (Left Bumper)".into(),
            Input::RightShoulder => "RB (Right Bumper)".into(),
            Input::LeftTrigger => "LT (Left Trigger)".into(),
            Input::RightTrigger => "RT (Right Trigger)".into(),
            Input::LeftThumb => "L3 (Left Stick Click)".into(),
            Input::RightThumb => "R3 (Right Stick Click)".into(),
            Input::LeftStick => "Left Stick".into(),
            Input::RightStick => "Right Stick".into(),
            Input::Start => "Start".into(),
            Input::Back => "Back".into(),
            Input::Guide => "Guide (Xbox)".into(),
        },
        GuiLang::Ar => match input {
            Input::A => "A".into(),
            Input::B => "B".into(),
            Input::X => "X".into(),
            Input::Y => "Y".into(),
            Input::DPadUp => ar("سهم لأعلى (D-Pad)"),
            Input::DPadDown => ar("سهم لأسفل (D-Pad)"),
            Input::DPadLeft => ar("سهم يسار (D-Pad)"),
            Input::DPadRight => ar("سهم يمين (D-Pad)"),
            Input::LeftShoulder => ar("زر الكتف الأيسر (LB)"),
            Input::RightShoulder => ar("زر الكتف الأيمن (RB)"),
            Input::LeftTrigger => ar("الزناد الأيسر (LT)"),
            Input::RightTrigger => ar("الزناد الأيمن (RT)"),
            Input::LeftThumb => ar("ضغط العصا اليسرى (L3)"),
            Input::RightThumb => ar("ضغط العصا اليمنى (R3)"),
            Input::LeftStick => ar("عصا التحكم اليسرى"),
            Input::RightStick => ar("عصا التحكم اليمنى"),
            Input::Start => ar("زر Start"),
            Input::Back => ar("زر Back (الوظائف)"),
            Input::Guide => ar("زر Guide (Xbox)"),
        },
    }
}

/// Short button name for "X + Y" labels ("Back", "LB", "L3").
///
/// The labels in the second-layer card and in the conflict warnings are built
/// from these instead of the long `format_input` names, so they stay readable
/// inside a row.
fn input_short(input: Input) -> &'static str {
    match input {
        Input::A => "A",
        Input::B => "B",
        Input::X => "X",
        Input::Y => "Y",
        Input::DPadUp => "D-Pad Up",
        Input::DPadDown => "D-Pad Down",
        Input::DPadLeft => "D-Pad Left",
        Input::DPadRight => "D-Pad Right",
        Input::LeftShoulder => "LB",
        Input::RightShoulder => "RB",
        Input::LeftTrigger => "LT",
        Input::RightTrigger => "RT",
        Input::LeftThumb => "L3",
        Input::RightThumb => "R3",
        Input::LeftStick => "Left Stick",
        Input::RightStick => "Right Stick",
        Input::Start => "Start",
        Input::Back => "Back",
        Input::Guide => "Guide",
    }
}

/// The button that holds the second layer.
///
/// `Modifier::Back` names the layer, not its key: whichever button is bound to
/// `Action::Modifier` produces it. The labels follow the bindings so moving the
/// modifier to another button does not leave the window saying "Back + …" for
/// a chord that is now on L3.
fn modifier_input(bindings: &[PadBindingDef]) -> Input {
    bindings
        .iter()
        .find(|b| b.modifier.is_none() && matches!(b.action, Action::Modifier(_)))
        .map(|b| b.input)
        .unwrap_or(Input::Back)
}

fn modifier_prefix(bindings: &[PadBindingDef]) -> String {
    format!("{} + ", input_short(modifier_input(bindings)))
}

/// Raw stick units (0..32767) as a percentage of full deflection.
///
/// Dead zones and shaping thresholds are stored in XInput units, which mean
/// nothing in a settings window; a percentage of the stick's travel does.
fn stick_pct(value: f64) -> String {
    format!("{:.0}%", value / 327.67)
}

/// Raw trigger units (0..255) as a percentage of the trigger's travel.
fn trigger_pct(value: f64) -> String {
    format!("{:.0}%", value / 2.55)
}

/// Do two actions mean the same shortcut? Auto-repeat is a detail of a key
/// binding, not a different action, so it does not change the label.
fn same_shortcut(a: &Action, b: &Action) -> bool {
    match (a, b) {
        (Action::Key { key: x, .. }, Action::Key { key: y, .. }) => x == y,
        _ => a == b,
    }
}

/// Short, readable key names for labels such as "Ctrl+Shift+T".
fn key_name(k: Key) -> String {
    match k {
        Key::LControl | Key::RControl => "Ctrl".into(),
        Key::LShift | Key::RShift => "Shift".into(),
        Key::LMenu | Key::RMenu => "Alt".into(),
        Key::LWin | Key::RWin => "Win".into(),
        Key::OemPlus => "=".into(),
        Key::OemMinus => "-".into(),
        Key::OemPeriod => ".".into(),
        Key::OemComma => ",".into(),
        other => {
            let name = format!("{other:?}");
            match name.strip_prefix('D') {
                Some(digit) if digit.len() == 1 && digit.chars().all(|c| c.is_ascii_digit()) => {
                    digit.to_string()
                }
                _ => name,
            }
        }
    }
}

fn format_action(action: &Action, lang: GuiLang) -> String {
    if let Some((_, en, ar_str, _)) = action_catalog()
        .iter()
        .find(|(_, _, _, a)| same_shortcut(a, action))
    {
        return t(en, ar_str, lang);
    }
    match action {
        Action::MouseMove { inverted: false } => t("Mouse Pointer", "تحريك مؤشر الفأرة", lang),
        Action::MouseMove { inverted: true } => t(
            "Mouse Pointer (Inverted Y)",
            "تحريك المؤشر (محور Y معكوس)",
            lang,
        ),
        Action::MouseScroll { flip_y: false } => t("Scroll Wheel", "التمرير بالبكرة", lang),
        Action::MouseScroll { flip_y: true } => {
            t("Scroll Wheel (Inverted Y)", "التمرير معكوس عمودياً", lang)
        }
        Action::WindowDrag => t("Window: Drag & Move", "تحريك وسحب النافذة", lang),
        Action::WindowResize => t("Window: Resize", "تغيير حجم النافذة", lang),
        Action::Modifier(Modifier::Back) => {
            t("Hold Modifier (Back)", "زر الوظائف الإضافية (Back)", lang)
        }
        Action::Key { key, .. } => format!("{}: {}", t("Key", "زر", lang), key_name(*key)),
        Action::Combo(keys) => keys
            .iter()
            .map(|k| key_name(*k))
            .collect::<Vec<_>>()
            .join("+"),
        Action::ActivateProfile(n) => {
            format!("{}: {n}", t("Activate Profile", "تفعيل بروفايل", lang))
        }
        Action::Excluded(s) => format!("Excluded ({s})"),
        other => format!("{other:?}"),
    }
}

/// What a stick can do. Swapping these is how a left-handed user moves the
/// pointer to the right stick.
fn stick_actions(lang: GuiLang) -> Vec<(String, Action)> {
    vec![
        (
            t("Mouse Pointer", "تحريك مؤشر الفأرة", lang),
            Action::MouseMove { inverted: false },
        ),
        (
            t("Scroll Wheel", "التمرير بالبكرة", lang),
            Action::MouseScroll { flip_y: false },
        ),
        (
            t("Window: Drag & Move", "تحريك وسحب النافذة", lang),
            Action::WindowDrag,
        ),
        (
            t("Window: Resize", "تغيير حجم النافذة", lang),
            Action::WindowResize,
        ),
        (t("Disabled", "معطل", lang), Action::DoNothing),
    ]
}

fn action_picker(ui: &mut egui::Ui, id: impl std::hash::Hash, current: &mut Action, lang: GuiLang) {
    let current_label = format_action(current, lang);
    let catalog = action_catalog();
    egui::ComboBox::from_id_salt(id)
        .selected_text(current_label)
        .width(300.0)
        .height(420.0)
        .show_ui(ui, |ui| {
            for group in ActionGroup::ALL {
                ui.label(
                    egui::RichText::new(group.title(lang))
                        .strong()
                        .color(egui::Color32::from_rgb(255, 180, 80)),
                );
                for (_, en, ar_str, act) in catalog.iter().filter(|(g, ..)| *g == group) {
                    let is_sel = same_shortcut(current, act);
                    if ui.selectable_label(is_sel, t(en, ar_str, lang)).clicked() {
                        *current = act.clone();
                    }
                }
                ui.separator();
            }
        });
}

fn stick_picker(ui: &mut egui::Ui, id: impl std::hash::Hash, current: &mut Action, lang: GuiLang) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(format_action(current, lang))
        .width(300.0)
        .show_ui(ui, |ui| {
            for (label, act) in stick_actions(lang) {
                let is_sel = std::mem::discriminant(current) == std::mem::discriminant(&act);
                if ui.selectable_label(is_sel, label).clicked() && !is_sel {
                    *current = act;
                }
            }
        });
}

static SETTINGS_OPEN: AtomicBool = AtomicBool::new(false);

// ---------------------------------------------------------------------------
// Visual system: one palette shared with the on-screen keyboard.
// ---------------------------------------------------------------------------

const C_ACCENT: egui::Color32 = egui::Color32::from_rgb(255, 170, 0);
const C_ON_ACCENT: egui::Color32 = egui::Color32::from_rgb(20, 20, 22);
const C_BG: egui::Color32 = egui::Color32::from_rgb(16, 17, 21);
const C_SIDEBAR: egui::Color32 = egui::Color32::from_rgb(21, 22, 27);
const C_CARD: egui::Color32 = egui::Color32::from_rgb(28, 30, 36);
const C_CARD_BORDER: egui::Color32 = egui::Color32::from_rgb(44, 47, 56);
const C_TEXT: egui::Color32 = egui::Color32::from_rgb(236, 238, 243);
const C_DIM: egui::Color32 = egui::Color32::from_rgb(150, 156, 168);
const C_GOOD: egui::Color32 = egui::Color32::from_rgb(46, 204, 113);
const C_WARN: egui::Color32 = egui::Color32::from_rgb(243, 156, 18);
const C_BAD: egui::Color32 = egui::Color32::from_rgb(231, 76, 60);
const C_INFO: egui::Color32 = egui::Color32::from_rgb(52, 152, 219);
/// Accent for the LB + RB window layer.
const C_WINDOW: egui::Color32 = egui::Color32::from_rgb(168, 85, 247);

fn apply_theme(ctx: &egui::Context) {
    let mut style = (*ctx.global_style()).clone();
    use egui::{FontFamily, FontId, TextStyle};
    style.text_styles = [
        (
            TextStyle::Heading,
            FontId::new(22.0, FontFamily::Proportional),
        ),
        (TextStyle::Body, FontId::new(15.0, FontFamily::Proportional)),
        (
            TextStyle::Button,
            FontId::new(15.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Small,
            FontId::new(12.5, FontFamily::Proportional),
        ),
        (
            TextStyle::Monospace,
            FontId::new(14.0, FontFamily::Monospace),
        ),
    ]
    .into();
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(14.0, 7.0);
    style.spacing.interact_size.y = 32.0;
    style.spacing.slider_width = 230.0;
    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.panel_fill = C_BG;
    v.window_fill = C_CARD;
    v.extreme_bg_color = egui::Color32::from_rgb(12, 13, 16);
    v.faint_bg_color = egui::Color32::from_rgb(34, 36, 43);
    v.override_text_color = Some(C_TEXT);
    v.selection.bg_fill = egui::Color32::from_rgb(120, 82, 0);
    v.selection.stroke = egui::Stroke::new(1.0_f32, C_ACCENT);
    v.hyperlink_color = C_ACCENT;
    v.window_corner_radius = egui::CornerRadius::same(12);
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = egui::CornerRadius::same(8);
    }
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, C_CARD_BORDER);
    v.widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(40, 43, 51);
    v.widgets.inactive.bg_fill = egui::Color32::from_rgb(40, 43, 51);
    v.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(52, 56, 66);
    v.widgets.hovered.bg_fill = egui::Color32::from_rgb(52, 56, 66);
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, C_ACCENT);
    v.widgets.active.weak_bg_fill = egui::Color32::from_rgb(70, 52, 10);
    v.widgets.active.bg_fill = C_ACCENT;
    ctx.set_global_style(style);
}

/// Resolve the saved language setting ("auto", "en", "ar").
fn resolve_lang(setting: &str) -> GuiLang {
    if setting.eq_ignore_ascii_case("ar") {
        GuiLang::Ar
    } else if setting.eq_ignore_ascii_case("en") {
        GuiLang::En
    } else if crate::win32::user_ui_primary_language() == 0x01 {
        GuiLang::Ar
    } else {
        GuiLang::En
    }
}

/// A rounded card with a title and an optional one-line description.
fn card(
    ui: &mut egui::Ui,
    lang: GuiLang,
    title: &str,
    subtitle: &str,
    add: impl FnOnce(&mut egui::Ui),
) {
    egui::Frame::NONE
        .fill(C_CARD)
        .stroke(egui::Stroke::new(1.0_f32, C_CARD_BORDER))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let align = if lang == GuiLang::Ar {
                egui::Align::Max
            } else {
                egui::Align::Min
            };
            ui.with_layout(egui::Layout::top_down(align), |ui| {
                ui.label(egui::RichText::new(title).size(17.0).strong());
                if !subtitle.is_empty() {
                    ui.label(egui::RichText::new(subtitle).color(C_DIM).small());
                }
                ui.add_space(6.0);
                add(ui);
            });
        });
    ui.add_space(10.0);
}

/// One setting: label (and help text) on the reading side, control on the other.
fn row(
    ui: &mut egui::Ui,
    lang: GuiLang,
    label: &str,
    help: &str,
    control: impl FnOnce(&mut egui::Ui),
) {
    let rtl = lang == GuiLang::Ar;
    let (outer, inner, text_align) = if rtl {
        (
            egui::Layout::right_to_left(egui::Align::Center),
            egui::Layout::left_to_right(egui::Align::Center),
            egui::Align::Max,
        )
    } else {
        (
            egui::Layout::left_to_right(egui::Align::Center),
            egui::Layout::right_to_left(egui::Align::Center),
            egui::Align::Min,
        )
    };
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 0.0), outer, |ui| {
        ui.with_layout(egui::Layout::top_down(text_align), |ui| {
            ui.set_max_width((ui.available_width() * 0.55).max(180.0));
            ui.label(label);
            if !help.is_empty() {
                ui.label(egui::RichText::new(help).color(C_DIM).small());
            }
        });
        ui.with_layout(inner, control);
    });
    ui.add_space(2.0);
}

/// iOS-style switch; returns the response so callers can react to changes.
fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let size = egui::vec2(44.0, 24.0);
    let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let t = ui.ctx().animate_bool(response.id, *on);
    let track = if *on {
        C_ACCENT
    } else {
        egui::Color32::from_rgb(64, 68, 80)
    };
    let p = ui.painter();
    p.rect_filled(rect, rect.height() / 2.0, track);
    let x = egui::lerp(rect.left() + 12.0..=rect.right() - 12.0, t);
    p.circle_filled(egui::pos2(x, rect.center().y), 9.0, egui::Color32::WHITE);
    if response.hovered() {
        p.rect_stroke(
            rect,
            rect.height() / 2.0,
            egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(60)),
            egui::StrokeKind::Inside,
        );
    }
    response
}

/// Small coloured badge.
fn pill(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    egui::Frame::NONE
        .fill(color.gamma_multiply(0.22))
        .stroke(egui::Stroke::new(1.0_f32, color.gamma_multiply(0.7)))
        .corner_radius(egui::CornerRadius::same(20))
        .inner_margin(egui::Margin::symmetric(10, 3))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).color(color).small().strong());
        });
}

fn accent_button(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text.into()).color(C_ON_ACCENT).strong()).fill(C_ACCENT)
}

fn battery_text(level: u8, lang: GuiLang) -> String {
    match level {
        0 => t("Empty", "فارغة", lang),
        1 => t("Low", "منخفضة", lang),
        2 => t("Medium", "متوسطة", lang),
        _ => t("Full", "ممتلئة", lang),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum SettingsPage {
    Tutorial,
    Buttons,
    Pointer,
    AltSnap,
    Controller,
    Keyboard,
    Profiles,
    General,
    Advance,
}

impl SettingsPage {
    const ALL: [SettingsPage; 9] = [
        SettingsPage::Tutorial,
        SettingsPage::Buttons,
        SettingsPage::Pointer,
        SettingsPage::AltSnap,
        SettingsPage::Controller,
        SettingsPage::Keyboard,
        SettingsPage::Profiles,
        SettingsPage::General,
        SettingsPage::Advance,
    ];

    fn icon(self) -> &'static str {
        match self {
            SettingsPage::Tutorial => "🎓",
            SettingsPage::Buttons => "🔘",
            SettingsPage::Pointer => "🖱",
            SettingsPage::AltSnap => "🗖",
            SettingsPage::Controller => "🎮",
            SettingsPage::Keyboard => "⌨",
            SettingsPage::Profiles => "🗂",
            SettingsPage::General => "⚙",
            SettingsPage::Advance => "🛠",
        }
    }

    fn title(self, lang: GuiLang) -> String {
        let (en, ar_str) = match self {
            SettingsPage::Pointer => ("Pointer", "المؤشر"),
            SettingsPage::AltSnap => ("Windows", "النوافذ"),
            SettingsPage::Controller => ("Controller", "يد التحكم"),
            SettingsPage::Keyboard => ("Keyboard", "الكيبورد"),
            SettingsPage::Buttons => ("Buttons", "الأزرار"),
            SettingsPage::Profiles => ("Profiles", "البروفايلات"),
            SettingsPage::General => ("General", "عام"),
            SettingsPage::Advance => ("Advance", "متقدم"),
            SettingsPage::Tutorial => ("Getting started", "البداية السريعة"),
        };
        t(en, ar_str, lang)
    }

    fn subtitle(self, lang: GuiLang) -> String {
        let (en, ar_str) = match self {
            SettingsPage::Pointer => ("Speed, precision and scrolling", "السرعة والدقة والتمرير"),
            SettingsPage::AltSnap => (
                "Window dragging, edge snapping, resizing and controls",
                "سحب النوافذ ومحاذاة الحواف وتغيير الحجم والتحكم",
            ),
            SettingsPage::Controller => (
                "Live input, calibration, dead zones and vibration",
                "الإدخال المباشر والمعايرة ومناطق الخمول والاهتزاز",
            ),
            SettingsPage::Keyboard => (
                "On-screen keyboard placement and typing",
                "مكان الكيبورد على الشاشة والكتابة",
            ),
            SettingsPage::Buttons => ("What every button and stick does", "وظيفة كل زر وعصا"),
            SettingsPage::Profiles => (
                "Button sets per app, switched automatically",
                "مجموعات أزرار لكل برنامج، تتبدل تلقائياً",
            ),
            SettingsPage::General => (
                "Language, startup, fullscreen and privacy",
                "اللغة والتشغيل وملء الشاشة والخصوصية",
            ),
            SettingsPage::Advance => (
                "Fine-tuning, power-user options and maintenance",
                "ضبط دقيق وخيارات متقدمة وصيانة",
            ),
            SettingsPage::Tutorial => (
                "Learn the basics in a minute, with your controller",
                "تعلّم الأساسيات في دقيقة بيد التحكم",
            ),
        };
        t(en, ar_str, lang)
    }
}

/// What the background app reports this frame (or the local view of it).
struct Live {
    connected: bool,
    enabled: bool,
    battery: Option<u8>,
    wired: bool,
    pad: Option<crate::win32::XINPUT_GAMEPAD>,
    /// The controller in use, e.g. "PlayStation 5 (DualSense)".
    name: String,
    profile: String,
    mode: Option<crate::runtime_status::RuntimeMode>,
    slot: u32,
}

/// A confirmation the user must answer before something destructive happens.
#[derive(Clone, Debug, PartialEq)]
enum Confirm {
    DeleteProfile(PathBuf),
    RestoreDefaults,
    ForgetWords,
    CloseUnsaved,
}

/// Order in which buttons are listed on the Buttons page.
const INPUT_ORDER: [Input; 17] = [
    Input::A,
    Input::B,
    Input::X,
    Input::Y,
    Input::LeftShoulder,
    Input::RightShoulder,
    Input::LeftTrigger,
    Input::RightTrigger,
    Input::LeftThumb,
    Input::RightThumb,
    Input::DPadUp,
    Input::DPadDown,
    Input::DPadLeft,
    Input::DPadRight,
    Input::Start,
    Input::Back,
    Input::Guide,
];

/// The three physical layers the Buttons page can show.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum ButtonsLayerTab {
    /// Every button with no modifier held.
    #[default]
    Base,
    /// The shortcut layer reached by holding the modifier button.
    SecondLayer,
    /// The LB + RB window-control layer.
    WindowMode,
}

impl ButtonsLayerTab {
    const ALL: [ButtonsLayerTab; 3] = [
        ButtonsLayerTab::Base,
        ButtonsLayerTab::SecondLayer,
        ButtonsLayerTab::WindowMode,
    ];

    fn title(self, lang: GuiLang, modifier_name: &str) -> String {
        match self {
            ButtonsLayerTab::Base => t("Desktop Mode", "وضع سطح المكتب", lang),
            ButtonsLayerTab::SecondLayer => t(
                &format!("Second Layer (Hold {modifier_name})"),
                &format!("الوظائف الإضافية (مع {modifier_name})"),
                lang,
            ),
            ButtonsLayerTab::WindowMode => {
                t("Window Mode (Hold LB + RB)", "وضع النوافذ (LB + RB)", lang)
            }
        }
    }

    fn accent(self) -> egui::Color32 {
        match self {
            ButtonsLayerTab::Base => C_ACCENT,
            ButtonsLayerTab::SecondLayer => C_INFO,
            ButtonsLayerTab::WindowMode => C_WINDOW,
        }
    }
}

/// Blueprint is the spatial controller view; CompactList is the classic table.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum ButtonsViewMode {
    #[default]
    Blueprint,
    CompactList,
}

struct SettingsApp {
    engine: Arc<Mutex<Engine>>,
    config_path: PathBuf,
    working: Config,
    baseline: Config,
    status: String,
    status_error: bool,
    active_profile: String,
    #[cfg(test)]
    nav_test_rects: Vec<(SettingsPage, egui::Rect)>,
    profiles_dir: PathBuf,
    profile_list: Vec<crate::profiles::ProfileEntry>,
    new_profile_name: String,
    new_profile_processes: String,
    hotkey_text: String,
    hotkey_error: bool,
    page: SettingsPage,
    calibration: Option<(Instant, crate::calibration::RestCalibration)>,
    calibration_result: Option<(u32, [u16; 2])>,
    runtime_status: Option<crate::runtime_status::RuntimeStatus>,
    last_status_check: Instant,
    last_status_seen: Instant,
    lang: GuiLang,
    frame_count: u32,
    confirm: Option<Confirm>,
    exception_input: String,
    amgp_candidates: Vec<PathBuf>,
    learned_words: usize,
    add_back_input: Option<Input>,
    allow_close: bool,
    /// Which tutorial steps the user has completed on the controller.
    tutorial: [bool; TUTORIAL_STEPS],
    /// Running button-mapping wizard and the joystick it watches.
    wizard: Option<(u32, crate::gamepads::MapWizard)>,
    /// Non-XInput controllers found by the last "find controllers" click.
    other_pads: Vec<crate::gamepads::Device>,
    last_pad_poll: Instant,
    last_preview: Option<(crate::win32::XINPUT_GAMEPAD, String)>,
    /// Which physical layer the Buttons page is showing.
    buttons_layer_tab: ButtonsLayerTab,
    /// Spatial blueprint (default) or the classic compact table.
    buttons_view_mode: ButtonsViewMode,
    /// The input whose Action Studio is open, with its active modifier layer.
    editing_binding: Option<(Input, Option<Modifier>)>,
    /// Live filter inside the Action Studio.
    action_search: String,
    /// Live filter inside the Advance page.
    advance_search: String,
    /// `None` means "All"; otherwise only this action group is listed.
    action_group_filter: Option<ActionGroup>,
    /// Whether the press-to-bind recorder is listening for a keyboard chord.
    binding_recording: bool,
    /// Repeat flag used by the recorder and the "Repeat while held" checkbox.
    binding_record_repeat: bool,
}

impl SettingsApp {
    fn new(engine: Arc<Mutex<Engine>>, config_path: PathBuf, page: Option<&str>) -> Self {
        let working = engine
            .lock()
            .map(|e| e.config().clone())
            .unwrap_or_default();
        let dir = crate::config::profiles_dir();
        if let Err(error) = crate::profiles::migrate_reserved_names(&dir) {
            crate::platform::log_debug(&format!("[profiles] migration deferred: {error}"));
        }
        let list = crate::profiles::list(&dir);
        let active_profile = if working.active_profile.is_empty() {
            crate::profiles::DEFAULT_NAME.to_string()
        } else {
            working.active_profile.clone()
        };
        let lang = resolve_lang(&working.gui_language);
        let learned_words =
            crate::predict::learned_count(&crate::predict::memory_path_for(&config_path));
        // `--page keyboard` opens a page directly (screenshots, docs).
        let page = page
            .and_then(|want| {
                SettingsPage::ALL
                    .into_iter()
                    .find(|p| format!("{p:?}").eq_ignore_ascii_case(want.trim()))
            })
            .unwrap_or(SettingsPage::Tutorial);
        SettingsApp {
            engine,
            hotkey_text: working.toggle_hotkey.clone(),
            baseline: working.clone(),
            working,
            config_path,
            status: String::new(),
            status_error: false,
            active_profile,
            #[cfg(test)]
            nav_test_rects: Vec::new(),
            profiles_dir: dir,
            profile_list: list,
            new_profile_name: String::new(),
            new_profile_processes: String::new(),
            hotkey_error: false,
            page,
            calibration: None,
            calibration_result: None,
            runtime_status: None,
            last_status_check: Instant::now() - Duration::from_secs(1),
            last_status_seen: Instant::now() - Duration::from_secs(10),
            lang,
            frame_count: 0,
            confirm: None,
            exception_input: String::new(),
            amgp_candidates: Vec::new(),
            learned_words,
            add_back_input: None,
            allow_close: false,
            tutorial: [false; TUTORIAL_STEPS],
            wizard: None,
            other_pads: crate::gamepads::list_models(),
            last_pad_poll: Instant::now() - Duration::from_secs(1),
            last_preview: None,
            buttons_layer_tab: ButtonsLayerTab::Base,
            buttons_view_mode: ButtonsViewMode::Blueprint,
            editing_binding: None,
            action_search: String::new(),
            advance_search: String::new(),
            action_group_filter: None,
            binding_recording: false,
            binding_record_repeat: false,
        }
    }

    fn tr(&self, en: &str, ar_str: &str) -> String {
        t(en, ar_str, self.lang)
    }

    fn say(&mut self, en: &str, ar_str: &str) {
        self.status = t(en, ar_str, self.lang);
        self.status_error = false;
    }

    fn fail(&mut self, en: &str, ar_str: &str, error: impl std::fmt::Display) {
        self.status = format!("{}: {error}", t(en, ar_str, self.lang));
        self.status_error = true;
    }

    /// Whether the settings on screen differ from the ones on disk.
    ///
    /// The two configurations are compared directly. Building a JSON tree
    /// out of both of them, as this used to, happened on every frame of the
    /// window.
    fn is_dirty(&self) -> bool {
        self.working != self.baseline
    }

    fn refresh_profiles(&mut self) {
        if let Err(error) = crate::profiles::migrate_reserved_names(&self.profiles_dir) {
            self.fail(
                "Could not migrate profile name",
                "تعذر نقل اسم البروفايل المحجوز",
                error,
            );
        }
        self.profile_list = crate::profiles::list(&self.profiles_dir);
    }

    /// Apply one change straight to config.json (merged with whatever the
    /// background app wrote) without saving the rest of the pending edits.
    fn persist_now(&mut self, edit: impl Fn(&mut Config)) -> Result<(), String> {
        let mut latest = if self.config_path.exists() {
            Config::try_load(&self.config_path)?
        } else {
            Config::default()
        };
        edit(&mut latest);
        latest.save(&self.config_path).map_err(|e| e.to_string())?;
        edit(&mut self.working);
        edit(&mut self.baseline);
        if let Ok(mut engine) = self.engine.lock() {
            engine.apply_config(latest);
        }
        Ok(())
    }

    fn toggle_desktop_control(&mut self, enabled: bool) {
        match self.persist_now(|c| {
            c.enabled = enabled;
            c.enabled_revision = c.enabled_revision.wrapping_add(1);
        }) {
            Ok(()) => {
                if let Some(snapshot) = self.runtime_status.as_mut() {
                    snapshot.enabled = enabled;
                    snapshot.mode = crate::runtime_status::RuntimeMode::from_state(
                        snapshot.connected,
                        enabled,
                        snapshot.mode == crate::runtime_status::RuntimeMode::PausedFullscreen,
                    );
                }
                if enabled {
                    self.say("Desktop control turned on", "تم تشغيل التحكم المكتبي");
                } else {
                    self.say("Desktop control turned off", "تم إيقاف التحكم المكتبي");
                }
            }
            Err(error) => self.fail(
                "Could not change desktop control",
                "فشل تغيير حالة التحكم المكتبي",
                error,
            ),
        }
    }

    fn set_language(&mut self, setting: &str) {
        let setting = setting.to_string();
        let result = self.persist_now(|c| c.gui_language = setting.clone());
        self.lang = resolve_lang(&setting);
        if let Err(error) = result {
            self.fail("Could not save the language", "تعذر حفظ اللغة", error);
        }
    }

    fn set_autostart(&mut self, enable: bool) {
        // The elevated background engine owns the logon task: creating or
        // removing it needs administrator rights, and this window runs without
        // them. Saving the flag is enough because the engine watches the file.
        match self.persist_now(|c| c.autostart = enable) {
            Ok(()) if enable => self.say("Starts with Windows", "سيعمل مع بدء تشغيل ويندوز"),
            Ok(()) => self.say("No longer starts with Windows", "لن يعمل تلقائياً مع ويندوز"),
            Err(error) => self.fail("Autostart error", "خطأ في التشغيل التلقائي", error),
        }
    }

    /// Persist the working config and push it into the running engine.
    fn commit(&mut self) -> bool {
        if self.hotkey_error {
            self.fail(
                "Invalid toggle shortcut",
                "اختصار تشغيل/إيقاف غير صالح",
                "Use a chord with Ctrl, Alt, Shift, or Win (such as Ctrl+Alt+F8), or clear it / استخدم تركيبة تتضمن Ctrl أو Alt أو Shift أو Win (مثل Ctrl+Alt+F8)، أو امسحه لإيقافه",
            );
            return false;
        }
        let latest = if self.config_path.exists() {
            match Config::try_load(&self.config_path) {
                Ok(config) => config,
                Err(error) => {
                    self.fail("Save stopped", "توقف الحفظ", error);
                    return false;
                }
            }
        } else {
            Config::default()
        };
        // Bindings belong to the profile that was being edited, not to a
        // different profile selected by another writer while this window was open.
        if self.working.bindings != self.baseline.bindings
            && (latest.active_profile != self.baseline.active_profile
                || latest.bindings != self.baseline.bindings)
        {
            self.fail("Profile changed elsewhere", "تغيّر البروفايل من جهة أخرى",
                "Reselect the intended profile before saving button edits / أعد اختيار البروفايل المقصود قبل حفظ الأزرار");
            return false;
        }
        let (Ok(before), Ok(edited), Ok(current)) = (
            serde_json::to_value(&self.baseline),
            serde_json::to_value(&self.working),
            serde_json::to_value(&latest),
        ) else {
            self.say(
                "Could not prepare settings for saving",
                "تعذر تحضير الإعدادات للحفظ",
            );
            self.status_error = true;
            return false;
        };
        let mut merged: Config =
            match serde_json::from_value(merge_edits(&before, &edited, &current)) {
                Ok(config) => config,
                Err(error) => {
                    self.fail("Could not merge settings", "تعذر دمج الإعدادات", error);
                    return false;
                }
            };
        // A controller shortcut can toggle the live engine without changing
        // config.json until shutdown. Preserve that state when this window
        // saves an unrelated field.
        if self.working.enabled == self.baseline.enabled {
            if let Some(snapshot) = &self.runtime_status {
                merged.enabled = snapshot.enabled;
            }
        }
        if self.working.controller.controller_index == self.baseline.controller.controller_index {
            if let Some(snapshot) = &self.runtime_status {
                merged.controller.controller_index = snapshot.controller_index;
            }
        }
        let saved = (|| -> Result<(), String> {
            merged.validate()?;
            if self.working.bindings != self.baseline.bindings
                && !merged.active_profile.is_empty()
                && merged.active_profile == self.baseline.active_profile
            {
                crate::profiles::save_bindings_and_commit(
                    &self.profiles_dir,
                    &merged.active_profile,
                    merged.bindings.clone(),
                    || merged.save(&self.config_path),
                )
            } else {
                merged.save(&self.config_path).map_err(|e| e.to_string())
            }
        })();
        match saved {
            Ok(()) => {
                if let Ok(mut e) = self.engine.lock() {
                    e.apply_config(merged.clone());
                }
                crate::osd::set_osd_enabled(merged.osd_enabled);
                crate::sound::set_sfx_enabled(merged.keyboard.mechanical_sfx);
                self.working = merged.clone();
                self.baseline = merged;
                self.hotkey_text = self.working.toggle_hotkey.clone();
                self.active_profile = if self.working.active_profile.is_empty() {
                    crate::profiles::DEFAULT_NAME.to_string()
                } else {
                    self.working.active_profile.clone()
                };
                self.say("Saved and applied", "تم الحفظ والتطبيق");
                true
            }
            Err(e) => {
                self.fail("Save failed", "فشل الحفظ", e);
                false
            }
        }
    }

    /// Switch to `stem`, loading its bindings into the working config.
    fn activate_profile(&mut self, stem: &str) {
        let (bindings, clear_name) = if stem == crate::profiles::DEFAULT_NAME {
            (crate::bindings::default_profile(), true)
        } else {
            let json = self.profiles_dir.join(format!("{stem}.json"));
            let path = if json.exists() {
                json
            } else {
                self.profile_list
                    .iter()
                    .find(|p| p.path.file_stem().is_some_and(|s| s == stem))
                    .map(|p| p.path.clone())
                    .unwrap_or_else(|| self.profiles_dir.join(format!("{stem}.json")))
            };
            match crate::profiles::load(&path) {
                Ok(p) => {
                    if path
                        .extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("amgp"))
                    {
                        if let Err(error) = crate::profiles::save(&self.profiles_dir, stem, &p) {
                            self.fail("Could not convert profile", "تعذر تحويل البروفايل", error);
                            return;
                        }
                        self.refresh_profiles();
                    }
                    (p.bindings, false)
                }
                Err(e) => {
                    self.fail(
                        &format!("Could not load {stem}"),
                        &format!("تعذر تحميل {stem}"),
                        e,
                    );
                    return;
                }
            }
        };
        let prev_working = self.working.clone();
        self.working.profile_revision = self.working.profile_revision.wrapping_add(1);
        self.working.bindings = bindings;
        if clear_name {
            self.working.active_profile.clear();
        } else {
            self.working.active_profile = stem.to_string();
        }
        if self.commit() {
            let (en, ar_str) = (
                format!("Profile '{stem}' activated"),
                format!("تم تفعيل البروفايل '{stem}'"),
            );
            self.say(&en, &ar_str);
        } else {
            self.working = prev_working;
        }
    }

    fn live(&mut self) -> Live {
        if self.last_status_check.elapsed() >= Duration::from_millis(250) {
            let path = crate::runtime_status::path_for_config(&self.config_path);
            if let Some(snapshot) = crate::runtime_status::read_recent(&path) {
                self.runtime_status = Some(snapshot);
                self.last_status_seen = Instant::now();
            } else if self.last_status_seen.elapsed() >= Duration::from_secs(3) {
                self.runtime_status = None;
            }
            self.last_status_check = Instant::now();
        }
        let snapshot = self.runtime_status.clone();
        let slot = snapshot
            .as_ref()
            .map_or(self.working.controller.controller_index, |s| {
                s.controller_index
            });
        let live_view = matches!(
            self.page,
            SettingsPage::Controller
                | SettingsPage::Tutorial
                | SettingsPage::Buttons
                | SettingsPage::Pointer
        );
        let need_pad = live_view || self.calibration.is_some() || self.wizard.is_some();
        let preview = if need_pad {
            if self.last_pad_poll.elapsed() >= Duration::from_millis(33) {
                self.last_pad_poll = Instant::now();
                self.last_preview = self
                    .engine
                    .lock()
                    .ok()
                    .and_then(|mut e| e.preview_pad(slot));
            }
            self.last_preview.clone()
        } else {
            None
        };
        let (connected, enabled, battery, profile) = self
            .engine
            .lock()
            .map(|e| {
                let name = e.config().active_profile.clone();
                (
                    e.is_connected() || preview.is_some(),
                    e.is_enabled(),
                    e.battery_info(),
                    if name.is_empty() {
                        crate::profiles::DEFAULT_NAME.to_string()
                    } else {
                        name
                    },
                )
            })
            .unwrap_or((
                false,
                false,
                None,
                crate::profiles::DEFAULT_NAME.to_string(),
            ));
        let (pad, local_name) = match preview {
            Some((pad, name)) => (Some(pad), name),
            None => (None, String::new()),
        };
        Live {
            connected: snapshot.as_ref().map_or(connected, |s| s.connected),
            enabled: snapshot.as_ref().map_or(enabled, |s| s.enabled),
            battery: match snapshot.as_ref() {
                Some(s) => s.battery_level,
                None => battery
                    .filter(|(kind, _)| matches!(kind, 0x02 | 0x03))
                    .map(|(_, level)| level),
            },
            wired: snapshot
                .as_ref()
                .map_or(battery.is_some_and(|(kind, _)| kind == 0x01), |s| {
                    s.battery_wired
                }),
            pad,
            name: snapshot
                .as_ref()
                .map(|s| s.controller_name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or(local_name),
            profile: snapshot
                .as_ref()
                .map_or(profile, |s| s.active_profile.clone()),
            mode: snapshot.as_ref().map(|s| s.mode),
            slot,
        }
    }

    fn mode_text(&self, live: &Live) -> (String, egui::Color32) {
        use crate::runtime_status::RuntimeMode as M;
        match live.mode {
            Some(M::Active) => (
                self.tr("Desktop control active", "التحكم المكتبي نشط"),
                C_GOOD,
            ),
            Some(M::PausedFullscreen) => (
                self.tr(
                    "Paused for a fullscreen game",
                    "متوقف مؤقتاً للعبة بملء الشاشة",
                ),
                C_INFO,
            ),
            Some(M::Disabled) => (
                self.tr("Desktop control off", "التحكم المكتبي متوقف"),
                C_BAD,
            ),
            Some(M::Disconnected) => (
                self.tr("Waiting for a controller", "بانتظار توصيل يد التحكم"),
                C_DIM,
            ),
            None => (
                self.tr("Background app not running", "البرنامج لا يعمل في الخلفية"),
                C_WARN,
            ),
        }
    }

    // ------------------------------------------------------------------ chrome

    fn sidebar(&mut self, ui: &mut egui::Ui, live: &Live) {
        // egui 0.27 applies `exact_width` to the panel's content, so a frame
        // margin on the panel would push the content past the window edge
        // instead of insetting it. Pad the content here so the mirror-image
        // (Arabic) sidebar keeps the same inset on both sides.
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(14, 0))
            .show(ui, |ui| {
                // The language switcher sits at the bottom of the rail, which
                // is taller than the minimum window height. Let the rail
                // scroll instead of clipping it.
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.sidebar_contents(ui, live));
            });
    }

    fn sidebar_contents(&mut self, ui: &mut egui::Ui, live: &Live) {
        #[cfg(test)]
        self.nav_test_rects.clear();
        let align = if self.lang == GuiLang::Ar {
            egui::Align::Max
        } else {
            egui::Align::Min
        };
        ui.with_layout(egui::Layout::top_down(align), |ui| {
            ui.add_space(14.0);
            ui.label(
                egui::RichText::new("🎮 Reverse Controller")
                    .size(18.0)
                    .strong()
                    .color(C_ACCENT),
            );
            ui.label(
                egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                    .small()
                    .color(C_DIM),
            );
            ui.add_space(12.0);
            for (idx, page) in SettingsPage::ALL.iter().copied().enumerate() {
                if page == SettingsPage::Buttons {
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(self.tr("CONTROLS", "التحكم"))
                            .size(10.5)
                            .strong()
                            .color(C_DIM),
                    );
                    ui.add_space(3.0);
                } else if page == SettingsPage::Profiles {
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(self.tr("SYSTEM", "النظام"))
                            .size(10.5)
                            .strong()
                            .color(C_DIM),
                    );
                    ui.add_space(3.0);
                } else if idx > 0 {
                    ui.add_space(2.0);
                }

                let selected = self.page == page;
                let text = if self.lang == GuiLang::Ar {
                    format!("{}  {}", page.title(self.lang), page.icon())
                } else {
                    format!("{}  {}", page.icon(), page.title(self.lang))
                };
                let label_color = if selected { C_ON_ACCENT } else { C_TEXT };
                let avail_w = ui.available_width();
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(avail_w, 34.0), egui::Sense::click());
                if ui.is_rect_visible(rect) {
                    let fill = if selected {
                        C_ACCENT
                    } else if response.hovered() {
                        C_CARD
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    ui.painter()
                        .rect_filled(rect, egui::CornerRadius::same(8), fill);
                    let galley = ui.painter().layout_no_wrap(
                        text,
                        egui::FontId::proportional(14.5),
                        label_color,
                    );
                    let pad_x = 12.0;
                    let text_pos = if self.lang == GuiLang::Ar {
                        egui::pos2(
                            rect.right() - pad_x - galley.size().x,
                            rect.center().y - galley.size().y * 0.5,
                        )
                    } else {
                        egui::pos2(rect.left() + pad_x, rect.center().y - galley.size().y * 0.5)
                    };
                    ui.painter().galley(text_pos, galley, label_color);
                }
                #[cfg(test)]
                self.nav_test_rects.push((page, rect));
                if response.clicked() {
                    self.page = page;
                    if page == SettingsPage::Keyboard {
                        self.learned_words = crate::predict::learned_count(
                            &crate::predict::memory_path_for(&self.config_path),
                        );
                    }
                }
            }
            ui.add_space(14.0);
            egui::Frame::NONE
                .fill(C_CARD)
                .stroke(egui::Stroke::new(1.0_f32, C_CARD_BORDER))
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let (text, color) = self.mode_text(live);
                    pill(ui, &text, color);
                    ui.add_space(4.0);
                    let pad_line = if !live.connected {
                        self.tr("No controller", "لا توجد يد تحكم")
                    } else if live.name.is_empty() {
                        self.tr("Controller connected", "يد التحكم متصلة")
                    } else {
                        format!("🎮 {}", live.name)
                    };
                    ui.label(egui::RichText::new(pad_line).small().color(C_DIM));
                    if live.connected && live.wired {
                        ui.label(
                            egui::RichText::new(format!("🔌 {}", self.tr("Wired", "سلكية")))
                                .small()
                                .color(C_DIM),
                        );
                    } else if let Some(level) = live.battery.filter(|_| live.connected) {
                        ui.label(
                            egui::RichText::new(format!("🔋 {}", battery_text(level, self.lang)))
                                .small()
                                .color(C_DIM),
                        );
                    }
                    let mut next_profile: Option<String> = None;
                    let mut open_profiles = false;
                    let active_stem = self.active_profile.clone();
                    let profiles = self.profile_list.clone();
                    let active_label = if active_stem == crate::profiles::DEFAULT_NAME {
                        self.tr("Default", "الافتراضي")
                    } else {
                        profiles
                            .iter()
                            .find(|p| {
                                p.path
                                    .file_stem()
                                    .is_some_and(|s| s.to_string_lossy() == active_stem)
                            })
                            .map(|p| p.name.clone())
                            .unwrap_or_else(|| active_stem.clone())
                    };
                    ui.add_space(4.0);
                    egui::ComboBox::from_id_salt("sidebar-profile-switch")
                        .width(ui.available_width())
                        .selected_text(format!("🗂 {active_label}"))
                        .show_ui(ui, |ui| {
                            let default_selected = active_stem == crate::profiles::DEFAULT_NAME;
                            if ui
                                .selectable_label(
                                    default_selected,
                                    format!("★ {}", self.tr("Default", "الافتراضي")),
                                )
                                .clicked()
                                && !default_selected
                            {
                                next_profile = Some(crate::profiles::DEFAULT_NAME.to_string());
                            }
                            for p in &profiles {
                                let stem = p
                                    .path
                                    .file_stem()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .to_string();
                                let selected = active_stem == stem;
                                if ui
                                    .selectable_label(selected, format!("🎮 {}", p.name))
                                    .clicked()
                                    && !selected
                                {
                                    next_profile = Some(stem);
                                }
                            }
                            ui.separator();
                            if ui
                                .selectable_label(
                                    false,
                                    self.tr("Manage profiles…", "إدارة البروفايلات…"),
                                )
                                .clicked()
                            {
                                open_profiles = true;
                            }
                        });
                    if let Some(stem) = next_profile {
                        self.activate_profile(&stem);
                    } else if open_profiles {
                        self.page = SettingsPage::Profiles;
                    }
                    if !live.profile.is_empty()
                        && !live.profile.eq_ignore_ascii_case(&active_stem)
                        && !(active_stem == crate::profiles::DEFAULT_NAME
                            && live.profile.eq_ignore_ascii_case("default"))
                    {
                        ui.label(
                            egui::RichText::new(format!(
                                "⚡ {}: {}",
                                self.tr("Active", "نشط"),
                                live.profile
                            ))
                            .small()
                            .color(C_INFO),
                        );
                    }
                });
            ui.add_space(8.0);
            egui::Frame::NONE
                .fill(C_CARD)
                .stroke(egui::Stroke::new(1.0_f32, C_CARD_BORDER))
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        egui::RichText::new(format!("🌐 {}", self.tr("Language", "اللغة")))
                            .small()
                            .strong()
                            .color(C_DIM),
                    );
                    ui.add_space(4.0);
                    let mut chosen = None;
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.spacing_mut().button_padding = egui::vec2(6.0, 3.0);
                        let layout = if self.lang == GuiLang::Ar {
                            egui::Layout::right_to_left(egui::Align::Center)
                        } else {
                            egui::Layout::left_to_right(egui::Align::Center)
                        };
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), 24.0),
                            layout,
                            |ui| {
                                for (setting, label) in [
                                    ("auto", self.tr("Auto", "تلقائي")),
                                    ("en", "English".to_string()),
                                    ("ar", ar("العربية")),
                                ] {
                                    let on =
                                        self.working.gui_language.eq_ignore_ascii_case(setting);
                                    let button = ui.selectable_label(
                                        on,
                                        egui::RichText::new(label).size(11.5),
                                    );
                                    let button = if setting == "auto" {
                                        button
                                            .on_hover_text(self.tr("Same as Windows", "مثل ويندوز"))
                                    } else {
                                        button
                                    };
                                    if button.clicked() {
                                        chosen = Some(setting);
                                    }
                                }
                            },
                        );
                    });
                    if let Some(setting) = chosen {
                        self.set_language(setting);
                    }
                });
        });
    }

    fn header(&mut self, ui: &mut egui::Ui, live: &Live) {
        let rtl = self.lang == GuiLang::Ar;
        let outer = if rtl {
            egui::Layout::right_to_left(egui::Align::Center)
        } else {
            egui::Layout::left_to_right(egui::Align::Center)
        };
        let inner = if rtl {
            egui::Layout::left_to_right(egui::Align::Center)
        } else {
            egui::Layout::right_to_left(egui::Align::Center)
        };
        let align = if rtl {
            egui::Align::Max
        } else {
            egui::Align::Min
        };
        let dirty = self.is_dirty();
        ui.add_space(10.0);
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 52.0), outer, |ui| {
            ui.with_layout(egui::Layout::top_down(align), |ui| {
                ui.heading(self.page.title(self.lang));
                ui.label(egui::RichText::new(self.page.subtitle(self.lang)).color(C_DIM));
            });
            ui.with_layout(inner, |ui| {
                let (label, color) = if live.enabled {
                    (
                        self.tr("● Desktop control ON", "● التحكم المكتبي يعمل"),
                        C_GOOD,
                    )
                } else {
                    (
                        self.tr("○ Desktop control OFF", "○ التحكم المكتبي متوقف"),
                        C_BAD,
                    )
                };
                let button = egui::Button::new(
                    egui::RichText::new(label)
                        .strong()
                        .color(egui::Color32::WHITE),
                )
                .fill(color.gamma_multiply(0.75));
                if ui
                    .add(button)
                    .on_hover_text(self.tr(
                        "Also: Back + Start on the controller",
                        "أو: Back + Start على يد التحكم",
                    ))
                    .clicked()
                {
                    self.toggle_desktop_control(!live.enabled);
                }
                if dirty {
                    ui.add_space(6.0);
                    if ui
                        .add(accent_button(self.tr("Save", "حفظ")))
                        .on_hover_text(self.tr("Save changes (Ctrl+S)", "حفظ التغييرات (Ctrl+S)"))
                        .clicked()
                    {
                        self.commit();
                    }
                    pill(ui, &self.tr("● Unsaved", "● غير محفوظ"), C_WARN);
                }
                let conflict_count = crate::config::binding_conflicts(&self.working.bindings).len();
                if conflict_count > 0 {
                    ui.add_space(6.0);
                    let warn_label = if self.lang == GuiLang::Ar {
                        format!("⚠ {conflict_count} تعارض")
                    } else {
                        format!("⚠ {conflict_count} conflict(s)")
                    };
                    let warn_btn =
                        egui::Button::new(egui::RichText::new(warn_label).small().color(C_WARN))
                            .fill(C_CARD)
                            .stroke(egui::Stroke::new(1.0_f32, C_WARN));
                    if ui
                        .add(warn_btn)
                        .on_hover_text(self.tr(
                            "Duplicate button bindings — click to fix in Buttons",
                            "تعارض في تعيين الأزرار — اضغط للإصلاح في الأزرار",
                        ))
                        .clicked()
                    {
                        self.page = SettingsPage::Buttons;
                    }
                }
            });
        });
        ui.add_space(8.0);
    }

    fn footer(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let rtl = self.lang == GuiLang::Ar;
        let outer = if rtl {
            egui::Layout::right_to_left(egui::Align::Center)
        } else {
            egui::Layout::left_to_right(egui::Align::Center)
        };
        let inner = if rtl {
            egui::Layout::left_to_right(egui::Align::Center)
        } else {
            egui::Layout::right_to_left(egui::Align::Center)
        };
        let dirty = self.is_dirty();
        ui.add_space(6.0);
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 36.0), outer, |ui| {
            if dirty {
                ui.label(
                    egui::RichText::new(self.tr("● Unsaved changes", "● تغييرات غير محفوظة"))
                        .color(C_ACCENT)
                        .strong(),
                );
            } else if !self.status.is_empty() {
                let color = if self.status_error { C_BAD } else { C_GOOD };
                ui.label(egui::RichText::new(&self.status).color(color));
            } else {
                ui.label(
                    egui::RichText::new(self.tr("All changes saved", "كل التغييرات محفوظة"))
                        .color(C_DIM),
                );
            }
            ui.with_layout(inner, |ui| {
                if ui.button(self.tr("Close", "إغلاق")).clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                if dirty {
                    if ui.button(self.tr("Discard", "تجاهل التغييرات")).clicked() {
                        self.working = self.baseline.clone();
                        self.hotkey_text = self.working.toggle_hotkey.clone();
                        self.hotkey_error = false;
                        self.lang = resolve_lang(&self.working.gui_language);
                        self.say("Changes discarded", "تم تجاهل التغييرات");
                    }
                    if ui
                        .add(accent_button(self.tr("Save changes", "حفظ التغييرات")))
                        .clicked()
                    {
                        self.commit();
                    }
                }
            });
        });
        ui.add_space(6.0);
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(confirm) = self.confirm.clone() else {
            return;
        };
        let (title, body) = match &confirm {
            Confirm::DeleteProfile(path) => {
                let name = path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                (
                    self.tr("Delete profile?", "حذف البروفايل؟"),
                    self.tr(
                        &format!("'{name}' will be removed permanently."),
                        &format!("سيتم حذف '{name}' نهائياً."),
                    ),
                )
            }
            Confirm::RestoreDefaults => (
                self.tr("Restore all defaults?", "استعادة كل الإعدادات الافتراضية؟"),
                self.tr(
                    "Every setting returns to its default. Save to apply.",
                    "ستعود كل الإعدادات لقيمها الافتراضية. اضغط حفظ للتطبيق.",
                ),
            ),
            Confirm::ForgetWords => (
                self.tr("Forget learned words?", "حذف الكلمات المحفوظة؟"),
                self.tr(
                    "Suggestions start again from the built-in word list.",
                    "ستبدأ الاقتراحات من جديد من القائمة المدمجة.",
                ),
            ),
            Confirm::CloseUnsaved => (
                self.tr("Save your changes?", "حفظ التغييرات؟"),
                self.tr(
                    "You have changes that are not saved yet.",
                    "لديك تغييرات لم تُحفظ بعد.",
                ),
            ),
        };
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(body);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let primary = match confirm {
                        Confirm::CloseUnsaved => self.tr("Save", "حفظ"),
                        Confirm::DeleteProfile(_) | Confirm::ForgetWords => {
                            self.tr("Delete", "حذف")
                        }
                        Confirm::RestoreDefaults => self.tr("Restore", "استعادة"),
                    };
                    if ui.add(accent_button(primary)).clicked() {
                        self.confirm = None;
                        match &confirm {
                            Confirm::DeleteProfile(path) => match std::fs::remove_file(path) {
                                Ok(()) => {
                                    self.refresh_profiles();
                                    self.say("Profile deleted", "تم حذف البروفايل");
                                }
                                Err(e) => self.fail("Delete failed", "فشل الحذف", e),
                            },
                            Confirm::RestoreDefaults => {
                                let language = self.working.gui_language.clone();
                                self.working = Config {
                                    gui_language: language,
                                    ..Config::default()
                                };
                                self.hotkey_text = self.working.toggle_hotkey.clone();
                                self.hotkey_error = false;
                                self.say(
                                    "Defaults are ready. Save to apply them.",
                                    "الإعدادات الافتراضية جاهزة. اضغط حفظ للتطبيق.",
                                );
                            }
                            Confirm::ForgetWords => {
                                match crate::predict::forget_all(&crate::predict::memory_path_for(
                                    &self.config_path,
                                )) {
                                    Ok(()) => {
                                        self.learned_words = 0;
                                        self.say(
                                            "Learned words forgotten",
                                            "تم حذف الكلمات المحفوظة",
                                        );
                                    }
                                    Err(e) => {
                                        self.fail("Could not delete words", "تعذر حذف الكلمات", e)
                                    }
                                }
                            }
                            Confirm::CloseUnsaved => {
                                if self.commit() {
                                    self.allow_close = true;
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            }
                        }
                    }
                    if confirm == Confirm::CloseUnsaved
                        && ui.button(self.tr("Don't save", "عدم الحفظ")).clicked()
                    {
                        self.confirm = None;
                        self.allow_close = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if ui.button(self.tr("Cancel", "إلغاء")).clicked() {
                        self.confirm = None;
                    }
                });
            });
    }

    // ------------------------------------------------------------------- pages
}

/// `.amgp` files in the user's Downloads and Desktop folders.
fn find_amgp_files() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for dir in ["Downloads", "Desktop", "Documents"] {
        if let Ok(entries) = std::fs::read_dir(home.join(dir)) {
            for e in entries.flatten() {
                if e.path()
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("amgp"))
                {
                    found.push(e.path());
                }
            }
        }
    }
    found.sort();
    found
}

impl SettingsApp {
    fn render_settings(&mut self, root_ui: &mut egui::Ui) {
        let ctx = &root_ui.ctx().clone();
        static THEMED: AtomicBool = AtomicBool::new(false);
        if !cfg!(test)
            && !THEMED.load(Ordering::Relaxed)
            && crate::platform::enforce_window_modern_theme(SETTINGS_TITLE)
        {
            THEMED.store(true, Ordering::Relaxed);
        }
        self.frame_count = self.frame_count.saturating_add(1);
        if !cfg!(test) && (self.frame_count == 3 || self.frame_count.is_multiple_of(900)) {
            crate::platform::trim_working_set();
        }

        // Ask before closing with unsaved edits.
        if ctx.input(|i| i.viewport().close_requested()) && self.is_dirty() && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm = Some(Confirm::CloseUnsaved);
        }
        // Escape cancels the recorder first, then closes Action Studio, and
        // only then closes the window — but never while a text field has the
        // keyboard, where Escape belongs to the field.
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.binding_recording {
                self.binding_recording = false;
            } else if self.editing_binding.is_some() {
                self.editing_binding = None;
            } else if self.confirm.is_none() && !ctx.egui_wants_keyboard_input() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::S))
            && self.is_dirty()
            && self.editing_binding.is_none()
            && !self.binding_recording
        {
            self.commit();
        }

        // Quick page navigation with PageUp / PageDown or Ctrl+Tab
        let prev_page = ctx.input(|i| {
            i.key_pressed(egui::Key::PageUp)
                || (i.modifiers.ctrl && i.key_pressed(egui::Key::Tab) && i.modifiers.shift)
        });
        let next_page = ctx.input(|i| {
            i.key_pressed(egui::Key::PageDown)
                || (i.modifiers.ctrl && i.key_pressed(egui::Key::Tab) && !i.modifiers.shift)
        });
        if prev_page && self.editing_binding.is_none() {
            if let Some(pos) = SettingsPage::ALL.iter().position(|p| *p == self.page) {
                let next_idx = if pos == 0 {
                    SettingsPage::ALL.len() - 1
                } else {
                    pos - 1
                };
                self.page = SettingsPage::ALL[next_idx];
            }
        } else if next_page && self.editing_binding.is_none() {
            if let Some(pos) = SettingsPage::ALL.iter().position(|p| *p == self.page) {
                let next_idx = (pos + 1) % SettingsPage::ALL.len();
                self.page = SettingsPage::ALL[next_idx];
            }
        }

        let live = self.live();
        if self
            .calibration_result
            .is_some_and(|(slot, _)| slot != live.slot)
            || live.pad.is_none()
        {
            self.calibration_result = None;
        }
        if let Some((started, calibration)) = &mut self.calibration {
            let axes = live
                .pad
                .map(|p| [p.sThumbLX, p.sThumbLY, p.sThumbRX, p.sThumbRY]);
            match calibration.observe(started.elapsed(), live.slot, axes) {
                Ok(Some(result)) => {
                    self.calibration_result = Some((live.slot, result));
                    self.calibration = None;
                    self.say(
                        "Calibration complete. Review the suggested dead zones.",
                        "اكتملت المعايرة. راجع مناطق الخمول المقترحة.",
                    );
                }
                Err(error) => {
                    self.status = error.into();
                    self.status_error = true;
                    self.calibration = None;
                }
                Ok(None) => {}
            }
        }

        let sidebar_frame = egui::Frame::NONE
            .fill(C_SIDEBAR)
            .inner_margin(egui::Margin::symmetric(0, 6));
        let sidebar = if self.lang == GuiLang::Ar {
            egui::Panel::right("nav")
        } else {
            egui::Panel::left("nav")
        };
        sidebar
            .resizable(false)
            .exact_size(220.0)
            .frame(sidebar_frame)
            .show_inside(root_ui, |ui| self.sidebar(ui, &live));

        let max_w = if self.page == SettingsPage::Buttons {
            1220.0
        } else {
            1040.0
        };
        let bar = egui::Frame::NONE
            .fill(C_BG)
            .inner_margin(egui::Margin::symmetric(22, 4));
        egui::Panel::bottom("footer")
            .frame(bar)
            .show_inside(root_ui, |ui| {
                centered_container(ui, max_w, |ui| self.footer(ui, ctx));
            });
        egui::Panel::top("header")
            .frame(bar)
            .show_inside(root_ui, |ui| {
                centered_container(ui, max_w, |ui| self.header(ui, &live));
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(C_BG)
                    .inner_margin(egui::Margin::symmetric(22, 8)),
            )
            .show_inside(root_ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(self.page)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        centered_container(ui, max_w, |ui| {
                            ui.push_id(("settings-page", self.page), |ui| match self.page {
                                SettingsPage::Tutorial => self.page_tutorial(ui, &live),
                                SettingsPage::Buttons => self.page_buttons(ui, &live),
                                SettingsPage::Pointer => self.page_pointer(ui, &live),
                                SettingsPage::AltSnap => self.page_altsnap(ui),
                                SettingsPage::Controller => self.page_controller(ui, &live),
                                SettingsPage::Keyboard => self.page_keyboard(ui),
                                SettingsPage::Profiles => self.page_profiles(ui),
                                SettingsPage::General => self.page_general(ui),
                                SettingsPage::Advance => self.page_advance(ui),
                            });
                            ui.add_space(12.0);
                        });
                    });
            });
        self.confirm_dialog(ctx);
        self.action_studio(ctx);

        // Redraw continuously only while something live is on screen.
        let live_view = matches!(
            self.page,
            SettingsPage::Controller
                | SettingsPage::Tutorial
                | SettingsPage::Buttons
                | SettingsPage::Pointer
        ) && live.pad.is_some();
        if self.calibration.is_some() || live_view || self.wizard.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        } else {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }
}

impl eframe::App for SettingsApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // Every swap-chain image starts with the same opaque page background.
        C_BG.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.render_settings(ui);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        SETTINGS_OPEN.store(false, Ordering::Relaxed);
    }
}

pub(crate) fn graphics_renderer() -> eframe::Renderer {
    if std::env::var("REVERSE_CONTROLLER_RENDERER").is_ok_and(|v| v.eq_ignore_ascii_case("glow")) {
        eframe::Renderer::Glow
    } else {
        eframe::Renderer::Wgpu
    }
}

const SETTINGS_TITLE: &str = "Reverse Controller — Settings";

/// Run the settings GUI window directly (used when invoked with --settings in a dedicated process).
pub fn run_settings_standalone(
    engine: Arc<Mutex<Engine>>,
    config_path: PathBuf,
    page: Option<&str>,
) {
    crate::platform::attach_to_interactive_desktop();
    let options = eframe::NativeOptions {
        renderer: graphics_renderer(),
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1000.0, 740.0])
            .with_min_inner_size([780.0, 560.0])
            .with_title(SETTINGS_TITLE)
            .with_transparent(false)
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
                    .unwrap_or_default(),
            ),
        ..Default::default()
    };
    let eng = engine.clone();
    let path = config_path.clone();
    let page = page.map(|p| p.to_string());
    let result = eframe::run_native(
        SETTINGS_TITLE,
        options,
        Box::new(move |cc| {
            crate::vkeyboard::install_fonts(&cc.egui_ctx);
            apply_theme(&cc.egui_ctx);
            crate::platform::trim_working_set();
            Ok(Box::new(SettingsApp::new(
                eng.clone(),
                path.clone(),
                page.as_deref(),
            )))
        }),
    );
    if let Err(e) = result {
        eprintln!("[gui] eframe error: {e}");
    }
}

/// Open the settings window in a clean separate process to avoid winit's EventLoop collision with the virtual keyboard.
pub fn open_settings(_engine: Arc<Mutex<Engine>>, config_path: PathBuf) {
    open_settings_process(&config_path);
}

/// Start the settings window as its own process (no elevation prompt). If a
/// settings window is already open, bring it to the front instead.
pub fn open_settings_process(config_path: &std::path::Path) {
    open_settings_on(config_path, None);
}

/// Like [`open_settings_process`], opening on `page` (e.g. "tutorial").
pub fn open_settings_on(config_path: &std::path::Path, page: Option<&str>) {
    if crate::platform::focus_window_titled(SETTINGS_TITLE) {
        return;
    }
    let mut args = vec![
        "--settings".to_string(),
        "--no-elevate".to_string(),
        "--config".to_string(),
        config_path.to_string_lossy().to_string(),
    ];
    if let Some(page) = page {
        args.push("--page".to_string());
        args.push(page.to_string());
    }
    if let Err(error) = crate::platform::spawn_self(&args) {
        crate::platform::log_debug(&format!(
            "[gui] could not start the settings window: {error}"
        ));
    }
}

// Regression suites are compiled only in test builds.
#[cfg(test)]
mod validation;
