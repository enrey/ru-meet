import { VirtualizedTranscriptView } from '@/components/VirtualizedTranscriptView';
import { Copy } from 'lucide-react';
import { useTranscripts } from '@/contexts/TranscriptContext';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import { useMemo } from 'react';
import { useI18n } from '@/lib/i18n';

/**
 * TranscriptPanel Component
 *
 * Live transcript of the current recording with a copy action.
 * Uses TranscriptContext and RecordingStateContext internally.
 */

interface TranscriptPanelProps {
  isProcessingStop: boolean;
  isStopping: boolean;
}

export function TranscriptPanel({
  isProcessingStop,
  isStopping,
}: TranscriptPanelProps) {
  const { transcripts, copyTranscript } = useTranscripts();
  const { isRecording, isPaused } = useRecordingState();
  const { t } = useI18n();

  const segments = useMemo(() =>
    transcripts.map(transcript => ({
      id: transcript.id,
      timestamp: transcript.audio_start_time ?? 0,
      endTime: transcript.audio_end_time,
      text: transcript.text,
      confidence: transcript.confidence,
      speaker: transcript.speaker,
    })),
    [transcripts]
  );

  return (
    <section className="flex min-h-0 min-w-0 flex-1 flex-col bg-white" aria-label={t('Live transcript')}>
      <header className="flex shrink-0 items-center justify-between gap-4 border-b border-slate-200 px-6 py-4">
        <div className="min-w-0">
          <h1 className="text-lg font-semibold text-slate-900">{t('Live transcript')}</h1>
          <p className="text-xs text-slate-500">
            {transcripts.length > 0 ? t('Segments: {count}', { count: transcripts.length }) : t('Text appears here while recording')}
          </p>
        </div>
        {transcripts.length > 0 && (
          <button
            type="button"
            onClick={copyTranscript}
            className="inline-flex h-9 shrink-0 items-center gap-2 rounded-lg border border-slate-200 bg-white px-3 text-sm font-semibold text-slate-800 transition-colors hover:border-slate-400"
          >
            <Copy aria-hidden className="h-4 w-4" />
            {t('Copy')}
          </button>
        )}
      </header>
      <div className="min-h-0 flex-1 pb-16">
        <div className="mx-auto h-full w-full max-w-3xl px-2">
          <VirtualizedTranscriptView
            segments={segments}
            isRecording={isRecording}
            isPaused={isPaused}
            isProcessing={isProcessingStop}
            isStopping={isStopping}
            enableStreaming={isRecording}
            showConfidence={true}
          />
        </div>
      </div>
    </section>
  );
}
