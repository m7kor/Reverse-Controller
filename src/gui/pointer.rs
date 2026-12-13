//! Pointer page and interaction logic for the settings window.

use super::*;

impl SettingsApp {
    pub(super) fn page_pointer(&mut self, ui: &mut egui::Ui, live: &Live) {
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
        card(
            ui,
            lang,
            &t("Speed & Precision", "السرعة والدقة", lang),
            "",
            |ui| {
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
        if ui
            .button(t(
                "🛠 More pointer & curve options in Advance…",
                "🛠 خيارات المؤشر والمنحنيات المتقدمة…",
                lang,
            ))
            .clicked()
        {
            self.page = SettingsPage::Advance;
        }
    }

    pub(super) fn page_altsnap(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        let s = &mut self.working.altsnap;

        card(
            ui,
            lang,
            &t(
                "Window Management & AltSnap",
                "إدارة النوافذ و AltSnap",
                lang,
            ),
            &t(
                "Move, resize, snap and arrange windows with the controller or mouse",
                "تحريك وتغيير حجم ومحاذاة وترتيب النوافذ بيد التحكم أو الماوس",
                lang,
            ),
            |ui| {
                row(
                    ui,
                    lang,
                    &t("Window control", "التحكم بالنوافذ", lang),
                    &t(
                        "Hold LB + RB: right stick moves, left stick resizes, D-pad snaps",
                        "اضغط LB + RB معاً: العصا اليمنى للتحريك، واليسرى لتغيير الحجم، والأسهم للمحاذاة",
                        lang,
                    ),
                    |ui| {
                        toggle(ui, &mut s.enabled);
                    },
                );
                row(
                    ui,
                    lang,
                    &t("Quick presets", "أوضاع جاهزة", lang),
                    &t(
                        "Apply a balanced window-management setup in one click",
                        "تطبيق إعداد متوازن لإدارة النوافذ بنقرة واحدة",
                        lang,
                    ),
                    |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .button(t("Controller Default", "افتراضي ليد التحكم", lang))
                                .clicked()
                            {
                                s.enabled = true;
                                s.allow_physical_input = false;
                                s.snap_to_edges = true;
                                s.snap_distance = 16;
                                s.auto_maximize = true;
                                s.transparency_step = 20;
                            }
                            if ui
                                .button(t("Precision Snap", "محاذاة دقيقة", lang))
                                .clicked()
                            {
                                s.enabled = true;
                                s.snap_to_edges = true;
                                s.snap_distance = 8;
                                s.transparency_step = 10;
                            }
                            if ui
                                .button(t("Power User (+ Mouse)", "متقدم (+ الماوس)", lang))
                                .clicked()
                            {
                                s.enabled = true;
                                s.allow_physical_input = true;
                                s.modifier = "Alt".to_string();
                                s.snap_to_edges = true;
                                s.snap_distance = 20;
                                s.auto_maximize = true;
                                s.transparency_step = 15;
                            }
                        });
                    },
                );
            },
        );

        card(
            ui,
            lang,
            &t("Window Shortcuts Reference", "دليل اختصارات النوافذ", lang),
            &t(
                "Quick reference for controller Window Mode (LB + RB) and mouse AltSnap",
                "مرجع سريع لوضع النوافذ بيد التحكم (LB + RB) وAltSnap بالماوس",
                lang,
            ),
            |ui| {
                let items = [
                    (
                        "LB + RB + R-Stick",
                        t("Move window", "تحريك النافذة", lang),
                        C_ACCENT,
                    ),
                    (
                        "LB + RB + L-Stick",
                        t("Resize from edge", "تغيير الحجم من الحافة", lang),
                        C_ACCENT,
                    ),
                    (
                        "LB + RB + D-Pad",
                        t(
                            "Snap left/right · max/min",
                            "محاذاة يسار/يمين · تكبير/تصغير",
                            lang,
                        ),
                        C_INFO,
                    ),
                    (
                        "LB + RB + A",
                        t("Pin always on top", "تثبيت في المقدمة", lang),
                        C_GOOD,
                    ),
                    (
                        "LB + RB + X",
                        t("Roll up / shade", "طي إلى شريط العنوان", lang),
                        C_INFO,
                    ),
                    (
                        "LB + RB + Y",
                        t("Cycle transparency", "تبديل الشفافية", lang),
                        C_WARN,
                    ),
                    (
                        "LB + RB + Start",
                        t("Maximize / restore", "تكبير / استعادة", lang),
                        C_GOOD,
                    ),
                    (
                        "LB + RB + B",
                        t("Close window", "إغلاق النافذة", lang),
                        C_BAD,
                    ),
                ];
                let avail = ui.available_width();
                let col_w = ((avail - 12.0) / 2.0).max(180.0);
                for pair in items.chunks(2) {
                    ui.horizontal(|ui| {
                        for (idx, (chord, desc, color)) in pair.iter().enumerate() {
                            if idx > 0 {
                                ui.add_space(12.0);
                            }
                            ui.horizontal(|ui| {
                                ui.set_width(col_w);
                                pill(ui, chord, *color);
                                ui.label(egui::RichText::new(desc).size(12.0).color(C_TEXT));
                            });
                        }
                    });
                }
            },
        );
        if ui
            .button(t(
                "🛠 Physical mouse & snap tuning in Advance…",
                "🛠 إعدادات الماوس الفيزيائي والمحاذاة في متقدم…",
                lang,
            ))
            .clicked()
        {
            self.page = SettingsPage::Advance;
        }
    }
}
