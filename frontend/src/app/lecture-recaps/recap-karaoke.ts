'use client';

import { useRef } from 'react';
import type { useMeetingPlayer } from '@/contexts/MeetingPlaybackContext';
import {
  alignWords, lastStartingBy, normalizeWord, setSpokenWord, usePlaybackFrames, wordsIn, type TextWord,
} from '@/lib/spoken-word-highlight';

/** A word stays lit this long past its estimated end, then the pause shows as nothing lit. */
const WORD_TAIL_SECONDS = 0.6;

/** The element of block `index` whose `[data-spoken]` text is what the block says. */
export const recapBlockElementId = (index: number) => `recap-block-${index}`;

interface Line {
  key: string;
  words: TextWord[];
  /** For every spoken word, the written word it reads, or -1. */
  written: number[];
}

/**
 * Karaoke over the recap block playing (`index`), as in the transcript: the
 * backend's word times, matched to the shown words by spelling, so markup and
 * words said differently (numbers read out) only skip themselves.
 */
export function useRecapBlockKaraoke(player: ReturnType<typeof useMeetingPlayer>, index: number | null) {
  const lineRef = useRef<Line | null>(null);
  const shownRef = useRef('');

  const clear = () => {
    if (!shownRef.current) return;
    shownRef.current = '';
    setSpokenWord('spoken-word-summary', null);
  };

  usePlaybackFrames(player, index !== null, (time) => {
    if (time === null || index === null || !player) return clear();
    const spoken = player.getSpokenWords();
    const at = lastStartingBy(spoken, time, (word) => word.start);
    if (at < 0) return clear();
    const element = document.getElementById(recapBlockElementId(index));
    if (!element) return clear();

    const text = element.textContent ?? '';
    const key = `${index}:${spoken.length}:${text}`;
    let line = lineRef.current;
    if (!line || line.key !== key) {
      const words = wordsIn(element, (node) => Boolean(node.parentElement?.closest('[data-spoken]')));
      const written = alignWords(spoken.map((word) => normalizeWord(word.text)), words.map((word) => normalizeWord(word.text)));
      line = { key, words, written };
      lineRef.current = line;
    }

    // A word said but not written as such (a number read out) keeps the one before it lit.
    let target = -1;
    for (let k = at; k >= 0 && target < 0; k -= 1) target = line.written[k];
    if (target < 0) return clear();
    const next = spoken[at + 1];
    if (time > spoken[at].end + WORD_TAIL_SECONDS && (!next || time < next.start)) return clear();

    const shown = `${key.length}:${index}:${target}`;
    if (shown === shownRef.current) return;
    shownRef.current = shown;
    setSpokenWord('spoken-word-summary', line.words[target].range());
  });
}
