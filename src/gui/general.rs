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
            &t("Privacy & license", "الخصوصية والترخيص", lang),
            &format!("v{}", env!("CARGO_PKG_VERSION")),
            |ui| {
                ui.label(egui::RichText::new(t(
                    "🔒 Private: the app itself makes no internet connection and collects no telemetry. Settings and learned words stay on this PC. Note: the optional Dictate button (Win+H) opens Windows Voice Typing, which uses Microsoft's online speech recognition.",
                    "🔒 خصوصية: البرنامج نفسه يعمل بدون إنترنت وبدون جمع بيانات، وتبقى الإعدادات والكلمات المتعلَّمة على هذا الجهاز. ملاحظة: زر الإملاء الاختياري (Win+H) يفتح الإملاء الصوتي في ويندوز، الذي يعتمد على خدمة مايكروسوفت عبر الإنترنت.",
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
                    ui.label(
                        egui::RichText::new(t(
                            "PolyForm Noncommercial 1.0.0",
                            "رخصة PolyForm للاستخدام غير التجاري 1.0.0",
                            lang,
                        ))
                        .small()
                        .color(C_DIM),
                    );
                });
            },
        );

        if ui
            .button(t(
                "🛠 Exceptions, hotkey, diagnostics & reset in Advance…",
                "🛠 الاستثناءات والاختصار والتشخيص وإعادة الضبط في متقدم…",
                lang,
            ))
            .clicked()
        {
            self.page = SettingsPage::Advance;
        }
    }
}
