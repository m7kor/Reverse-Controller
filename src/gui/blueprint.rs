//! Controller blueprint, tutorial progress and window-mode diagrams.

use super::*;

pub(super) const TUTORIAL_STEPS: usize = 8;

/// Tick off tutorial steps from one controller reading. Steps can be done in
/// any order; once done they stay done.
pub(super) fn tutorial_progress(
    pad: &crate::win32::XINPUT_GAMEPAD,
    done: &mut [bool; TUTORIAL_STEPS],
) {
    let tilt = |x: i16, y: i16| (x as f32).hypot(y as f32) / 32767.0;
    let left = tilt(pad.sThumbLX, pad.sThumbLY);
    let b = pad.wButtons;
    let hits = [
        left > 0.6,                             // 1. move the pointer
        b & 0x1000 != 0,                        // 2. click with A
        tilt(pad.sThumbRX, pad.sThumbRY) > 0.6, // 3. scroll
        pad.bLeftTrigger > 128 && left > 0.3,   // 4. precision with LT
        b & 0x0040 != 0,                        // 5. open the keyboard with L3
        b & 0x0020 != 0 && b & 0x0080 != 0,     // 6. quick menu: Back + R3
        b & 0x0100 != 0 && b & 0x0200 != 0,     // 7. window mode: LB + RB
        b & 0x0020 != 0 && (b & 0x020F != 0),   // 8. second layer: Back + D-pad or RB
    ];
    for (d, hit) in done.iter_mut().zip(hits) {
        *d |= hit;
    }
}

/// Is `input` physically down on this XInput packet?
///
/// This is the single source of truth for the live glow on the Buttons page and
/// the controller diagram. Triggers compare against the configured press point,
/// and sticks compare their radial deflection against the configured dead zone.
pub(super) fn is_input_pressed(
    pad: &crate::win32::XINPUT_GAMEPAD,
    input: Input,
    trigger_threshold: u8,
    l_dz: u16,
    r_dz: u16,
) -> bool {
    let buttons = pad.wButtons;
    match input {
        Input::A => buttons & 0x1000 != 0,
        Input::B => buttons & 0x2000 != 0,
        Input::X => buttons & 0x4000 != 0,
        Input::Y => buttons & 0x8000 != 0,
        Input::LeftShoulder => buttons & 0x0100 != 0,
        Input::RightShoulder => buttons & 0x0200 != 0,
        Input::LeftThumb => buttons & 0x0040 != 0,
        Input::RightThumb => buttons & 0x0080 != 0,
        Input::DPadUp => buttons & 0x0001 != 0,
        Input::DPadDown => buttons & 0x0002 != 0,
        Input::DPadLeft => buttons & 0x0004 != 0,
        Input::DPadRight => buttons & 0x0008 != 0,
        Input::Back => buttons & 0x0020 != 0,
        Input::Start => buttons & 0x0010 != 0,
        Input::Guide => buttons & 0x0400 != 0,
        Input::LeftTrigger => pad.bLeftTrigger >= trigger_threshold,
        Input::RightTrigger => pad.bRightTrigger >= trigger_threshold,
        Input::LeftStick => (pad.sThumbLX as f32).hypot(pad.sThumbLY as f32) > l_dz as f32,
        Input::RightStick => (pad.sThumbRX as f32).hypot(pad.sThumbRY as f32) > r_dz as f32,
    }
}

/// Left-side controls, top-to-bottom, in the order the blueprint reads them.
pub(super) const BLUEPRINT_LEFT_INPUTS: [Input; 9] = [
    Input::LeftTrigger,
    Input::LeftShoulder,
    Input::LeftStick,
    Input::LeftThumb,
    Input::Back,
    Input::DPadUp,
    Input::DPadDown,
    Input::DPadLeft,
    Input::DPadRight,
];

/// Right-side controls, top-to-bottom.
pub(super) const BLUEPRINT_RIGHT_INPUTS: [Input; 10] = [
    Input::RightTrigger,
    Input::RightShoulder,
    Input::Guide,
    Input::Start,
    Input::Y,
    Input::B,
    Input::A,
    Input::X,
    Input::RightStick,
    Input::RightThumb,
];

/// Everything a blueprint card needs from the page, bundled so the card
/// helpers stay readable instead of taking a dozen arguments.
pub(super) struct BlueprintContext<'a> {
    pub(super) lang: GuiLang,
    pub(super) bindings: &'a [PadBindingDef],
    pub(super) modifier: Input,
    pub(super) second_prefix: &'a str,
    pub(super) accent: egui::Color32,
    pub(super) pad: Option<crate::win32::XINPUT_GAMEPAD>,
    pub(super) trigger_threshold: u8,
    pub(super) left_dead_zone: u16,
    pub(super) right_dead_zone: u16,
}

impl BlueprintContext<'_> {
    fn pressed(&self, input: Input) -> bool {
        self.pad.is_some_and(|pad| {
            is_input_pressed(
                &pad,
                input,
                self.trigger_threshold,
                self.left_dead_zone,
                self.right_dead_zone,
            )
        })
    }

    fn action_label(&self, action: &Action) -> String {
        if matches!(action, Action::Modifier(_)) {
            t(
                "Hold for the second layer",
                "اضغط مطولاً للوظائف الإضافية",
                self.lang,
            )
        } else {
            format_action(action, self.lang)
        }
    }
}

/// What a blueprint card is asking the page to do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum CalloutRequest {
    None,
    Edit,
    Remove,
    Add,
}

/// Visual parameters of one callout card.
pub(super) struct BlueprintCard<'a> {
    pub(super) lang: GuiLang,
    pub(super) input: Input,
    pub(super) badge: &'a str,
    pub(super) action: &'a str,
    pub(super) accent: egui::Color32,
    pub(super) pressed: bool,
    pub(super) removable: bool,
}

/// A callout card: a badge with the physical button name and the action it runs.
///
/// The card is clickable as a whole; the small remove button is checked first so
/// deleting a shortcut never opens the editor by accident.
pub(super) fn blueprint_callout_card(
    ui: &mut egui::Ui,
    card: &BlueprintCard<'_>,
) -> (egui::Response, bool) {
    let rtl = card.lang == GuiLang::Ar;
    let fill = if card.pressed {
        C_GOOD.gamma_multiply(0.10)
    } else {
        C_CARD
    };
    let border = if card.pressed { C_GOOD } else { C_CARD_BORDER };
    let mut remove = false;
    let mut remove_rect = None;
    let frame = egui::Frame::NONE
        .fill(fill)
        .stroke(egui::Stroke::new(
            if card.pressed { 1.6_f32 } else { 1.0_f32 },
            border,
        ))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let layout = if rtl {
                egui::Layout::right_to_left(egui::Align::Center)
            } else {
                egui::Layout::left_to_right(egui::Align::Center)
            };
            let row_width = ui.available_width();
            let row_height = ui.spacing().interact_size.y.max(24.0);
            ui.allocate_ui_with_layout(egui::vec2(row_width, row_height), layout, |ui| {
                egui::Frame::NONE
                    .fill(card.accent.gamma_multiply(0.20))
                    .stroke(egui::Stroke::new(1.0_f32, card.accent.gamma_multiply(0.65)))
                    .corner_radius(egui::CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(7, 3))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(card.badge)
                                .size(11.5)
                                .strong()
                                .color(card.accent),
                        );
                    });
                // Reserve the remove button's width before the wrapped label,
                // otherwise the label eats the whole row and the ✕ is pushed
                // out of the card.
                let spacing = ui.spacing().item_spacing.x;
                let reserve = if card.removable { 26.0 } else { 0.0 };
                let label_width = if card.removable {
                    (ui.available_width() - reserve - spacing).max(60.0)
                } else {
                    ui.available_width()
                };
                // Fill the label's whole region and align the text toward the
                // badge (left in LTR, right in RTL). A shrinking label used to
                // leave the RTL text sitting on top of the remove button.
                let label_align = if rtl {
                    egui::Align::Max
                } else {
                    egui::Align::Min
                };
                ui.allocate_ui_with_layout(
                    egui::vec2(label_width, row_height),
                    egui::Layout::top_down(label_align),
                    |ui| {
                        ui.label(
                            egui::RichText::new(card.action)
                                .size(12.5)
                                .color(if card.pressed { C_GOOD } else { C_TEXT }),
                        );
                    },
                );
                if card.removable {
                    // The button region is exactly the reserved strip at the
                    // card's outer edge (right in LTR, left in RTL).
                    let button_layout = if rtl {
                        egui::Layout::left_to_right(egui::Align::Center)
                    } else {
                        egui::Layout::right_to_left(egui::Align::Center)
                    };
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), row_height),
                        button_layout,
                        |ui| {
                            let remove_button = ui.small_button("✕").on_hover_text(t(
                                "Remove shortcut",
                                "إزالة الاختصار",
                                card.lang,
                            ));
                            remove_rect = Some(remove_button.rect);
                            if remove_button.clicked() {
                                remove = true;
                            }
                        },
                    );
                }
            });
        });

    let rect = frame.response.rect;
    let painter = ui.painter();
    if card.pressed {
        painter.rect_stroke(
            rect.expand(2.0),
            egui::CornerRadius::same(12),
            egui::Stroke::new(3.0_f32, C_GOOD.gamma_multiply(0.16)),
            egui::StrokeKind::Inside,
        );
    }
    // A small tick pointing toward the controller in the centre column.
    let tick_color = card.accent.gamma_multiply(0.45);
    if BLUEPRINT_LEFT_INPUTS.contains(&card.input) {
        let end = rect.right_center();
        painter.line_segment(
            [end - egui::vec2(7.0, 0.0), end],
            egui::Stroke::new(1.0_f32, tick_color),
        );
    } else if BLUEPRINT_RIGHT_INPUTS.contains(&card.input) {
        let start = rect.left_center();
        painter.line_segment(
            [start, start + egui::vec2(7.0, 0.0)],
            egui::Stroke::new(1.0_f32, tick_color),
        );
    }

    // The whole card opens the editor, but the ✕ must win when the pointer is
    // over it. The card is registered after its children, so egui's hit test
    // would otherwise make it the top-most click target; keep the card's
    // click area clear of the remove button instead.
    let mut card_response = frame.response;
    if let Some(remove_rect) = remove_rect {
        if rtl {
            card_response.interact_rect.min.x =
                card_response.interact_rect.min.x.max(remove_rect.max.x);
        } else {
            card_response.interact_rect.max.x =
                card_response.interact_rect.max.x.min(remove_rect.min.x);
        }
    }
    let response = card_response.interact(egui::Sense::click());
    if response.hovered() {
        ui.painter().rect_stroke(
            rect,
            egui::CornerRadius::same(10),
            egui::Stroke::new(1.0_f32, card.accent.gamma_multiply(0.8)),
            egui::StrokeKind::Inside,
        );
    }
    (response, remove)
}

/// The dashed "+ Add shortcut" card used by the second layer.
pub(super) fn blueprint_add_card(
    ui: &mut egui::Ui,
    lang: GuiLang,
    input: Input,
    accent: egui::Color32,
) -> bool {
    let rtl = lang == GuiLang::Ar;
    let frame = egui::Frame::NONE
        .fill(egui::Color32::TRANSPARENT)
        .stroke(egui::Stroke::NONE)
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let layout = if rtl {
                egui::Layout::right_to_left(egui::Align::Center)
            } else {
                egui::Layout::left_to_right(egui::Align::Center)
            };
            let row_width = ui.available_width();
            let row_height = ui.spacing().interact_size.y.max(24.0);
            ui.allocate_ui_with_layout(egui::vec2(row_width, row_height), layout, |ui| {
                egui::Frame::NONE
                    .fill(C_DIM.gamma_multiply(0.12))
                    .stroke(egui::Stroke::new(1.0_f32, C_DIM.gamma_multiply(0.35)))
                    .corner_radius(egui::CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(7, 3))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(input_short(input))
                                .size(11.5)
                                .color(C_DIM),
                        );
                    });
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), row_height),
                    egui::Layout::top_down(if rtl {
                        egui::Align::Max
                    } else {
                        egui::Align::Min
                    }),
                    |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "+ {}",
                                t("Add shortcut", "إضافة اختصار", lang)
                            ))
                            .size(12.0)
                            .color(C_DIM),
                        );
                    },
                );
            });
        });

    let rect = frame.response.rect;
    let painter = ui.painter();
    let points = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
        rect.left_top(),
    ];
    painter.extend(egui::Shape::dashed_line(
        &points,
        egui::Stroke::new(1.0_f32, accent.gamma_multiply(0.35)),
        5.0,
        4.0,
    ));

    let response = frame.response.interact(egui::Sense::click());
    if response.hovered() {
        painter.rect_stroke(
            rect,
            egui::CornerRadius::same(10),
            egui::Stroke::new(1.0_f32, accent),
            egui::StrokeKind::Inside,
        );
    }
    response.clicked()
}

/// A non-clickable card for reserved or informational rows.
pub(super) fn blueprint_info_card(
    ui: &mut egui::Ui,
    lang: GuiLang,
    badge: &str,
    action: &str,
    accent: egui::Color32,
    pressed: bool,
) {
    let rtl = lang == GuiLang::Ar;
    let frame = egui::Frame::NONE
        .fill(if pressed {
            C_GOOD.gamma_multiply(0.10)
        } else {
            C_CARD
        })
        .stroke(egui::Stroke::new(
            if pressed { 1.6_f32 } else { 1.0_f32 },
            if pressed { C_GOOD } else { C_CARD_BORDER },
        ))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let layout = if rtl {
                egui::Layout::right_to_left(egui::Align::Center)
            } else {
                egui::Layout::left_to_right(egui::Align::Center)
            };
            let row_width = ui.available_width();
            let row_height = ui.spacing().interact_size.y.max(24.0);
            ui.allocate_ui_with_layout(egui::vec2(row_width, row_height), layout, |ui| {
                egui::Frame::NONE
                    .fill(accent.gamma_multiply(0.14))
                    .stroke(egui::Stroke::new(1.0_f32, accent.gamma_multiply(0.45)))
                    .corner_radius(egui::CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(7, 3))
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(badge).size(11.5).strong().color(accent));
                    });
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), row_height),
                    egui::Layout::top_down(if rtl {
                        egui::Align::Max
                    } else {
                        egui::Align::Min
                    }),
                    |ui| {
                        ui.label(egui::RichText::new(action).size(12.0).color(if pressed {
                            C_GOOD
                        } else {
                            C_DIM
                        }));
                    },
                );
            });
        });
    if pressed {
        ui.painter().rect_stroke(
            frame.response.rect.expand(2.0),
            egui::CornerRadius::same(12),
            egui::Stroke::new(3.0_f32, C_GOOD.gamma_multiply(0.16)),
            egui::StrokeKind::Inside,
        );
    }
}

pub(super) fn base_layer_card(
    ui: &mut egui::Ui,
    ctx: &BlueprintContext<'_>,
    input: Input,
) -> CalloutRequest {
    let Some(binding) = ctx
        .bindings
        .iter()
        .find(|b| b.input == input && b.modifier.is_none())
    else {
        return if blueprint_add_card(ui, ctx.lang, input, ctx.accent) {
            CalloutRequest::Add
        } else {
            CalloutRequest::None
        };
    };
    if matches!(binding.action, Action::Modifier(_)) {
        blueprint_info_card(
            ui,
            ctx.lang,
            input_short(input),
            &ctx.action_label(&binding.action),
            C_INFO,
            ctx.pressed(input),
        );
        return CalloutRequest::None;
    }
    let action = ctx.action_label(&binding.action);
    let (response, _) = blueprint_callout_card(
        ui,
        &BlueprintCard {
            lang: ctx.lang,
            input,
            badge: input_short(input),
            action: &action,
            accent: ctx.accent,
            pressed: ctx.pressed(input),
            removable: false,
        },
    );
    if response.clicked() {
        CalloutRequest::Edit
    } else {
        CalloutRequest::None
    }
}

pub(super) fn second_layer_card(
    ui: &mut egui::Ui,
    ctx: &BlueprintContext<'_>,
    input: Input,
) -> CalloutRequest {
    if input == ctx.modifier {
        blueprint_info_card(
            ui,
            ctx.lang,
            input_short(input),
            &t(
                "Modifier — hold for this layer",
                "زر التعديل — اضغط مطولاً لهذه الطبقة",
                ctx.lang,
            ),
            C_INFO,
            ctx.pressed(input),
        );
        return CalloutRequest::None;
    }
    if input == Input::Start {
        let badge = format!("{}{}", ctx.second_prefix, input_short(input));
        blueprint_info_card(
            ui,
            ctx.lang,
            &badge,
            &t(
                "Turns desktop control on/off",
                "يشغّل/يوقف التحكم المكتبي",
                ctx.lang,
            ),
            C_WARN,
            ctx.pressed(input),
        );
        return CalloutRequest::None;
    }

    if let Some(binding) = ctx
        .bindings
        .iter()
        .find(|b| b.input == input && b.modifier == Some(Modifier::Back))
    {
        let action = ctx.action_label(&binding.action);
        let badge = format!("{}{}", ctx.second_prefix, input_short(input));
        let (response, remove) = blueprint_callout_card(
            ui,
            &BlueprintCard {
                lang: ctx.lang,
                input,
                badge: &badge,
                action: &action,
                accent: ctx.accent,
                pressed: ctx.pressed(input),
                removable: true,
            },
        );
        if remove {
            CalloutRequest::Remove
        } else if response.clicked() {
            CalloutRequest::Edit
        } else {
            CalloutRequest::None
        }
    } else if blueprint_add_card(ui, ctx.lang, input, ctx.accent) {
        CalloutRequest::Add
    } else {
        CalloutRequest::None
    }
}

/// Draw the vector controller and return the control the user clicked.
///
/// The silhouette is deliberately vector-only (no textures): it stays crisp at
/// any DPI, and every control is also a hit target that opens Action Studio.
pub(super) fn blueprint_controller_canvas(
    ui: &mut egui::Ui,
    lang: GuiLang,
    live: &Live,
    trigger_threshold: u8,
    left_dead_zone: u16,
    right_dead_zone: u16,
) -> Option<Input> {
    let canvas_w = ui.available_width().clamp(280.0, 420.0);
    let canvas_h = (canvas_w * (250.0 / 340.0)).round();
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(canvas_w, canvas_h), egui::Sense::click());
    let painter = ui.painter_at(rect);
    let origin = rect.min;
    // Normalized 340x250 design space scaled uniformly to the allocated canvas.
    let sx = canvas_w / 340.0;
    let sy = canvas_h / 250.0;
    let s = sx.min(sy);
    let pad_vec = egui::vec2((canvas_w - 340.0 * s) * 0.5, (canvas_h - 250.0 * s) * 0.5);

    let pad = live.pad;
    let (left_x, left_y) = pad.map_or((0.0, 0.0), |pad| {
        (
            (pad.sThumbLX as f32 / 32767.0).clamp(-1.0, 1.0),
            (pad.sThumbLY as f32 / 32767.0).clamp(-1.0, 1.0),
        )
    });
    let (right_x, right_y) = pad.map_or((0.0, 0.0), |pad| {
        (
            (pad.sThumbRX as f32 / 32767.0).clamp(-1.0, 1.0),
            (pad.sThumbRY as f32 / 32767.0).clamp(-1.0, 1.0),
        )
    });

    // Subtle interactive Fake-3D parallax tilt from hover or left-stick tilt.
    let hover_tilt = response
        .hover_pos()
        .map(|pos| {
            let nx = ((pos.x - rect.center().x) / (canvas_w * 0.5)).clamp(-1.0, 1.0);
            let ny = ((pos.y - rect.center().y) / (canvas_h * 0.5)).clamp(-1.0, 1.0);
            egui::vec2(nx * 2.2, ny * 1.6)
        })
        .unwrap_or_else(|| egui::vec2(left_x * 1.8, -left_y * 1.4));

    let p = |x: f32, y: f32| origin + pad_vec + egui::vec2(x * s, y * s);
    let pt = |x: f32, y: f32| p(x, y) + hover_tilt * (0.45 * s);
    let pressed = |input: Input| {
        pad.is_some_and(|pad| {
            is_input_pressed(
                &pad,
                input,
                trigger_threshold,
                left_dead_zone,
                right_dead_zone,
            )
        })
    };
    let glow_rect = |r: egui::Rect, rounding: egui::CornerRadius, color: egui::Color32| {
        painter.rect_stroke(
            r.expand(3.0 * s),
            rounding,
            egui::Stroke::new(3.0 * s, color.gamma_multiply(0.24)),
            egui::StrokeKind::Inside,
        );
    };
    let glow_circle = |center: egui::Pos2, radius: f32, color: egui::Color32| {
        painter.circle_stroke(
            center,
            radius + 4.0 * s,
            egui::Stroke::new(3.0 * s, color.gamma_multiply(0.26)),
        );
    };
    let mut hits: Vec<(Input, egui::Rect)> = Vec::new();
    let mut leaders: Vec<(bool, egui::Pos2)> = Vec::new();

    // Studio stage background + subtle radial pedestal glow.
    painter.rect_filled(
        rect,
        egui::CornerRadius::same(16),
        egui::Color32::from_rgb(17, 20, 27),
    );
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(16),
        egui::Stroke::new(1.0_f32, C_CARD_BORDER),
        egui::StrokeKind::Inside,
    );
    // Perspective studio floor lines.
    for i in 1..6 {
        let y = 150.0 + (i as f32) * 18.0;
        let alpha = 4 + i * 2;
        painter.line_segment(
            [p(10.0, y), p(330.0, y)],
            egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(alpha as u8)),
        );
    }
    for i in -4..=4 {
        let top_x = 170.0 + (i as f32) * 28.0;
        let bot_x = 170.0 + (i as f32) * 44.0;
        painter.line_segment(
            [p(top_x, 150.0), p(bot_x, 244.0)],
            egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(7)),
        );
    }

    // Soft multi-layered ambient drop shadow on the studio floor.
    let shadow_center = p(170.0, 156.0);
    for (rx, ry, alpha) in [(132.0, 68.0, 45u8), (114.0, 56.0, 75), (94.0, 44.0, 110)] {
        let mut pts = Vec::with_capacity(28);
        for k in 0..28 {
            let a = (k as f32 / 28.0) * std::f32::consts::TAU;
            pts.push(shadow_center + egui::vec2(a.cos() * rx * s, a.sin() * ry * s));
        }
        painter.add(egui::Shape::convex_polygon(
            pts,
            egui::Color32::from_black_alpha(alpha),
            egui::Stroke::NONE,
        ));
    }

    // Contoured Fake-3D Xbox-style shell polygon generator (perspective foreshortened).
    let shell_points = |dx: f32, dy: f32, widen: f32| -> Vec<egui::Pos2> {
        let coords: [(f32, f32); 20] = [
            (92.0 - widen, 48.0),
            (132.0, 44.0),
            (208.0, 44.0),
            (248.0 + widen, 48.0),
            (272.0 + widen, 64.0),
            (292.0 + widen, 114.0),
            (298.0 + widen, 166.0),
            (286.0 + widen, 200.0),
            (260.0, 208.0),
            (238.0, 194.0),
            (218.0, 160.0),
            (196.0, 148.0),
            (144.0, 148.0),
            (122.0, 160.0),
            (102.0, 194.0),
            (80.0, 208.0),
            (54.0 - widen, 200.0),
            (42.0 - widen, 166.0),
            (48.0 - widen, 114.0),
            (68.0 - widen, 64.0),
        ];
        coords.iter().map(|(x, y)| pt(x + dx, y + dy)).collect()
    };

    // 1. Deep 3D lower chassis extrusion (thickness wall).
    painter.add(egui::Shape::closed_line(
        shell_points(0.0, 12.0, 1.5),
        egui::Stroke::new(2.0 * s, egui::Color32::from_rgb(10, 12, 16)),
    ));
    painter.add(egui::epaint::PathShape::convex_polygon(
        shell_points(0.0, 11.0, 1.0),
        egui::Color32::from_rgb(18, 21, 28),
        egui::Stroke::new(1.2 * s, egui::Color32::from_rgb(44, 50, 62)),
    ));

    // 2. Mid-bevel housing step.
    painter.add(egui::epaint::PathShape::convex_polygon(
        shell_points(0.0, 5.5, 0.5),
        egui::Color32::from_rgb(27, 31, 40),
        egui::Stroke::new(1.0 * s, egui::Color32::from_rgb(56, 63, 78)),
    ));

    // 3. Top sculpted faceplate.
    painter.add(egui::epaint::PathShape::convex_polygon(
        shell_points(0.0, 0.0, 0.0),
        egui::Color32::from_rgb(38, 43, 54),
        egui::Stroke::new(1.3 * s, egui::Color32::from_rgb(88, 97, 118)),
    ));

    // Upper-left studio key-light specular rim & grip contour lines.
    painter.line_segment(
        [pt(98.0, 49.0), pt(242.0, 49.0)],
        egui::Stroke::new(1.4 * s, egui::Color32::from_white_alpha(36)),
    );
    painter.line_segment(
        [pt(62.0, 118.0), pt(74.0, 188.0)],
        egui::Stroke::new(1.2 * s, egui::Color32::from_white_alpha(14)),
    );
    painter.line_segment(
        [pt(278.0, 118.0), pt(266.0, 188.0)],
        egui::Stroke::new(1.2 * s, egui::Color32::from_black_alpha(65)),
    );

    // 3D Triggers (LT / RT or L2 / R2 or ZL / ZR) rising behind the top shoulder plane.
    let style = ControllerStyle::from_live(live);
    let (lt_lbl, rt_lbl, lb_lbl, rb_lbl, bk_lbl, st_lbl, g_lbl) = match style {
        ControllerStyle::PlayStation => ("L2", "R2", "L1", "R1", "SH", "OP", "PS"),
        ControllerStyle::SwitchPro => ("ZL", "ZR", "L", "R", "−", "+", "H"),
        ControllerStyle::Xbox => ("LT", "RT", "LB", "RB", "BK", "ST", "G"),
    };
    let lt_val = pad.map_or(0.0, |p| p.bLeftTrigger as f32 / 255.0);
    let rt_val = pad.map_or(0.0, |p| p.bRightTrigger as f32 / 255.0);
    for (input, x0, analog, label) in [
        (Input::LeftTrigger, 68.0, lt_val, lt_lbl),
        (Input::RightTrigger, 224.0, rt_val, rt_lbl),
    ] {
        let on = pressed(input);
        let color = if on { C_GOOD } else { C_ACCENT };
        let press_drop = analog * 3.0 * s;
        let trig_rect = egui::Rect::from_min_size(
            pt(x0, 18.0) + egui::vec2(0.0, press_drop),
            egui::vec2(48.0 * s, 19.0 * s),
        );
        // 3D trigger side wall.
        painter.rect_filled(
            trig_rect.translate(egui::vec2(0.0, 3.0 * s)),
            egui::CornerRadius::same(7),
            egui::Color32::from_rgb(16, 19, 25),
        );
        if on {
            glow_rect(trig_rect, egui::CornerRadius::same(7), C_GOOD);
        }
        painter.rect_filled(
            trig_rect,
            egui::CornerRadius::same(7),
            if on {
                C_GOOD.gamma_multiply(0.28)
            } else {
                egui::Color32::from_rgb(30, 35, 46)
            },
        );
        if analog > 0.02 {
            let fill_w = (trig_rect.width() - 4.0 * s) * analog;
            let bar = egui::Rect::from_min_size(
                trig_rect.min + egui::vec2(2.0 * s, trig_rect.height() - 4.5 * s),
                egui::vec2(fill_w.max(2.0), 2.5 * s),
            );
            painter.rect_filled(bar, egui::CornerRadius::same(2), color);
        }
        painter.rect_stroke(
            trig_rect,
            egui::CornerRadius::same(7),
            egui::Stroke::new(1.2 * s, color.gamma_multiply(0.75)),
            egui::StrokeKind::Inside,
        );
        painter.text(
            trig_rect.center() - egui::vec2(0.0, 1.0 * s),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(9.5 * s),
            color,
        );
        hits.push((input, trig_rect.expand(3.0 * s)));
        leaders.push((input == Input::LeftTrigger, trig_rect.center()));
    }

    // 3D Bumpers (LB / RB or L1 / R1) along the upper shoulder bevel.
    for (input, x0, label) in [
        (Input::LeftShoulder, 66.0, lb_lbl),
        (Input::RightShoulder, 214.0, rb_lbl),
    ] {
        let on = pressed(input);
        let color = if on { C_GOOD } else { C_TEXT };
        let drop_y = if on { 2.0 * s } else { 0.0 };
        let b_rect = egui::Rect::from_min_size(
            pt(x0, 41.0) + egui::vec2(0.0, drop_y),
            egui::vec2(60.0 * s, 14.0 * s),
        );
        painter.rect_filled(
            b_rect.translate(egui::vec2(0.0, 2.5 * s)),
            egui::CornerRadius::same(6),
            egui::Color32::from_rgb(15, 18, 24),
        );
        if on {
            glow_rect(b_rect, egui::CornerRadius::same(6), C_GOOD);
        }
        painter.rect_filled(
            b_rect,
            egui::CornerRadius::same(6),
            if on {
                C_GOOD.gamma_multiply(0.28)
            } else {
                egui::Color32::from_rgb(50, 56, 69)
            },
        );
        painter.rect_stroke(
            b_rect,
            egui::CornerRadius::same(6),
            egui::Stroke::new(
                1.1 * s,
                if on {
                    C_GOOD
                } else {
                    egui::Color32::from_rgb(96, 105, 126)
                },
            ),
            egui::StrokeKind::Inside,
        );
        painter.text(
            b_rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(8.5 * s),
            color,
        );
        hits.push((input, b_rect.expand(3.0 * s)));
        leaders.push((input == Input::LeftShoulder, b_rect.center()));
    }

    // PlayStation touchpad accent on the center bridge when a Sony pad is active.
    if style == ControllerStyle::PlayStation {
        let tp = egui::Rect::from_center_size(pt(170.0, 66.0), egui::vec2(64.0 * s, 28.0 * s));
        painter.rect_filled(
            tp,
            egui::CornerRadius::same(6),
            egui::Color32::from_rgb(26, 30, 39),
        );
        painter.rect_stroke(
            tp,
            egui::CornerRadius::same(6),
            egui::Stroke::new(1.0 * s, C_ACCENT.gamma_multiply(0.35)),
            egui::StrokeKind::Inside,
        );
    }

    // Sculpted 3D D-Pad dish + raised cross (upper-left on PlayStation, lower-left on Xbox/Switch).
    let dpad = if style == ControllerStyle::PlayStation {
        pt(94.0, 90.0)
    } else {
        pt(124.0, 128.0)
    };
    painter.circle_filled(dpad, 21.0 * s, egui::Color32::from_rgb(24, 27, 34));
    painter.circle_stroke(
        dpad,
        21.0 * s,
        egui::Stroke::new(1.0 * s, egui::Color32::from_white_alpha(14)),
    );
    // 3D cross extrusion shadow.
    painter.rect_filled(
        egui::Rect::from_center_size(
            dpad + egui::vec2(0.0, 2.5 * s),
            egui::vec2(34.0 * s, 11.0 * s),
        ),
        egui::CornerRadius::same(3),
        egui::Color32::from_rgb(14, 16, 21),
    );
    painter.rect_filled(
        egui::Rect::from_center_size(
            dpad + egui::vec2(0.0, 2.5 * s),
            egui::vec2(11.0 * s, 34.0 * s),
        ),
        egui::CornerRadius::same(3),
        egui::Color32::from_rgb(14, 16, 21),
    );
    painter.rect_filled(
        egui::Rect::from_center_size(dpad, egui::vec2(34.0 * s, 11.0 * s)),
        egui::CornerRadius::same(3),
        egui::Color32::from_rgb(48, 54, 67),
    );
    painter.rect_filled(
        egui::Rect::from_center_size(dpad, egui::vec2(11.0 * s, 34.0 * s)),
        egui::CornerRadius::same(3),
        egui::Color32::from_rgb(48, 54, 67),
    );
    for (input, offset, glyph) in [
        (Input::DPadUp, egui::vec2(0.0, -11.5 * s), "▲"),
        (Input::DPadDown, egui::vec2(0.0, 11.5 * s), "▼"),
        (Input::DPadLeft, egui::vec2(-11.5 * s, 0.0), "◀"),
        (Input::DPadRight, egui::vec2(11.5 * s, 0.0), "▶"),
    ] {
        let center = dpad + offset;
        let arm = egui::Rect::from_center_size(center, egui::vec2(10.5 * s, 10.5 * s));
        let on = pressed(input);
        if on {
            glow_rect(arm, egui::CornerRadius::same(3), C_GOOD);
            painter.rect_filled(
                arm,
                egui::CornerRadius::same(3),
                C_GOOD.gamma_multiply(0.55),
            );
        }
        painter.text(
            center,
            egui::Align2::CENTER_CENTER,
            glyph,
            egui::FontId::proportional(6.5 * s),
            if on { C_ON_ACCENT } else { C_DIM },
        );
        hits.push((input, arm.expand(4.0 * s)));
        leaders.push((true, center));
    }

    // Center Guide Orb + Back / Start 3D pills.
    let guide_center = if style == ControllerStyle::PlayStation {
        pt(170.0, 102.0)
    } else {
        pt(170.0, 68.0)
    };
    let guide_on = pressed(Input::Guide);
    if guide_on {
        glow_circle(guide_center, 11.0 * s, C_GOOD);
    }
    painter.circle_filled(
        guide_center + egui::vec2(0.0, 2.0 * s),
        11.0 * s,
        egui::Color32::from_rgb(16, 18, 24),
    );
    painter.circle_filled(
        guide_center,
        11.0 * s,
        if guide_on {
            C_GOOD.gamma_multiply(0.4)
        } else {
            egui::Color32::from_rgb(56, 62, 76)
        },
    );
    painter.circle_stroke(
        guide_center,
        11.0 * s,
        egui::Stroke::new(
            1.3 * s,
            if guide_on {
                C_GOOD
            } else {
                C_ACCENT.gamma_multiply(0.7)
            },
        ),
    );
    painter.text(
        guide_center,
        egui::Align2::CENTER_CENTER,
        g_lbl,
        egui::FontId::proportional(8.0 * s),
        if guide_on { C_ON_ACCENT } else { C_ACCENT },
    );
    hits.push((
        Input::Guide,
        egui::Rect::from_center_size(guide_center, egui::vec2(24.0 * s, 24.0 * s)),
    ));

    for (input, x, label) in [(Input::Back, 142.0, bk_lbl), (Input::Start, 198.0, st_lbl)] {
        let on = pressed(input);
        let pill_rect = egui::Rect::from_center_size(
            pt(x, 86.0) + egui::vec2(0.0, if on { 1.5 * s } else { 0.0 }),
            egui::vec2(20.0 * s, 11.0 * s),
        );
        painter.rect_filled(
            pill_rect.translate(egui::vec2(0.0, 1.8 * s)),
            egui::CornerRadius::same(5),
            egui::Color32::from_rgb(15, 17, 22),
        );
        if on {
            glow_rect(pill_rect, egui::CornerRadius::same(5), C_GOOD);
        }
        painter.rect_filled(
            pill_rect,
            egui::CornerRadius::same(5),
            if on {
                C_GOOD.gamma_multiply(0.32)
            } else {
                egui::Color32::from_rgb(46, 51, 63)
            },
        );
        painter.rect_stroke(
            pill_rect,
            egui::CornerRadius::same(5),
            egui::Stroke::new(1.0 * s, if on { C_GOOD } else { C_CARD_BORDER }),
            egui::StrokeKind::Inside,
        );
        painter.text(
            pill_rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(6.5 * s),
            if on { C_GOOD } else { C_DIM },
        );
        hits.push((input, pill_rect.expand(3.0 * s)));
    }

    // 3D Recessed Left & Right Thumbsticks (symmetrical on PlayStation, offset on Xbox/Switch).
    let left_stick_pos = if style == ControllerStyle::PlayStation {
        pt(128.0, 128.0)
    } else {
        pt(94.0, 90.0)
    };
    for (input, thumb, center, dx, dy, label) in [
        (
            Input::LeftStick,
            Input::LeftThumb,
            left_stick_pos,
            left_x,
            left_y,
            "L3",
        ),
        (
            Input::RightStick,
            Input::RightThumb,
            pt(212.0, 128.0),
            right_x,
            right_y,
            "R3",
        ),
    ] {
        let on = pressed(input);
        let thumb_on = pressed(thumb);
        let well_r = 21.0 * s;
        if on || thumb_on {
            glow_circle(center, well_r, C_GOOD);
        }
        // Recessed socket well.
        painter.circle_filled(center, well_r, egui::Color32::from_rgb(20, 23, 30));
        painter.circle_stroke(
            center,
            well_r,
            egui::Stroke::new(
                1.5 * s,
                if on || thumb_on {
                    C_GOOD
                } else {
                    egui::Color32::from_rgb(66, 73, 89)
                },
            ),
        );
        // 3D stem + dome shadow.
        let inner = center + egui::vec2(dx * 8.0 * s, -dy * 8.0 * s);
        painter.line_segment(
            [center, inner],
            egui::Stroke::new(7.0 * s, egui::Color32::from_rgb(14, 16, 21)),
        );
        painter.circle_filled(
            inner + egui::vec2(0.0, 3.0 * s),
            12.5 * s,
            egui::Color32::from_rgb(14, 16, 22),
        );
        // Outer rubberized dome lip.
        painter.circle_filled(inner, 12.5 * s, egui::Color32::from_rgb(56, 62, 76));
        painter.circle_stroke(
            inner,
            12.5 * s,
            egui::Stroke::new(
                1.3 * s,
                if on {
                    C_ACCENT
                } else {
                    egui::Color32::from_rgb(104, 113, 134)
                },
            ),
        );
        // Concave inner dish + specular dot.
        painter.circle_filled(inner, 8.2 * s, egui::Color32::from_rgb(36, 40, 50));
        painter.circle_filled(
            inner - egui::vec2(3.5 * s, 3.5 * s),
            2.2 * s,
            egui::Color32::from_white_alpha(38),
        );
        painter.circle_filled(inner, 2.5 * s, if on { C_ACCENT } else { C_DIM });
        painter.text(
            center + egui::vec2(0.0, 29.0 * s),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(7.5 * s),
            if thumb_on { C_GOOD } else { C_DIM },
        );
        hits.push((
            input,
            egui::Rect::from_center_size(center, egui::vec2(44.0 * s, 44.0 * s)),
        ));
        let thumb_badge = egui::Rect::from_center_size(
            center + egui::vec2(0.0, 29.0 * s),
            egui::vec2(20.0 * s, 11.0 * s),
        );
        hits.push((thumb, thumb_badge.expand(2.0 * s)));
        leaders.push((
            input == Input::LeftStick,
            center
                - egui::vec2(
                    if input == Input::LeftStick {
                        well_r
                    } else {
                        -well_r
                    },
                    0.0,
                ),
        ));
    }

    // 3D Glossy Face Dome Buttons (ABXY / PlayStation △○✕□ / Switch BAYX).
    let face_buttons = match style {
        ControllerStyle::PlayStation => [
            (
                Input::Y,
                egui::vec2(0.0, -21.0 * s),
                "△",
                egui::Color32::from_rgb(74, 222, 128),
            ),
            (
                Input::A,
                egui::vec2(0.0, 21.0 * s),
                "✕",
                egui::Color32::from_rgb(96, 165, 250),
            ),
            (
                Input::X,
                egui::vec2(-21.0 * s, 0.0),
                "□",
                egui::Color32::from_rgb(232, 121, 249),
            ),
            (
                Input::B,
                egui::vec2(21.0 * s, 0.0),
                "○",
                egui::Color32::from_rgb(248, 113, 113),
            ),
        ],
        ControllerStyle::SwitchPro => [
            (
                Input::Y,
                egui::vec2(0.0, -21.0 * s),
                "X",
                egui::Color32::from_rgb(241, 196, 15),
            ),
            (Input::A, egui::vec2(0.0, 21.0 * s), "B", C_INFO),
            (Input::X, egui::vec2(-21.0 * s, 0.0), "Y", C_GOOD),
            (Input::B, egui::vec2(21.0 * s, 0.0), "A", C_BAD),
        ],
        ControllerStyle::Xbox => [
            (
                Input::Y,
                egui::vec2(0.0, -21.0 * s),
                "Y",
                egui::Color32::from_rgb(241, 196, 15),
            ),
            (Input::A, egui::vec2(0.0, 21.0 * s), "A", C_GOOD),
            (Input::X, egui::vec2(-21.0 * s, 0.0), "X", C_INFO),
            (Input::B, egui::vec2(21.0 * s, 0.0), "B", C_BAD),
        ],
    };
    for (input, offset, label, color) in face_buttons {
        let on = pressed(input);
        let base_center = pt(246.0, 90.0) + offset;
        let center = base_center + egui::vec2(0.0, if on { 1.8 * s } else { 0.0 });
        let btn_r = 9.8 * s;
        // 3D extruded skirt.
        painter.circle_filled(
            base_center + egui::vec2(0.0, 2.5 * s),
            btn_r,
            egui::Color32::from_rgb(15, 17, 23),
        );
        if on {
            glow_circle(center, btn_r, C_GOOD);
        }
        painter.circle_filled(
            center,
            btn_r,
            color.gamma_multiply(if on { 1.0 } else { 0.78 }),
        );
        painter.circle_stroke(
            center,
            btn_r,
            egui::Stroke::new(
                1.2 * s,
                if on {
                    C_GOOD
                } else {
                    color.gamma_multiply(0.95)
                },
            ),
        );
        // Specular dome highlight.
        painter.circle_filled(
            center - egui::vec2(2.8 * s, 3.0 * s),
            2.6 * s,
            egui::Color32::from_white_alpha(72),
        );
        painter.text(
            center,
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(9.5 * s),
            C_ON_ACCENT,
        );
        hits.push((
            input,
            egui::Rect::from_center_size(base_center, egui::vec2(23.0 * s, 23.0 * s)),
        ));
        leaders.push((false, center));
    }

    // Leader lines and their blueprint spine dots.
    let spine_color = egui::Color32::from_white_alpha(18);
    let left_spine_x = rect.min.x + 8.0 * s;
    let right_spine_x = rect.max.x - 8.0 * s;
    painter.line_segment(
        [
            egui::pos2(left_spine_x, rect.min.y + 22.0 * s),
            egui::pos2(left_spine_x, rect.max.y - 26.0 * s),
        ],
        egui::Stroke::new(1.0_f32, spine_color),
    );
    painter.line_segment(
        [
            egui::pos2(right_spine_x, rect.min.y + 22.0 * s),
            egui::pos2(right_spine_x, rect.max.y - 26.0 * s),
        ],
        egui::Stroke::new(1.0_f32, spine_color),
    );
    for (left, target) in leaders {
        let start = egui::pos2(if left { left_spine_x } else { right_spine_x }, target.y);
        painter.line_segment(
            [start, target],
            egui::Stroke::new(1.0_f32, C_ACCENT.gamma_multiply(0.20)),
        );
        painter.circle_filled(start, 2.0 * s, C_ACCENT.gamma_multiply(0.50));
    }

    // Hover highlight and a readable label at the bottom.
    let hovered = response.hover_pos().and_then(|pos| {
        hits.iter()
            .rev()
            .find(|(_, r)| r.contains(pos))
            .map(|(input, _)| *input)
    });
    if let Some(input) = hovered {
        if let Some((_, r)) = hits.iter().rev().find(|(i, _)| *i == input) {
            painter.rect_stroke(
                *r,
                egui::CornerRadius::same(6),
                egui::Stroke::new(1.1_f32, C_TEXT.gamma_multiply(0.75)),
                egui::StrokeKind::Inside,
            );
        }
        let label_rect = egui::Rect::from_center_size(
            egui::pos2(rect.center().x, rect.bottom() - 15.0 * s),
            egui::vec2(175.0 * s, 19.0 * s),
        );
        painter.rect_filled(
            label_rect,
            egui::CornerRadius::same(9),
            egui::Color32::from_black_alpha(200),
        );
        painter.text(
            label_rect.center(),
            egui::Align2::CENTER_CENTER,
            format_input(input, lang),
            egui::FontId::proportional(10.0 * s),
            C_TEXT,
        );
    }

    if response.clicked() {
        response.interact_pointer_pos().and_then(|pos| {
            hits.iter()
                .rev()
                .find(|(_, r)| r.contains(pos))
                .map(|(input, _)| *input)
        })
    } else {
        None
    }
}

/// The LB + RB window layer, drawn as a live window being moved and resized.
///
/// Returns true when the user asked to jump to the full window settings page.
pub(super) fn window_mode_diagram(ui: &mut egui::Ui, lang: GuiLang, live: &Live) -> bool {
    let width = ui.available_width().clamp(320.0, 640.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 250.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let pad = live.pad;
    let window_held =
        pad.is_some_and(|pad| pad.wButtons & 0x0100 != 0 && pad.wButtons & 0x0200 != 0);
    let (rx, ry) = pad.map_or((0.0, 0.0), |pad| {
        (
            (pad.sThumbRX as f32 / 32767.0).clamp(-1.0, 1.0),
            (pad.sThumbRY as f32 / 32767.0).clamp(-1.0, 1.0),
        )
    });
    let (lx, ly) = pad.map_or((0.0, 0.0), |pad| {
        (
            (pad.sThumbLX as f32 / 32767.0).clamp(-1.0, 1.0),
            (pad.sThumbLY as f32 / 32767.0).clamp(-1.0, 1.0),
        )
    });

    painter.rect_filled(
        rect,
        egui::CornerRadius::same(16),
        egui::Color32::from_rgb(17, 20, 27),
    );
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(16),
        egui::Stroke::new(1.0_f32, C_CARD_BORDER),
        egui::StrokeKind::Inside,
    );
    for i in 1..6 {
        let y = 155.0 + (i as f32) * 18.0;
        let alpha = 4 + i * 2;
        painter.line_segment(
            [
                rect.min + egui::vec2(10.0, y),
                egui::pos2(rect.max.x - 10.0, rect.min.y + y),
            ],
            egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(alpha as u8)),
        );
    }
    for x in (0..(width as i32)).step_by(24) {
        painter.line_segment(
            [
                rect.min + egui::vec2(x as f32, 0.0),
                rect.min + egui::vec2(x as f32, 250.0),
            ],
            egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(4)),
        );
    }

    // A live status pill at the top.
    let status = if window_held {
        t(
            "● LB + RB active — move with the right stick, resize with the left",
            "● LB + RB نشط — حرّك بالعصا اليمنى وغيّر الحجم باليسرى",
            lang,
        )
    } else {
        t(
            "Hold LB + RB on the controller to try it live",
            "اضغط LB + RB على يد التحكم لتجربته مباشرة",
            lang,
        )
    };
    let status_color = if window_held { C_GOOD } else { C_DIM };
    let status_rect = egui::Rect::from_center_size(
        egui::pos2(rect.center().x, rect.top() + 20.0),
        egui::vec2((width - 24.0).min(430.0), 22.0),
    );
    painter.rect_filled(
        status_rect,
        egui::CornerRadius::same(11),
        status_color.gamma_multiply(0.12),
    );
    painter.rect_stroke(
        status_rect,
        egui::CornerRadius::same(11),
        egui::Stroke::new(1.0_f32, status_color.gamma_multiply(0.5)),
        egui::StrokeKind::Inside,
    );
    painter.text(
        status_rect.center(),
        egui::Align2::CENTER_CENTER,
        &status,
        egui::FontId::proportional(10.0),
        status_color,
    );

    let badge_w = (width * 0.24).clamp(96.0, 150.0);
    let window_w = (width - 2.0 * badge_w - 42.0).max(120.0);
    let window_h = 112.0;
    let window_rect = egui::Rect::from_center_size(
        egui::pos2(
            rect.center().x + if window_held { rx * 10.0 } else { 0.0 },
            rect.center().y + 12.0 + if window_held { -ry * 8.0 } else { 0.0 },
        ),
        egui::vec2(
            window_w
                + if window_held {
                    ly.abs().max(lx.abs()) * 14.0
                } else {
                    0.0
                },
            window_h + if window_held { ly.abs() * 10.0 } else { 0.0 },
        ),
    );

    // Window shadow, frame, title bar and resize handle.
    painter.rect_filled(
        window_rect.translate(egui::vec2(0.0, 5.0)).expand(2.0),
        egui::CornerRadius::same(10),
        egui::Color32::from_black_alpha(100),
    );
    painter.rect_filled(
        window_rect,
        egui::CornerRadius::same(10),
        egui::Color32::from_rgb(32, 35, 44),
    );
    painter.rect_stroke(
        window_rect,
        egui::CornerRadius::same(10),
        egui::Stroke::new(1.5_f32, if window_held { C_WINDOW } else { C_CARD_BORDER }),
        egui::StrokeKind::Inside,
    );
    let title_bar =
        egui::Rect::from_min_size(window_rect.min, egui::vec2(window_rect.width(), 20.0));
    painter.rect_filled(
        title_bar,
        egui::CornerRadius {
            nw: 10,
            ne: 10,
            sw: 0,
            se: 0,
        },
        egui::Color32::from_rgb(42, 46, 58),
    );
    for (i, color) in [C_BAD, C_WARN, C_GOOD].into_iter().enumerate() {
        painter.circle_filled(
            title_bar.left_center() + egui::vec2(12.0 + i as f32 * 10.0, 0.0),
            3.0,
            color.gamma_multiply(0.85),
        );
    }
    painter.text(
        title_bar.center(),
        egui::Align2::CENTER_CENTER,
        t("Window", "نافذة", lang),
        egui::FontId::proportional(9.0),
        C_DIM,
    );
    let handle = window_rect.right_bottom() - egui::vec2(13.0, 13.0);
    painter.line_segment(
        [handle, handle + egui::vec2(9.0, 0.0)],
        egui::Stroke::new(1.5_f32, C_WINDOW.gamma_multiply(0.8)),
    );
    painter.line_segment(
        [handle + egui::vec2(0.0, 5.0), handle + egui::vec2(9.0, 5.0)],
        egui::Stroke::new(1.5_f32, C_WINDOW.gamma_multiply(0.8)),
    );

    // Snap hints around the window.
    for (glyph, offset, color) in [
        (
            "←",
            egui::vec2(-window_rect.width() / 2.0 - 16.0, 0.0),
            C_WARN,
        ),
        (
            "→",
            egui::vec2(window_rect.width() / 2.0 + 16.0, 0.0),
            C_WARN,
        ),
        (
            "↑",
            egui::vec2(0.0, -window_rect.height() / 2.0 - 14.0),
            C_WARN,
        ),
        (
            "↓",
            egui::vec2(0.0, window_rect.height() / 2.0 + 14.0),
            C_WARN,
        ),
    ] {
        painter.text(
            window_rect.center() + offset,
            egui::Align2::CENTER_CENTER,
            glyph,
            egui::FontId::proportional(11.0),
            color.gamma_multiply(0.8),
        );
    }

    let badges: Vec<(String, String, egui::Color32)> = vec![
        (
            t("R stick · Move", "العصا اليمنى · تحريك", lang),
            t(
                "Move the window under the pointer",
                "حرّك النافذة تحت المؤشر",
                lang,
            ),
            C_INFO,
        ),
        (
            t("A · Pin", "A · تثبيت", lang),
            t(
                "Keep this window always on top",
                "أبقِ هذه النافذة في المقدمة دائماً",
                lang,
            ),
            C_GOOD,
        ),
        (
            t("B · Close", "B · إغلاق", lang),
            t(
                "Close the window under the pointer",
                "أغلق النافذة تحت المؤشر",
                lang,
            ),
            C_BAD,
        ),
        (
            t("D-pad · Snap", "الأسهم · محاذاة", lang),
            t(
                "Snap left/right or maximize/minimize",
                "محاذاة يمين/يسار أو تكبير/تصغير",
                lang,
            ),
            C_WARN,
        ),
        (
            t("L stick · Resize", "العصا اليسرى · تغيير الحجم", lang),
            t(
                "Resize the window under the pointer",
                "غيّر حجم النافذة تحت المؤشر",
                lang,
            ),
            C_INFO,
        ),
        (
            t("X · Roll up", "X · طي", lang),
            t(
                "Roll the window up to its title bar",
                "اطوِ النافذة إلى شريط العنوان",
                lang,
            ),
            C_ACCENT,
        ),
        (
            t("Y · Transparency", "Y · الشفافية", lang),
            t("Cycle the window transparency", "بدّل شفافية النافذة", lang),
            C_WINDOW,
        ),
        (
            t("Start · Maximize", "Start · تكبير", lang),
            t(
                "Maximize or restore the window",
                "كبّر النافذة أو استعد حجمها",
                lang,
            ),
            C_GOOD,
        ),
    ];
    let mut hovered_badge: Option<usize> = None;
    for (index, (label, description, color)) in badges.iter().enumerate() {
        let column = index / 4;
        let row = index % 4;
        let x = if column == 0 {
            rect.left() + 12.0
        } else {
            rect.right() - 12.0 - badge_w
        };
        let y = rect.top() + 52.0 + row as f32 * 34.0;
        let badge = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(badge_w, 24.0));
        let badge_response = ui.interact(
            badge,
            ui.id().with(("window_badge", index)),
            egui::Sense::click(),
        );
        let hot = badge_response.hovered();
        if hot {
            hovered_badge = Some(index);
        }
        painter.rect_filled(
            badge,
            egui::CornerRadius::same(7),
            if hot {
                color.gamma_multiply(0.22)
            } else {
                egui::Color32::from_rgb(30, 33, 41)
            },
        );
        painter.rect_stroke(
            badge,
            egui::CornerRadius::same(7),
            egui::Stroke::new(1.0_f32, if hot { *color } else { C_CARD_BORDER }),
            egui::StrokeKind::Inside,
        );
        painter.text(
            badge.center(),
            egui::Align2::CENTER_CENTER,
            label.as_str(),
            egui::FontId::proportional(9.0),
            if hot { *color } else { C_TEXT },
        );
        let anchor = if column == 0 {
            badge.right_center()
        } else {
            badge.left_center()
        };
        let target = if column == 0 {
            window_rect.left_center()
        } else {
            window_rect.right_center()
        };
        painter.line_segment(
            [anchor, target],
            egui::Stroke::new(1.0_f32, color.gamma_multiply(0.18)),
        );
        let _ = badge_response.on_hover_text(description.as_str());
    }

    if let Some(index) = hovered_badge {
        let (_, description, color) = &badges[index];
        ui.label(
            egui::RichText::new(description.as_str())
                .color(*color)
                .small(),
        );
    } else {
        ui.label(
            egui::RichText::new(t(
                "Hover a control to see what it does in Window Mode.",
                "مرّر فوق أي زر لمعرفة وظيفته في وضع النوافذ.",
                lang,
            ))
            .color(C_DIM)
            .small(),
        );
    }
    let mut open = false;
    ui.horizontal_wrapped(|ui| {
        let button = egui::Button::new(
            egui::RichText::new(t("Open Window settings →", "فتح إعدادات النوافذ ←", lang))
                .strong()
                .color(egui::Color32::WHITE),
        )
        .fill(C_WINDOW.gamma_multiply(0.75));
        if ui.add(button).clicked() {
            open = true;
        }
        pill(ui, "AltSnap", C_WINDOW);
        if window_held {
            pill(ui, &t("● LB + RB held", "● LB + RB مضغوط", lang), C_GOOD);
        }
    });
    open
}
