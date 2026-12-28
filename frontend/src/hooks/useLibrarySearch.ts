import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import type { LibrarySearchDto } from '@/bindings/LibrarySearchDto';

const SEARCH_DEBOUNCE_MS = 250;

let lastQuery = '';

export function useLibrarySearch() {
  const [query, setQuery] = useState(lastQuery);
  const [found, setFound] = useState<LibrarySearchDto | null>(null);
  const [searching, setSearching] = useState(false);
  const [failed, setFailed] = useState(false);
  const requestRef = useRef(0);
  const trimmed = query.trim();

  useEffect(() => {
    lastQuery = query;
  }, [query]);

  useEffect(() => {
    const request = ++requestRef.current;
    setFailed(false);
    if (!trimmed) {
      setFound(null);
      setSearching(false);
      return;
    }
    setSearching(true);
    const timer = window.setTimeout(() => {
      invoke<LibrarySearchDto>('api_search_library', { query: trimmed })
        .then((result) => { if (request === requestRef.current) setFound(result); })
        .catch((error) => {
          console.error('Library search failed:', error);
          if (request !== requestRef.current) return;
          setFound(null);
          setFailed(true);
        })
        .finally(() => { if (request === requestRef.current) setSearching(false); });
    }, SEARCH_DEBOUNCE_MS);
    return () => {
      window.clearTimeout(timer);
      requestRef.current += 1;
    };
  }, [trimmed]);

  return { query, setQuery, trimmed, found: trimmed ? found : null, searching, failed };
}
