import { expect, test } from 'bun:test';
import type { MeetingTasksDto } from '../../src/bindings/MeetingTasksDto';
import { countTasks, filterPromises, setTasksDone, taskKey } from '../../src/lib/promised-tasks';

const task = (text: string, done = false, owner: string | null = null) => ({ text, owner, due: null, done, mark: null });
const library: MeetingTasksDto[] = [
  { id: 'new', title: 'Планёрка', createdAt: '2026-12-20T10:00:00Z', tasks: [task('Прислать отчёт', false, 'Мария'), task('Купить торт', true)] },
  { id: 'old', title: 'Созвон', createdAt: '2026-10-01T10:00:00Z', tasks: [task('Проверить отчет')] },
];
const all = { status: 'open' as const, text: '', since: null, kept: new Set<string>() };

test('filters tasks by status, period, words and the person', () => {
  const texts = (filter: Partial<typeof all> | { status: 'done' } | { since: number }) =>
    filterPromises(library, { ...all, ...filter }).flatMap((meeting) => meeting.tasks.map(({ text }) => text));
  expect(texts({})).toEqual(['Прислать отчёт', 'Проверить отчет']);
  expect(texts({ status: 'done' })).toEqual(['Купить торт']);
  expect(texts({ since: Date.parse('2026-12-01') })).toEqual(['Прислать отчёт']);
  expect(texts({ text: 'отчёт' })).toHaveLength(2);
  expect(texts({ text: 'мария отчет' })).toEqual(['Прислать отчёт']);
});

test('a task just closed stays in the list until the filter changes', () => {
  const closed = setTasksDone(library, 'new', new Set(['Прислать отчёт']), true);
  expect(closed[0].tasks[0]).toMatchObject({ done: true, mark: 'Прислать отчёт' });
  expect(closed[1]).toBe(library[1]);
  expect(countTasks(filterPromises(closed, all))).toBe(1);
  expect(countTasks(filterPromises(closed, { ...all, kept: new Set([taskKey('new', 'Прислать отчёт')]) }))).toBe(2);
});
