//! Dashboard page and interaction logic for the settings window.

use super::*;

#[derive(Clone, Copy)]
enum PadGlyph {
    A,
    B,
    X,
    Y,
    Lt,
    Rt,
    Lb,
    Rb,
    LeftStick,
    RightStick,
    L3,
    R3,
    DPad,
    Back,
    Start,
    Guide,
    Plus,
}

fn glyph_width(glyph: PadGlyph, style: ControllerStyle) -> f32 {
    match glyph {
        PadGlyph::Plus => 14.0,
        PadGlyph::A
        | PadGlyph::B
        | PadGlyph::X
        | PadGlyph::Y
        | PadGlyph::DPad
        | PadGlyph::Guide => 28.0,
        PadGlyph::LeftStick | PadGlyph::RightStick | PadGlyph::L3 | PadGlyph::R3 => 30.0,
        PadGlyph::Lt | PadGlyph::Rt | PadGlyph::Lb | PadGlyph::Rb => 40.0,
        PadGlyph::Back | PadGlyph::Start => match style {
            ControllerStyle::PlayStation => 48.0,
            ControllerStyle::SwitchPro => 28.0,
            ControllerStyle::Xbox => 44.0,
        },
    }
}

fn draw_ps_symbol(
    painter: &egui::Painter,
    c: egui::Pos2,
    r: f32,
    glyph: PadGlyph,
    color: egui::Color32,
) {
    let stroke = egui::Stroke::new(1.7_f32, color);
    match glyph {
        PadGlyph::A => {
            let d = r * 0.45;
            painter.line_segment([c - egui::vec2(d, d), c + egui::vec2(d, d)], stroke);
            painter.line_segment([c + egui::vec2(-d, d), c + egui::vec2(d, -d)], stroke);
        }
        PadGlyph::B => {
            painter.circle_stroke(c, r * 0.46, stroke);
        }
        PadGlyph::X => {
            let d = r * 0.44;
            painter.rect_stroke(
                egui::Rect::from_center_size(c, egui::vec2(d * 2.0, d * 2.0)),
                egui::CornerRadius::same(1),
                stroke,
                egui::StrokeKind::Middle,
            );
        }
        PadGlyph::Y => {
            let d = r * 0.48;
            let pts = vec![
                c + egui::vec2(0.0, -d),
                c + egui::vec2(d * 0.92, d * 0.78),
                c + egui::vec2(-d * 0.92, d * 0.78),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        _ => {}
    }
}

fn draw_pad_glyph(ui: &mut egui::Ui, glyph: PadGlyph, style: ControllerStyle) {
    match glyph {
        PadGlyph::Plus => {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 24.0), egui::Sense::hover());
            ui.painter_at(rect).text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "+",
                egui::FontId::proportional(13.0),
                C_DIM,
            );
        }
        PadGlyph::A | PadGlyph::B | PadGlyph::X | PadGlyph::Y => {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            let c = rect.center();
            match style {
                ControllerStyle::PlayStation => {
                    let sym_color = match glyph {
                        PadGlyph::A => egui::Color32::from_rgb(96, 165, 250),
                        PadGlyph::B => egui::Color32::from_rgb(248, 113, 113),
                        PadGlyph::X => egui::Color32::from_rgb(232, 121, 249),
                        PadGlyph::Y => egui::Color32::from_rgb(74, 222, 128),
                        _ => C_TEXT,
                    };
                    painter.circle_filled(
                        c + egui::vec2(0.0, 1.5),
                        10.5,
                        egui::Color32::from_rgb(12, 14, 20),
                    );
                    painter.circle_filled(c, 10.5, egui::Color32::from_rgb(38, 43, 54));
                    painter.circle_stroke(
                        c,
                        10.5,
                        egui::Stroke::new(1.1_f32, sym_color.gamma_multiply(0.75)),
                    );
                    draw_ps_symbol(&painter, c, 10.5, glyph, sym_color);
                }
                ControllerStyle::SwitchPro => {
                    let (label, color) = match glyph {
                        PadGlyph::A => ("B", egui::Color32::from_rgb(96, 165, 250)),
                        PadGlyph::B => ("A", C_BAD),
                        PadGlyph::X => ("Y", C_GOOD),
                        PadGlyph::Y => ("X", egui::Color32::from_rgb(241, 196, 15)),
                        _ => unreachable!(),
                    };
                    painter.circle_filled(
                        c + egui::vec2(0.0, 1.5),
                        10.5,
                        egui::Color32::from_rgb(14, 16, 22),
                    );
                    painter.circle_filled(c, 10.5, egui::Color32::from_rgb(46, 51, 63));
                    painter.circle_stroke(c, 10.5, egui::Stroke::new(1.1_f32, color));
                    painter.text(
                        c,
                        egui::Align2::CENTER_CENTER,
                        label,
                        egui::FontId::proportional(10.5),
                        color,
                    );
                }
                ControllerStyle::Xbox => {
                    let (label, color) = match glyph {
                        PadGlyph::A => ("A", C_GOOD),
                        PadGlyph::B => ("B", C_BAD),
                        PadGlyph::X => ("X", C_INFO),
                        PadGlyph::Y => ("Y", egui::Color32::from_rgb(241, 196, 15)),
                        _ => unreachable!(),
                    };
                    painter.circle_filled(
                        c + egui::vec2(0.0, 1.5),
                        10.5,
                        egui::Color32::from_rgb(14, 16, 22),
                    );
                    painter.circle_filled(c, 10.5, color.gamma_multiply(0.86));
                    painter.circle_stroke(c, 10.5, egui::Stroke::new(1.1_f32, color));
                    painter.circle_filled(
                        c - egui::vec2(3.0, 3.2),
                        2.4,
                        egui::Color32::from_white_alpha(75),
                    );
                    painter.text(
                        c,
                        egui::Align2::CENTER_CENTER,
                        label,
                        egui::FontId::proportional(10.5),
                        C_ON_ACCENT,
                    );
                }
            }
        }
        PadGlyph::Lt | PadGlyph::Rt => {
            let is_left = matches!(glyph, PadGlyph::Lt);
            let label = match (style, glyph) {
                (ControllerStyle::PlayStation, PadGlyph::Lt) => "L2",
                (ControllerStyle::PlayStation, PadGlyph::Rt) => "R2",
                (ControllerStyle::SwitchPro, PadGlyph::Lt) => "ZL",
                (ControllerStyle::SwitchPro, PadGlyph::Rt) => "ZR",
                (_, PadGlyph::Lt) => "LT",
                _ => "RT",
            };
            let (rect, _) = ui.allocate_exact_size(egui::vec2(40.0, 30.0), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            let b = rect.shrink2(egui::vec2(2.0, 3.0));
            let paddle = |dy: f32| -> Vec<egui::Pos2> {
                if is_left {
                    vec![
                        egui::pos2(b.left() + 6.0, b.top() + dy),
                        egui::pos2(b.right() - 2.0, b.top() + dy),
                        egui::pos2(b.right(), b.bottom() + dy),
                        egui::pos2(b.left() + 1.0, b.bottom() + dy),
                    ]
                } else {
                    vec![
                        egui::pos2(b.left() + 2.0, b.top() + dy),
                        egui::pos2(b.right() - 6.0, b.top() + dy),
                        egui::pos2(b.right() - 1.0, b.bottom() + dy),
                        egui::pos2(b.left(), b.bottom() + dy),
                    ]
                }
            };
            painter.add(egui::epaint::PathShape::convex_polygon(
                paddle(2.5),
                egui::Color32::from_rgb(13, 15, 21),
                egui::Stroke::NONE,
            ));
            painter.add(egui::epaint::PathShape::convex_polygon(
                paddle(0.0),
                C_ACCENT.gamma_multiply(0.22),
                egui::Stroke::new(1.3_f32, C_ACCENT.gamma_multiply(0.9)),
            ));
            painter.text(
                b.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(10.5),
                C_ACCENT,
            );
        }
        PadGlyph::Lb | PadGlyph::Rb => {
            let is_left = matches!(glyph, PadGlyph::Lb);
            let label = match (style, glyph) {
                (ControllerStyle::PlayStation, PadGlyph::Lb) => "L1",
                (ControllerStyle::PlayStation, PadGlyph::Rb) => "R1",
                (ControllerStyle::SwitchPro, PadGlyph::Lb) => "L",
                (ControllerStyle::SwitchPro, PadGlyph::Rb) => "R",
                (_, PadGlyph::Lb) => "LB",
                _ => "RB",
            };
            let (rect, _) = ui.allocate_exact_size(egui::vec2(40.0, 26.0), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            let box_rect = rect.shrink2(egui::vec2(1.5, 3.0));
            let rounding = if is_left {
                egui::CornerRadius {
                    nw: 11,
                    ne: 4,
                    sw: 4,
                    se: 4,
                }
            } else {
                egui::CornerRadius {
                    nw: 4,
                    ne: 11,
                    sw: 4,
                    se: 4,
                }
            };
            painter.rect_filled(
                box_rect.translate(egui::vec2(0.0, 2.0)),
                rounding,
                egui::Color32::from_rgb(14, 16, 22),
            );
            painter.rect_filled(box_rect, rounding, egui::Color32::from_rgb(54, 61, 75));
            painter.rect_stroke(
                box_rect,
                rounding,
                egui::Stroke::new(1.2_f32, egui::Color32::from_rgb(112, 122, 144)),
                egui::StrokeKind::Inside,
            );
            painter.text(
                box_rect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(10.0),
                C_TEXT,
            );
        }
        PadGlyph::LeftStick | PadGlyph::RightStick | PadGlyph::L3 | PadGlyph::R3 => {
            let (label, press_ring) = match glyph {
                PadGlyph::LeftStick => ("L", false),
                PadGlyph::RightStick => ("R", false),
                PadGlyph::L3 => ("L3", true),
                PadGlyph::R3 => ("R3", true),
                _ => unreachable!(),
            };
            let (rect, _) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            let c = rect.center();
            painter.circle_filled(c, 12.0, egui::Color32::from_rgb(20, 23, 30));
            painter.circle_stroke(
                c,
                12.0,
                egui::Stroke::new(
                    1.2_f32,
                    if press_ring {
                        C_ACCENT.gamma_multiply(0.85)
                    } else {
                        egui::Color32::from_rgb(76, 84, 102)
                    },
                ),
            );
            painter.circle_filled(c, 8.5, egui::Color32::from_rgb(54, 60, 74));
            painter.circle_filled(
                c - egui::vec2(2.5, 2.5),
                1.8,
                egui::Color32::from_white_alpha(40),
            );
            painter.text(
                c,
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(8.5),
                if press_ring { C_ACCENT } else { C_TEXT },
            );
        }
        PadGlyph::DPad => {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            let c = rect.center();
            painter.circle_filled(c, 11.0, egui::Color32::from_rgb(22, 25, 32));
            painter.rect_filled(
                egui::Rect::from_center_size(c, egui::vec2(17.0, 5.5)),
                egui::CornerRadius::same(2),
                egui::Color32::from_rgb(66, 73, 89),
            );
            painter.rect_filled(
                egui::Rect::from_center_size(c, egui::vec2(5.5, 17.0)),
                egui::CornerRadius::same(2),
                egui::Color32::from_rgb(66, 73, 89),
            );
        }
        PadGlyph::Back | PadGlyph::Start => {
            let label = match (style, glyph) {
                (ControllerStyle::PlayStation, PadGlyph::Back) => "Share",
                (ControllerStyle::PlayStation, PadGlyph::Start) => "Opt",
                (ControllerStyle::SwitchPro, PadGlyph::Back) => "−",
                (ControllerStyle::SwitchPro, PadGlyph::Start) => "+",
                (_, PadGlyph::Back) => "Back",
                _ => "Start",
            };
            let w = glyph_width(glyph, style);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 20.0), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            let box_rect = rect.shrink2(egui::vec2(1.0, 2.0));
            painter.rect_filled(
                box_rect,
                egui::CornerRadius::same(8),
                egui::Color32::from_rgb(44, 49, 61),
            );
            painter.rect_stroke(
                box_rect,
                egui::CornerRadius::same(8),
                egui::Stroke::new(1.0_f32, C_CARD_BORDER),
                egui::StrokeKind::Inside,
            );
            painter.text(
                box_rect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(8.5),
                C_TEXT,
            );
        }
        PadGlyph::Guide => {
            let label = match style {
                ControllerStyle::PlayStation => "PS",
                ControllerStyle::SwitchPro => "⌂",
                ControllerStyle::Xbox => "G",
            };
            let (rect, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            let c = rect.center();
            painter.circle_filled(c, 10.5, egui::Color32::from_rgb(56, 62, 76));
            painter.circle_stroke(
                c,
                10.5,
                egui::Stroke::new(1.2_f32, C_ACCENT.gamma_multiply(0.8)),
            );
            painter.text(
                c,
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(9.0),
                C_ACCENT,
            );
        }
    }
}

fn render_pad_combo(ui: &mut egui::Ui, combo: &[PadGlyph], style: ControllerStyle) {
    let spacing = 4.0;
    let total_w: f32 = combo.iter().map(|&g| glyph_width(g, style)).sum::<f32>()
        + spacing * combo.len().saturating_sub(1) as f32;
    ui.allocate_ui_with_layout(
        egui::vec2(total_w, 30.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            for &g in combo {
                draw_pad_glyph(ui, g, style);
            }
        },
    );
}

impl SettingsApp {
    pub(super) fn page_tutorial(&mut self, ui: &mut egui::Ui, live: &Live) {
        let lang = self.lang;
        let style = ControllerStyle::from_live(live);
        if let Some(pad) = live.pad {
            tutorial_progress(&pad, &mut self.tutorial);
        }
        let done = self.tutorial.iter().filter(|d| **d).count();
        let pct = (done as f32 / TUTORIAL_STEPS as f32 * 100.0).round() as u32;
        card(
            ui,
            lang,
            &t(
                "Welcome to Reverse Controller",
                "أهلاً بك في Reverse Controller",
                lang,
            ),
            &t_wrapped(
                "Your controller now works as a mouse and keyboard. Try each step below; it ticks itself off automatically.",
                "يد التحكم تعمل الآن كماوس وكيبورد. جرّب كل خطوة بالأسفل، وستُعلَّم تلقائياً عند تنفيذها.",
                lang,
                68,
            ),
            |ui| {
                let rtl = lang == GuiLang::Ar;
                let row_layout = if rtl {
                    egui::Layout::right_to_left(egui::Align::Center)
                } else {
                    egui::Layout::left_to_right(egui::Align::Center)
                };
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 24.0),
                    row_layout,
                    |ui| {
                        pill(
                            ui,
                            &format!("{done} / {TUTORIAL_STEPS}  ·  {pct}%"),
                            if done == TUTORIAL_STEPS {
                                C_GOOD
                            } else {
                                C_ACCENT
                            },
                        );
                        if live.pad.is_none() {
                            pill(
                                ui,
                                &t(
                                    "Connect a controller to begin",
                                    "وصّل يد التحكم للبدء",
                                    lang,
                                ),
                                C_WARN,
                            );
                        } else {
                            pill(
                                ui,
                                &t("Controller ready", "يد التحكم جاهزة", lang),
                                C_GOOD,
                            );
                        }
                    },
                );
                ui.add_space(6.0);
                let bar_w = ui.available_width();
                let (bar_rect, _) =
                    ui.allocate_exact_size(egui::vec2(bar_w, 8.0), egui::Sense::hover());
                let painter = ui.painter();
                painter.rect_filled(bar_rect, 4.0, C_CARD_ELEVATED);
                let frac = (done as f32 / TUTORIAL_STEPS as f32).clamp(0.0, 1.0);
                if frac > 0.0 {
                    let fill_rect = egui::Rect::from_min_size(
                        bar_rect.min,
                        egui::vec2(bar_rect.width() * frac, bar_rect.height()),
                    );
                    painter.rect_filled(
                        fill_rect,
                        4.0,
                        if done == TUTORIAL_STEPS {
                            C_GOOD
                        } else {
                            C_ACCENT
                        },
                    );
                }
            },
        );
        let steps: [(&str, &str, &str, &str, &[PadGlyph]); TUTORIAL_STEPS] = [
            (
                "Move the pointer",
                "حرّك المؤشر",
                "Push in any direction",
                "ادفع بأي اتجاه",
                &[PadGlyph::LeftStick],
            ),
            (
                "Click & right-click",
                "النقر الأيسر والأيمن",
                "Left-click / Right-click / Middle-click",
                "نقر أيسر / أيمن / أوسط",
                &[PadGlyph::A, PadGlyph::X, PadGlyph::R3],
            ),
            (
                "Scroll",
                "التمرير",
                "Push up, down, left or right",
                "ادفع للأعلى أو الأسفل أو الجانبين",
                &[PadGlyph::RightStick],
            ),
            (
                "Aim precisely",
                "التصويب الدقيق",
                "Squeeze to slow down while moving",
                "اضغط للإبطاء الدقيق أثناء الحركة",
                &[PadGlyph::Lt, PadGlyph::Plus, PadGlyph::LeftStick],
            ),
            (
                "On-screen keyboard",
                "لوحة المفاتيح الافتراضية",
                "Open / close keyboard",
                "فتح / إغلاق الكيبورد",
                &[PadGlyph::L3],
            ),
            (
                "Radial quick menu",
                "القائمة الدائرية السريعة",
                "Volume, desktop, paste, screenshot",
                "الصوت وسطح المكتب واللصق ولقطة الشاشة",
                &[PadGlyph::Back, PadGlyph::Plus, PadGlyph::R3],
            ),
            (
                "Window control mode",
                "وضع التحكم بالنوافذ",
                "Hold together: move, resize, snap, pin, close",
                "اضغط معاً: تحريك، تحجيم، محاذاة، تثبيت، إغلاق",
                &[PadGlyph::Lb, PadGlyph::Plus, PadGlyph::Rb],
            ),
            (
                "Second layer & Alt+Tab",
                "الطبقة الثانية ومبدل المهام",
                "Alt+Tab switcher or quick window snap",
                "مبدل المهام أو محاذاة النوافذ السريعة",
                &[PadGlyph::Back, PadGlyph::Plus, PadGlyph::Rb],
            ),
        ];
        card(
            ui,
            lang,
            &t("Interactive Walkthrough", "التدريب التفاعلي", lang),
            &t(
                "Complete all 8 core gestures on your controller",
                "نفّذ الحركات الثماني الأساسية على يد التحكم",
                lang,
            ),
            |ui| {
                for (i, (en, ar_title, en_help, ar_help, combo)) in steps.iter().enumerate() {
                    let ok = self.tutorial[i];
                    let rtl = lang == GuiLang::Ar;
                    let outer_layout = if rtl {
                        egui::Layout::right_to_left(egui::Align::Center)
                    } else {
                        egui::Layout::left_to_right(egui::Align::Center)
                    };
                    let right_layout = if rtl {
                        egui::Layout::left_to_right(egui::Align::Center)
                    } else {
                        egui::Layout::right_to_left(egui::Align::Center)
                    };
                    let align = if rtl {
                        egui::Align::Max
                    } else {
                        egui::Align::Min
                    };
                    let row_fill = if ok {
                        C_GOOD.gamma_multiply(0.06)
                    } else {
                        C_CARD_ELEVATED.gamma_multiply(0.55)
                    };
                    let row_border = if ok {
                        C_GOOD.gamma_multiply(0.28)
                    } else {
                        C_HAIRLINE
                    };
                    egui::Frame::NONE
                        .fill(row_fill)
                        .stroke(egui::Stroke::new(1.0_f32, row_border))
                        .corner_radius(egui::CornerRadius::same(11))
                        .inner_margin(egui::Margin::symmetric(12, 10))
                        .show(ui, |ui| {
                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), 44.0),
                                outer_layout,
                                |ui| {
                                    // Crisp numbered status orb instead of raw emoji checkbox.
                                    let (orb_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(28.0, 28.0),
                                        egui::Sense::hover(),
                                    );
                                    let painter = ui.painter();
                                    let orb_fill = if ok {
                                        C_GOOD.gamma_multiply(0.2)
                                    } else {
                                        C_CARD
                                    };
                                    let orb_stroke = if ok { C_GOOD } else { C_CARD_BORDER };
                                    painter.circle_filled(orb_rect.center(), 13.0, orb_fill);
                                    painter.circle_stroke(
                                        orb_rect.center(),
                                        13.0,
                                        egui::Stroke::new(1.2_f32, orb_stroke),
                                    );
                                    painter.text(
                                        orb_rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        if ok {
                                            "✓".to_string()
                                        } else {
                                            format!("{}", i + 1)
                                        },
                                        egui::FontId::proportional(12.5),
                                        if ok { C_GOOD } else { C_DIM },
                                    );
                                    ui.add_space(4.0);
                                    ui.with_layout(egui::Layout::top_down(align), |ui| {
                                        ui.label(
                                            egui::RichText::new(t(en, ar_title, lang))
                                                .strong()
                                                .size(14.0)
                                                .color(if ok { C_GOOD } else { C_TEXT }),
                                        );
                                        ui.horizontal(|ui| {
                                            render_pad_combo(ui, combo, style);
                                            ui.add_space(6.0);
                                            ui.label(
                                                egui::RichText::new(t(en_help, ar_help, lang))
                                                    .size(12.0)
                                                    .color(C_DIM),
                                            );
                                        });
                                    });
                                    ui.with_layout(right_layout, |ui| {
                                        if ok {
                                            pill(ui, &t("Done", "تم", lang), C_GOOD);
                                        } else {
                                            pill(ui, &t("Try it", "جرّبها", lang), C_INFO);
                                        }
                                    });
                                },
                            );
                        });
                    if i + 1 < steps.len() {
                        ui.add_space(6.0);
                    }
                }
            },
        );
        card(
            ui,
            lang,
            &t("Essential Controls Summary", "ملخص الاختصارات الأساسية", lang),
            &t(
                "Everything you need to know at a glance",
                "كل ما تحتاج معرفته بنظرة سريعة",
                lang,
            ),
            |ui| {
                let items: [(&[PadGlyph], &str, &str); 8] = [
                    (
                        &[PadGlyph::Back, PadGlyph::Plus, PadGlyph::Start],
                        "Pause / resume desktop control (works anytime)",
                        "تشغيل / إيقاف التحكم المكتبي (يعمل دائماً)",
                    ),
                    (
                        &[PadGlyph::B],
                        "Backspace (or close on-screen keyboard)",
                        "مسح حرف Backspace (أو إغلاق الكيبورد)",
                    ),
                    (
                        &[PadGlyph::Y],
                        "Play / pause media",
                        "تشغيل / إيقاف الوسائط مؤقتاً",
                    ),
                    (
                        &[PadGlyph::Guide],
                        "Hold 2.5s: Power off wireless controller",
                        "اضغط 2.5 ثانية: إطفاء يد التحكم اللاسلكية",
                    ),
                    (
                        &[PadGlyph::Back, PadGlyph::Plus, PadGlyph::L3],
                        "Toggle drag-lock (hold left click)",
                        "تثبيت السحب (إبقاء الزر الأيسر مضغوطاً)",
                    ),
                    (
                        &[PadGlyph::Rt, PadGlyph::Plus, PadGlyph::DPad],
                        "Select text with Shift + Arrows",
                        "تحديد النص عبر Shift + الأسهم",
                    ),
                    (
                        &[PadGlyph::L3, PadGlyph::Plus, PadGlyph::R3],
                        "In keyboard: Split two-stick typing",
                        "في الكيبورد: وضع الكتابة المقسوم بعصاتين",
                    ),
                    (
                        &[PadGlyph::R3],
                        "In keyboard: Move keyboard position",
                        "في الكيبورد: تحريك موضع لوحة المفاتيح",
                    ),
                ];
                for (idx, (combo, en, ar_str)) in items.iter().enumerate() {
                    let rtl = lang == GuiLang::Ar;
                    let layout = if rtl {
                        egui::Layout::right_to_left(egui::Align::Center)
                    } else {
                        egui::Layout::left_to_right(egui::Align::Center)
                    };
                    egui::Frame::NONE
                        .fill(C_CARD_ELEVATED.gamma_multiply(0.5))
                        .corner_radius(egui::CornerRadius::same(9))
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), 28.0),
                                layout,
                                |ui| {
                                    render_pad_combo(ui, combo, style);
                                    ui.add_space(10.0);
                                    ui.label(
                                        egui::RichText::new(t(en, ar_str, lang))
                                            .size(13.5)
                                            .color(C_TEXT),
                                    );
                                },
                            );
                        });
                    if idx + 1 < items.len() {
                        ui.add_space(4.0);
                    }
                }
            },
        );
        if done == TUTORIAL_STEPS {
            card(
                ui,
                lang,
                &t("🎉 You're all set", "🎉 أصبحت جاهزاً", lang),
                "",
                |ui| {
                    ui.label(t(
                        "You have completed every core gesture! Explore Buttons to customize any shortcut, or Profiles to set per-app layouts.",
                        "أتممت جميع الحركات الأساسية! استكشف صفحة الأزرار لتخصيص أي اختصار، أو البروفايلات لضبط أوضاع مخصصة لكل برنامج.",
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
                .button(t("🔘 Every button →", "🔘 كل الأزرار ←", lang))
                .clicked()
            {
                self.page = SettingsPage::Buttons;
            }
            if ui
                .button(t("🗖 Window mode →", "🗖 وضع النوافذ ←", lang))
                .clicked()
            {
                self.page = SettingsPage::AltSnap;
            }
        });
    }
}
