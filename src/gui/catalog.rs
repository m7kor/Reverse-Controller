//! Stable action catalog and categories exposed to the button editor.

use super::*;

/// Groups shown as headings in the action picker.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ActionGroup {
    Mouse,
    Typing,
    Browser,
    Windows,
    System,
    Media,
    App,
}

impl ActionGroup {
    pub(super) const ALL: [ActionGroup; 7] = [
        ActionGroup::Mouse,
        ActionGroup::Typing,
        ActionGroup::Browser,
        ActionGroup::Windows,
        ActionGroup::System,
        ActionGroup::Media,
        ActionGroup::App,
    ];

    pub(super) fn title(self, lang: GuiLang) -> String {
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
    pub(super) fn color(self) -> egui::Color32 {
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
pub(super) type CatalogEntry = (ActionGroup, &'static str, &'static str, Action);

/// Every action a button can be given in Settings — the shortcuts that make a
/// controller a complete replacement for the mouse and keyboard.
///
/// The list is built once and kept: the settings window asks for it on every
/// frame, and rebuilding ninety entries — ten of which own a vector — each
/// time was a lot of garbage for a constant.
pub(super) fn action_catalog() -> &'static [CatalogEntry] {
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
