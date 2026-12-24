//! Expression tags in a recap's text: `<|category:value|>`.
//!
//! Most are Higgs Audio v3's own (`emotion`, `prosody`, `style`, `sfx`): Higgs
//! reads them, every other model has them removed. `voice` and `source` are
//! the app's: put at the start of a block, `voice` names the voice that reads
//! the block instead of the recap's, and `source` the recap source the block
//! and those after it were written from. Speech skips `source`.
//!
//! Tags at the very start of a block are its settings. A sentence-level Higgs
//! tag there (emotion, speed, pitch, expressiveness, style) colors only the
//! sentence it opens, so the pipeline repeats it before every sentence of the
//! block that does not set the same thing itself.

use std::sync::LazyLock;

static TAG: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"<\|\s*([A-Za-z_]+)\s*:\s*([A-Za-z0-9_.@-]+)\s*\|>").expect("expression tag")
});

/// The settings a block opens with, and the text after them.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Leading<'a> {
    /// The voice id of a `<|voice:…|>` tag.
    pub voice: Option<String>,
    /// The Higgs tags to put before each sentence, as written.
    pub tags: String,
    pub rest: &'a str,
}

/// Split the settings tags off the start of a block.
pub fn leading(text: &str) -> Leading<'_> {
    let mut found = Leading { rest: text, ..Leading::default() };
    loop {
        let trimmed = found.rest.trim_start();
        let Some(captures) = TAG.captures(trimmed).filter(|captures| captures.get(0).is_some_and(|m| m.start() == 0)) else {
            break;
        };
        let (category, value) = (captures[1].to_ascii_lowercase(), captures[2].to_string());
        if category == "voice" {
            found.voice = Some(value);
        } else if category == "source" {
        } else if sentence_level(&category, &value) {
            found.tags.push_str(&format!("<|{category}:{value}|>"));
        } else {
            break;
        }
        found.rest = &trimmed[captures[0].len()..];
    }
    found
}

/// Whether a Higgs tag colors a whole sentence, rather than standing at a point in it.
fn sentence_level(category: &str, value: &str) -> bool {
    match category {
        "emotion" | "style" => true,
        "prosody" => !matches!(value, "pause" | "long_pause"),
        _ => false,
    }
}

/// What a sentence-level tag sets: one sentence takes one emotion, one speed…
fn aspect(category: &str, value: &str) -> String {
    match category {
        "prosody" => format!("prosody:{}", value.split('_').next().unwrap_or(value)),
        _ => category.to_string(),
    }
}

/// `sentence` with the block's `tags` before it, but those it sets itself.
pub fn with_block_tags(tags: &str, sentence: &str) -> String {
    if tags.is_empty() {
        return sentence.to_string();
    }
    let own: Vec<String> = TAG
        .captures_iter(sentence)
        .map(|captures| aspect(&captures[1].to_ascii_lowercase(), &captures[2]))
        .collect();
    let mut prefix = String::new();
    for captures in TAG.captures_iter(tags) {
        if !own.contains(&aspect(&captures[1].to_ascii_lowercase(), &captures[2])) {
            prefix.push_str(&captures[0]);
        }
    }
    format!("{prefix}{sentence}")
}

/// The text without any tag: what a model that does not read them is given.
pub fn strip(text: &str) -> String {
    if !text.contains("<|") {
        return text.to_string();
    }
    let stripped = TAG.replace_all(text, " ");
    stripped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every tag of `text`, where it stands and its `category:value`.
pub fn tags(text: &str) -> Vec<(std::ops::Range<usize>, String)> {
    TAG.captures_iter(text)
        .map(|captures| {
            let whole = captures.get(0).expect("whole match");
            (whole.range(), format!("{}:{}", captures[1].to_ascii_lowercase(), &captures[2]))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_opens_with_its_settings() {
        let block = leading(" <|source:4e4ee1c5-6515-443d-91e3-a2345d8099e2|><|voice:ru-male-oleg|><|emotion:awe|> <|prosody:speed_slow|><|sfx:sigh|>Эх, текст.");
        assert_eq!(block.voice.as_deref(), Some("ru-male-oleg"));
        assert_eq!(block.tags, "<|emotion:awe|><|prosody:speed_slow|>");
        assert_eq!(block.rest, "<|sfx:sigh|>Эх, текст.");
    }

    #[test]
    fn a_block_without_settings_is_left_as_it_is() {
        let block = leading("Текст <|emotion:awe|> дальше.");
        assert_eq!(block, Leading { voice: None, tags: String::new(), rest: "Текст <|emotion:awe|> дальше." });
    }

    #[test]
    fn a_sentence_keeps_what_it_sets_itself() {
        let tags = "<|emotion:awe|><|prosody:speed_slow|><|prosody:pitch_low|>";
        assert_eq!(
            with_block_tags(tags, "<|emotion:sadness|><|prosody:speed_fast|>Да."),
            "<|prosody:pitch_low|><|emotion:sadness|><|prosody:speed_fast|>Да."
        );
        assert_eq!(with_block_tags("", "Да."), "Да.");
    }

    #[test]
    fn other_models_hear_no_tags() {
        assert_eq!(strip("<|emotion:awe|>Вот <|prosody:pause|> так."), "Вот так.");
        assert_eq!(strip("Без тегов,  как есть."), "Без тегов,  как есть.");
    }
}
