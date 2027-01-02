use crate::audio::tts::summary_audio::SpokenWord;

const WINDOW: usize = 12;

struct Written {
    from: usize,
    to: usize,
    key: String,
}

fn key(word: &str) -> String {
    word.chars()
        .flat_map(char::to_lowercase)
        .map(|letter| if letter == 'ё' { 'е' } else { letter })
        .filter(|letter| letter.is_alphanumeric())
        .collect()
}

fn written(text: &str) -> Vec<Written> {
    let mut words: Vec<Written> = Vec::new();
    let mut at = 0;
    let mut token = String::new();
    let mut from = 0;
    for letter in text.chars().chain([' ']) {
        if letter.is_whitespace() {
            let units = |part: &str| part.encode_utf16().count();
            let body = token.trim_start_matches(|c: char| !c.is_alphanumeric());
            let start = from + units(&token) - units(body);
            let body = body.trim_end_matches(|c: char| !c.is_alphanumeric());
            if !body.is_empty() {
                words.push(Written { from: start, to: start + units(body), key: key(body) });
            }
            token.clear();
            at += letter.len_utf16();
            from = at;
        } else {
            token.push(letter);
            at += letter.len_utf16();
        }
    }
    words
}

pub(super) fn timed(text: &str, spoken: &[SpokenWord], offset: f32) -> Vec<(f32, f32, usize, usize)> {
    let written = written(text);
    let round = |seconds: f32| (f64::from(seconds + offset) * 100.0).round() as f32 / 100.0;
    let mut cursor = 0;
    let mut missed = 0;
    let mut timed = Vec::new();
    for word in spoken {
        let wanted = key(&word.text);
        if wanted.is_empty() {
            continue;
        }
        let end = written.len().min(cursor + WINDOW + missed);
        match written[cursor..end].iter().position(|candidate| candidate.key == wanted) {
            Some(ahead) => {
                let found = &written[cursor + ahead];
                timed.push((round(word.start), round(word.end), found.from, found.to));
                cursor += ahead + 1;
                missed = 0;
            }
            None => missed += 1,
        }
    }
    timed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spoken(words: &[&str]) -> Vec<SpokenWord> {
        words
            .iter()
            .enumerate()
            .map(|(index, text)| SpokenWord { text: text.to_string(), start: index as f32, end: index as f32 + 0.5 })
            .collect()
    }

    fn found(text: &str, words: &[&str]) -> Vec<String> {
        let units: Vec<u16> = text.encode_utf16().collect();
        timed(text, &spoken(words), 0.0)
            .into_iter()
            .map(|(_, _, from, to)| String::from_utf16(&units[from..to]).unwrap())
            .collect()
    }

    #[test]
    fn words_are_found_past_stress_marks_punctuation_and_speakers() {
        assert_eq!(
            found("Анна: «Ещё 🎧 раз», — сказала она.", &["еще\u{301}", "раз,", "сказа\u{301}ла", "она."]),
            ["Ещё", "раз", "сказала", "она"]
        );
    }

    #[test]
    fn a_number_read_as_words_only_skips_itself() {
        assert_eq!(
            found("В 1987 году было иначе.", &["в", "тысяча", "девятьсот", "восемьдесят", "седьмом", "году", "было", "иначе"]),
            ["В", "году", "было", "иначе"]
        );
    }

    #[test]
    fn times_are_counted_from_the_start_of_the_file() {
        assert_eq!(timed("Да.", &spoken(&["да"]), 10.25), [(10.25, 10.75, 0, 2)]);
    }
}
