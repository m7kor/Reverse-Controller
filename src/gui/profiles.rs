//! Profiles page and interaction logic for the settings window.

use super::*;

impl SettingsApp {
    pub(super) fn page_profiles(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang;
        card(
            ui,
            lang,
            &t("Automatic switching", "التبديل التلقائي", lang),
            "",
            |ui| {
                row(
                    ui,
                    lang,
                    &t(
                        "Switch by focused app",
                        "التبديل حسب البرنامج المفتوح",
                        lang,
                    ),
                    &t(
                        "A profile with matching programs takes over; leaving returns to yours",
                        "البروفايل المطابق يتولى، وعند الخروج يعود بروفايلك",
                        lang,
                    ),
                    |ui| {
                        toggle(ui, &mut self.working.auto_profile_switch);
                    },
                );
                row(
                    ui,
                    lang,
                    &t(
                        "Browser & Media presets",
                        "بروفايلات المتصفح والميديا الجاهزة",
                        lang,
                    ),
                    &t(
                        "Adds Browser (Chrome, Edge, Firefox, Brave, Opera) and Media Player (VLC, mpv, MPC-HC) rules without overwriting yours",
                        "يضيف بروفايل المتصفح ومشغل الفيديو مع ربط تلقائي دون استبدال بروفايلاتك",
                        lang,
                    ),
                    |ui| {
                        if ui
                            .button(t("Add presets", "إضافة البروفايلات", lang))
                            .clicked()
                        {
                            match crate::profiles::install_recommended_auto_profiles(
                                &self.profiles_dir,
                            ) {
                                Ok(count) => {
                                    self.refresh_profiles();
                                    let _ = self.persist_now(|c| c.auto_profile_switch = true);
                                    if count == 0 {
                                        self.say(
                                            "Browser & Media profiles already exist; auto-switch enabled",
                                            "بروفايلات المتصفح والميديا موجودة مسبقاً؛ تم تفعيل التبديل التلقائي",
                                        );
                                    } else {
                                        self.say(
                                            &format!("Added {count} preset profile(s) and enabled auto-switch"),
                                            &format!("تمت إضافة {count} بروفايل وتفعيل التبديل التلقائي"),
                                        );
                                    }
                                }
                                Err(e) => self.fail("Could not add presets", "تعذرت إضافة البروفايلات", e),
                            }
                        }
                    },
                );
            },
        );

        let mut activate: Option<String> = None;
        let mut duplicate: Option<(PathBuf, String, String)> = None;
        let active = self.active_profile.clone();
        let list = self.profile_list.clone();
        card(
            ui,
            lang,
            &t("Your profiles", "بروفايلاتك", lang),
            &t(
                "Click one to make it active",
                "انقر على بروفايل لتفعيله",
                lang,
            ),
            |ui| {
                let is_default = active == crate::profiles::DEFAULT_NAME;
                row(
                    ui,
                    lang,
                    &format!("★ {}", t("Default", "الافتراضي", lang)),
                    &t("Built in, always available", "مدمج ومتاح دائماً", lang),
                    |ui| {
                        if is_default {
                            pill(ui, &t("Active", "نشط", lang), C_GOOD);
                        } else if ui.button(t("Use", "تفعيل", lang)).clicked() {
                            activate = Some(crate::profiles::DEFAULT_NAME.to_string());
                        }
                    },
                );
                for p in &list {
                    let stem = p
                        .path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string();
                    let rules = p.processes.join(", ");
                    let help = if rules.is_empty() {
                        t("Manual only", "يدوي فقط", lang)
                    } else {
                        format!("↳ {rules}")
                    };
                    row(ui, lang, &format!("🎮 {}", p.name), &help, |ui| {
                        if ui
                            .small_button("🗑")
                            .on_hover_text(t("Delete", "حذف", lang))
                            .clicked()
                        {
                            if active == stem {
                                self.status = t(
                                    "The active profile cannot be deleted",
                                    "لا يمكن حذف البروفايل النشط",
                                    lang,
                                );
                                self.status_error = true;
                            } else {
                                self.confirm = Some(Confirm::DeleteProfile(p.path.clone()));
                            }
                        }
                        if ui
                            .small_button("⧉")
                            .on_hover_text(t("Duplicate", "نسخ", lang))
                            .clicked()
                        {
                            duplicate = Some((p.path.clone(), stem.clone(), p.name.clone()));
                        }
                        if p.legacy {
                            pill(ui, "AMGP", C_WARN);
                        }
                        if active == stem {
                            pill(ui, &t("Active", "نشط", lang), C_GOOD);
                        } else if ui.button(t("Use", "تفعيل", lang)).clicked() {
                            activate = Some(stem.clone());
                        }
                    });
                }
            },
        );
        if let Some(stem) = activate {
            self.activate_profile(&stem);
        }
        if let Some((path, stem, name)) = duplicate {
            match crate::profiles::load(&path) {
                Ok(mut copy) => {
                    let target = crate::profiles::unique_stem(&self.profiles_dir, &stem);
                    copy.name = Some(format!("{name} copy"));
                    match crate::profiles::save(&self.profiles_dir, &target, &copy) {
                        Ok(_) => {
                            self.refresh_profiles();
                            self.say(
                                &format!("Duplicated to '{target}'"),
                                &format!("تم النسخ إلى '{target}'"),
                            );
                        }
                        Err(e) => self.fail("Duplicate failed", "فشل النسخ", e),
                    }
                }
                Err(e) => self.fail("Duplicate failed", "فشل النسخ", e),
            }
        }

        card(
            ui,
            lang,
            &t(
                "New profile from current buttons",
                "بروفايل جديد من الأزرار الحالية",
                lang,
            ),
            "",
            |ui| {
                row(ui, lang, &t("Name", "الاسم", lang), "", |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_profile_name).desired_width(240.0),
                    );
                });
                row(
                    ui,
                    lang,
                    &t("Programs", "البرامج", lang),
                    &t(
                        "Comma separated. The last added or changed program rule takes priority.",
                        "مفصولة بفاصلة؛ الأولوية لآخر قاعدة برامج أُضيفت أو عُدّلت.",
                        lang,
                    ),
                    |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.new_profile_processes)
                                .hint_text("chrome.exe")
                                .desired_width(240.0),
                        );
                    },
                );
                if ui
                    .add(accent_button(t("Save profile", "حفظ البروفايل", lang)))
                    .clicked()
                {
                    let raw = self.new_profile_name.trim().to_string();
                    let stem = crate::profiles::unique_stem(
                        &self.profiles_dir,
                        if raw.is_empty() { "profile" } else { &raw },
                    );
                    let processes: Vec<String> = self
                        .new_profile_processes
                        .split(',')
                        .map(|s| s.trim().to_ascii_lowercase())
                        .filter(|s| !s.is_empty())
                        .collect();
                    let prof = crate::profiles::Profile {
                        rule_order: 0,
                        name: Some(if raw.is_empty() { stem.clone() } else { raw }),
                        processes,
                        bindings: self.working.bindings.clone(),
                    };
                    match crate::profiles::save(&self.profiles_dir, &stem, &prof) {
                        Ok(_) => {
                            self.refresh_profiles();
                            self.new_profile_name.clear();
                            self.new_profile_processes.clear();
                            self.say(
                                &format!("Saved profile '{stem}'"),
                                &format!("تم حفظ البروفايل '{stem}'"),
                            );
                        }
                        Err(e) => self.fail("Save failed", "فشل الحفظ", e),
                    }
                }
            },
        );

        card(
            ui,
            lang,
            &t("Import", "استيراد", lang),
            &t(
                "AntiMicroX profiles (.amgp) from Downloads or the Desktop",
                "بروفايلات AntiMicroX (.amgp) من التنزيلات أو سطح المكتب",
                lang,
            ),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(t("🔍 Find .amgp files", "🔍 البحث عن ملفات .amgp", lang))
                        .clicked()
                    {
                        self.amgp_candidates = find_amgp_files();
                        if self.amgp_candidates.is_empty() {
                            self.say("No .amgp files found", "لم يتم العثور على ملفات .amgp");
                        }
                    }
                    if ui
                        .button(t("📂 Open profiles folder", "📂 فتح مجلد البروفايلات", lang))
                        .clicked()
                    {
                        crate::platform::shell_open_folder(&self.profiles_dir);
                    }
                    if ui.button(t("↻ Refresh", "↻ تحديث", lang)).clicked() {
                        self.refresh_profiles();
                    }
                });
                let mut imported = None;
                for path in &self.amgp_candidates {
                    let name = path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string();
                    row(ui, lang, &name, &path.display().to_string(), |ui| {
                        if ui
                            .button(t("Import as profile", "استيراد كبروفايل", lang))
                            .clicked()
                        {
                            imported = Some(path.clone());
                        }
                    });
                }
                if let Some(path) = imported {
                    let stem = path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string();
                    let target = crate::profiles::unique_stem(&self.profiles_dir, &stem);
                    match crate::profiles::safe_profile_path(&self.profiles_dir, &target)
                        .and_then(|out| crate::amgp::convert_amgp_file(&path, &out))
                    {
                        Ok(()) => {
                            self.refresh_profiles();
                            self.say(
                                &format!("Imported '{target}'"),
                                &format!("تم استيراد '{target}'"),
                            );
                        }
                        Err(e) => self.fail("Import failed", "فشل الاستيراد", e),
                    }
                }
            },
        );
    }
}
