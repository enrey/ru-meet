'use client';

import React, { createContext, useContext, useState, useEffect } from 'react';
import { usePathname, useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import type { SummaryProcessResponse } from '@/types';
import { translate } from '@/lib/i18n';


export interface CurrentMeeting {
  id: string;
  title: string;
}

/** A meeting as `api_get_meetings` lists it for the library. */
export interface MeetingListItem extends CurrentMeeting {
  createdAt: string;
  durationSeconds: number | null;
  /** Distinct diarized speakers; 0 when diarization has not run. */
  speakerCount: number;
  /** Speakers given a name (renamed or recognised), most talkative first. */
  speakerNames: string[];
  /** Names the voice library suggests for unnamed speakers, not confirmed yet. */
  suggestedSpeakerNames: string[];
  /** Lowercased summary process status, null when no summary was requested. */
  summaryStatus: string | null;
  hasSummary: boolean;
  preview: string | null;
  /** Where each processing step of the meeting stands. */
  stages: MeetingStages;
  /** The step the background processing is on, while it runs. */
  processing?: 'speakers' | 'summary' | 'speech' | null;
  isFavorite: boolean;
}

export type StageState = 'none' | 'running' | 'done' | 'failed';

export interface MeetingStage {
  state: StageState;
  /** What went wrong, when known. */
  error: string | null;
}

export interface MeetingStages {
  transcript: MeetingStage;
  speakers: MeetingStage;
  summary: MeetingStage;
  /** The summary read aloud. */
  speech: MeetingStage;
}

// Search result type for transcript search
import type { TranscriptSearchResult } from '@/bindings/TranscriptSearchResult';
export type { TranscriptSearchResult };

interface SummaryPoll {
  processId: string;
  timer: NodeJS.Timeout;
  inFlight: boolean;
}

interface SidebarContextType {
  currentMeeting: CurrentMeeting | null;
  setCurrentMeeting: (meeting: CurrentMeeting | null) => void;
  /** Navigation rail shows icons only; expanded it also shows labels. */
  isCollapsed: boolean;
  toggleCollapse: () => void;
  meetings: MeetingListItem[];
  setMeetings: React.Dispatch<React.SetStateAction<MeetingListItem[]>>;
  isMeetingActive: boolean;
  setIsMeetingActive: (active: boolean) => void;
  handleRecordingToggle: () => void;
  searchTranscripts: (query: string) => Promise<void>;
  searchResults: TranscriptSearchResult[];
  isSearching: boolean;
  setServerAddress: (address: string) => void;
  serverAddress: string;
  transcriptServerAddress: string;
  setTranscriptServerAddress: (address: string) => void;
  // Summary polling management
  startSummaryPolling: (
    meetingId: string,
    processId: string,
    onUpdate: (result: SummaryProcessResponse) => void | Promise<void>
  ) => void;
  stopSummaryPolling: (meetingId: string, processId?: string) => void;
  // Refetch meetings from backend
  refetchMeetings: () => Promise<void>;

}

const SIDEBAR_COLLAPSED_KEY = 'sidebarCollapsed';

const SidebarContext = createContext<SidebarContextType | null>(null);

export const useSidebar = () => {
  const context = useContext(SidebarContext);
  if (!context) {
    throw new Error('useSidebar must be used within a SidebarProvider');
  }
  return context;
};

export function SidebarProvider({ children }: { children: React.ReactNode }) {
  const [currentMeeting, setCurrentMeeting] = useState<CurrentMeeting | null>({ id: 'intro-call', title: '+ New Call' });
  const [isCollapsed, setIsCollapsed] = useState(true);
  const [meetings, setMeetings] = useState<MeetingListItem[]>([]);
  const [isMeetingActive, setIsMeetingActive] = useState(false);
  const [searchResults, setSearchResults] = useState<any[]>([]);
  const [isSearching, setIsSearching] = useState(false);
  const [serverAddress, setServerAddress] = useState('');
  const [transcriptServerAddress, setTranscriptServerAddress] = useState('');
  const summaryPollsRef = React.useRef(new Map<string, SummaryPoll>());

  // Use recording state from RecordingStateContext (single source of truth)
  const { isRecording } = useRecordingState();

  const pathname = usePathname();
  const router = useRouter();

  // Extract fetchMeetings as a reusable function
  const fetchMeetings = React.useCallback(async () => {
    if (serverAddress) {
      try {
        setMeetings(await invoke<MeetingListItem[]>('api_get_meetings'));
      } catch (error) {
        console.error('Error fetching meetings:', error);
        setMeetings([]);
      }
    }
  }, [serverAddress]);

  useEffect(() => {
    fetchMeetings();
  }, [serverAddress, fetchMeetings]);

  useEffect(() => {
    let disposed = false;
    let stop: (() => void) | undefined;
    void listen('retranscription-complete', () => { void fetchMeetings(); })
      .then(fn => { if (disposed) fn(); else stop = fn; });
    return () => { disposed = true; stop?.(); };
  }, [fetchMeetings]);

  // Background processing (`crate::processing`) ends wherever the user is:
  // say how it went and refresh the stages the library shows.
  useEffect(() => {
    const STEP: Record<string, string> = { speakers: 'speakers', summary: 'summary', speech: 'reading aloud' };
    const unlisten = listen<{ meetingId: string; outcome: string; requested?: boolean; failed?: string[]; step?: string; message?: string }>(
      'meeting-processed',
      ({ payload }) => {
        void fetchMeetings();
        const failed = (payload.failed ?? []).map((step) => translate(STEP[step] ?? step));
        if (payload.outcome === 'done' && failed.length) {
          toast.warning(translate('Recording processed, but some steps failed: {steps}', { steps: failed.join(', ') }));
        } else if (payload.outcome === 'done') {
          toast.success(translate('Recording processed'));
        } else if (payload.outcome === 'nothingToDo' && payload.requested) {
          toast.info(translate('This recording is already processed'));
        } else if (payload.outcome === 'failed') {
          toast.error(translate('Processing stopped: the summary was not created'), {
            description: payload.message ? translate(payload.message) : undefined,
          });
        }
      },
    );
    return () => { void unlisten.then((stop) => stop()); };
  }, [fetchMeetings]);

  useEffect(() => {
    const fetchSettings = async () => {
      setServerAddress('http://localhost:5167');
      setTranscriptServerAddress('http://127.0.0.1:8178/stream');
    };
    fetchSettings();
  }, []);

  useEffect(() => {
    try {
      if (localStorage.getItem(SIDEBAR_COLLAPSED_KEY) === 'false') setIsCollapsed(false);
    } catch {
      // Storage unavailable: keep the collapsed default.
    }
  }, []);

  const toggleCollapse = React.useCallback(() => {
    setIsCollapsed((collapsed) => {
      try {
        localStorage.setItem(SIDEBAR_COLLAPSED_KEY, String(!collapsed));
      } catch {
        // Storage unavailable: the choice lasts for this session only.
      }
      return !collapsed;
    });
  }, []);

  // Update current meeting when on home page
  useEffect(() => {
    if (pathname === '/') {
      setCurrentMeeting({ id: 'intro-call', title: '+ New Call' });
    }
  }, [pathname]);

  // Function to handle recording toggle from sidebar
  const handleRecordingToggle = () => {
    if (!isRecording) {
      // Check if already on home page
      if (pathname === '/') {
        // Already on home - trigger recording directly via custom event
        console.log('Triggering recording from sidebar (already on home page)');
        window.dispatchEvent(new CustomEvent('start-recording-from-sidebar'));
      } else {
        // Not on home - navigate and use auto-start mechanism
        console.log('Navigating to home page with auto-start flag');
        sessionStorage.setItem('autoStartRecording', 'true');
        router.push('/');
      }
    }
    // The actual recording start/stop is handled in the Home component
  };

  // Function to search through meeting transcripts
  const searchTranscripts = async (query: string) => {
    if (!query.trim()) {
      setSearchResults([]);
      return;
    }

    try {
      setIsSearching(true);


      const results = await invoke('api_search_transcripts', { query }) as TranscriptSearchResult[];
      setSearchResults(results);
    } catch (error) {
      console.error('Error searching transcripts:', error);
      setSearchResults([]);
    } finally {
      setIsSearching(false);
    }
  };

  // Summary polling management
  const stopSummaryPolling = React.useCallback((meetingId: string, processId?: string) => {
    const poll = summaryPollsRef.current.get(meetingId);
    if (!poll || (processId && poll.processId !== processId)) {
      return;
    }
    clearInterval(poll.timer);
    summaryPollsRef.current.delete(meetingId);
  }, []);

  const startSummaryPolling = React.useCallback((
    meetingId: string,
    processId: string,
    onUpdate: (result: SummaryProcessResponse) => void | Promise<void>
  ) => {
    stopSummaryPolling(meetingId);
    let pollCount = 0;
    const maxPolls = 200;
    const poll = async () => {
      const entry = summaryPollsRef.current.get(meetingId);
      if (!entry || entry.processId !== processId || entry.inFlight) {
        return;
      }
      entry.inFlight = true;
      try {
        pollCount += 1;
        if (pollCount >= maxPolls) {
          await onUpdate({
            status: 'error',
            meetingName: null,
            meeting_id: meetingId,
            start: processId,
            end: null,
            data: null,
            error: translate('Summary generation timed out after 15 minutes. Please try again or check your model configuration.'),
          });
          if (summaryPollsRef.current.get(meetingId) === entry) {
            stopSummaryPolling(meetingId, processId);
          }
          return;
        }

        const result = await invoke<SummaryProcessResponse>('api_get_summary', { meetingId });
        const current = summaryPollsRef.current.get(meetingId);
        if (current !== entry || result.start !== processId) {
          return;
        }
        await onUpdate(result);
        if (summaryPollsRef.current.get(meetingId) !== entry) return;
        if (
          result.status === 'completed'
          || result.status === 'error'
          || result.status === 'failed'
          || result.status === 'cancelled'
          || (result.status === 'idle' && pollCount > 1)
        ) {
          stopSummaryPolling(meetingId, processId);
        }
      } catch (error) {
        const current = summaryPollsRef.current.get(meetingId);
        if (current !== entry) {
          return;
        }
        try {
          await onUpdate({
            status: 'error',
            meetingName: null,
            meeting_id: meetingId,
            start: processId,
            end: null,
            data: null,
            error: error instanceof Error ? error.message : translate('Unknown error'),
          });
        } catch (callbackError) {
          console.error('Failed to handle summary polling error:', callbackError);
        } finally {
          if (summaryPollsRef.current.get(meetingId) === entry) {
            stopSummaryPolling(meetingId, processId);
          }
        }
      } finally {
        const current = summaryPollsRef.current.get(meetingId);
        if (current === entry) {
          current.inFlight = false;
        }
      }
    };

    const timer = setInterval(() => void poll(), 5000);
    summaryPollsRef.current.set(meetingId, { processId, timer, inFlight: false });
  }, [stopSummaryPolling]);

  useEffect(() => () => {
    summaryPollsRef.current.forEach(({ timer }) => clearInterval(timer));
    summaryPollsRef.current.clear();
  }, []);



  return (
    <SidebarContext.Provider value={{
      currentMeeting,
      setCurrentMeeting,
      isCollapsed,
      toggleCollapse,
      meetings,
      setMeetings,
      isMeetingActive,
      setIsMeetingActive,
      handleRecordingToggle,
      searchTranscripts,
      searchResults,
      isSearching,
      setServerAddress,
      serverAddress,
      transcriptServerAddress,
      setTranscriptServerAddress,
      startSummaryPolling,
      stopSummaryPolling,
      refetchMeetings: fetchMeetings,

    }}>
      {children}
    </SidebarContext.Provider>
  );
}
