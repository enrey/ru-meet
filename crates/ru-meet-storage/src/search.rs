use std::collections::HashMap;

use rust_stemmers::{Algorithm, Stemmer};

const MAX_QUERY_WORDS: usize = 16;
const MIN_PREFIX_CHARS: usize = 3;
const MIN_TYPO_CHARS: usize = 5;
const FUNCTION_WORDS: &[&str] = &[
    "а", "без", "бы", "в", "во", "для", "до", "же", "за", "и", "из", "или", "к", "как", "ко", "ли", "на", "над",
    "не", "но", "о", "об", "от", "по", "под", "при", "про", "с", "со", "то", "у", "что", "это",
    "a", "about", "an", "and", "for", "in", "of", "on", "or", "the", "to", "with",
];

pub(crate) fn each_word(text: &str, mut take: impl FnMut(&str)) {
    let mut word = String::new();
    for c in text.chars() {
        match c {
            'а'..='я' | 'a'..='z' | '0'..='9' => word.push(c),
            'ё' | 'Ё' => word.push('е'),
            _ if c.is_alphanumeric() => word.extend(c.to_lowercase()),
            _ if !word.is_empty() => {
                take(&word);
                word.clear();
            }
            _ => {}
        }
    }
    if !word.is_empty() {
        take(&word);
    }
}

pub(crate) struct Stems {
    russian: Stemmer,
    english: Stemmer,
}

const VERB_ENDINGS: &[&str] = &[
    "ила", "ыла", "или", "ыли", "ило", "ыло", "ил", "ыл", "ить", "ыть", "ишь", "ит", "ыт", "ят", "ует", "уют",
    "ите", "ейте", "уйте", "ла", "ли", "ло", "л", "ть", "ешь", "ет", "ют", "ете", "йте",
];

fn is_verb(word: &str, stem: &str) -> bool {
    let Some(ending) = word.strip_prefix(stem) else {
        return false;
    };
    ending.ends_with("ся") || ending.ends_with("сь") || VERB_ENDINGS.contains(&ending)
}

impl Stems {
    pub(crate) fn new() -> Self {
        Self { russian: Stemmer::create(Algorithm::Russian), english: Stemmer::create(Algorithm::English) }
    }

    pub(crate) fn of(&self, word: &str) -> String {
        let stemmer = if word.is_ascii() { &self.english } else { &self.russian };
        stemmer.stem(word).into_owned()
    }
}

pub struct Words(Vec<u32>);

#[derive(Default)]
pub struct Vocabulary {
    ids: HashMap<String, u32>,
    counts: Vec<u32>,
}

impl Vocabulary {
    pub fn add(&mut self, text: &str) -> Words {
        let mut words = Vec::new();
        each_word(text, |word| {
            let id = match self.ids.get(word) {
                Some(id) => *id,
                None => {
                    let id = self.counts.len() as u32;
                    self.ids.insert(word.to_string(), id);
                    self.counts.push(0);
                    id
                }
            };
            self.counts[id as usize] += 1;
            words.push(id);
        });
        Words(words)
    }
}

type Form<'v> = (&'v str, u32);

pub struct Query {
    masks: Vec<u32>,
    all: u32,
    pub words: Vec<String>,
    pub corrected: Option<String>,
}

impl Query {
    pub fn resolve(text: &str, vocabulary: &Vocabulary) -> Option<Self> {
        let mut asked: Vec<String> = Vec::new();
        each_word(text, |word| {
            if !asked.iter().any(|known| known == word) {
                asked.push(word.to_string());
            }
        });
        if asked.iter().any(|word| !FUNCTION_WORDS.contains(&word.as_str())) {
            asked.retain(|word| !FUNCTION_WORDS.contains(&word.as_str()));
        }
        asked.truncate(MAX_QUERY_WORDS);
        if asked.is_empty() {
            return None;
        }

        let stems = Stems::new();
        let mut by_stem: HashMap<String, Vec<Form>> = HashMap::new();
        for (word, id) in &vocabulary.ids {
            by_stem.entry(stems.of(word)).or_default().push((word, *id));
        }
        let count = |id: u32| vocabulary.counts[id as usize];

        let mut masks = vec![0; vocabulary.counts.len()];
        let mut words: Vec<String> = Vec::new();
        let mut typo = false;
        let mut shown = Vec::new();
        for (index, word) in asked.iter().enumerate() {
            let stem = stems.of(word);
            let mut found: Vec<Form> = Vec::new();
            let mut name = word.clone();
            if let Some(forms) = by_stem.get(&stem) {
                found.extend(forms);
                if !is_verb(word, &stem) && found.iter().any(|(form, _)| !is_verb(form, &stem)) {
                    found.retain(|(form, _)| !is_verb(form, &stem));
                }
            }
            if !vocabulary.ids.contains_key(word) && word.chars().count() >= MIN_PREFIX_CHARS {
                let started = vocabulary.ids.iter().filter(|(form, _)| form.starts_with(word.as_str()));
                found.extend(started.map(|(form, id)| (form.as_str(), *id)));
            }
            if found.is_empty() && word.chars().count() >= MIN_TYPO_CHARS {
                if let Some(forms) = closest(&stem, &by_stem, count) {
                    typo = true;
                    name = forms.iter().max_by_key(|(form, id)| (count(*id), *form)).map(|(form, _)| form.to_string())?;
                    found.extend(forms);
                }
            }
            shown.push(name);
            for (form, id) in found {
                masks[id as usize] |= 1 << index;
                words.push(form.to_string());
            }
        }
        words.sort();
        words.dedup();
        Some(Self { masks, words, all: (1 << asked.len()) - 1, corrected: typo.then(|| shown.join(" ")) })
    }

    pub fn mask(&self, words: &Words) -> u32 {
        words.0.iter().fold(0, |mask, id| mask | self.masks[*id as usize])
    }

    pub fn is_whole(&self, mask: u32) -> bool {
        mask == self.all
    }
}

fn closest<'a, 'v>(
    stem: &str,
    by_stem: &'a HashMap<String, Vec<Form<'v>>>,
    count: impl Fn(u32) -> u32,
) -> Option<&'a Vec<Form<'v>>> {
    let stem: Vec<char> = stem.chars().collect();
    if stem.len() < MIN_TYPO_CHARS - 1 {
        return None;
    }
    by_stem
        .iter()
        .filter(|(other, _)| one_edit_apart(&stem, &other.chars().collect::<Vec<_>>()))
        .max_by_key(|(other, forms)| (forms.iter().map(|(_, id)| count(*id)).sum::<u32>(), other.as_str()))
        .map(|(_, forms)| forms)
}

fn one_edit_apart(a: &[char], b: &[char]) -> bool {
    if a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[start..], &b[start..]);
    if a.is_empty() || b.is_empty() {
        return true;
    }
    a[1..] == b[1..]
        || a[1..] == *b
        || *a == b[1..]
        || (a.len() > 1 && b.len() > 1 && a[0] == b[1] && a[1] == b[0] && a[2..] == b[2..])
}

#[derive(Debug, Clone, PartialEq)]
pub struct SummaryLine {
    pub section: String,
    pub text: String,
}

pub fn summary_lines(markdown: &str) -> Vec<SummaryLine> {
    let mut section = String::new();
    let mut lines = Vec::new();
    for raw in markdown.lines() {
        let line = raw.trim().trim_end_matches('\\').trim_end();
        if line.is_empty() || line.chars().all(|c| "|-: *_`~=".contains(c)) {
            continue;
        }
        let unhashed = line.trim_start_matches('#');
        let hashed = unhashed.len() < line.len() && unhashed.starts_with(' ');
        let bold = line
            .strip_prefix("**")
            .and_then(|rest| rest.trim_end_matches(':').strip_suffix("**"))
            .is_some_and(|inner| !inner.contains("**"));
        if hashed || bold {
            section = plain(unhashed).trim_end_matches(':').to_string();
            continue;
        }
        let text = plain(without_marker(line));
        if !text.is_empty() {
            lines.push(SummaryLine { section: section.clone(), text });
        }
    }
    lines
}

fn without_marker(line: &str) -> &str {
    let digits = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let rest = ["- ", "* ", "+ ", "> "]
        .iter()
        .find_map(|marker| line.strip_prefix(marker))
        .or_else(|| (digits.len() < line.len()).then(|| digits.strip_prefix(". ").or_else(|| digits.strip_prefix(") "))).flatten())
        .unwrap_or(line)
        .trim_start();
    ["[ ] ", "[x] ", "[X] "].iter().find_map(|mark| rest.strip_prefix(mark)).unwrap_or(rest)
}

fn plain(text: &str) -> String {
    let text = text.replace("**", "").replace("__", "").replace("<br>", " ").replace(['`', '\\'], "");
    let text = text.trim();
    if !text.starts_with('|') {
        return text.to_string();
    }
    let cells: Vec<&str> = text.split('|').map(str::trim).filter(|cell| !cell.is_empty()).collect();
    cells.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(text: &str, lines: &[&str]) -> (Query, Vec<u32>) {
        let mut vocabulary = Vocabulary::default();
        let lines: Vec<Words> = lines.iter().map(|line| vocabulary.add(line)).collect();
        let query = Query::resolve(text, &vocabulary).unwrap();
        let masks = lines.iter().map(|line| query.mask(line)).collect();
        (query, masks)
    }

    fn finds(text: &str, line: &str) -> bool {
        let (query, masks) = query(text, &[line]);
        query.is_whole(masks[0])
    }

    #[test]
    fn a_word_is_found_in_its_other_forms() {
        assert!(finds("договора", "Подписали ДОГОВОР."));
        assert!(finds("база данных", "Перенос базы данных"));
        assert!(finds("подрядчики", "спросить у подрядчика"));
        assert!(finds("servers", "the Server is down"));
        assert!(finds("счёт", "оплатили счета"));
        assert!(!finds("договор", "мы разговаривали"));
        assert!(!query("договор", &["договор подписан", "мы договорились"]).0.words.contains(&"договорились".into()));
        assert!(finds("проверить", "вчера проверили"));
    }

    #[test]
    fn an_unfinished_word_finds_words_that_start_with_it() {
        assert!(finds("бюдж", "Бюджетом займёмся"));
        assert!(!finds("бю", "Бюджетом займёмся"));
        assert!(query("прило", &["приложение", "вода прилила"]).0.words.contains(&"приложение".into()));
    }

    #[test]
    fn a_typo_is_corrected_only_when_nothing_else_fits() {
        let lines = ["урезали бюджет", "по бюджету вопрос", "бюджет согласован"];
        for typo in ["бюжет", "бюджед", "бюдежт", "ббюджет"] {
            let (found, masks) = query(typo, &lines);
            assert_eq!(found.corrected.as_deref(), Some("бюджет"), "{typo}");
            assert!(found.is_whole(masks[1]));
        }
        assert_eq!(query("бюджетов", &lines).0.corrected, None);
        assert!(query("космос", &lines).0.words.is_empty());
    }

    #[test]
    fn function_words_count_only_when_there_is_nothing_else() {
        assert!(finds("про бюджет", "бюджет урезали"));
        assert!(finds("не", "нет, не надо"));
        assert!(Query::resolve(" ?! ", &Vocabulary::default()).is_none());
    }

    #[test]
    fn a_missing_word_keeps_the_line_from_matching() {
        let (found, masks) = query("бюджет космос", &["бюджет урезали"]);
        assert!(masks[0] != 0 && !found.is_whole(masks[0]));
    }

    #[test]
    fn summary_lines_keep_their_section_and_lose_markup() {
        let markdown = "# Итоги\n\n**Задачи**\n\n- [ ] Прислать **смету** (Мария)\n1. Второе\n\n## Риски:\n|Что|Кто|\n|---|---|\n|Стенд|Иван|";
        let line = |section: &str, text: &str| SummaryLine { section: section.into(), text: text.into() };
        assert_eq!(
            summary_lines(markdown),
            vec![
                line("Задачи", "Прислать смету (Мария)"),
                line("Задачи", "Второе"),
                line("Риски", "Что, Кто"),
                line("Риски", "Стенд, Иван"),
            ]
        );
    }
}
