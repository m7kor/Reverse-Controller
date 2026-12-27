//! Visual palette, egui theme setup, and navigation tab definitions.

use super::*;

// ---------------------------------------------------------------------------
// Visual system: one palette shared with the on-screen keyboard.
// ---------------------------------------------------------------------------

pub(super) const C_ACCENT: egui::Color32 = egui::Color32::from_rgb(255, 170, 0);
pub(super) const C_ON_ACCENT: egui::Color32 = egui::Color32::from_rgb(20, 20, 22);
pub(super) const C_BG: egui::Color32 = egui::Color32::from_rgb(16, 17, 21);
pub(super) const C_SIDEBAR: egui::Color32 = egui::Color32::from_rgb(21, 22, 27);
pub(super) const C_CARD: egui::Color32 = egui::Color32::from_rgb(28, 30, 36);
pub(super) const C_CARD_BORDER: egui::Color32 = egui::Color32::from_rgb(44, 47, 56);
pub(super) const C_TEXT: egui::Color32 = egui::Color32::from_rgb(236, 238, 243);
pub(super) const C_DIM: egui::Color32 = egui::Color32::from_rgb(150, 156, 168);
pub(super) const C_GOOD: egui::Color32 = egui::Color32::from_rgb(46, 204, 113);
pub(super) const C_WARN: egui::Color32 = egui::Color32::from_rgb(243, 156, 18);
pub(super) const C_BAD: egui::Color32 = egui::Color32::from_rgb(231, 76, 60);
pub(super) const C_INFO: egui::Color32 = egui::Color32::from_rgb(52, 152, 219);
/// Accent for the LB + RB window layer.
pub(super) const C_WINDOW: egui::Color32 = egui::Color32::from_rgb(168, 85, 247);

pub(super) fn apply_theme(ctx: &egui::Context) {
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
pub(super) fn resolve_lang(setting: &str) -> GuiLang {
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
pub(super) fn card(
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
pub(super) fn row(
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
pub(super) fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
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
pub(super) fn pill(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    egui::Frame::NONE
        .fill(color.gamma_multiply(0.22))
        .stroke(egui::Stroke::new(1.0_f32, color.gamma_multiply(0.7)))
        .corner_radius(egui::CornerRadius::same(20))
        .inner_margin(egui::Margin::symmetric(10, 3))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).color(color).small().strong());
        });
}

pub(super) fn accent_button(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text.into()).color(C_ON_ACCENT).strong()).fill(C_ACCENT)
}

pub(super) fn battery_text(level: u8, lang: GuiLang) -> String {
    match level {
        0 => t("Empty", "فارغة", lang),
        1 => t("Low", "منخفضة", lang),
        2 => t("Medium", "متوسطة", lang),
        _ => t("Full", "ممتلئة", lang),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum SettingsPage {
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
    pub(super) const ALL: [SettingsPage; 9] = [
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

    pub(super) fn icon(self) -> &'static str {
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

    pub(super) fn title(self, lang: GuiLang) -> String {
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

    pub(super) fn subtitle(self, lang: GuiLang) -> String {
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
pub(super) struct Live {
    pub(super) connected: bool,
    pub(super) enabled: bool,
    pub(super) battery: Option<u8>,
    pub(super) wired: bool,
    pub(super) pad: Option<crate::win32::XINPUT_GAMEPAD>,
    /// The controller in use, e.g. "PlayStation 5 (DualSense)".
    pub(super) name: String,
    pub(super) profile: String,
    pub(super) mode: Option<crate::runtime_status::RuntimeMode>,
    pub(super) slot: u32,
}

/// A confirmation the user must answer before something destructive happens.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Confirm {
    DeleteProfile(PathBuf),
    RestoreDefaults,
    ForgetWords,
    CloseUnsaved,
}

/// Order in which buttons are listed on the Buttons page.
pub(super) const INPUT_ORDER: [Input; 17] = [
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
pub(super) enum ButtonsLayerTab {
    /// Every button with no modifier held.
    #[default]
    Base,
    /// The shortcut layer reached by holding the modifier button.
    SecondLayer,
    /// The LB + RB window-control layer.
    WindowMode,
}

impl ButtonsLayerTab {
    pub(super) const ALL: [ButtonsLayerTab; 3] = [
        ButtonsLayerTab::Base,
        ButtonsLayerTab::SecondLayer,
        ButtonsLayerTab::WindowMode,
    ];

    pub(super) fn title(self, lang: GuiLang, modifier_name: &str) -> String {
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

    pub(super) fn accent(self) -> egui::Color32 {
        match self {
            ButtonsLayerTab::Base => C_ACCENT,
            ButtonsLayerTab::SecondLayer => C_INFO,
            ButtonsLayerTab::WindowMode => C_WINDOW,
        }
    }
}
