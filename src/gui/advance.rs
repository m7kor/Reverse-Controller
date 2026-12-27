//! Advance page: power-user tuning, fine-grained curves, and maintenance tools.

use super::*;

#[allow(clippy::too_many_arguments)]
fn advance_section(
    ui: &mut egui::Ui,
    lang: GuiLang,
    id: &str,
    title: &str,
    subtitle: &str,
    default_open: bool,
    force_open: bool,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let frame = egui::Frame::NONE
        .fill(C_CARD)
        .stroke(egui::Stroke::new(1.0_f32, C_CARD_BORDER))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(14));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        let header_text = egui::RichText::new(title).size(14.5).strong().color(C_TEXT);
        let mut collapsing = egui::CollapsingHeader::new(header_text)
            .id_salt(("advance-section", id))
            .default_open(default_open);
        if force_open {
            collapsing = collapsing.open(Some(true));
        }
        collapsing.show(ui, |ui| {
            if !subtitle.is_empty() {
                ui.label(egui::RichText::new(subtitle).small().color(C_DIM));
                ui.add_space(4.0);
            }
            if lang == GuiLang::Ar {
                ui.with_layout(egui::Layout::top_down(egui::Align::Max), add_contents);
            } else {
                add_contents(ui);
            }
        });
    });
    ui.add_space(10.0);
}

impl SettingsApp {
    pub(super) fn page_advance(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;

        card(
            ui,
            lang,
            &t("Search advanced options", "بحث في الخيارات المتقدمة", lang),
            "",
            |ui| {
                ui.horizontal(|ui| {
                    ui.label("🔍");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.advance_search)
                            .hint_text(t(
                                "Type e.g. dead zone, sniper, snap, hotkey, words…",
                                "اكتب مثلاً: خمول، قناص، شفافية، اختصار، كلمات…",
                                lang,
                            ))
                            .desired_width((ui.available_width() - 60.0).max(160.0)),
                    );
                    if !self.advance_search.is_empty() && ui.button("✕").clicked() {
                        self.advance_search.clear();
                    }
                });
            },
        );

        let q = self.advance_search.trim().to_lowercase();
        let searching = !q.is_empty();
        let matches = |keywords: &str| q.is_empty() || keywords.to_lowercase().contains(&q);

        // 1. Pointer & Scroll Fine-Tuning
        if matches(
            "pointer scroll speed acceleration threshold sniper smart fine tilt gate cruise max 4-way المؤشر التمرير السرعة التسارع القناص الذكي الدقيقة اتجاهات",
        ) {
            let m = &mut self.working.mouse;
            advance_section(
                ui,
                lang,
                "pointer",
                &t(
                    "Pointer & Scroll Fine-Tuning",
                    "ضبط المؤشر والتمرير الدقيق",
                    lang,
                ),
                &t(
                    "Axis splits, acceleration curves, sniper/fine zones, and 4-way scroll",
                    "فصل المحاور ومنحنيات التسارع ومناطق الدقة والتمرير",
                    lang,
                ),
                true,
                searching,
                |ui| {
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
                            toggle(ui, &mut m.precision_enabled);
                        },
                    );
                    if m.precision_enabled {
                        row(
                            ui,
                            lang,
                            &t("Fine movement starts at", "تبدأ الحركة الدقيقة عند", lang),
                            &t("Of full deflection", "من أقصى ميل", lang),
                            |ui| {
                                ui.add(
                                    egui::Slider::new(&mut m.precision_zone, 1000.0..=32000.0)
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
                                    egui::Slider::new(&mut m.precision_speed, 0.05..=1.0)
                                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                                );
                            },
                        );
                    }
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
                            ui.add(
                                egui::Slider::new(&mut m.diagonal_range, 0.0..=100.0).suffix("%"),
                            );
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
                        &t(
                            "Lock scroll to 4 directions",
                            "تثبيت التمرير على 4 اتجاهات",
                            lang,
                        ),
                        &t(
                            "Scroll straight up/down or left/right",
                            "تمرير مستقيم للأعلى/الأسفل أو اليمين/اليسار",
                            lang,
                        ),
                        |ui| {
                            toggle(ui, &mut m.scroll_four_way);
                        },
                    );
                },
            );
        }

        // 2. Window & Mouse (AltSnap) Tuning
        if matches(
            "window mouse altsnap physical modifier snap edge distance maximize transparency الشفافية النوافذ الماوس الفيزيائي محاذاة تكبير",
        ) {
            let s = &mut self.working.altsnap;
            advance_section(
                ui,
                lang,
                "altsnap",
                &t(
                    "Window & Mouse (AltSnap) Tuning",
                    "ضبط النوافذ والماوس (AltSnap)",
                    lang,
                ),
                &t(
                    "Physical mouse window hook, edge-snap distance, and transparency step",
                    "تحكم الماوس الفيزيائي بالنوافذ، ومسافة الالتصاق، وخطوة الشفافية",
                    lang,
                ),
                false,
                searching,
                |ui| {
                    row(
                        ui,
                        lang,
                        &t(
                            "Enable physical mouse window control",
                            "تفعيل التحكم بالنوافذ بالماوس الفيزيائي",
                            lang,
                        ),
                        &t(
                            "Leave off if you already run standalone AltSnap or PowerToys",
                            "اتركه معطّلاً إذا كنت تستخدم AltSnap أو PowerToys",
                            lang,
                        ),
                        |ui| {
                            toggle(ui, &mut s.allow_physical_input);
                        },
                    );
                    if s.allow_physical_input {
                        row(
                            ui,
                            lang,
                            &t("Mouse activation modifier", "زر التفعيل للماوس", lang),
                            &t(
                                "Key held while clicking or dragging with the mouse",
                                "المفتاح المضغوط أثناء النقر أو السحب بالماوس",
                                lang,
                            ),
                            |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    for m in ["Alt", "Win", "Ctrl", "Shift"] {
                                        let selected = s.modifier.eq_ignore_ascii_case(m);
                                        if ui.selectable_label(selected, m).clicked() {
                                            s.modifier = m.to_string();
                                        }
                                    }
                                });
                            },
                        );
                    }
                    row(
                        ui,
                        lang,
                        &t("Snap to Screen Edges", "محاذاة لحواف الشاشة", lang),
                        &t(
                            "Windows snap to monitor borders (Aero Snap)",
                            "تلتصق النوافذ بحواف الشاشة بدقة",
                            lang,
                        ),
                        |ui| {
                            toggle(ui, &mut s.snap_to_edges);
                        },
                    );
                    if s.snap_to_edges {
                        row(
                            ui,
                            lang,
                            &t("Snapping Distance", "مسافة المحاذاة", lang),
                            &t(
                                "Distance in pixels before edge snaps (0 = off)",
                                "المسافة بالبكسل للالتصاق بالحافة (0 = معطل)",
                                lang,
                            ),
                            |ui| {
                                ui.add(
                                    egui::Slider::new(&mut s.snap_distance, 0..=50).suffix(" px"),
                                );
                            },
                        );
                        row(
                            ui,
                            lang,
                            &t("Maximize on Top Drag", "تكبير عند السحب للأعلى", lang),
                            &t(
                                "Physical mouse only: dragging a window to the top maximizes it",
                                "للماوس فقط: سحب النافذة لأعلى الشاشة يكبرها",
                                lang,
                            ),
                            |ui| {
                                toggle(ui, &mut s.auto_maximize);
                            },
                        );
                    }
                    row(
                        ui,
                        lang,
                        &t("Transparency Step", "خطوة الشفافية", lang),
                        &t(
                            "Percentage delta when cycling window opacity",
                            "نسبة تغيير شفافية النافذة في كل تبديل",
                            lang,
                        ),
                        |ui| {
                            ui.add(egui::Slider::new(&mut s.transparency_step, 5..=50).suffix("%"));
                        },
                    );
                },
            );
        }

        // 3. Controller Hardware Tuning
        if matches("controller dead zone trigger slot battery خمول زناد منفذ بطارية يد التحكم")
        {
            let c = &mut self.working.controller;
            advance_section(
                ui,
                lang,
                "controller",
                &t("Controller Hardware Tuning", "ضبط عتاد يد التحكم", lang),
                "",
                false,
                searching,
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

        // 4. Keyboard Behavior & Learning
        if matches(
            "keyboard size remember caret arabic split hints learn words الكيبورد لوحة المفاتيح حجم مكان مؤشر العربية منقسم كلمات تعلم",
        ) {
            let learned = self.learned_words;
            let k = &mut self.working.keyboard;
            advance_section(
                ui,
                lang,
                "keyboard",
                &t(
                    "Keyboard Behavior & Learning",
                    "سلوك لوحة المفاتيح والتعلّم",
                    lang,
                ),
                "",
                false,
                searching,
                |ui| {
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
                            toggle(ui, &mut k.start_arabic);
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
                            toggle(ui, &mut k.split_mode);
                        },
                    );
                    row(
                        ui,
                        lang,
                        &t("Show controls when opened", "عرض الاختصارات عند الفتح", lang),
                        "",
                        |ui| {
                            toggle(ui, &mut k.show_hints_on_open);
                        },
                    );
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
                            toggle(ui, &mut k.learn_words);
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
                            if ui
                                .add_enabled(
                                    learned > 0,
                                    egui::Button::new(t(
                                        "Forget learned words…",
                                        "حذف الكلمات المحفوظة…",
                                        lang,
                                    )),
                                )
                                .clicked()
                            {
                                self.confirm = Some(Confirm::ForgetWords);
                            }
                        },
                    );
                },
            );
        }

        // 5. Fullscreen Exceptions, Shortcuts & Maintenance
        if matches(
            "fullscreen exception chrome vlc notifications osd hotkey shortcut ملء الشاشة استثناءات إشعارات اختصار",
        ) {
            advance_section(
                ui,
                lang,
                "exceptions",
                &t(
                    "Fullscreen Exceptions & Shortcut",
                    "استثناءات ملء الشاشة والاختصار",
                    lang,
                ),
                "",
                false,
                searching,
                |ui| {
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
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(t("Quick add:", "إضافة سريعة:", lang))
                            .small()
                            .color(C_DIM),
                    );
                    for common in [
                        "chrome.exe",
                        "msedge.exe",
                        "firefox.exe",
                        "vlc.exe",
                        "mpv.exe",
                        "code.exe",
                    ] {
                        let already = self.working.is_fullscreen_exception(common);
                        if ui
                            .add_enabled(!already, egui::Button::new(common).small())
                            .clicked()
                        {
                            self.working.fullscreen_exceptions.push(common.to_string());
                        }
                    }
                });
                ui.separator();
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
                let allowed_by_admin = crate::platform::elevated_risky_combos_allowed();
                row(
                    ui,
                    lang,
                    &t(
                        "Elevated shell shortcut protection",
                        "حماية اختصارات النظام بصلاحيات المسؤول",
                        lang,
                    ),
                    &t_wrapped(
                        "Blocks Win+R/X/E/S/Q/I/U/Pause and Ctrl+Shift+Esc while elevated. Controlled only by HKLM\\SOFTWARE\\ReverseController\\AllowRiskyElevatedCombos=1 or --allow-risky-elevated-combos (config.json is ignored).",
                        "يحجب Win+R/X/E/S/Q/I/U/Pause وCtrl+Shift+Esc أثناء التشغيل كمسؤول. يُتحكم فيه فقط عبر HKLM\\SOFTWARE\\ReverseController\\AllowRiskyElevatedCombos=1 أو خيار --allow-risky-elevated-combos (يُتجاهل config.json).",
                        lang,
                        50,
                    ),
                    |ui| {
                        let (label, color) = if allowed_by_admin {
                            (t("Allowed (policy)", "مسموح (سياسة)", lang), C_WARN)
                        } else {
                            (t("Blocked", "محجوب", lang), C_GOOD)
                        };
                        ui.colored_label(color, label);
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
                    &t_wrapped(
                        "For example Ctrl+Alt+F8 (must include Ctrl, Alt, Shift, or Win); empty turns it off",
                        "مثل Ctrl+Alt+F8 (يجب تضمين Ctrl أو Alt أو Shift أو Win)؛ اتركه فارغاً لإيقافه",
                        lang,
                        48,
                    ),
                    |ui| {
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut self.hotkey_text)
                                    .hint_text("Ctrl+Alt+F8")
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
                                    "Use Ctrl, Alt, Shift, or Win + a key (e.g. Ctrl+Alt+F8)",
                                    "استخدم Ctrl أو Alt أو Shift أو Win مع مفتاح (مثل Ctrl+Alt+F8)",
                                    lang,
                                ))
                                .color(C_BAD),
                            );
                        }
                    },
                );
                },
            );
        }

        if matches(
            "tutorial diagnostics folder reload restore defaults تشخيص مجلد إعادة تحميل استعادة افتراضيات صيانة",
        ) {
            advance_section(
                ui,
                lang,
                "maintenance",
                &t("Troubleshooting & Maintenance", "حل المشكلات والصيانة", lang),
                &t(
                    "Diagnostics, configuration files, and factory reset",
                    "التشخيص وملفات الإعدادات وإعادة الضبط",
                    lang,
                ),
                false,
                searching,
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
                                self.hotkey_error = false;
                                self.active_profile = if self.working.active_profile.is_empty() {
                                    crate::profiles::DEFAULT_NAME.to_string()
                                } else {
                                    self.working.active_profile.clone()
                                };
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
    }
}
