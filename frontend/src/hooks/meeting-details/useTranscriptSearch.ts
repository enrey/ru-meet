'use client';

import { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import type { TranscriptMatchDto } from '@/bindings/TranscriptMatchDto';
import type { TranscriptSearchDto } from '@/bindings/TranscriptSearchDto';

const NO_WORDS: ReadonlySet<string> = new Set();
const SEARCH_DEBOUNCE_MS = 250;

/**
 * Search inside one meeting's transcript. Matches come from the backend (the
 * transcript is paginated, so the loaded window cannot be searched), and
 * stepping through them loads and scrolls to each line via `onJump`.
 */
export function useTranscriptSearch({
  meetingId,
  initialQuery = '',
  initialLine,
  jumpToTranscript,
  onJump,
}: {
  meetingId: string;
  initialQuery?: string;
  initialLine?: string | null;
  jumpToTranscript?: (id: string, offset: number) => Promise<string | null>;
  onJump: (id: string) => void;
}) {
  const [query, setQuery] = useState(initialQuery);
  const [matches, setMatches] = useState<TranscriptMatchDto[]>([]);
  const [words, setWords] = useState(NO_WORDS);
  const [index, setIndex] = useState(0);
  const [searching, setSearching] = useState(false);
  const requestRef = useRef(0);

  const goTo = useCallback(async (match: TranscriptMatchDto | undefined) => {
    if (!match || !jumpToTranscript) return;
    const id = await jumpToTranscript(match.id, match.offset);
    if (id) onJump(id);
  }, [jumpToTranscript, onJump]);

  useEffect(() => {
    setQuery(initialQuery);
  }, [meetingId, initialQuery]);

  useEffect(() => {
    const request = ++requestRef.current;
    const trimmed = query.trim();
    if (!trimmed) {
      setMatches([]);
      setWords(NO_WORDS);
      setIndex(0);
      setSearching(false);
      return;
    }
    setSearching(true);
    const timer = window.setTimeout(() => {
      invoke<TranscriptSearchDto>('api_search_meeting_transcript', { meetingId, query: trimmed })
        .then((found) => {
          if (request !== requestRef.current) return;
          const asked = trimmed === initialQuery.trim() ? found.lines.findIndex((line) => line.id === initialLine) : -1;
          const first = Math.max(0, asked);
          setMatches(found.lines);
          setWords(new Set(found.words));
          setIndex(first);
          void goTo(found.lines[first]);
        })
        .catch((error) => {
          console.error('Transcript search failed:', error);
          if (request === requestRef.current) setMatches([]);
        })
        .finally(() => {
          if (request === requestRef.current) setSearching(false);
        });
    }, SEARCH_DEBOUNCE_MS);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [meetingId, query]);

  const step = useCallback((delta: number) => {
    if (matches.length === 0) return;
    const next = (index + delta + matches.length) % matches.length;
    setIndex(next);
    void goTo(matches[next]);
  }, [matches, index, goTo]);

  return {
    query,
    setQuery,
    words,
    matchCount: matches.length,
    /** 1-based position of the current match, 0 when there is none. */
    position: matches.length ? index + 1 : 0,
    currentId: matches[index]?.id ?? null,
    searching,
    next: () => step(1),
    previous: () => step(-1),
  };
}
