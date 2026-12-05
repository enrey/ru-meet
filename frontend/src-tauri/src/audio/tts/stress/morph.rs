//! Parts of speech by ruMorph (`rumorph`, MIT; its OpenCorpora and Wiktionary
//! dictionary is CC BY-SA 4.0 and ships inside the crate), for stress marks
//! only where a model needs them.

use std::sync::LazyLock;

/// Universal Dependencies parts of speech whose words a model stresses well by
/// itself and that a mark makes it pronounce too distinctly: «кото́рого» comes
/// out as «кОтОрОгО». Adverbs are content words too often to be here.
const FUNCTION_POS: [&str; 7] = ["ADP", "CCONJ", "SCONJ", "PART", "PRON", "DET", "AUX"];

static DICTIONARY: LazyLock<Option<rumorph::Dictionary>> = LazyLock::new(|| {
    let started = std::time::Instant::now();
    match rumorph::Dictionary::bundled() {
        Ok(dictionary) => {
            log::info!("ruMorph dictionary loaded in {:.2}s", started.elapsed().as_secs_f32());
            Some(dictionary)
        }
        Err(error) => {
            log::warn!("Could not load the ruMorph dictionary: {error}");
            None
        }
    }
});

/// For every token of a sentence (words and punctuation, in order), whether it
/// is a function word by its most likely parse in context. Without the
/// dictionary every token counts as a content word, so marks are kept.
pub(crate) fn function_words(tokens: &[String]) -> Vec<bool> {
    let content = || vec![false; tokens.len()];
    let Some(dictionary) = DICTIONARY.as_ref() else {
        return content();
    };
    let sentence = match dictionary.analyze_sentence(tokens) {
        Ok(sentence) => sentence,
        Err(error) => {
            log::warn!("ruMorph could not parse a sentence: {error}");
            return content();
        }
    };
    sentence
        .iter()
        .map(|parses| {
            parses
                .first()
                .and_then(|parse| dictionary.ud_tag(parse.ud))
                .is_some_and(|tag| FUNCTION_POS.contains(&tag.pos()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_string).collect()
    }

    #[test]
    fn pronouns_and_conjunctions_are_function_words_and_nouns_are_not() {
        let words = tokens("Здесь стоит ввести различение , без которого психиатрия не читается .");
        let marked = function_words(&words);
        let function: Vec<&str> = words.iter().zip(&marked).filter(|(_, f)| **f).map(|(w, _)| w.as_str()).collect();
        assert!(function.contains(&"которого") && function.contains(&"без") && function.contains(&"не"), "{function:?}");
        for content in ["стоит", "ввести", "различение", "психиатрия", "читается"] {
            assert!(!function.contains(&content), "{content} in {function:?}");
        }
    }
}
