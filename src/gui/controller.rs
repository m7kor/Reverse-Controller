//! Controller page and interaction logic for the settings window.

use super::*;

impl SettingsApp {
    pub(super) fn page_controller(&mut self, ui: &mut egui::Ui, live: &Live) {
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
}
