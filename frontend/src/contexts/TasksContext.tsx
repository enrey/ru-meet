'use client';

import { createContext, useCallback, useContext, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import { useI18n } from '@/lib/i18n';

export type TaskStatus = 'queued' | 'scheduled' | 'running' | 'paused' | 'failed' | 'done' | 'cancelled';
export interface BackgroundTask {
  id: number;
  kind: 'tts' | 'diarization' | 'summary' | 'import' | 'retranscription' | 'voice-match' | 'recap-transcription' | 'recap-audio';
  meetingId: string | null;
  title: string | null;
  status: TaskStatus;
  error: string | null;
  createdAt: string;
  /** When the task last began to run. */
  startedAt: string | null;
  finishedAt: string | null;
  canRetry: boolean;
  scheduledAt: string | null;
  /** The recap the task works for. */
  recapId: string | null;
  /** Steps done of all, for work that counts them. */
  progress: [number, number] | null;
}
/** English source text of each kind's name; pass it through `t`. */
export const TASK_KIND_LABELS: Record<BackgroundTask['kind'], string> = {
  tts: 'Summary speech',
  diarization: 'Speaker diarization',
  summary: 'Summary generation',
  import: 'Audio import',
  retranscription: 'Retranscription',
  'voice-match': 'Speaker identification by voice library',
  'recap-transcription': 'Transcription for a recap',
  'recap-audio': 'Saving recap audio',
};
interface Snapshot {
  tasks: BackgroundTask[];
  recordingPaused: boolean;
}
interface TasksState extends Snapshot {
  loading: boolean;
  error: string | null;
  refresh: () => Promise<void>;
}
const TasksContext = createContext<TasksState | null>(null);

/** One shared poll for navigation and the queue, with no overlapping requests. */
export function TasksProvider({ children }: { children: React.ReactNode }) {
  const [snapshot, setSnapshot] = useState<Snapshot>({ tasks: [], recordingPaused: false });
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const mounted = useRef(false);
  const inFlight = useRef<Promise<void> | null>(null);
  const refresh = useCallback((): Promise<void> => {
    if (inFlight.current) return inFlight.current;
    const request = invoke<Snapshot>('get_tasks')
      .then(next => { if (mounted.current) { setSnapshot(next); setError(null); } })
      .catch(reason => { if (mounted.current) setError(String(reason)); })
      .finally(() => { inFlight.current = null; if (mounted.current) setLoading(false); });
    inFlight.current = request;
    return request;
  }, []);
  useEffect(() => {
    mounted.current = true;
    void refresh();
    const timer = setInterval(() => { if (!document.hidden) void refresh(); }, 1500);
    const onFocus = () => void refresh();
    window.addEventListener('focus', onFocus);
    return () => { mounted.current = false; clearInterval(timer); window.removeEventListener('focus', onFocus); };
  }, [refresh]);
  return (
    <TasksContext.Provider value={{ ...snapshot, loading, error, refresh }}>
      <RecapAudioNotifier onDone={refresh} />
      {children}
    </TasksContext.Provider>
  );
}

/** Says when a recap's audio is saved, on whatever page is open. */
function RecapAudioNotifier({ onDone }: { onDone: () => Promise<void> }) {
  const { t } = useI18n();
  const translate = useRef(t);
  translate.current = t;
  const done = useRef(onDone);
  done.current = onDone;
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<{ title: string; path: string; error: string | null }>('recap-audio-saved', ({ payload }) => {
      const t = translate.current;
      if (payload.error) {
        toast.error(t('Could not save the audio of «{title}»', { title: payload.title }), { description: t(payload.error) });
      } else {
        toast.success(t('The audio of «{title}» is saved', { title: payload.title }), { description: payload.path });
      }
      void done.current();
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);
  return null;
}

export function useTasks() {
  const context = useContext(TasksContext);
  if (!context) throw new Error('useTasks requires TasksProvider');
  return context;
}
