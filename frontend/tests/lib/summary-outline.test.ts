import { describe, expect, test } from 'bun:test';
import {
  applyTaskMarks,
  parseSummaryOutline,
  readingMinutes,
  tasksClipboardText,
  type SummaryTask,
} from '../../src/lib/summary-outline';

const REPORT = `**Суть**

- Запуск перенесли на март
- Нужен новый подрядчик

**Что обсудили**

- **Запуск**
  - Стенд не готов
  - Нужны две недели
- **Бюджет**
  - Осталось 300 тысяч

**Договорённости и задачи**

- Прислать смету (ответственный: Мария; срок: до пятницы)
- Проверить стенд (Иван Петров, 12.01)
- Выбрать хостинг (Jira или GitLab)
- Созвониться с подрядчиком

**Открытые вопросы**

Нет`;

const task = (text: string): SummaryTask => ({ text, owner: null, due: null, checked: false });

describe('summary outline', () => {
  test('splits a generated report into kinds, topics and tasks', () => {
    const { intro, sections } = parseSummaryOutline(REPORT);
    expect(intro).toBe('');
    expect(sections.map((section) => section.kind)).toEqual(['gist', 'topics', 'tasks', 'questions']);
    expect(sections[1].topics.map((topic) => topic.title)).toEqual(['Запуск', 'Бюджет']);
    expect(sections[1].topics[0].markdown).toBe('- Стенд не готов\n- Нужны две недели');
    expect(sections[2].tasks).toEqual([
      { text: 'Прислать смету', owner: 'Мария', due: 'до пятницы', checked: false },
      { text: 'Проверить стенд', owner: 'Иван Петров', due: '12.01', checked: false },
      { text: 'Выбрать хостинг (Jira или GitLab)', owner: null, due: null, checked: false },
      { text: 'Созвониться с подрядчиком', owner: null, due: null, checked: false },
    ]);
  });

  test('never turns a placeholder into an owner or a deadline', () => {
    const { sections } = parseSummaryOutline('## Задачи\n- Проверить логи (ответственный: не назван; срок: не указан)\n- Обновить API (через API)');
    expect(sections[0].tasks).toEqual([task('Проверить логи'), task('Обновить API (через API)')]);
  });

  test('reads the wordings met in real summaries', () => {
    const { sections } = parseSummaryOutline([
      '**Задачи**', '',
      '- Раз (Ответственный и срок не названы.)',
      '- Два (Speaker 2, сегодня).',
      '- Три (27-е число)',
      '- Четыре (Паша; согласовано с Кириллом)',
    ].join('\n'));
    expect(sections[0].tasks).toEqual([
      task('Раз'),
      { text: 'Два', owner: 'Спикер 2', due: 'сегодня', checked: false },
      { text: 'Три', owner: null, due: '27-е число', checked: false },
      task('Четыре (Паша; согласовано с Кириллом)'),
    ]);
  });

  test('reads hash headings with a title, editor lists and check marks', () => {
    const { sections } = parseSummaryOutline('# Планёрка\n\n## Action Items\n\n*   [x] Send the report\n\n*   [ ] Call Anna\n\n## Notes\n\n### Detail\n\ntext');
    expect(sections.map((section) => section.title)).toEqual(['Action Items', 'Notes']);
    expect(sections[0].tasks.map(({ text, checked }) => [text, checked])).toEqual([['Send the report', true], ['Call Anna', false]]);
    expect(sections[1].markdown).toContain('### Detail');
  });

  test('reads a task table and leaves a table with other columns alone', () => {
    const table = (header: string, row: string) => `**Next Steps**\n\n${header}\n${header.replace(/[^|]+/g, ' --- ')}\n${row}`;
    expect(parseSummaryOutline(table('| **Owner** | **Action** | **Due Date** |', '| Anna | Send files | Friday |')).sections[0].tasks)
      .toEqual([{ text: 'Send files', owner: 'Anna', due: 'Friday', checked: false }]);
    expect(parseSummaryOutline(table('| **Task** | **Status** |', '| Send files | late |')).sections[0].tasks).toEqual([]);
  });

  test('keeps text without headings and an answer without tasks readable', () => {
    expect(parseSummaryOutline('Просто текст\n\n- пункт')).toEqual({ intro: 'Просто текст\n\n- пункт', sections: [] });
    expect(parseSummaryOutline('**Задачи**\n\nНет').sections[0]).toMatchObject({ tasks: [], markdown: 'Нет' });
    expect(parseSummaryOutline('**Задачи**\n\n- Сделать\n  - подробность').sections[0].tasks).toEqual([]);
  });
});

test('tasks are read the same way as in Rust', async () => {
  const cases = await Bun.file(new URL('../fixtures/summary-tasks.json', import.meta.url)).json();
  for (const { name, markdown, tasks } of cases) {
    const read = parseSummaryOutline(markdown).sections.flatMap((section) => section.tasks);
    expect([name, read]).toEqual([name, tasks]);
  }
});

describe('task marks', () => {
  test('survive a small rewording and are reported when the task is gone', () => {
    const { tasks, lost } = applyTaskMarks(
      [task('Прислать Анне новую смету проекта'), task('Проверить стенд')],
      [
        { task: 'Прислать Анне смету проекта', done: true },
        { task: 'Купить монитор', done: true },
        { task: 'Удалить черновик', done: false },
      ],
    );
    expect(tasks.map(({ done, mark }) => [done, mark])).toEqual([[true, 'Прислать Анне смету проекта'], [false, null]]);
    expect(lost).toEqual([{ task: 'Купить монитор', done: true }]);
  });

  test('do not move to a similar but different task', () => {
    const mark = { task: 'Подготовить большой отчёт по продажам для Анны за ноябрь', done: true };
    const { tasks, lost } = applyTaskMarks([task('Подготовить большой отчёт по продажам для Анны за декабрь')], [mark]);
    expect(tasks[0].done).toBe(false);
    expect(lost).toEqual([mark]);
  });

  test('override the check mark written in the summary', () => {
    const { tasks } = applyTaskMarks([{ ...task('Сделать'), checked: true }], [{ task: 'Сделать', done: false }]);
    expect(tasks[0].done).toBe(false);
  });

  test('are copied with the owner and the deadline', () => {
    const { tasks } = applyTaskMarks(
      [{ text: 'Смета', owner: 'Мария', due: 'пятница', checked: false }, task('Стенд')],
      [{ task: 'Стенд', done: true }],
    );
    expect(tasksClipboardText(tasks)).toBe('- [ ] Смета — Мария, пятница\n- [x] Стенд');
  });
});

test('reading time is at least a minute', () => {
  expect(readingMinutes('слово')).toBe(1);
  expect(readingMinutes('слово '.repeat(540))).toBe(3);
});
