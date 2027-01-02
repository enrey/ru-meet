"use client";
import { useState, useEffect, useRef, useCallback } from 'react';
import { motion } from 'framer-motion';
import { MeetingSummary, SummaryProcessResponse } from '@/types';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { useMeetingFavorite } from '@/hooks/useMeetingFavorite';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { translate } from '@/lib/i18n';
import { MeetingTranscript, type TranscriptScrollTarget } from '@/components/MeetingDetails/MeetingTranscript';
import { SpeakersRail } from '@/components/MeetingDetails/SpeakersRail';
import { MeetingPlayerBar } from '@/components/MeetingDetails/MeetingPlayerBar';
import { MeetingRecapAction } from '@/components/MeetingDetails/MeetingRecapAction';
import { PlaybackSourceNotice } from '@/components/MeetingDetails/PlaybackSourceNotice';
import { MeetingHeader, MeetingTabs, type MeetingDetailsTab, type MeetingSummaryState } from '@/components/MeetingDetails/MeetingHeader';
import { MeetingPlaybackProvider, useMeetingPlayer } from '@/contexts/MeetingPlaybackContext';
import { hasVisibleSummaryContent } from '@/lib/summary-content';
import { MeetingActionBar } from '@/components/MeetingDetails/MeetingActionBar';
import { MeetingSpeakersProvider } from '@/contexts/MeetingSpeakersContext';
import { TranscriptSearchBar } from '@/components/MeetingDetails/TranscriptSearchBar';
import { useTranscriptSearch } from '@/hooks/meeting-details/useTranscriptSearch';
import { MeetingPromises } from '@/components/MeetingDetails/MeetingPromises';
import { useSummaryOutline } from '@/hooks/meeting-details/useSummaryOutline';
import { SummaryPanel } from '@/components/MeetingDetails/SummaryPanel';
import { ModelConfig } from '@/components/ModelSettingsModal';

import { useMeetingData } from '@/hooks/meeting-details/useMeetingData';
import { useSummaryGeneration } from '@/hooks/meeting-details/useSummaryGeneration';
import { useTemplates } from '@/hooks/meeting-details/useTemplates';
import { useCopyOperations } from '@/hooks/meeting-details/useCopyOperations';
import { useMeetingOperations } from '@/hooks/meeting-details/useMeetingOperations';
import { useConfig } from '@/contexts/ConfigContext';
import { useProcessRecording } from '@/hooks/meeting-details/useProcessRecording';
import { SummaryTabAction } from '@/components/MeetingDetails/SummaryTabAction';
import { countManualSummary } from '@/lib/autoSummaryNudge';

export default function PageContent({
  meeting,
  summaryData,
  initialSummary,
  shouldAutoGenerate = false,
  onAutoGenerateComplete,
  onMeetingUpdated,
  onRefetchTranscripts,
  segments,
  hasMore,
  isLoadingMore,
  isLoadingPrevious,
  hasPrevious,
  totalCount,
  loadedCount,
  onLoadMore,
  onLoadPrevious,
  onJumpToSpeakerTime,
  onJumpToTranscript,
  initialSearchQuery = '',
  initialSearchLine,
  initialTab = 'transcript',
  initialTime,
  onSpeakerRenamed,
}: {
  meeting: any;
  summaryData: MeetingSummary | null;
  initialSummary: SummaryProcessResponse | null;
  shouldAutoGenerate?: boolean;
  onAutoGenerateComplete?: () => void;
  onMeetingUpdated?: () => Promise<void>;
  onRefetchTranscripts?: () => Promise<void>;
  segments?: any[];
  hasMore?: boolean;
  isLoadingMore?: boolean;
  isLoadingPrevious?: boolean;
  hasPrevious?: boolean;
  totalCount?: number;
  loadedCount?: number;
  onLoadMore?: () => void;
  onLoadPrevious?: () => void;
  onJumpToSpeakerTime?: (speaker: string, time: number) => Promise<string | null>;
  onJumpToTranscript?: (id: string, offset: number) => Promise<string | null>;
  /** Transcript search to open with, e.g. coming from the library search. */
  initialSearchQuery?: string;
  initialSearchLine?: string | null;
  initialTab?: MeetingDetailsTab;
  initialTime?: number;
  onSpeakerRenamed?: (oldName: string, newName: string) => void;
}) {
  console.log('📄 PAGE CONTENT: Initializing with data:', {
    meetingId: meeting.id,
    summaryDataKeys: summaryData ? Object.keys(summaryData) : null,
    transcriptsCount: meeting.transcripts?.length
  });

  const [customPrompt, setCustomPrompt] = useState<string>('');
  const isRecording = false;
  const [activeTab, setActiveTab] = useState<MeetingDetailsTab>(initialTab);
  const [transcriptJump, setTranscriptJump] = useState<TranscriptScrollTarget | null>(null);

  const autoGenerationStartedMeetingIdRef = useRef<string | null>(null);

  const { serverAddress } = useSidebar();

  const { modelConfig, setModelConfig, isModelConfigLoading, isAutoSummary, toggleIsAutoSummary } = useConfig();

  const meetingData = useMeetingData({ meeting, summaryData, onMeetingUpdated });
  const summaryMarkdown = meetingData.aiSummary?.markdown;
  const summaryOutline = useSummaryOutline(meeting.id, typeof summaryMarkdown === 'string' ? summaryMarkdown : '');
  const templates = useTemplates();

  const searchInputRef = useRef<HTMLInputElement>(null);
  const showTranscriptLine = useCallback((id: string) => {
    setActiveTab('transcript');
    setTranscriptJump((current) => ({ id, request: (current?.request ?? 0) + 1 }));
  }, []);

  const revealTime = useCallback(async (time: number, speaker?: string, quiet = true) => {
    const loaded = segments ?? [];
    const last = loaded[loaded.length - 1];
    if (last && loaded[0].timestamp <= time && (!hasMore || time <= (last.endTime ?? last.timestamp))) {
      let id = loaded[0].id;
      for (const segment of loaded) {
        if (segment.timestamp > time) break;
        id = segment.id;
      }
      setTranscriptJump((current) => ({ id, request: (current?.request ?? 0) + 1, quiet }));
      return;
    }
    if (speaker === undefined || !onJumpToSpeakerTime) return;
    try {
      const id = await onJumpToSpeakerTime(speaker, time);
      if (id) {
        setTranscriptJump((current) => ({ id, request: (current?.request ?? 0) + 1, quiet }));
      } else {
        toast.info(translate('No transcript phrase was found at this time'));
      }
    } catch (error) {
      toast.error(translate('Could not jump to transcript'), { description: String(error) });
    }
  }, [segments, hasMore, onJumpToSpeakerTime]);
  const showMoment = useCallback((time: number, speaker: string | null) => {
    setActiveTab('transcript');
    void revealTime(time, speaker ?? '', false);
  }, [revealTime]);
  const openedAtTime = useRef(false);
  useEffect(() => {
    if (openedAtTime.current || initialTime === undefined || !Number.isFinite(initialTime)) return;
    openedAtTime.current = true;
    showMoment(initialTime, null);
  }, [initialTime, showMoment]);
  const transcriptSearch = useTranscriptSearch({
    meetingId: meeting.id,
    initialQuery: initialSearchQuery,
    initialLine: initialSearchLine,
    jumpToTranscript: onJumpToTranscript,
    onJump: showTranscriptLine,
  });

  useEffect(() => {
    invoke('recording_folders_mark_seen', { meetingId: meeting.id }).catch(console.error);
  }, [meeting.id]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'f') {
        event.preventDefault();
        setActiveTab('transcript');
        window.setTimeout(() => {
          searchInputRef.current?.focus();
          searchInputRef.current?.select();
        }, 0);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [meeting.id]);

  const [modelSettingsOpen, setModelSettingsOpen] = useState(false);
  const handleOpenModelSettings = () => setModelSettingsOpen(true);

  const handleSaveModelConfig = async (config?: ModelConfig) => {
    if (!config) return;
    try {
      await invoke('api_save_model_config', {
        provider: config.provider,
        model: config.model,
        whisperModel: config.whisperModel,
        apiKey: config.apiKey ?? null,
        ollamaEndpoint: config.ollamaEndpoint ?? null,
      });

      const { emit } = await import('@tauri-apps/api/event');
      await emit('model-config-updated', config);

      toast.success(translate('Model settings saved successfully'));
    } catch (error) {
      console.error('Failed to save model config:', error);
      toast.error(translate('Failed to save model settings'));
    }
  };

  const summaryGeneration = useSummaryGeneration({
    initialSummary,
    meeting,
    transcripts: meetingData.transcripts,
    modelConfig: modelConfig,
    isModelConfigLoading,
    selectedTemplate: templates.selectedTemplate,
    onMeetingUpdated,
    updateMeetingTitle: meetingData.updateMeetingTitle,
    setAiSummary: meetingData.setAiSummary,
    onOpenModelSettings: handleOpenModelSettings,
  });

  const copyOperations = useCopyOperations({
    meeting,
    transcripts: meetingData.transcripts,
    meetingTitle: meetingData.meetingTitle,
    aiSummary: meetingData.aiSummary,
    blockNoteSummaryRef: meetingData.blockNoteSummaryRef,
  });

  const meetingOperations = useMeetingOperations({
    meeting,
  });

  const { meetings: meetingList } = useSidebar();
  const listItem = meetingList.find((item) => item.id === meeting.id);
  const setFavorite = useMeetingFavorite();
  const isSummaryGenerating = ['processing', 'summarizing', 'regenerating'].includes(summaryGeneration.summaryStatus);
  const summaryState: MeetingSummaryState = isSummaryGenerating ? 'processing'
    : hasVisibleSummaryContent(meetingData.aiSummary) ? 'ready'
    : summaryGeneration.summaryStatus === 'error' ? 'error'
    : 'none';

  const appPlayer = useMeetingPlayer();
  const session = appPlayer?.session;
  const recapPlayback = appPlayer?.started && session?.track === 'summary'
    && (session.recapBlock?.recapId ?? session.meetingId) === meeting.id ? appPlayer : null;

  const processing = useProcessRecording({
    meetingId: meeting.id,
    isDiarizing: false,
    summaryStatus: summaryGeneration.summaryStatus,
  });
  const createSummary = useCallback(() => {
    if (!modelConfig.provider || !modelConfig.model) {
      setModelSettingsOpen(true);
      return;
    }
    void processing.process();
    if (!isAutoSummary) countManualSummary(() => toggleIsAutoSummary(true));
  }, [modelConfig.provider, modelConfig.model, processing, isAutoSummary, toggleIsAutoSummary]);

  const handleRenameMeeting = async (title: string) => {
    try {
      await invoke('api_save_meeting_title', { meetingId: meeting.id, title });
      meetingData.updateMeetingTitle(title);
      toast.success(translate('Meeting title updated successfully'));
    } catch (error) {
      toast.error(translate('Failed to update meeting title'), { description: String(error) });
      throw error;
    }
  };

  useEffect(() => {
    if (
      !shouldAutoGenerate
      || summaryGeneration.summaryStatus !== 'idle'
      || isModelConfigLoading
      || meetingData.transcripts.length === 0
      || autoGenerationStartedMeetingIdRef.current === meeting.id
    ) {
      return;
    }

    autoGenerationStartedMeetingIdRef.current = meeting.id;
    console.log(`🤖 Auto-generating summary with ${modelConfig.provider}/${modelConfig.model}...`);
    onAutoGenerateComplete?.();
    void summaryGeneration.handleGenerateSummary('');
  }, [
    shouldAutoGenerate,
    meeting.id,
    meetingData.transcripts.length,
    isModelConfigLoading,
    modelConfig.provider,
    modelConfig.model,
    summaryGeneration.handleGenerateSummary,
    summaryGeneration.summaryStatus,
    onAutoGenerateComplete,
  ]);

  return (
    <MeetingSpeakersProvider meetingId={meeting.id} onSpeakerRenamed={onSpeakerRenamed}>
    <MeetingPlaybackProvider meetingId={meeting.id} title={meetingData.meetingTitle} fallbackDuration={listItem?.durationSeconds ?? undefined} spaceToggle={false}>
    <motion.div
      initial={{ opacity: 0, y: 20 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.3, ease: 'easeOut' }}
      className="@container flex h-full min-w-0 flex-col bg-white"
    >
      <MeetingHeader
        title={meetingData.meetingTitle}
        createdAt={meeting.created_at}
        durationSeconds={listItem?.durationSeconds}
        speakerCount={listItem?.speakerCount}
        summaryState={summaryState}
        summaryError={summaryGeneration.summaryError}
        onRename={handleRenameMeeting}
        isFavorite={listItem?.isFavorite ?? false}
        onToggleFavorite={listItem ? () => void setFavorite(meeting.id, !listItem.isFavorite) : undefined}
      >
        <MeetingActionBar
          meetingId={meeting.id}
          meetingFolderPath={meeting.folder_path}
          transcriptCount={totalCount ?? meetingData.transcripts.length}
          onCopyTranscript={copyOperations.handleCopyTranscript}
          onOpenMeetingFolder={meetingOperations.handleOpenMeetingFolder}
          onRefetchTranscripts={onRefetchTranscripts}
          summaryRef={meetingData.blockNoteSummaryRef}
          aiSummary={meetingData.aiSummary}
          summaryStatus={summaryGeneration.summaryStatus}
          isSummaryDirty={meetingData.isSummaryDirty}
          isSaving={meetingData.isSaving}
          onSaveAll={meetingData.saveAllChanges}
          onCopySummary={copyOperations.handleCopySummary}
          onGenerateSummary={summaryGeneration.handleGenerateSummary}
          onStopGeneration={summaryGeneration.handleStopGeneration}
          customPrompt={customPrompt}
          modelConfig={modelConfig}
          setModelConfig={setModelConfig}
          onSaveModelConfig={handleSaveModelConfig}
          isModelConfigLoading={isModelConfigLoading}
          modelSettingsOpen={modelSettingsOpen}
          onModelSettingsOpenChange={setModelSettingsOpen}
          availableTemplates={templates.availableTemplates}
          selectedTemplate={templates.selectedTemplate}
          onTemplateSelect={templates.handleTemplateSelection}
        />
      </MeetingHeader>
      <MeetingPlayerBar
        recap={recapPlayback}
        onSeek={(time, speaker) => void revealTime(time, speaker)}
      />
      <div className="flex min-h-0 flex-1">
        <section className="flex min-w-0 flex-1 flex-col">
          <MeetingTabs
            activeTab={activeTab}
            onTabChange={setActiveTab}
            transcriptCount={totalCount}
            openTasks={summaryState === 'ready' ? summaryOutline.marks.tasks.filter((task) => !task.done).length : 0}
            summaryMissing={summaryState === 'none' || summaryState === 'error'}
            summaryAction={(
              <div className="flex items-center gap-0.5">
                <SummaryTabAction summaryState={summaryState} busy={processing.busy} onCreate={createSummary} />
                <MeetingRecapAction
                  key={meeting.id}
                  meetingId={meeting.id}
                  hasSummary={summaryState === 'ready'}
                />
              </div>
            )}
            tools={activeTab === 'transcript' ? (
              <TranscriptSearchBar
                ref={searchInputRef}
                query={transcriptSearch.query}
                onQueryChange={transcriptSearch.setQuery}
                matchCount={transcriptSearch.matchCount}
                position={transcriptSearch.position}
                searching={transcriptSearch.searching}
                onNext={transcriptSearch.next}
                onPrevious={transcriptSearch.previous}
              />
            ) : undefined}
          />
          <div
            id="meeting-panel-transcript"
            role="tabpanel"
            aria-labelledby="meeting-tab-transcript"
            className={`${activeTab === 'transcript' ? 'flex' : 'hidden'} min-h-0 min-w-0 flex-1 flex-col`}
          >
            <PlaybackSourceNotice recap={recapPlayback} />
            <MeetingTranscript
              segments={segments ?? []}
              hasMore={hasMore}
              isLoadingMore={isLoadingMore}
              hasPrevious={hasPrevious}
              isLoadingPrevious={isLoadingPrevious}
              onLoadMore={onLoadMore}
              onLoadPrevious={onLoadPrevious}
              scrollTarget={transcriptJump}
              highlightedWords={transcriptSearch.words}
            />
          </div>
          <div
            id="meeting-panel-summary"
            role="tabpanel"
            aria-labelledby="meeting-tab-summary"
            className={`${activeTab === 'summary' ? 'flex' : 'hidden'} min-h-0 min-w-0 flex-1 flex-col`}
          >
            <SummaryPanel
              meeting={meeting}
              meetingTitle={meetingData.meetingTitle}
              summaryRef={meetingData.blockNoteSummaryRef}
              aiSummary={meetingData.aiSummary}
              outline={summaryOutline}
              summaryStatus={summaryGeneration.summaryStatus}
              modelConfig={modelConfig}
              onGenerateSummary={summaryGeneration.handleGenerateSummary}
              customPrompt={customPrompt}
              onPromptChange={setCustomPrompt}
              onSaveSummary={meetingData.handleSaveSummary}
              onShowMoment={showMoment}
              onCopySummary={copyOperations.handleCopySummary}
              onSummaryChange={meetingData.handleSummaryChange}
              onDirtyChange={meetingData.setIsSummaryDirty}
              summaryError={summaryGeneration.summaryError}
              onRegenerateSummary={summaryGeneration.handleRegenerateSummary}
              getSummaryStatusMessage={summaryGeneration.getSummaryStatusMessage}
            />
          </div>
          <div
            id="meeting-panel-promises"
            role="tabpanel"
            aria-labelledby="meeting-tab-promises"
            className={`${activeTab === 'promises' ? 'flex' : 'hidden'} min-h-0 min-w-0 flex-1 flex-col`}
          >
            <MeetingPromises
              meetingId={meeting.id}
              outline={summaryOutline}
              summaryState={summaryState}
              createSummary={<SummaryTabAction summaryState={summaryState} busy={processing.busy} onCreate={createSummary} />}
              onShowMoment={showMoment}
            />
          </div>
        </section>
        {activeTab === 'transcript' && (
          <SpeakersRail onSelectTime={(speaker, time) => void revealTime(time, speaker)} />
        )}
      </div>
    </motion.div>
    </MeetingPlaybackProvider>
    </MeetingSpeakersProvider>
  );
}
