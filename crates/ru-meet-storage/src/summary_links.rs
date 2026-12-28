use std::collections::{HashMap, HashSet};

use crate::search::{each_word, Stems};

const WINDOW_SECONDS: f64 = 45.0;
const MIN_LINE_WORDS: usize = 6;
const MIN_SCORE: f64 = 0.35;
const MIN_SHARED_WORDS: usize = 3;
const KEPT_BY_LATER_START: f64 = 0.9;
const LONG_LINE_SECONDS: f64 = 20.0;
const LINE_PART_SECONDS: f64 = 12.0;

#[derive(Debug, Clone, PartialEq)]
pub struct SummaryLink {
    pub time: f64,
    pub quote: String,
    pub speaker: Option<String>,
    pub score: f64,
}

#[derive(Clone)]
pub struct SpokenLine {
    pub time: f64,
    pub end: f64,
    pub text: String,
    pub speaker: Option<String>,
}

struct Hit {
    line: usize,
    stems: HashSet<usize>,
}

fn stems_of(stems: &Stems, cache: &mut HashMap<String, String>, text: &str) -> HashSet<String> {
    let mut found = HashSet::new();
    each_word(text, |word| {
        if word.chars().count() >= 3 || word.chars().all(|c| c.is_ascii_digit()) {
            let stem = cache
                .entry(word.to_string())
                .or_insert_with(|| stems.of(word));
            found.insert(stem.clone());
        }
    });
    found
}

fn split_long_lines(spoken: &[SpokenLine]) -> Vec<SpokenLine> {
    let mut parts = Vec::with_capacity(spoken.len());
    for line in spoken {
        let duration = line.end - line.time;
        let words: Vec<&str> = line.text.split_whitespace().collect();
        if duration <= LONG_LINE_SECONDS || words.is_empty() {
            parts.push(line.clone());
            continue;
        }
        let size = words
            .len()
            .div_ceil((duration / LINE_PART_SECONDS).ceil() as usize);
        for (index, part) in words.chunks(size).enumerate() {
            let at = |word: usize| line.time + duration * word as f64 / words.len() as f64;
            parts.push(SpokenLine {
                time: at(index * size),
                end: at(index * size + part.len()),
                text: part.join(" "),
                speaker: line.speaker.clone(),
            });
        }
    }
    parts
}

pub fn link_summary(items: &[String], spoken: &[SpokenLine]) -> Vec<Option<SummaryLink>> {
    let spoken = &split_long_lines(spoken);
    let stems = Stems::new();
    let mut cache = HashMap::new();
    let lines: Vec<HashSet<String>> = spoken
        .iter()
        .map(|line| stems_of(&stems, &mut cache, &line.text))
        .collect();
    let mut frequency: HashMap<&str, usize> = HashMap::new();
    for line in &lines {
        for stem in line {
            *frequency.entry(stem).or_default() += 1;
        }
    }
    items
        .iter()
        .map(|item| {
            let wanted: Vec<String> = stems_of(&stems, &mut cache, item).into_iter().collect();
            if wanted.len() < MIN_LINE_WORDS {
                return None;
            }
            let total_lines = lines.len() as f64;
            let weights: Vec<f64> = wanted
                .iter()
                .map(|stem| {
                    let seen = frequency.get(stem.as_str()).copied().unwrap_or(1);
                    (1.0 + total_lines / seen as f64).ln()
                })
                .collect();
            find_place(&wanted, &weights, &lines, spoken)
        })
        .collect()
}

fn find_place(
    wanted: &[String],
    weights: &[f64],
    lines: &[HashSet<String>],
    spoken: &[SpokenLine],
) -> Option<SummaryLink> {
    let hits: Vec<Hit> = lines
        .iter()
        .enumerate()
        .filter_map(|(line, words)| {
            let stems: HashSet<usize> = (0..wanted.len())
                .filter(|index| words.contains(&wanted[*index]))
                .collect();
            (!stems.is_empty()).then_some(Hit { line, stems })
        })
        .collect();
    let time = |hit: &Hit| spoken[hit.line].time;
    let weigh = |stems: &HashSet<usize>| -> f64 {
        let mut order: Vec<usize> = stems.iter().copied().collect();
        order.sort_unstable();
        order.into_iter().map(|index| weights[index]).sum()
    };
    let window = |start: usize, end_time: f64| -> HashSet<usize> {
        hits[start..]
            .iter()
            .take_while(|hit| time(hit) <= end_time)
            .flat_map(|hit| hit.stems.iter().copied())
            .collect()
    };

    let mut best: Option<(usize, f64, usize)> = None;
    for start in 0..hits.len() {
        let shared = window(start, time(&hits[start]) + WINDOW_SECONDS);
        let score = weigh(&shared);
        if best.is_none_or(|(_, top, _)| score >= top) {
            best = Some((start, score, shared.len()));
        }
    }
    let (first, weight, shared) = best?;
    let score = weight / weights.iter().sum::<f64>();
    if score < MIN_SCORE || shared < MIN_SHARED_WORDS {
        return None;
    }

    let end_time = time(&hits[first]) + WINDOW_SECONDS;
    let start = (first..hits.len())
        .take_while(|index| time(&hits[*index]) <= end_time)
        .take_while(|index| weigh(&window(*index, end_time)) >= weight * KEPT_BY_LATER_START)
        .last()
        .unwrap_or(first);
    let line = &spoken[hits[start].line];
    Some(SummaryLink {
        time: line.time,
        quote: line.text.trim().to_string(),
        speaker: line.speaker.clone(),
        score,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spoken(lines: &[(f64, &str)]) -> Vec<SpokenLine> {
        lines
            .iter()
            .map(|(time, text)| SpokenLine {
                time: *time,
                end: *time + 5.0,
                text: text.to_string(),
                speaker: Some("Мария".into()),
            })
            .collect()
    }

    fn meeting() -> Vec<SpokenLine> {
        spoken(&[
            (0.0, "Всем привет, начинаем"),
            (10.0, "Обсудим сначала отпуск и дежурства"),
            (100.0, "Да, хорошо, давайте дальше"),
            (120.0, "Нужно перенести базу данных на новый сервер"),
            (130.0, "И перед переносом сделать резервную копию до пятницы"),
            (300.0, "Сервер мы ещё обсудим потом"),
        ])
    }

    fn link(item: &str) -> Option<SummaryLink> {
        link_summary(&[item.to_string()], &meeting()).remove(0)
    }

    #[test]
    fn a_line_leads_to_the_place_where_it_was_said() {
        let found = link("Перенос базы данных на новый сервер после резервного копирования").unwrap();
        assert_eq!(found.time, 120.0);
        assert_eq!(found.quote, "Нужно перенести базу данных на новый сервер");
        assert_eq!(found.speaker.as_deref(), Some("Мария"));
    }

    #[test]
    fn an_invented_or_too_short_line_has_no_link() {
        assert_eq!(link("Согласовать рекламный бюджет с подрядчиком и юристами"), None);
        assert_eq!(link("Перенос базы данных"), None);
    }

    #[test]
    fn a_place_inside_a_long_line_is_estimated_by_its_words() {
        let filler = "слово ".repeat(150);
        let line = SpokenLine {
            time: 60.0,
            end: 260.0,
            text: format!("{filler}нужно перенести базу данных на новый сервер {filler}"),
            speaker: None,
        };
        let items = ["Перенести базу данных на новый сервер отдела".to_string()];
        let found = link_summary(&items, &[line]).remove(0).unwrap();
        assert!((145.0..=160.0).contains(&found.time), "{}", found.time);
    }

    #[test]
    fn every_item_keeps_its_place_in_the_answer() {
        let items = ["нет".to_string(), "Перенести базу данных на новый сервер, сделать резервную копию".to_string()];
        let links = link_summary(&items, &meeting());
        assert!(links[0].is_none() && links[1].is_some());
        assert_eq!(link_summary(&items, &[]), [None, None]);
    }

    #[tokio::test]
    #[ignore = "reads the database named by RU_MEET_DB"]
    async fn links_on_a_real_library() {
        let pool = crate::testing::read_only_pool(&std::env::var("RU_MEET_DB").unwrap()).await;
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT meeting_id, json_extract(result, '$.markdown') FROM summary_processes
             WHERE json_extract(result, '$.markdown') IS NOT NULL ORDER BY meeting_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        let mut meetings = Vec::new();
        for (id, markdown) in rows {
            let spoken = crate::repositories::transcript::TranscriptsRepository::spoken_lines(&pool, &id).await.unwrap();
            let items: Vec<String> = crate::search::summary_lines(&markdown).into_iter().map(|line| line.text).collect();
            if spoken.len() >= 20 {
                meetings.push((items, spoken));
            }
        }
        let (mut own, mut own_all, mut foreign, mut foreign_all, mut slowest) = (0, 0, 0, 0, 0);
        let mut found = Vec::new();
        for (index, (items, spoken)) in meetings.iter().enumerate() {
            let started = std::time::Instant::now();
            let links = link_summary(items, spoken);
            slowest = slowest.max(started.elapsed().as_millis());
            own_all += items.len();
            own += links.iter().flatten().count();
            let other = &meetings[(index + 7) % meetings.len()].1;
            foreign_all += items.len();
            foreign += link_summary(items, other).iter().flatten().count();
            for (item, link) in items.iter().zip(links) {
                if let Some(link) = link {
                    let said: Vec<&str> = spoken
                        .iter()
                        .filter(|line| line.end >= link.time && line.time <= link.time + WINDOW_SECONDS)
                        .map(|line| line.text.as_str())
                        .collect();
                    found.push((item.clone(), link, said.join(" ")));
                }
            }
        }
        println!("own {own}/{own_all}, foreign {foreign}/{foreign_all}, slowest {slowest} ms");
        for (item, link, said) in found.iter().step_by(found.len() / 24) {
            let short: String = said.chars().take(450).collect();
            println!("\n[{:.2}] {item}\n   >> {:.0} {short}", link.score, link.time);
        }
    }
}
