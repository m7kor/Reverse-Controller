//! Keyboard page and interaction logic for the settings window.

use super::*;

impl SettingsApp {
    pub(super) fn page_keyboard(&mut self, ui: &mut egui::Ui) {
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
                    &t("Quick setup", "إعداد سريع", lang),
                    &t(
                        "One-click keyboard layout presets",
                        "أوضاع جاهزة للوحة المفاتيح بنقرة واحدة",
                        lang,
                    ),
                    |ui| {
                        use crate::config::KeyboardPosition as KP;
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(t("Compact Bottom", "مضغوط أسفل", lang)).clicked()
                            {
                                k.position = KP::Bottom;
                                k.scale = 0.85;
                                k.split_mode = false;
                            }
                            if ui
                                .button(t("Standard Floating", "عائم قياسي", lang))
                                .clicked()
                            {
                                k.position = KP::FloatBottom;
                                k.scale = 1.0;
                                k.split_mode = false;
                            }
                            if ui
                                .button(t("Split Two-Stick", "مقسوم بعصاتين", lang))
                                .clicked()
                            {
                                k.position = KP::FloatBottom;
                                k.scale = 1.1;
                                k.split_mode = true;
                            }
                        });
                    },
                );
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
        if ui
            .horizontal(|ui| {
                if ui
                    .add(accent_button(t(
                        "👁 Preview keyboard now",
                        "👁 معاينة الكيبورد الآن",
                        lang,
                    )))
                    .clicked()
                {
                    let flag = if self.working.keyboard.start_arabic || lang == GuiLang::Ar {
                        "--demo-kb-ar"
                    } else {
                        "--demo-kb"
                    };
                    let _ = crate::platform::spawn_self(&[
                        flag.to_string(),
                        "--no-elevate".to_string(),
                    ]);
                }
                ui.button(t(
                    "🛠 More keyboard & word-learning options in Advance…",
                    "🛠 خيارات الكيبورد وتعلّم الكلمات في متقدم…",
                    lang,
                ))
                .clicked()
            })
            .inner
        {
            self.page = SettingsPage::Advance;
        }
    }
}
