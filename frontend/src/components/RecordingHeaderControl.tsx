'use client';

import { useRef, useState } from 'react';
import { Loader2, Pause, Play, Square } from 'lucide-react';
import { toast } from 'sonner';
import { RecordingStatus, useRecordingState } from '@/contexts/RecordingStateContext';
import { useAutoRecording } from '@/hooks/useAutoRecording';
import { useRecordingSourceMutes } from '@/hooks/useRecordingSourceMutes';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { recordingService } from '@/services/recordingService';
import { useI18n } from '@/lib/i18n';
import { Switch } from '@/components/ui/switch';
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip';
import { formatRecordingClock } from '@/lib/recordingClock';

export function useRecordingActions() {
  const state = useRecordingState();
  const { handleRecordingToggle } = useSidebar();
  const [pending, setPending] = useState(false);
  const actionRef = useRef(false);
  const { t } = useI18n();
  const finishing = state.isStopping || state.isProcessing || state.isSaving;
  const busy = finishing || state.isStartingRecording;

  const run = async (action: () => Promise<void>) => {
    if (actionRef.current || busy) return;
    actionRef.current = true;
    setPending(true);
    try {
      await action();
    } finally {
      actionRef.current = false;
      setPending(false);
    }
  };

  const stop = () => run(async () => {
    state.setStatus(RecordingStatus.STOPPING);
    try {
      const result = await recordingService.stopRecording();
      if (!result) state.setStatus(RecordingStatus.IDLE);
    } catch (error) {
      state.setStatus(RecordingStatus.ERROR, String(error));
      toast.error(t('Failed to stop recording'), { description: String(error) });
    }
  });

  const togglePause = () => run(async () => {
    try {
      if (state.isPaused) await recordingService.resumeRecording();
      else await recordingService.pauseRecording();
    } catch (error) {
      toast.error(t('Could not change recording state'), { description: String(error) });
    }
  });

  const start = () => {
    if (busy || state.isRecording) return;
    handleRecordingToggle();
  };

  return { state, busy, finishing, recording: state.isRecording && !finishing, pending, start, stop, togglePause };
}

export function useAutoRecordingSummary() {
  const { preferences, saving, error, setEnabled } = useAutoRecording();
  const sourceMutes = useRecordingSourceMutes();
  const { t } = useI18n();
  const enabled = !!(preferences?.autoRecordSupported && preferences.autoRecordMeetings);
  const noSources = sourceMutes?.microphone === true && sourceMutes.system === true;
  const listening = enabled && !noSources;
  const autoSources = !sourceMutes || noSources ? null
    : !sourceMutes.microphone && !sourceMutes.system ? t('will record microphone and system')
    : !sourceMutes.microphone ? t('will record microphone')
    : t('will record system');
  const withSources = (text: string) => autoSources ? `${text} · ${autoSources}` : text;
  const description = error ? t('Could not load automatic recording status')
    : !preferences ? t('Loading...')
    : !preferences.autoRecordSupported ? t('Automatic recording is unavailable on this platform')
    : noSources && enabled ? t('Automatic recording (disabled, no sources)')
    : !listening ? t('Off')
    : preferences.detectionFailed ? t('Cannot detect calls right now')
    : preferences.pausedUntilCallEnds ? t('Paused until the call ends')
    : withSources(preferences.recordAnyApp
      ? (preferences.recordInPerson ? t('Waiting for an app to use the microphone or for speech') : t('Waiting for an app to use the microphone'))
      : (preferences.recordInPerson ? t('Waiting for a call or speech') : t('Waiting for a call')));
  const recordingLabel = !sourceMutes ? t('Recording in progress')
    : noSources ? t('Recording in progress (no sources)')
    : !sourceMutes.microphone && !sourceMutes.system ? t('Recording in progress (microphone + system)')
    : !sourceMutes.microphone ? t('Recording in progress (microphone)')
    : t('Recording in progress (system)');
  return { preferences, saving, enabled, listening, noSources, description, recordingLabel, setEnabled };
}

function ListeningIcon({ listening, noSources }: { listening: boolean; noSources: boolean }) {
  return (
    <svg aria-hidden viewBox="0 0 32 32" className={`h-4 w-4 shrink-0 ${noSources ? 'text-red-500' : listening ? 'text-indigo-700' : 'text-slate-400'}`} fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round">
      <circle cx="16" cy="16" r="2.5" fill="currentColor" stroke="none" />
      <g className={listening ? 'auto-record-echo auto-record-echo-inner' : ''}><path d="M10 11a7 7 0 0 0 0 10M22 11a7 7 0 0 1 0 10" /></g>
      <g className={listening ? 'auto-record-echo auto-record-echo-outer' : ''}><path d="M6 7a13 13 0 0 0 0 18M26 7a13 13 0 0 1 0 18" /></g>
    </svg>
  );
}

/** Recording state in the top bar: auto-record switch when idle, timer with pause/stop while recording. */
export function RecordingHeaderControl() {
  const { t } = useI18n();
  const { state, busy, recording, pending, stop, togglePause } = useRecordingActions();
  const auto = useAutoRecordingSummary();

  if (busy) {
    return (
      <span role="status" className="inline-flex h-9 items-center gap-2 rounded-lg border border-slate-200 bg-white px-3 text-sm font-medium text-slate-700">
        <Loader2 aria-hidden className="h-4 w-4 motion-safe:animate-spin" />
        {state.isStartingRecording ? t('Starting recording...') : state.isSaving ? t('Saving transcript...') : t('Processing recording...')}
      </span>
    );
  }

  if (recording) {
    return (
      <div className={`flex h-9 items-center gap-1 rounded-lg border pl-3 pr-1 ${state.isPaused ? 'border-amber-300 bg-amber-50 text-amber-800' : 'border-red-200 bg-red-50 text-red-700'}`}>
        <span aria-hidden className={`h-2 w-2 shrink-0 rounded-full ${state.isPaused ? 'bg-amber-500' : 'bg-red-500'}`} />
        <span role="status" className="ml-1 text-sm font-semibold tabular-nums" title={state.isPaused ? t('Recording paused') : auto.recordingLabel}>
          {formatRecordingClock(state.activeDuration)}
        </span>
        <button
          type="button"
          onClick={() => void togglePause()}
          disabled={pending}
          aria-label={state.isPaused ? t('Resume recording') : t('Pause recording')}
          title={state.isPaused ? t('Resume recording') : t('Pause recording')}
          className="ml-1 grid h-7 w-7 place-items-center rounded-md transition-colors hover:bg-white/70 disabled:opacity-50"
        >
          {state.isPaused ? <Play className="h-4 w-4" /> : <Pause className="h-4 w-4" />}
        </button>
        <button
          type="button"
          onClick={() => void stop()}
          disabled={pending}
          className="inline-flex h-7 items-center gap-1.5 rounded-md bg-red-600 px-2.5 text-xs font-semibold text-white transition-colors hover:bg-red-700 disabled:opacity-50"
        >
          <Square aria-hidden className="h-3 w-3 fill-current" />
          {t('Stop')}
        </button>
      </div>
    );
  }

  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <label className="flex h-9 cursor-pointer items-center gap-2 rounded-lg border border-slate-200 bg-white px-3">
          <ListeningIcon listening={auto.listening} noSources={auto.noSources} />
          <span className="text-xs font-semibold text-slate-600">{t('Automatic recording')}</span>
          <Switch
            checked={auto.enabled}
            disabled={!auto.preferences?.autoRecordSupported || auto.saving}
            onCheckedChange={auto.setEnabled}
            aria-label={t('Automatic recording')}
          />
        </label>
      </TooltipTrigger>
      <TooltipContent side="bottom" className="max-w-xs">
        <p className="font-semibold">{t('Automatic recording')}</p>
        <p className="opacity-80">{auto.description}</p>
      </TooltipContent>
    </Tooltip>
  );
}
