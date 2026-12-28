import { expect, test } from 'bun:test';
import { renderToStaticMarkup } from 'react-dom/server';
import { highlightWords } from '@/lib/highlight-words';

const marked = (text: string, words: string[]) =>
  [...renderToStaticMarkup(<>{highlightWords(text, new Set(words))}</>).matchAll(/<mark[^>]*>([^<]*)/g)].map((match) => match[1]);

test('marks whole words regardless of case and ё', () => {
  expect(marked('Счёт по БЮДЖЕТУ, а не бюджетный', ['счет', 'бюджету'])).toEqual(['Счёт', 'БЮДЖЕТУ']);
});

test('leaves text without matches as it is', () => {
  expect(highlightWords('Планёрка', new Set(['смета']))).toBe('Планёрка');
  expect(highlightWords('Планёрка', new Set())).toBe('Планёрка');
});
