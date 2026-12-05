//! Turning a summary into utterances the TTS model can speak.
//!
//! Two steps: strip the markdown structure, then cut the plain text into
//! sentence-sized chunks. Nothing else is rewritten - the model is a language
//! model and reads ordinary text, including digits, punctuation and latin
//! words, better than any normalizer would rewrite them for it.

/// Hard ceiling for one utterance. A sentence rarely reaches it; one that does
/// gets cut at a comma rather than handed to the model whole, because long
/// inputs make VITS drift.
const MAX_CHUNK_CHARS: usize = 240;

/// Pause and tempo markup a recap may carry (SpeechKit-like, as in Speech
/// Studio): `[pause 500ms]`, `[pause 1.5s]`, `sil<[300]>`, `[rate:1.2]`.
/// The engine does not read it: the pipeline puts silence in and changes the
/// tempo of the sentences that follow, up to the next `[rate:…]`.
static MARKUP: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)\[\s*pause\s+(\d+(?:[.,]\d+)?)\s*(ms|s)?\s*\]|sil\s*<\[\s*(\d+)\s*\]>|\[\s*rate\s*:\s*(\d+(?:[.,]\d+)?)\s*\]")
        .expect("speech markup")
});
/// Markup survives markdown stripping and sentence cutting as `OPEN p500 CLOSE` or `OPEN r120 CLOSE`.
const OPEN: char = '\u{E000}';
const CLOSE: char = '\u{E001}';
/// The longest pause and the tempo range the markup may ask for.
const MAX_PAUSE_MS: u32 = 10_000;
const RATE_RANGE: (f32, f32) = (0.5, 2.0);

/// What a chunk says and does, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Say(String),
    Pause(u32),
    /// The tempo of what follows, 1.0 being the model's own.
    Rate(f32),
}

fn number(text: &str) -> f32 {
    text.replace(',', ".").parse().unwrap_or(0.0)
}

/// What one markup tag asks for: a pause or the tempo of what follows.
fn tag_piece(captures: &regex::Captures) -> Piece {
    if let Some(rate) = captures.get(4) {
        return Piece::Rate(number(rate.as_str()).clamp(RATE_RANGE.0, RATE_RANGE.1));
    }
    let ms = match (captures.get(1), captures.get(2), captures.get(3)) {
        (Some(value), unit, _) => {
            let value = number(value.as_str());
            if unit.is_some_and(|unit| unit.as_str().eq_ignore_ascii_case("ms")) {
                value
            } else {
                value * 1000.0
            }
        }
        (None, _, Some(ms)) => number(ms.as_str()),
        _ => 0.0,
    };
    Piece::Pause((ms as u32).min(MAX_PAUSE_MS))
}

/// The pause and tempo tags in `text`: where each stands and what it asks for.
pub fn markup_tags(text: &str) -> Vec<(std::ops::Range<usize>, Piece)> {
    MARKUP
        .captures_iter(text)
        .map(|captures| (captures.get(0).expect("whole match").range(), tag_piece(&captures)))
        .collect()
}

/// Replace the markup by placeholders that markdown stripping keeps; an
/// expression tag keeps its place exactly, as a sound effect's tag is joined to
/// its onomatopoeia.
fn protect_markup(text: &str) -> String {
    let text = MARKUP.replace_all(text, |captures: &regex::Captures| match tag_piece(captures) {
        Piece::Rate(rate) => format!(" {OPEN}r{}{CLOSE} ", (rate * 100.0).round() as u32),
        Piece::Pause(ms) => format!(" {OPEN}p{ms}{CLOSE} "),
        Piece::Say(_) => unreachable!("a tag never says words"),
    });
    let mut protected = String::with_capacity(text.len());
    let mut offset = 0;
    for (range, tag) in super::expression::tags(&text) {
        protected.push_str(&text[offset..range.start]);
        protected.push_str(&format!("{OPEN}t{tag}{CLOSE}"));
        offset = range.end;
    }
    protected.push_str(&text[offset..]);
    protected
}

fn markers_of(text: &str) -> String {
    let mut markers = String::new();
    let mut inside = false;
    for character in text.chars() {
        if character == OPEN {
            inside = true;
        }
        if inside {
            markers.push(character);
        }
        if character == CLOSE {
            inside = false;
            markers.push(' ');
        }
    }
    markers
}

/// The pieces of a chunk: what to say, where to pause, how fast.
pub fn pieces(chunk: &str) -> Vec<Piece> {
    fn push_said(pieces: &mut Vec<Piece>, said: &mut String) {
        let text = collapse_spaces(said);
        if has_letters(&super::expression::strip(&text)) {
            pieces.push(Piece::Say(text));
        }
        said.clear();
    }
    let mut pieces = Vec::new();
    let mut said = String::new();
    let mut rest = chunk;
    while let Some(open) = rest.find(OPEN) {
        said.push_str(&rest[..open]);
        let after = &rest[open + OPEN.len_utf8()..];
        let Some(close) = after.find(CLOSE) else {
            rest = after;
            continue;
        };
        let marker = &after[..close];
        rest = &after[close + CLOSE.len_utf8()..];
        let value: u32 = marker.get(1..).and_then(|v| v.parse().ok()).unwrap_or(0);
        match marker.chars().next() {
            // An expression tag is said with the words, by the model that reads it.
            Some('t') => said.push_str(&format!("<|{}|>", &marker[1..])),
            Some('p') => {
                push_said(&mut pieces, &mut said);
                if value > 0 {
                    pieces.push(Piece::Pause(value));
                }
            }
            Some('r') => {
                push_said(&mut pieces, &mut said);
                pieces.push(Piece::Rate(value as f32 / 100.0));
            }
            _ => {}
        }
    }
    said.push_str(rest);
    push_said(&mut pieces, &mut said);
    pieces
}

/// A chunk as it is heard, without its markup: for word times and digests.
pub fn spoken(chunk: &str) -> String {
    collapse_spaces(
        &pieces(chunk)
            .into_iter()
            .filter_map(|piece| match piece {
                Piece::Say(text) => Some(super::expression::strip(&text)),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" "),
    )
}

/// One entry per surviving source line: a heading, a bullet or a paragraph.
/// Kept apart so a chunk never spans two of them.
fn strip_markdown(markdown: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut inside_code_block = false;

    for raw_line in markdown.lines() {
        let line = raw_line.trim();

        if line.starts_with("```") {
            inside_code_block = !inside_code_block;
            continue;
        }
        if inside_code_block {
            continue;
        }
        // Tables and horizontal rules carry no speakable content.
        let is_rule = line.len() >= 3 && line.chars().all(|c| matches!(c, '-' | '*' | '_'));
        if line.starts_with('|') || is_rule {
            continue;
        }
        if line.is_empty() {
            continue;
        }

        let mut text = strip_leading_markers(line);
        text = strip_links(&text);
        text = text.replace("**", "").replace("__", "");
        text = text.replace(['*', '`', '#', '>', '[', ']'], "");
        let text = text.trim().to_string();
        if text.is_empty() {
            continue;
        }

        // A heading or a bullet is its own utterance: end it with a full stop
        // so the model pauses instead of running into the next line.
        if text.ends_with(['.', '!', '?', ':', ';', CLOSE]) {
            lines.push(text);
        } else {
            lines.push(format!("{text}."));
        }
    }

    lines
}

fn strip_leading_markers(line: &str) -> String {
    let mut rest = line.trim_start();
    loop {
        let trimmed = rest
            .trim_start_matches(['#', '>', '-', '*', '+'])
            .trim_start();
        let trimmed = match trimmed.split_once(". ") {
            // "1. Пункт" - a numbered bullet, not a sentence.
            Some((prefix, tail))
                if !prefix.is_empty() && prefix.chars().all(|c| c.is_ascii_digit()) =>
            {
                tail
            }
            _ => trimmed,
        };
        if trimmed == rest {
            return rest.to_string();
        }
        rest = trimmed;
    }
}

fn strip_links(line: &str) -> String {
    // `[label](url)` keeps the label; the url is never speakable.
    let mut output = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find("](") {
        let (label_part, tail) = rest.split_at(open);
        output.push_str(label_part);
        match tail[2..].find(')') {
            Some(close) => rest = &tail[2 + close + 1..],
            None => {
                rest = "";
                break;
            }
        }
    }
    output.push_str(rest);
    output
}

/// Whether a chunk carries anything worth speaking.
fn has_letters(text: &str) -> bool {
    text.chars().any(char::is_alphabetic)
}

fn collapse_spaces(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut last_was_space = false;
    for character in text.chars() {
        if character == ' ' {
            if !last_was_space {
                output.push(' ');
            }
            last_was_space = true;
        } else {
            output.push(character);
            last_was_space = false;
        }
    }
    output.trim().to_string()
}

/// Cut one paragraph at its sentence ends, keeping the punctuation.
fn sentences_of(paragraph: &str) -> Vec<String> {
    let mut sentences: Vec<String> = Vec::new();
    let mut current = String::new();
    for character in paragraph.chars() {
        current.push(character);
        if matches!(character, '.' | '!' | '?') {
            let sentence = current.trim().to_string();
            if !sentence.is_empty() {
                sentences.push(sentence);
            }
            current = String::new();
        }
    }
    let tail = current.trim().to_string();
    if !tail.is_empty() {
        sentences.push(tail);
    }
    sentences
}

/// A sentence past the ceiling is cut at the last comma-like break before it,
/// and only split between words when it has no such break at all.
fn split_long_sentence(sentence: &str) -> Vec<String> {
    if sentence.chars().count() <= MAX_CHUNK_CHARS {
        return vec![sentence.to_string()];
    }

    let characters: Vec<char> = sentence.chars().collect();
    let head: String = characters[..MAX_CHUNK_CHARS].iter().collect();
    let cut = head
        .rfind([',', ';', ':', '-'])
        .map(|index| index + 1)
        .or_else(|| head.rfind(' '))
        .unwrap_or(head.len());

    let (first, rest) = head.split_at(cut);
    let remainder: String = rest
        .chars()
        .chain(characters[MAX_CHUNK_CHARS..].iter().copied())
        .collect();

    let mut parts = vec![first.trim().to_string()];
    parts.extend(split_long_sentence(remainder.trim()));
    parts.retain(|part| !part.is_empty());
    parts
}

/// Full pipeline: summary markdown in, speakable chunks out, each tagged with
/// the index of the paragraph (heading, bullet, ...) it came from.
///
/// A chunk is one sentence. Chunks never span two paragraphs, so a heading or a
/// bullet always ends the utterance, and the pause between chunks falls where
/// the text itself pauses.
pub fn summary_to_chunks(markdown: &str) -> Vec<(usize, String)> {
    let mut chunks: Vec<(usize, String)> = Vec::new();
    // Markup with no words of its own joins the sentence before it, or the next one.
    let mut pending = String::new();

    for (index, paragraph) in strip_markdown(&protect_markup(markdown)).iter().enumerate() {
        let speakable = collapse_spaces(paragraph);
        for sentence in sentences_of(&speakable) {
            for chunk in split_long_sentence(&sentence) {
                if has_letters(&spoken(&chunk)) {
                    chunks.push((index, format!("{pending}{chunk}")));
                    pending.clear();
                    continue;
                }
                let markers = markers_of(&chunk);
                match chunks.last_mut() {
                    Some((_, last)) if !markers.is_empty() => last.push_str(&format!(" {}", markers.trim_end())),
                    _ => pending.push_str(&markers),
                }
            }
        }
    }

    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expression_tags_stay_with_their_sentence_and_are_not_heard() {
        let chunks = summary_to_chunks("Первое. <|emotion:awe|>Второе, <|sfx:sigh|>эх, да.");
        let said: Vec<Vec<Piece>> = chunks.iter().map(|(_, chunk)| pieces(chunk)).collect();
        assert_eq!(said, vec![
            vec![Piece::Say("Первое.".into())],
            vec![Piece::Say("<|emotion:awe|>Второе, <|sfx:sigh|>эх, да.".into())],
        ]);
        assert_eq!(spoken(&chunks[1].1), "Второе, эх, да.");
    }

    fn texts(markdown: &str) -> Vec<String> {
        summary_to_chunks(markdown)
            .into_iter()
            .map(|(_, chunk)| chunk)
            .collect()
    }

    #[test]
    fn ordinary_text_reaches_the_model_unchanged() {
        let text = texts("- Выполнено 5 задач из 12, рост 30%.").join(" ");
        assert_eq!(text, "Выполнено 5 задач из 12, рост 30%.");
    }

    #[test]
    fn markdown_structure_is_removed() {
        let text = texts("## Решения\n\n- **Первое** решение\n- Второе решение").join(" ");
        assert!(!text.contains('#') && !text.contains('*'), "{text}");
        assert!(text.contains("Решения."), "{text}");
    }

    #[test]
    fn chunks_stay_within_the_model_limit() {
        let long = "Обсудили план и распределили задачи между участниками, ".repeat(20);
        for chunk in texts(&long) {
            assert!(chunk.chars().count() <= MAX_CHUNK_CHARS, "{chunk}");
        }
    }

    #[test]
    fn a_chunk_is_one_sentence_and_never_spans_paragraphs() {
        let chunks = texts("## Решения\n\n- Первое решение. Второе решение.\n- Третье решение.");
        assert_eq!(
            chunks,
            vec![
                "Решения.",
                "Первое решение.",
                "Второе решение.",
                "Третье решение."
            ]
        );
    }

    #[test]
    fn chunks_remember_their_paragraph() {
        assert_eq!(
            summary_to_chunks(
                "Резюме

---

Первое. Второе."
            ),
            vec![
                (0, "Резюме.".to_string()),
                (1, "Первое.".to_string()),
                (1, "Второе.".to_string()),
            ]
        );
    }

    #[test]
    fn pause_and_tempo_markup_become_pieces() {
        let chunks = texts("Первая мысль. [pause 1.5s] Вторая [rate:1,2] мысль.\n\n[pause 300ms]\n\nТретья sil<[200]> мысль.");
        assert_eq!(chunks.len(), 3, "{chunks:?}");
        assert_eq!(pieces(&chunks[0]), vec![Piece::Say("Первая мысль.".into())]);
        assert_eq!(
            pieces(&chunks[1]),
            vec![
                Piece::Pause(1500),
                Piece::Say("Вторая".into()),
                Piece::Rate(1.2),
                Piece::Say("мысль.".into()),
                Piece::Pause(300)
            ]
        );
        assert_eq!(pieces(&chunks[2]), vec![Piece::Say("Третья".into()), Piece::Pause(200), Piece::Say("мысль.".into())]);
        assert_eq!(spoken(&chunks[1]), "Вторая мысль.");
    }

    #[test]
    fn markup_values_are_kept_in_range() {
        let chunks = texts("[rate:9] Быстро [pause 99s] и всё.");
        assert_eq!(
            pieces(&chunks[0]),
            vec![Piece::Rate(2.0), Piece::Say("Быстро".into()), Piece::Pause(MAX_PAUSE_MS), Piece::Say("и всё.".into())]
        );
    }
}
