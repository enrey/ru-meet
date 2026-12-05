//! Словарь коррекции произношения: слово и то, как его говорить. Меняет только
//! текст для синтеза, целыми словами, без учёта регистра и «ё». Запись может
//! касаться одной модели: Higgs, например, упорно читает «болЕе» и слушается
//! написания «б+олие». Применяется до ударений, так что `+` в замене остаётся
//! ручным ударением; `+` сразу после ударной гласной («бо+лие») тоже понимается.

use super::commands::data_root;
use super::qwen::Variant;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::LazyLock;
use tauri::{AppHandle, Runtime};

const FILE: &str = "tts-pronunciation.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Entry {
    /// Слово, как оно написано.
    pub find: String,
    /// Как его говорить; `+` перед ударной гласной (или сразу после неё) — ударение.
    pub say: String,
    /// Модель (`Variant::id`), к которой запись относится; пусто — к любой.
    pub model: String,
    pub enabled: bool,
}

impl Default for Entry {
    fn default() -> Self {
        Entry { find: String::new(), say: String::new(), model: String::new(), enabled: true }
    }
}

/// Словарь, пока его не меняли: слова, проверенные на слух.
fn starting_entries() -> Vec<Entry> {
    vec![Entry {
        find: "более".into(),
        say: "б+олие".into(),
        model: Variant::Higgs.id().into(),
        enabled: true,
    }]
}

fn path<R: Runtime>(app: &AppHandle<R>) -> anyhow::Result<PathBuf> {
    Ok(data_root(app)?.join(FILE))
}

pub(super) fn load<R: Runtime>(app: &AppHandle<R>) -> Vec<Entry> {
    let Ok(path) = path(app) else {
        return starting_entries();
    };
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
            log::warn!("The pronunciation dictionary {} is unreadable: {error}", path.display());
            Vec::new()
        }),
        Err(_) => starting_entries(),
    }
}

/// Слово в тексте: буквы и цифры, через дефис, со знаками ударения.
static WORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{L}\p{N}\p{M}+]+(?:-[\p{L}\p{N}\p{M}+]+)*").expect("word"));

/// Как слово сравнивается: без регистра, «ё», знаков ударения.
fn key(word: &str) -> String {
    word.chars()
        .filter(|c| *c != '+' && *c != '\u{301}')
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ё' { 'е' } else { c })
        .collect()
}

fn is_vowel(c: char) -> bool {
    "аеёиоуыэюяАЕЁИОУЫЭЮЯ".contains(c)
}

/// `+` там, где его ждёт RUAccent, — перед ударной гласной. Записанный сразу
/// после гласной («бо+лие») относится к ней: за ним согласная, а не гласная.
fn stress_before_vowel(say: &str) -> String {
    let mut chars: Vec<char> = say.chars().collect();
    let mut at = 0;
    while at < chars.len() {
        let after_vowel = at > 0 && is_vowel(chars[at - 1]);
        let before_vowel = chars.get(at + 1).is_some_and(|c| is_vowel(*c));
        if chars[at] == '+' && after_vowel && !before_vowel {
            chars.swap(at - 1, at);
        }
        at += 1;
    }
    chars.into_iter().collect()
}

/// `say` в регистре `word`: всё заглавными или с заглавной первой буквой.
fn in_case_of(word: &str, say: &str) -> String {
    let letters: Vec<char> = word.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.len() > 1 && letters.iter().all(|c| c.is_uppercase()) {
        return say.to_uppercase();
    }
    if letters.first().is_some_and(|c| c.is_uppercase()) {
        let mut chars = say.chars();
        if let Some(first) = chars.next() {
            return first.to_uppercase().chain(chars).collect();
        }
    }
    say.to_string()
}

/// `text` с заменами записей для `variant`; разметка синтеза не трогается.
pub(super) fn apply(entries: &[Entry], variant: Variant, text: &str) -> String {
    let active: Vec<(String, String)> = entries
        .iter()
        .filter(|entry| entry.enabled && !entry.say.trim().is_empty())
        .filter(|entry| entry.model.is_empty() || entry.model == variant.id())
        .map(|entry| (key(entry.find.trim()), stress_before_vowel(entry.say.trim())))
        .filter(|(find, _)| !find.is_empty())
        .collect();
    if active.is_empty() {
        return text.to_string();
    }
    let markup: Vec<(usize, usize)> = super::stress::MARKUP.find_iter(text).map(|m| (m.start(), m.end())).collect();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for word in WORD.find_iter(text) {
        if markup.iter().any(|(start, end)| word.start() < *end && *start < word.end()) {
            continue;
        }
        let wanted = key(word.as_str());
        if let Some((_, say)) = active.iter().find(|(find, _)| *find == wanted) {
            out.push_str(&text[last..word.start()]);
            out.push_str(&in_case_of(word.as_str(), say.as_str()));
            last = word.end();
        }
    }
    out.push_str(&text[last..]);
    out
}

/// Записи словаря коррекции произношения.
#[tauri::command]
pub async fn tts_pronunciation_entries<R: Runtime>(app: AppHandle<R>) -> Result<Vec<Entry>, String> {
    Ok(load(&app))
}

/// Сохранить словарь целиком.
#[tauri::command]
pub async fn tts_save_pronunciation_entries<R: Runtime>(app: AppHandle<R>, entries: Vec<Entry>) -> Result<(), String> {
    let path = path(&app).map_err(|error| error.to_string())?;
    let partial = path.with_extension("json.partial");
    let bytes = serde_json::to_vec_pretty(&entries).map_err(|error| error.to_string())?;
    std::fs::write(&partial, bytes)
        .and_then(|()| std::fs::rename(&partial, &path))
        .map_err(|error| format!("Could not save the pronunciation dictionary: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(find: &str, say: &str, model: &str) -> Entry {
        Entry { find: find.into(), say: say.into(), model: model.into(), enabled: true }
    }

    #[test]
    fn a_plus_right_after_the_stressed_vowel_moves_before_it() {
        assert_eq!(stress_before_vowel("бо+лие"), "б+олие");
        assert_eq!(stress_before_vowel("б+олие"), "б+олие");
        assert_eq!(stress_before_vowel("ли+е"), "ли+е");
        assert_eq!(stress_before_vowel("2+2"), "2+2");
    }

    #[test]
    fn whole_words_are_replaced_in_their_case_and_only_for_their_model() {
        let entries = [entry("более", "бо+лие", "higgs-v3-q8")];
        assert_eq!(
            apply(&entries, Variant::Higgs, "Более того, это более простое и наиболее важное. БОЛЕЕ!"),
            "Б+олие того, это б+олие простое и наиболее важное. Б+ОЛИЕ!"
        );
        assert_eq!(apply(&entries, Variant::RuStress, "Есть и более простые."), "Есть и более простые.");
    }

    #[test]
    fn words_match_without_case_yo_and_stress_marks_and_markup_is_kept() {
        let entries = [entry("ещё", "ищо", ""), entry("awe", "ой", "")];
        assert_eq!(apply(&entries, Variant::Large, "Еще и ЕЩЁ, и ещ+е"), "Ищо и ИЩО, и ищо");
        assert_eq!(apply(&entries, Variant::Large, "<|emotion:awe|>Тут awe."), "<|emotion:awe|>Тут ой.");
    }

    #[test]
    fn disabled_and_empty_entries_change_nothing() {
        let mut off = entry("более", "бо+лие", "");
        off.enabled = false;
        let entries = [off, entry("", "что-то", ""), entry("тест", " ", "")];
        assert_eq!(apply(&entries, Variant::Higgs, "более тест"), "более тест");
    }
}
