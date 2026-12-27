//! Quick action buttons and predictive word suggestions.

use super::layout::{Act, Lang};
use super::render::{C_ACCENT, C_ACCENT_GLOW, C_ACCENT_HOVER, C_KEY_HOVER, C_ON_ACCENT, C_TEXT};
use eframe::egui;

pub struct ToolbarEvent {
    pub action: Option<Act>,
}

/// One quick-action button in the toolbar.
#[derive(Debug)]
pub struct ToolbarItem {
    pub label: String,
    pub act: Act,
}

/// Last completed word in `typed_buffer` (used for next-word prediction and
/// bigram learning).
pub fn previous_word(typed_buffer: &str) -> Option<&str> {
    typed_buffer
        .split_whitespace()
        .rev()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .find(|w| !w.is_empty())
}

/// Shared visible action order for pointer and controller navigation.
/// The removed text-preview capsule has no hidden clear-button column.
pub fn action_items(typed_buffer: &str, typed_word: &str, lang: Lang) -> (bool, Vec<ToolbarItem>) {
    let is_ar = lang == Lang::Ar;
    let suggestions: Vec<String> = if !typed_word.is_empty() {
        crate::predict::predict(typed_word, is_ar, 3)
    } else if typed_buffer.ends_with(' ') {
        previous_word(typed_buffer)
            .map(|prev| crate::predict::predict_next(prev, is_ar, 3))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    // With word suggestions on screen the shortcuts shrink to their icons so
    // the suggestions keep enough room to be read.
    let compact = !suggestions.is_empty();
    let label = |icon: &str, en: &str, arabic: &str| -> String {
        if compact {
            icon.to_string()
        } else if is_ar {
            crate::arabic::reshape_ar(&format!("{icon} {arabic}"))
        } else {
            format!("{icon} {en}")
        }
    };

    let mut items = Vec::new();
    for p in &suggestions {
        items.push(ToolbarItem {
            label: if is_ar {
                crate::arabic::reshape_ar(p)
            } else {
                p.to_string()
            },
            act: Act::AcceptPrediction(crate::predict::prediction_token(p)),
        });
    }
    items.push(ToolbarItem {
        label: label("📄", "Copy", "نسخ"),
        act: Act::Copy,
    });
    items.push(ToolbarItem {
        label: label("📋", "Paste", "لصق"),
        act: Act::Paste,
    });
    items.push(ToolbarItem {
        label: label("↵", "New Line", "سطر جديد"),
        act: Act::ShiftEnter,
    });
    items.push(ToolbarItem {
        label: label("🎤", "Dictate", "إملاء"),
        act: Act::Dictate,
    });

    (false, items)
}

#[allow(clippy::too_many_arguments)]
pub fn paint_toolbar(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    typed_buffer: &str,
    typed_word: &str,
    lang: Lang,
    _split_mode: bool,
    focused: bool,
    focused_col: usize,
) -> (ToolbarEvent, usize) {
    let mut event = ToolbarEvent { action: None };
    let painter = ui.painter_at(rect.expand(2.0));
    painter.rect_filled(
        rect,
        8.0,
        egui::Color32::from_rgba_premultiplied(0, 0, 0, 45),
    );

    let (_, right_btns) = action_items(typed_buffer, typed_word, lang);
    let right_rect = rect.shrink(2.0);
    let n = right_btns.len() as f32;
    let btn_gap = 5.0;
    let btn_w = (right_rect.width() - (n - 1.0) * btn_gap) / n;

    for (i, btn) in right_btns.iter().enumerate() {
        let ir = egui::Rect::from_min_size(
            egui::pos2(
                right_rect.left() + i as f32 * (btn_w + btn_gap),
                right_rect.top() + 1.0,
            ),
            egui::vec2(btn_w, right_rect.height() - 2.0),
        );
        let col_idx = i;
        let is_focus = focused && focused_col == col_idx;
        let resp = ui.interact(
            ir,
            egui::Id::new(("vk_tb_btn", col_idx)),
            egui::Sense::click(),
        );
        let resp = if matches!(btn.act, Act::Dictate) {
            let tip = if lang == Lang::Ar {
                crate::arabic::reshape_ar(
                    "يفتح الإملاء الصوتي في ويندوز (Win+H) — خدمة مايكروسوفت عبر الإنترنت",
                )
            } else {
                "Opens Windows Voice Typing (Win+H) — Microsoft online speech service".to_string()
            };
            resp.on_hover_text(tip)
        } else {
            resp
        };
        let hovered = resp.hovered();
        let p = ui.painter_at(ir.expand(2.5));

        let (fill, stroke, text_col) = if is_focus {
            (
                C_ACCENT,
                egui::Stroke::new(1.5_f32, C_ACCENT_HOVER),
                C_ON_ACCENT,
            )
        } else if hovered {
            (C_KEY_HOVER, egui::Stroke::NONE, C_TEXT)
        } else {
            (
                egui::Color32::from_rgba_premultiplied(18, 18, 22, 18),
                egui::Stroke::NONE,
                C_TEXT,
            )
        };

        if is_focus {
            p.rect_filled(ir.expand(2.5), 7.5, C_ACCENT_GLOW);
            p.rect_filled(ir, 6.0, fill);
            p.rect_stroke(ir, 6.0, stroke, egui::StrokeKind::Inside);
        } else {
            p.rect_filled(ir, 6.0, fill);
            if stroke.width > 0.0 {
                p.rect_stroke(ir, 6.0, stroke, egui::StrokeKind::Inside);
            }
        }

        p.text(
            ir.center(),
            egui::Align2::CENTER_CENTER,
            &btn.label,
            egui::FontId::proportional(12.5),
            text_col,
        );

        if resp.clicked() {
            event.action = Some(btn.act);
        }
    }

    let total_count = right_btns.len();
    (event, total_count)
}
