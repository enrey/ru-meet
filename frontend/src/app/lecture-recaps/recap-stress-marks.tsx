'use client';

import { useLayoutEffect, useRef, useState } from 'react';
import { alignWords, normalizeWord, wordsIn } from '@/lib/spoken-word-highlight';

const ACUTE = '́';
const LETTER = /[\p{L}\p{N}]/u;

/** A spoken word's letters, and which of them carries the stress mark or became «ё». */
interface SpokenWord {
  word: string;
  stress: number | null;
  yo: number[];
}

/** The words of the text the model is given: U+0301 follows the stressed vowel. */
function spokenWords(spoken: string): SpokenWord[] {
  return spoken.split(/\s+/).flatMap((token) => {
    const letters: string[] = [];
    let stress: number | null = null;
    for (const char of token) {
      if (char === ACUTE) {
        if (letters.length) stress = letters.length - 1;
      } else if (LETTER.test(char)) {
        letters.push(char);
      }
    }
    if (!letters.length) return [];
    const yo = letters.flatMap((letter, index) => (letter === 'ё' || letter === 'Ё' ? [index] : []));
    return [{ word: normalizeWord(letters.join('')), stress, yo }];
  });
}

interface Mark {
  left: number;
  top: number;
  glyph: string;
}

/**
 * The stress marks and the restored «ё» of what a block says, drawn over its
 * shown text in pale grey: the text itself stays as written, so copying it and
 * the spoken-word highlight are untouched. Words are matched by spelling, so
 * text read differently (numbers read out) simply gets no marks.
 */
export function RecapStressMarks({ targetId, spoken, shown }: {
  /** The element whose `[data-spoken]` text is the block's. */
  targetId: string;
  /** The block as the model is given it. */
  spoken: string;
  /** The shown text, to place the marks again when it changes. */
  shown: string;
}) {
  const layerRef = useRef<HTMLDivElement>(null);
  const [marks, setMarks] = useState<Mark[]>([]);

  useLayoutEffect(() => {
    const layer = layerRef.current;
    const element = document.getElementById(targetId);
    if (!layer || !element) {
      setMarks([]);
      return;
    }
    const said = spokenWords(spoken);
    const place = () => {
      const origin = layer.getBoundingClientRect();
      const written = wordsIn(element, (node) => Boolean(node.parentElement?.closest('[data-spoken]')));
      const matched = alignWords(said.map((word) => word.word), written.map((word) => normalizeWord(word.text)));
      const next: Mark[] = [];
      matched.forEach((at, index) => {
        if (at < 0) return;
        const { stress, yo } = said[index];
        if (stress === null && !yo.length) return;
        const range = written[at].range();
        const node = range.startContainer;
        if (!(node instanceof Text)) return;
        // Offsets of the word's letters in its text node.
        const letters: number[] = [];
        for (let offset = range.startOffset; offset < range.endOffset; offset += 1) {
          if (LETTER.test(node.data[offset])) letters.push(offset);
        }
        const mark = (letter: number, glyph: string) => {
          const offset = letters[letter];
          if (offset === undefined) return;
          const vowel = document.createRange();
          vowel.setStart(node, offset);
          vowel.setEnd(node, offset + 1);
          const rect = vowel.getBoundingClientRect();
          if (!rect.width) return;
          next.push({ left: rect.left + rect.width / 2 - origin.left, top: rect.top - origin.top, glyph });
        };
        if (stress !== null) mark(stress, 'ˊ');
        // «ё» the reading restores where the text has «е».
        for (const letter of yo) {
          const offset = letters[letter];
          if (offset !== undefined && /[еЕ]/.test(node.data[offset])) mark(letter, '¨');
        }
      });
      setMarks(next);
    };
    place();
    const observer = new ResizeObserver(place);
    observer.observe(element);
    return () => observer.disconnect();
  }, [targetId, spoken, shown]);

  return (
    <div ref={layerRef} aria-hidden className="pointer-events-none absolute inset-0 select-none overflow-hidden">
      {marks.map((mark, index) => (
        <span
          key={index}
          className="absolute -translate-x-1/2 text-[0.8rem] font-normal leading-none text-slate-400/70"
          // The range's top is the line's ascent: the mark sits lower, just over the lowercase letters.
          style={{ left: mark.left, top: mark.top + (mark.glyph === '¨' ? 1 : 3) }}
        >
          {mark.glyph}
        </span>
      ))}
    </div>
  );
}
