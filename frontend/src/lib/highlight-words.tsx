import type { ReactNode } from 'react';

const WORD = /([\p{L}\p{N}]+)/u;

const fold = (word: string) => word.toLowerCase().replace(/ё/g, 'е');

export function highlightWords(text: string, words: ReadonlySet<string>): ReactNode {
  if (words.size === 0) return text;
  const parts = text.split(WORD);
  if (!parts.some((part, index) => index % 2 === 1 && words.has(fold(part)))) return text;
  return parts.map((part, index) => (
    index % 2 === 1 && words.has(fold(part))
      ? <mark key={index} className="rounded-sm bg-yellow-200 px-0.5 text-inherit">{part}</mark>
      : part
  ));
}
