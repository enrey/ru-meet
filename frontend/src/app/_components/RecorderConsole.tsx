'use client';

import { useEffect, useRef, useState } from 'react';
import { Bookmark, Loader2, PanelRightClose, PanelRightOpen, Pause, Play, Square } from 'lucide-react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { LiveAudioStatus } from '@/components/LiveAudioStatus';
import { RealtimeTranscriptionSwitch } from '@/components/RealtimeTranscriptionSwitch';
import { PermissionWarning } from '@/components/PermissionWarning';
import { useAutoRecordingSummary, useRecordingActions } from '@/components/RecordingHeaderControl';
import { useConfig } from '@/contexts/ConfigContext';
import { useTranscriptionModelLoading } from '@/hooks/useTranscriptionModelLoading';
import { usePermissionCheck } from '@/hooks/usePermissionCheck';
import { useIsLinux } from '@/hooks/usePlatform';
import { formatRecordingClock } from '@/lib/recordingClock';
import { useI18n } from '@/lib/i18n';
import { enterCompactWindow, exitCompactWindow, useCompactWindow } from '@/lib/compactWindow';
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip';

const secondaryButton = 'inline-flex h-11 items-center justify-center gap-2 rounded-lg border border-slate-200 bg-white px-3 text-sm font-semibold text-slate-800 transition-colors hover:border-slate-400 disabled:opacity-50';

/** Left pane of the recorder: state, timer, transport, capture sources and recording mode. */
export function RecorderConsole({ processing }: { processing: boolean }) {
  const { t } = useI18n();
  const { selectedDevices } = useConfig();
  const { state, busy, recording, pending, start, stop, togglePause } = useRecordingActions();
  const auto = useAutoRecordingSummary();
  const modelLoading = useTranscriptionModelLoading(recording);
  const { checkPermissions, isChecking, hasSystemAudio, hasMicrophone } = usePermissionCheck();
  const isLinux = useIsLinux();
  const compact = useCompactWindow();

  const toggleCompact = async () => {
    try {
      if (compact) await exitCompactWindow();
      else await enterCompactWindow();
    } catch (error) {
      toast.error(t('Could not resize the window'), { description: String(error) });
    }
  };

  const status = busy
    ? { label: state.isStartingRecording ? t('Starting recording...') : state.isSaving ? t('Saving transcript...') : t('Processing recording...'), tone: 'border-slate-200 bg-white text-slate-700', dot: null }
    : recording
      ? state.isPaused
        ? { label: t('Recording paused'), tone: 'border-amber-300 bg-amber-50 text-amber-800', dot: 'bg-amber-500' }
        : { label: auto.recordingLabel, tone: 'border-red-200 bg-red-50 text-red-700', dot: 'bg-red-500' }
      : { label: t('Ready to record'), tone: 'border-slate-200 bg-white text-slate-600', dot: 'bg-slate-400' };

  const [markCount, setMarkCount] = useState(0);
  const [markFlash, setMarkFlash] = useState<{ id: number; time: number } | null>(null);
  const flashTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    setMarkCount(0);
    if (!recording) return;
    invoke<number[]>('get_recording_marks').then((marks) => setMarkCount(marks.length)).catch(console.error);
  }, [recording]);

  useEffect(() => () => {
    if (flashTimer.current) clearTimeout(flashTimer.current);
  }, []);

  const addMark = async () => {
    try {
      const time = await invoke<number>('add_recording_mark');
      setMarkCount((count) => count + 1);
      setMarkFlash({ id: Date.now(), time });
      if (flashTimer.current) clearTimeout(flashTimer.current);
      flashTimer.current = setTimeout(() => setMarkFlash(null), 2600);
    } catch (error) {
      toast.error(t('Could not set a mark'), { description: String(error) });
    }
  };

  const addMarkRef = useRef(addMark);
  addMarkRef.current = addMark;
  useEffect(() => {
    if (!recording) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.code !== 'KeyM' || event.repeat || event.ctrlKey || event.altKey || event.metaKey) return;
      const target = event.target as HTMLElement | null;
      if (target?.closest('input, textarea, select, [contenteditable="true"]')) return;
      event.preventDefault();
      void addMarkRef.current();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [recording]);

  return (
    <aside className={`custom-scrollbar flex shrink-0 flex-col gap-6 overflow-y-auto bg-slate-50 p-6 ${compact ? 'w-full' : 'w-[380px] border-r border-slate-200'}`}>
      <div className="space-y-3">
        <div className="flex items-center justify-between gap-3">
        <span role="status" className={`inline-flex max-w-full items-center gap-2 rounded-full border px-3 py-1 text-xs font-semibold ${status.tone}`}>
          {status.dot ? <span aria-hidden className={`h-2 w-2 shrink-0 rounded-full ${status.dot}`} /> : <Loader2 aria-hidden className="h-3 w-3 shrink-0 motion-safe:animate-spin" />}
          <span className="truncate">{status.label}</span>
        </span>
          <Tooltip>
            <TooltipTrigger asChild>
              <button
                type="button"
                onClick={() => void toggleCompact()}
                aria-label={compact ? t('Expand window') : t('Compact recorder')}
                aria-pressed={compact}
                className="grid h-8 w-8 shrink-0 place-items-center rounded-lg border border-slate-200 bg-white text-slate-600 transition-colors hover:border-slate-400 hover:text-slate-900 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
              >
                {compact ? <PanelRightOpen aria-hidden className="h-4 w-4" /> : <PanelRightClose aria-hidden className="h-4 w-4" />}
              </button>
            </TooltipTrigger>
            <TooltipContent side="bottom">{compact ? t('Expand window') : t('Compact recorder')}</TooltipContent>
          </Tooltip>
        </div>
        <p className="text-5xl font-semibold leading-none tracking-tight tabular-nums text-slate-900 dark:text-indigo-600">
          {formatRecordingClock(recording || busy ? state.activeDuration : 0)}
        </p>
        {!recording && !busy && (
          <p className="text-sm text-slate-500">
            {t('Automatic recording')}: {auto.description}
          </p>
        )}
        {modelLoading && (
          <p role="status" className="flex items-center gap-2 text-sm text-slate-600">
            <Loader2 aria-hidden className="h-4 w-4 shrink-0 motion-safe:animate-spin" />
            {t('Loading speech recognition model… audio is already being recorded')}
          </p>
        )}
      </div>

      {recording ? (
        <div className="relative grid grid-cols-3 gap-2">
          {markFlash && (
            <span
              key={markFlash.id}
              role="status"
              className="mark-flash pointer-events-none absolute -top-9 right-0 inline-flex items-center gap-1.5 whitespace-nowrap rounded-full border border-indigo-600 bg-indigo-50 px-3 py-1 text-xs font-semibold text-slate-900 dark:text-indigo-600"
            >
              <Bookmark aria-hidden className="h-3.5 w-3.5 fill-current" />
              {t('Mark set')} · <span className="tabular-nums">{formatRecordingClock(markFlash.time)}</span>
            </span>
          )}
          <button type="button" onClick={() => void stop()} disabled={pending} className="inline-flex h-11 items-center justify-center gap-2 rounded-lg bg-red-600 px-3 text-sm font-semibold text-white transition-colors hover:bg-red-700 disabled:opacity-50">
            <Square aria-hidden className="h-3.5 w-3.5 fill-current" />
            {t('Stop')}
          </button>
          <button type="button" onClick={() => void togglePause()} disabled={pending} className={secondaryButton}>
            {state.isPaused ? <Play aria-hidden className="h-4 w-4" /> : <Pause aria-hidden className="h-4 w-4" />}
            {state.isPaused ? t('Resume') : t('Pause')}
          </button>
          <button type="button" onClick={() => void addMark()} className={secondaryButton} title={t('Mark this moment (M)')}>
            <kbd aria-hidden className="grid h-5 min-w-5 place-items-center rounded border border-slate-300 bg-slate-100 px-1 font-sans text-[11px] font-bold leading-none text-slate-700">M</kbd>
            {t('Mark')}
            {markCount > 0 && <span className="text-xs font-medium tabular-nums text-slate-500">{markCount}</span>}
          </button>
        </div>
      ) : (
        <button
          type="button"
          onClick={start}
          disabled={busy}
          className="inline-flex h-12 shrink-0 items-center justify-center gap-2.5 rounded-lg border border-indigo-600 bg-indigo-600 px-4 text-base font-semibold text-on-accent transition-colors hover:bg-indigo-700 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 focus-visible:ring-offset-2 disabled:opacity-50"
        >
          {busy ? <Loader2 aria-hidden className="h-4 w-4 motion-safe:animate-spin" /> : <span aria-hidden className="h-3 w-3 rounded-full bg-red-600" />}
          {t('Start Recording')}
        </button>
      )}

      {!recording && !busy && !isChecking && !isLinux && (
        <PermissionWarning
          hasMicrophone={hasMicrophone}
          hasSystemAudio={hasSystemAudio}
          onRecheck={checkPermissions}
          isRechecking={isChecking}
        />
      )}

      <LiveAudioStatus
        recording={recording}
        alwaysVisible
        disabled={state.isStartingRecording || state.isStopping || processing || state.isSaving}
        devices={selectedDevices}
      />

      <RealtimeTranscriptionSwitch />
    </aside>
  );
}
