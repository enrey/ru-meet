import { useState, useEffect, useCallback, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen, UnlistenFn } from '@tauri-apps/api/event';
import { applyPinnedSummaryLanguageToMeeting } from '@/lib/summary-language-preferences';
import { toast } from 'sonner';
import { translate } from '@/lib/i18n';

export interface AudioFileInfo {
  path: string;
  filename: string;
  duration_seconds: number;
  size_bytes: number;
  format: string;
}

export interface ImportProgress {
  stage: string;
  progress_percentage: number;
  message: string;
}

export interface ImportResult {
  meeting_id: string;
  title: string;
  segments_count: number;
  duration_seconds: number;
  source_path?: string;
}

export interface ImportError {
  error: string;
  source_path?: string;
}

export interface ImportLogLine {
  elapsed_seconds: number;
  level: 'info' | 'warn' | 'error';
  message: string;
}

/**
 * Cap on retained log lines. A multi-hour import emits one line per speech
 * segment, so this is unbounded in principle; keeping the tail is what matters
 * because the stage breakdown is written last.
 */
const MAX_LOG_LINES = 5000;

export type ImportStatus = 'idle' | 'validating' | 'processing' | 'complete' | 'error';

export interface UseImportAudioOptions {
  onComplete?: (result: ImportResult) => void;
  onError?: (error: string) => void;
  onBackgroundComplete?: () => void;
}

export interface UseImportAudioReturn {
  status: ImportStatus;
  fileInfo: AudioFileInfo | null;
  progress: ImportProgress | null;
  logs: ImportLogLine[];
  error: string | null;
  isProcessing: boolean;
  isBusy: boolean;
  selectFiles: () => Promise<string[]>;
  validateFile: (path: string) => Promise<AudioFileInfo | null>;
  startImport: (
    sourcePath: string,
    title: string,
    language?: string | null,
    model?: string | null,
    provider?: string | null
  ) => Promise<void>;
  cancelImport: () => Promise<void>;
  reset: () => void;
}

export function useImportAudio({
  onComplete,
  onError,
  onBackgroundComplete,
}: UseImportAudioOptions = {}): UseImportAudioReturn {
  const [status, setStatus] = useState<ImportStatus>('idle');
  const [fileInfo, setFileInfo] = useState<AudioFileInfo | null>(null);
  const [progress, setProgress] = useState<ImportProgress | null>(null);
  const [logs, setLogs] = useState<ImportLogLine[]>([]);
  const [error, setError] = useState<string | null>(null);

  const onCompleteRef = useRef(onComplete);
  const onErrorRef = useRef(onError);
  useEffect(() => { onCompleteRef.current = onComplete; }, [onComplete]);
  useEffect(() => { onErrorRef.current = onError; }, [onError]);
  const onBackgroundCompleteRef = useRef(onBackgroundComplete);
  useEffect(() => { onBackgroundCompleteRef.current = onBackgroundComplete; }, [onBackgroundComplete]);

  const activeSourceRef = useRef<string | null>(null);

  const isCancelledRef = useRef(false);

  useEffect(() => {
    const unlisteners: UnlistenFn[] = [];
    const cleanedUpRef = { current: false };

    const setupListeners = async () => {
      const unlistenProgress = await listen<ImportProgress>(
        'import-progress',
        (event) => {
          if (isCancelledRef.current || !activeSourceRef.current) return;
          setProgress(event.payload);
          setStatus('processing');
        }
      );
      if (cleanedUpRef.current) {
        unlistenProgress();
        return;
      }
      unlisteners.push(unlistenProgress);

      const unlistenLog = await listen<ImportLogLine>(
        'import-log',
        (event) => {
          if (isCancelledRef.current || !activeSourceRef.current) return;
          setLogs((prev) => {
            const next = [...prev, event.payload];
            return next.length > MAX_LOG_LINES
              ? next.slice(next.length - MAX_LOG_LINES)
              : next;
          });
        }
      );
      if (cleanedUpRef.current) {
        unlistenLog();
        unlisteners.forEach(u => u());
        return;
      }
      unlisteners.push(unlistenLog);

      const unlistenComplete = await listen<ImportResult>(
        'import-complete',
        async (event) => {
          const isOwn = event.payload.source_path === activeSourceRef.current;
          if (isOwn && isCancelledRef.current) {
            activeSourceRef.current = null;
            return;
          }

          if (isOwn) {
            activeSourceRef.current = null;
            setStatus('complete');
            setProgress(null);
          }
          try {
            await applyPinnedSummaryLanguageToMeeting(event.payload.meeting_id);
          } catch (error) {
            console.warn('Failed to apply pinned summary language to imported meeting:', error);
            toast.warning(translate('Could not apply default summary language'), {
              description: translate('The imported meeting was saved, but the default summary language was not applied.'),
            });
          }
          if (isOwn) {
            onCompleteRef.current?.(event.payload);
          } else {
            onBackgroundCompleteRef.current?.();
          }
        }
      );
      if (cleanedUpRef.current) {
        unlistenComplete();
        unlisteners.forEach(u => u());
        return;
      }
      unlisteners.push(unlistenComplete);

      const unlistenError = await listen<ImportError>(
        'import-error',
        async (event) => {
          const isOwn = event.payload.source_path === activeSourceRef.current;
          if (!isOwn) {
            const name = event.payload.source_path?.split(/[\\/]/).pop() ?? '';
            toast.error(translate('Could not import {name}', { name }), { description: event.payload.error });
            return;
          }
          activeSourceRef.current = null;
          if (isCancelledRef.current) return;
          setStatus('error');
          setError(event.payload.error);
          onErrorRef.current?.(event.payload.error);
        }
      );
      if (cleanedUpRef.current) {
        unlistenError();
        unlisteners.forEach(u => u());
        return;
      }
      unlisteners.push(unlistenError);
    };

    setupListeners();

    return () => {
      cleanedUpRef.current = true;
      unlisteners.forEach((unlisten) => unlisten());
    };
  }, []);

  const selectFiles = useCallback(async (): Promise<string[]> => {
    setStatus('validating');
    setError(null);

    try {
      const paths = await invoke<string[]>('select_audio_files_command');
      setStatus('idle');
      return paths;
    } catch (err: any) {
      setStatus('error');
      const errorMsg = typeof err === 'string' ? err : (err?.message || String(err) || translate('Failed to validate file'));
      setError(errorMsg);
      onErrorRef.current?.(errorMsg);
      return [];
    }
  }, []);

  const validateFile = useCallback(async (path: string): Promise<AudioFileInfo | null> => {
    setStatus('validating');
    setError(null);

    try {
      const result = await invoke<AudioFileInfo>('validate_audio_file_command', { path });
      setFileInfo(result);
      setStatus('idle');
      return result;
    } catch (err: any) {
      setStatus('error');
      const errorMsg = typeof err === 'string' ? err : (err?.message || String(err) || translate('Failed to validate file'));
      setError(errorMsg);
      onErrorRef.current?.(errorMsg);
      return null;
    }
  }, []);

  const startImport = useCallback(
    async (
      sourcePath: string,
      title: string,
      language?: string | null,
      model?: string | null,
      provider?: string | null
    ) => {
      isCancelledRef.current = false;
      activeSourceRef.current = sourcePath;
      setStatus('processing');
      setError(null);
      setProgress(null);
      setLogs([]);

      try {

        await invoke('start_import_audio_command', {
          sourcePath,
          title,
          language: language || null,
          model: model || null,
          provider: provider || null,
        });
      } catch (err: any) {
        activeSourceRef.current = null;
        setStatus('error');
        const errorMsg = typeof err === 'string' ? err : (err?.message || String(err) || translate('Failed to start import'));
        setError(errorMsg);

        onErrorRef.current?.(errorMsg);
      }
    },
    [fileInfo]
  );

  const cancelImport = useCallback(async () => {
    isCancelledRef.current = true;
    try {
      await invoke('cancel_import_command');
      setStatus('idle');
      setProgress(null);
    } catch (err: any) {
      console.error('Failed to cancel import:', err);
    }
  }, []);

  const reset = useCallback(() => {
    isCancelledRef.current = false;
    setStatus('idle');
    setFileInfo(null);
    setProgress(null);
    setLogs([]);
    setError(null);
  }, []);

  return {
    status,
    fileInfo,
    progress,
    logs,
    error,
    isProcessing: status === 'processing',
    isBusy: status === 'processing' || status === 'validating',
    selectFiles,
    validateFile,
    startImport,
    cancelImport,
    reset,
  };
}
