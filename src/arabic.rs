//! Arabic text reshaping and BiDi reordering for egui.
//!
//! egui does not have a built-in HarfBuzz / BiDi shaping engine, so Arabic text
//! passed as raw Unicode codepoints is rendered disconnected and left-to-right.
//! This module reshapes characters into connected cursive presentation forms
//! and reorders RTL runs so they render correctly in egui.

fn reshape_line(line: &str) -> String {
    if line.is_empty()
        || !line.chars().any(|c| {
            ('\u{0600}'..='\u{06FF}').contains(&c)
                || ('\u{0750}'..='\u{077F}').contains(&c)
                || ('\u{FB50}'..='\u{FDFF}').contains(&c)
                || ('\u{FE70}'..='\u{FEFF}').contains(&c)
        })
    {
        return line.to_string();
    }
    let reshaper = arabic_reshaper::ArabicReshaper::default();
    let reshaped = reshaper.reshape(line);
    let bidi_info = unicode_bidi::BidiInfo::new(&reshaped, Some(unicode_bidi::Level::ltr()));
    let mut out = String::new();
    for para in &bidi_info.paragraphs {
        let range = para.range.clone();
        out.push_str(&bidi_info.reorder_line(para, range));
    }
    if out.is_empty() {
        reshaped
    } else {
        out
    }
}

pub fn reshape_ar(text: &str) -> String {
    if !text.contains('\n') {
        return reshape_line(text);
    }
    text.split('\n')
        .map(reshape_line)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Wrap logical Arabic text into lines of at most `max_chars` characters
/// **before** reshaping and BiDi reordering each line independently.
/// This prevents wrapped paragraphs from showing the end of a sentence on
/// the first line and the start on the second.
pub fn reshape_ar_wrapped(text: &str, max_chars: usize) -> String {
    let limit = max_chars.max(1);
    let mut visual_lines = Vec::new();
    for para in text.split('\n') {
        let mut current = String::new();
        let mut current_len = 0usize;
        for word in para.split_whitespace() {
            let word_len = word.chars().count();
            if current.is_empty() {
                current.push_str(word);
                current_len = word_len;
            } else if current_len + 1 + word_len <= limit {
                current.push(' ');
                current.push_str(word);
                current_len += 1 + word_len;
            } else {
                visual_lines.push(reshape_line(&current));
                current.clear();
                current.push_str(word);
                current_len = word_len;
            }
        }
        if !current.is_empty() || para.is_empty() {
            visual_lines.push(reshape_line(&current));
        }
    }
    visual_lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_arabic_reshaping() {
        let res = reshape_ar("النقر الأيسر");
        assert!(!res.is_empty());
        // Verify that Arabic characters were transformed to connected Presentation Forms
        assert!(res
            .chars()
            .any(|c| ('\u{FB50}'..='\u{FDFF}').contains(&c)
                || ('\u{FE70}'..='\u{FEFF}').contains(&c)));
    }

    #[test]
    fn multiline_arabic_preserves_line_order() {
        let res = reshape_ar("أول\nثاني");
        let lines: Vec<&str> = res.split('\n').collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], reshape_line("أول"));
        assert_eq!(lines[1], reshape_line("ثاني"));
        assert_ne!(lines[0], lines[1]);
    }

    #[test]
    fn wrapped_arabic_places_start_of_sentence_on_first_line() {
        let res = reshape_ar_wrapped("هذا نص عربي طويل للتجربة", 12);
        let lines: Vec<&str> = res.split('\n').collect();
        assert!(
            lines.len() >= 2,
            "expected wrapping into >=2 lines: {res:?}"
        );
        // Because wrapping happens on logical order before BiDi reordering,
        // the first word belongs on line 1 and the last word on the final line.
        assert!(lines[0].contains(&reshape_line("هذا")));
        assert!(lines.last().unwrap().contains(&reshape_line("للتجربة")));
    }

    #[test]
    fn wrapped_mixed_arabic_keeps_latin_token_intact() {
        let res = reshape_ar_wrapped("اضغط LB + RB معاً لفتح وضع النوافذ ثم حرّك العصا اليمنى", 28);
        let lines: Vec<&str> = res.split('\n').collect();
        assert!(lines.len() >= 2);
        assert!(lines[0].contains("LB + RB"), "got line 0: {:?}", lines[0]);
    }
}
