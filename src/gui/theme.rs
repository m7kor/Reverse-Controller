//! Visual palette, egui theme setup, and navigation tab definitions.

use super::*;

// ---------------------------------------------------------------------------
// Visual system: obsidian surfaces, warm amber accent, shared with the keyboard.
// ---------------------------------------------------------------------------

pub(super) const C_ACCENT: egui::Color32 = egui::Color32::from_rgb(255, 176, 32);
pub(super) const C_ON_ACCENT: egui::Color32 = egui::Color32::from_rgb(18, 16, 12);
pub(super) const C_BG: egui::Color32 = egui::Color32::from_rgb(12, 14, 18);
pub(super) const C_SIDEBAR: egui::Color32 = egui::Color32::from_rgb(17, 20, 26);
pub(super) const C_CARD: egui::Color32 = egui::Color32::from_rgb(23, 27, 35);
pub(super) const C_CARD_ELEVATED: egui::Color32 = egui::Color32::from_rgb(30, 36, 47);
pub(super) const C_CARD_BORDER: egui::Color32 = egui::Color32::from_rgb(39, 46, 59);
pub(super) const C_HAIRLINE: egui::Color32 = egui::Color32::from_rgb(32, 37, 48);
pub(super) const C_TEXT: egui::Color32 = egui::Color32::from_rgb(241, 245, 249);
pub(super) const C_DIM: egui::Color32 = egui::Color32::from_rgb(154, 164, 181);
pub(super) const C_GOOD: egui::Color32 = egui::Color32::from_rgb(45, 212, 131);
pub(super) const C_WARN: egui::Color32 = egui::Color32::from_rgb(251, 191, 36);
pub(super) const C_BAD: egui::Color32 = egui::Color32::from_rgb(248, 113, 113);
pub(super) const C_INFO: egui::Color32 = egui::Color32::from_rgb(56, 189, 248);
/// Accent for the LB + RB window layer.
pub(super) const C_WINDOW: egui::Color32 = egui::Color32::from_rgb(167, 139, 250);

pub(super) fn apply_theme(ctx: &egui::Context) {
    let mut style = (*ctx.global_style()).clone();
    use egui::{FontFamily, FontId, TextStyle};
    style.text_styles = [
        (
            TextStyle::Heading,
            FontId::new(24.0, FontFamily::Proportional),
        ),
        (TextStyle::Body, FontId::new(14.5, FontFamily::Proportional)),
        (
            TextStyle::Button,
            FontId::new(14.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Small,
            FontId::new(12.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Monospace,
            FontId::new(13.5, FontFamily::Monospace),
        ),
    ]
    .into();
    style.spacing.item_spacing = egui::vec2(10.0, 9.0);
    style.spacing.button_padding = egui::vec2(14.0, 7.5);
    style.spacing.interact_size.y = 32.0;
    style.spacing.slider_width = 240.0;
    style.spacing.combo_height = 280.0;
    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.panel_fill = C_BG;
    v.window_fill = C_CARD;
    v.extreme_bg_color = egui::Color32::from_rgb(9, 11, 15);
    v.faint_bg_color = egui::Color32::from_rgb(28, 33, 43);
    v.override_text_color = Some(C_TEXT);
    v.selection.bg_fill = C_ACCENT.gamma_multiply(0.28);
    v.selection.stroke = egui::Stroke::new(1.0_f32, C_ACCENT);
    v.hyperlink_color = C_ACCENT;
    v.window_corner_radius = egui::CornerRadius::same(14);
    v.menu_corner_radius = egui::CornerRadius::same(10);
    v.window_shadow = egui::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: egui::Color32::from_black_alpha(120),
    };
    v.popup_shadow = egui::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: egui::Color32::from_black_alpha(110),
    };
    v.window_stroke = egui::Stroke::new(1.0_f32, C_CARD_BORDER);
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = egui::CornerRadius::same(9);
    }
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, C_HAIRLINE);
    v.widgets.inactive.weak_bg_fill = C_CARD_ELEVATED;
    v.widgets.inactive.bg_fill = C_CARD_ELEVATED;
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, C_CARD_BORDER);
    v.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(38, 45, 58);
    v.widgets.hovered.bg_fill = egui::Color32::from_rgb(38, 45, 58);
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, C_ACCENT.gamma_multiply(0.8));
    v.widgets.active.weak_bg_fill = C_ACCENT.gamma_multiply(0.24);
    v.widgets.active.bg_fill = C_ACCENT;
    v.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, C_ACCENT);
    v.widgets.open.weak_bg_fill = C_CARD_ELEVATED;
    v.widgets.open.bg_fill = C_CARD_ELEVATED;
    v.widgets.open.bg_stroke = egui::Stroke::new(1.0_f32, C_ACCENT.gamma_multiply(0.65));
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

/// Elevated obsidian card with subtle ambient depth and refined typography.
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
        .corner_radius(egui::CornerRadius::same(14))
        .shadow(egui::Shadow {
            offset: [0, 4],
            blur: 14,
            spread: 0,
            color: egui::Color32::from_black_alpha(65),
        })
        .inner_margin(egui::Margin::symmetric(18, 16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let align = if lang == GuiLang::Ar {
                egui::Align::Max
            } else {
                egui::Align::Min
            };
            ui.with_layout(egui::Layout::top_down(align), |ui| {
                ui.label(egui::RichText::new(title).size(16.5).strong().color(C_TEXT));
                if !subtitle.is_empty() {
                    ui.add_space(1.0);
                    ui.label(egui::RichText::new(subtitle).color(C_DIM).size(12.5));
                }
                ui.add_space(10.0);
                add(ui);
            });
        });
    ui.add_space(12.0);
}

/// One setting row: label and helper copy on the reading side, control opposite.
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
            ui.set_max_width((ui.available_width() * 0.56).max(180.0));
            ui.label(egui::RichText::new(label).size(14.0).color(C_TEXT));
            if !help.is_empty() {
                ui.label(egui::RichText::new(help).color(C_DIM).size(12.0));
            }
        });
        ui.with_layout(inner, control);
    });
    ui.add_space(4.0);
}

/// Smooth modern switch with subtle thumb shadow and amber glow ring when active.
pub(super) fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let size = egui::vec2(46.0, 25.0);
    let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let t = ui.ctx().animate_bool(response.id, *on);
    let p = ui.painter();
    let r = rect.height() / 2.0;
    let off_fill = egui::Color32::from_rgb(44, 51, 65);
    let track = egui::Color32::from_rgb(
        egui::lerp(off_fill.r() as f32..=C_ACCENT.r() as f32, t) as u8,
        egui::lerp(off_fill.g() as f32..=C_ACCENT.g() as f32, t) as u8,
        egui::lerp(off_fill.b() as f32..=C_ACCENT.b() as f32, t) as u8,
    );
    if *on {
        p.rect_stroke(
            rect.expand(1.5),
            r + 1.5,
            egui::Stroke::new(2.0_f32, C_ACCENT.gamma_multiply(0.22)),
            egui::StrokeKind::Outside,
        );
    }
    p.rect_filled(rect, r, track);
    if !*on {
        p.rect_stroke(
            rect,
            r,
            egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(20)),
            egui::StrokeKind::Inside,
        );
    }
    let x = egui::lerp(rect.left() + 12.5..=rect.right() - 12.5, t);
    let knob = egui::pos2(x, rect.center().y);
    p.circle_filled(
        knob + egui::vec2(0.0, 1.5),
        9.5,
        egui::Color32::from_black_alpha(70),
    );
    p.circle_filled(knob, 9.2, egui::Color32::from_rgb(250, 252, 255));
    if response.hovered() {
        p.rect_stroke(
            rect,
            r,
            egui::Stroke::new(1.2_f32, egui::Color32::from_white_alpha(85)),
            egui::StrokeKind::Inside,
        );
    }
    response
}

/// Refined low-alpha capsule badge with hairline border.
pub(super) fn pill(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    egui::Frame::NONE
        .fill(color.gamma_multiply(0.14))
        .stroke(egui::Stroke::new(1.0_f32, color.gamma_multiply(0.45)))
        .corner_radius(egui::CornerRadius::same(20))
        .inner_margin(egui::Margin::symmetric(10, 3))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).color(color).size(11.5).strong());
        });
}

pub(super) fn accent_button(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(
        egui::RichText::new(text.into())
            .color(C_ON_ACCENT)
            .size(13.5)
            .strong(),
    )
    .fill(C_ACCENT)
    .stroke(egui::Stroke::NONE)
    .corner_radius(egui::CornerRadius::same(9))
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
