use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

use crate::repositories::summary_task::SummaryTaskMark;

const CARRY_OVER_SIMILARITY: f64 = 0.8;

#[derive(Debug, Clone, PartialEq)]
pub struct SummaryTask {
    pub text: String,
    pub owner: Option<String>,
    pub due: Option<String>,
    pub checked: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MarkedTask {
    pub text: String,
    pub owner: Option<String>,
    pub due: Option<String>,
    pub done: bool,
    pub mark: Option<String>,
}

macro_rules! pattern {
    ($name:ident, $pattern:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).unwrap());
    };
}

pattern!(HASH_HEADING, r"^(#{1,6})\s+(.+?)\s*#*\s*$");
pattern!(BOLD_HEADING, r"^\*\*([^*]+)\*\*:?\s*\\?$");
pattern!(LIST_ITEM, r"^(\s*)(?:[-*+]|\d+[.)])\s+(.*)$");
pattern!(CHECKBOX, r"^\[([ xX])\]\s*");
pattern!(FENCE, r"^\s*(?:```|~~~)");
pattern!(EMPTY_ANSWER, r"(?i)^(?:[-*]\s+)?(?:нет|не было|none|n/a|no)[.!]?$");
pattern!(GIST, r"(?i)^(?:суть|главное|tl;?dr|key takeaways)(?:\s|$)");
pattern!(TASKS, r"(?i)задач|договор[её]нност|поручени|следующие шаги|action items|next steps|to-?do");
pattern!(DUE_WORD, concat!(
    r"(?i)\d{1,2}[./:]\d{1,2}|\d{1,2}-(?:е|го|му)(?:[^а-яё]|$)|\d{4}-\d{2}",
    r"|(?:^|[^а-яёa-z])(?:сегодня|завтра|послезавтра|понедельник|вторник|сред[ауые]|четверг|пятниц|суббот|воскресень",
    r"|январ|феврал|март|апрел|ма[йея](?:[^а-яё]|$)|июн|июл|август|сентябр|октябр|ноябр|декабр",
    r"|недел|месяц|квартал|нов(?:ого|ому) год|д(?:ень|ня|ней)(?:[^а-яё]|$)|час(?:а|ов)?(?:[^а-яё]|$)|утр[аоу]|вечер|конц[ауе]\s",
    r"|today|tomorrow|monday|tuesday|wednesday|thursday|friday|saturday|sunday|week|month|quarter|eod|asap)",
));
pattern!(PERSON, r"^\p{Lu}\p{Ll}+(?:[ -](?:\p{Lu}\p{Ll}+|\p{Lu}\.|\d+)){0,2}$");
pattern!(OWNER_LABEL, r"(?i)^(?:ответственн(?:ый|ая|ые)|исполнитель|owner|responsible)\s*[:—-]\s*");
pattern!(DUE_LABEL, r"(?i)^(?:срок(?:и)?|дедлайн|due(?: date)?|deadline)\s*[:—-]\s*");
pattern!(UNKNOWN_VALUE, r"(?i)^(?:[-–—?]*|не\s+(?:назван[аоы]?|назначен[аоы]?|указан[аоы]?|определ[её]н[аоы]?|прозвучал[аои]?)|нет|имя|без срока|n/a|tbd|none|unknown|not specified|unassigned)$");
pattern!(NOTHING_NAMED, r"(?i)^(?:(?:ответственн|исполнител|срок|назван|назначен|указан|определ)[а-яё]*|не|и|или|[\s.])+$");
pattern!(HAS_NOT, r"(?i)(?:^|\s)не\s");
pattern!(TRAILING, r"^(.*\S)\s*\(([^()]+)\)\s*[.;]?$");
pattern!(ESCAPED, r"\\([\\`*_{}\[\]()#+\-.!|>~])");
pattern!(BREAK, r"(?i)<br\s*/?>");
pattern!(TABLE_RULE, r"^:?-+:?$");
pattern!(TASK_COLUMN, r"(?i)task|action|deliverable|задач|действи|что");
pattern!(OWNER_COLUMN, r"(?i)owner|responsible|ответствен|исполнител|кто");
pattern!(DUE_COLUMN, r"(?i)due|deadline|срок|когда");

fn plain_text(markdown: &str) -> String {
    let text = ESCAPED.replace_all(markdown, "$1");
    let text = text.replace("**", "").replace("__", "").replace('`', "");
    BREAK.replace_all(&text, " ").trim().to_string()
}

fn known(value: &str) -> Option<String> {
    let text = plain_text(value);
    (!UNKNOWN_VALUE.is_match(&text)).then_some(text)
}

fn parse_task(item: &str) -> SummaryTask {
    let checkbox = CHECKBOX.captures(item);
    let checked = checkbox.as_ref().is_some_and(|found| &found[1] != " ");
    let text = plain_text(checkbox.map_or(item, |found| &item[found[0].len()..]));
    let named = TRAILING
        .captures(&text)
        .and_then(|found| Some((found[1].to_string(), owner_and_due(&found[2])?)));
    match named {
        Some((text, (owner, due))) => SummaryTask { text, owner, due, checked },
        None => SummaryTask { text, owner: None, due: None, checked },
    }
}

fn owner_and_due(facts: &str) -> Option<(Option<String>, Option<String>)> {
    let mut names: Vec<String> = Vec::new();
    let mut due: Option<String> = None;
    let mut labelled = false;
    for part in facts.split([';', ',']).map(str::trim).filter(|part| !part.is_empty()) {
        if HAS_NOT.is_match(part) && NOTHING_NAMED.is_match(part) {
            labelled = true;
        } else if OWNER_LABEL.is_match(part) {
            labelled = true;
            names.extend(known(&OWNER_LABEL.replace(part, "")));
        } else if DUE_LABEL.is_match(part) {
            labelled = true;
            due = known(&DUE_LABEL.replace(part, ""));
        } else if DUE_WORD.is_match(part) {
            due = Some(due.map_or_else(|| part.to_string(), |due| format!("{due}, {part}")));
        } else if PERSON.is_match(part) {
            names.push(part.to_string());
        } else if !UNKNOWN_VALUE.is_match(part) {
            return None;
        }
    }
    let owner = (!names.is_empty()).then(|| names.join(", "));
    (labelled || owner.is_some() || due.is_some()).then_some((owner, due))
}

fn table_cells(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = line.strip_suffix('|').unwrap_or(line);
    let mut cells = vec![String::new()];
    let mut previous = ' ';
    for letter in line.chars() {
        if letter == '|' && previous != '\\' {
            cells.push(String::new());
        } else {
            cells.last_mut().unwrap().push(letter);
        }
        previous = letter;
    }
    cells.iter().map(|cell| cell.trim().to_string()).collect()
}

fn parse_table(lines: &[&str]) -> Option<Vec<SummaryTask>> {
    if lines.len() < 2
        || !lines.iter().all(|line| line.trim().starts_with('|'))
        || !table_cells(lines[1]).iter().all(|cell| TABLE_RULE.is_match(cell))
    {
        return None;
    }
    let header: Vec<String> = table_cells(lines[0]).iter().map(|cell| plain_text(cell)).collect();
    let column = |pattern: &Regex| header.iter().position(|name| pattern.is_match(name));
    let task = column(&TASK_COLUMN)?;
    let (owner, due) = (column(&OWNER_COLUMN), column(&DUE_COLUMN));
    if (0..header.len()).any(|index| index != task && Some(index) != owner && Some(index) != due) {
        return None;
    }
    let tasks = lines[2..].iter().map(|line| {
        let cells = table_cells(line);
        let cell = |index: Option<usize>| index.and_then(|index| cells.get(index)).and_then(|cell| known(cell));
        SummaryTask {
            text: cells.get(task).map(|cell| plain_text(cell)).unwrap_or_default(),
            owner: cell(owner),
            due: cell(due),
            checked: false,
        }
    });
    Some(tasks.filter(|task| !task.text.is_empty()).collect())
}

fn parse_list(lines: &[&str]) -> Vec<SummaryTask> {
    let mut indent = None;
    let mut items = Vec::new();
    for line in lines {
        match LIST_ITEM.captures(line) {
            Some(item) if indent.is_none_or(|indent| item[1].chars().count() <= indent) => {
                indent = Some(item[1].chars().count());
                items.push(parse_task(item[2].trim()));
            }
            _ if line.trim().is_empty() => {}
            _ => return Vec::new(),
        }
    }
    items.retain(|task| !task.text.is_empty());
    items
}

pub fn summary_tasks(markdown: &str) -> Vec<SummaryTask> {
    let markdown = markdown.replace("\r\n", "\n");
    let lines: Vec<&str> = markdown.split('\n').collect();
    let mut fenced = false;
    let mut headings: Vec<(usize, usize, String)> = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if FENCE.is_match(line) {
            fenced = !fenced;
        }
        if fenced {
            continue;
        }
        let title = |text: &str| {
            let text = plain_text(text);
            text.strip_suffix(':').map(str::to_string).unwrap_or(text)
        };
        if let Some(hash) = HASH_HEADING.captures(line) {
            headings.push((index, hash[1].len(), title(&hash[2])));
        } else if let Some(bold) = BOLD_HEADING.captures(line.trim_end()) {
            headings.push((index, 0, title(&bold[1])));
        }
    }
    let titled = headings.len() > 1
        && headings[0].1 == 1
        && headings.iter().filter(|heading| heading.1 == 1).count() == 1
        && lines[..headings[0].0].iter().all(|line| line.trim().is_empty());
    let candidates = &headings[usize::from(titled)..];
    let level = match candidates.first() {
        None => return Vec::new(),
        Some((_, 0, _)) => 0,
        Some(_) => candidates.iter().map(|heading| heading.1).filter(|level| *level > 0).min().unwrap_or(0),
    };
    let starts: Vec<_> = candidates.iter().filter(|heading| heading.1 == level).collect();
    let mut tasks = Vec::new();
    for (index, (line, _, title)) in starts.iter().enumerate() {
        if GIST.is_match(title) || !TASKS.is_match(title) {
            continue;
        }
        let end = starts.get(index + 1).map_or(lines.len(), |next| next.0);
        let body: Vec<&str> = lines[line + 1..end].iter().copied().filter(|line| !line.trim().is_empty()).collect();
        if body.len() == 1 && EMPTY_ANSWER.is_match(body[0].trim()) {
            continue;
        }
        tasks.extend(parse_table(&body).unwrap_or_else(|| parse_list(&body)));
    }
    tasks
}

fn words(text: &str) -> HashSet<String> {
    text.to_lowercase()
        .replace('ё', "е")
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| word.chars().take(5).collect())
        .collect()
}

fn similarity(left: &HashSet<String>, right: &HashSet<String>) -> f64 {
    let shared = left.intersection(right).count();
    if shared == 0 || shared < left.len().min(right.len()) {
        return 0.0;
    }
    2.0 * shared as f64 / (left.len() + right.len()) as f64
}

pub fn apply_marks(tasks: Vec<SummaryTask>, marks: &[SummaryTaskMark]) -> Vec<MarkedTask> {
    let mut free: Vec<bool> = vec![true; marks.len()];
    let mut matched: Vec<Option<usize>> = tasks
        .iter()
        .map(|task| {
            let found = (0..marks.len()).find(|index| free[*index] && marks[*index].task == task.text)?;
            free[found] = false;
            Some(found)
        })
        .collect();
    let mark_words: Vec<_> = marks.iter().map(|mark| words(&mark.task)).collect();
    let mut pairs = Vec::new();
    for (index, task) in tasks.iter().enumerate().filter(|(index, _)| matched[*index].is_none()) {
        let task_words = words(&task.text);
        for mark in (0..marks.len()).filter(|mark| free[*mark]) {
            let score = similarity(&task_words, &mark_words[mark]);
            if score >= CARRY_OVER_SIMILARITY {
                pairs.push((score, index, mark));
            }
        }
    }
    pairs.sort_by(|left, right| right.0.total_cmp(&left.0));
    for (_, task, mark) in pairs {
        if matched[task].is_none() && free[mark] {
            matched[task] = Some(mark);
            free[mark] = false;
        }
    }
    tasks
        .into_iter()
        .zip(matched)
        .map(|(task, mark)| MarkedTask {
            text: task.text,
            owner: task.owner,
            due: task.due,
            done: mark.map_or(task.checked, |mark| marks[mark].done),
            mark: mark.map(|mark| marks[mark].task.clone()),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_same_tasks_as_the_summary_page() {
        let cases: serde_json::Value =
            serde_json::from_str(include_str!("../../../frontend/tests/fixtures/summary-tasks.json")).unwrap();
        for case in cases.as_array().unwrap() {
            let tasks: Vec<_> = summary_tasks(case["markdown"].as_str().unwrap())
                .into_iter()
                .map(|task| serde_json::json!({ "text": task.text, "owner": task.owner, "due": task.due, "checked": task.checked }))
                .collect();
            assert_eq!(serde_json::json!(tasks), case["tasks"], "{}", case["name"]);
        }
    }

    #[test]
    fn marks_follow_a_small_rewording_but_not_another_task() {
        let task = |text: &str, checked| SummaryTask { text: text.into(), owner: None, due: None, checked };
        let mark = |task: &str, done| SummaryTaskMark { task: task.into(), done };
        let marked = apply_marks(
            vec![
                task("Прислать Анне новую смету проекта", false),
                task("Подготовить большой отчёт по продажам для Анны за декабрь", false),
                task("Сделать", true),
                task("Купить торт", true),
            ],
            &[
                mark("Прислать Анне смету проекта", true),
                mark("Подготовить большой отчёт по продажам для Анны за ноябрь", true),
                mark("Сделать", false),
            ],
        );
        assert_eq!(marked.iter().map(|task| task.done).collect::<Vec<_>>(), [true, false, false, true]);
        assert_eq!(marked[0].mark.as_deref(), Some("Прислать Анне смету проекта"));
        assert_eq!(marked[1].mark, None);
    }

    #[tokio::test]
    #[ignore = "reads the database named by RU_MEET_DB"]
    async fn tasks_of_a_real_library() {
        let pool = crate::testing::read_only_pool(&std::env::var("RU_MEET_DB").unwrap()).await;
        let started = std::time::Instant::now();
        let library = crate::repositories::summary_task::SummaryTasksRepository::library(&pool).await.unwrap();
        println!("{} meetings, {} tasks, {:?}", library.len(), library.iter().map(|m| m.tasks.len()).sum::<usize>(), started.elapsed());
        if let Ok(path) = std::env::var("RU_MEET_TASKS_OUT") {
            let rows: Vec<_> = library
                .iter()
                .flat_map(|m| m.tasks.iter().map(|t| serde_json::json!([m.id, t.text, t.owner, t.due, t.done])))
                .collect();
            std::fs::write(path, serde_json::to_vec(&rows).unwrap()).unwrap();
        }
    }
}
