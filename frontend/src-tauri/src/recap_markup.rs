//! Pause and tempo markup put into a finished recap by a second model pass.
//!
//! The model is asked to return the text with `[pause …]` and `[rate:…]`
//! tags in it, and nothing else changed. It is not trusted to keep the words:
//! only the tags are taken from its answer, and each goes next to the word of
//! the original text it stood by. A word the model dropped, added or changed
//! shifts nothing; an answer too unlike the text is refused.

use crate::audio::tts::text::{markup_tags, Piece};
use std::sync::LazyLock;

/// A speaker's line, `[Анна] …` or `Анна: …`: a tag goes after the name.
static SPEAKER: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"^[ \t]*(?:\[[^\]\n]+\]|\p{L}[\p{L}\p{M}\d.'’-]*(?:[ \t]+[\p{L}\p{M}\d.'’-]+){0,3}:)[ \t]+",
    )
    .expect("speaker prefix")
});

/// The share of the text's words the answer must keep in order.
const MIN_MATCHED: f32 = 0.85;
/// Words the alignment looks ahead for a word dropped or added.
const WINDOW: usize = 12;
/// The pause and tempo range a recap is marked up with.
const PAUSE_MS: (u32, u32) = (100, 3_000);
const RATE: (f32, f32) = (0.7, 1.3);

/// The text with its pause and tempo tags removed.
pub fn strip_markup(text: &str) -> String {
    text.split_inclusive('\n')
        .map(|line| {
            let tags = markup_tags(line);
            if tags.is_empty() {
                return line.to_owned();
            }
            let body = line.trim_end_matches(['\r', '\n']);
            let end = &line[body.len()..];
            let mut kept = String::new();
            let mut offset = 0;
            for (range, _) in tags {
                kept.push_str(&body[offset..range.start.min(body.len())]);
                kept.push(' ');
                offset = range.end.min(body.len());
            }
            kept.push_str(&body[offset..]);
            let indent = &body[..body.len() - body.trim_start().len()];
            let words: Vec<&str> = kept.split_whitespace().collect();
            format!("{indent}{}{end}", words.join(" "))
        })
        .collect()
}

/// A word of a text: where it stands, and its key compared case-, «ё»- and
/// stress-insensitively.
struct Word {
    start: usize,
    end: usize,
    key: String,
}

fn words(text: &str) -> Vec<Word> {
    let mut found = Vec::new();
    let mut current: Option<Word> = None;
    for (index, character) in text.char_indices() {
        if character.is_alphanumeric() {
            let word = current.get_or_insert_with(|| Word {
                start: index,
                end: index,
                key: String::new(),
            });
            word.end = index + character.len_utf8();
            for lower in character.to_lowercase() {
                word.key.push(if lower == 'ё' { 'е' } else { lower });
            }
        } else if character == '\u{301}' {
            if let Some(word) = current.as_mut() {
                word.end = index + character.len_utf8();
            }
        } else {
            found.extend(current.take());
        }
    }
    found.extend(current);
    found
}

/// For each answer word, and one past the last, the index of the text word it
/// stands for; and how many answer words matched the text.
fn align(text: &[String], answer: &[String]) -> (Vec<usize>, usize) {
    let mut positions = Vec::with_capacity(answer.len() + 1);
    let (mut i, mut j, mut matched) = (0, 0, 0);
    while j < answer.len() {
        if text.get(i) == Some(&answer[j]) {
            positions.push(i);
            (i, j, matched) = (i + 1, j + 1, matched + 1);
            continue;
        }
        let next_agrees =
            |a: usize, b: usize| b >= answer.len() || a >= text.len() || text[a] == answer[b];
        // Text words the model dropped.
        if let Some(skip) = (1..=WINDOW)
            .find(|&d| text.get(i + d) == Some(&answer[j]) && next_agrees(i + d + 1, j + 1))
        {
            i += skip;
            continue;
        }
        // Words the model added.
        if let Some(extra) =
            (1..=WINDOW).find(|&d| i < text.len() && answer.get(j + d) == Some(&text[i]))
        {
            positions.extend(std::iter::repeat_n(i, extra));
            j += extra;
            continue;
        }
        // A word the model changed.
        positions.push(i.min(text.len()));
        i = (i + 1).min(text.len());
        j += 1;
    }
    positions.push(text.len());
    (positions, matched)
}

fn tag(piece: &Piece) -> String {
    match piece {
        Piece::Pause(ms) => format!("[pause {}ms]", (*ms).clamp(PAUSE_MS.0, PAUSE_MS.1)),
        Piece::Rate(rate) => {
            let rate = (rate.clamp(RATE.0, RATE.1) * 100.0).round() / 100.0;
            format!("[rate:{rate}]")
        }
        Piece::Say(_) => String::new(),
    }
}

/// Where a tag before the word at `offset` goes: before the punctuation the
/// word opens with, and after a speaker's name at the start of a line.
fn point_before(text: &str, offset: usize) -> usize {
    let line_start = text[..offset].rfind('\n').map_or(0, |index| index + 1);
    let mut point = offset;
    while let Some(previous) = text[line_start..point].chars().next_back() {
        if previous.is_whitespace() {
            break;
        }
        point -= previous.len_utf8();
    }
    match SPEAKER.find(&text[line_start..]) {
        Some(speaker) if point < line_start + speaker.end() => line_start + speaker.end(),
        _ => point,
    }
}

/// Where a tag after the word ending at `offset` goes: after its punctuation.
fn point_after(text: &str, offset: usize) -> usize {
    offset + text[offset..].find(char::is_whitespace).unwrap_or(text.len() - offset)
}

/// A place in the text and the tags put there: a pause, then a tempo.
struct Insert {
    point: usize,
    /// Stands after a word, written ` [tag]`; otherwise before one, `[tag] `.
    after: bool,
    pause: Option<u32>,
    rate: Option<f32>,
}

/// The text with the tags of `answer` put in, or `None` when the answer is
/// another text. Tags already in `text` stay; strip them first to redo.
pub fn transplant(text: &str, answer: &str) -> Option<String> {
    let text_words = words(text);
    let mut answer_words = Vec::new();
    // Each tag: the count of answer words before it, whether it ends its line, what it asks.
    let mut tags: Vec<(usize, bool, Piece)> = Vec::new();
    let mut offset = 0;
    for (range, piece) in markup_tags(answer) {
        answer_words.extend(words(&answer[offset..range.start]).into_iter().map(|word| word.key));
        let rest = &answer[range.end..];
        let line = &rest[..rest.find('\n').unwrap_or(rest.len())];
        tags.push((answer_words.len(), !line.chars().any(char::is_alphanumeric), piece));
        offset = range.end;
    }
    answer_words.extend(words(&answer[offset..]).into_iter().map(|word| word.key));
    if text_words.is_empty() {
        return Some(text.to_owned());
    }

    let keys: Vec<String> = text_words.iter().map(|word| word.key.clone()).collect();
    let (positions, matched) = align(&keys, &answer_words);
    if (matched as f32) < MIN_MATCHED * keys.len() as f32 {
        return None;
    }

    let last = text_words.len() - 1;
    let mut inserts: Vec<Insert> = Vec::new();
    for (before, line_end, piece) in tags {
        let next = positions[before.min(positions.len() - 1)];
        // A tag ending its line stays with the words before it, not the next paragraph.
        let (point, after) = if before > 0 && (line_end || next > last) {
            (point_after(text, text_words[positions[before - 1].min(last)].end), true)
        } else {
            (point_before(text, text_words[next.min(last)].start), false)
        };
        let index = inserts
            .iter()
            .position(|insert| insert.point == point && insert.after == after)
            .unwrap_or_else(|| {
                inserts.push(Insert { point, after, pause: None, rate: None });
                inserts.len() - 1
            });
        let insert = &mut inserts[index];
        match piece {
            // At one place the longer pause and the last tempo win.
            Piece::Pause(ms) => insert.pause = Some(insert.pause.map_or(ms, |known| known.max(ms))),
            Piece::Rate(rate) => insert.rate = Some(rate),
            Piece::Say(_) => {}
        }
    }
    inserts.sort_by_key(|insert| (insert.point, !insert.after));

    let mut marked = String::with_capacity(text.len() + inserts.len() * 16);
    let mut copied = 0;
    for insert in inserts {
        marked.push_str(&text[copied..insert.point]);
        copied = insert.point;
        let tags = insert
            .pause
            .map(Piece::Pause)
            .into_iter()
            .chain(insert.rate.map(Piece::Rate))
            .map(|piece| tag(&piece))
            .collect::<Vec<_>>()
            .join(" ");
        if insert.after {
            marked.push(' ');
            marked.push_str(&tags);
        } else {
            marked.push_str(&tags);
            marked.push(' ');
        }
    }
    marked.push_str(&text[copied..]);
    Some(marked)
}

/// The text cut at blank lines into parts of about `limit` words, separators kept.
pub fn parts(text: &str, limit: usize) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut start, mut count, mut offset) = (0, 0, 0);
    for paragraph in text.split_inclusive("\n\n") {
        let size = paragraph.split_whitespace().count();
        if count > 0 && count + size > limit {
            parts.push(&text[start..offset]);
            (start, count) = (offset, 0);
        }
        count += size;
        offset += paragraph.len();
    }
    if start < text.len() {
        parts.push(&text[start..]);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::{parts, strip_markup, transplant};

    #[test]
    fn takes_only_the_tags_from_the_answer() {
        let text = "Память не хранит прошлое. Она его пересобирает.\n\nИтак, что это значит?";
        let answer = "Память не хранит прошлое. [pause 700ms] [rate:0.9] Она его пересобирает. [rate:1]\n\n[pause 1200ms] Итак, что это значит?";
        assert_eq!(transplant(text, answer).unwrap(), answer);
    }

    #[test]
    fn keeps_the_original_words_when_the_model_rewrites_some() {
        let text = "Ёлка стоит в лесу, и зимой и летом она стройная, зелёная была.";
        let answer = "Елка стоит в лесу, и зимою и летом — [pause 400ms] она стройная, зеленая была.";
        assert_eq!(
            transplant(text, answer).unwrap(),
            "Ёлка стоит в лесу, и зимой и летом [pause 400ms] она стройная, зелёная была."
        );
    }

    #[test]
    fn refuses_another_text() {
        assert!(transplant(
            "Пилот начнётся завтра утром в девять.",
            "[pause 500ms] Совсем другой ответ модели тут."
        )
        .is_none());
    }

    #[test]
    fn puts_tags_after_a_speaker_name_and_before_opening_quotes() {
        let text = "Анна: Сначала план.\n[Борис] Потом «детали».";
        let answer = "[pause 500ms] Анна: Сначала план.\n[Борис] Потом [rate:1.1] «детали». [rate:1]";
        assert_eq!(
            transplant(text, answer).unwrap(),
            "Анна: [pause 500ms] Сначала план.\n[Борис] Потом [rate:1.1] «детали». [rate:1]"
        );
    }

    #[test]
    fn strips_tags_and_the_spaces_they_leave() {
        assert_eq!(
            strip_markup("[pause 1s] Начало. [rate:0.9] Медленно. [rate:1]\r\n\r\nКонец."),
            "Начало. Медленно.\r\n\r\nКонец."
        );
    }

    #[test]
    fn cuts_at_blank_lines() {
        let text = "раз два\n\nтри четыре\n\nпять";
        assert_eq!(parts(text, 2), vec!["раз два\n\n", "три четыре\n\n", "пять"]);
        assert_eq!(parts(text, 10), vec![text]);
    }
}
