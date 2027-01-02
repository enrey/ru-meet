"use client";

import { MeetingSummary, Summary } from '@/types';
import { BlockNoteSummaryView, BlockNoteSummaryViewRef } from '@/components/AISummary/BlockNoteSummaryView';
import { EmptyStateSummary } from '@/components/EmptyStateSummary';
import { ModelConfig } from '@/components/ModelSettingsModal';
import { RefObject, useEffect, useRef, useState } from 'react';
import { Check, Loader2 } from 'lucide-react';
import { toast } from 'sonner';
import { Button } from '@/components/ui/button';
import { useMeetingSpeakers } from '@/contexts/MeetingSpeakersContext';
import { namedSpeakers } from '@/lib/clipboard-text';
import { SummaryReader } from './SummaryReader';
import { type SummaryOutlineState } from '@/hooks/meeting-details/useSummaryOutline';
import type { ShowMoment } from './SummaryReader/MomentLink';
import { useSummaryProgress } from '@/hooks/meeting-details/useSummaryProgress';
import { hasVisibleSummaryContent } from '@/lib/summary-content';
import { getIntlLocale, useI18n } from '@/lib/i18n';

type SummaryStatus = 'idle' | 'processing' | 'summarizing' | 'regenerating' | 'completed' | 'error';

interface SummaryPanelProps {
  meeting: {
    id: string;
    title: string;
    created_at: string;
  };
  meetingTitle: string;
  summaryRef: RefObject<BlockNoteSummaryViewRef | null>;
  aiSummary: MeetingSummary | null;
  outline: SummaryOutlineState;
  summaryStatus: SummaryStatus;
  modelConfig: ModelConfig;
  onGenerateSummary: (customPrompt: string) => Promise<void>;
  customPrompt: string;
  onPromptChange: (value: string) => void;
  onSaveSummary: (summary: MeetingSummary) => Promise<void>;
  onShowMoment: ShowMoment;
  onCopySummary: () => Promise<void>;
  onSummaryChange: (summary: Summary) => void;
  onDirtyChange: (isDirty: boolean) => void;
  summaryError: string | null;
  onRegenerateSummary: () => Promise<void>;
  getSummaryStatusMessage: (status: SummaryStatus) => string;
}

/** The summary pane; its actions live in the meeting's single action bar. */
export function SummaryPanel({
  meeting,
  meetingTitle,
  summaryRef,
  aiSummary,
  outline,
  summaryStatus,
  modelConfig,
  onGenerateSummary,
  customPrompt,
  onPromptChange,
  onSaveSummary,
  onShowMoment,
  onCopySummary,
  onSummaryChange,
  onDirtyChange,
  summaryError,
  onRegenerateSummary,
  getSummaryStatusMessage,
}: SummaryPanelProps) {
  const { t, locale } = useI18n();
  const isSummaryLoading = summaryStatus === 'processing' || summaryStatus === 'summarizing' || summaryStatus === 'regenerating';
  const hasSummary = hasVisibleSummaryContent(aiSummary);
  const summaryProgress = useSummaryProgress(isSummaryLoading);
  const speakers = useMeetingSpeakers();
  const [isEditing, setIsEditing] = useState(false);
  const [isFinishing, setIsFinishing] = useState(false);
  const savedSummaryRef = useRef<MeetingSummary | null>(null);
  const markdown = typeof aiSummary?.markdown === 'string' && aiSummary.markdown.trim() ? aiSummary.markdown : null;

  useEffect(() => {
    if (isSummaryLoading) {
      setIsEditing(false);
      savedSummaryRef.current = null;
      onDirtyChange(false);
    }
  }, [isSummaryLoading, onDirtyChange]);

  const saveSummary = async (summary: MeetingSummary) => {
    await onSaveSummary(summary);
    savedSummaryRef.current = summary;
  };

  const finishEditing = async () => {
    setIsFinishing(true);
    try {
      await summaryRef.current?.saveSummary();
      if (savedSummaryRef.current) onSummaryChange(savedSummaryRef.current as Summary);
      savedSummaryRef.current = null;
      onDirtyChange(false);
      setIsEditing(false);
    } catch (error) {
      toast.error(t('Failed to save changes'), { description: String(error) });
    } finally {
      setIsFinishing(false);
    }
  };

  return (
    <div className="flex-1 min-w-0 flex flex-col bg-white overflow-hidden h-full w-full @container">
      {isSummaryLoading ? (
        <div className="flex items-center justify-center flex-1">
          <div className="text-center">
            <div className="inline-block animate-spin rounded-full h-12 w-12 border-t-2 border-b-2 border-indigo-500 mb-4"></div>
            <p className="text-slate-600">{t('Generating AI Summary...')}</p>
            {summaryProgress ? (
              <p className="text-sm text-slate-500 mt-2 tabular-nums">
                {t('{count} tokens generated', { count: summaryProgress.generatedTokens.toLocaleString(getIntlLocale(locale)) })}
                {' · '}
                {t('{rate} tok/s', { rate: summaryProgress.tokensPerSec.toFixed(1) })}
                {' · '}
                {t('prompt {count}', { count: summaryProgress.promptTokens.toLocaleString(getIntlLocale(locale)) })}
              </p>
            ) : (
              <p className="text-sm text-slate-500 mt-2">{t('Reading the transcript…')}</p>
            )}
          </div>
        </div>
      ) : !hasSummary ? (
        <EmptyStateSummary
          onGenerate={() => onGenerateSummary(customPrompt)}
          customPrompt={customPrompt}
          onPromptChange={onPromptChange}
          hasModel={modelConfig.provider !== null && modelConfig.model !== null}
          isGenerating={isSummaryLoading}
          error={summaryError}
        />
      ) : (
        <div className="flex-1 overflow-y-auto overflow-x-auto min-h-0">
          <div className="w-full px-8 py-6">
            {markdown && !isEditing ? (
              <SummaryReader
                meetingId={meeting.id}
                title={meetingTitle}
                createdAt={meeting.created_at}
                participants={namedSpeakers(speakers?.speakers ?? [])}
                markdown={markdown}
                outline={outline}
                onCopy={onCopySummary}
                onEdit={() => setIsEditing(true)}
                onShowMoment={onShowMoment}
              />
            ) : (
              <>
                {markdown && (
                  <div className="mb-3 flex justify-end">
                    <Button
                      size="sm"
                      className="bg-indigo-600 text-on-accent hover:bg-indigo-700"
                      disabled={isFinishing}
                      onClick={() => void finishEditing()}
                    >
                      {isFinishing ? <Loader2 className="animate-spin" /> : <Check />}
                      {t('Finish editing')}
                    </Button>
                  </div>
                )}
                <BlockNoteSummaryView
                  ref={summaryRef}
                  summaryData={aiSummary}
                  onSave={saveSummary}
                  onSummaryChange={onSummaryChange}
                  onDirtyChange={onDirtyChange}
                  status={summaryStatus}
                  error={summaryError}
                  onRegenerateSummary={onRegenerateSummary}
                  meeting={{
                    id: meeting.id,
                    title: meetingTitle,
                    created_at: meeting.created_at
                  }}
                />
              </>
            )}
          </div>
          {summaryStatus !== 'idle' && (
            <div className={`mt-4 p-4 rounded-lg ${summaryStatus === 'error' ? 'bg-red-100 text-red-700' :
              summaryStatus === 'completed' ? 'bg-green-100 text-green-700' :
                'bg-indigo-100 text-indigo-700'
              }`}>
              <p className="text-sm font-medium">{getSummaryStatusMessage(summaryStatus)}</p>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
