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

/// Localized string helper: returns `en` when in English mode, or reshaped `ar_str` when in Arabic mode.
fn t(en: &str, ar_str: &str, lang: GuiLang) -> String {
    match lang {
        GuiLang::En => en.to_string(),
        GuiLang::Ar => ar(ar_str),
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
            serde_json::Value::Object(result)
        }
        _ => edited.clone(),
    }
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
        let in_dead_zone = ((x as f32).hypot(y as f32)) < dead_zone as f32;
        let color = if in_dead_zone {
            egui::Color32::from_rgb(225, 169, 78)
        } else {
            egui::Color32::from_rgb(91, 217, 167)
        };
        painter.circle_filled(dot, 6.0, color);
        ui.label(if in_dead_zone {
            t("Inside dead zone", "داخل منطقة الخمول", lang)
        } else {
            t("Active input", "إدخال نشط", lang)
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

/// Groups shown as headings in the action picker.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ActionGroup {
    Mouse,
    Typing,
    Browser,
    Windows,
    System,
    Media,
    App,
}

impl ActionGroup {
    const ALL: [ActionGroup; 7] = [
        ActionGroup::Mouse,
        ActionGroup::Typing,
        ActionGroup::Browser,
        ActionGroup::Windows,
        ActionGroup::System,
        ActionGroup::Media,
        ActionGroup::App,
    ];

    fn title(self, lang: GuiLang) -> String {
        let (en, ar_str) = match self {
            ActionGroup::Mouse => ("Mouse & pointer", "الماوس والمؤشر"),
            ActionGroup::Typing => ("Typing & editing", "الكتابة والتحرير"),
            ActionGroup::Browser => ("Browser", "المتصفح"),
            ActionGroup::Windows => ("Windows & desktops", "النوافذ وأسطح المكتب"),
            ActionGroup::System => ("System", "النظام"),
            ActionGroup::Media => ("Media & volume", "الوسائط والصوت"),
            ActionGroup::App => ("Reverse Controller", "Reverse Controller"),
        };
        t(en, ar_str, lang)
    }

    /// Accent used by the category pills and the action-library cards.
    fn color(self) -> egui::Color32 {
        match self {
            ActionGroup::Mouse => C_INFO,
            ActionGroup::Typing => C_GOOD,
            ActionGroup::Browser => C_ACCENT,
            ActionGroup::Windows => C_WINDOW,
            ActionGroup::System => C_WARN,
            ActionGroup::Media => C_INFO,
            ActionGroup::App => C_ACCENT,
        }
    }
}

/// One entry of the action library: group, English and Arabic label, action.
type CatalogEntry = (ActionGroup, &'static str, &'static str, Action);

/// Every action a button can be given in Settings — the shortcuts that make a
/// controller a complete replacement for the mouse and keyboard.
///
/// The list is built once and kept: the settings window asks for it on every
/// frame, and rebuilding ninety entries — ten of which own a vector — each
/// time was a lot of garbage for a constant.
fn action_catalog() -> &'static [CatalogEntry] {
    use ActionGroup as G;
    use Key as K;
    static CATALOG: std::sync::OnceLock<Vec<CatalogEntry>> = std::sync::OnceLock::new();
    CATALOG.get_or_init(|| {
        let key = |k: Key| Action::Key {
            key: k,
            repeat: false,
        };
        let held = |k: Key| Action::Key {
            key: k,
            repeat: true,
        };
        let combo = |keys: &[Key]| Action::Combo(keys.to_vec());
        vec![
            (
                G::Mouse,
                "Left Click",
                "النقر الأيسر بالماوس",
                Action::MouseClick(MouseButton::Left),
            ),
            (
                G::Mouse,
                "Right Click",
                "النقر الأيمن بالماوس",
                Action::MouseClick(MouseButton::Right),
            ),
            (
                G::Mouse,
                "Middle Click",
                "النقر الأوسط بالماوس",
                Action::MouseClick(MouseButton::Middle),
            ),
            (G::Mouse, "Double Click", "نقر مزدوج", Action::DoubleClick),
            (
                G::Mouse,
                "Mouse Back (X1)",
                "زر الماوس الجانبي: رجوع",
                Action::MouseClick(MouseButton::X1),
            ),
            (
                G::Mouse,
                "Mouse Forward (X2)",
                "زر الماوس الجانبي: تقدم",
                Action::MouseClick(MouseButton::X2),
            ),
            (
                G::Mouse,
                "Toggle Drag-Lock (hold left button)",
                "قفل السحب (تثبيت النقر الأيسر)",
                Action::ToggleDragLock,
            ),
            (
                G::Mouse,
                "Cursor to next monitor",
                "نقل المؤشر للشاشة التالية",
                Action::CursorNextMonitor,
            ),
            (
                G::Mouse,
                "Center cursor on window",
                "توسيط المؤشر في النافذة",
                Action::CenterCursor,
            ),
            (
                G::Typing,
                "Toggle On-screen Keyboard",
                "فتح/إغلاق الكيبورد الافتراضي",
                Action::ToggleVirtualKeyboard,
            ),
            (G::Typing, "Enter", "إدخال (Enter)", key(K::Enter)),
            (G::Typing, "Escape", "إلغاء / خروج (Esc)", key(K::Escape)),
            (
                G::Typing,
                "Backspace",
                "مسح للخلف (Backspace)",
                held(K::Backspace),
            ),
            (G::Typing, "Delete", "حذف (Delete)", held(K::Delete)),
            (G::Typing, "Tab", "Tab", held(K::Tab)),
            (G::Typing, "Space", "مسافة", held(K::Space)),
            (G::Typing, "Arrow Left", "سهم يسار", held(K::Left)),
            (G::Typing, "Arrow Right", "سهم يمين", held(K::Right)),
            (G::Typing, "Arrow Up", "سهم لأعلى", held(K::Up)),
            (G::Typing, "Arrow Down", "سهم لأسفل", held(K::Down)),
            (
                G::Typing,
                "Ctrl Modifier",
                "زر التحكم (Ctrl)",
                key(K::LControl),
            ),
            (
                G::Typing,
                "Shift Modifier",
                "زر التبديل (Shift)",
                key(K::LShift),
            ),
            (G::Typing, "Alt Modifier", "زر Alt", key(K::LMenu)),
            (
                G::Typing,
                "Copy (Ctrl+C)",
                "نسخ (Ctrl+C)",
                combo(&[K::LControl, K::C]),
            ),
            (
                G::Typing,
                "Paste (Ctrl+V)",
                "لصق (Ctrl+V)",
                combo(&[K::LControl, K::V]),
            ),
            (
                G::Typing,
                "Cut (Ctrl+X)",
                "قص (Ctrl+X)",
                combo(&[K::LControl, K::X]),
            ),
            (
                G::Typing,
                "Undo (Ctrl+Z)",
                "تراجع (Ctrl+Z)",
                combo(&[K::LControl, K::Z]),
            ),
            (
                G::Typing,
                "Redo (Ctrl+Y)",
                "إعادة (Ctrl+Y)",
                combo(&[K::LControl, K::Y]),
            ),
            (
                G::Typing,
                "Select All (Ctrl+A)",
                "تحديد الكل (Ctrl+A)",
                combo(&[K::LControl, K::A]),
            ),
            (
                G::Typing,
                "Save (Ctrl+S)",
                "حفظ (Ctrl+S)",
                combo(&[K::LControl, K::S]),
            ),
            (
                G::Typing,
                "Find (Ctrl+F)",
                "بحث في الصفحة (Ctrl+F)",
                combo(&[K::LControl, K::F]),
            ),
            (
                G::Typing,
                "Voice Typing (Win+H)",
                "الكتابة الصوتية (Win+H)",
                Action::VoiceDictation,
            ),
            (
                G::Typing,
                "Emoji Panel (Win+.)",
                "لوحة الإيموجي (Win+.)",
                combo(&[K::LWin, K::OemPeriod]),
            ),
            (
                G::Typing,
                "Clipboard History (Win+V)",
                "سجل الحافظة (Win+V)",
                combo(&[K::LWin, K::V]),
            ),
            (
                G::Browser,
                "Back (Alt+Left)",
                "رجوع (Alt+Left)",
                combo(&[K::LMenu, K::Left]),
            ),
            (
                G::Browser,
                "Forward (Alt+Right)",
                "تقدم (Alt+Right)",
                combo(&[K::LMenu, K::Right]),
            ),
            (
                G::Browser,
                "New Tab (Ctrl+T)",
                "تبويب جديد (Ctrl+T)",
                combo(&[K::LControl, K::T]),
            ),
            (
                G::Browser,
                "Close Tab (Ctrl+W)",
                "إغلاق التبويب (Ctrl+W)",
                combo(&[K::LControl, K::W]),
            ),
            (
                G::Browser,
                "Reopen Closed Tab (Ctrl+Shift+T)",
                "استعادة تبويب مغلق (Ctrl+Shift+T)",
                combo(&[K::LControl, K::LShift, K::T]),
            ),
            (
                G::Browser,
                "Next Tab (Ctrl+Tab)",
                "التبويب التالي (Ctrl+Tab)",
                combo(&[K::LControl, K::Tab]),
            ),
            (
                G::Browser,
                "Previous Tab (Ctrl+Shift+Tab)",
                "التبويب السابق (Ctrl+Shift+Tab)",
                combo(&[K::LControl, K::LShift, K::Tab]),
            ),
            (G::Browser, "Refresh (F5)", "تحديث الصفحة (F5)", key(K::F5)),
            (
                G::Browser,
                "Fullscreen (F11)",
                "ملء الشاشة (F11)",
                key(K::F11),
            ),
            (
                G::Browser,
                "Zoom In (Ctrl+=)",
                "تكبير (Ctrl+=)",
                combo(&[K::LControl, K::OemPlus]),
            ),
            (
                G::Browser,
                "Zoom Out (Ctrl+-)",
                "تصغير (Ctrl+-)",
                combo(&[K::LControl, K::OemMinus]),
            ),
            (
                G::Browser,
                "Reset Zoom (Ctrl+0)",
                "حجم افتراضي (Ctrl+0)",
                combo(&[K::LControl, K::D0]),
            ),
            (
                G::Windows,
                "Task View (Win+Tab)",
                "عرض المهام (Win+Tab)",
                Action::TaskView,
            ),
            (
                G::Windows,
                "Window Switcher (Ctrl+Alt+Tab)",
                "مبدل النوافذ (Ctrl+Alt+Tab)",
                combo(&[K::LControl, K::LMenu, K::Tab]),
            ),
            (
                G::Windows,
                "Show Desktop (Win+D)",
                "عرض سطح المكتب (Win+D)",
                Action::ShowDesktop,
            ),
            (
                G::Windows,
                "Minimize All (Win+M)",
                "تصغير الكل (Win+M)",
                combo(&[K::LWin, K::M]),
            ),
            (
                G::Windows,
                "Close Window (Alt+F4)",
                "إغلاق النافذة الحالية (Alt+F4)",
                Action::CloseActiveWindow,
            ),
            (
                G::Windows,
                "Snap Window Left (Win+Left)",
                "محاذاة النافذة لليسار (Win+Left)",
                Action::SnapWindowLeft,
            ),
            (
                G::Windows,
                "Snap Window Right (Win+Right)",
                "محاذاة النافذة لليمين (Win+Right)",
                Action::SnapWindowRight,
            ),
            (
                G::Windows,
                "Maximize Window (Win+Up)",
                "تكبير النافذة (Win+Up)",
                Action::MaximizeWindow,
            ),
            (
                G::Windows,
                "Minimize Window (Win+Down)",
                "تصغير النافذة (Win+Down)",
                Action::MinimizeWindow,
            ),
            (
                G::Windows,
                "Next Desktop (Win+Ctrl+Right)",
                "سطح المكتب التالي (Win+Ctrl+Right)",
                Action::NextVirtualDesktop,
            ),
            (
                G::Windows,
                "Previous Desktop (Win+Ctrl+Left)",
                "سطح المكتب السابق (Win+Ctrl+Left)",
                Action::PrevVirtualDesktop,
            ),
            (
                G::Windows,
                "Window: Drag & Move",
                "تحريك وسحب النافذة",
                Action::WindowDrag,
            ),
            (
                G::Windows,
                "Window: Resize",
                "تغيير حجم النافذة",
                Action::WindowResize,
            ),
            (
                G::Windows,
                "Window: Toggle Always-on-Top",
                "تثبيت النافذة في المقدمة دائماً",
                Action::WindowToggleTopmost,
            ),
            (
                G::Windows,
                "Window: Roll Up / Shade",
                "طي النافذة لشريط العنوان",
                Action::WindowToggleRoll,
            ),
            (
                G::Windows,
                "Window: Cycle Transparency",
                "تبديل شفافية النافذة",
                Action::WindowCycleTransparency,
            ),
            (
                G::Windows,
                "Window: Send to Back",
                "إرسال النافذة للخلف",
                Action::WindowLower,
            ),
            (
                G::Windows,
                "Window: Close Under Cursor",
                "إغلاق النافذة تحت المؤشر",
                Action::WindowCloseUnderCursor,
            ),
            (
                G::Windows,
                "Window: Toggle Maximize",
                "تكبير/استعادة النافذة",
                Action::WindowToggleMaximizeUnderCursor,
            ),
            (
                G::Windows,
                "Window: Minimize Under Cursor",
                "تصغير النافذة تحت المؤشر",
                Action::WindowMinimizeUnderCursor,
            ),
            (
                G::Windows,
                "Snap Top-Left",
                "محاذاة لأعلى اليسار",
                Action::WindowSnapTopLeft,
            ),
            (
                G::Windows,
                "Snap Top-Right",
                "محاذاة لأعلى اليمين",
                Action::WindowSnapTopRight,
            ),
            (
                G::Windows,
                "Snap Bottom-Left",
                "محاذاة لأسفل اليسار",
                Action::WindowSnapBottomLeft,
            ),
            (
                G::Windows,
                "Snap Bottom-Right",
                "محاذاة لأسفل اليمين",
                Action::WindowSnapBottomRight,
            ),
            (
                G::System,
                "Windows Start Menu",
                "قائمة ابدأ (Windows)",
                key(K::LWin),
            ),
            (
                G::System,
                "Search (Win+S)",
                "بحث ويندوز (Win+S)",
                combo(&[K::LWin, K::S]),
            ),
            (
                G::System,
                "Run (Win+R)",
                "تشغيل (Win+R)",
                combo(&[K::LWin, K::R]),
            ),
            (
                G::System,
                "File Explorer (Win+E)",
                "مستكشف الملفات (Win+E)",
                combo(&[K::LWin, K::E]),
            ),
            (
                G::System,
                "Settings (Win+I)",
                "إعدادات ويندوز (Win+I)",
                combo(&[K::LWin, K::I]),
            ),
            (
                G::System,
                "Quick Settings (Win+A)",
                "الإعدادات السريعة (Win+A)",
                combo(&[K::LWin, K::A]),
            ),
            (
                G::System,
                "Notifications (Win+N)",
                "الإشعارات (Win+N)",
                combo(&[K::LWin, K::N]),
            ),
            // The hidden-icons flyout is the only door to the system tray, so
            // anything living there (clipboard managers, cloud clients, chat
            // apps, antivirus) would otherwise need a physical mouse.
            (
                G::System,
                "System Tray Icons (Win+B)",
                "أيقونات شريط النظام (Win+B)",
                combo(&[K::LWin, K::B]),
            ),
            (
                G::System,
                "Screenshot Snip (Win+Shift+S)",
                "لقطة شاشة (Win+Shift+S)",
                combo(&[K::LWin, K::LShift, K::S]),
            ),
            (
                G::System,
                "Magnifier Zoom In (Win+=)",
                "المكبر: تكبير (Win+=)",
                combo(&[K::LWin, K::OemPlus]),
            ),
            (
                G::System,
                "Magnifier Zoom Out (Win+-)",
                "المكبر: تصغير (Win+-)",
                combo(&[K::LWin, K::OemMinus]),
            ),
            (
                G::System,
                "Task Manager (Ctrl+Shift+Esc)",
                "مدير المهام (Ctrl+Shift+Esc)",
                combo(&[K::LControl, K::LShift, K::Escape]),
            ),
            (
                G::System,
                "Lock PC (Win+L)",
                "قفل الجهاز (Win+L)",
                combo(&[K::LWin, K::L]),
            ),
            (
                G::System,
                "Display: External Only",
                "الشاشة الخارجية فقط",
                Action::DisplaySwitch(DisplayMode::External),
            ),
            (
                G::System,
                "Display: PC Screen Only",
                "شاشة الكمبيوتر فقط",
                Action::DisplaySwitch(DisplayMode::Internal),
            ),
            (
                G::System,
                "Display: Extend",
                "توسيع الشاشات",
                Action::DisplaySwitch(DisplayMode::Extend),
            ),
            (
                G::System,
                "Display: Duplicate",
                "نسخ الشاشات",
                Action::DisplaySwitch(DisplayMode::Clone),
            ),
            (G::Media, "Volume Up", "رفع الصوت", key(K::VolumeUp)),
            (G::Media, "Volume Down", "خفض الصوت", key(K::VolumeDown)),
            (G::Media, "Mute", "كتم الصوت", key(K::VolumeMute)),
            (
                G::Media,
                "Media Play/Pause",
                "تشغيل/إيقاف الوسائط",
                key(K::MediaPlayPause),
            ),
            (
                G::Media,
                "Next Track",
                "المقطع التالي",
                key(K::MediaNextTrack),
            ),
            (
                G::Media,
                "Previous Track",
                "المقطع السابق",
                key(K::MediaPreviousTrack),
            ),
            (G::Media, "Stop Media", "إيقاف الوسائط", key(K::MediaStop)),
            (
                G::App,
                "Radial Menu",
                "القائمة الدائرية السريعة",
                Action::RadialMenu,
            ),
            (
                G::App,
                "Toggle Desktop Control",
                "تشغيل/إيقاف التحكم",
                Action::ToggleEnabled,
            ),
            (
                G::App,
                "Next Profile",
                "البروفايل التالي",
                Action::NextProfile,
            ),
            (
                G::App,
                "Previous Profile",
                "البروفايل السابق",
                Action::PrevProfile,
            ),
            (
                G::App,
                "Turn Off Controller",
                "إيقاف تشغيل يد التحكم",
                Action::TurnOffController,
            ),
            (G::App, "Disabled", "معطل", Action::DoNothing),
        ]
    })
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
    Home,
    Tutorial,
    Pointer,
    AltSnap,
    Controller,
    Keyboard,
    Buttons,
    Profiles,
    General,
    About,
}

impl SettingsPage {
    const ALL: [SettingsPage; 10] = [
        SettingsPage::Home,
        SettingsPage::Tutorial,
        SettingsPage::Pointer,
        SettingsPage::AltSnap,
        SettingsPage::Controller,
        SettingsPage::Keyboard,
        SettingsPage::Buttons,
        SettingsPage::Profiles,
        SettingsPage::General,
        SettingsPage::About,
    ];

    fn icon(self) -> &'static str {
        match self {
            SettingsPage::Home => "🏠",
            SettingsPage::Tutorial => "🎓",
            SettingsPage::Pointer => "🖱",
            SettingsPage::AltSnap => "🗖",
            SettingsPage::Controller => "🎮",
            SettingsPage::Keyboard => "⌨",
            SettingsPage::Buttons => "🔘",
            SettingsPage::Profiles => "🗂",
            SettingsPage::General => "⚙",
            SettingsPage::About => "ℹ",
        }
    }

    fn title(self, lang: GuiLang) -> String {
        let (en, ar_str) = match self {
            SettingsPage::Home => ("Home", "الرئيسية"),
            SettingsPage::Pointer => ("Pointer", "المؤشر"),
            SettingsPage::AltSnap => ("Windows", "النوافذ"),
            SettingsPage::Controller => ("Controller", "يد التحكم"),
            SettingsPage::Keyboard => ("Keyboard", "الكيبورد"),
            SettingsPage::Buttons => ("Buttons", "الأزرار"),
            SettingsPage::Profiles => ("Profiles", "البروفايلات"),
            SettingsPage::General => ("General", "عام"),
            SettingsPage::About => ("About", "حول البرنامج"),
            SettingsPage::Tutorial => ("Getting started", "البداية السريعة"),
        };
        t(en, ar_str, lang)
    }

    fn subtitle(self, lang: GuiLang) -> String {
        let (en, ar_str) = match self {
            SettingsPage::Home => (
                "Status and your controller at a glance",
                "الحالة ويد التحكم بنظرة سريعة",
            ),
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
                "Language, startup, games and troubleshooting",
                "اللغة والتشغيل والألعاب وحل المشكلات",
            ),
            SettingsPage::About => ("Version and privacy", "الإصدار والخصوصية"),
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

/// Order in which buttons are listed on the Buttons and Home pages.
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
    /// `None` means "All"; otherwise only this action group is listed.
    action_group_filter: Option<ActionGroup>,
    /// Whether the press-to-bind recorder is listening for a keyboard chord.
    binding_recording: bool,
    /// Repeat flag used by the recorder and the "Repeat while held" checkbox.
    binding_record_repeat: bool,
}

const TUTORIAL_STEPS: usize = 6;

/// Tick off tutorial steps from one controller reading. Steps can be done in
/// any order; once done they stay done.
fn tutorial_progress(pad: &crate::win32::XINPUT_GAMEPAD, done: &mut [bool; TUTORIAL_STEPS]) {
    let tilt = |x: i16, y: i16| (x as f32).hypot(y as f32) / 32767.0;
    let left = tilt(pad.sThumbLX, pad.sThumbLY);
    let b = pad.wButtons;
    let hits = [
        left > 0.6,                             // move the pointer
        b & 0x1000 != 0,                        // click with A
        tilt(pad.sThumbRX, pad.sThumbRY) > 0.6, // scroll
        pad.bLeftTrigger > 128 && left > 0.3,   // precision with LT
        b & 0x0040 != 0,                        // open the keyboard with L3
        b & 0x0020 != 0 && b & 0x0080 != 0,     // quick menu: Back + R3
    ];
    for (d, hit) in done.iter_mut().zip(hits) {
        *d |= hit;
    }
}

/// Is `input` physically down on this XInput packet?
///
/// This is the single source of truth for the live glow on the Buttons page and
/// the controller diagram. Triggers compare against the configured press point,
/// and sticks compare their radial deflection against the configured dead zone.
fn is_input_pressed(
    pad: &crate::win32::XINPUT_GAMEPAD,
    input: Input,
    trigger_threshold: u8,
    l_dz: u16,
    r_dz: u16,
) -> bool {
    let buttons = pad.wButtons;
    match input {
        Input::A => buttons & 0x1000 != 0,
        Input::B => buttons & 0x2000 != 0,
        Input::X => buttons & 0x4000 != 0,
        Input::Y => buttons & 0x8000 != 0,
        Input::LeftShoulder => buttons & 0x0100 != 0,
        Input::RightShoulder => buttons & 0x0200 != 0,
        Input::LeftThumb => buttons & 0x0040 != 0,
        Input::RightThumb => buttons & 0x0080 != 0,
        Input::DPadUp => buttons & 0x0001 != 0,
        Input::DPadDown => buttons & 0x0002 != 0,
        Input::DPadLeft => buttons & 0x0004 != 0,
        Input::DPadRight => buttons & 0x0008 != 0,
        Input::Back => buttons & 0x0020 != 0,
        Input::Start => buttons & 0x0010 != 0,
        Input::Guide => buttons & 0x0400 != 0,
        Input::LeftTrigger => pad.bLeftTrigger >= trigger_threshold,
        Input::RightTrigger => pad.bRightTrigger >= trigger_threshold,
        Input::LeftStick => (pad.sThumbLX as f32).hypot(pad.sThumbLY as f32) > l_dz as f32,
        Input::RightStick => (pad.sThumbRX as f32).hypot(pad.sThumbRY as f32) > r_dz as f32,
    }
}

/// Left-side controls, top-to-bottom, in the order the blueprint reads them.
const BLUEPRINT_LEFT_INPUTS: [Input; 9] = [
    Input::LeftTrigger,
    Input::LeftShoulder,
    Input::LeftStick,
    Input::LeftThumb,
    Input::Back,
    Input::DPadUp,
    Input::DPadDown,
    Input::DPadLeft,
    Input::DPadRight,
];

/// Right-side controls, top-to-bottom.
const BLUEPRINT_RIGHT_INPUTS: [Input; 10] = [
    Input::RightTrigger,
    Input::RightShoulder,
    Input::Guide,
    Input::Start,
    Input::Y,
    Input::B,
    Input::A,
    Input::X,
    Input::RightStick,
    Input::RightThumb,
];

/// Everything a blueprint card needs from the page, bundled so the card
/// helpers stay readable instead of taking a dozen arguments.
struct BlueprintContext<'a> {
    lang: GuiLang,
    bindings: &'a [PadBindingDef],
    modifier: Input,
    second_prefix: &'a str,
    accent: egui::Color32,
    pad: Option<crate::win32::XINPUT_GAMEPAD>,
    trigger_threshold: u8,
    left_dead_zone: u16,
    right_dead_zone: u16,
}

impl BlueprintContext<'_> {
    fn pressed(&self, input: Input) -> bool {
        self.pad.is_some_and(|pad| {
            is_input_pressed(
                &pad,
                input,
                self.trigger_threshold,
                self.left_dead_zone,
                self.right_dead_zone,
            )
        })
    }

    fn action_label(&self, action: &Action) -> String {
        if matches!(action, Action::Modifier(_)) {
            t(
                "Hold for the second layer",
                "اضغط مطولاً للوظائف الإضافية",
                self.lang,
            )
        } else {
            format_action(action, self.lang)
        }
    }
}

/// What a blueprint card is asking the page to do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CalloutRequest {
    None,
    Edit,
    Remove,
    Add,
}

/// Visual parameters of one callout card.
struct BlueprintCard<'a> {
    lang: GuiLang,
    input: Input,
    badge: &'a str,
    action: &'a str,
    accent: egui::Color32,
    pressed: bool,
    removable: bool,
}

/// A callout card: a badge with the physical button name and the action it runs.
///
/// The card is clickable as a whole; the small remove button is checked first so
/// deleting a shortcut never opens the editor by accident.
fn blueprint_callout_card(ui: &mut egui::Ui, card: &BlueprintCard<'_>) -> (egui::Response, bool) {
    let rtl = card.lang == GuiLang::Ar;
    let fill = if card.pressed {
        C_GOOD.gamma_multiply(0.10)
    } else {
        C_CARD
    };
    let border = if card.pressed { C_GOOD } else { C_CARD_BORDER };
    let mut remove = false;
    let mut remove_rect = None;
    let frame = egui::Frame::NONE
        .fill(fill)
        .stroke(egui::Stroke::new(
            if card.pressed { 1.6_f32 } else { 1.0_f32 },
            border,
        ))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let layout = if rtl {
                egui::Layout::right_to_left(egui::Align::Center)
            } else {
                egui::Layout::left_to_right(egui::Align::Center)
            };
            let row_width = ui.available_width();
            let row_height = ui.spacing().interact_size.y.max(24.0);
            ui.allocate_ui_with_layout(egui::vec2(row_width, row_height), layout, |ui| {
                egui::Frame::NONE
                    .fill(card.accent.gamma_multiply(0.20))
                    .stroke(egui::Stroke::new(1.0_f32, card.accent.gamma_multiply(0.65)))
                    .corner_radius(egui::CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(7, 3))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(card.badge)
                                .size(11.5)
                                .strong()
                                .color(card.accent),
                        );
                    });
                // Reserve the remove button's width before the wrapped label,
                // otherwise the label eats the whole row and the ✕ is pushed
                // out of the card.
                let spacing = ui.spacing().item_spacing.x;
                let reserve = if card.removable { 26.0 } else { 0.0 };
                let label_width = if card.removable {
                    (ui.available_width() - reserve - spacing).max(60.0)
                } else {
                    ui.available_width()
                };
                // Fill the label's whole region and align the text toward the
                // badge (left in LTR, right in RTL). A shrinking label used to
                // leave the RTL text sitting on top of the remove button.
                let label_align = if rtl {
                    egui::Align::Max
                } else {
                    egui::Align::Min
                };
                ui.allocate_ui_with_layout(
                    egui::vec2(label_width, row_height),
                    egui::Layout::top_down(label_align),
                    |ui| {
                        ui.label(
                            egui::RichText::new(card.action)
                                .size(12.5)
                                .color(if card.pressed { C_GOOD } else { C_TEXT }),
                        );
                    },
                );
                if card.removable {
                    // The button region is exactly the reserved strip at the
                    // card's outer edge (right in LTR, left in RTL).
                    let button_layout = if rtl {
                        egui::Layout::left_to_right(egui::Align::Center)
                    } else {
                        egui::Layout::right_to_left(egui::Align::Center)
                    };
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), row_height),
                        button_layout,
                        |ui| {
                            let remove_button = ui.small_button("✕").on_hover_text(t(
                                "Remove shortcut",
                                "إزالة الاختصار",
                                card.lang,
                            ));
                            remove_rect = Some(remove_button.rect);
                            if remove_button.clicked() {
                                remove = true;
                            }
                        },
                    );
                }
            });
        });

    let rect = frame.response.rect;
    let painter = ui.painter();
    if card.pressed {
        painter.rect_stroke(
            rect.expand(2.0),
            egui::CornerRadius::same(12),
            egui::Stroke::new(3.0_f32, C_GOOD.gamma_multiply(0.16)),
            egui::StrokeKind::Inside,
        );
    }
    // A small tick pointing toward the controller in the centre column.
    let tick_color = card.accent.gamma_multiply(0.45);
    if BLUEPRINT_LEFT_INPUTS.contains(&card.input) {
        let end = rect.right_center();
        painter.line_segment(
            [end - egui::vec2(7.0, 0.0), end],
            egui::Stroke::new(1.0_f32, tick_color),
        );
    } else if BLUEPRINT_RIGHT_INPUTS.contains(&card.input) {
        let start = rect.left_center();
        painter.line_segment(
            [start, start + egui::vec2(7.0, 0.0)],
            egui::Stroke::new(1.0_f32, tick_color),
        );
    }

    // The whole card opens the editor, but the ✕ must win when the pointer is
    // over it. The card is registered after its children, so egui's hit test
    // would otherwise make it the top-most click target; keep the card's
    // click area clear of the remove button instead.
    let mut card_response = frame.response;
    if let Some(remove_rect) = remove_rect {
        if rtl {
            card_response.interact_rect.min.x =
                card_response.interact_rect.min.x.max(remove_rect.max.x);
        } else {
            card_response.interact_rect.max.x =
                card_response.interact_rect.max.x.min(remove_rect.min.x);
        }
    }
    let response = card_response.interact(egui::Sense::click());
    if response.hovered() {
        ui.painter().rect_stroke(
            rect,
            egui::CornerRadius::same(10),
            egui::Stroke::new(1.0_f32, card.accent.gamma_multiply(0.8)),
            egui::StrokeKind::Inside,
        );
    }
    (response, remove)
}

/// The dashed "+ Add shortcut" card used by the second layer.
fn blueprint_add_card(
    ui: &mut egui::Ui,
    lang: GuiLang,
    input: Input,
    accent: egui::Color32,
) -> bool {
    let rtl = lang == GuiLang::Ar;
    let frame = egui::Frame::NONE
        .fill(egui::Color32::TRANSPARENT)
        .stroke(egui::Stroke::NONE)
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let layout = if rtl {
                egui::Layout::right_to_left(egui::Align::Center)
            } else {
                egui::Layout::left_to_right(egui::Align::Center)
            };
            let row_width = ui.available_width();
            let row_height = ui.spacing().interact_size.y.max(24.0);
            ui.allocate_ui_with_layout(egui::vec2(row_width, row_height), layout, |ui| {
                egui::Frame::NONE
                    .fill(C_DIM.gamma_multiply(0.12))
                    .stroke(egui::Stroke::new(1.0_f32, C_DIM.gamma_multiply(0.35)))
                    .corner_radius(egui::CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(7, 3))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(input_short(input))
                                .size(11.5)
                                .color(C_DIM),
                        );
                    });
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), row_height),
                    egui::Layout::top_down(if rtl {
                        egui::Align::Max
                    } else {
                        egui::Align::Min
                    }),
                    |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "+ {}",
                                t("Add shortcut", "إضافة اختصار", lang)
                            ))
                            .size(12.0)
                            .color(C_DIM),
                        );
                    },
                );
            });
        });

    let rect = frame.response.rect;
    let painter = ui.painter();
    let points = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
        rect.left_top(),
    ];
    painter.extend(egui::Shape::dashed_line(
        &points,
        egui::Stroke::new(1.0_f32, accent.gamma_multiply(0.35)),
        5.0,
        4.0,
    ));

    let response = frame.response.interact(egui::Sense::click());
    if response.hovered() {
        painter.rect_stroke(
            rect,
            egui::CornerRadius::same(10),
            egui::Stroke::new(1.0_f32, accent),
            egui::StrokeKind::Inside,
        );
    }
    response.clicked()
}

/// A non-clickable card for reserved or informational rows.
fn blueprint_info_card(
    ui: &mut egui::Ui,
    lang: GuiLang,
    badge: &str,
    action: &str,
    accent: egui::Color32,
    pressed: bool,
) {
    let rtl = lang == GuiLang::Ar;
    let frame = egui::Frame::NONE
        .fill(if pressed {
            C_GOOD.gamma_multiply(0.10)
        } else {
            C_CARD
        })
        .stroke(egui::Stroke::new(
            if pressed { 1.6_f32 } else { 1.0_f32 },
            if pressed { C_GOOD } else { C_CARD_BORDER },
        ))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let layout = if rtl {
                egui::Layout::right_to_left(egui::Align::Center)
            } else {
                egui::Layout::left_to_right(egui::Align::Center)
            };
            let row_width = ui.available_width();
            let row_height = ui.spacing().interact_size.y.max(24.0);
            ui.allocate_ui_with_layout(egui::vec2(row_width, row_height), layout, |ui| {
                egui::Frame::NONE
                    .fill(accent.gamma_multiply(0.14))
                    .stroke(egui::Stroke::new(1.0_f32, accent.gamma_multiply(0.45)))
                    .corner_radius(egui::CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(7, 3))
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(badge).size(11.5).strong().color(accent));
                    });
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), row_height),
                    egui::Layout::top_down(if rtl {
                        egui::Align::Max
                    } else {
                        egui::Align::Min
                    }),
                    |ui| {
                        ui.label(egui::RichText::new(action).size(12.0).color(if pressed {
                            C_GOOD
                        } else {
                            C_DIM
                        }));
                    },
                );
            });
        });
    if pressed {
        ui.painter().rect_stroke(
            frame.response.rect.expand(2.0),
            egui::CornerRadius::same(12),
            egui::Stroke::new(3.0_f32, C_GOOD.gamma_multiply(0.16)),
            egui::StrokeKind::Inside,
        );
    }
}

fn base_layer_card(ui: &mut egui::Ui, ctx: &BlueprintContext<'_>, input: Input) -> CalloutRequest {
    let Some(binding) = ctx
        .bindings
        .iter()
        .find(|b| b.input == input && b.modifier.is_none())
    else {
        return if blueprint_add_card(ui, ctx.lang, input, ctx.accent) {
            CalloutRequest::Add
        } else {
            CalloutRequest::None
        };
    };
    if matches!(binding.action, Action::Modifier(_)) {
        blueprint_info_card(
            ui,
            ctx.lang,
            input_short(input),
            &ctx.action_label(&binding.action),
            C_INFO,
            ctx.pressed(input),
        );
        return CalloutRequest::None;
    }
    let action = ctx.action_label(&binding.action);
    let (response, _) = blueprint_callout_card(
        ui,
        &BlueprintCard {
            lang: ctx.lang,
            input,
            badge: input_short(input),
            action: &action,
            accent: ctx.accent,
            pressed: ctx.pressed(input),
            removable: false,
        },
    );
    if response.clicked() {
        CalloutRequest::Edit
    } else {
        CalloutRequest::None
    }
}

fn second_layer_card(
    ui: &mut egui::Ui,
    ctx: &BlueprintContext<'_>,
    input: Input,
) -> CalloutRequest {
    if input == ctx.modifier {
        blueprint_info_card(
            ui,
            ctx.lang,
            input_short(input),
            &t(
                "Modifier — hold for this layer",
                "زر التعديل — اضغط مطولاً لهذه الطبقة",
                ctx.lang,
            ),
            C_INFO,
            ctx.pressed(input),
        );
        return CalloutRequest::None;
    }
    if input == Input::Start {
        let badge = format!("{}{}", ctx.second_prefix, input_short(input));
        blueprint_info_card(
            ui,
            ctx.lang,
            &badge,
            &t(
                "Turns desktop control on/off",
                "يشغّل/يوقف التحكم المكتبي",
                ctx.lang,
            ),
            C_WARN,
            ctx.pressed(input),
        );
        return CalloutRequest::None;
    }

    if let Some(binding) = ctx
        .bindings
        .iter()
        .find(|b| b.input == input && b.modifier == Some(Modifier::Back))
    {
        let action = ctx.action_label(&binding.action);
        let badge = format!("{}{}", ctx.second_prefix, input_short(input));
        let (response, remove) = blueprint_callout_card(
            ui,
            &BlueprintCard {
                lang: ctx.lang,
                input,
                badge: &badge,
                action: &action,
                accent: ctx.accent,
                pressed: ctx.pressed(input),
                removable: true,
            },
        );
        if remove {
            CalloutRequest::Remove
        } else if response.clicked() {
            CalloutRequest::Edit
        } else {
            CalloutRequest::None
        }
    } else if blueprint_add_card(ui, ctx.lang, input, ctx.accent) {
        CalloutRequest::Add
    } else {
        CalloutRequest::None
    }
}

/// Draw the vector controller and return the control the user clicked.
///
/// The silhouette is deliberately vector-only (no textures): it stays crisp at
/// any DPI, and every control is also a hit target that opens Action Studio.
fn blueprint_controller_canvas(
    ui: &mut egui::Ui,
    lang: GuiLang,
    live: &Live,
    trigger_threshold: u8,
    left_dead_zone: u16,
    right_dead_zone: u16,
) -> Option<Input> {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(280.0, 220.0), egui::Sense::click());
    let painter = ui.painter_at(rect);
    let origin = rect.min;
    let p = |x: f32, y: f32| origin + egui::vec2(x, y);
    let pad = live.pad;
    let pressed = |input: Input| {
        pad.is_some_and(|pad| {
            is_input_pressed(
                &pad,
                input,
                trigger_threshold,
                left_dead_zone,
                right_dead_zone,
            )
        })
    };
    let glow_rect = |rect: egui::Rect, rounding: egui::CornerRadius, color: egui::Color32| {
        painter.rect_stroke(
            rect.expand(3.0),
            rounding,
            egui::Stroke::new(3.0_f32, color.gamma_multiply(0.20)),
            egui::StrokeKind::Inside,
        );
    };
    let glow_circle = |center: egui::Pos2, radius: f32, color: egui::Color32| {
        painter.circle_stroke(
            center,
            radius + 4.0,
            egui::Stroke::new(3.0_f32, color.gamma_multiply(0.20)),
        );
    };
    let mut hits: Vec<(Input, egui::Rect)> = Vec::new();
    let mut leaders: Vec<(bool, egui::Pos2)> = Vec::new();

    // Blueprint paper and grid.
    painter.rect_filled(
        rect,
        egui::CornerRadius::same(14),
        egui::Color32::from_rgb(20, 22, 28),
    );
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(14),
        egui::Stroke::new(1.0_f32, C_CARD_BORDER),
        egui::StrokeKind::Inside,
    );
    for x in (0..280).step_by(20) {
        painter.line_segment(
            [p(x as f32, 0.0), p(x as f32, 220.0)],
            egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(4)),
        );
    }
    for y in (0..220).step_by(20) {
        painter.line_segment(
            [p(0.0, y as f32), p(280.0, y as f32)],
            egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(4)),
        );
    }

    let body_fill = egui::Color32::from_rgb(31, 34, 42);
    let body_stroke = egui::Stroke::new(1.2_f32, egui::Color32::from_rgb(70, 76, 90));

    // Grips and body.
    let left_grip = egui::Rect::from_min_size(p(48.0, 118.0), egui::vec2(40.0, 88.0));
    let right_grip = egui::Rect::from_min_size(p(192.0, 118.0), egui::vec2(40.0, 88.0));
    for grip in [left_grip, right_grip] {
        painter.rect_filled(
            grip.translate(egui::vec2(0.0, 5.0)).expand(2.0),
            egui::CornerRadius::same(22),
            egui::Color32::from_black_alpha(80),
        );
        painter.rect_filled(grip, egui::CornerRadius::same(22), body_fill);
        painter.rect_stroke(
            grip,
            egui::CornerRadius::same(22),
            body_stroke,
            egui::StrokeKind::Inside,
        );
        painter.line_segment(
            [
                grip.center_top() + egui::vec2(0.0, 12.0),
                grip.center_bottom() - egui::vec2(0.0, 14.0),
            ],
            egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(10)),
        );
    }
    let body = egui::Rect::from_min_max(p(38.0, 42.0), p(242.0, 162.0));
    painter.rect_filled(
        body.translate(egui::vec2(0.0, 5.0)).expand(3.0),
        egui::CornerRadius::same(36),
        egui::Color32::from_black_alpha(90),
    );
    painter.rect_filled(body, egui::CornerRadius::same(36), body_fill);
    painter.rect_stroke(
        body,
        egui::CornerRadius::same(36),
        body_stroke,
        egui::StrokeKind::Inside,
    );
    painter.line_segment(
        [p(72.0, 48.0), p(208.0, 48.0)],
        egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(16)),
    );

    // LT / RT shoulders.
    for (input, rect, label) in [
        (
            Input::LeftTrigger,
            egui::Rect::from_min_size(p(40.0, 22.0), egui::vec2(50.0, 16.0)),
            "LT",
        ),
        (
            Input::RightTrigger,
            egui::Rect::from_min_size(p(190.0, 22.0), egui::vec2(50.0, 16.0)),
            "RT",
        ),
    ] {
        let on = pressed(input);
        let color = if on { C_GOOD } else { C_ACCENT };
        if on {
            glow_rect(rect, egui::CornerRadius::same(7), C_GOOD);
        }
        painter.rect_filled(
            rect,
            egui::CornerRadius::same(7),
            color.gamma_multiply(0.16),
        );
        painter.rect_stroke(
            rect,
            egui::CornerRadius::same(7),
            egui::Stroke::new(1.2_f32, color.gamma_multiply(0.7)),
            egui::StrokeKind::Inside,
        );
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(8.5),
            color,
        );
        hits.push((input, rect.expand(3.0)));
        leaders.push((true, rect.center()));
    }

    // LB / RB bumpers.
    for (input, rect, label) in [
        (
            Input::LeftShoulder,
            egui::Rect::from_min_size(p(54.0, 44.0), egui::vec2(46.0, 13.0)),
            "LB",
        ),
        (
            Input::RightShoulder,
            egui::Rect::from_min_size(p(180.0, 44.0), egui::vec2(46.0, 13.0)),
            "RB",
        ),
    ] {
        let on = pressed(input);
        let color = if on { C_GOOD } else { C_DIM };
        if on {
            glow_rect(rect, egui::CornerRadius::same(6), C_GOOD);
        }
        painter.rect_filled(
            rect,
            egui::CornerRadius::same(6),
            egui::Color32::from_rgb(38, 42, 51),
        );
        painter.rect_stroke(
            rect,
            egui::CornerRadius::same(6),
            egui::Stroke::new(1.0_f32, if on { C_GOOD } else { C_CARD_BORDER }),
            egui::StrokeKind::Inside,
        );
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(7.5),
            color,
        );
        hits.push((input, rect.expand(3.0)));
        leaders.push((true, rect.center()));
    }

    // D-pad cross and its four arms.
    let dpad = p(76.0, 132.0);
    painter.rect_filled(
        egui::Rect::from_center_size(dpad, egui::vec2(34.0, 10.0)),
        egui::CornerRadius::same(3),
        egui::Color32::from_rgb(38, 42, 51),
    );
    painter.rect_filled(
        egui::Rect::from_center_size(dpad, egui::vec2(10.0, 34.0)),
        egui::CornerRadius::same(3),
        egui::Color32::from_rgb(38, 42, 51),
    );
    painter.rect_stroke(
        egui::Rect::from_center_size(dpad, egui::vec2(34.0, 10.0)),
        egui::CornerRadius::same(3),
        egui::Stroke::new(1.0_f32, C_CARD_BORDER),
        egui::StrokeKind::Inside,
    );
    painter.rect_stroke(
        egui::Rect::from_center_size(dpad, egui::vec2(10.0, 34.0)),
        egui::CornerRadius::same(3),
        egui::Stroke::new(1.0_f32, C_CARD_BORDER),
        egui::StrokeKind::Inside,
    );
    for (input, offset, glyph) in [
        (Input::DPadUp, egui::vec2(0.0, -12.0), "▲"),
        (Input::DPadDown, egui::vec2(0.0, 12.0), "▼"),
        (Input::DPadLeft, egui::vec2(-12.0, 0.0), "◀"),
        (Input::DPadRight, egui::vec2(12.0, 0.0), "▶"),
    ] {
        let center = dpad + offset;
        let arm = egui::Rect::from_center_size(center, egui::vec2(10.0, 10.0));
        let on = pressed(input);
        if on {
            glow_rect(arm, egui::CornerRadius::same(2), C_GOOD);
            painter.rect_filled(
                arm,
                egui::CornerRadius::same(2),
                C_GOOD.gamma_multiply(0.55),
            );
        }
        painter.text(
            center,
            egui::Align2::CENTER_CENTER,
            glyph,
            egui::FontId::proportional(6.0),
            if on { C_ON_ACCENT } else { C_DIM },
        );
        hits.push((input, arm.expand(4.0)));
        leaders.push((true, center));
    }

    // Back / Guide / Start pills between the sticks.
    for (input, x, label) in [
        (Input::Back, 113.0, "BK"),
        (Input::Guide, 133.0, "G"),
        (Input::Start, 153.0, "ST"),
    ] {
        let pill = egui::Rect::from_min_size(p(x, 58.0), egui::vec2(18.0, 10.0));
        let on = pressed(input);
        if on {
            glow_rect(pill, egui::CornerRadius::same(5), C_GOOD);
        }
        painter.rect_filled(
            pill,
            egui::CornerRadius::same(5),
            if on {
                C_GOOD.gamma_multiply(0.30)
            } else {
                egui::Color32::from_rgb(38, 42, 51)
            },
        );
        painter.rect_stroke(
            pill,
            egui::CornerRadius::same(5),
            egui::Stroke::new(1.0_f32, if on { C_GOOD } else { C_CARD_BORDER }),
            egui::StrokeKind::Inside,
        );
        painter.text(
            pill.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(5.5),
            if on { C_GOOD } else { C_DIM },
        );
        hits.push((input, pill.expand(2.0)));
    }

    // Left and right sticks, shifted by the live deflection.
    let (left_x, left_y) = pad.map_or((0.0, 0.0), |pad| {
        (
            (pad.sThumbLX as f32 / 32767.0).clamp(-1.0, 1.0),
            (pad.sThumbLY as f32 / 32767.0).clamp(-1.0, 1.0),
        )
    });
    let (right_x, right_y) = pad.map_or((0.0, 0.0), |pad| {
        (
            (pad.sThumbRX as f32 / 32767.0).clamp(-1.0, 1.0),
            (pad.sThumbRY as f32 / 32767.0).clamp(-1.0, 1.0),
        )
    });
    for (input, thumb, center, dx, dy, label) in [
        (
            Input::LeftStick,
            Input::LeftThumb,
            p(94.0, 88.0),
            left_x,
            left_y,
            "L3",
        ),
        (
            Input::RightStick,
            Input::RightThumb,
            p(190.0, 132.0),
            right_x,
            right_y,
            "R3",
        ),
    ] {
        let on = pressed(input);
        let thumb_on = pressed(thumb);
        if on || thumb_on {
            glow_circle(center, 19.0, C_GOOD);
        }
        painter.circle_filled(center, 19.0, egui::Color32::from_rgb(24, 27, 33));
        painter.circle_stroke(
            center,
            19.0,
            egui::Stroke::new(
                1.4_f32,
                if on || thumb_on {
                    C_GOOD
                } else {
                    C_CARD_BORDER
                },
            ),
        );
        let inner = center + egui::vec2(dx * 6.0, -dy * 6.0);
        painter.circle_filled(inner, 10.0, egui::Color32::from_rgb(52, 57, 69));
        painter.circle_stroke(
            inner,
            10.0,
            egui::Stroke::new(
                1.2_f32,
                if on {
                    C_ACCENT
                } else {
                    egui::Color32::from_rgb(85, 92, 108)
                },
            ),
        );
        painter.circle_filled(inner, 2.5, if on { C_ACCENT } else { C_DIM });
        painter.text(
            center + egui::vec2(0.0, 28.0),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(6.5),
            if thumb_on { C_GOOD } else { C_DIM },
        );
        hits.push((
            input,
            egui::Rect::from_center_size(center, egui::vec2(40.0, 40.0)),
        ));
        let thumb_badge =
            egui::Rect::from_center_size(center + egui::vec2(0.0, 28.0), egui::vec2(18.0, 10.0));
        hits.push((thumb, thumb_badge.expand(2.0)));
        leaders.push((
            input == Input::LeftStick,
            center
                - egui::vec2(
                    if input == Input::LeftStick {
                        19.0
                    } else {
                        -19.0
                    },
                    0.0,
                ),
        ));
    }

    // ABXY cluster.
    for (input, offset, label, color) in [
        (
            Input::Y,
            egui::vec2(0.0, -20.0),
            "Y",
            egui::Color32::from_rgb(241, 196, 15),
        ),
        (Input::A, egui::vec2(0.0, 20.0), "A", C_GOOD),
        (Input::X, egui::vec2(-20.0, 0.0), "X", C_INFO),
        (Input::B, egui::vec2(20.0, 0.0), "B", C_BAD),
    ] {
        let center = p(202.0, 78.0) + offset;
        let on = pressed(input);
        if on {
            glow_circle(center, 9.0, C_GOOD);
        }
        painter.circle_filled(
            center,
            9.0,
            color.gamma_multiply(if on { 1.0 } else { 0.72 }),
        );
        painter.circle_stroke(
            center,
            9.0,
            egui::Stroke::new(
                1.2_f32,
                if on {
                    C_GOOD
                } else {
                    color.gamma_multiply(0.9)
                },
            ),
        );
        painter.text(
            center,
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(9.0),
            C_ON_ACCENT,
        );
        hits.push((
            input,
            egui::Rect::from_center_size(center, egui::vec2(22.0, 22.0)),
        ));
        leaders.push((false, center));
    }

    // Leader lines and their little blueprint dots.
    let spine_color = egui::Color32::from_white_alpha(16);
    painter.line_segment(
        [p(6.0, 24.0), p(6.0, 198.0)],
        egui::Stroke::new(1.0_f32, spine_color),
    );
    painter.line_segment(
        [p(274.0, 24.0), p(274.0, 198.0)],
        egui::Stroke::new(1.0_f32, spine_color),
    );
    for (left, target) in leaders {
        let start = if left {
            p(6.0, target.y - origin.y)
        } else {
            p(274.0, target.y - origin.y)
        };
        painter.line_segment(
            [start, target],
            egui::Stroke::new(1.0_f32, C_ACCENT.gamma_multiply(0.18)),
        );
        painter.circle_filled(start, 1.8, C_ACCENT.gamma_multiply(0.45));
    }

    // Hover highlight and a readable label at the bottom.
    let hovered = response.hover_pos().and_then(|pos| {
        hits.iter()
            .rev()
            .find(|(_, rect)| rect.contains(pos))
            .map(|(input, _)| *input)
    });
    if let Some(input) = hovered {
        if let Some((_, rect)) = hits.iter().rev().find(|(i, _)| *i == input) {
            painter.rect_stroke(
                *rect,
                egui::CornerRadius::same(5),
                egui::Stroke::new(1.0_f32, C_TEXT.gamma_multiply(0.7)),
                egui::StrokeKind::Inside,
            );
        }
        let label_rect = egui::Rect::from_center_size(
            egui::pos2(rect.center().x, rect.bottom() - 14.0),
            egui::vec2(160.0, 17.0),
        );
        painter.rect_filled(
            label_rect,
            egui::CornerRadius::same(8),
            egui::Color32::from_black_alpha(190),
        );
        painter.text(
            label_rect.center(),
            egui::Align2::CENTER_CENTER,
            format_input(input, lang),
            egui::FontId::proportional(9.5),
            C_TEXT,
        );
    }

    if response.clicked() {
        response.interact_pointer_pos().and_then(|pos| {
            hits.iter()
                .rev()
                .find(|(_, rect)| rect.contains(pos))
                .map(|(input, _)| *input)
        })
    } else {
        None
    }
}

/// The LB + RB window layer, drawn as a live window being moved and resized.
///
/// Returns true when the user asked to jump to the full window settings page.
fn window_mode_diagram(ui: &mut egui::Ui, lang: GuiLang, live: &Live) -> bool {
    let width = ui.available_width().clamp(320.0, 640.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 250.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let pad = live.pad;
    let window_held =
        pad.is_some_and(|pad| pad.wButtons & 0x0100 != 0 && pad.wButtons & 0x0200 != 0);
    let (rx, ry) = pad.map_or((0.0, 0.0), |pad| {
        (
            (pad.sThumbRX as f32 / 32767.0).clamp(-1.0, 1.0),
            (pad.sThumbRY as f32 / 32767.0).clamp(-1.0, 1.0),
        )
    });
    let (lx, ly) = pad.map_or((0.0, 0.0), |pad| {
        (
            (pad.sThumbLX as f32 / 32767.0).clamp(-1.0, 1.0),
            (pad.sThumbLY as f32 / 32767.0).clamp(-1.0, 1.0),
        )
    });

    painter.rect_filled(
        rect,
        egui::CornerRadius::same(14),
        egui::Color32::from_rgb(20, 22, 28),
    );
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(14),
        egui::Stroke::new(1.0_f32, C_CARD_BORDER),
        egui::StrokeKind::Inside,
    );
    for x in (0..(width as i32)).step_by(20) {
        painter.line_segment(
            [
                rect.min + egui::vec2(x as f32, 0.0),
                rect.min + egui::vec2(x as f32, 250.0),
            ],
            egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(4)),
        );
    }

    // A live status pill at the top.
    let status = if window_held {
        t(
            "● LB + RB active — move with the right stick, resize with the left",
            "● LB + RB نشط — حرّك بالعصا اليمنى وغيّر الحجم باليسرى",
            lang,
        )
    } else {
        t(
            "Hold LB + RB on the controller to try it live",
            "اضغط LB + RB على يد التحكم لتجربته مباشرة",
            lang,
        )
    };
    let status_color = if window_held { C_GOOD } else { C_DIM };
    let status_rect = egui::Rect::from_center_size(
        egui::pos2(rect.center().x, rect.top() + 20.0),
        egui::vec2((width - 24.0).min(430.0), 22.0),
    );
    painter.rect_filled(
        status_rect,
        egui::CornerRadius::same(11),
        status_color.gamma_multiply(0.12),
    );
    painter.rect_stroke(
        status_rect,
        egui::CornerRadius::same(11),
        egui::Stroke::new(1.0_f32, status_color.gamma_multiply(0.5)),
        egui::StrokeKind::Inside,
    );
    painter.text(
        status_rect.center(),
        egui::Align2::CENTER_CENTER,
        &status,
        egui::FontId::proportional(10.0),
        status_color,
    );

    let badge_w = (width * 0.24).clamp(96.0, 150.0);
    let window_w = (width - 2.0 * badge_w - 42.0).max(120.0);
    let window_h = 112.0;
    let window_rect = egui::Rect::from_center_size(
        egui::pos2(
            rect.center().x + if window_held { rx * 10.0 } else { 0.0 },
            rect.center().y + 12.0 + if window_held { -ry * 8.0 } else { 0.0 },
        ),
        egui::vec2(
            window_w
                + if window_held {
                    ly.abs().max(lx.abs()) * 14.0
                } else {
                    0.0
                },
            window_h + if window_held { ly.abs() * 10.0 } else { 0.0 },
        ),
    );

    // Window shadow, frame, title bar and resize handle.
    painter.rect_filled(
        window_rect.translate(egui::vec2(0.0, 5.0)).expand(2.0),
        egui::CornerRadius::same(10),
        egui::Color32::from_black_alpha(100),
    );
    painter.rect_filled(
        window_rect,
        egui::CornerRadius::same(10),
        egui::Color32::from_rgb(32, 35, 44),
    );
    painter.rect_stroke(
        window_rect,
        egui::CornerRadius::same(10),
        egui::Stroke::new(1.5_f32, if window_held { C_WINDOW } else { C_CARD_BORDER }),
        egui::StrokeKind::Inside,
    );
    let title_bar =
        egui::Rect::from_min_size(window_rect.min, egui::vec2(window_rect.width(), 20.0));
    painter.rect_filled(
        title_bar,
        egui::CornerRadius {
            nw: 10,
            ne: 10,
            sw: 0,
            se: 0,
        },
        egui::Color32::from_rgb(42, 46, 58),
    );
    for (i, color) in [C_BAD, C_WARN, C_GOOD].into_iter().enumerate() {
        painter.circle_filled(
            title_bar.left_center() + egui::vec2(12.0 + i as f32 * 10.0, 0.0),
            3.0,
            color.gamma_multiply(0.85),
        );
    }
    painter.text(
        title_bar.center(),
        egui::Align2::CENTER_CENTER,
        t("Window", "نافذة", lang),
        egui::FontId::proportional(9.0),
        C_DIM,
    );
    let handle = window_rect.right_bottom() - egui::vec2(13.0, 13.0);
    painter.line_segment(
        [handle, handle + egui::vec2(9.0, 0.0)],
        egui::Stroke::new(1.5_f32, C_WINDOW.gamma_multiply(0.8)),
    );
    painter.line_segment(
        [handle + egui::vec2(0.0, 5.0), handle + egui::vec2(9.0, 5.0)],
        egui::Stroke::new(1.5_f32, C_WINDOW.gamma_multiply(0.8)),
    );

    // Snap hints around the window.
    for (glyph, offset, color) in [
        (
            "←",
            egui::vec2(-window_rect.width() / 2.0 - 16.0, 0.0),
            C_WARN,
        ),
        (
            "→",
            egui::vec2(window_rect.width() / 2.0 + 16.0, 0.0),
            C_WARN,
        ),
        (
            "↑",
            egui::vec2(0.0, -window_rect.height() / 2.0 - 14.0),
            C_WARN,
        ),
        (
            "↓",
            egui::vec2(0.0, window_rect.height() / 2.0 + 14.0),
            C_WARN,
        ),
    ] {
        painter.text(
            window_rect.center() + offset,
            egui::Align2::CENTER_CENTER,
            glyph,
            egui::FontId::proportional(11.0),
            color.gamma_multiply(0.8),
        );
    }

    let badges: Vec<(String, String, egui::Color32)> = vec![
        (
            t("R stick · Move", "العصا اليمنى · تحريك", lang),
            t(
                "Move the window under the pointer",
                "حرّك النافذة تحت المؤشر",
                lang,
            ),
            C_INFO,
        ),
        (
            t("A · Pin", "A · تثبيت", lang),
            t(
                "Keep this window always on top",
                "أبقِ هذه النافذة في المقدمة دائماً",
                lang,
            ),
            C_GOOD,
        ),
        (
            t("B · Close", "B · إغلاق", lang),
            t(
                "Close the window under the pointer",
                "أغلق النافذة تحت المؤشر",
                lang,
            ),
            C_BAD,
        ),
        (
            t("D-pad · Snap", "الأسهم · محاذاة", lang),
            t(
                "Snap left/right or maximize/minimize",
                "محاذاة يمين/يسار أو تكبير/تصغير",
                lang,
            ),
            C_WARN,
        ),
        (
            t("L stick · Resize", "العصا اليسرى · تغيير الحجم", lang),
            t(
                "Resize the window under the pointer",
                "غيّر حجم النافذة تحت المؤشر",
                lang,
            ),
            C_INFO,
        ),
        (
            t("X · Roll up", "X · طي", lang),
            t(
                "Roll the window up to its title bar",
                "اطوِ النافذة إلى شريط العنوان",
                lang,
            ),
            C_ACCENT,
        ),
        (
            t("Y · Transparency", "Y · الشفافية", lang),
            t("Cycle the window transparency", "بدّل شفافية النافذة", lang),
            C_WINDOW,
        ),
        (
            t("Start · Maximize", "Start · تكبير", lang),
            t(
                "Maximize or restore the window",
                "كبّر النافذة أو استعد حجمها",
                lang,
            ),
            C_GOOD,
        ),
    ];
    let mut hovered_badge: Option<usize> = None;
    for (index, (label, description, color)) in badges.iter().enumerate() {
        let column = index / 4;
        let row = index % 4;
        let x = if column == 0 {
            rect.left() + 12.0
        } else {
            rect.right() - 12.0 - badge_w
        };
        let y = rect.top() + 52.0 + row as f32 * 34.0;
        let badge = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(badge_w, 24.0));
        let badge_response = ui.interact(
            badge,
            ui.id().with(("window_badge", index)),
            egui::Sense::click(),
        );
        let hot = badge_response.hovered();
        if hot {
            hovered_badge = Some(index);
        }
        painter.rect_filled(
            badge,
            egui::CornerRadius::same(7),
            if hot {
                color.gamma_multiply(0.22)
            } else {
                egui::Color32::from_rgb(30, 33, 41)
            },
        );
        painter.rect_stroke(
            badge,
            egui::CornerRadius::same(7),
            egui::Stroke::new(1.0_f32, if hot { *color } else { C_CARD_BORDER }),
            egui::StrokeKind::Inside,
        );
        painter.text(
            badge.center(),
            egui::Align2::CENTER_CENTER,
            label.as_str(),
            egui::FontId::proportional(9.0),
            if hot { *color } else { C_TEXT },
        );
        let anchor = if column == 0 {
            badge.right_center()
        } else {
            badge.left_center()
        };
        let target = if column == 0 {
            window_rect.left_center()
        } else {
            window_rect.right_center()
        };
        painter.line_segment(
            [anchor, target],
            egui::Stroke::new(1.0_f32, color.gamma_multiply(0.18)),
        );
        let _ = badge_response.on_hover_text(description.as_str());
    }

    if let Some(index) = hovered_badge {
        let (_, description, color) = &badges[index];
        ui.label(
            egui::RichText::new(description.as_str())
                .color(*color)
                .small(),
        );
    } else {
        ui.label(
            egui::RichText::new(t(
                "Hover a control to see what it does in Window Mode.",
                "مرّر فوق أي زر لمعرفة وظيفته في وضع النوافذ.",
                lang,
            ))
            .color(C_DIM)
            .small(),
        );
    }
    let mut open = false;
    ui.horizontal_wrapped(|ui| {
        let button = egui::Button::new(
            egui::RichText::new(t("Open Window settings →", "فتح إعدادات النوافذ ←", lang))
                .strong()
                .color(egui::Color32::WHITE),
        )
        .fill(C_WINDOW.gamma_multiply(0.75));
        if ui.add(button).clicked() {
            open = true;
        }
        pill(ui, "AltSnap", C_WINDOW);
        if window_held {
            pill(ui, &t("● LB + RB held", "● LB + RB مضغوط", lang), C_GOOD);
        }
    });
    open
}

/// Live pointer-speed curve: deflection across the bottom, pointer speed up
/// the side, with the dead, cruise, fine-movement and saturation zones shaded.
fn stick_curve_graph(
    ui: &mut egui::Ui,
    lang: GuiLang,
    mouse: &crate::config::MouseSettings,
    dead_zone: u16,
    pad: Option<crate::win32::XINPUT_GAMEPAD>,
) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(260.0, 130.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(
        rect,
        egui::CornerRadius::same(10),
        egui::Color32::from_rgb(20, 22, 28),
    );
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(10),
        egui::Stroke::new(1.0_f32, C_CARD_BORDER),
        egui::StrokeKind::Inside,
    );
    let plot = egui::Rect::from_min_max(
        rect.min + egui::vec2(12.0, 12.0),
        rect.max - egui::vec2(12.0, 22.0),
    );
    let x_of = |value: f32| plot.left() + (value.clamp(0.0, 32767.0) / 32767.0) * plot.width();
    let dead = dead_zone as f32;
    let cruise = mouse.modifier_zone.clamp(0.0, 32767.0);
    let max_zone = mouse.max_zone.clamp(1.0, 32767.0);
    let fine = mouse.altsnap_zone.clamp(0.0, 32767.0);
    let max_speed = ((mouse.speed + mouse.acceleration) * 1.6).max(1.0);

    // Zone bands.
    for (from, to, color) in [
        (0.0, dead, C_BAD),
        (cruise, max_zone, C_INFO),
        (
            if mouse.altsnap_enabled {
                fine
            } else {
                max_zone
            },
            max_zone,
            C_GOOD,
        ),
        (max_zone, 32767.0, C_ACCENT),
    ] {
        let left = x_of(from);
        let right = x_of(to);
        if right > left {
            painter.rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(left, plot.top()),
                    egui::pos2(right, plot.bottom()),
                ),
                egui::CornerRadius::ZERO,
                color.gamma_multiply(0.10),
            );
        }
    }

    // Horizontal speed grid.
    for step in 0..=4 {
        let y = plot.bottom() - step as f32 / 4.0 * plot.height();
        painter.line_segment(
            [egui::pos2(plot.left(), y), egui::pos2(plot.right(), y)],
            egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(8)),
        );
    }
    for (value, color) in [
        (dead, C_BAD),
        (cruise, C_INFO),
        (max_zone, C_ACCENT),
        (
            if mouse.altsnap_enabled {
                fine
            } else {
                max_zone
            },
            C_GOOD,
        ),
    ] {
        let x = x_of(value);
        painter.extend(egui::Shape::dashed_line(
            &[egui::pos2(x, plot.top()), egui::pos2(x, plot.bottom())],
            egui::Stroke::new(1.0_f32, color.gamma_multiply(0.35)),
            4.0,
            4.0,
        ));
    }

    let speed_at =
        |deflection: f32| crate::engine::pointer_preview_speed(deflection, mouse, dead_zone);

    let points: Vec<egui::Pos2> = (0..=120)
        .map(|step| {
            let deflection = step as f32 / 120.0 * 32767.0;
            egui::pos2(
                x_of(deflection),
                plot.bottom() - (speed_at(deflection) / max_speed).clamp(0.0, 1.0) * plot.height(),
            )
        })
        .collect();
    painter.add(egui::Shape::line(
        points,
        egui::Stroke::new(2.0_f32, C_ACCENT),
    ));

    // Axis labels.
    painter.text(
        plot.left_bottom() + egui::vec2(0.0, 12.0),
        egui::Align2::CENTER_CENTER,
        "0%",
        egui::FontId::proportional(8.0),
        C_DIM,
    );
    painter.text(
        plot.right_bottom() + egui::vec2(0.0, 12.0),
        egui::Align2::CENTER_CENTER,
        "100%",
        egui::FontId::proportional(8.0),
        C_DIM,
    );
    painter.text(
        plot.left_top() + egui::vec2(2.0, -1.0),
        egui::Align2::LEFT_TOP,
        format!("{:.0} px/s", max_speed),
        egui::FontId::proportional(8.0),
        C_DIM,
    );
    painter.text(
        plot.left_top() + egui::vec2(2.0, 9.0),
        egui::Align2::LEFT_TOP,
        t("Speed", "السرعة", lang),
        egui::FontId::proportional(8.0),
        C_DIM,
    );

    // The live deflection line and glowing dot.
    if let Some(pad) = pad {
        let deflection = (pad.sThumbLX as f32).hypot(pad.sThumbLY as f32);
        let x = x_of(deflection);
        painter.extend(egui::Shape::dashed_line(
            &[egui::pos2(x, plot.top()), egui::pos2(x, plot.bottom())],
            egui::Stroke::new(1.2_f32, C_GOOD.gamma_multiply(0.6)),
            3.0,
            3.0,
        ));
        let y = plot.bottom() - (speed_at(deflection) / max_speed).clamp(0.0, 1.0) * plot.height();
        let dot = egui::pos2(x, y);
        painter.circle_filled(dot, 5.0, C_GOOD);
        painter.circle_stroke(
            dot,
            8.0,
            egui::Stroke::new(2.0_f32, C_GOOD.gamma_multiply(0.35)),
        );
        painter.text(
            egui::pos2(x, plot.top() + 2.0),
            egui::Align2::CENTER_TOP,
            format!("{:.0}%", deflection / 327.67),
            egui::FontId::proportional(8.0),
            C_GOOD,
        );
    }

    // Legend under the graph.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (color, label) in [
            (C_BAD, t("Deadzone", "منطقة الخمول", lang)),
            (C_INFO, t("Cruise", "الاندفاع", lang)),
            (C_GOOD, t("Fine", "دقيقة", lang)),
            (C_ACCENT, t("Max", "التشبع", lang)),
        ] {
            ui.label(egui::RichText::new("●").color(color).size(9.0));
            ui.label(egui::RichText::new(label).color(C_DIM).size(10.0));
        }
        if pad.is_none() {
            ui.label(
                egui::RichText::new(t(
                    "· connect a controller for live deflection",
                    "· وصّل يد التحكم لعرض الانحراف المباشر",
                    lang,
                ))
                .color(C_DIM)
                .size(10.0),
            );
        }
    });
}

/// Map an egui logical key onto the app's Windows virtual-key abstraction.
fn key_from_egui(key: egui::Key) -> Option<Key> {
    use egui::Key as E;
    Some(match key {
        E::A => Key::A,
        E::B => Key::B,
        E::C => Key::C,
        E::D => Key::D,
        E::E => Key::E,
        E::F => Key::F,
        E::G => Key::G,
        E::H => Key::H,
        E::I => Key::I,
        E::J => Key::J,
        E::K => Key::K,
        E::L => Key::L,
        E::M => Key::M,
        E::N => Key::N,
        E::O => Key::O,
        E::P => Key::P,
        E::Q => Key::Q,
        E::R => Key::R,
        E::S => Key::S,
        E::T => Key::T,
        E::U => Key::U,
        E::V => Key::V,
        E::W => Key::W,
        E::X => Key::X,
        E::Y => Key::Y,
        E::Z => Key::Z,
        E::Num0 => Key::D0,
        E::Num1 => Key::D1,
        E::Num2 => Key::D2,
        E::Num3 => Key::D3,
        E::Num4 => Key::D4,
        E::Num5 => Key::D5,
        E::Num6 => Key::D6,
        E::Num7 => Key::D7,
        E::Num8 => Key::D8,
        E::Num9 => Key::D9,
        E::F1 => Key::F1,
        E::F2 => Key::F2,
        E::F3 => Key::F3,
        E::F4 => Key::F4,
        E::F5 => Key::F5,
        E::F6 => Key::F6,
        E::F7 => Key::F7,
        E::F8 => Key::F8,
        E::F9 => Key::F9,
        E::F10 => Key::F10,
        E::F11 => Key::F11,
        E::F12 => Key::F12,
        E::ArrowLeft => Key::Left,
        E::ArrowRight => Key::Right,
        E::ArrowUp => Key::Up,
        E::ArrowDown => Key::Down,
        E::Home => Key::Home,
        E::End => Key::End,
        E::PageUp => Key::PageUp,
        E::PageDown => Key::PageDown,
        E::Insert => Key::Insert,
        E::Delete => Key::Delete,
        E::Enter => Key::Enter,
        E::Escape => Key::Escape,
        E::Space => Key::Space,
        E::Tab => Key::Tab,
        E::Backspace => Key::Backspace,
        E::Comma => Key::OemComma,
        E::Period => Key::OemPeriod,
        E::Minus => Key::OemMinus,
        E::Plus | E::Equals => Key::OemPlus,
        E::Semicolon | E::Colon => Key::OemSemicolon,
        E::Slash | E::Questionmark => Key::OemQuestion,
        E::Backslash | E::Pipe => Key::OemPipe,
        E::OpenBracket => Key::OemOpenBrackets,
        E::CloseBracket => Key::OemCloseBrackets,
        E::Backtick => Key::Oemtilde,
        _ => return None,
    })
}

/// Read the newest physical key press and turn it into a single key or a chord.
///
/// Held modifiers are emitted first so `Ctrl + Shift + K` becomes the same
/// `Action::Combo` shape the shortcut library uses.
fn recorded_keys(ctx: &egui::Context) -> Option<Vec<Key>> {
    ctx.input(|input| {
        for event in &input.events {
            if let egui::Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } = event
            {
                if *key == egui::Key::Escape {
                    continue;
                }
                let Some(main) = key_from_egui(*key) else {
                    continue;
                };
                let mut keys = Vec::new();
                if modifiers.ctrl {
                    keys.push(Key::LControl);
                }
                if modifiers.shift {
                    keys.push(Key::LShift);
                }
                if modifiers.alt {
                    keys.push(Key::LMenu);
                }
                if modifiers.mac_cmd || (modifiers.command && !modifiers.ctrl) {
                    keys.push(Key::LWin);
                }
                if !keys.contains(&main) {
                    keys.push(main);
                }
                return Some(keys);
            }
        }
        None
    })
}

/// A large role card used by the stick section of Action Studio.
fn stick_role_card(
    ui: &mut egui::Ui,
    rtl: bool,
    label: &str,
    icon: &str,
    accent: egui::Color32,
    selected: bool,
) -> bool {
    let button = egui::Button::new(
        egui::RichText::new(format!("{icon}\n{label}"))
            .size(13.0)
            .color(if selected { accent } else { C_TEXT }),
    )
    .fill(if selected {
        accent.gamma_multiply(0.16)
    } else {
        C_CARD
    })
    .stroke(egui::Stroke::new(
        if selected { 1.6_f32 } else { 1.0_f32 },
        if selected { accent } else { C_CARD_BORDER },
    ))
    .corner_radius(egui::CornerRadius::same(12))
    .min_size(egui::vec2(126.0, 70.0));
    ui.with_layout(
        egui::Layout::top_down(if rtl {
            egui::Align::Max
        } else {
            egui::Align::Min
        }),
        |ui| ui.add(button).clicked(),
    )
    .inner
}

/// One clickable card in the two-column action library.
fn action_library_card(
    ui: &mut egui::Ui,
    lang: GuiLang,
    group: ActionGroup,
    en: &str,
    ar_str: &str,
    selected: bool,
) -> bool {
    let accent = group.color();
    let label = t(en, ar_str, lang);
    let frame = egui::Frame::NONE
        .fill(if selected {
            accent.gamma_multiply(0.14)
        } else {
            C_CARD
        })
        .stroke(egui::Stroke::new(
            if selected { 1.4_f32 } else { 1.0_f32 },
            if selected { accent } else { C_CARD_BORDER },
        ))
        .corner_radius(egui::CornerRadius::same(9))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let rtl = lang == GuiLang::Ar;
            let layout = if rtl {
                egui::Layout::right_to_left(egui::Align::Center)
            } else {
                egui::Layout::left_to_right(egui::Align::Center)
            };
            let row_height = ui.spacing().interact_size.y.max(20.0);
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), row_height),
                layout,
                |ui| {
                    ui.label(egui::RichText::new("●").color(accent).size(9.0));
                    ui.label(egui::RichText::new(label).size(12.5).strong());
                },
            );
            ui.with_layout(
                egui::Layout::top_down(if rtl {
                    egui::Align::Max
                } else {
                    egui::Align::Min
                }),
                |ui| {
                    ui.label(
                        egui::RichText::new(group.title(lang))
                            .size(10.0)
                            .color(C_DIM),
                    );
                },
            );
        });
    let response = frame.response.interact(egui::Sense::click());
    if response.hovered() {
        ui.painter().rect_stroke(
            response.rect,
            egui::CornerRadius::same(9),
            egui::Stroke::new(1.0_f32, accent),
            egui::StrokeKind::Inside,
        );
    }
    response.clicked()
}

/// A small category-filter pill.
fn filter_pill(
    ui: &mut egui::Ui,
    label: &str,
    color: egui::Color32,
    selected: bool,
) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).size(11.0).color(if selected {
            color
        } else {
            C_DIM
        }))
        .fill(if selected {
            color.gamma_multiply(0.16)
        } else {
            egui::Color32::TRANSPARENT
        })
        .stroke(egui::Stroke::new(
            1.0_f32,
            if selected {
                color.gamma_multiply(0.7)
            } else {
                C_CARD_BORDER
            },
        ))
        .corner_radius(egui::CornerRadius::same(16)),
    )
}

/// A checkbox whose box sits on the reading side (right in RTL).
fn check_row(ui: &mut egui::Ui, rtl: bool, value: &mut bool, label: &str) -> bool {
    let layout = if rtl {
        egui::Layout::right_to_left(egui::Align::Center)
    } else {
        egui::Layout::left_to_right(egui::Align::Center)
    };
    let row_height = ui.spacing().interact_size.y;
    let mut changed = false;
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), row_height), layout, |ui| {
        if ui.checkbox(value, "").changed() {
            changed = true;
        }
        let label = ui.add(egui::Label::new(label).sense(egui::Sense::click()));
        if label.clicked() {
            *value = !*value;
            changed = true;
        }
    });
    changed
}

/// The layer selector pill at the top of the Buttons page.
fn layer_pill(
    ui: &mut egui::Ui,
    label: &str,
    accent: egui::Color32,
    selected: bool,
    live: bool,
) -> egui::Response {
    let text = if live {
        format!("● {label}")
    } else {
        label.to_string()
    };
    ui.add(
        egui::Button::new(
            egui::RichText::new(text)
                .size(12.0)
                .strong()
                .color(if selected { accent } else { C_TEXT }),
        )
        .fill(if selected {
            accent.gamma_multiply(0.18)
        } else {
            egui::Color32::TRANSPARENT
        })
        .stroke(egui::Stroke::new(
            if selected { 1.4_f32 } else { 1.0_f32 },
            if selected { accent } else { C_CARD_BORDER },
        ))
        .corner_radius(egui::CornerRadius::same(18)),
    )
}

/// Which modifier (if any) a layer's bindings live under.
fn layer_modifier(layer: ButtonsLayerTab) -> Option<Modifier> {
    match layer {
        ButtonsLayerTab::SecondLayer => Some(Modifier::Back),
        ButtonsLayerTab::Base | ButtonsLayerTab::WindowMode => None,
    }
}

/// Does a catalog entry pass the Action Studio's category and text filters?
///
/// Search is deliberately bilingual: an Arabic UI should be searchable with
/// Arabic words, and an English one with English words, regardless of the
/// language the window is currently showing.
fn action_matches(
    group: ActionGroup,
    en: &str,
    ar_str: &str,
    filter: Option<ActionGroup>,
    query: &str,
) -> bool {
    if filter.is_some_and(|wanted| wanted != group) {
        return false;
    }
    let query = query.trim();
    if query.is_empty() {
        return true;
    }
    en.to_lowercase().contains(&query.to_lowercase()) || ar_str.contains(query)
}

/// A glyph for the stick role cards, by position in [`stick_actions`].
fn stick_icon(index: usize) -> &'static str {
    match index {
        0 => "🖱",
        1 => "🎡",
        2 => "🪟",
        3 => "↔",
        _ => "⛔",
    }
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
            .unwrap_or(SettingsPage::Home);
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
        self.working.profile_revision = self.working.profile_revision.wrapping_add(1);
        self.working.bindings = bindings;
        if clear_name {
            self.working.active_profile.clear();
        } else {
            self.working.active_profile = stem.to_string();
        }
        self.active_profile = stem.to_string();
        if self.commit() {
            let (en, ar_str) = (
                format!("Profile '{stem}' activated"),
                format!("تم تفعيل البروفايل '{stem}'"),
            );
            self.say(&en, &ar_str);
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
                | SettingsPage::Home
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
            ui.add_space(14.0);
            for page in SettingsPage::ALL {
                let selected = self.page == page;
                let text = if self.lang == GuiLang::Ar {
                    format!("{}  {}", page.title(self.lang), page.icon())
                } else {
                    format!("{}  {}", page.icon(), page.title(self.lang))
                };
                let label = egui::RichText::new(&text).size(15.5).color(if selected {
                    C_ON_ACCENT
                } else {
                    C_TEXT
                });
                let button = egui::Button::new(label)
                    .fill(if selected {
                        C_ACCENT
                    } else {
                        egui::Color32::TRANSPARENT
                    })
                    .stroke(egui::Stroke::NONE)
                    .min_size(egui::vec2(ui.available_width(), 36.0));
                let response = ui
                    .push_id(("page-navigation", page), |ui| ui.add(button))
                    .inner;
                #[cfg(test)]
                self.nav_test_rects.push((page, response.rect));
                if response.clicked() {
                    self.page = page;
                    if page == SettingsPage::Keyboard {
                        self.learned_words = crate::predict::learned_count(
                            &crate::predict::memory_path_for(&self.config_path),
                        );
                    }
                }
            }
            ui.add_space(18.0);
            let (text, color) = self.mode_text(live);
            pill(ui, &text, color);
            if live.connected && !live.name.is_empty() {
                ui.label(
                    egui::RichText::new(format!("🎮 {}", live.name))
                        .small()
                        .color(C_DIM),
                );
            }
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
            ui.add_space(14.0);
            ui.label(
                egui::RichText::new(self.tr("Language", "اللغة"))
                    .small()
                    .color(C_DIM),
            );
            let mut chosen = None;
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.spacing_mut().button_padding = egui::vec2(6.0, 2.0);
                let layout = if self.lang == GuiLang::Ar {
                    egui::Layout::right_to_left(egui::Align::Center)
                } else {
                    egui::Layout::left_to_right(egui::Align::Center)
                };
                ui.with_layout(layout, |ui| {
                    for (setting, label) in [
                        ("auto", self.tr("Auto", "تلقائي")),
                        ("en", "English".to_string()),
                        ("ar", ar("العربية")),
                    ] {
                        let on = self.working.gui_language.eq_ignore_ascii_case(setting);
                        let button = ui.selectable_label(on, egui::RichText::new(label).size(12.0));
                        let button = if setting == "auto" {
                            button.on_hover_text(self.tr("Same as Windows", "مثل ويندوز"))
                        } else {
                            button
                        };
                        if button.clicked() {
                            chosen = Some(setting);
                        }
                    }
                });
            });
            if let Some(setting) = chosen {
                self.set_language(setting);
            }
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

    fn page_home(&mut self, ui: &mut egui::Ui, live: &Live) {
        let lang = self.lang;
        let (mode, color) = self.mode_text(live);
        card(
            ui,
            lang,
            &mode,
            &self.tr(
                "Live state of the background app",
                "الحالة المباشرة للبرنامج في الخلفية",
            ),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    let connection = if !live.connected {
                        t("No controller", "لا توجد يد تحكم", lang)
                    } else if live.name.is_empty() {
                        t("Controller connected", "يد التحكم متصلة", lang)
                    } else {
                        format!("🎮 {}", live.name)
                    };
                    pill(ui, &connection, if live.connected { C_GOOD } else { C_DIM });
                    pill(
                        ui,
                        &format!("{}: {}", t("Profile", "البروفايل", lang), live.profile),
                        C_ACCENT,
                    );
                    pill(
                        ui,
                        &format!("{} {}", t("Slot", "المنفذ", lang), live.slot),
                        C_INFO,
                    );
                    if live.connected && live.wired {
                        pill(ui, &format!("🔌 {}", t("Wired", "سلكية", lang)), C_GOOD);
                    } else if let Some(level) = live.battery.filter(|_| live.connected) {
                        let c = if level <= 1 { C_WARN } else { C_GOOD };
                        pill(ui, &format!("🔋 {}", battery_text(level, lang)), c);
                    }
                    let _ = color;
                });
            },
        );

        let conflicts = crate::config::binding_conflicts(&self.working.bindings);
        if !conflicts.is_empty() {
            let second = modifier_prefix(&self.working.bindings);
            card(
                ui,
                lang,
                &t("⚠ Button conflicts", "⚠ تعارض في الأزرار", lang),
                &t(
                    "Only the first of these bindings works. Fix them on the Buttons page.",
                    "يعمل أول تعيين فقط من هذه. أصلحها من صفحة الأزرار.",
                    lang,
                ),
                |ui| {
                    for (input, modifier) in &conflicts {
                        let prefix = if modifier.is_some() {
                            second.as_str()
                        } else {
                            ""
                        };
                        ui.label(
                            egui::RichText::new(format!("{prefix}{}", format_input(*input, lang)))
                                .color(C_WARN),
                        );
                    }
                },
            );
        }

        card(
            ui,
            lang,
            &t("Your controller", "أزرار يد التحكم", lang),
            &t("What each button does right now", "وظيفة كل زر الآن", lang),
            |ui| {
                for input in INPUT_ORDER
                    .iter()
                    .chain([Input::LeftStick, Input::RightStick].iter())
                {
                    if let Some(b) = self
                        .working
                        .bindings
                        .iter()
                        .find(|b| b.input == *input && b.modifier.is_none())
                    {
                        let action = if matches!(b.action, Action::Modifier(_)) {
                            t(
                                "Hold for the second layer",
                                "اضغط مطولاً للوظائف الإضافية",
                                lang,
                            )
                        } else {
                            format_action(&b.action, lang)
                        };
                        row(ui, lang, &format_input(*input, lang), "", |ui| {
                            ui.label(egui::RichText::new(action).color(C_ACCENT));
                        });
                    }
                }
                ui.separator();
                row(ui, lang, "Back + Start", "", |ui| {
                    ui.label(
                        egui::RichText::new(t(
                            "Turn desktop control on/off",
                            "تشغيل/إيقاف التحكم المكتبي",
                            lang,
                        ))
                        .color(C_ACCENT),
                    );
                });
                row(
                    ui,
                    lang,
                    &t("Hold Guide 2.5 s", "اضغط Guide مطولاً 2.5 ث", lang),
                    "",
                    |ui| {
                        ui.label(
                            egui::RichText::new(t(
                                "Turn the controller off",
                                "إطفاء يد التحكم",
                                lang,
                            ))
                            .color(C_ACCENT),
                        );
                    },
                );
            },
        );
    }

    fn page_tutorial(&mut self, ui: &mut egui::Ui, live: &Live) {
        let lang = self.lang;
        if let Some(pad) = live.pad {
            tutorial_progress(&pad, &mut self.tutorial);
        }
        let done = self.tutorial.iter().filter(|d| **d).count();
        card(ui, lang, &t("Welcome to Reverse Controller", "أهلاً بك في Reverse Controller", lang), &t(
            "Your controller now works as a mouse and keyboard. Try each step below; it ticks itself off when you do it.",
            "يد التحكم تعمل الآن كماوس وكيبورد. جرّب كل خطوة بالأسفل، وستُعلَّم تلقائياً عند تنفيذها.",
            lang,
        ), |ui| {
            if live.pad.is_none() {
                ui.label(egui::RichText::new(t("Connect a controller to begin.", "وصّل يد التحكم للبدء.", lang)).color(C_WARN));
            }
            ui.add(
                egui::ProgressBar::new(done as f32 / TUTORIAL_STEPS as f32)
                    .fill(C_ACCENT)
                    .text(format!("{done} / {TUTORIAL_STEPS}")),
            );
        });
        let steps: [(&str, &str, &str, &str); TUTORIAL_STEPS] = [
            (
                "Move the pointer",
                "حرّك المؤشر",
                "Push the left stick in any direction.",
                "ادفع العصا اليسرى في أي اتجاه.",
            ),
            (
                "Click",
                "انقر",
                "Press A to left-click (X right-clicks).",
                "اضغط A للنقر الأيسر، وX للنقر الأيمن.",
            ),
            (
                "Scroll",
                "مرّر",
                "Push the right stick up or down.",
                "ادفع العصا اليمنى للأعلى أو الأسفل.",
            ),
            (
                "Aim precisely",
                "صوّب بدقة",
                "Hold LT while moving the left stick to slow the pointer.",
                "اضغط LT وأنت تحرك العصا اليسرى لإبطاء المؤشر.",
            ),
            (
                "Type",
                "اكتب",
                "Press L3 (click the left stick) to open the keyboard; B closes it.",
                "اضغط على العصا اليسرى L3 لفتح الكيبورد، وB لإغلاقه.",
            ),
            (
                "Quick menu",
                "القائمة السريعة",
                "Hold Back and press R3 for volume, desktop, screenshot and more.",
                "اضغط Back مطولاً ثم R3 للصوت وسطح المكتب ولقطة الشاشة وغيرها.",
            ),
        ];
        for (i, (en, ar_title, en_help, ar_help)) in steps.iter().enumerate() {
            let ok = self.tutorial[i];
            let mark = if ok { "✅" } else { "⬜" };
            let title = format!("{mark}  {}. {}", i + 1, t(en, ar_title, lang));
            row(ui, lang, &title, &t(en_help, ar_help, lang), |ui| {
                if ok {
                    pill(ui, &t("Done", "تم", lang), C_GOOD);
                }
            });
            ui.add_space(4.0);
        }
        if done == TUTORIAL_STEPS {
            card(
                ui,
                lang,
                &t("🎉 You're all set", "🎉 أصبحت جاهزاً", lang),
                "",
                |ui| {
                    ui.label(t(
                    "Two things to remember: Back + Start turns desktop control on or off (games get the controller back), and holding Guide for 2.5 seconds turns a wireless controller off.",
                    "شيئان للتذكر: Back + Start يشغّل أو يوقف التحكم المكتبي (وتعود اليد للألعاب)، والضغط المطوّل على Guide لمدة 2.5 ثانية يطفئ اليد اللاسلكية.",
                    lang,
                ));
                },
            );
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(t("↺ Start over", "↺ البدء من جديد", lang))
                .clicked()
            {
                self.tutorial = [false; TUTORIAL_STEPS];
            }
            if ui
                .button(t("Every button →", "كل الأزرار ←", lang))
                .clicked()
            {
                self.page = SettingsPage::Home;
            }
        });
    }

    fn page_pointer(&mut self, ui: &mut egui::Ui, live: &Live) {
        let lang = self.lang;
        card(
            ui,
            lang,
            &t("Presets", "إعدادات جاهزة", lang),
            &t(
                "Speed and acceleration only; the rest of the page is left as it is",
                "السرعة والتسارع فقط؛ بقية الصفحة تبقى كما هي",
                lang,
            ),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (en, ar_str, speed, accel) in [
                        ("🎯 Precision", "🎯 دقيق", 450.0, 200.0),
                        ("⚖ Balanced", "⚖ متوازن", 1100.0, 800.0),
                        ("🖥 Large display", "🖥 شاشات كبيرة", 1800.0, 1200.0),
                        ("🚀 Fast", "🚀 سريع", 2400.0, 1800.0),
                    ] {
                        if ui.button(t(en, ar_str, lang)).clicked() {
                            let m = &mut self.working.mouse;
                            m.speed = speed;
                            m.acceleration = accel;
                        }
                    }
                });
            },
        );
        card(
            ui,
            lang,
            &t("Live response curve", "منحنى الاستجابة المباشر", lang),
            &t(
                "Stick deflection on the bottom, pointer speed up the side. The dot is the left stick right now.",
                "انحراف العصا في الأسفل، وسرعة المؤشر على الجانب. النقطة هي العصا اليسرى الآن.",
                lang,
            ),
            |ui| {
                stick_curve_graph(
                    ui,
                    lang,
                    &self.working.mouse,
                    self.working.controller.left_stick_dead_zone,
                    live.pad,
                );
            },
        );
        let m = &mut self.working.mouse;
        card(ui, lang, &t("Speed", "السرعة", lang), "", |ui| {
            row(
                ui,
                lang,
                &t("Pointer speed", "سرعة المؤشر", lang),
                &t(
                    "Pixels per second at full tilt",
                    "بكسل في الثانية عند أقصى ميل",
                    lang,
                ),
                |ui| {
                    ui.add(egui::Slider::new(&mut m.speed, 50.0..=3000.0).suffix(" px/s"));
                },
            );
            row(
                ui,
                lang,
                &t("Acceleration", "التسارع", lang),
                &t(
                    "Extra speed pushed onto the pointer while the stick stays near the edge",
                    "سرعة إضافية تُضاف للمؤشر ما دامت العصا قرب الحافة",
                    lang,
                ),
                |ui| {
                    ui.add(egui::Slider::new(&mut m.acceleration, 0.0..=8000.0).suffix(" px/s"));
                },
            );
            row(
                ui,
                lang,
                &t("Acceleration starts at", "يبدأ التسارع عند", lang),
                &t(
                    "Of full deflection; below it the pointer keeps its base speed",
                    "من أقصى ميل؛ وتحته يحافظ المؤشر على سرعته الأساسية",
                    lang,
                ),
                |ui| {
                    ui.add(
                        egui::Slider::new(&mut m.acceleration_threshold, 0.0..=1.0)
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                    );
                },
            );
            row(
                ui,
                lang,
                &t("Horizontal speed", "السرعة الأفقية", lang),
                &t("0 = same as pointer speed", "0 = مثل سرعة المؤشر", lang),
                |ui| {
                    ui.add(
                        egui::DragValue::new(&mut m.speed_x)
                            .speed(10.0)
                            .range(0.0..=4000.0)
                            .suffix(" px/s"),
                    );
                },
            );
            row(
                ui,
                lang,
                &t("Vertical speed", "السرعة العمودية", lang),
                &t("0 = same as pointer speed", "0 = مثل سرعة المؤشر", lang),
                |ui| {
                    ui.add(
                        egui::DragValue::new(&mut m.speed_y)
                            .speed(10.0)
                            .range(0.0..=4000.0)
                            .suffix(" px/s"),
                    );
                },
            );
        });
        card(ui, lang, &t("Precision", "الدقة", lang), "", |ui| {
            row(
                ui,
                lang,
                &t("Sniper mode (LT)", "وضع القناص (LT)", lang),
                &t(
                    "Squeeze LT to slow the pointer for small targets",
                    "اضغط LT لإبطاء المؤشر للأهداف الصغيرة",
                    lang,
                ),
                |ui| {
                    toggle(ui, &mut m.sniper_enabled);
                },
            );
            if m.sniper_enabled {
                row(
                    ui,
                    lang,
                    &t(
                        "Sniper speed at full squeeze",
                        "سرعة القناص عند الضغط الكامل",
                        lang,
                    ),
                    &t("Of the pointer speed", "من سرعة المؤشر", lang),
                    |ui| {
                        ui.add(
                            egui::Slider::new(&mut m.sniper_scale, 0.05..=0.8)
                                .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                        );
                    },
                );
            }
            row(
                ui,
                lang,
                &t("Smart pointer", "المؤشر الذكي", lang),
                &t(
                    "Slows down over links and buttons; a full push still sweeps past",
                    "يبطئ فوق الروابط والأزرار؛ الدفع الكامل يمر بسرعة",
                    lang,
                ),
                |ui| {
                    toggle(ui, &mut m.smart_pointer);
                },
            );
            if m.smart_pointer {
                row(
                    ui,
                    lang,
                    &t("Speed over a link or button", "السرعة فوق رابط أو زر", lang),
                    &t("Of the pointer speed", "من سرعة المؤشر", lang),
                    |ui| {
                        ui.add(
                            egui::Slider::new(&mut m.smart_pointer_speed, 0.15..=0.9)
                                .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                        );
                    },
                );
            }
            row(
                ui,
                lang,
                &t(
                    "Fine movement at full tilt",
                    "حركة دقيقة عند أقصى ميل",
                    lang,
                ),
                &t(
                    "Pushing the stick all the way becomes fine movement",
                    "دفع العصا للنهاية يتحول لحركة دقيقة",
                    lang,
                ),
                |ui| {
                    toggle(ui, &mut m.altsnap_enabled);
                },
            );
            if m.altsnap_enabled {
                row(
                    ui,
                    lang,
                    &t("Starts at", "يبدأ عند", lang),
                    &t("Of full deflection", "من أقصى ميل", lang),
                    |ui| {
                        ui.add(
                            egui::Slider::new(&mut m.altsnap_zone, 1000.0..=32000.0)
                                .custom_formatter(|v, _| stick_pct(v)),
                        );
                    },
                );
                row(
                    ui,
                    lang,
                    &t("Fine movement speed", "سرعة الحركة الدقيقة", lang),
                    &t("Of the pointer speed", "من سرعة المؤشر", lang),
                    |ui| {
                        ui.add(
                            egui::Slider::new(&mut m.altsnap_speed, 0.05..=1.0)
                                .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                        );
                    },
                );
            }
        });
        card(
            ui,
            lang,
            &t("Stick curve", "منحنى العصا", lang),
            &t(
                "Advanced shaping of the stick response",
                "تشكيل متقدم لاستجابة العصا",
                lang,
            ),
            |ui| {
                row(
                    ui,
                    lang,
                    &t("8-way gate near centre", "قفل 8 اتجاهات قرب المركز", lang),
                    &t(
                        "Stops slow diagonal drift; 0 = free analog",
                        "يمنع الانحراف القطري البطيء؛ 0 = حركة حرة",
                        lang,
                    ),
                    |ui| {
                        ui.add(egui::Slider::new(&mut m.diagonal_range, 0.0..=100.0).suffix("%"));
                    },
                );
                row(
                    ui,
                    lang,
                    &t("Cruise zone", "منطقة الاندفاع", lang),
                    &t(
                        "Holding past this speeds up over time; 0 = the whole stick",
                        "التثبيت بعدها يزيد السرعة تدريجياً؛ 0 = العصا كلها",
                        lang,
                    ),
                    |ui| {
                        ui.add(
                            egui::Slider::new(&mut m.modifier_zone, 0.0..=32767.0)
                                .custom_formatter(|v, _| stick_pct(v)),
                        );
                    },
                );
                row(
                    ui,
                    lang,
                    &t("Max zone", "منطقة التشبع", lang),
                    &t(
                        "Deflection that counts as full speed",
                        "الميل الذي يُعتبر سرعة كاملة",
                        lang,
                    ),
                    |ui| {
                        ui.add(
                            egui::Slider::new(&mut m.max_zone, 8000.0..=32767.0)
                                .custom_formatter(|v, _| stick_pct(v)),
                        );
                    },
                );
            },
        );
        card(ui, lang, &t("Scrolling", "التمرير", lang), "", |ui| {
            row(
                ui,
                lang,
                &t("Scroll speed", "سرعة التمرير", lang),
                &t(
                    "Wheel ticks per second at full tilt",
                    "نبضات العجلة في الثانية عند أقصى ميل",
                    lang,
                ),
                |ui| {
                    ui.add(egui::Slider::new(&mut m.wheel_speed, 0.0..=20000.0).suffix(" ticks/s"));
                },
            );
            row(
                ui,
                lang,
                &t("Horizontal scroll speed", "سرعة التمرير الأفقي", lang),
                &t("0 = 80% of scroll speed", "0 = 80% من سرعة التمرير", lang),
                |ui| {
                    ui.add(
                        egui::DragValue::new(&mut m.wheel_speed_x)
                            .speed(10.0)
                            .range(0.0..=20000.0)
                            .suffix(" ticks/s"),
                    );
                },
            );
            row(
                ui,
                lang,
                &t("Vertical scroll speed", "سرعة التمرير العمودي", lang),
                &t("0 = same as scroll speed", "0 = مثل سرعة التمرير", lang),
                |ui| {
                    ui.add(
                        egui::DragValue::new(&mut m.wheel_speed_y)
                            .speed(10.0)
                            .range(0.0..=20000.0)
                            .suffix(" ticks/s"),
                    );
                },
            );
            row(
                ui,
                lang,
                &t("Lock to 4 directions", "تثبيت على 4 اتجاهات", lang),
                &t(
                    "Scroll straight up/down or left/right",
                    "تمرير مستقيم للأعلى/الأسفل أو اليمين/اليسار",
                    lang,
                ),
                |ui| {
                    toggle(ui, &mut m.scroll_four_way);
                },
            );
            row(
                ui,
                lang,
                &t("Invert vertical scrolling", "عكس التمرير العمودي", lang),
                &t(
                    "Turn on if pushing up scrolls down",
                    "فعّلها إذا كان الدفع للأعلى ينزل الصفحة",
                    lang,
                ),
                |ui| {
                    toggle(ui, &mut m.scroll_flip_y);
                },
            );
        });
    }

    fn page_altsnap(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        let s = &mut self.working.altsnap;

        card(
            ui,
            lang,
            &t("Window Management", "إدارة النوافذ", lang),
            &t(
                "Move, resize, snap and arrange windows with the controller",
                "تحريك وتغيير حجم ومحاذاة وترتيب النوافذ بيد التحكم",
                lang,
            ),
            |ui| {
                row(ui, lang, &t("Window control", "التحكم بالنوافذ", lang),
                &t("Hold LB + RB: right stick moves, left stick resizes, D-pad snaps. The same move and resize can also be bound to the second layer",
                   "اضغط LB + RB معاً: العصا اليمنى للتحريك، واليسرى لتغيير الحجم، والأسهم للمحاذاة. ويمكن أيضاً تعيين التحريك وتغيير الحجم على الوظائف الإضافية", lang), |ui| {
                toggle(ui, &mut s.enabled);
            });
                if s.enabled {
                    row(ui, lang, &t("Let a physical mouse & keyboard use window control too", "السماح للماوس ولوحة المفاتيح بالتحكم بالنوافذ أيضاً", lang),
                    &t("Off = controller only. Leave off if you already run AltSnap or PowerToys", "معطّل = يد التحكم فقط. اتركه معطّلاً إذا كنت تستخدم AltSnap أو PowerToys", lang), |ui| {
                    toggle(ui, &mut s.allow_physical_input);
                });
                    if s.allow_physical_input {
                        row(ui, lang, &t("Mouse activation modifier", "زر التفعيل للماوس", lang),
                        &t("Keyboard key held while clicking or dragging with the mouse (Alt is the AltSnap default)", "الزر المضغوط على لوحة المفاتيح أثناء النقر أو السحب بالماوس (Alt هو الافتراضي)", lang), |ui| {
                        egui::ComboBox::from_id_salt("altsnap_mod_select")
                            .selected_text(&s.modifier)
                            .show_ui(ui, |ui| {
                                for m in ["Alt", "Win", "Ctrl", "Shift"] {
                                    if ui.selectable_label(s.modifier == m, m).clicked() {
                                        s.modifier = m.to_string();
                                    }
                                }
                            });
                    });
                    }
                }
            },
        );

        ui.add_enabled_ui(s.enabled, |ui| {
            card(ui, lang, &t("Magnetic Edge Snapping", "المحاذاة المغناطيسية للحواف", lang),
                &t("Snap windows cleanly to monitor boundaries during move or resize", "محاذاة النوافذ بسلاسة مع حواف الشاشة أثناء السحب أو تغيير الحجم", lang), |ui| {
                row(ui, lang, &t("Snap to Screen Edges", "محاذاة لحواف الشاشة", lang),
                    &t("Windows snap to monitor borders (Aero Snap)", "تلتصق النوافذ بحواف الشاشة بدقة", lang), |ui| {
                    toggle(ui, &mut s.snap_to_edges);
                });
                if s.snap_to_edges {
                    row(ui, lang, &t("Snapping Distance", "مسافة المحاذاة", lang),
                        &t("Distance in pixels before edge snaps (0 = off)", "المسافة بالبكسل للالتصاق بالحافة (0 = معطل)", lang), |ui| {
                        ui.add(egui::Slider::new(&mut s.snap_distance, 0..=50).suffix(" px"));
                    });
                    row(ui, lang, &t("Maximize on Top Drag", "تكبير عند السحب للأعلى", lang),
                        &t("Physical mouse only: dragging a window to the top of the monitor maximizes it", "للماوس فقط: سحب النافذة لأعلى الشاشة يكبرها لملء الشاشة", lang), |ui| {
                        toggle(ui, &mut s.auto_maximize);
                    });
                }
            });

            card(ui, lang, &t("Transparency", "الشفافية", lang), "", |ui| {
                row(ui, lang, &t("Transparency Step", "خطوة الشفافية", lang),
                    &t("Percentage delta when cycling window opacity (e.g. 20%)", "نسبة تغيير شفافية النافذة في كل تبديل", lang), |ui| {
                    ui.add(egui::Slider::new(&mut s.transparency_step, 5..=50).suffix("%"));
                });
            });
        });

        card(
            ui,
            lang,
            &t("Window Shortcuts Reference", "دليل اختصارات النوافذ", lang),
            "",
            |ui| {
                ui.label(t(
                "• Hold LB + RB: window mode — right stick moves, left stick resizes\n\
                 • Window mode: A pin · B close · X roll up · Y cycle transparency · Start maximize/restore\n\
                 • Window mode: D-pad ←/→ snap left/right · ↑/↓ maximize/minimize\n\
                 • Second layer: right stick / left stick move / resize without leaving the desktop layer\n\
                 • Bind any button to pin, roll up, transparency, quadrant snap, close or minimize\n\
                 • Physical mouse (when enabled): modifier + drag moves, right-drag resizes, wheel changes transparency",
                "• اضغط LB + RB معاً: وضع النوافذ — العصا اليمنى للتحريك والعصا اليسرى لتغيير الحجم\n\
                 • في وضع النوافذ: A تثبيت · B إغلاق · X طي · Y تبديل الشفافية · Start تكبير/استعادة\n\
                 • في وضع النوافذ: الأسهم ←/→ محاذاة يسار/يمين · ↑/↓ تكبير/تصغير\n\
                 • الوظائف الإضافية: العصا اليمنى/اليسرى للتحريك/تغيير الحجم دون مغادرة طبقة سطح المكتب\n\
                 • يمكن تعيين أي زر للتثبيت أو الطي أو الشفافية أو محاذاة الزوايا أو الإغلاق أو التصغير\n\
                 • الماوس (عند تفعيله): زر التعديل + السحب للتحريك، والسحب الأيمن لتغيير الحجم، والعجلة للشفافية",
                lang
            ));
            },
        );
    }

    fn page_controller(&mut self, ui: &mut egui::Ui, live: &Live) {
        let lang = self.lang;
        card(
            ui,
            lang,
            &t("Supported controllers", "أيادي التحكم المدعومة", lang),
            &t("No extra drivers needed", "بدون تعريفات إضافية", lang),
            |ui| {
                for (name, how) in [
                    (
                        "Xbox Series / One / 360",
                        t(
                            "XInput, with vibration and battery",
                            "XInput مع الاهتزاز والبطارية",
                            lang,
                        ),
                    ),
                    (
                        "PlayStation 5 (DualSense, Edge)",
                        t(
                            "Analog triggers; PS = Guide",
                            "زنادات تناظرية؛ زر PS = Guide",
                            lang,
                        ),
                    ),
                    (
                        "PlayStation 4 (DualShock 4)",
                        t(
                            "Analog triggers; PS = Guide",
                            "زنادات تناظرية؛ زر PS = Guide",
                            lang,
                        ),
                    ),
                    (
                        "Nintendo Switch Pro",
                        t(
                            "Buttons by position (bottom = A)",
                            "الأزرار حسب مكانها (السفلي = A)",
                            lang,
                        ),
                    ),
                    (
                        &*t(
                            "Other USB / Bluetooth gamepads",
                            "أيادٍ أخرى USB / بلوتوث",
                            lang,
                        ),
                        t("Standard layout", "التخطيط القياسي", lang),
                    ),
                ] {
                    row(ui, lang, name, "", |ui| {
                        ui.label(egui::RichText::new(how).color(C_DIM));
                    });
                }
                ui.label(egui::RichText::new(t(
                "An Xbox-type pad is used first when several are connected. Vibration and battery level are available on Xbox-type pads only.",
                "عند توصيل أكثر من يد تُستخدم يد Xbox أولاً. الاهتزاز ومستوى البطارية متاحان في أيادي Xbox فقط.",
                lang,
            )).small().color(C_DIM));
            },
        );

        card(
            ui,
            lang,
            &t("Live input", "الإدخال المباشر", lang),
            &if live.name.is_empty() {
                t(
                    "Press buttons and move the sticks to test them",
                    "اضغط الأزرار وحرك العصي لاختبارها",
                    lang,
                )
            } else {
                format!(
                    "{} · {}",
                    live.name,
                    t(
                        "press buttons and move the sticks",
                        "اضغط الأزرار وحرك العصي",
                        lang
                    )
                )
            },
            |ui| {
                let Some(pad) = live.pad else {
                    ui.label(
                        egui::RichText::new(t(
                            "Connect a controller to see its input.",
                            "وصّل يد التحكم لرؤية الإدخال.",
                            lang,
                        ))
                        .color(C_DIM),
                    );
                    return;
                };
                ui.horizontal_wrapped(|ui| {
                    let b = pad.wButtons;
                    for (name, bit) in [
                        ("A", 0x1000),
                        ("B", 0x2000),
                        ("X", 0x4000),
                        ("Y", 0x8000),
                        ("LB", 0x0100),
                        ("RB", 0x0200),
                        ("L3", 0x0040),
                        ("R3", 0x0080),
                        ("↑", 0x0001),
                        ("↓", 0x0002),
                        ("←", 0x0004),
                        ("→", 0x0008),
                        ("Back", 0x0020),
                        ("Start", 0x0010),
                        ("Guide", 0x0400),
                    ] {
                        let down = b & bit != 0;
                        pill(ui, name, if down { C_ACCENT } else { C_DIM });
                    }
                });
                ui.add_space(6.0);
                for (name, value) in [("LT", pad.bLeftTrigger), ("RT", pad.bRightTrigger)] {
                    ui.horizontal(|ui| {
                        ui.label(name);
                        ui.add(
                            egui::ProgressBar::new(value as f32 / 255.0)
                                .desired_width(260.0)
                                .fill(C_ACCENT)
                                .text(format!("{:.0}%", value as f32 / 2.55)),
                        );
                    });
                }
                // Always left stick on the left, like the physical controller.
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 180.0),
                    egui::Layout::left_to_right(egui::Align::Min),
                    |ui| {
                        stick_preview(
                            ui,
                            &t("Left stick", "العصا اليسرى", lang),
                            pad.sThumbLX,
                            pad.sThumbLY,
                            self.working.controller.left_stick_dead_zone,
                            lang,
                        );
                        stick_preview(
                            ui,
                            &t("Right stick", "العصا اليمنى", lang),
                            pad.sThumbRX,
                            pad.sThumbRY,
                            self.working.controller.right_stick_dead_zone,
                            lang,
                        );
                    },
                );
            },
        );

        self.mapping_card(ui);

        let slot = live.slot;
        card(
            ui,
            lang,
            &t("Drift calibration", "معايرة الانجراف", lang),
            &t(
                "Leave both sticks untouched for 4 seconds; we suggest dead zones",
                "اترك العصيين دون لمس 4 ثوانٍ وسنقترح مناطق الخمول",
                lang,
            ),
            |ui| {
                if let Some((started, _)) = &self.calibration {
                    ui.add(
                        egui::ProgressBar::new((started.elapsed().as_secs_f32() / 4.0).min(1.0))
                            .fill(C_ACCENT)
                            .text(t("Keep both sticks released", "اترك العصيين ثابتتين", lang)),
                    );
                    if ui.button(t("Cancel", "إلغاء", lang)).clicked() {
                        self.calibration = None;
                    }
                } else if ui
                    .add_enabled(
                        live.pad.is_some(),
                        accent_button(t("Measure stick drift", "قياس الانجراف", lang)),
                    )
                    .clicked()
                {
                    self.calibration_result = None;
                    self.calibration = Some((
                        Instant::now(),
                        crate::calibration::RestCalibration::new(slot),
                    ));
                }
                if let Some((_, [left, right])) = self.calibration_result {
                    ui.label(format!(
                        "{}: {left} · {right}",
                        t(
                            "Suggested dead zones (left · right)",
                            "مناطق الخمول المقترحة (يسار · يمين)",
                            lang
                        )
                    ));
                    if ui
                        .button(t(
                            "Use suggested dead zones",
                            "استخدام القيم المقترحة",
                            lang,
                        ))
                        .clicked()
                    {
                        self.working.controller.left_stick_dead_zone = left;
                        self.working.controller.right_stick_dead_zone = right;
                        self.calibration_result = None;
                    }
                }
            },
        );

        let c = &mut self.working.controller;
        card(
            ui,
            lang,
            &t("Sensitivity", "الحساسية", lang),
            "",
            |ui| {
                row(
                    ui,
                    lang,
                    &t("Left stick dead zone", "منطقة خمول العصا اليسرى", lang),
                    &t(
                        "Higher ignores more drift",
                        "القيمة الأعلى تتجاهل انجرافاً أكثر",
                        lang,
                    ),
                    |ui| {
                        ui.add(
                            egui::Slider::new(&mut c.left_stick_dead_zone, 0..=20000)
                                .custom_formatter(|v, _| stick_pct(v)),
                        );
                    },
                );
                row(
                    ui,
                    lang,
                    &t("Right stick dead zone", "منطقة خمول العصا اليمنى", lang),
                    &t(
                        "Higher ignores more drift",
                        "القيمة الأعلى تتجاهل انجرافاً أكثر",
                        lang,
                    ),
                    |ui| {
                        ui.add(
                            egui::Slider::new(&mut c.right_stick_dead_zone, 0..=20000)
                                .custom_formatter(|v, _| stick_pct(v)),
                        );
                    },
                );
                row(
                    ui,
                    lang,
                    &t("Trigger press point", "نقطة ضغط الزناد", lang),
                    &t(
                        "How far LT/RT must travel to count as pressed",
                        "المسافة اللازمة لاعتبار LT/RT مضغوطاً",
                        lang,
                    ),
                    |ui| {
                        ui.add(
                            egui::Slider::new(&mut c.trigger_threshold, 5..=250)
                                .custom_formatter(|v, _| trigger_pct(v)),
                        );
                    },
                );
                row(
                    ui,
                    lang,
                    &t("Controller slot", "منفذ يد التحكم", lang),
                    &t(
                        "Another connected pad is picked automatically",
                        "يتم اختيار يد أخرى متصلة تلقائياً",
                        lang,
                    ),
                    |ui| {
                        ui.add(egui::Slider::new(&mut c.controller_index, 0..=3));
                    },
                );
            },
        );
        card(
            ui,
            lang,
            &t("Feedback", "التنبيهات", lang),
            "",
            |ui| {
                row(
                    ui,
                    lang,
                    &t("Vibration feedback", "الاهتزاز عند الضغط", lang),
                    &t(
                        "Short taps on clicks and shortcuts",
                        "اهتزازات قصيرة عند النقر والاختصارات",
                        lang,
                    ),
                    |ui| {
                        toggle(ui, &mut self.working.controller.haptic_feedback);
                    },
                );
                row(
                    ui,
                    lang,
                    &t("Low battery warning", "تنبيه البطارية المنخفضة", lang),
                    &t(
                        "Notify once when a wireless pad runs low",
                        "تنبيه مرة واحدة عند انخفاض بطارية اليد اللاسلكية",
                        lang,
                    ),
                    |ui| {
                        toggle(ui, &mut self.working.low_battery_warning);
                    },
                );
            },
        );
    }

    /// Teach the app the buttons of a controller it does not know.
    fn mapping_card(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        if let Some((id, wizard)) = &mut self.wizard {
            match crate::gamepads::read_raw(*id) {
                Some(raw) => wizard.observe(&raw),
                None => {
                    self.wizard = None;
                    self.say(
                        "The controller was disconnected; mapping cancelled",
                        "انفصلت يد التحكم؛ أُلغي الربط",
                    );
                    return;
                }
            }
        }
        let mut finished = None;
        let mut cancel = false;
        card(ui, lang, &t("Map a controller's buttons", "ربط أزرار يد التحكم", lang), &t(
            "For a PlayStation, Switch or other gamepad whose buttons land in the wrong place. Xbox-type pads never need this.",
            "ليد PlayStation أو Switch أو أي يد أزرارها في غير مكانها. أيادي Xbox لا تحتاج هذا.",
            lang,
        ), |ui| {
            match &mut self.wizard {
                Some((_, wizard)) => {
                    let (done, total) = wizard.progress();
                    ui.label(egui::RichText::new(&wizard.name).strong());
                    ui.add(egui::ProgressBar::new(done as f32 / total as f32).fill(C_ACCENT).text(format!("{done} / {total}")));
                    match wizard.current() {
                        Some(step) => {
                            let (en, ar_str) = step.prompt();
                            let text = if wizard.waiting_for_release() {
                                t("✓ Got it. Let go of everything…", "✓ تم. اترك كل الأزرار…", lang)
                            } else {
                                t(en, ar_str, lang)
                            };
                            ui.label(egui::RichText::new(text).size(18.0).color(C_ACCENT));
                            ui.horizontal(|ui| {
                                if ui.button(t("Skip", "تخطَّ", lang)).clicked() {
                                    wizard.skip();
                                }
                                if ui.button(t("Cancel", "إلغاء", lang)).clicked() {
                                    cancel = true;
                                }
                            });
                        }
                        None => {
                            ui.label(egui::RichText::new(t("All buttons learned.", "تم تعلّم كل الأزرار.", lang)).color(C_GOOD));
                            ui.horizontal(|ui| {
                                if ui.add(accent_button(t("Save this layout", "حفظ هذا التخطيط", lang))).clicked() {
                                    finished = Some(crate::config::PadLayoutOverride {
                                        vendor: wizard.vendor,
                                        product: wizard.product,
                                        name: wizard.name.clone(),
                                        layout: wizard.layout(),
                                    });
                                }
                                if ui.button(t("Cancel", "إلغاء", lang)).clicked() {
                                    cancel = true;
                                }
                            });
                        }
                    }
                }
                None => {
                    if self.other_pads.is_empty() {
                        ui.label(egui::RichText::new(t("No PlayStation, Switch or other non-Xbox controller found.", "لم يتم العثور على يد PlayStation أو Switch أو غيرها.", lang)).color(C_DIM));
                    }
                    let mut start = None;
                    for dev in &self.other_pads {
                        let learned = self.working.custom_pad_layouts.iter().any(|o| o.vendor == dev.vendor && o.product == dev.product);
                        let help = if learned { t("Custom layout saved", "تخطيط مخصص محفوظ", lang) } else { format!("{:04X}:{:04X}", dev.vendor, dev.product) };
                        row(ui, lang, &dev.display_name(), &help, |ui| {
                            if ui.button(t("Map buttons", "ربط الأزرار", lang)).clicked() {
                                start = Some(dev.clone());
                            }
                        });
                    }
                    if let Some(dev) = start {
                        self.wizard = Some((dev.id, crate::gamepads::MapWizard::new(&dev)));
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(t("🔍 Find controllers", "🔍 البحث عن الأيادي", lang)).clicked() {
                            self.other_pads = crate::gamepads::list_models();
                        }
                        if !self.working.custom_pad_layouts.is_empty() && ui.button(t("Forget learned layouts", "حذف التخطيطات المحفوظة", lang)).clicked() {
                            self.working.custom_pad_layouts.clear();
                        }
                    });
                }
            }
        });
        if cancel {
            self.wizard = None;
        }
        if let Some(learned) = finished {
            self.working
                .custom_pad_layouts
                .retain(|o| !(o.vendor == learned.vendor && o.product == learned.product));
            self.working.custom_pad_layouts.push(learned);
            self.wizard = None;
            if self.commit() {
                self.say(
                    "Layout saved; the controller uses it now",
                    "تم حفظ التخطيط؛ اليد تستخدمه الآن",
                );
            }
        }
    }

    fn page_keyboard(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        let k = &mut self.working.keyboard;
        card(
            ui,
            lang,
            &t("Placement", "المكان والحجم", lang),
            "",
            |ui| {
                row(
                    ui,
                    lang,
                    &t("Position", "المكان", lang),
                    &t("Edge of the active monitor", "حافة الشاشة النشطة", lang),
                    |ui| {
                        use crate::config::KeyboardPosition as KP;
                        let options = [
                            (KP::Bottom, t("Bottom", "أسفل", lang)),
                            (KP::FloatBottom, t("Floating", "عائم", lang)),
                            (KP::Top, t("Top", "أعلى", lang)),
                            (KP::Left, t("Left", "يسار", lang)),
                            (KP::Right, t("Right", "يمين", lang)),
                            (KP::Custom, t("Where I left it", "آخر مكان وضعته فيه", lang)),
                        ];
                        let current = options
                            .iter()
                            .find(|(v, _)| *v == k.position)
                            .map(|(_, l)| l.clone())
                            .unwrap_or_default();
                        egui::ComboBox::from_id_salt("kb_pos")
                            .selected_text(current)
                            .width(200.0)
                            .show_ui(ui, |ui| {
                                for (v, label) in options {
                                    ui.selectable_value(&mut k.position, v, label);
                                }
                            });
                    },
                );
                row(
                    ui,
                    lang,
                    &t("Size preset", "أحجام جاهزة", lang),
                    "",
                    |ui| {
                        let options = [
                            (0.75, "Small", "صغير"),
                            (1.0, "Medium", "متوسط"),
                            (1.25, "Large", "كبير"),
                            (1.5, "Extra large", "كبير جدًا"),
                        ];
                        let selected = options
                            .iter()
                            .find(|(scale, _, _)| (k.scale - *scale).abs() < 0.001)
                            .map(|(_, en, ar)| t(en, ar, lang))
                            .unwrap_or_else(|| t("Custom", "مخصص", lang));
                        egui::ComboBox::from_id_salt("kb_size_preset")
                            .selected_text(selected)
                            .width(200.0)
                            .show_ui(ui, |ui| {
                                for (scale, en, ar) in options {
                                    ui.selectable_value(&mut k.scale, scale, t(en, ar, lang));
                                }
                            });
                    },
                );
                row(
                    ui,
                    lang,
                    &t("Custom size", "تخصيص الحجم", lang),
                    "",
                    |ui| {
                        ui.add(
                            egui::Slider::new(
                                &mut k.scale,
                                crate::config::KB_SCALE_MIN..=crate::config::KB_SCALE_MAX,
                            )
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                        );
                    },
                );
                row(
                    ui,
                    lang,
                    &t(
                        "Remember where I move it",
                        "تذكر المكان الذي أنقله إليه",
                        lang,
                    ),
                    &t(
                        "R3 or drag to move; kept after restart",
                        "R3 أو السحب للنقل؛ يبقى بعد إعادة التشغيل",
                        lang,
                    ),
                    |ui| {
                        toggle(ui, &mut k.remember_position);
                    },
                );
                if k.last_position.is_some() {
                    row(
                        ui,
                        lang,
                        &t("Saved position", "المكان المحفوظ", lang),
                        "",
                        |ui| {
                            if ui.button(t("Forget it", "نسيان المكان", lang)).clicked()
                            {
                                k.last_position = None;
                            }
                        },
                    );
                }
                row(
                    ui,
                    lang,
                    &t("Avoid the text cursor", "تجنب مؤشر الكتابة", lang),
                    &t(
                        "Move to the top when typing near the bottom",
                        "الانتقال للأعلى عند الكتابة قرب الأسفل",
                        lang,
                    ),
                    |ui| {
                        toggle(ui, &mut k.smart_caret_avoidance);
                    },
                );
            },
        );
        card(ui, lang, &t("Typing", "الكتابة", lang), "", |ui| {
            row(
                ui,
                lang,
                &t(
                    "Open with controller clicks",
                    "الفتح بنقرات الكنترولر",
                    lang,
                ),
                &t(
                    "Click a text box with A; physical mouse clicks do not open it",
                    "انقر حقل نص بزر A؛ الماوس الأصلي لا يفتح الكيبورد",
                    lang,
                ),
                |ui| {
                    toggle(ui, &mut self.working.vk_auto_show);
                },
            );
            row(
                ui,
                lang,
                &t("Start in Arabic", "البدء بالعربية", lang),
                &t(
                    "Otherwise follows the Windows input language",
                    "وإلا يتبع لغة الإدخال في ويندوز",
                    lang,
                ),
                |ui| {
                    toggle(ui, &mut self.working.keyboard.start_arabic);
                },
            );
            row(
                ui,
                lang,
                &t(
                    "Split keyboard by default",
                    "الكيبورد المنقسم افتراضياً",
                    lang,
                ),
                &t(
                    "Both sticks move cursors; LT/RT type. L3+R3 switches",
                    "العصيان تحركان المؤشرين وLT/RT للكتابة. L3+R3 للتبديل",
                    lang,
                ),
                |ui| {
                    toggle(ui, &mut self.working.keyboard.split_mode);
                },
            );
            row(
                ui,
                lang,
                &t("Show controls when opened", "عرض الاختصارات عند الفتح", lang),
                "",
                |ui| {
                    toggle(ui, &mut self.working.keyboard.show_hints_on_open);
                },
            );
            row(
                ui,
                lang,
                &t("Sound effects", "المؤثرات الصوتية", lang),
                &t(
                    "Key clicks and menu sounds",
                    "نقرات المفاتيح وأصوات القوائم",
                    lang,
                ),
                |ui| {
                    toggle(ui, &mut self.working.keyboard.mechanical_sfx);
                },
            );
        });
        let learned = self.learned_words;
        card(
            ui,
            lang,
            &t("Word suggestions", "اقتراح الكلمات", lang),
            &t(
                "Learned words never leave this PC",
                "الكلمات المحفوظة لا تغادر هذا الجهاز",
                lang,
            ),
            |ui| {
                row(
                    ui,
                    lang,
                    &t("Learn my words", "تعلّم كلماتي", lang),
                    &t(
                        "Words you type twice appear as suggestions",
                        "الكلمات التي تكتبها مرتين تظهر كاقتراحات",
                        lang,
                    ),
                    |ui| {
                        toggle(ui, &mut self.working.keyboard.learn_words);
                    },
                );
                row(
                    ui,
                    lang,
                    &format!(
                        "{}: {learned}",
                        t("Words saved on disk", "كلمات محفوظة على القرص", lang)
                    ),
                    "",
                    |ui| {
                        // Settings runs in a separate process. The live engine
                        // can have unsaved learned words even when its on-disk
                        // count is zero; always allow a reset request.
                        if ui.button(t("Forget all", "حذف الكل", lang)).clicked() {
                            self.confirm = Some(Confirm::ForgetWords);
                        }
                    },
                );
            },
        );
        card(
            ui,
            lang,
            &t("Keyboard controls", "اختصارات الكيبورد", lang),
            "",
            |ui| {
                let hints = if lang == GuiLang::Ar {
                    crate::vkeyboard::render::HINTS_AR
                } else {
                    crate::vkeyboard::render::HINTS
                };
                for (button, what) in hints {
                    let (button, what) = if lang == GuiLang::Ar {
                        (ar(button), ar(what))
                    } else {
                        (button.to_string(), what.to_string())
                    };
                    row(ui, lang, &button, "", |ui| {
                        ui.label(egui::RichText::new(what).color(C_ACCENT));
                    });
                }
            },
        );
    }

    /// Swap the two base stick actions for left-handed use.
    fn swap_sticks(&mut self) {
        let left = self
            .working
            .bindings
            .iter()
            .position(|b| b.input == Input::LeftStick && b.modifier.is_none());
        let right = self
            .working
            .bindings
            .iter()
            .position(|b| b.input == Input::RightStick && b.modifier.is_none());
        if let (Some(left), Some(right)) = (left, right) {
            let action = self.working.bindings[left].action.clone();
            self.working.bindings[left].action = self.working.bindings[right].action.clone();
            self.working.bindings[right].action = action;
            self.say(
                "Sticks swapped. Save to apply.",
                "تم تبديل العصيين. اضغط حفظ للتطبيق.",
            );
        }
    }

    /// Create a placeholder binding for a control that has none yet.
    fn add_binding(&mut self, input: Input, modifier: Option<Modifier>) {
        if self
            .working
            .bindings
            .iter()
            .any(|b| b.input == input && b.modifier == modifier)
        {
            return;
        }
        self.working.bindings.push(PadBindingDef {
            input,
            modifier,
            action: Action::DoNothing,
        });
    }

    /// Open Action Studio on one control, starting from a clean search.
    fn open_action_studio(&mut self, input: Input, modifier: Option<Modifier>) {
        self.editing_binding = Some((input, modifier));
        self.action_search.clear();
        self.action_group_filter = None;
        self.binding_recording = false;
        self.binding_record_repeat = false;
        if let Some(binding) = self
            .working
            .bindings
            .iter()
            .find(|b| b.input == input && b.modifier == modifier)
        {
            if let Action::Key { repeat, .. } = &binding.action {
                self.binding_record_repeat = *repeat;
            }
        }
    }

    /// The press-to-bind Action Studio, rendered on top of the page.
    fn action_studio(&mut self, ctx: &egui::Context) {
        let Some((input, modifier)) = self.editing_binding else {
            return;
        };
        let Some(index) = self
            .working
            .bindings
            .iter()
            .position(|b| b.input == input && b.modifier == modifier)
        else {
            self.editing_binding = None;
            return;
        };
        let lang = self.lang;
        let current = self.working.bindings[index].action.clone();
        let prefix = if modifier.is_some() {
            modifier_prefix(&self.working.bindings)
        } else {
            String::new()
        };
        let badge = format!("{prefix}{}", input_short(input));
        let accent = if modifier.is_some() { C_INFO } else { C_ACCENT };
        let mut open = true;
        let mut close = false;
        let mut assign: Option<Action> = None;

        let title = format!("🎛 {}", t("Action Studio", "استوديو الوظائف", lang));
        egui::Window::new(title)
            .id(egui::Id::new("action_studio"))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_width(520.0);
                let rtl = lang == GuiLang::Ar;
                let align = if rtl {
                    egui::Align::Max
                } else {
                    egui::Align::Min
                };
                // Mirror the header: the edited input sits on the reading side
                // and Cancel on the opposite edge.
                let (header_outer, header_inner) = if rtl {
                    (
                        egui::Layout::right_to_left(egui::Align::Center),
                        egui::Layout::left_to_right(egui::Align::Center),
                    )
                } else {
                    (
                        egui::Layout::left_to_right(egui::Align::Center),
                        egui::Layout::right_to_left(egui::Align::Center),
                    )
                };
                let header_height = ui.spacing().interact_size.y.max(28.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), header_height),
                    header_outer,
                    |ui| {
                        egui::Frame::NONE
                            .fill(accent.gamma_multiply(0.18))
                            .stroke(egui::Stroke::new(1.0_f32, accent.gamma_multiply(0.6)))
                            .corner_radius(egui::CornerRadius::same(7))
                            .inner_margin(egui::Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(&badge)
                                        .size(13.0)
                                        .strong()
                                        .color(accent),
                                );
                            });
                        ui.with_layout(egui::Layout::top_down(align), |ui| {
                            ui.label(
                                egui::RichText::new(format_input(input, lang))
                                    .size(14.0)
                                    .strong(),
                            );
                            if modifier.is_some() {
                                ui.label(
                                    egui::RichText::new(t(
                                        "Second layer",
                                        "الوظائف الإضافية",
                                        lang,
                                    ))
                                    .size(10.0)
                                    .color(C_DIM),
                                );
                            }
                        });
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), header_height),
                            header_inner,
                            |ui| {
                                if ui.button(t("Cancel", "إلغاء", lang)).clicked() {
                                    close = true;
                                }
                            },
                        );
                    },
                );
                ui.add_space(2.0);
                ui.with_layout(egui::Layout::top_down(align), |ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "{}: {}",
                            t("Current action", "الوظيفة الحالية", lang),
                            format_action(&current, lang)
                        ))
                        .size(12.0)
                        .color(C_DIM),
                    );
                });
                ui.separator();

                if input.is_stick() {
                    ui.with_layout(egui::Layout::top_down(align), |ui| {
                        ui.label(
                            egui::RichText::new(t(
                                "Choose what this stick does",
                                "اختر وظيفة هذه العصا",
                                lang,
                            ))
                            .size(13.0)
                            .strong(),
                        );
                    });
                    ui.add_space(4.0);
                    let roles = stick_actions(lang);
                    ui.columns(2, |columns| {
                        for (role_index, (label, action)) in roles.iter().enumerate() {
                            let column_index = if rtl {
                                1 - role_index % 2
                            } else {
                                role_index % 2
                            };
                            let column = &mut columns[column_index];
                            if stick_role_card(
                                column,
                                rtl,
                                label,
                                stick_icon(role_index),
                                accent,
                                same_shortcut(&current, action),
                            ) {
                                // Assign in place and leave the window open:
                                // the invert/flip toggles below belong to the
                                // role the user just picked.
                                self.working.bindings[index].action = action.clone();
                            }
                        }
                    });
                    ui.add_space(6.0);
                    if let Action::MouseMove { inverted } = &current {
                        let mut inverted = *inverted;
                        if check_row(
                            ui,
                            rtl,
                            &mut inverted,
                            &t("Invert vertical movement", "اعكس الحركة العمودية", lang),
                        ) {
                            self.working.bindings[index].action = Action::MouseMove { inverted };
                        }
                    }
                    if let Action::MouseScroll { flip_y } = &current {
                        let mut flip_y = *flip_y;
                        if check_row(
                            ui,
                            rtl,
                            &mut flip_y,
                            &t("Flip vertical scrolling", "اعكس التمرير العمودي", lang),
                        ) {
                            self.working.bindings[index].action = Action::MouseScroll { flip_y };
                        }
                    }
                    ui.with_layout(egui::Layout::top_down(align), |ui| {
                        ui.label(
                            egui::RichText::new(t(
                                "The invert toggles appear once the stick is bound to pointer movement or scrolling.",
                                "تظهر خيارات العكس بعد ربط العصا بحركة المؤشر أو التمرير.",
                                lang,
                            ))
                            .size(10.0)
                            .color(C_DIM),
                        );
                    });
                    ui.add_space(4.0);
                    ui.with_layout(egui::Layout::top_down(align), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(t("Done", "تم", lang))
                                        .color(C_ON_ACCENT),
                                )
                                .fill(accent)
                                .corner_radius(egui::CornerRadius::same(8)),
                            )
                            .clicked()
                        {
                            close = true;
                        }
                    });
                } else {
                    if self.binding_recording {
                        egui::Frame::NONE
                            .fill(C_GOOD.gamma_multiply(0.10))
                            .stroke(egui::Stroke::new(1.4_f32, C_GOOD))
                            .corner_radius(egui::CornerRadius::same(10))
                            .inner_margin(egui::Margin::symmetric(12, 10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                let banner_layout = if rtl {
                                    egui::Layout::right_to_left(egui::Align::Min)
                                        .with_main_wrap(true)
                                } else {
                                    egui::Layout::left_to_right(egui::Align::Min)
                                        .with_main_wrap(true)
                                };
                                ui.allocate_ui_with_layout(
                                    egui::vec2(ui.available_width(), 0.0),
                                    banner_layout,
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "🎹 {}",
                                                t(
                                                    "Listening… press a key or a chord",
                                                    "أستمع… اضغط مفتاحاً أو تركيبة",
                                                    lang
                                                )
                                            ))
                                            .strong()
                                            .color(C_GOOD),
                                        );
                                        if ui.button(t("Stop", "إيقاف", lang)).clicked() {
                                            self.binding_recording = false;
                                        }
                                    },
                                );
                                ui.with_layout(egui::Layout::top_down(align), |ui| {
                                    ui.label(
                                        egui::RichText::new(t(
                                            "Esc cancels. Modifiers are recorded automatically.",
                                            "Esc للإلغاء. تُسجّل مفاتيح التعديل تلقائياً.",
                                            lang,
                                        ))
                                        .size(10.0)
                                        .color(C_DIM),
                                    );
                                });
                            });
                        if let Some(keys) = recorded_keys(ctx) {
                            self.binding_recording = false;
                            assign = Some(if keys.len() == 1 {
                                Action::Key {
                                    key: keys[0],
                                    repeat: self.binding_record_repeat,
                                }
                            } else {
                                Action::Combo(keys)
                            });
                        }
                    } else {
                        let record = egui::Button::new(
                            egui::RichText::new(format!(
                                "🎹 {}",
                                t(
                                    "Record a keyboard shortcut",
                                    "سجّل اختصار لوحة المفاتيح",
                                    lang
                                )
                            ))
                            .size(13.0)
                            .color(accent),
                        )
                        .fill(accent.gamma_multiply(0.10))
                        .stroke(egui::Stroke::new(1.0_f32, accent.gamma_multiply(0.5)))
                        .corner_radius(egui::CornerRadius::same(9))
                        .min_size(egui::vec2(ui.available_width(), 30.0));
                        if ui.add(record).clicked() {
                            self.binding_recording = true;
                            ctx.memory_mut(|memory| {
                                memory.surrender_focus(egui::Id::new("action_search"));
                            });
                        }
                    }
                    ui.add_space(2.0);
                    let mut repeat = self.binding_record_repeat;
                    if let Action::Key { repeat: held, .. } = &current {
                        repeat = *held;
                    }
                    if check_row(
                        ui,
                        rtl,
                        &mut repeat,
                        &t("Repeat while held", "تكرار أثناء الضغط", lang),
                    ) {
                        self.binding_record_repeat = repeat;
                        if let Action::Key { key, .. } = &current {
                            self.working.bindings[index].action = Action::Key {
                                key: *key,
                                repeat,
                            };
                        }
                    }
                    ui.separator();

                    if !self.binding_recording {
                        let search_layout = if rtl {
                            egui::Layout::right_to_left(egui::Align::Center)
                        } else {
                            egui::Layout::left_to_right(egui::Align::Center)
                        };
                        ui.allocate_ui_with_layout(
                            egui::vec2(
                                ui.available_width(),
                                ui.spacing().interact_size.y.max(24.0),
                            ),
                            search_layout,
                            |ui| {
                                ui.label(egui::RichText::new("🔎").color(C_DIM));
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.action_search)
                                        .id(egui::Id::new("action_search"))
                                        .horizontal_align(align)
                                        .hint_text(t(
                                            "Search shortcuts…",
                                            "ابحث عن الاختصارات…",
                                            lang,
                                        ))
                                        .desired_width(f32::INFINITY),
                                );
                            },
                        );
                        let pills_layout = if rtl {
                            egui::Layout::right_to_left(egui::Align::Min)
                                .with_main_wrap(true)
                        } else {
                            egui::Layout::left_to_right(egui::Align::Min)
                                .with_main_wrap(true)
                        };
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), 0.0),
                            pills_layout,
                            |ui| {
                                if filter_pill(
                                    ui,
                                    &t("All", "الكل", lang),
                                    C_TEXT,
                                    self.action_group_filter.is_none(),
                                )
                                .clicked()
                                {
                                    self.action_group_filter = None;
                                }
                                for group in ActionGroup::ALL {
                                    if filter_pill(
                                        ui,
                                        &group.title(lang),
                                        group.color(),
                                        self.action_group_filter == Some(group),
                                    )
                                    .clicked()
                                    {
                                        self.action_group_filter =
                                            if self.action_group_filter == Some(group) {
                                                None
                                            } else {
                                                Some(group)
                                            };
                                    }
                                }
                            },
                        );
                    }

                    let query = self.action_search.trim().to_string();
                    let entries: Vec<&CatalogEntry> = action_catalog()
                        .iter()
                        .filter(|(group, en, ar_str, _)| {
                            action_matches(
                                *group,
                                en,
                                ar_str,
                                self.action_group_filter,
                                &query,
                            )
                        })
                        .collect();
                    let catalog_height =
                        (ctx.content_rect().height() - 460.0).clamp(140.0, 300.0);
                    egui::ScrollArea::vertical()
                        .min_scrolled_height(catalog_height)
                        .max_height(catalog_height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if entries.is_empty() {
                                ui.with_layout(egui::Layout::top_down(align), |ui| {
                                    ui.label(
                                        egui::RichText::new(t(
                                            "No shortcuts match your search.",
                                            "لا توجد اختصارات مطابقة لبحثك.",
                                            lang,
                                        ))
                                        .color(C_DIM),
                                    );
                                });
                            } else {
                                ui.columns(2, |columns| {
                                    for (entry_index, entry) in entries.iter().enumerate() {
                                        let (group, en, ar_str, action) = *entry;
                                        let column_index = if rtl {
                                            1 - entry_index % 2
                                        } else {
                                            entry_index % 2
                                        };
                                        let column = &mut columns[column_index];
                                        if action_library_card(
                                            column,
                                            lang,
                                            *group,
                                            en,
                                            ar_str,
                                            same_shortcut(&current, action),
                                        ) {
                                            assign = Some((*action).clone());
                                        }
                                    }
                                });
                            }
                        });
                }
            });

        if let Some(action) = assign {
            if let Some(binding) = self.working.bindings.get_mut(index) {
                binding.action = action;
            }
            self.editing_binding = None;
            self.binding_recording = false;
        } else if close || !open {
            self.editing_binding = None;
            self.binding_recording = false;
        }
    }

    /// The Exploded Blueprint: a spatial controller with one callout per control.
    fn page_buttons(&mut self, ui: &mut egui::Ui, live: &Live) {
        let lang = self.lang;
        let modifier = modifier_input(&self.working.bindings);
        let modifier_name = input_short(modifier).to_string();
        let second = modifier_prefix(&self.working.bindings);
        let trigger = self.working.controller.trigger_threshold;
        let left_dz = self.working.controller.left_stick_dead_zone;
        let right_dz = self.working.controller.right_stick_dead_zone;

        let pad = live.pad;
        let window_held = pad.is_some_and(|pad| {
            is_input_pressed(&pad, Input::LeftShoulder, trigger, left_dz, right_dz)
                && is_input_pressed(&pad, Input::RightShoulder, trigger, left_dz, right_dz)
        });
        let second_held = !window_held
            && pad.is_some_and(|pad| is_input_pressed(&pad, modifier, trigger, left_dz, right_dz));
        let physical = if window_held {
            ButtonsLayerTab::WindowMode
        } else if second_held {
            ButtonsLayerTab::SecondLayer
        } else {
            ButtonsLayerTab::Base
        };

        // The layer tabs only drive the blueprint. In list mode (and in the
        // narrow fallback) every layer is already on screen, so the tabs would
        // be dead controls; hide them and retitle the card instead.
        let show_blueprint =
            self.buttons_view_mode == ButtonsViewMode::Blueprint && ui.available_width() >= 620.0;
        let (title, subtitle) = if show_blueprint {
            (
                t("Exploded blueprint", "المخطط التفصيلي", lang),
                t(
                    "Every physical control, the layer it belongs to, and the action it runs. Click any control to open Action Studio.",
                    "كل زر فيزيائي، والطبقة التي ينتمي إليها، والوظيفة التي ينفذها. اضغط أي زر لفتح استوديو الوظائف.",
                    lang,
                ),
            )
        } else {
            (
                t("Button list", "قائمة الأزرار", lang),
                t(
                    "Every button and stick in one list. Pick a new action from the shortcut library.",
                    "كل زر وعصا في قائمة واحدة. اختر وظيفة جديدة من مكتبة الاختصارات.",
                    lang,
                ),
            )
        };
        card(ui, lang, &title, &subtitle, |ui| {
            if show_blueprint {
                ui.horizontal_wrapped(|ui| {
                    for tab in ButtonsLayerTab::ALL {
                        let is_live = pad.is_some() && tab == physical;
                        if layer_pill(
                            ui,
                            &tab.title(lang, &modifier_name),
                            tab.accent(),
                            self.buttons_layer_tab == tab,
                            is_live,
                        )
                        .clicked()
                        {
                            self.buttons_layer_tab = tab;
                        }
                    }
                });
                ui.add_space(4.0);
            }
            ui.horizontal_wrapped(|ui| {
                    let (badge, color) = if pad.is_none() {
                        (
                            t("○ No controller connected", "○ لا توجد يد تحكم موصولة", lang),
                            C_DIM,
                        )
                    } else {
                        (
                            format!(
                                "● {}: {}",
                                t("Physical layer", "الطبقة الفيزيائية", lang),
                                physical.title(lang, &modifier_name)
                            ),
                            physical.accent(),
                        )
                    };
                    pill(ui, &badge, color);

                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(t("⇄ Swap sticks", "⇄ تبديل العصيين", lang))
                                    .size(12.0)
                                    .color(C_ACCENT),
                            )
                            .fill(C_ACCENT.gamma_multiply(0.12))
                            .stroke(egui::Stroke::new(1.0_f32, C_ACCENT.gamma_multiply(0.55)))
                            .corner_radius(egui::CornerRadius::same(16)),
                        )
                        .on_hover_text(t(
                            "Left stick moves the pointer, right stick scrolls — or the other way round",
                            "العصا اليسرى تحرك المؤشر واليمنى تمرر — أو العكس",
                            lang,
                        ))
                        .clicked()
                    {
                        self.swap_sticks();
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(t(
                                    "↺ Restore default buttons",
                                    "↺ استعادة الأزرار الافتراضية",
                                    lang,
                                ))
                                .size(12.0)
                                .color(C_WARN),
                            )
                            .fill(C_WARN.gamma_multiply(0.10))
                            .stroke(egui::Stroke::new(1.0_f32, C_WARN.gamma_multiply(0.45)))
                            .corner_radius(egui::CornerRadius::same(16)),
                        )
                        .clicked()
                    {
                        self.working.bindings = crate::bindings::default_profile();
                        self.say(
                            "Default buttons ready. Save to apply.",
                            "الأزرار الافتراضية جاهزة. اضغط حفظ للتطبيق.",
                        );
                    }
                    ui.separator();
                    for (mode, label) in [
                        (
                            ButtonsViewMode::Blueprint,
                            t("🎮 Blueprint", "🎮 المخطط", lang),
                        ),
                        (
                            ButtonsViewMode::CompactList,
                            t("📋 List", "📋 القائمة", lang),
                        ),
                    ] {
                        let selected = self.buttons_view_mode == mode;
                        let button = egui::Button::new(
                            egui::RichText::new(label)
                                .size(12.0)
                                .color(if selected { C_ON_ACCENT } else { C_DIM }),
                        )
                        .fill(if selected {
                            C_ACCENT
                        } else {
                            egui::Color32::TRANSPARENT
                        })
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            if selected { C_ACCENT } else { C_CARD_BORDER },
                        ))
                        .corner_radius(egui::CornerRadius::same(16));
                        if ui.add(button).clicked() {
                            self.buttons_view_mode = mode;
                        }
                    }
                });
        });

        // The three-column blueprint needs room for two readable callout
        // columns around the fixed 280 px controller. Below that, fall back to
        // the compact list rather than clipping the diagram.
        if !show_blueprint {
            self.page_buttons_compact(ui);
            return;
        }

        let conflicts = crate::config::binding_conflicts(&self.working.bindings);
        if !conflicts.is_empty() {
            card(
                ui,
                lang,
                &t("⚠ Conflicts", "⚠ تعارضات", lang),
                &t(
                    "These buttons are bound twice; the second binding never runs",
                    "هذه الأزرار معيّنة مرتين؛ التعيين الثاني لا يعمل",
                    lang,
                ),
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (input, modifier) in &conflicts {
                            let prefix = if modifier.is_some() {
                                second.as_str()
                            } else {
                                ""
                            };
                            pill(
                                ui,
                                &format!("{prefix}{}", format_input(*input, lang)),
                                C_WARN,
                            );
                        }
                    });
                },
            );
        }

        if self.buttons_layer_tab == ButtonsLayerTab::WindowMode {
            if window_mode_diagram(ui, lang, live) {
                self.page = SettingsPage::AltSnap;
            }
            return;
        }

        let layer = self.buttons_layer_tab;
        let mut requests: Vec<(Input, CalloutRequest)> = Vec::new();
        let mut canvas_click = None;
        {
            let context = BlueprintContext {
                lang,
                bindings: &self.working.bindings,
                modifier,
                second_prefix: &second,
                accent: layer.accent(),
                pad,
                trigger_threshold: trigger,
                left_dead_zone: left_dz,
                right_dead_zone: right_dz,
            };
            let total = ui.available_width();
            let side_w = ((total - 320.0) / 2.0).clamp(140.0, 230.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.vertical(|ui| {
                    ui.set_width(side_w);
                    ui.label(
                        egui::RichText::new(t("Left side", "الجهة اليسرى", lang))
                            .size(11.0)
                            .color(C_DIM),
                    );
                    for input in BLUEPRINT_LEFT_INPUTS {
                        let request = if layer == ButtonsLayerTab::SecondLayer {
                            second_layer_card(ui, &context, input)
                        } else {
                            base_layer_card(ui, &context, input)
                        };
                        if request != CalloutRequest::None {
                            requests.push((input, request));
                        }
                    }
                });
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.set_width(280.0);
                    ui.label(
                        egui::RichText::new(t("Controller", "يد التحكم", lang))
                            .size(11.0)
                            .color(C_DIM),
                    );
                    if let Some(input) =
                        blueprint_controller_canvas(ui, lang, live, trigger, left_dz, right_dz)
                    {
                        canvas_click = Some(input);
                    }
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(t(
                            "Click any control to open Action Studio.",
                            "اضغط أي زر لفتح استوديو الوظائف.",
                            lang,
                        ))
                        .size(10.0)
                        .color(C_DIM),
                    );
                    if pad.is_some() {
                        pill(
                            ui,
                            &t(
                                "● Live controller data",
                                "● بيانات مباشرة من يد التحكم",
                                lang,
                            ),
                            C_GOOD,
                        );
                    }
                });
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.set_width(side_w);
                    ui.label(
                        egui::RichText::new(t("Right side", "الجهة اليمنى", lang))
                            .size(11.0)
                            .color(C_DIM),
                    );
                    for input in BLUEPRINT_RIGHT_INPUTS {
                        let request = if layer == ButtonsLayerTab::SecondLayer {
                            second_layer_card(ui, &context, input)
                        } else {
                            base_layer_card(ui, &context, input)
                        };
                        if request != CalloutRequest::None {
                            requests.push((input, request));
                        }
                    }
                });
            });
        }

        for (input, request) in requests {
            match request {
                CalloutRequest::Edit => {
                    self.open_action_studio(input, layer_modifier(layer));
                }
                CalloutRequest::Add => {
                    self.add_binding(input, layer_modifier(layer));
                    self.open_action_studio(input, layer_modifier(layer));
                }
                CalloutRequest::Remove => {
                    if let Some(index) = self
                        .working
                        .bindings
                        .iter()
                        .position(|b| b.input == input && b.modifier.is_some())
                    {
                        self.working.bindings.remove(index);
                        self.say(
                            "Shortcut removed. Save to apply.",
                            "تمت إزالة الاختصار. اضغط حفظ للتطبيق.",
                        );
                    }
                }
                CalloutRequest::None => {}
            }
        }
        if let Some(input) = canvas_click {
            self.open_action_studio(input, layer_modifier(layer));
        }
    }

    fn page_buttons_compact(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        card(ui, lang, &t("Window mode", "وضع النوافذ", lang),
            &t("Hold LB + RB: right stick moves, left stick resizes, A pin, B close, X roll up, Y transparency, Start maximize/restore, D-pad snap or maximize/minimize",
               "اضغط LB + RB معاً: العصا اليمنى للتحريك، واليسرى لتغيير الحجم، وA للتثبيت، وB للإغلاق، وX للطي، وY للشفافية، وStart للتكبير/الاستعادة، والأسهم للمحاذاة أو التكبير/التصغير", lang), |_| {});
        let conflicts = crate::config::binding_conflicts(&self.working.bindings);
        if !conflicts.is_empty() {
            let second = modifier_prefix(&self.working.bindings);
            card(
                ui,
                lang,
                &t("⚠ Conflicts", "⚠ تعارضات", lang),
                &t(
                    "These buttons are bound twice; the second binding never runs",
                    "هذه الأزرار معيّنة مرتين؛ التعيين الثاني لا يعمل",
                    lang,
                ),
                |ui| {
                    for (input, modifier) in &conflicts {
                        let prefix = if modifier.is_some() {
                            second.as_str()
                        } else {
                            ""
                        };
                        ui.label(
                            egui::RichText::new(format!("{prefix}{}", format_input(*input, lang)))
                                .color(C_WARN),
                        );
                    }
                },
            );
        }

        card(
            ui,
            lang,
            &t("Sticks", "العصي", lang),
            &t(
                "Swap them for left-handed use",
                "بدّلها للاستخدام باليد اليسرى",
                lang,
            ),
            |ui| {
                for input in [Input::LeftStick, Input::RightStick] {
                    if let Some(b) = self
                        .working
                        .bindings
                        .iter_mut()
                        .find(|b| b.input == input && b.modifier.is_none())
                    {
                        row(ui, lang, &format_input(input, lang), "", |ui| {
                            stick_picker(ui, ("stick", input), &mut b.action, lang);
                        });
                    }
                }
                if ui
                    .button(t("⇄ Swap sticks", "⇄ تبديل العصيين", lang))
                    .clicked()
                {
                    let left = self
                        .working
                        .bindings
                        .iter()
                        .position(|b| b.input == Input::LeftStick && b.modifier.is_none());
                    let right = self
                        .working
                        .bindings
                        .iter()
                        .position(|b| b.input == Input::RightStick && b.modifier.is_none());
                    if let (Some(l), Some(r)) = (left, right) {
                        let a = self.working.bindings[l].action.clone();
                        self.working.bindings[l].action = self.working.bindings[r].action.clone();
                        self.working.bindings[r].action = a;
                    }
                }
            },
        );

        card(
            ui,
            lang,
            &t("Buttons", "الأزرار", lang),
            &t(
                "Pick from the shortcut library",
                "اختر من مكتبة الاختصارات",
                lang,
            ),
            |ui| {
                for input in INPUT_ORDER {
                    if let Some(b) = self
                        .working
                        .bindings
                        .iter_mut()
                        .find(|b| b.input == input && b.modifier.is_none())
                    {
                        row(ui, lang, &format_input(input, lang), "", |ui| {
                            if matches!(b.action, Action::Modifier(_)) {
                                ui.label(
                                    egui::RichText::new(t(
                                        "Hold for the second layer",
                                        "اضغط مطولاً للوظائف الإضافية",
                                        lang,
                                    ))
                                    .color(C_DIM),
                                );
                            } else {
                                action_picker(ui, ("base", input), &mut b.action, lang);
                            }
                        });
                    }
                }
            },
        );

        let mut remove: Option<usize> = None;
        let modifier = modifier_input(&self.working.bindings);
        let second = modifier_prefix(&self.working.bindings);
        let modifier_name = input_short(modifier);
        card(
            ui,
            lang,
            &t(
                &format!("Second layer (hold {modifier_name})"),
                &format!("الوظائف الإضافية (مع {modifier_name})"),
                lang,
            ),
            &t(
                &format!("Hold {modifier_name}, then press a button"),
                &format!("اضغط {modifier_name} مطولاً ثم زراً آخر"),
                lang,
            ),
            |ui| {
                // Back + Start is handled by the engine itself, so its binding never runs.
                for input in INPUT_ORDER
                    .iter()
                    .filter(|i| **i != Input::Start)
                    .chain([Input::LeftStick, Input::RightStick].iter())
                {
                    let Some(index) = self
                        .working
                        .bindings
                        .iter()
                        .position(|b| b.input == *input && b.modifier.is_some())
                    else {
                        continue;
                    };
                    row(
                        ui,
                        lang,
                        &format!("{second}{}", format_input(*input, lang)),
                        "",
                        |ui| {
                            if ui
                                .small_button("🗑")
                                .on_hover_text(t("Remove", "إزالة", lang))
                                .clicked()
                            {
                                remove = Some(index);
                            }
                            let b = &mut self.working.bindings[index];
                            if input.is_stick() {
                                stick_picker(ui, ("mod_stick", *input), &mut b.action, lang);
                            } else {
                                action_picker(ui, ("mod", *input), &mut b.action, lang);
                            }
                        },
                    );
                }
                row(
                    ui,
                    lang,
                    "Back + Start",
                    &t(
                        "Reserved: always turns desktop control on/off",
                        "محجوز: يشغّل/يوقف التحكم المكتبي دائماً",
                        lang,
                    ),
                    |_| {},
                );
                ui.separator();
                let free: Vec<Input> = INPUT_ORDER
                    .iter()
                    .copied()
                    .filter(|i| !matches!(i, Input::Start) && *i != modifier)
                    .filter(|i| {
                        !self
                            .working
                            .bindings
                            .iter()
                            .any(|b| b.input == *i && b.modifier.is_some())
                    })
                    .collect();
                if !free.is_empty() {
                    ui.horizontal(|ui| {
                        let selected = self
                            .add_back_input
                            .filter(|i| free.contains(i))
                            .unwrap_or(free[0]);
                        egui::ComboBox::from_id_salt("add_back")
                            .selected_text(format!("{second}{}", format_input(selected, lang)))
                            .show_ui(ui, |ui| {
                                for i in &free {
                                    if ui
                                        .selectable_label(
                                            *i == selected,
                                            format!("{second}{}", format_input(*i, lang)),
                                        )
                                        .clicked()
                                    {
                                        self.add_back_input = Some(*i);
                                    }
                                }
                            });
                        if ui
                            .button(t("➕ Add shortcut", "➕ إضافة اختصار", lang))
                            .clicked()
                        {
                            self.working.bindings.push(PadBindingDef {
                                input: selected,
                                modifier: Some(Modifier::Back),
                                action: Action::DoNothing,
                            });
                            self.add_back_input = None;
                        }
                    });
                }
            },
        );
        if let Some(index) = remove {
            self.working.bindings.remove(index);
        }
        if ui
            .button(t(
                "↺ Restore default buttons",
                "↺ استعادة الأزرار الافتراضية",
                lang,
            ))
            .clicked()
        {
            self.working.bindings = crate::bindings::default_profile();
            self.say(
                "Default buttons ready. Save to apply.",
                "الأزرار الافتراضية جاهزة. اضغط حفظ للتطبيق.",
            );
        }
    }

    fn page_profiles(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        card(
            ui,
            lang,
            &t("Automatic switching", "التبديل التلقائي", lang),
            "",
            |ui| {
                row(
                    ui,
                    lang,
                    &t(
                        "Switch by focused app",
                        "التبديل حسب البرنامج المفتوح",
                        lang,
                    ),
                    &t(
                        "A profile with matching programs takes over; leaving returns to yours",
                        "البروفايل المطابق يتولى، وعند الخروج يعود بروفايلك",
                        lang,
                    ),
                    |ui| {
                        toggle(ui, &mut self.working.auto_profile_switch);
                    },
                );
            },
        );

        let mut activate: Option<String> = None;
        let mut duplicate: Option<(PathBuf, String, String)> = None;
        let active = self.active_profile.clone();
        let list = self.profile_list.clone();
        card(
            ui,
            lang,
            &t("Your profiles", "بروفايلاتك", lang),
            &t(
                "Click one to make it active",
                "انقر على بروفايل لتفعيله",
                lang,
            ),
            |ui| {
                let is_default = active == crate::profiles::DEFAULT_NAME;
                row(
                    ui,
                    lang,
                    &format!("★ {}", t("Default", "الافتراضي", lang)),
                    &t("Built in, always available", "مدمج ومتاح دائماً", lang),
                    |ui| {
                        if is_default {
                            pill(ui, &t("Active", "نشط", lang), C_GOOD);
                        } else if ui.button(t("Use", "تفعيل", lang)).clicked() {
                            activate = Some(crate::profiles::DEFAULT_NAME.to_string());
                        }
                    },
                );
                for p in &list {
                    let stem = p
                        .path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string();
                    let rules = p.processes.join(", ");
                    let help = if rules.is_empty() {
                        t("Manual only", "يدوي فقط", lang)
                    } else {
                        format!("↳ {rules}")
                    };
                    row(ui, lang, &format!("🎮 {}", p.name), &help, |ui| {
                        if ui
                            .small_button("🗑")
                            .on_hover_text(t("Delete", "حذف", lang))
                            .clicked()
                        {
                            if active == stem {
                                self.status = t(
                                    "The active profile cannot be deleted",
                                    "لا يمكن حذف البروفايل النشط",
                                    lang,
                                );
                                self.status_error = true;
                            } else {
                                self.confirm = Some(Confirm::DeleteProfile(p.path.clone()));
                            }
                        }
                        if ui
                            .small_button("⧉")
                            .on_hover_text(t("Duplicate", "نسخ", lang))
                            .clicked()
                        {
                            duplicate = Some((p.path.clone(), stem.clone(), p.name.clone()));
                        }
                        if p.legacy {
                            pill(ui, "AMGP", C_WARN);
                        }
                        if active == stem {
                            pill(ui, &t("Active", "نشط", lang), C_GOOD);
                        } else if ui.button(t("Use", "تفعيل", lang)).clicked() {
                            activate = Some(stem.clone());
                        }
                    });
                }
            },
        );
        if let Some(stem) = activate {
            self.activate_profile(&stem);
        }
        if let Some((path, stem, name)) = duplicate {
            match crate::profiles::load(&path) {
                Ok(mut copy) => {
                    let target = crate::profiles::unique_stem(&self.profiles_dir, &stem);
                    copy.name = Some(format!("{name} copy"));
                    match crate::profiles::save(&self.profiles_dir, &target, &copy) {
                        Ok(_) => {
                            self.refresh_profiles();
                            self.say(
                                &format!("Duplicated to '{target}'"),
                                &format!("تم النسخ إلى '{target}'"),
                            );
                        }
                        Err(e) => self.fail("Duplicate failed", "فشل النسخ", e),
                    }
                }
                Err(e) => self.fail("Duplicate failed", "فشل النسخ", e),
            }
        }

        card(
            ui,
            lang,
            &t(
                "New profile from current buttons",
                "بروفايل جديد من الأزرار الحالية",
                lang,
            ),
            "",
            |ui| {
                row(ui, lang, &t("Name", "الاسم", lang), "", |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_profile_name).desired_width(240.0),
                    );
                });
                row(
                    ui,
                    lang,
                    &t("Programs", "البرامج", lang),
                    &t(
                        "Comma separated. The last added or changed program rule takes priority.",
                        "مفصولة بفاصلة؛ الأولوية لآخر قاعدة برامج أُضيفت أو عُدّلت.",
                        lang,
                    ),
                    |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.new_profile_processes)
                                .hint_text("chrome.exe")
                                .desired_width(240.0),
                        );
                    },
                );
                if ui
                    .add(accent_button(t("Save profile", "حفظ البروفايل", lang)))
                    .clicked()
                {
                    let raw = self.new_profile_name.trim().to_string();
                    let stem = crate::profiles::unique_stem(
                        &self.profiles_dir,
                        if raw.is_empty() { "profile" } else { &raw },
                    );
                    let processes: Vec<String> = self
                        .new_profile_processes
                        .split(',')
                        .map(|s| s.trim().to_ascii_lowercase())
                        .filter(|s| !s.is_empty())
                        .collect();
                    let prof = crate::profiles::Profile {
                        rule_order: 0,
                        name: Some(if raw.is_empty() { stem.clone() } else { raw }),
                        processes,
                        bindings: self.working.bindings.clone(),
                    };
                    match crate::profiles::save(&self.profiles_dir, &stem, &prof) {
                        Ok(_) => {
                            self.refresh_profiles();
                            self.new_profile_name.clear();
                            self.new_profile_processes.clear();
                            self.say(
                                &format!("Saved profile '{stem}'"),
                                &format!("تم حفظ البروفايل '{stem}'"),
                            );
                        }
                        Err(e) => self.fail("Save failed", "فشل الحفظ", e),
                    }
                }
            },
        );

        card(
            ui,
            lang,
            &t("Import", "استيراد", lang),
            &t(
                "AntiMicroX profiles (.amgp) from Downloads or the Desktop",
                "بروفايلات AntiMicroX (.amgp) من التنزيلات أو سطح المكتب",
                lang,
            ),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(t("🔍 Find .amgp files", "🔍 البحث عن ملفات .amgp", lang))
                        .clicked()
                    {
                        self.amgp_candidates = find_amgp_files();
                        if self.amgp_candidates.is_empty() {
                            self.say("No .amgp files found", "لم يتم العثور على ملفات .amgp");
                        }
                    }
                    if ui
                        .button(t("📂 Open profiles folder", "📂 فتح مجلد البروفايلات", lang))
                        .clicked()
                    {
                        crate::platform::shell_open_folder(&self.profiles_dir);
                    }
                    if ui.button(t("↻ Refresh", "↻ تحديث", lang)).clicked() {
                        self.refresh_profiles();
                    }
                });
                let mut imported = None;
                for path in &self.amgp_candidates {
                    let name = path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string();
                    row(ui, lang, &name, &path.display().to_string(), |ui| {
                        if ui
                            .button(t("Import as profile", "استيراد كبروفايل", lang))
                            .clicked()
                        {
                            imported = Some(path.clone());
                        }
                    });
                }
                if let Some(path) = imported {
                    let stem = path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string();
                    let target = crate::profiles::unique_stem(&self.profiles_dir, &stem);
                    let out = self.profiles_dir.join(format!("{target}.json"));
                    match crate::amgp::convert_amgp_file(&path, &out) {
                        Ok(()) => {
                            self.refresh_profiles();
                            self.say(
                                &format!("Imported '{target}'"),
                                &format!("تم استيراد '{target}'"),
                            );
                        }
                        Err(e) => self.fail("Import failed", "فشل الاستيراد", e),
                    }
                }
            },
        );
    }

    fn page_general(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        let mut language = None;
        card(
            ui,
            lang,
            &t("Language", "اللغة", lang),
            &t(
                "Applies to this window right away",
                "تُطبق على هذه النافذة فوراً",
                lang,
            ),
            |ui| {
                let row = if lang == GuiLang::Ar {
                    egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true)
                } else {
                    egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true)
                };
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                    row,
                    |ui| {
                        for (setting, en, ar_str) in [
                            ("auto", "Auto (same as Windows)", "تلقائي (مثل ويندوز)"),
                            ("en", "English", "English"),
                            ("ar", "العربية", "العربية"),
                        ] {
                            let on = self.working.gui_language.eq_ignore_ascii_case(setting);
                            // Each language is named in its own script, so the Arabic
                            // entry has to be reshaped even while the window is English.
                            let label = if setting == "ar" {
                                ar(ar_str)
                            } else {
                                t(en, ar_str, lang)
                            };
                            if ui.radio(on, label).clicked() {
                                language = Some(setting);
                            }
                        }
                    },
                );
            },
        );
        if let Some(setting) = language {
            self.set_language(setting);
        }

        let mut autostart = self.working.autostart;
        card(
            ui,
            lang,
            &t("Startup", "بدء التشغيل", lang),
            "",
            |ui| {
                row(
                    ui,
                    lang,
                    &t("Start with Windows", "التشغيل مع ويندوز", lang),
                    &t(
                        "Applies at once. Starts elevated at sign-in, then stays in the tray",
                        "يُطبّق فوراً. يبدأ بصلاحيات المسؤول عند تسجيل الدخول ثم يبقى في شريط المهام",
                        lang,
                    ),
                    |ui| {
                        toggle(ui, &mut autostart);
                    },
                );
            },
        );
        if autostart != self.working.autostart {
            self.set_autostart(autostart);
        }

        card(
            ui,
            lang,
            &t("Games and fullscreen", "الألعاب وملء الشاشة", lang),
            &t(
                "Give the controller back to games automatically",
                "إرجاع يد التحكم للألعاب تلقائياً",
                lang,
            ),
            |ui| {
                row(
                    ui,
                    lang,
                    &t(
                        "Pause in fullscreen apps",
                        "الإيقاف في تطبيقات ملء الشاشة",
                        lang,
                    ),
                    &t(
                        "Games get the controller; Back + Start still works",
                        "تحصل الألعاب على اليد؛ Back + Start يعمل دائماً",
                        lang,
                    ),
                    |ui| {
                        toggle(ui, &mut self.working.disable_in_fullscreen);
                    },
                );
                ui.label(
                    egui::RichText::new(t(
                        "Keep control in these fullscreen programs:",
                        "استمرار التحكم في برامج ملء الشاشة هذه:",
                        lang,
                    ))
                    .small()
                    .color(C_DIM),
                );
                let mut remove = None;
                ui.horizontal_wrapped(|ui| {
                    for (i, name) in self.working.fullscreen_exceptions.iter().enumerate() {
                        if ui
                            .button(format!("{name}  ✕"))
                            .on_hover_text(t("Remove", "إزالة", lang))
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    }
                });
                if let Some(i) = remove {
                    self.working.fullscreen_exceptions.remove(i);
                }
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.exception_input)
                            .hint_text("program.exe")
                            .desired_width(200.0),
                    );
                    let name = self.exception_input.trim().to_ascii_lowercase();
                    let valid = !name.is_empty() && !name.contains(['/', '\\', ':']);
                    if ui
                        .add_enabled(valid, egui::Button::new(t("➕ Add", "➕ إضافة", lang)))
                        .clicked()
                    {
                        let name = if name.contains('.') {
                            name
                        } else {
                            format!("{name}.exe")
                        };
                        if !self.working.is_fullscreen_exception(&name) {
                            self.working.fullscreen_exceptions.push(name);
                        }
                        self.exception_input.clear();
                    }
                    if ui
                        .button(t("Restore list", "استعادة القائمة", lang))
                        .clicked()
                    {
                        self.working.fullscreen_exceptions =
                            crate::config::d_fullscreen_exceptions();
                    }
                });
            },
        );

        card(
            ui,
            lang,
            &t("Notifications and shortcut", "الإشعارات والاختصار", lang),
            "",
            |ui| {
                row(
                    ui,
                    lang,
                    &t("On-screen notifications", "الإشعارات على الشاشة", lang),
                    &t(
                        "Volume, battery, profile and snap messages",
                        "رسائل الصوت والبطارية والبروفايل والمحاذاة",
                        lang,
                    ),
                    |ui| {
                        toggle(ui, &mut self.working.osd_enabled);
                    },
                );
                row(
                    ui,
                    lang,
                    &t(
                        "Keyboard shortcut to toggle control",
                        "اختصار لوحة المفاتيح للتشغيل/الإيقاف",
                        lang,
                    ),
                    &t(
                        "For example Ctrl+K or Ctrl+Alt+F8; empty turns it off",
                        "مثل Ctrl+K أو Ctrl+Alt+F8؛ اتركه فارغاً لإيقافه",
                        lang,
                    ),
                    |ui| {
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut self.hotkey_text)
                                    .hint_text("Ctrl+K")
                                    .desired_width(140.0),
                            )
                            .changed()
                        {
                            let trimmed = self.hotkey_text.trim().to_string();
                            self.hotkey_error = !(trimmed.is_empty()
                                || crate::config::parse_hotkey(&trimmed).is_some());
                            if !self.hotkey_error {
                                self.working.toggle_hotkey = trimmed;
                            }
                        }
                        if self.hotkey_error {
                            ui.label(
                                egui::RichText::new(t(
                                    "Not a valid shortcut",
                                    "اختصار غير صالح",
                                    lang,
                                ))
                                .color(C_BAD),
                            );
                        }
                    },
                );
            },
        );

        let installed = crate::install::running_installed();
        card(
            ui,
            lang,
            &t("Installation", "التثبيت", lang),
            "",
            |ui| {
                if installed {
                    let dir = crate::install::install_dir()
                        .map(|d| d.display().to_string())
                        .unwrap_or_default();
                    row(
                        ui,
                        lang,
                        &t("Installed for all users", "مثبّت لكل المستخدمين", lang),
                        &dir,
                        |ui| {
                            if ui.button(t("Uninstall…", "إزالة…", lang)).clicked() {
                                let _ = crate::platform::spawn_self(&["--uninstall".to_string()]);
                            }
                        },
                    );
                } else {
                    row(
                        ui,
                        lang,
                        &t("Running without installing", "يعمل بدون تثبيت", lang),
                        &t(
                            "Install to get a Start-menu entry and uninstall from Windows Settings",
                            "ثبّته ليظهر في قائمة ابدأ ويمكن إزالته من إعدادات ويندوز",
                            lang,
                        ),
                        |ui| {
                            if ui.add(accent_button(t("Install", "تثبيت", lang))).clicked() {
                                let _ = crate::platform::spawn_self(&["--install".to_string()]);
                            }
                        },
                    );
                }
            },
        );

        card(
            ui,
            lang,
            &t("Troubleshooting", "حل المشكلات", lang),
            &t(
                "Something not working? Start here",
                "هل هناك مشكلة؟ ابدأ من هنا",
                lang,
            ),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(t("🎓 Tutorial", "🎓 الدليل التعليمي", lang))
                        .clicked()
                    {
                        self.tutorial = [false; TUTORIAL_STEPS];
                        self.page = SettingsPage::Tutorial;
                    }
                    if ui
                        .add(accent_button(t(
                            "🩺 Diagnostics report",
                            "🩺 تقرير التشخيص",
                            lang,
                        )))
                        .clicked()
                    {
                        crate::doctor::open_report(&self.config_path);
                    }
                    if ui
                        .button(t("📂 Open settings folder", "📂 فتح مجلد الإعدادات", lang))
                        .clicked()
                    {
                        if let Some(dir) = self.config_path.parent() {
                            crate::platform::shell_open_folder(dir);
                        }
                    }
                    if ui
                        .button(t("↻ Reload saved settings", "↻ إعادة تحميل الإعدادات", lang))
                        .clicked()
                    {
                        match Config::try_load(&self.config_path) {
                            Ok(config) => {
                                self.baseline = config.clone();
                                self.working = config;
                                self.hotkey_text = self.working.toggle_hotkey.clone();
                                self.lang = resolve_lang(&self.working.gui_language);
                                self.say("Reloaded from disk", "تمت إعادة التحميل");
                            }
                            Err(error) => self.fail("Reload failed", "فشلت إعادة التحميل", error),
                        }
                    }
                    if ui
                        .button(t("⟲ Restore all defaults", "⟲ استعادة كل الافتراضيات", lang))
                        .clicked()
                    {
                        self.confirm = Some(Confirm::RestoreDefaults);
                    }
                });
            },
        );
    }

    fn page_about(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        card(
            ui,
            lang,
            "Reverse Controller",
            &format!(
                "{} {}",
                t("Version", "الإصدار", lang),
                env!("CARGO_PKG_VERSION")
            ),
            |ui| {
                ui.label(t(
                "Use a game controller as a complete mouse and keyboard for Windows: pointer, scrolling, Arabic and English typing, window management and hundreds of shortcuts.",
                "استخدم يد الألعاب كماوس وكيبورد كاملين لويندوز: المؤشر والتمرير والكتابة بالعربية والإنجليزية وإدارة النوافذ ومئات الاختصارات.",
                lang,
            ));
                ui.add_space(6.0);
                ui.label(egui::RichText::new(t(
                "🔒 Private: no internet connection, no telemetry. Settings and learned words stay on this PC.",
                "🔒 خصوصية: بدون إنترنت وبدون جمع بيانات. الإعدادات والكلمات المحفوظة تبقى على هذا الجهاز.",
                lang,
            )).color(C_GOOD));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(t("🌐 Project page", "🌐 صفحة المشروع", lang))
                        .clicked()
                    {
                        crate::platform::shell_open(crate::install::PROJECT_URL);
                    }
                    ui.label(
                        egui::RichText::new(t(
                            "PolyForm Noncommercial 1.0.0",
                            "رخصة PolyForm للاستخدام غير التجاري 1.0.0",
                            lang,
                        ))
                        .color(C_DIM),
                    );
                    if ui
                        .button(t("License notices", "إشعارات الترخيص", lang))
                        .clicked()
                    {
                        let directory = self.config_path.with_file_name("license-notices");
                        match crate::notices::write_to(&directory) {
                            Ok(()) => {
                                crate::platform::shell_open_folder(&directory);
                            }
                            Err(error) => {
                                self.fail("Could not open notices", "تعذر فتح الإشعارات", error)
                            }
                        }
                    }
                });
            },
        );
    }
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
        const ALL_PAGES: [SettingsPage; 10] = [
            SettingsPage::Home,
            SettingsPage::Tutorial,
            SettingsPage::Pointer,
            SettingsPage::AltSnap,
            SettingsPage::Controller,
            SettingsPage::Keyboard,
            SettingsPage::Buttons,
            SettingsPage::Profiles,
            SettingsPage::General,
            SettingsPage::About,
        ];
        let prev_page = ctx.input(|i| {
            i.key_pressed(egui::Key::PageUp)
                || (i.modifiers.ctrl && i.key_pressed(egui::Key::Tab) && i.modifiers.shift)
        });
        let next_page = ctx.input(|i| {
            i.key_pressed(egui::Key::PageDown)
                || (i.modifiers.ctrl && i.key_pressed(egui::Key::Tab) && !i.modifiers.shift)
        });
        if prev_page && self.editing_binding.is_none() {
            if let Some(pos) = ALL_PAGES.iter().position(|p| *p == self.page) {
                let next_idx = if pos == 0 {
                    ALL_PAGES.len() - 1
                } else {
                    pos - 1
                };
                self.page = ALL_PAGES[next_idx];
            }
        } else if next_page && self.editing_binding.is_none() {
            if let Some(pos) = ALL_PAGES.iter().position(|p| *p == self.page) {
                let next_idx = (pos + 1) % ALL_PAGES.len();
                self.page = ALL_PAGES[next_idx];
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

        let bar = egui::Frame::NONE
            .fill(C_BG)
            .inner_margin(egui::Margin::symmetric(22, 4));
        egui::Panel::bottom("footer")
            .frame(bar)
            .show_inside(root_ui, |ui| self.footer(ui, ctx));
        egui::Panel::top("header")
            .frame(bar)
            .show_inside(root_ui, |ui| self.header(ui, &live));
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
                        ui.push_id(("settings-page", self.page), |ui| match self.page {
                            SettingsPage::Home => self.page_home(ui, &live),
                            SettingsPage::Tutorial => self.page_tutorial(ui, &live),
                            SettingsPage::Pointer => self.page_pointer(ui, &live),
                            SettingsPage::AltSnap => self.page_altsnap(ui),
                            SettingsPage::Controller => self.page_controller(ui, &live),
                            SettingsPage::Keyboard => self.page_keyboard(ui),
                            SettingsPage::Buttons => self.page_buttons(ui, &live),
                            SettingsPage::Profiles => self.page_profiles(ui),
                            SettingsPage::General => self.page_general(ui),
                            SettingsPage::About => self.page_about(ui),
                        });
                        ui.add_space(12.0);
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
                | SettingsPage::Home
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_shortcut_catalog_is_built_once() {
        // The settings window asks for the catalog on every frame, and the
        // list owns a vector per combination.
        let first = action_catalog().as_ptr();
        let second = action_catalog().as_ptr();
        assert_eq!(first, second, "the catalog must not be rebuilt");
    }

    /// What the per-frame work in this window used to cost.
    ///
    /// The shortcut catalogue used to be rebuilt on every label lookup:
    /// ninety entries, ten of which own a vector. The buttons page looks a
    /// label up for every row, so that was the frame's whole cost.
    ///
    /// "Has anything changed?" used to turn both configurations into JSON
    /// trees and compare them, twice a frame.
    ///
    /// Run with: cargo test --release -- --nocapture --ignored
    #[test]
    #[ignore]
    fn measures_the_frame_cost() {
        use std::time::Instant;
        const ROWS: usize = 34;

        let start = Instant::now();
        for _ in 0..10_000 {
            std::hint::black_box(action_catalog());
        }
        let cached = start.elapsed() / 10_000;
        println!("catalogue, per lookup: {cached:?} (it used to rebuild ninety entries every time, about 4.4µs)");
        println!(
            "  the buttons page, {ROWS} rows: {:?} of work per frame",
            cached * ROWS as u32
        );

        let working = crate::config::Config::default();
        let baseline = crate::config::Config::default();
        let start = Instant::now();
        for _ in 0..1_000 {
            let _ = serde_json::to_value(&working).ok() != serde_json::to_value(&baseline).ok();
        }
        let json = start.elapsed() / 1_000;
        let start = Instant::now();
        for _ in 0..1_000 {
            let _ = working != baseline;
        }
        let direct = start.elapsed() / 1_000;
        println!("has anything changed: two JSON trees {json:?}, compared directly {direct:?}");
    }

    #[test]
    fn every_catalog_entry_has_both_languages_and_a_unique_action() {
        let catalog = action_catalog();
        assert!(
            catalog.len() >= 70,
            "the shortcut library should stay comprehensive"
        );
        for (i, (_, en, ar_str, act)) in catalog.iter().enumerate() {
            assert!(!en.is_empty() && !ar_str.is_empty());
            assert!(
                !en.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c)),
                "Arabic in English label {en}"
            );
            assert!(
                !catalog[..i]
                    .iter()
                    .any(|(_, _, _, other)| same_shortcut(other, act)),
                "duplicate action {act:?}"
            );
            assert_eq!(format_action(act, GuiLang::En), *en);
        }
        for group in ActionGroup::ALL {
            assert!(
                catalog.iter().any(|(g, ..)| *g == group),
                "{group:?} is empty"
            );
        }
    }

    #[test]
    fn the_system_tray_is_reachable_from_the_controller() {
        // The hidden-icons flyout is the only door into the system tray, and
        // the app turns off the native gamepad navigation that used to
        // cover it. Without this binding, anything living in the tray (a
        // clipboard manager, a cloud client, a chat app, antivirus) would
        // still need a physical mouse.
        let catalog = action_catalog();
        assert!(
            catalog.iter().any(|(_, _, _, act)| matches!(
                act,
                Action::Combo(keys) if keys == &[Key::LWin, Key::B]
            )),
            "the shortcut library must offer the notification area"
        );
    }

    #[test]
    fn default_bindings_all_have_friendly_names() {
        for b in crate::bindings::default_profile() {
            let label = format_action(&b.action, GuiLang::En);
            assert!(
                !label.contains("Combo") && !label.starts_with("Key:"),
                "unfriendly label {label}"
            );
        }
        assert_eq!(
            format_action(
                &Action::Combo(vec![Key::LControl, Key::LShift, Key::D5]),
                GuiLang::En
            ),
            "Ctrl+Shift+5"
        );
    }

    #[test]
    fn tutorial_steps_tick_off_from_real_controller_actions() {
        let mut done = [false; TUTORIAL_STEPS];
        let idle = crate::win32::XINPUT_GAMEPAD::default();
        tutorial_progress(&idle, &mut done);
        assert_eq!(done, [false; TUTORIAL_STEPS], "resting does nothing");
        tutorial_progress(
            &crate::win32::XINPUT_GAMEPAD {
                sThumbLX: 30000,
                ..idle
            },
            &mut done,
        );
        assert!(done[0]);
        tutorial_progress(
            &crate::win32::XINPUT_GAMEPAD {
                wButtons: 0x1000,
                ..idle
            },
            &mut done,
        );
        assert!(done[1]);
        tutorial_progress(
            &crate::win32::XINPUT_GAMEPAD {
                sThumbRY: -30000,
                ..idle
            },
            &mut done,
        );
        assert!(done[2]);
        tutorial_progress(
            &crate::win32::XINPUT_GAMEPAD {
                bLeftTrigger: 255,
                sThumbLY: 15000,
                ..idle
            },
            &mut done,
        );
        assert!(done[3]);
        tutorial_progress(
            &crate::win32::XINPUT_GAMEPAD {
                wButtons: 0x0080,
                ..idle
            },
            &mut done,
        );
        assert!(!done[5], "R3 alone is not the quick menu");
        tutorial_progress(
            &crate::win32::XINPUT_GAMEPAD {
                wButtons: 0x00A0,
                ..idle
            },
            &mut done,
        );
        assert!(done[5]);
        tutorial_progress(&idle, &mut done);
        assert!(done[0] && done[5], "steps stay done");
        assert!(!done[4]);
    }

    #[test]
    fn language_setting_resolves_explicit_choices() {
        assert_eq!(resolve_lang("ar"), GuiLang::Ar);
        assert_eq!(resolve_lang("EN"), GuiLang::En);
    }

    #[test]
    fn save_preserves_external_changes_to_untouched_fields() {
        let original = json!({"enabled": true, "active_profile": "Default", "mouse": {"speed": 600, "acceleration": 800}});
        let edited = json!({"enabled": true, "active_profile": "Default", "mouse": {"speed": 750, "acceleration": 800}});
        let current = json!({"enabled": false, "active_profile": "Browser", "mouse": {"speed": 600, "acceleration": 400}});
        let merged = merge_edits(&original, &edited, &current);
        assert_eq!(
            merged,
            json!({"enabled": false, "active_profile": "Browser", "mouse": {"speed": 750, "acceleration": 400}})
        );
    }

    #[test]
    fn test_gui_language_localization_pure_english_and_arabic() {
        // In English mode, format_input and format_action must NOT contain any Arabic script
        let en_input = format_input(Input::DPadUp, GuiLang::En);
        assert_eq!(en_input, "D-Pad Up");
        assert!(!en_input
            .chars()
            .any(|c| ('\u{0600}'..='\u{06FF}').contains(&c)));

        let en_act = format_action(
            &Action::MouseClick(crate::mouse::MouseButton::Left),
            GuiLang::En,
        );
        assert_eq!(en_act, "Left Click");
        assert!(!en_act
            .chars()
            .any(|c| ('\u{0600}'..='\u{06FF}').contains(&c)));

        // In Arabic mode, format_input and format_action must return valid Arabic text
        let ar_input = format_input(Input::DPadUp, GuiLang::Ar);
        assert!(ar_input.contains(&ar("سهم لأعلى")));

        let ar_act = format_action(
            &Action::MouseClick(crate::mouse::MouseButton::Left),
            GuiLang::Ar,
        );
        assert_eq!(ar_act, ar("النقر الأيسر بالماوس"));
    }

    #[test]
    fn every_face_button_reads_its_own_xinput_mask() {
        let cases = [
            (Input::A, 0x1000),
            (Input::B, 0x2000),
            (Input::X, 0x4000),
            (Input::Y, 0x8000),
            (Input::LeftShoulder, 0x0100),
            (Input::RightShoulder, 0x0200),
            (Input::LeftThumb, 0x0040),
            (Input::RightThumb, 0x0080),
            (Input::DPadUp, 0x0001),
            (Input::DPadDown, 0x0002),
            (Input::DPadLeft, 0x0004),
            (Input::DPadRight, 0x0008),
            (Input::Back, 0x0020),
            (Input::Start, 0x0010),
            (Input::Guide, 0x0400),
        ];
        for (input, mask) in cases {
            let pressed = crate::win32::XINPUT_GAMEPAD {
                wButtons: mask,
                ..Default::default()
            };
            assert!(
                is_input_pressed(&pressed, input, 30, 7849, 8689),
                "{input:?} should read mask {mask:#06x}"
            );
            let released = crate::win32::XINPUT_GAMEPAD::default();
            assert!(
                !is_input_pressed(&released, input, 30, 7849, 8689),
                "{input:?} should be released with no buttons"
            );
        }
    }

    #[test]
    fn triggers_and_sticks_use_their_configured_thresholds() {
        let below = crate::win32::XINPUT_GAMEPAD {
            bLeftTrigger: 29,
            ..Default::default()
        };
        assert!(!is_input_pressed(
            &below,
            Input::LeftTrigger,
            30,
            7849,
            8689
        ));
        let at = crate::win32::XINPUT_GAMEPAD {
            bLeftTrigger: 30,
            ..Default::default()
        };
        assert!(is_input_pressed(&at, Input::LeftTrigger, 30, 7849, 8689));
        let right = crate::win32::XINPUT_GAMEPAD {
            bRightTrigger: 30,
            ..Default::default()
        };
        assert!(is_input_pressed(
            &right,
            Input::RightTrigger,
            30,
            7849,
            8689
        ));
        assert!(!is_input_pressed(
            &right,
            Input::LeftTrigger,
            30,
            7849,
            8689
        ));

        let edge = crate::win32::XINPUT_GAMEPAD {
            sThumbLX: 7849,
            ..Default::default()
        };
        assert!(!is_input_pressed(&edge, Input::LeftStick, 30, 7849, 8689));
        let past = crate::win32::XINPUT_GAMEPAD {
            sThumbLX: 7850,
            ..Default::default()
        };
        assert!(is_input_pressed(&past, Input::LeftStick, 30, 7849, 8689));
        let diagonal = crate::win32::XINPUT_GAMEPAD {
            sThumbLX: 5000,
            sThumbLY: 7000,
            ..Default::default()
        };
        assert!(is_input_pressed(
            &diagonal,
            Input::LeftStick,
            30,
            7849,
            8689
        ));

        let right_edge = crate::win32::XINPUT_GAMEPAD {
            sThumbRX: 8689,
            ..Default::default()
        };
        assert!(!is_input_pressed(
            &right_edge,
            Input::RightStick,
            30,
            7849,
            8689
        ));
        let right_past = crate::win32::XINPUT_GAMEPAD {
            sThumbRX: -8690,
            ..Default::default()
        };
        assert!(is_input_pressed(
            &right_past,
            Input::RightStick,
            30,
            7849,
            8689
        ));
    }

    #[test]
    fn recorded_egui_keys_map_to_windows_keys() {
        assert_eq!(key_from_egui(egui::Key::A), Some(Key::A));
        assert_eq!(key_from_egui(egui::Key::Z), Some(Key::Z));
        assert_eq!(key_from_egui(egui::Key::Num9), Some(Key::D9));
        assert_eq!(key_from_egui(egui::Key::F12), Some(Key::F12));
        assert_eq!(key_from_egui(egui::Key::ArrowLeft), Some(Key::Left));
        assert_eq!(key_from_egui(egui::Key::PageDown), Some(Key::PageDown));
        assert_eq!(
            key_from_egui(egui::Key::OpenBracket),
            Some(Key::OemOpenBrackets)
        );
        assert_eq!(key_from_egui(egui::Key::Backtick), Some(Key::Oemtilde));
        // The app only models F1–F12 and the editing keys, so these stay unbound.
        assert_eq!(key_from_egui(egui::Key::F13), None);
        assert_eq!(key_from_egui(egui::Key::Copy), None);
    }

    #[test]
    fn action_search_is_bilingual_and_respects_the_group_filter() {
        assert!(action_matches(
            ActionGroup::Mouse,
            "Left Click",
            "النقر الأيسر",
            None,
            "left"
        ));
        assert!(action_matches(
            ActionGroup::Mouse,
            "Left Click",
            "النقر الأيسر",
            None,
            "النقر"
        ));
        assert!(action_matches(
            ActionGroup::Typing,
            "Paste",
            "لصق",
            None,
            "PASTE"
        ));
        assert!(!action_matches(
            ActionGroup::Mouse,
            "Left Click",
            "النقر الأيسر",
            None,
            "scroll"
        ));
        assert!(!action_matches(
            ActionGroup::Mouse,
            "Left Click",
            "النقر الأيسر",
            Some(ActionGroup::Media),
            ""
        ));
        assert!(action_matches(
            ActionGroup::Mouse,
            "Left Click",
            "النقر الأيسر",
            Some(ActionGroup::Mouse),
            ""
        ));
    }

    #[test]
    fn the_live_canvases_paint_without_a_controller() {
        let live = Live {
            connected: false,
            enabled: false,
            battery: None,
            wired: false,
            pad: None,
            name: String::new(),
            profile: String::new(),
            mode: None,
            slot: 0,
        };
        let ctx = egui::Context::default();
        let mut clicked = None;
        let _ = ctx.run_ui(egui::RawInput::default(), |root_ui| {
            egui::CentralPanel::default().show_inside(root_ui, |ui| {
                clicked = blueprint_controller_canvas(ui, GuiLang::En, &live, 30, 7849, 8689);
                stick_curve_graph(
                    ui,
                    GuiLang::En,
                    &crate::config::MouseSettings::default(),
                    7849,
                    None,
                );
                assert!(!window_mode_diagram(ui, GuiLang::En, &live));
            });
        });
        assert!(clicked.is_none());
    }

    #[test]
    fn the_remove_button_wins_over_the_clickable_card() {
        // The card registers a click sense after its children, so egui would
        // otherwise pick the card as the top-most click target even when the
        // pointer is over the ✕. The card's click area is kept clear of the
        // button; clicking either region must produce exactly one action.
        for lang in [GuiLang::En, GuiLang::Ar] {
            let ctx = egui::Context::default();
            let card_rect = std::cell::Cell::new(egui::Rect::NOTHING);
            let outcome = std::cell::Cell::new((false, false));
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480.0, 160.0),
                )),
                ..Default::default()
            };

            let draw = |root_ui: &mut egui::Ui| {
                egui::CentralPanel::default().show_inside(root_ui, |ui| {
                    let (response, remove) = blueprint_callout_card(
                        ui,
                        &BlueprintCard {
                            lang,
                            input: Input::A,
                            badge: "A",
                            action: "Jump",
                            accent: C_INFO,
                            pressed: false,
                            removable: true,
                        },
                    );
                    card_rect.set(response.rect);
                    outcome.set((response.clicked(), remove));
                });
            };

            let _ = ctx.run_ui(input.clone(), draw);

            let rect = card_rect.get();
            let remove_pos = if lang == GuiLang::Ar {
                egui::pos2(rect.left() + 18.0, rect.center().y)
            } else {
                egui::pos2(rect.right() - 18.0, rect.center().y)
            };
            input.events = vec![
                egui::Event::PointerMoved(remove_pos),
                egui::Event::PointerButton {
                    pos: remove_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                },
                egui::Event::PointerButton {
                    pos: remove_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::default(),
                },
            ];
            let _ = ctx.run_ui(input.clone(), draw);
            assert_eq!(
                outcome.get(),
                (false, true),
                "clicking ✕ removes the shortcut instead of opening the editor ({lang:?})"
            );

            let body_pos = rect.center();
            input.events = vec![
                egui::Event::PointerMoved(body_pos),
                egui::Event::PointerButton {
                    pos: body_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                },
                egui::Event::PointerButton {
                    pos: body_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::default(),
                },
            ];
            let _ = ctx.run_ui(input, draw);
            assert_eq!(
                outcome.get(),
                (true, false),
                "clicking the card body opens the editor ({lang:?})"
            );
        }
    }

    #[test]
    fn second_layer_bindings_use_the_back_modifier() {
        assert_eq!(layer_modifier(ButtonsLayerTab::Base), None);
        assert_eq!(
            layer_modifier(ButtonsLayerTab::SecondLayer),
            Some(Modifier::Back)
        );
        assert_eq!(layer_modifier(ButtonsLayerTab::WindowMode), None);
        assert_eq!(ButtonsLayerTab::ALL.len(), 3);
        assert_ne!(
            ButtonsLayerTab::Base.accent(),
            ButtonsLayerTab::SecondLayer.accent()
        );
        assert_ne!(
            ButtonsLayerTab::SecondLayer.accent(),
            ButtonsLayerTab::WindowMode.accent()
        );
    }
}

#[cfg(test)]
mod profile_persistence_regressions {
    use super::*;
    fn setup(label: &str) -> (SettingsApp, PathBuf) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("cc-profile-{label}-{stamp}"));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let config = Config::default();
        config.save(&path).unwrap();
        let engine = Engine::new(crate::win32::XInputApi::load().unwrap(), config);
        let mut app = SettingsApp::new(Arc::new(Mutex::new(engine)), path, None);
        app.profiles_dir = dir.join("profiles");
        (app, dir)
    }
    #[test]
    fn project_probe_failed_config_save_preserves_profile() {
        use std::os::windows::fs::OpenOptionsExt;
        let (mut app, dir) = setup("failure");
        let profile = crate::profiles::Profile::from_bindings(crate::bindings::default_profile());
        crate::profiles::save(&app.profiles_dir, "Mine", &profile).unwrap();
        app.refresh_profiles();
        app.activate_profile("Mine");
        let before = crate::profiles::load(&app.profiles_dir.join("Mine.json"))
            .unwrap()
            .bindings;
        app.working.bindings[0].action = Action::DoNothing;
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&app.config_path)
            .unwrap();
        let committed = app.commit();
        let after = crate::profiles::load(&app.profiles_dir.join("Mine.json"))
            .unwrap()
            .bindings;
        drop(held);
        std::fs::remove_dir_all(dir).unwrap();
        println!(
            "commit={committed}; profile changed despite failure={}",
            before != after
        );
        assert!(!committed);
        assert_eq!(after, before, "Failed save has already changed the profile");
    }
    #[test]
    fn saved_button_changes_survive_switching_away_and_back() {
        let (mut app, dir) = setup("edit");
        let profile = crate::profiles::Profile::from_bindings(crate::bindings::default_profile());
        crate::profiles::save(&app.profiles_dir, "Mine", &profile).unwrap();
        app.refresh_profiles();
        app.activate_profile("Mine");
        app.working.bindings[0].action = Action::DoNothing;
        assert!(app.commit());
        let expected = app.working.bindings.clone();
        app.activate_profile(crate::profiles::DEFAULT_NAME);
        app.activate_profile("Mine");
        assert_eq!(app.working.bindings, expected);
        assert_eq!(
            crate::profiles::load(&app.profiles_dir.join("Mine.json"))
                .unwrap()
                .bindings,
            expected
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn legacy_amgp_can_be_activated_and_then_edited() {
        let (mut app, dir) = setup("legacy");
        std::fs::create_dir_all(&app.profiles_dir).unwrap();
        std::fs::write(app.profiles_dir.join("Old.amgp"),r#"<gamecontroller><set index="1"><button index="1"><slot><mode>keyboard</mode><code>65</code></slot></button></set></gamecontroller>"#).unwrap();
        app.refresh_profiles();
        app.activate_profile("Old");
        assert_eq!(app.working.active_profile, "Old");
        assert!(app.profiles_dir.join("Old.json").exists());
        app.working.bindings[0].action = Action::DoNothing;
        assert!(app.commit());
        assert_eq!(
            crate::profiles::load(&app.profiles_dir.join("Old.json"))
                .unwrap()
                .bindings[0]
                .action,
            Action::DoNothing
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod profile_conflict_regressions {
    use super::*;
    fn setup(tag: &str) -> (SettingsApp, PathBuf) {
        let dir = std::env::temp_dir().join(format!("cc-conflict-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let cfg = Config::default();
        cfg.save(&path).unwrap();
        let mut app = SettingsApp::new(
            Arc::new(Mutex::new(Engine::new(
                crate::win32::XInputApi::load().unwrap(),
                cfg,
            ))),
            path,
            None,
        );
        app.profiles_dir = dir.join("profiles");
        (app, dir)
    }
    #[test]
    fn external_profile_switch_is_not_combined_with_stale_button_edits() {
        let (mut app, dir) = setup("switch");
        app.working.bindings[0].action = Action::DoNothing;
        let mut other = Config::try_load(&app.config_path).unwrap();
        other.active_profile = "Other".into();
        other.bindings = vec![PadBindingDef {
            input: Input::A,
            modifier: None,
            action: Action::Key {
                key: Key::Enter,
                repeat: false,
            },
        }];
        other.save(&app.config_path).unwrap();
        let before = std::fs::read(&app.config_path).unwrap();
        assert!(!app.commit());
        assert!(app.status_error);
        assert_eq!(std::fs::read(&app.config_path).unwrap(), before);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn competing_edits_to_same_profile_are_preserved() {
        let (mut app, dir) = setup("same");
        app.working.bindings[0].action = Action::DoNothing;
        let mut other = Config::try_load(&app.config_path).unwrap();
        other.bindings[1].action = Action::DoNothing;
        other.save(&app.config_path).unwrap();
        assert!(!app.commit());
        assert_eq!(Config::try_load(&app.config_path).unwrap(), other);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod page_flash_regressions {
    use super::*;
    fn diagnostic_text(shape: &egui::epaint::Shape, errors: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(text) => {
                let text = &text.galley.job.text;
                if text.contains("use of") && text.contains(" ID ") {
                    errors.push(text.clone());
                }
            }
            egui::epaint::Shape::Vec(shapes) => {
                for shape in shapes {
                    diagnostic_text(shape, errors);
                }
            }
            _ => {}
        }
    }
    #[test]
    fn switching_every_page_never_paints_id_clash_warnings() {
        let dir = std::env::temp_dir().join(format!("cc-page-flash-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = Config::default();
        let path = dir.join("config.json");
        cfg.save(&path).unwrap();
        let mut app = SettingsApp::new(
            Arc::new(Mutex::new(Engine::new(
                crate::win32::XInputApi::load().unwrap(),
                cfg,
            ))),
            path,
            None,
        );
        let ctx = egui::Context::default();
        apply_theme(&ctx);
        crate::vkeyboard::install_fonts(&ctx);
        ctx.options_mut(|opts| opts.warn_on_id_clash = true);
        let mut found = Vec::new();
        for lang in [GuiLang::Ar, GuiLang::En] {
            app.lang = lang;
            for page in SettingsPage::ALL {
                app.page = page;
                for frame in 0..3 {
                    let input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1000.0, 760.0),
                        )),
                        ..Default::default()
                    };
                    let output = ctx.run_ui(input, |ui| app.render_settings(ui));
                    let mut errors = Vec::new();
                    for clipped in &output.shapes {
                        diagnostic_text(&clipped.shape, &mut errors);
                    }
                    if !errors.is_empty() {
                        found.push(format!("{lang:?}/{page:?}/frame{frame}: {errors:?}"));
                    }
                }
            }
        }
        for page in SettingsPage::ALL {
            let rect = app
                .nav_test_rects
                .iter()
                .find(|(target, _)| *target == page)
                .unwrap()
                .1;
            for pressed in [None, Some(true), Some(false)] {
                let pos = rect.center();
                let mut events = vec![egui::Event::PointerMoved(pos)];
                if let Some(pressed) = pressed {
                    events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::default(),
                    });
                }
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 760.0),
                    )),
                    events,
                    ..Default::default()
                };
                let output = ctx.run_ui(input, |ui| app.render_settings(ui));
                let mut errors = Vec::new();
                for clipped in &output.shapes {
                    diagnostic_text(&clipped.shape, &mut errors);
                }
                if !errors.is_empty() {
                    found.push(format!("pointer {page:?}/{pressed:?}: {errors:?}"));
                }
            }
            assert_eq!(
                app.page, page,
                "Navigation click must select the intended page"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
        assert!(found.is_empty(), "{}", found.join("\n"));
    }
}
