'use client';

import React, { useEffect, useState, useCallback } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import { X, Check, Loader2, ArrowBigDownDash } from 'lucide-react';
import { getDownloadTotalMb } from '@/lib/onboarding-summary-model';
import { ParakeetAPI, type ParakeetDownloadProgressEvent } from '@/lib/parakeet';
import { translate as t } from '@/lib/i18n';

interface DownloadProgress {
  kind: 'parakeet' | 'summary';
  modelName: string;
  displayName: string;
  progress: number;
  downloadedMb: number;
  totalMb: number;
  speedMbps: number;
  status: 'downloading' | 'completed' | 'error' | 'cancelled';
  unitLabel?: string;
  error?: string;
}

function categorizeError(error: string): string {
  const lowerError = error.toLowerCase();

  if (lowerError.includes('network') ||
    lowerError.includes('connection') ||
    lowerError.includes('timeout') ||
    lowerError.includes('failed to start download')) {
    return t('Network error - Check your internet connection');
  }

  if (lowerError.includes('status:') || lowerError.includes('http')) {
    return t('Server error - Download temporarily unavailable');
  }

  if (lowerError.includes('disk') ||
    lowerError.includes('write') ||
    lowerError.includes('file')) {
    return t('Storage error - Check available disk space');
  }

  if (lowerError.includes('invalid') || lowerError.includes('validation')) {
    return t('File validation failed - Please retry download');
  }

  return error;
}

function DownloadToastContent({ download }: { download: DownloadProgress }) {
  const [isCancelling, setIsCancelling] = useState(false);
  const isComplete = download.status === 'completed';
  const hasError = download.status === 'error';
  const isCancelled = download.status === 'cancelled';
  const unitLabel = t(download.unitLabel ?? 'MB');

  const cancel = async () => {
    setIsCancelling(true);
    try {
      if (download.kind === 'parakeet') {
        await ParakeetAPI.cancelDownload(download.modelName);
      } else {
        await invoke('builtin_ai_cancel_download', { modelName: download.modelName });
      }
    } catch (error) {
      setIsCancelling(false);
      toast.error(t('Failed to cancel download'), { description: String(error) });
    }
  };

  return (
    <div className="flex items-center gap-3 w-full max-w-sm bg-white rounded-lg shadow-lg border border-slate-200 p-3 relative">

      <div className={`flex-shrink-0 w-8 h-8 rounded-full flex items-center justify-center ${isComplete ? 'bg-green-100' : hasError ? 'bg-red-100' : isCancelled ? 'bg-slate-100' : 'bg-slate-100'
        }`}>
        {isComplete ? (
          <Check className="w-4 h-4 text-green-600" />
        ) : hasError ? (
          <X className="w-4 h-4 text-red-600" />
        ) : isCancelled ? (
          <X className="w-4 h-4 text-slate-600" />
        ) : (
          <ArrowBigDownDash className="size-5 text-slate-600 " />
        )}
      </div>

      <div className="flex-1 min-w-0">
        <div className="flex items-center justify-between gap-2 mb-1">
          <p className="text-sm font-medium text-slate-900 truncate">
            {download.displayName}
          </p>
          {download.status === 'downloading' && (
            <button
              type="button"
              onClick={cancel}
              disabled={isCancelling}
              title={t(isCancelling ? 'Cancelling…' : 'Cancel download')}
              aria-label={t(isCancelling ? 'Cancelling…' : 'Cancel download')}
              className="shrink-0 rounded p-1 text-slate-500 hover:bg-slate-100 hover:text-slate-900 focus-visible:outline focus-visible:outline-offset-2 disabled:opacity-50"
            >
              {isCancelling ? <Loader2 className="size-4 animate-spin" /> : <X className="size-4" />}
            </button>
          )}
        </div>

        {hasError ? (
          <p className="text-xs text-red-600">{download.error || t('Download failed')}</p>
        ) : isComplete ? (
          <p className="text-xs text-green-600">{t('Download complete')}</p>
        ) : isCancelled ? (
          <p className="text-xs text-slate-600">{t('Download cancelled')}</p>
        ) : (
          <>
            <div className="w-full h-1.5 bg-slate-200 rounded-full overflow-hidden mb-1.5">
              <div
                className="h-full bg-slate-900 rounded-full transition-all duration-300"
                style={{ width: `${download.progress}%` }}
              />
            </div>

            <div className="flex items-center justify-between text-xs text-slate-500">
              <span>
                {download.downloadedMb.toFixed(1)} / {download.totalMb.toFixed(1)} {unitLabel}
              </span>
              <span className="flex items-center gap-1">
                {download.speedMbps > 0 && (
                  <span>{download.speedMbps.toFixed(1)} {unitLabel}/{t('s')}</span>
                )}
                <span className="text-slate-900 font-medium">
                  {Math.round(download.progress)}%
                </span>
              </span>
            </div>
          </>
        )}
      </div>
    </div>
  );
}

export function useDownloadProgressToast() {
  const [downloads, setDownloads] = useState<Map<string, DownloadProgress>>(new Map());

  const updateDownload = useCallback((modelName: string, data: DownloadProgress) => {
    setDownloads((prev) => {
      const updated = new Map(prev);
      updated.set(modelName, data);
      return updated;
    });
  }, []);

  const cleanupDownload = useCallback((modelName: string, delay: number = 4000) => {
    setTimeout(() => {
      setDownloads((prev) => {
        if (prev.get(modelName)?.status === 'downloading') return prev;
        const updated = new Map(prev);
        updated.delete(modelName);
        return updated;
      });
    }, delay);
  }, []);

  const showDownloadToast = useCallback((download: DownloadProgress) => {
    const toastId = `download-${download.modelName}`;

    const getDuration = () => {
      switch (download.status) {
        case 'completed': return 3000;
        case 'cancelled': return 5000;
        case 'error': return 10000;
        case 'downloading': return Infinity;
      }
    };

    toast.custom(
      () => <DownloadToastContent key={download.status} download={download} />,
      {
        position: 'top-right',
        id: toastId,
        duration: getDuration(),
      }
    );
  }, []);

  useEffect(() => {
    downloads.forEach(showDownloadToast);
  }, [downloads, showDownloadToast]);

  useEffect(() => {
    const unlistenProgress = listen<ParakeetDownloadProgressEvent>(
      'parakeet-model-download-progress',
      (event) => {
        const { modelName, progress, downloaded_mb, total_mb, speed_mbps, status } = event.payload;
        const downloadData: DownloadProgress = {
          kind: 'parakeet',
          modelName,
          displayName: t('Transcription Model (Parakeet)'),
          progress,
          downloadedMb: downloaded_mb ?? 0,
          totalMb: total_mb ?? 670,
          speedMbps: speed_mbps ?? 0,
          status: status === 'cancelled'
            ? 'cancelled'
            : status === 'completed'
              ? 'completed'
              : 'downloading',
        };

        updateDownload(modelName, downloadData);
        if (downloadData.status === 'cancelled') {
          cleanupDownload(modelName, 6000);
        }
      }
    );

    const unlistenComplete = listen<{ modelName: string }>(
      'parakeet-model-download-complete',
      (event) => {
        const { modelName } = event.payload;
        const downloadData: DownloadProgress = {
          kind: 'parakeet',
          modelName,
          displayName: t('Transcription Model (Parakeet)'),
          progress: 100,
          downloadedMb: 670,
          totalMb: 670,
          speedMbps: 0,
          status: 'completed',
        };
        updateDownload(modelName, downloadData);
        cleanupDownload(modelName, 4000);
      }
    );

    const unlistenError = listen<{ modelName: string; error: string }>(
      'parakeet-model-download-error',
      (event) => {
        const { modelName, error } = event.payload;
        const downloadData: DownloadProgress = {
          kind: 'parakeet',
          modelName,
          displayName: t('Transcription Model (Parakeet)'),
          progress: 0,
          downloadedMb: 0,
          totalMb: 670,
          speedMbps: 0,
          status: 'error',
          error: categorizeError(error),
        };
        updateDownload(modelName, downloadData);
        cleanupDownload(modelName, 11000);
      }
    );

    return () => {
      unlistenProgress.then((fn) => fn());
      unlistenComplete.then((fn) => fn());
      unlistenError.then((fn) => fn());
    };
  }, [updateDownload, cleanupDownload]);

  useEffect(() => {
    const unlisten = listen<{
      model: string;
      progress: number;
      downloaded_mb?: number;
      total_mb?: number;
      speed_mbps?: number;
      status: string;
      error?: string;
    }>('builtin-ai-download-progress', (event) => {
      const { model, progress, downloaded_mb, total_mb, speed_mbps, status, error } = event.payload;

      const downloadData: DownloadProgress = {
        kind: 'summary',
        modelName: model,
        displayName: t('Summary Model ({model})', { model }),
        progress: progress ?? 0,
        downloadedMb: downloaded_mb ?? 0,
        totalMb: getDownloadTotalMb(total_mb, model),
        speedMbps: speed_mbps ?? 0,
        unitLabel: 'MiB',
        status: status === 'completed'
          ? 'completed'
          : status === 'cancelled'
            ? 'cancelled'
            : status === 'error'
              ? 'error'
              : 'downloading',
        error: status === 'error' ? categorizeError(error || t('Download failed')) : undefined,
      };

      updateDownload(model, downloadData);

      if (downloadData.status === 'completed') {
        cleanupDownload(model, 4000);
      } else if (downloadData.status === 'error') {
        cleanupDownload(model, 11000);
      } else if (downloadData.status === 'cancelled') {
        cleanupDownload(model, 6000);
      }
    });

    return () => {
      unlisten.then((fn) => fn());
    };
  }, [updateDownload, cleanupDownload]);

  return { downloads };
}

export function DownloadProgressToastProvider() {
  useDownloadProgressToast();
  return null;
}
