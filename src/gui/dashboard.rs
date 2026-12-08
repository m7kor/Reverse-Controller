//! Dashboard page and interaction logic for the settings window.

use super::*;

impl SettingsApp {
    pub(super) fn page_home(&mut self, ui: &mut egui::Ui, live: &Live) {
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

    pub(super) fn page_tutorial(&mut self, ui: &mut egui::Ui, live: &Live) {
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
}
