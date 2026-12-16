'use client';

import React, { createContext, useContext, useState, useEffect, useRef, useCallback, useMemo } from 'react';
import { recordingService } from '@/services/recordingService';
import { toast } from 'sonner';
import { translate } from '@/lib/i18n';
import { listen } from '@tauri-apps/api/event';
import { invoke } from '@tauri-apps/api/core';

/**
 * Recording state synchronized with backend
 * This context provides a single source of truth for recording state
 * that automatically syncs with the Rust backend, solving:
 * 1. Page refresh desync (backend recording but UI shows stopped)
 * 2. Pause state visibility across components
 * 3. Comprehensive state for future features (reconnection, etc.)
 */

export enum RecordingStatus {
  IDLE = 'idle',
  STARTING = 'starting',
  RECORDING = 'recording',
  STOPPING = 'stopping',
  PROCESSING_TRANSCRIPTS = 'processing',
  SAVING = 'saving',
  COMPLETED = 'completed',
  ERROR = 'error'
}

interface RecordingState {
  isRecording: boolean;
  isPaused: boolean;
  isActive: boolean;
  recordingDuration: number | null;
  activeDuration: number | null;

  status: RecordingStatus;
  statusMessage?: string;
}

interface RecordingStateContextType extends RecordingState {
  setStatus: (status: RecordingStatus, message?: string) => void;

  isStopping: boolean;
  isProcessing: boolean;
  isSaving: boolean;
  isStartingRecording: boolean;
}

const RecordingStateContext = createContext<RecordingStateContextType | null>(null);

export const useRecordingState = () => {
  const context = useContext(RecordingStateContext);
  if (!context) {
    throw new Error('useRecordingState must be used within a RecordingStateProvider');
  }
  return context;
};

export function RecordingStateProvider({ children }: { children: React.ReactNode }) {
  const [state, setState] = useState<RecordingState>({
    isRecording: false,
    isPaused: false,
    isActive: false,
    recordingDuration: null,
    activeDuration: null,
    status: RecordingStatus.IDLE,
    statusMessage: undefined,
  });

  const pollingIntervalRef = useRef<NodeJS.Timeout | null>(null);

  const setStatus = useCallback((status: RecordingStatus, message?: string) => {
    console.log(`[RecordingState] Status: ${state.status} → ${status}`, message || '');

    setState(prev => ({
      ...prev,
      status,
      statusMessage: message,
    }));
  }, [state.status, state.isRecording, state.isPaused]);

  /**
   * Sync recording state with backend
   * Called on mount (fixes refresh desync) and periodically while recording
   */
  const syncWithBackend = async () => {
    try {
      const backendState = await recordingService.getRecordingState();

      setState(prev => ({
        ...prev,
        isRecording: backendState.is_recording,
        isPaused: backendState.is_paused,
        isActive: backendState.is_active,
        recordingDuration: backendState.recording_duration,
        activeDuration: backendState.active_duration,
      }));
      if (backendState.is_recording && !pollingIntervalRef.current) startPolling();

      console.log('[RecordingStateContext] Synced with backend:', backendState);
    } catch (error) {
      console.error('[RecordingStateContext] Failed to sync with backend:', error);
    }
  };

  /**
   * Start polling backend state (called when recording starts)
   */
  const startPolling = () => {
    if (pollingIntervalRef.current) {
      clearInterval(pollingIntervalRef.current);
    }

    console.log('[RecordingStateContext] Starting state polling (500ms interval)');
    pollingIntervalRef.current = setInterval(syncWithBackend, 500);
  };

  /**
   * Stop polling backend state (called when recording stops)
   */
  const stopPolling = () => {
    if (pollingIntervalRef.current) {
      console.log('[RecordingStateContext] Stopping state polling');
      clearInterval(pollingIntervalRef.current);
      pollingIntervalRef.current = null;
    }
  };

  /**
   * Set up event listeners for backend state changes
   */
  useEffect(() => {
    console.log('[RecordingStateContext] Setting up event listeners');
    const unsubscribers: (() => void)[] = [];

    const setupListeners = async () => {
      try {
        const unlistenStarted = await recordingService.onRecordingStarted(() => {
          console.log('[RecordingStateContext] Recording started event');
          setState(prev => ({
            ...prev,
            isRecording: true,
            isPaused: false,
            isActive: true,
            status: RecordingStatus.RECORDING,
          }));
          startPolling();
        });
        unsubscribers.push(unlistenStarted);

        const unlistenStarting = await recordingService.onRecordingStarting(() => {
          console.log('[RecordingStateContext] Recording starting event');
          setState(prev => prev.status === RecordingStatus.RECORDING
            ? prev
            : { ...prev, status: RecordingStatus.STARTING, statusMessage: translate('Starting recording...') });
        });
        unsubscribers.push(unlistenStarting);

        const unlistenStopped = await recordingService.onRecordingStopped((payload) => {
          console.log('[RecordingStateContext] Recording stopped event:', payload);
          setState(prev => {
            const newStatus = [
              RecordingStatus.STOPPING,
              RecordingStatus.PROCESSING_TRANSCRIPTS,
              RecordingStatus.SAVING
            ].includes(prev.status)
              ? prev.status
              : RecordingStatus.STOPPING;

            return {
              ...prev,
              status: newStatus,
              statusMessage: newStatus === RecordingStatus.STOPPING ? translate('Stopping recording...') : prev.statusMessage,
              isRecording: false,
              isPaused: false,
              isActive: false,
              recordingDuration: null,
              activeDuration: null,
            };
          });
          stopPolling();
        });
        unsubscribers.push(unlistenStopped);

        const unlistenDiscarded = await listen<{ reason?: string }>('recording-discarded', ({ payload }) => {
          setState(previous => ({
            ...previous,
            status: RecordingStatus.IDLE,
            statusMessage: undefined,
            isRecording: false,
            isPaused: false,
            isActive: false,
            recordingDuration: null,
            activeDuration: null,
          }));
          stopPolling();
          toast.info(payload?.reason === 'no_speech'
            ? translate('Automatic recording had almost no speech — it was not saved.')
            : translate('Automatic meeting was shorter than 1 minute — the recording was not saved.'));
        });
        unsubscribers.push(unlistenDiscarded);

        const unlistenSilenceStop = await listen<number>('recording-stopped-for-silence', ({ payload }) => {
          toast.info(translate('Recording stopped after {minutes} min without speech.', { minutes: payload }));
        });
        unsubscribers.push(unlistenSilenceStop);

        const unlistenSaveError = await listen<string>('recording-save-error', ({ payload }) => {
          toast.error(translate('Recording audio could not be saved to disk'), {
            description: payload,
            duration: 15000,
          });
        });
        unsubscribers.push(unlistenSaveError);

        const unlistenAutomaticError = await listen<string>('automatic-recording-error', async ({ payload }) => {
          try {
            const backend = await recordingService.getRecordingState();
            if (!backend.is_recording) {
              stopPolling();
              setState(previous => ({
                ...previous,
                status: RecordingStatus.ERROR,
                statusMessage: payload,
                isRecording: false,
                isPaused: false,
                isActive: false,
              }));
            }
          } catch (error) {
            console.error('Could not sync after automatic recording error:', error);
          }
          toast.error(translate('Automatic recording failed'), { description: payload });
        });
        unsubscribers.push(unlistenAutomaticError);

        const unlistenDeviceMismatch = await listen<{ microphone: string | null; system: string | null }>('recording-device-mismatch', ({ payload }) => {
          const devices = [payload.microphone, payload.system].filter(Boolean).join(', ');
          toast.warning(translate('The call is using other devices than the recording'), {
            description: translate('Call devices: {devices}', { devices }),
            duration: 30000,
            action: {
              label: translate('Switch'),
              onClick: async () => {
                try {
                  if (payload.microphone) {
                    await invoke('switch_recording_microphone', { micDeviceName: payload.microphone });
                  }
                  if (payload.system) {
                    await invoke('switch_recording_system_audio', { systemDeviceName: payload.system });
                  }
                  toast.success(translate('Recording switched to the call devices'));
                } catch (error) {
                  toast.error(translate('Could not switch recording devices'), { description: String(error) });
                }
              },
            },
          });
        });
        unsubscribers.push(unlistenDeviceMismatch);

        const unlistenPaused = await recordingService.onRecordingPaused(() => {
          console.log('[RecordingStateContext] Recording paused event');
          setState(prev => ({
            ...prev,
            isPaused: true,
            isActive: false,
          }));
        });
        unsubscribers.push(unlistenPaused);

        const unlistenResumed = await recordingService.onRecordingResumed(() => {
          console.log('[RecordingStateContext] Recording resumed event');
          setState(prev => ({
            ...prev,
            isPaused: false,
            isActive: true,
          }));
        });
        unsubscribers.push(unlistenResumed);

        console.log('[RecordingStateContext] Event listeners set up successfully');
      } catch (error) {
        console.error('[RecordingStateContext] Failed to set up event listeners:', error);
      }
    };

    setupListeners();

    return () => {
      console.log('[RecordingStateContext] Cleaning up event listeners');
      unsubscribers.forEach(unsub => unsub());
      stopPolling();
    };
  }, []);

  /**
   * Global mic hot-swap UI feedback.
   *
   * The Rust backend emits `mic-device-switched` whenever the recording mic
   * changes without the user picking it — on a successful mid-recording
   * disconnect fallback, and when a selected mic isn't available at start and
   * the backend falls back to the default — and `mic-swap-failed` when
   * mid-recording recovery fails. Nothing else in the app listens for these,
   * so without this effect the switch is silent (or a dead-mic recording).
   * Mounting the listener here surfaces a toast regardless of which page the
   * user is on. Pure UI feedback — no state mutation, no persisted-preference
   * writes.
   */
  const isRecordingRef = useRef(false);
  useEffect(() => {
    isRecordingRef.current = state.isRecording;
  }, [state.isRecording]);

  useEffect(() => {
    let cancelled = false;
    let unlistenSwitched: (() => void) | undefined;
    let unlistenFailed: (() => void) | undefined;
    let unlistenMicUnavailable: (() => void) | undefined;
    let unlistenExhausted: (() => void) | undefined;

    const setup = async () => {
      try {
        const fnSwitched = await recordingService.onMicDeviceSwitched(({ device_name }) => {
          console.log('[RecordingStateContext] mic-device-switched →', device_name);
          toast.info(
            translate('Microphone switched to {device} for this meeting.', { device: device_name }),
            { duration: 6000 }
          );
        });
        if (cancelled) { fnSwitched(); return; }
        unlistenSwitched = fnSwitched;

        const fnFailed = await recordingService.onMicSwapFailed(({ error, device_name }) => {
          console.error('[RecordingStateContext] mic-swap-failed →', device_name, error);
          if (isRecordingRef.current) {
            toast.error(
              translate('Microphone fallback failed for {device}: {error}', { device: device_name, error: String(error) }),
              { duration: 8000 }
            );
          }
        });
        if (cancelled) { fnFailed(); return; }
        unlistenFailed = fnFailed;

        const fnUnavailable = await recordingService.onMicUnavailable(() => {
          console.log('[RecordingStateContext] mic-unavailable');
          toast.error(
            translate('No microphone available — recording system audio only.'),
            { duration: 8000 }
          );
        });
        if (cancelled) { fnUnavailable(); return; }
        unlistenMicUnavailable = fnUnavailable;

        const fnExhausted = await recordingService.onMicRecoveryExhausted(({ device_name }) => {
          console.error('[RecordingStateContext] mic-recovery-exhausted →', device_name);
          if (isRecordingRef.current) {
            toast.error(
              translate("Microphone '{device}' could not be recovered — recording continues without a microphone. Stop and restart to fix.", { device: device_name }),
              { duration: 10000 }
            );
          }
        });
        if (cancelled) { fnExhausted(); return; }
        unlistenExhausted = fnExhausted;
      } catch (e) {
        console.error('[RecordingStateContext] Failed to set up hot-swap listeners:', e);
      }
    };

    setup();

    return () => {
      cancelled = true;
      unlistenSwitched?.();
      unlistenFailed?.();
      unlistenMicUnavailable?.();
      unlistenExhausted?.();
    };
  }, []);

  /**
   * Initial sync on mount - CRITICAL for fixing refresh desync bug
   * If backend is recording but UI state is false, this will correct it
   */
  useEffect(() => {
    console.log('[RecordingStateContext] Initial mount - syncing with backend');
    syncWithBackend();
  }, []);

  const contextValue = useMemo(() => ({
    ...state,
    setStatus,
    isStopping: state.status === RecordingStatus.STOPPING,
    isProcessing: state.status === RecordingStatus.PROCESSING_TRANSCRIPTS,
    isSaving: state.status === RecordingStatus.SAVING,
    isStartingRecording: state.status === RecordingStatus.STARTING,
  }), [state, setStatus]);

  return (
    <RecordingStateContext.Provider value={contextValue}>
      {children}
    </RecordingStateContext.Provider>
  );
}
