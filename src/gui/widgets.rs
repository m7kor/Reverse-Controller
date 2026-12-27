//! Controller visualizations, pointer response graph and reusable UI widgets.

use super::*;

/// Live pointer-speed curve: deflection across the bottom, pointer speed up
/// the side, with the dead, cruise, fine-movement and saturation zones shaded.
pub(super) fn stick_curve_graph(
    ui: &mut egui::Ui,
    lang: GuiLang,
    mouse: &crate::config::MouseSettings,
    dead_zone: u16,
    pad: Option<crate::win32::XINPUT_GAMEPAD>,
) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(260.0, 130.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(
        rect,
        egui::CornerRadius::same(10),
        egui::Color32::from_rgb(20, 22, 28),
    );
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(10),
        egui::Stroke::new(1.0_f32, C_CARD_BORDER),
        egui::StrokeKind::Inside,
    );
    let plot = egui::Rect::from_min_max(
        rect.min + egui::vec2(12.0, 12.0),
        rect.max - egui::vec2(12.0, 22.0),
    );
    let x_of = |value: f32| plot.left() + (value.clamp(0.0, 32767.0) / 32767.0) * plot.width();
    let dead = dead_zone as f32;
    let cruise = mouse.modifier_zone.clamp(0.0, 32767.0);
    let max_zone = mouse.max_zone.clamp(1.0, 32767.0);
    let fine = mouse.precision_zone.clamp(0.0, 32767.0);
    let max_speed = ((mouse.speed + mouse.acceleration) * 1.6).max(1.0);

    // Zone bands.
    for (from, to, color) in [
        (0.0, dead, C_BAD),
        (cruise, max_zone, C_INFO),
        (
            if mouse.precision_enabled {
                fine
            } else {
                max_zone
            },
            max_zone,
            C_GOOD,
        ),
        (max_zone, 32767.0, C_ACCENT),
    ] {
        let left = x_of(from);
        let right = x_of(to);
        if right > left {
            painter.rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(left, plot.top()),
                    egui::pos2(right, plot.bottom()),
                ),
                egui::CornerRadius::ZERO,
                color.gamma_multiply(0.10),
            );
        }
    }

    // Horizontal speed grid.
    for step in 0..=4 {
        let y = plot.bottom() - step as f32 / 4.0 * plot.height();
        painter.line_segment(
            [egui::pos2(plot.left(), y), egui::pos2(plot.right(), y)],
            egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(8)),
        );
    }
    for (value, color) in [
        (dead, C_BAD),
        (cruise, C_INFO),
        (max_zone, C_ACCENT),
        (
            if mouse.precision_enabled {
                fine
            } else {
                max_zone
            },
            C_GOOD,
        ),
    ] {
        let x = x_of(value);
        painter.extend(egui::Shape::dashed_line(
            &[egui::pos2(x, plot.top()), egui::pos2(x, plot.bottom())],
            egui::Stroke::new(1.0_f32, color.gamma_multiply(0.35)),
            4.0,
            4.0,
        ));
    }

    let speed_at =
        |deflection: f32| crate::engine::pointer_preview_speed(deflection, mouse, dead_zone);

    let points: Vec<egui::Pos2> = (0..=120)
        .map(|step| {
            let deflection = step as f32 / 120.0 * 32767.0;
            egui::pos2(
                x_of(deflection),
                plot.bottom() - (speed_at(deflection) / max_speed).clamp(0.0, 1.0) * plot.height(),
            )
        })
        .collect();
    painter.add(egui::Shape::line(
        points,
        egui::Stroke::new(2.0_f32, C_ACCENT),
    ));

    // Axis labels.
    painter.text(
        plot.left_bottom() + egui::vec2(0.0, 12.0),
        egui::Align2::CENTER_CENTER,
        "0%",
        egui::FontId::proportional(8.0),
        C_DIM,
    );
    painter.text(
        plot.right_bottom() + egui::vec2(0.0, 12.0),
        egui::Align2::CENTER_CENTER,
        "100%",
        egui::FontId::proportional(8.0),
        C_DIM,
    );
    painter.text(
        plot.left_top() + egui::vec2(2.0, -1.0),
        egui::Align2::LEFT_TOP,
        format!("{:.0} px/s", max_speed),
        egui::FontId::proportional(8.0),
        C_DIM,
    );
    painter.text(
        plot.left_top() + egui::vec2(2.0, 9.0),
        egui::Align2::LEFT_TOP,
        t("Speed", "السرعة", lang),
        egui::FontId::proportional(8.0),
        C_DIM,
    );

    // The live deflection line and glowing dot.
    if let Some(pad) = pad {
        let deflection = (pad.sThumbLX as f32).hypot(pad.sThumbLY as f32);
        let x = x_of(deflection);
        painter.extend(egui::Shape::dashed_line(
            &[egui::pos2(x, plot.top()), egui::pos2(x, plot.bottom())],
            egui::Stroke::new(1.2_f32, C_GOOD.gamma_multiply(0.6)),
            3.0,
            3.0,
        ));
        let y = plot.bottom() - (speed_at(deflection) / max_speed).clamp(0.0, 1.0) * plot.height();
        let dot = egui::pos2(x, y);
        painter.circle_filled(dot, 5.0, C_GOOD);
        painter.circle_stroke(
            dot,
            8.0,
            egui::Stroke::new(2.0_f32, C_GOOD.gamma_multiply(0.35)),
        );
        painter.text(
            egui::pos2(x, plot.top() + 2.0),
            egui::Align2::CENTER_TOP,
            format!("{:.0}%", deflection / 327.67),
            egui::FontId::proportional(8.0),
            C_GOOD,
        );
    }

    // Legend under the graph.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (color, label) in [
            (C_BAD, t("Deadzone", "منطقة الخمول", lang)),
            (C_INFO, t("Cruise", "الاندفاع", lang)),
            (C_GOOD, t("Fine", "دقيقة", lang)),
            (C_ACCENT, t("Max", "التشبع", lang)),
        ] {
            ui.label(egui::RichText::new("●").color(color).size(9.0));
            ui.label(egui::RichText::new(label).color(C_DIM).size(10.0));
        }
        if pad.is_none() {
            ui.label(
                egui::RichText::new(t(
                    "· connect a controller for live deflection",
                    "· وصّل يد التحكم لعرض الانحراف المباشر",
                    lang,
                ))
                .color(C_DIM)
                .size(10.0),
            );
        }
    });
}

/// Map an egui logical key onto the app's Windows virtual-key abstraction.
pub(super) fn key_from_egui(key: egui::Key) -> Option<Key> {
    use egui::Key as E;
    Some(match key {
        E::A => Key::A,
        E::B => Key::B,
        E::C => Key::C,
        E::D => Key::D,
        E::E => Key::E,
        E::F => Key::F,
        E::G => Key::G,
        E::H => Key::H,
        E::I => Key::I,
        E::J => Key::J,
        E::K => Key::K,
        E::L => Key::L,
        E::M => Key::M,
        E::N => Key::N,
        E::O => Key::O,
        E::P => Key::P,
        E::Q => Key::Q,
        E::R => Key::R,
        E::S => Key::S,
        E::T => Key::T,
        E::U => Key::U,
        E::V => Key::V,
        E::W => Key::W,
        E::X => Key::X,
        E::Y => Key::Y,
        E::Z => Key::Z,
        E::Num0 => Key::D0,
        E::Num1 => Key::D1,
        E::Num2 => Key::D2,
        E::Num3 => Key::D3,
        E::Num4 => Key::D4,
        E::Num5 => Key::D5,
        E::Num6 => Key::D6,
        E::Num7 => Key::D7,
        E::Num8 => Key::D8,
        E::Num9 => Key::D9,
        E::F1 => Key::F1,
        E::F2 => Key::F2,
        E::F3 => Key::F3,
        E::F4 => Key::F4,
        E::F5 => Key::F5,
        E::F6 => Key::F6,
        E::F7 => Key::F7,
        E::F8 => Key::F8,
        E::F9 => Key::F9,
        E::F10 => Key::F10,
        E::F11 => Key::F11,
        E::F12 => Key::F12,
        E::ArrowLeft => Key::Left,
        E::ArrowRight => Key::Right,
        E::ArrowUp => Key::Up,
        E::ArrowDown => Key::Down,
        E::Home => Key::Home,
        E::End => Key::End,
        E::PageUp => Key::PageUp,
        E::PageDown => Key::PageDown,
        E::Insert => Key::Insert,
        E::Delete => Key::Delete,
        E::Enter => Key::Enter,
        E::Escape => Key::Escape,
        E::Space => Key::Space,
        E::Tab => Key::Tab,
        E::Backspace => Key::Backspace,
        E::Comma => Key::OemComma,
        E::Period => Key::OemPeriod,
        E::Minus => Key::OemMinus,
        E::Plus | E::Equals => Key::OemPlus,
        E::Semicolon | E::Colon => Key::OemSemicolon,
        E::Slash | E::Questionmark => Key::OemQuestion,
        E::Backslash | E::Pipe => Key::OemPipe,
        E::OpenBracket => Key::OemOpenBrackets,
        E::CloseBracket => Key::OemCloseBrackets,
        E::Backtick => Key::Oemtilde,
        _ => return None,
    })
}

/// Read the newest physical key press and turn it into a single key or a chord.
///
/// Held modifiers are emitted first so `Ctrl + Shift + K` becomes the same
/// `Action::Combo` shape the shortcut library uses.
pub(super) fn recorded_keys(ctx: &egui::Context) -> Option<Vec<Key>> {
    ctx.input(|input| {
        for event in &input.events {
            if let egui::Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } = event
            {
                if *key == egui::Key::Escape {
                    continue;
                }
                let Some(main) = key_from_egui(*key) else {
                    continue;
                };
                let mut keys = Vec::new();
                if modifiers.ctrl {
                    keys.push(Key::LControl);
                }
                if modifiers.shift {
                    keys.push(Key::LShift);
                }
                if modifiers.alt {
                    keys.push(Key::LMenu);
                }
                if modifiers.mac_cmd || (modifiers.command && !modifiers.ctrl) {
                    keys.push(Key::LWin);
                }
                if !keys.contains(&main) {
                    keys.push(main);
                }
                return Some(keys);
            }
        }
        None
    })
}

/// A large role card used by the stick section of Action Studio.
pub(super) fn stick_role_card(
    ui: &mut egui::Ui,
    rtl: bool,
    label: &str,
    icon: &str,
    accent: egui::Color32,
    selected: bool,
) -> bool {
    let button = egui::Button::new(
        egui::RichText::new(format!("{icon}\n{label}"))
            .size(13.0)
            .color(if selected { accent } else { C_TEXT }),
    )
    .fill(if selected {
        accent.gamma_multiply(0.16)
    } else {
        C_CARD
    })
    .stroke(egui::Stroke::new(
        if selected { 1.6_f32 } else { 1.0_f32 },
        if selected { accent } else { C_CARD_BORDER },
    ))
    .corner_radius(egui::CornerRadius::same(12))
    .min_size(egui::vec2(126.0, 70.0));
    ui.with_layout(
        egui::Layout::top_down(if rtl {
            egui::Align::Max
        } else {
            egui::Align::Min
        }),
        |ui| ui.add(button).clicked(),
    )
    .inner
}

/// One clickable card in the two-column action library.
pub(super) fn action_library_card(
    ui: &mut egui::Ui,
    lang: GuiLang,
    group: ActionGroup,
    en: &str,
    ar_str: &str,
    selected: bool,
) -> bool {
    let accent = group.color();
    let label = t(en, ar_str, lang);
    let frame = egui::Frame::NONE
        .fill(if selected {
            accent.gamma_multiply(0.14)
        } else {
            C_CARD
        })
        .stroke(egui::Stroke::new(
            if selected { 1.4_f32 } else { 1.0_f32 },
            if selected { accent } else { C_CARD_BORDER },
        ))
        .corner_radius(egui::CornerRadius::same(9))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let rtl = lang == GuiLang::Ar;
            let layout = if rtl {
                egui::Layout::right_to_left(egui::Align::Center)
            } else {
                egui::Layout::left_to_right(egui::Align::Center)
            };
            let row_height = ui.spacing().interact_size.y.max(20.0);
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), row_height),
                layout,
                |ui| {
                    ui.label(egui::RichText::new("●").color(accent).size(9.0));
                    ui.label(egui::RichText::new(label).size(12.5).strong());
                },
            );
            ui.with_layout(
                egui::Layout::top_down(if rtl {
                    egui::Align::Max
                } else {
                    egui::Align::Min
                }),
                |ui| {
                    ui.label(
                        egui::RichText::new(group.title(lang))
                            .size(10.0)
                            .color(C_DIM),
                    );
                },
            );
        });
    let response = frame.response.interact(egui::Sense::click());
    if response.hovered() {
        ui.painter().rect_stroke(
            response.rect,
            egui::CornerRadius::same(9),
            egui::Stroke::new(1.0_f32, accent),
            egui::StrokeKind::Inside,
        );
    }
    response.clicked()
}

/// A small category-filter pill.
pub(super) fn filter_pill(
    ui: &mut egui::Ui,
    label: &str,
    color: egui::Color32,
    selected: bool,
) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).size(11.0).color(if selected {
            color
        } else {
            C_DIM
        }))
        .fill(if selected {
            color.gamma_multiply(0.16)
        } else {
            egui::Color32::TRANSPARENT
        })
        .stroke(egui::Stroke::new(
            1.0_f32,
            if selected {
                color.gamma_multiply(0.7)
            } else {
                C_CARD_BORDER
            },
        ))
        .corner_radius(egui::CornerRadius::same(16)),
    )
}

/// A checkbox whose box sits on the reading side (right in RTL).
pub(super) fn check_row(ui: &mut egui::Ui, rtl: bool, value: &mut bool, label: &str) -> bool {
    let layout = if rtl {
        egui::Layout::right_to_left(egui::Align::Center)
    } else {
        egui::Layout::left_to_right(egui::Align::Center)
    };
    let row_height = ui.spacing().interact_size.y;
    let mut changed = false;
    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), row_height), layout, |ui| {
        if ui.checkbox(value, "").changed() {
            changed = true;
        }
        let label = ui.add(egui::Label::new(label).sense(egui::Sense::click()));
        if label.clicked() {
            *value = !*value;
            changed = true;
        }
    });
    changed
}

/// The layer selector pill at the top of the Buttons page.
pub(super) fn layer_pill(
    ui: &mut egui::Ui,
    label: &str,
    accent: egui::Color32,
    selected: bool,
    live: bool,
) -> egui::Response {
    let text = if live {
        format!("● {label}")
    } else {
        label.to_string()
    };
    ui.add(
        egui::Button::new(
            egui::RichText::new(text)
                .size(12.0)
                .strong()
                .color(if selected { accent } else { C_TEXT }),
        )
        .fill(if selected {
            accent.gamma_multiply(0.18)
        } else {
            egui::Color32::TRANSPARENT
        })
        .stroke(egui::Stroke::new(
            if selected { 1.4_f32 } else { 1.0_f32 },
            if selected { accent } else { C_CARD_BORDER },
        ))
        .corner_radius(egui::CornerRadius::same(18)),
    )
}

/// Which modifier (if any) a layer's bindings live under.
pub(super) fn layer_modifier(layer: ButtonsLayerTab) -> Option<Modifier> {
    match layer {
        ButtonsLayerTab::SecondLayer => Some(Modifier::Back),
        ButtonsLayerTab::Base | ButtonsLayerTab::WindowMode => None,
    }
}

/// Does a catalog entry pass the Action Studio's category and text filters?
///
/// Search is deliberately bilingual: an Arabic UI should be searchable with
/// Arabic words, and an English one with English words, regardless of the
/// language the window is currently showing.
pub(super) fn action_matches(
    group: ActionGroup,
    en: &str,
    ar_str: &str,
    filter: Option<ActionGroup>,
    query: &str,
) -> bool {
    if filter.is_some_and(|wanted| wanted != group) {
        return false;
    }
    let query = query.trim();
    if query.is_empty() {
        return true;
    }
    en.to_lowercase().contains(&query.to_lowercase()) || ar_str.contains(query)
}

/// A glyph for the stick role cards, by position in [`stick_actions`].
pub(super) fn stick_icon(index: usize) -> &'static str {
    match index {
        0 => "🖱",
        1 => "🎡",
        2 => "🪟",
        3 => "↔",
        _ => "⛔",
    }
}
