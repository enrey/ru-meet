/**
 * useTranscriptRecovery Hook
 *
 * Orchestrates transcript recovery operations for interrupted meetings.
 * Interrupted recordings come from the core (ADR 0031); browser drafts only
 * cover recordings the core does not know.
 */

import { useState, useCallback, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { indexedDBService, MeetingMetadata, StoredTranscript } from '@/services/indexedDBService';
import { storageService } from '@/services/storageService';
import { applyPinnedSummaryLanguageToMeeting } from '@/lib/summary-language-preferences';
import { toast } from 'sonner';
import { translate } from '@/lib/i18n';
import type { InterruptedRecordingDto } from '@/bindings/InterruptedRecordingDto';
import type { RecoveredRecordingDto } from '@/bindings/RecoveredRecordingDto';

interface AudioRecoveryStatus {
  status: string;
  chunk_count: number;
  estimated_duration_seconds: number;
  audio_file_path?: string;
  message: string;
}

/** What the core knows about an interrupted recording, as the dialog shows it. */
function asMeeting(recording: InterruptedRecordingDto): MeetingMetadata {
  const startTime = Date.parse(recording.startedAt);
  return {
    meetingId: recording.id,
    title: recording.title,
    startTime,
    lastUpdated: startTime,
    transcriptCount: recording.transcriptCount,
    savedToSQLite: false,
    folderPath: recording.hasAudio ? recording.folderPath ?? undefined : undefined,
  };
}

async function listInterrupted(): Promise<InterruptedRecordingDto[]> {
  try {
    return await invoke<InterruptedRecordingDto[]>('list_interrupted_recordings');
  } catch (error) {
    console.warn('Could not list interrupted recordings:', error);
    return [];
  }
}

async function pinSummaryLanguage(meetingId: string): Promise<void> {
  try {
    await applyPinnedSummaryLanguageToMeeting(meetingId);
  } catch (error) {
    console.warn('Failed to apply pinned summary language to recovered meeting:', error);
    toast.warning(translate('Could not apply default summary language'), {
      description: translate('The recovered meeting was saved, but the default summary language was not applied.'),
    });
  }
}

interface SavedRecordingMatch { draftId: string; meetingId: string; }

export interface RecoveryResult {
  success: boolean;
  audioRecoveryStatus?: AudioRecoveryStatus | null;
  meetingId?: string;
  /** The draft had no text; it is being transcribed from the recovered audio. */
  transcription?: 'started' | 'failed';
}

export interface UseTranscriptRecoveryReturn {
  recoverableMeetings: MeetingMetadata[];
  isLoading: boolean;
  isRecovering: boolean;
  checkForRecoverableTranscripts: () => Promise<void>;
  recoverMeeting: (meetingId: string) => Promise<RecoveryResult>;
  loadMeetingTranscripts: (meetingId: string) => Promise<StoredTranscript[]>;
  deleteRecoverableMeeting: (meetingId: string) => Promise<void>;
}

export function useTranscriptRecovery(): UseTranscriptRecoveryReturn {
  const [recoverableMeetings, setRecoverableMeetings] = useState<MeetingMetadata[]>([]);
  const [isLoading, setIsLoading] = useState(false);
  const [isRecovering, setIsRecovering] = useState(false);
  const interruptedRef = useRef(new Map<string, InterruptedRecordingDto>());

  /**
   * Interrupted recordings of the core, then drafts of any others
   */
  const checkForRecoverableTranscripts = useCallback(async () => {
    setIsLoading(true);
    const interrupted = await listInterrupted();
    interruptedRef.current = new Map(interrupted.map(recording => [recording.id, recording]));
    const known = interrupted.map(asMeeting);
    const knownFolders = new Set(interrupted.map(recording => recording.folderPath).filter(Boolean));
    try {
      const meetings = (await indexedDBService.getAllMeetings())
        .filter(meeting => !meeting.folderPath || !knownFolders.has(meeting.folderPath));

      const cutoffTime = Date.now() - (7 * 24 * 60 * 60 * 1000);
      const secondsAgo = Date.now() - (2 * 1000);

      const recentMeetings = meetings.filter(m => {
        const isWithinRetention = m.lastUpdated > cutoffTime;
        const isOldEnough = m.lastUpdated < secondsAgo;
        return isWithinRetention && isOldEnough;
      });

      const saved = recentMeetings.length ? await invoke<SavedRecordingMatch[]>('api_match_saved_recordings', {
        candidates: recentMeetings.map(meeting => ({ draftId: meeting.meetingId, folderPath: meeting.folderPath ?? null })),
      }) : [];
      const savedIds = new Set(saved.map(match => match.draftId));
      for (const match of saved) {
        try { await indexedDBService.markMeetingSaved(match.draftId); }
        catch (error) { console.warn('Could not mark an existing recording saved:', error); }
      }
      const interruptedMeetings = recentMeetings.filter(meeting => !savedIds.has(meeting.meetingId));

      const meetingsWithAudioStatus = await Promise.all(
        interruptedMeetings.map(async (meeting) => {
          if (meeting.folderPath) {
            try {
              const hasAudio = await invoke<boolean>('has_audio_checkpoints', {
                meetingFolder: meeting.folderPath
              });

              return {
                ...meeting,
                folderPath: hasAudio ? meeting.folderPath : undefined
              };
            } catch (error) {
              console.warn('Failed to check audio for meeting:', error);
              return { ...meeting, folderPath: undefined };
            }
          }
          return meeting;
        })
      );


      setRecoverableMeetings([...known, ...meetingsWithAudioStatus]);
    } catch (error) {
      console.error('Failed to check for recoverable transcripts:', error);
      setRecoverableMeetings(known);
    } finally {
      setIsLoading(false);
    }
  }, []);

  /**
   * Load transcripts for preview
   */
  const loadMeetingTranscripts = useCallback(async (meetingId: string): Promise<StoredTranscript[]> => {
    const interrupted = interruptedRef.current.get(meetingId);
    if (interrupted) {
      return interrupted.preview.map((line, index) => ({
        meetingId,
        text: line.text,
        timestamp: 'live',
        confidence: 1,
        sequenceId: index,
        storedAt: 0,
        audio_start_time: line.startSeconds,
      }));
    }
    try {
      const transcripts = await indexedDBService.getTranscripts(meetingId);
      transcripts.sort((a, b) => (a.sequenceId || 0) - (b.sequenceId || 0));
      return transcripts;
    } catch (error) {
      console.error('Failed to load meeting transcripts:', error);
      return [];
    }
  }, []);

  /**
   * Recover a meeting from IndexedDB
   */
  const recoverMeeting = useCallback(async (meetingId: string): Promise<RecoveryResult> => {
    setIsRecovering(true);
    try {
      if (interruptedRef.current.has(meetingId)) {
        const recovered = await invoke<RecoveredRecordingDto>('recover_interrupted_recording', { id: meetingId })
          .catch(reason => { throw new Error(translate(String(reason))); });
        await pinSummaryLanguage(recovered.meetingId);
        interruptedRef.current.delete(meetingId);
        setRecoverableMeetings(prev => prev.filter(meeting => meeting.meetingId !== meetingId));
        return {
          success: true,
          meetingId: recovered.meetingId,
          audioRecoveryStatus: {
            status: recovered.hasAudio ? 'success' : 'none',
            chunk_count: 0,
            estimated_duration_seconds: 0,
            message: '',
          },
          transcription: recovered.transcribing ? 'started' : undefined,
        };
      }

      const metadata = await indexedDBService.getMeetingMetadata(meetingId);
      if (!metadata) {
        throw new Error(translate('Meeting metadata not found'));
      }

      const saved = await invoke<SavedRecordingMatch[]>('api_match_saved_recordings', {
        candidates: [{ draftId: metadata.meetingId, folderPath: metadata.folderPath ?? null }],
      });
      if (saved.length) {
        await indexedDBService.markMeetingSaved(meetingId);
        setRecoverableMeetings(prev => prev.filter(meeting => meeting.meetingId !== meetingId));
        return { success: true, meetingId: saved[0].meetingId };
      }

      const transcripts = await loadMeetingTranscripts(meetingId);
      const folderPath = metadata.folderPath;

      let audioRecoveryStatus: AudioRecoveryStatus | null = null;
      if (folderPath) {
        try {
          audioRecoveryStatus = await invoke<AudioRecoveryStatus>(
            'recover_audio_from_checkpoints',
            { meetingFolder: folderPath, sampleRate: 48000 }
          );
        } catch (error) {
          console.error('Audio recovery failed:', error);
          audioRecoveryStatus = {
            status: 'failed',
            chunk_count: 0,
            estimated_duration_seconds: 0,
            message: error instanceof Error ? error.message : translate('Unknown error')
          };
        }
      } else {
        audioRecoveryStatus = {
          status: 'none',
          chunk_count: 0,
          estimated_duration_seconds: 0,
          message: translate('No folder path available')
        };
      }

      const audioRecovered = audioRecoveryStatus?.status === 'success';
      if (transcripts.length === 0 && !audioRecovered) {
        throw new Error(translate('Neither a transcript nor audio could be recovered for this meeting'));
      }

      const formattedTranscripts = transcripts.map((t, index) => ({
        id: t.id?.toString() || `${Date.now()}-${index}`,
        text: t.text,
        timestamp: t.timestamp,
        sequence_id: t.sequenceId || index,
        chunk_start_time: (t as any).chunk_start_time,
        is_partial: (t as any).is_partial || false,
        confidence: t.confidence,
        audio_start_time: (t as any).audio_start_time,
        audio_end_time: (t as any).audio_end_time,
        duration: (t as any).duration,
        words: t.words,
      }));

      const saveResponse = await storageService.saveMeeting(
        metadata.title,
        formattedTranscripts,
        folderPath ?? null
      );

      const savedMeetingId = saveResponse.meeting_id;

      await pinSummaryLanguage(savedMeetingId);

      await indexedDBService.markMeetingSaved(meetingId);


      if (folderPath && audioRecovered) {
        try {
          await invoke('cleanup_checkpoints', { meetingFolder: folderPath });
        } catch (error) {
          console.warn('Checkpoint cleanup failed (non-fatal):', error);
        }
      }

      let transcription: RecoveryResult['transcription'];
      if (transcripts.length === 0) {
        try {
          await invoke('start_retranscription_command', {
            meetingId: savedMeetingId,
            meetingFolderPath: folderPath,
            language: null,
            model: null,
            provider: null,
          });
          transcription = 'started';
        } catch (error) {
          console.warn('Could not start transcription of the recovered recording:', error);
          transcription = 'failed';
        }
      }

      setRecoverableMeetings(prev => prev.filter(m => m.meetingId !== meetingId));

      return {
        success: true,
        audioRecoveryStatus,
        meetingId: savedMeetingId,
        transcription
      };
    } catch (error) {
      console.error('Failed to recover meeting:', error);
      throw error;
    } finally {
      setIsRecovering(false);
    }
  }, [loadMeetingTranscripts]);

  /**
   * Delete a recoverable meeting
   */
  const deleteRecoverableMeeting = useCallback(async (meetingId: string): Promise<void> => {
    try {
      const interrupted = interruptedRef.current.get(meetingId);
      if (interrupted) {
        for (const draft of await indexedDBService.getAllMeetings()) {
          if (draft.folderPath && draft.folderPath === interrupted.folderPath) {
            await indexedDBService.deleteMeeting(draft.meetingId);
          }
        }
        await invoke('discard_interrupted_recording', { id: meetingId });
        interruptedRef.current.delete(meetingId);
      } else {
        await indexedDBService.deleteMeeting(meetingId);
      }
      setRecoverableMeetings(prev => prev.filter(m => m.meetingId !== meetingId));
    } catch (error) {
      console.error('Failed to delete meeting:', error);
      throw error;
    }
  }, []);

  return {
    recoverableMeetings,
    isLoading,
    isRecovering,
    checkForRecoverableTranscripts,
    recoverMeeting,
    loadMeetingTranscripts,
    deleteRecoverableMeeting
  };
}
