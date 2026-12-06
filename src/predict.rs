//! Lightweight, zero-dependency word prediction and autocomplete for English and Arabic.
//!
//! Provides instant word suggestions as letters are typed on the on-screen keyboard,
//! dramatically accelerating text entry on Windows without a physical keyboard.

/// English high-frequency word frequency list.
static EN_WORDS: &[&str] = &[
    "the",
    "be",
    "to",
    "of",
    "and",
    "a",
    "in",
    "that",
    "have",
    "i",
    "it",
    "for",
    "not",
    "on",
    "with",
    "he",
    "as",
    "you",
    "do",
    "at",
    "this",
    "but",
    "his",
    "by",
    "from",
    "they",
    "we",
    "say",
    "her",
    "she",
    "or",
    "an",
    "will",
    "my",
    "one",
    "all",
    "would",
    "there",
    "their",
    "what",
    "so",
    "up",
    "out",
    "if",
    "about",
    "who",
    "get",
    "which",
    "go",
    "me",
    "when",
    "make",
    "can",
    "like",
    "time",
    "no",
    "just",
    "him",
    "know",
    "take",
    "people",
    "into",
    "year",
    "your",
    "good",
    "some",
    "could",
    "them",
    "see",
    "other",
    "than",
    "then",
    "now",
    "look",
    "only",
    "come",
    "its",
    "over",
    "think",
    "also",
    "back",
    "after",
    "use",
    "two",
    "how",
    "our",
    "work",
    "first",
    "well",
    "way",
    "even",
    "new",
    "want",
    "because",
    "any",
    "these",
    "give",
    "day",
    "most",
    "us",
    "great",
    "should",
    "need",
    "system",
    "program",
    "computer",
    "windows",
    "controller",
    "mouse",
    "keyboard",
    "screen",
    "display",
    "setting",
    "open",
    "close",
    "start",
    "stop",
    "search",
    "file",
    "folder",
    "browser",
    "internet",
    "video",
    "music",
    "game",
    "play",
    "pause",
    "volume",
    "sound",
    "download",
    "upload",
    "message",
    "email",
    "password",
    "login",
    "username",
    "account",
    "profile",
    "connect",
    "bluetooth",
    "device",
    "button",
    "click",
    "select",
    "cancel",
    "confirm",
    "delete",
    "remove",
    "clear",
    "save",
    "apply",
    "refresh",
    "reload",
    "update",
    "version",
    "install",
    "desktop",
    "home",
    "help",
    "about",
    "menu",
    "window",
    "tab",
    "copy",
    "paste",
    "cut",
    "undo",
    "redo",
    "fast",
    "slow",
    "speed",
    "test",
    "check",
    "ready",
    "done",
    "please",
    "thank",
    "thanks",
    "hello",
    "welcome",
    "google",
    "youtube",
    "discord",
    "steam",
    "reddit",
    "twitter",
    "github",
    "microsoft",
];

/// Arabic high-frequency vocabulary list.
static AR_WORDS: &[&str] = &[
    "في",
    "من",
    "على",
    "إلى",
    "أن",
    "هذا",
    "التي",
    "الذي",
    "عن",
    "الله",
    "ما",
    "كان",
    "هو",
    "مع",
    "لا",
    "أو",
    "كل",
    "هذه",
    "بعد",
    "تم",
    "بين",
    "ذلك",
    "قال",
    "قد",
    "يكون",
    "حيث",
    "أنه",
    "حتى",
    "غير",
    "إذا",
    "قبل",
    "عند",
    "أنا",
    "أنت",
    "نحن",
    "كيف",
    "لماذا",
    "متى",
    "أين",
    "نعم",
    "شكرا",
    "السلام",
    "عليكم",
    "صباح",
    "مساء",
    "الخير",
    "اليوم",
    "غدا",
    "الآن",
    "دائما",
    "كبير",
    "صغير",
    "جديد",
    "جميل",
    "سريع",
    "ممتاز",
    "تمام",
    "إن",
    "شاء",
    "بسم",
    "الحمد",
    "لله",
    "رب",
    "العالمين",
    "برنامج",
    "كمبيوتر",
    "ويندوز",
    "ملف",
    "مجلد",
    "شاشة",
    "صوت",
    "فيديو",
    "موسيقى",
    "تطبيق",
    "متصفح",
    "إنترنت",
    "بحث",
    "فتح",
    "إغلاق",
    "بدء",
    "إيقاف",
    "إعدادات",
    "حساب",
    "كلمة",
    "مرور",
    "تسجيل",
    "دخول",
    "رسالة",
    "محادثة",
    "نسخ",
    "لصق",
    "قص",
    "تراجع",
    "تحديد",
    "الكل",
    "لوحة",
    "مفاتيح",
    "فأرة",
    "يد",
    "تحكم",
    "زر",
    "تأكيد",
    "إلغاء",
    "حفظ",
    "تطبيق",
    "تحديث",
    "تحميل",
    "تنزيل",
    "موقع",
    "رابط",
    "صفحة",
    "سطح",
    "المكتب",
    "نافذة",
    "قائمة",
    "تشغيل",
    "ألعاب",
    "لعبة",
    "وضع",
    "قناص",
    "دقيق",
    "سحب",
    "نقر",
    "مؤشر",
    "سرعة",
    "بطيء",
    "عالي",
    "منخفض",
    "تغيير",
    "تبديل",
    "مرحبا",
    "أهلا",
    "سهلا",
    "مع",
    "سلامة",
    "عفوا",
    "أرجو",
    "ممكن",
    "مهم",
    "ضروري",
    "طريقة",
    "عمل",
];

/// Normalize Arabic letters (e.g. أ/إ/آ -> ا) and strip tashkeel diacritics for robust prefix matching.
fn normalize_ar(c: char) -> Option<char> {
    if ('\u{064B}'..='\u{065F}').contains(&c) || c == '\u{0670}' {
        return None;
    }
    Some(match c {
        'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
        'ة' => 'ه',
        'ى' => 'ي',
        _ => c,
    })
}

/// Find top matching word predictions for a given prefix: words the user has
/// typed before come first, then the built-in vocabulary.
pub fn prediction_token(word: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    word.hash(&mut hash);
    hash.finish()
}

pub fn resolve_prediction(prefix: &str, is_arabic: bool, token: u64) -> Option<String> {
    predict(prefix, is_arabic, 3)
        .into_iter()
        .find(|word| prediction_token(word) == token)
}

pub fn predict(prefix: &str, is_arabic: bool, max_results: usize) -> Vec<String> {
    let trimmed = prefix.trim();
    if trimmed.is_empty() || max_results == 0 {
        return Vec::new();
    }

    let mut matches = learned_matches(trimmed, is_arabic, max_results);
    if matches.len() >= max_results {
        return matches;
    }
    if is_arabic {
        let norm_prefix: String = trimmed.chars().filter_map(normalize_ar).collect();
        if norm_prefix.is_empty() {
            return matches;
        }
        for &w in AR_WORDS {
            let norm_w: String = w.chars().filter_map(normalize_ar).collect();
            if norm_w.starts_with(&norm_prefix) && w != trimmed && !matches.iter().any(|s| s == w) {
                matches.push(w.to_owned());
                if matches.len() >= max_results {
                    break;
                }
            }
        }
    } else {
        let lower_prefix = trimmed.to_lowercase();
        for &w in EN_WORDS {
            if w.starts_with(&lower_prefix)
                && !w.eq_ignore_ascii_case(trimmed)
                && !matches.iter().any(|s| s == w)
            {
                matches.push(w.to_owned());
                if matches.len() >= max_results {
                    break;
                }
            }
        }
    }

    matches
}

// ---------------------------------------------------------------------------
// Personal word memory
// ---------------------------------------------------------------------------

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

/// A word must be typed this many times before it is suggested, so a single
/// typo never becomes a suggestion.
const MIN_COUNT_TO_SUGGEST: u32 = 2;
/// Most distinct words remembered; the least used are forgotten first.
const MAX_WORDS: usize = 2000;
/// Save after this many learned words (and always on exit).
const SAVE_EVERY: u32 = 12;

fn is_arabic_char(c: char) -> bool {
    ('\u{0600}'..='\u{06FF}').contains(&c)
}

/// Words the user has typed on the on-screen keyboard, with how often.
#[derive(Default, Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WordMemory {
    #[serde(default)]
    reset_revision: String,
    counts: HashMap<String, u32>,
}

impl WordMemory {
    /// Normalised form to remember, or `None` for things that are not words.
    fn key(word: &str) -> Option<String> {
        let w = word.trim_matches(|c: char| !c.is_alphanumeric());
        let len = w.chars().count();
        let wordlike = w
            .chars()
            .all(|c| c.is_alphabetic() || ('\u{064B}'..='\u{065F}').contains(&c));
        if !(3..=24).contains(&len) || !wordlike {
            return None;
        }
        Some(w.to_lowercase())
    }

    pub fn learn(&mut self, word: &str) -> bool {
        let Some(key) = Self::key(word) else {
            return false;
        };
        let count = self.counts.entry(key).or_insert(0);
        *count = count.saturating_add(1);
        if self.counts.len() > MAX_WORDS {
            // Forget the least-used word (ties: the longest, rarely retyped).
            if let Some(victim) = self
                .counts
                .iter()
                .min_by_key(|(w, &c)| (c, std::cmp::Reverse(w.len())))
                .map(|(w, _)| w.clone())
            {
                self.counts.remove(&victim);
            }
        }
        true
    }

    /// Remembered words starting with `prefix`, most used first.
    pub fn matches(&self, prefix: &str, is_arabic: bool, max: usize) -> Vec<String> {
        let norm = |s: &str| -> String {
            if is_arabic {
                s.chars().filter_map(normalize_ar).collect()
            } else {
                s.to_lowercase()
            }
        };
        let want = norm(prefix.trim());
        if want.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<(&String, u32)> = self
            .counts
            .iter()
            .filter(|(w, &c)| {
                c >= MIN_COUNT_TO_SUGGEST && w.chars().any(is_arabic_char) == is_arabic
            })
            .filter(|(w, _)| {
                let n = norm(w);
                n.starts_with(&want) && n != want
            })
            .map(|(w, &c)| (w, c))
            .collect();
        hits.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        hits.into_iter().take(max).map(|(w, _)| w.clone()).collect()
    }

    pub fn len(&self) -> usize {
        self.counts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.counts.is_empty()
    }
}

struct MemoryState {
    memory: WordMemory,
    path: PathBuf,
    /// The file existed when loaded or has been written since; if it then
    /// disappears, the user cleared their words from Settings.
    file_known: bool,
    reset_revision: Vec<u8>,
    unsaved: u32,
}

static MEMORY: Mutex<Option<MemoryState>> = Mutex::new(None);

fn refresh_reset(st: &mut MemoryState) {
    let revision = std::fs::read(st.path.with_extension("reset")).unwrap_or_default();
    if revision != st.reset_revision || (st.file_known && !st.path.exists()) {
        st.memory = WordMemory::default();
        st.unsaved = 0;
        st.file_known = false;
        st.reset_revision = revision;
    }
}

/// Load remembered words from `path` and start learning.
pub fn init_learning(path: PathBuf) {
    let reset_revision = std::fs::read(path.with_extension("reset")).unwrap_or_default();
    let loaded = std::fs::read(&path)
        .ok()
        .and_then(|data| serde_json::from_slice::<WordMemory>(&data).ok())
        .filter(|memory| memory.reset_revision.as_bytes() == reset_revision);
    let file_known = loaded.is_some();
    if let Ok(mut guard) = MEMORY.lock() {
        *guard = Some(MemoryState {
            memory: loaded.unwrap_or_default(),
            path,
            file_known,
            reset_revision,
            unsaved: 0,
        });
    }
}

/// Remember a finished word. Does nothing until [`init_learning`] ran.
pub fn learn(word: &str) {
    let due = MEMORY
        .lock()
        .ok()
        .and_then(|mut g| {
            let st = g.as_mut()?;
            refresh_reset(st);
            st.memory.learn(word).then(|| {
                st.unsaved += 1;
                st.unsaved >= SAVE_EVERY
            })
        })
        .unwrap_or(false);
    if due {
        flush();
    }
}

/// Write remembered words to disk if anything changed.
pub fn flush() {
    let Ok(mut g) = MEMORY.lock() else { return };
    let Some(st) = g.as_mut() else { return };
    refresh_reset(st);
    if st.unsaved == 0 {
        return;
    }
    if st.file_known && !st.path.exists() {
        // Cleared from Settings while running: honour it, don't resurrect.
        st.memory = WordMemory::default();
        st.unsaved = 0;
        st.file_known = false;
        return;
    }
    st.memory.reset_revision = String::from_utf8_lossy(&st.reset_revision).into_owned();
    if let Ok(data) = serde_json::to_vec(&st.memory) {
        if crate::storage::write_atomic(&st.path, &data).is_ok() {
            st.unsaved = 0;
            st.file_known = true;
            let revision = st.reset_revision.clone();
            refresh_reset(st);
            if revision != st.reset_revision {
                let _ = std::fs::remove_file(&st.path);
            }
        }
    }
}

/// Forget every remembered word and delete the file at `path`.
pub fn forget_all(path: &std::path::Path) -> std::io::Result<()> {
    let revision = format!("{}-{:?}", std::process::id(), std::time::SystemTime::now());
    crate::storage::write_atomic(&path.with_extension("reset"), revision.as_bytes())?;
    if let Ok(mut g) = MEMORY.lock() {
        if let Some(st) = g.as_mut() {
            st.memory = WordMemory::default();
            st.unsaved = 0;
        }
    }
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Number of words in the file at `path` (for the Settings page).
/// How many words are remembered.
///
/// The count comes from the memory the app is using, not from the file, so
/// it is right even for words that have not been written out yet — the
/// Settings page offers to forget them, and it cannot do that if it thinks
/// there are none.
pub fn learned_count(path: &std::path::Path) -> usize {
    if let Ok(g) = MEMORY.lock() {
        if let Some(state) = g.as_ref() {
            return state.memory.len();
        }
    }
    std::fs::read(path)
        .ok()
        .and_then(|data| serde_json::from_slice::<WordMemory>(&data).ok())
        .map(|m| m.len())
        .unwrap_or(0)
}

/// Where the word memory lives: next to config.json.
pub fn memory_path_for(config_path: &std::path::Path) -> PathBuf {
    config_path.with_file_name("learned_words.json")
}

/// Owned results are released with the current prediction frame.
fn learned_matches(prefix: &str, is_arabic: bool, max: usize) -> Vec<String> {
    MEMORY
        .lock()
        .ok()
        .and_then(|mut g| {
            let st = g.as_mut()?;
            refresh_reset(st);
            Some(st.memory.matches(prefix, is_arabic, max))
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_memory_suggests_repeated_words_most_used_first() {
        let mut m = WordMemory::default();
        for _ in 0..3 {
            m.learn("Discord");
        }
        m.learn("dishwasher");
        m.learn("dishwasher");
        m.learn("distro"); // only once: not suggested yet
        assert_eq!(m.matches("dis", false, 5), vec!["discord", "dishwasher"]);
        assert!(
            m.matches("discord", false, 5).is_empty(),
            "the full word is not re-suggested"
        );
    }

    #[test]
    fn word_memory_ignores_non_words_and_keeps_scripts_apart() {
        let mut m = WordMemory::default();
        assert!(!m.learn("ab"));
        assert!(!m.learn("a1b2c3"));
        assert!(!m.learn(&"x".repeat(30)));
        assert!(m.learn("hello,"), "trailing punctuation is trimmed");
        for _ in 0..2 {
            m.learn("مرحبتين");
            m.learn("marhaba");
        }
        assert_eq!(m.matches("مرح", true, 5), vec!["مرحبتين"]);
        assert_eq!(m.matches("mar", false, 5), vec!["marhaba"]);
        assert!(m.matches("mar", true, 5).is_empty());
    }

    #[test]
    fn word_memory_matches_arabic_with_normalised_hamza() {
        let mut m = WordMemory::default();
        m.learn("أستاذية");
        m.learn("أستاذية");
        assert_eq!(m.matches("است", true, 3), vec!["أستاذية"]);
    }

    #[test]
    fn word_memory_is_bounded() {
        let mut m = WordMemory::default();
        for i in 0..(MAX_WORDS + 50) {
            let word: String = format!("{i:05}")
                .chars()
                .map(|c| (b'a' + c.to_digit(10).unwrap() as u8) as char)
                .collect();
            m.learn(&word);
        }
        assert_eq!(m.len(), MAX_WORDS);
    }

    #[test]
    fn word_memory_round_trips_as_json() {
        let mut m = WordMemory::default();
        m.learn("keyboard");
        let back: WordMemory = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn predictions_respect_zero_limit_and_ignore_bare_diacritics() {
        assert!(predict("th", false, 0).is_empty());
        assert!(predict("َ", true, 3).is_empty());
        let results = predict("تط", true, 20);
        assert_eq!(
            results
                .iter()
                .filter(|word| word.as_str() == "تطبيق")
                .count(),
            1
        );
    }

    #[test]
    fn predicts_english_words() {
        let res = predict("th", false, 4);
        assert!(!res.is_empty());
        assert!(res.iter().any(|s| s == "the") || res.iter().any(|s| s == "that"));
    }

    #[test]
    fn predicts_arabic_words() {
        let res = predict("الس", true, 4);
        assert!(!res.is_empty());
        assert!(res.iter().any(|s| s == "السلام"));
    }

    #[test]
    fn predicts_arabic_words_with_tashkeel() {
        // "الْسَّ" with sukun and shadda should still predict "السلام"
        let res = predict("الْسَّ", true, 4);
        assert!(!res.is_empty());
        assert!(res.iter().any(|s| s == "السلام"));
    }

    #[test]
    fn empty_prefix_yields_no_results() {
        let res = predict("", false, 4);
        assert!(res.is_empty());
    }
}

#[cfg(test)]
mod audit_regressions {
    use super::*;

    #[test]
    fn another_process_can_forget_even_unsaved_words() {
        let dir = std::env::temp_dir().join(
            format!(
                "cc-forget-{}-{:?}",
                std::process::id(),
                std::time::Instant::now()
            )
            .replace(':', "-"),
        );
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("words.json");
        let mut memory = WordMemory::default();
        memory.learn("privateword");
        memory.learn("privateword");
        let mut state = MemoryState {
            memory,
            path: path.clone(),
            file_known: false,
            unsaved: 2,
            reset_revision: Vec::new(),
        };
        forget_all(&path).unwrap();
        refresh_reset(&mut state);
        assert!(state.memory.is_empty());
        assert_eq!(state.unsaved, 0);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod prediction_action_tests {
    use super::*;
    #[test]
    fn stale_prediction_actions_do_not_select_a_different_word_by_position() {
        let token = prediction_token("help");
        assert_eq!(
            resolve_prediction("hel", false, token).as_deref(),
            Some("help")
        );
        assert_eq!(resolve_prediction("key", false, token), None);
    }
}
