'use client';

import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react';
import { usePathname, useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { useRecapFolders, type FiledRecap, type RecapStatus } from './useRecapFolders';

export interface RecapListItem {
  id: string;
  title: string;
  createdAt: string;
  audio: { path: string; duration: number } | null;
  sources: string[];
  hasText: boolean;
}

export function recapStatus(recap: RecapListItem): RecapStatus {
  if (recap.audio) return 'voiced';
  return recap.hasText ? 'text' : 'draft';
}

const LIST_PATH = '/lecture-recaps';

type Library = ReturnType<typeof useRecapFolders> & {
  recaps: RecapListItem[] | null;
  error: boolean;
  /** Loads the list again, after a recap was created, renamed or changed. */
  reload: () => void;
  setRecaps: (change: (recaps: RecapListItem[] | null) => RecapListItem[] | null) => void;
};

const RecapsLibraryContext = createContext<Library | null>(null);

export function useRecapsLibrary() {
  const library = useContext(RecapsLibraryContext);
  if (!library) throw new Error('useRecapsLibrary needs RecapsLibraryProvider');
  return library;
}

/**
 * The recaps list with its folders, shared by the list and a recap's page so
 * the folder rail stays beside both; choosing a view on a recap's page goes
 * back to the list.
 */
export function RecapsLibraryProvider({ children }: { children: ReactNode }) {
  const router = useRouter();
  const pathname = usePathname();
  const [recaps, setRecaps] = useState<RecapListItem[] | null>(null);
  const [error, setError] = useState(false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let disposed = false;
    void invoke<RecapListItem[]>('list_recaps').then((result) => {
      if (disposed) return;
      setRecaps(result);
      setError(false);
    }, (reason) => {
      if (disposed) return;
      console.error('Could not load recaps:', reason);
      setError(true);
    });
    return () => { disposed = true; };
  }, [attempt, pathname]);

  const filed = useMemo<FiledRecap[]>(
    () => (recaps ?? []).map((recap) => ({ id: recap.id, title: recap.title, status: recapStatus(recap) })),
    [recaps],
  );
  const onList = pathname.replace(/\/$/, '') === LIST_PATH;
  const onSelect = useCallback(() => {
    if (!onList) router.push(LIST_PATH);
  }, [onList, router]);
  const folders = useRecapFolders(filed, onSelect, !onList);
  const reload = useCallback(() => setAttempt((value) => value + 1), []);

  const library = useMemo(
    () => ({ ...folders, recaps, error, reload, setRecaps }),
    [folders, recaps, error, reload],
  );

  return (
    <RecapsLibraryContext.Provider value={library}>
      <div className="flex h-full bg-slate-50">
        {folders.rail}
        <div className="h-full min-w-0 flex-1">{children}</div>
      </div>
    </RecapsLibraryContext.Provider>
  );
}
