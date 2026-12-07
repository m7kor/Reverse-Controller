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

    pub(super) fn page_altsnap(&mut self, ui: &mut egui::Ui) {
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
}
