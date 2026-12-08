//! General page and interaction logic for the settings window.

use super::*;

impl SettingsApp {
    pub(super) fn page_general(&mut self, ui: &mut egui::Ui) {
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
                        "Games get all buttons; desktop control resumes on exit",
                        "تتحكم اللعبة بكل الأزرار؛ ويعود التحكم المكتبي بعد الخروج",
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

    pub(super) fn page_about(&mut self, ui: &mut egui::Ui) {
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
