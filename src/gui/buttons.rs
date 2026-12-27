//! Buttons page and interaction logic for the settings window.

use super::*;

impl SettingsApp {
    /// Teach the app the buttons of a controller it does not know.
    pub(super) fn mapping_card(&mut self, ui: &mut egui::Ui) {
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

    /// Swap the two base stick actions for left-handed use.
    pub(super) fn swap_sticks(&mut self) {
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
    pub(super) fn add_binding(&mut self, input: Input, modifier: Option<Modifier>) {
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
    pub(super) fn open_action_studio(&mut self, input: Input, modifier: Option<Modifier>) {
        if self.working.bindings.iter().any(|b| {
            b.input == input && b.modifier == modifier && matches!(b.action, Action::Modifier(_))
        }) {
            return;
        }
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
    pub(super) fn action_studio(&mut self, ctx: &egui::Context) {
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
        if matches!(current, Action::Modifier(_)) {
            self.editing_binding = None;
            return;
        }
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
                    if modifier.is_none()
                        && self.working.altsnap.enabled
                        && matches!(input, Input::LeftShoulder | Input::RightShoulder)
                    {
                        ui.label(
                            egui::RichText::new(t_wrapped(
                                "Note: holding LB + RB together opens Window mode; quick single taps still run this action.",
                                "ملاحظة: الضغط على LB + RB معاً يفتح وضع النوافذ؛ النقرة الفردية السريعة تبقى تشغّل هذه الوظيفة.",
                                lang,
                                56,
                            ))
                            .size(11.0)
                            .color(C_WARN),
                        );
                    }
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
    pub(super) fn page_buttons(&mut self, ui: &mut egui::Ui, live: &Live) {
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
                    for (preset, label, tip) in [
                        (
                            crate::bindings::BindingPreset::DesktopDefault,
                            t("↺ Default", "↺ الافتراضي", lang),
                            t(
                                "Restore standard desktop mouse and keyboard bindings",
                                "استعادة أزرار الماوس والكيبورد الافتراضية",
                                lang,
                            ),
                        ),
                        (
                            crate::bindings::BindingPreset::MediaSofa,
                            t("📺 Media / Sofa", "📺 وسائط / أريكة", lang),
                            t(
                                "LB/RB control volume; Back+LB/RB skip tracks",
                                "LB/RB للتحكم بالصوت و Back+LB/RB لتبديل المقاطع",
                                lang,
                            ),
                        ),
                        (
                            crate::bindings::BindingPreset::Browsing,
                            t("🌐 Browsing", "🌐 تصفح", lang),
                            t(
                                "LB/RB navigate browser Back and Forward",
                                "LB/RB للرجوع والتقدم في المتصفح",
                                lang,
                            ),
                        ),
                    ] {
                        let active_preset = self.working.bindings == preset.bindings();
                        let stroke_col = if active_preset { C_ACCENT } else { C_WARN };
                        let fill_col = if active_preset {
                            C_ACCENT.gamma_multiply(0.18)
                        } else {
                            C_CARD
                        };
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(label)
                                        .size(12.0)
                                        .color(if active_preset { C_ACCENT } else { C_TEXT }),
                                )
                                .fill(fill_col)
                                .stroke(egui::Stroke::new(1.0_f32, stroke_col.gamma_multiply(0.55)))
                                .corner_radius(egui::CornerRadius::same(16)),
                            )
                            .on_hover_text(tip)
                            .clicked()
                        {
                            self.working.bindings = preset.bindings();
                            self.say(
                                "Preset loaded. Save to apply.",
                                "تم تحميل القالب. اضغط حفظ للتطبيق.",
                            );
                        }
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
            let center_w = (total * 0.34).clamp(280.0, 420.0);
            let side_w = ((total - center_w - 32.0) / 2.0).clamp(160.0, 380.0);
            let block_w = side_w * 2.0 + center_w + 24.0;
            let lead_pad = ((total - block_w) * 0.5).max(0.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                if lead_pad > 0.0 {
                    ui.add_space(lead_pad);
                }
                ui.vertical(|ui| {
                    ui.set_width(side_w);
                    ui.label(
                        egui::RichText::new(t("Left side", "الجهة اليسرى", lang))
                            .size(11.5)
                            .strong()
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
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.set_width(center_w);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new(t(
                                "Controller (3D)",
                                "يد التحكم (ثلاثية الأبعاد)",
                                lang,
                            ))
                            .size(11.5)
                            .strong()
                            .color(C_DIM),
                        );
                    });
                    if let Some(input) =
                        blueprint_controller_canvas(ui, lang, live, trigger, left_dz, right_dz)
                    {
                        canvas_click = Some(input);
                    }
                    ui.add_space(6.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new(t(
                                "Click any control to open Action Studio.",
                                "اضغط أي زر لفتح استوديو الوظائف.",
                                lang,
                            ))
                            .size(10.5)
                            .color(C_DIM),
                        );
                        if pad.is_some() {
                            ui.add_space(4.0);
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
                });
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.set_width(side_w);
                    ui.label(
                        egui::RichText::new(t("Right side", "الجهة اليمنى", lang))
                            .size(11.5)
                            .strong()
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

    pub(super) fn page_buttons_compact(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        card(ui, lang, &t("Window mode", "وضع النوافذ", lang),
            &t_wrapped("Hold LB + RB: right stick moves, left stick resizes, A pin, B close, X roll up, Y transparency, Start maximize/restore, D-pad snap or maximize/minimize",
               "اضغط LB + RB معاً: العصا اليمنى للتحريك، واليسرى لتغيير الحجم، وA للتثبيت، وB للإغلاق، وX للطي، وY للشفافية، وStart للتكبير/الاستعادة، والأسهم للمحاذاة أو التكبير/التصغير", lang, 64), |_| {});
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
                // Back + Start is handled by the engine itself, so only that pair is reserved.
                for input in INPUT_ORDER
                    .iter()
                    .filter(|i| !(modifier == Input::Back && **i == Input::Start))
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
                    .filter(|i| !(modifier == Input::Back && *i == Input::Start) && *i != modifier)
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
}
