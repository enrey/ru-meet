'use client';

import { useState } from 'react';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { useRecordingState, RecordingStatus } from '@/contexts/RecordingStateContext';
import { useConfig } from '@/contexts/ConfigContext';
import { StatusOverlays } from '@/app/_components/StatusOverlays';
import { SettingsModals } from './_components/SettingsModal';
import { TranscriptPanel } from './_components/TranscriptPanel';
import { RecorderConsole } from './_components/RecorderConsole';
import { useModalState } from '@/hooks/useModalState';
import { useRecordingStateSync } from '@/hooks/useRecordingStateSync';
import { useRecordingStart } from '@/hooks/useRecordingStart';
import { useCompactWindow } from '@/lib/compactWindow';

export default function Home() {
  const [isRecording, setIsRecordingState] = useState(false);

  const { transcriptModelConfig } = useConfig();
  const recordingState = useRecordingState();

  const { status, isStopping, isProcessing } = recordingState;

  const { setIsMeetingActive } = useSidebar();
  const { modals, messages, showModal, hideModal } = useModalState(transcriptModelConfig);
  useRecordingStateSync(isRecording, setIsRecordingState, setIsMeetingActive);
  useRecordingStart(isRecording, setIsRecordingState, showModal);

  const compact = useCompactWindow();
  const isProcessingStop = status === RecordingStatus.PROCESSING_TRANSCRIPTS || isProcessing;

  return (
    <div className="flex h-full flex-col">
      <SettingsModals
        modals={modals}
        messages={messages}
        onClose={hideModal}
      />

      <div className="relative flex min-h-0 flex-1 overflow-hidden">
        <RecorderConsole processing={isProcessingStop} />

        <div className={`relative min-h-0 min-w-0 flex-1 ${compact ? 'hidden' : 'flex'}`}>
          <TranscriptPanel
            isProcessingStop={isProcessingStop}
            isStopping={isStopping}
          />
          <StatusOverlays
            isProcessing={status === RecordingStatus.PROCESSING_TRANSCRIPTS && !recordingState.isRecording}
            isSaving={status === RecordingStatus.SAVING}
          />
        </div>
      </div>
    </div>
  );
}
