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
}
