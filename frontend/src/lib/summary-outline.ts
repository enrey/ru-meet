import { speakerDisplayName } from '@/lib/speaker-label';

export type SummarySectionKind = 'gist' | 'tasks' | 'questions' | 'risks' | 'topics';

export interface SummaryTask {
  text: string;
  owner: string | null;
  due: string | null;
  checked: boolean;
}

export interface SummaryTopic {
  id: string;
  title: string;
  markdown: string;
}

export interface SummarySection {
  id: string;
  title: string;
  kind: SummarySectionKind;
  markdown: string;
  tasks: SummaryTask[];
  topics: SummaryTopic[];
}

export interface SummaryOutline {
  intro: string;
  sections: SummarySection[];
}

export interface TaskMark {
  task: string;
  done: boolean;
}

export interface MarkedTask extends SummaryTask {
  done: boolean;
  mark: string | null;
}

const HASH_HEADING = /^(#{1,6})\s+(.+?)\s*#*\s*$/;
const BOLD_HEADING = /^\*\*([^*]+)\*\*:?\s*\\?$/;
const LIST_ITEM = /^(\s*)(?:[-*+]|\d+[.)])\s+(.*)$/;
const CHECKBOX = /^\[([ xX])\]\s*/;
const EMPTY_ANSWER = /^(?:[-*]\s+)?(?:нет|не было|none|n\/a|no)[.!]?$/i;

const KIND_PATTERNS: [SummarySectionKind, RegExp][] = [
  ['gist', /^(?:суть|главное|tl;?dr|key takeaways)(?=\s|$)/i],
  ['tasks', /задач|договор[её]нност|поручени|следующие шаги|action items|next steps|to-?do/i],
  ['questions', /вопрос|open questions/i],
  ['risks', /риск|ограничени|risks|blockers|concerns/i],
];

const DUE_WORD = new RegExp(
  '\\d{1,2}[./:]\\d{1,2}|\\d{1,2}-(?:е|го|му)(?![а-яё])|\\d{4}-\\d{2}'
  + '|(?:^|[^а-яёa-z])(?:сегодня|завтра|послезавтра|понедельник|вторник|сред[ауые]|четверг|пятниц|суббот|воскресень'
  + '|январ|феврал|март|апрел|ма[йея](?![а-яё])|июн|июл|август|сентябр|октябр|ноябр|декабр'
  + '|недел|месяц|квартал|нов(?:ого|ому) год|д(?:ень|ня|ней)(?![а-яё])|час(?:а|ов)?(?![а-яё])|утр[аоу]|вечер|конц[ауе]\\s'
  + '|today|tomorrow|monday|tuesday|wednesday|thursday|friday|saturday|sunday|week|month|quarter|eod|asap)',
  'i',
);
const PERSON = /^\p{Lu}\p{Ll}+(?:[ -](?:\p{Lu}\p{Ll}+|\p{Lu}\.|\d+)){0,2}$/u;
const OWNER_LABEL = /^(?:ответственн(?:ый|ая|ые)|исполнитель|owner|responsible)\s*[:—-]\s*/i;
const DUE_LABEL = /^(?:срок(?:и)?|дедлайн|due(?: date)?|deadline)\s*[:—-]\s*/i;
const UNKNOWN_VALUE = /^(?:[-–—?]*|не\s+(?:назван[аоы]?|назначен[аоы]?|указан[аоы]?|определ[её]н[аоы]?|прозвучал[аои]?)|нет|имя|без срока|n\/a|tbd|none|unknown|not specified|unassigned)$/i;

const NOTHING_NAMED = /^(?=.*(?:^|\s)не\s)(?:(?:ответственн|исполнител|срок|назван|назначен|указан|определ)[а-яё]*|не|и|или|[\s.])+$/i;

function plainText(markdown: string): string {
  return markdown
    .replace(/\\([\\`*_{}[\]()#+\-.!|>~])/g, '$1')
    .replace(/\*\*|__|`/g, '')
    .replace(/<br\s*\/?>/gi, ' ')
    .trim();
}

export function summarySectionKind(title: string): SummarySectionKind {
  return KIND_PATTERNS.find(([, pattern]) => pattern.test(title))?.[0] ?? 'topics';
}

function known(value: string): string | null {
  const text = plainText(value);
  return UNKNOWN_VALUE.test(text) ? null : text;
}

function parseTask(item: string): SummaryTask {
  const checkbox = CHECKBOX.exec(item);
  const text = plainText(checkbox ? item.slice(checkbox[0].length) : item);
  const checked = checkbox ? checkbox[1] !== ' ' : false;
  const trailing = /^(.*\S)\s*\(([^()]+)\)\s*[.;]?$/.exec(text);
  const asIs = { text, owner: null, due: null, checked };
  if (!trailing) return asIs;

  let owner: string | null = null;
  let due: string | null = null;
  let labelled = false;
  const names: string[] = [];
  for (const part of trailing[2].split(/[;,]\s*/).map((value) => value.trim()).filter(Boolean)) {
    if (NOTHING_NAMED.test(part)) {
      labelled = true;
    } else if (OWNER_LABEL.test(part)) {
      labelled = true;
      const name = known(part.replace(OWNER_LABEL, ''));
      if (name) names.push(name);
    } else if (DUE_LABEL.test(part)) {
      labelled = true;
      due = known(part.replace(DUE_LABEL, ''));
    } else if (PERSON.test(part) && !DUE_WORD.test(part)) {
      names.push(part);
    } else if (DUE_WORD.test(part)) {
      due = due ? `${due}, ${part}` : part;
    } else if (!UNKNOWN_VALUE.test(part)) {
      return asIs;
    }
  }
  owner = names.length > 0 ? names.map((name) => speakerDisplayName(name)).join(', ') : null;
  if (!labelled && !owner && !due) return asIs;
  return { text: trailing[1], owner, due, checked };
}

function tableCells(line: string): string[] {
  return line.trim().replace(/^\||\|$/g, '').split(/(?<!\\)\|/).map((cell) => cell.trim());
}

function parseTaskTable(lines: string[]): SummaryTask[] | null {
  if (lines.length < 2 || !lines.every((line) => line.trim().startsWith('|'))) return null;
  if (!tableCells(lines[1]).every((cell) => /^:?-+:?$/.test(cell))) return null;
  const header = tableCells(lines[0]).map(plainText);
  const taskColumn = header.findIndex((name) => /task|action|deliverable|задач|действи|что/i.test(name));
  const ownerColumn = header.findIndex((name) => /owner|responsible|ответствен|исполнител|кто/i.test(name));
  const dueColumn = header.findIndex((name) => /due|deadline|срок|когда/i.test(name));
  const shown = [taskColumn, ownerColumn, dueColumn];
  if (taskColumn < 0 || header.some((_, index) => !shown.includes(index))) return null;
  return lines.slice(2).map((line) => {
    const cells = tableCells(line);
    return {
      text: plainText(cells[taskColumn] ?? ''),
      owner: known(cells[ownerColumn] ?? ''),
      due: known(cells[dueColumn] ?? ''),
      checked: false,
    };
  }).filter((task) => task.text);
}

function topLevelItems(markdown: string): { head: string; rest: string[] }[] | null {
  const items: { head: string; rest: string[] }[] = [];
  let indent: number | null = null;
  for (const line of markdown.split('\n')) {
    const match = LIST_ITEM.exec(line);
    if (match && (indent === null || match[1].length <= indent)) {
      indent = match[1].length;
      items.push({ head: match[2].trim(), rest: [] });
    } else if (items.length === 0) {
      if (line.trim()) return null;
    } else if (line.trim() && !/^\s/.test(line)) {
      return null;
    } else {
      items[items.length - 1].rest.push(line);
    }
  }
  return items.length > 0 ? items : null;
}

function parseTasks(markdown: string): SummaryTask[] {
  const table = parseTaskTable(markdown.split('\n').filter((line) => line.trim()));
  if (table) return table;
  const items = topLevelItems(markdown);
  if (!items || items.some((item) => item.rest.some((line) => line.trim()))) return [];
  return items.map((item) => parseTask(item.head)).filter((task) => task.text);
}

function dedent(lines: string[]): string {
  const filled = lines.filter((line) => line.trim());
  const indent = Math.min(...filled.map((line) => line.length - line.trimStart().length));
  return lines.map((line) => line.slice(Math.min(indent, line.length))).join('\n').trim();
}

function parseTopics(sectionId: string, markdown: string): SummaryTopic[] {
  const items = topLevelItems(markdown);
  if (!items) return [];
  const topics: SummaryTopic[] = [];
  for (const { head, rest } of items) {
    const title = /^\*\*([^*]+)\*\*\s*:?\s*(.*)$/.exec(head);
    if (!title || !rest.some((line) => line.trim())) return [];
    const body = [title[2], dedent(rest)].filter(Boolean).join('\n\n');
    topics.push({ id: `${sectionId}-${topics.length + 1}`, title: plainText(title[1]).replace(/:$/, ''), markdown: body });
  }
  return topics;
}

export function parseSummaryOutline(markdown: string): SummaryOutline {
  const lines = markdown.replace(/\r\n/g, '\n').split('\n');
  const headings: { line: number; level: number; title: string }[] = [];
  let fenced = false;
  lines.forEach((line, index) => {
    if (/^\s*(?:```|~~~)/.test(line)) fenced = !fenced;
    if (fenced) return;
    const hash = HASH_HEADING.exec(line);
    const bold = hash ? null : BOLD_HEADING.exec(line.trimEnd());
    if (hash) headings.push({ line: index, level: hash[1].length, title: plainText(hash[2]).replace(/:$/, '') });
    else if (bold) headings.push({ line: index, level: 0, title: plainText(bold[1]).replace(/:$/, '') });
  });

  const first = headings[0];
  const isTitle = first?.level === 1
    && headings.filter((heading) => heading.level === 1).length === 1
    && headings.length > 1
    && lines.slice(0, first.line).every((line) => !line.trim());
  const candidates = isTitle ? headings.slice(1) : headings;
  const level = candidates[0]?.level === 0
    ? 0
    : Math.min(...candidates.filter((heading) => heading.level > 0).map((heading) => heading.level));
  const starts = candidates.filter((heading) => heading.level === level);

  const introStart = isTitle ? first.line + 1 : 0;
  const intro = lines.slice(introStart, starts[0]?.line ?? lines.length).join('\n').trim();
  const sections = starts.map((heading, index): SummarySection => {
    const id = `summary-section-${index + 1}`;
    const body = lines.slice(heading.line + 1, starts[index + 1]?.line ?? lines.length).join('\n').trim();
    const kind = summarySectionKind(heading.title);
    return {
      id,
      title: heading.title,
      kind,
      markdown: body,
      tasks: kind === 'tasks' ? parseTasks(EMPTY_ANSWER.test(body) ? '' : body) : [],
      topics: kind === 'topics' ? parseTopics(id, body) : [],
    };
  }).filter((section) => section.markdown);
  return { intro, sections };
}

export function isEmptyAnswer(markdown: string): boolean {
  return EMPTY_ANSWER.test(markdown.trim());
}

const CARRY_OVER_SIMILARITY = 0.8;

function words(text: string): Set<string> {
  return new Set((text.toLowerCase().replace(/ё/g, 'е').match(/[\p{L}\p{N}]+/gu) ?? []).map((word) => word.slice(0, 5)));
}

function similarity(left: Set<string>, right: Set<string>): number {
  if (left.size === 0 || right.size === 0) return 0;
  let shared = 0;
  for (const word of left) if (right.has(word)) shared += 1;
  if (shared < Math.min(left.size, right.size)) return 0;
  return (2 * shared) / (left.size + right.size);
}

export function applyTaskMarks(tasks: SummaryTask[], marks: TaskMark[]): { tasks: MarkedTask[]; lost: TaskMark[] } {
  const free = new Set(marks);
  const matched = new Map<SummaryTask, TaskMark>();
  for (const task of tasks) {
    const mark = marks.find((candidate) => free.has(candidate) && candidate.task === task.text);
    if (mark) {
      matched.set(task, mark);
      free.delete(mark);
    }
  }
  const pairs = tasks.filter((task) => !matched.has(task)).flatMap((task) => {
    const taskWords = words(task.text);
    return Array.from(free, (mark) => ({ task, mark, score: similarity(taskWords, words(mark.task)) }));
  }).filter((pair) => pair.score >= CARRY_OVER_SIMILARITY).sort((a, b) => b.score - a.score);
  for (const { task, mark } of pairs) {
    if (matched.has(task) || !free.has(mark)) continue;
    matched.set(task, mark);
    free.delete(mark);
  }
  return {
    tasks: tasks.map((task) => {
      const mark = matched.get(task);
      return { ...task, done: mark?.done ?? task.checked, mark: mark?.task ?? null };
    }),
    lost: Array.from(free).filter((mark) => mark.done),
  };
}

export function tasksClipboardText(tasks: Pick<MarkedTask, 'text' | 'owner' | 'due' | 'done'>[]): string {
  return tasks.map((task) => {
    const facts = [task.owner, task.due].filter(Boolean).join(', ');
    return `- [${task.done ? 'x' : ' '}] ${task.text}${facts ? ` — ${facts}` : ''}`;
  }).join('\n');
}

const WORDS_PER_MINUTE = 180;

export function readingMinutes(markdown: string): number {
  const count = markdown.match(/[\p{L}\p{N}]+/gu)?.length ?? 0;
  return Math.max(1, Math.round(count / WORDS_PER_MINUTE));
}
