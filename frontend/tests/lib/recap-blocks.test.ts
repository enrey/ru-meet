import { expect, test } from 'bun:test';
import { applyRecapEdits, parseRecapBlocks, recapBlockShown, recapBlockText } from '../../src/lib/recap-blocks';

test('keeps wrapped lines together and splits prose on blank lines', () => {
  expect(parseRecapBlocks('Первая строка\r\nПродолжение\r\n \r\nВторой абзац')).toMatchObject([
    { kind: 'paragraph', text: 'Первая строка\r\nПродолжение' },
    { kind: 'paragraph', text: 'Второй абзац' },
  ]);
  expect(parseRecapBlocks(' \r\n\t')).toEqual([]);
});

test('recognizes both dialogue markers and reuses each speaker’s voice across blocks', () => {
  expect(parseRecapBlocks('Анна: Начнём.\n\n[Борис] Да.\n\nЗатем участники продолжили.\n\n[анна] Следующий вопрос.')).toMatchObject([
    {
      kind: 'dialogue',
      turns: [
        { speaker: 'Анна', voiceIndex: 0, text: 'Начнём.' },
        { speaker: 'Борис', voiceIndex: 1, text: 'Да.' },
      ],
    },
    { kind: 'paragraph', text: 'Затем участники продолжили.' },
    {
      kind: 'dialogue',
      turns: [{ speaker: 'анна', voiceIndex: 0, text: 'Следующий вопрос.' }],
    },
  ]);
});

test('preserves markdown headings, list entries and links as prose', () => {
  const text = '## Вопросы: тема\n- Пункт: ответ\n[Статья](https://example.org)';
  expect(parseRecapBlocks(text)).toMatchObject([{ kind: 'paragraph', text }]);
});

test('applies out-of-order edits while preserving speaker markers and blank lines', () => {
  const text = 'До\r\n\r\nАнна:  Да.\r\n[Борис] Нет.\r\n\r\nПосле';
  const [before, dialogue] = parseRecapBlocks(text);
  if (before?.kind !== 'paragraph' || dialogue?.kind !== 'dialogue') throw new Error('Unexpected block types');
  const [anna, boris] = dialogue.turns;
  const edited = applyRecapEdits(text, [
    { ...boris, text: '' },
    { ...before, text: 'Вступление' },
    { ...anna, text: 'Начнём снова.' },
  ]);
  expect(edited).toBe('Вступление\r\n\r\nАнна:  Начнём снова.\r\n[Борис] \r\n\r\nПосле');
  expect(parseRecapBlocks(edited)[1]).toMatchObject({
    kind: 'dialogue',
    turns: [
      { speaker: 'Анна', text: 'Начнём снова.' },
      { speaker: 'Борис', text: '' },
    ],
  });
});

test('a shown dialogue names its speakers, a spoken one does not', () => {
  const [dialogue] = parseRecapBlocks('Анна: Начнём.\n[Борис] Да.');
  expect(recapBlockShown(dialogue)).toBe('Анна: Начнём.\nБорис: Да.');
  expect(recapBlockText(dialogue)).toBe('Начнём.\n\nДа.');
});
