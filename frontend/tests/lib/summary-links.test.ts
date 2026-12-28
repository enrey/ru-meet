import { expect, test } from 'bun:test';
import { ownItemText, summaryLinkKey, summaryListItems } from '../../src/lib/summary-links';

test('list items are found at every level, without markers and with wrapped lines', () => {
  const markdown = '## Итоги\n\nАбзац\n- **Сервер**: перенести\n  базу\n  1. Второй уровень\n- [x] Готово\n\nПосле списка';
  expect(summaryListItems(markdown)).toEqual(['**Сервер**: перенести базу', 'Второй уровень', 'Готово']);
});

test('an item in the markdown and on the page have the same key', () => {
  const page = { type: 'element', tagName: 'li', children: [
    { type: 'element', tagName: 'strong', children: [{ type: 'text', value: 'Сервер' }] },
    { type: 'text', value: ': перенести\nбазу\n' },
    { type: 'element', tagName: 'ul', children: [{ type: 'text', value: 'вложенный' }] },
  ] };
  expect(summaryLinkKey(ownItemText(page))).toBe(summaryLinkKey('**Сервер**: перенести базу'));
});
