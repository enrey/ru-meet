import React, { useState, useEffect, useCallback, useMemo, useRef } from 'react';
import {
  Upload,
  Globe,
  Loader2,
  AlertCircle,
  CheckCircle2,
  X,
  Cpu,
  FileAudio,
  Clock,
  HardDrive,
  ChevronDown,
  ChevronUp,
  ClipboardCopy,
} from 'lucide-react';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '../ui/dialog';
import { Button } from '../ui/button';
import { Input } from '../ui/input';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '../ui/select';
import { toast } from 'sonner';
import { useConfig } from '@/contexts/ConfigContext';
import { useImportAudio, ImportResult } from '@/hooks/useImportAudio';
import { useImportBatch } from '@/hooks/useImportBatch';
import { ImportBatchList } from './ImportBatchList';
import { useRouter } from 'next/navigation';
import { useSidebar } from '../Sidebar/SidebarProvider';
import { LANGUAGES } from '@/constants/languages';
import { useTranscriptionModels, ModelOption } from '@/hooks/useTranscriptionModels';
import { gigaamModel } from '@/lib/gigaam-models';
import { translate, useI18n } from '@/lib/i18n';


interface ImportAudioDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  preselectedFiles?: string[];
  onComplete?: () => void;
}

function formatDuration(seconds: number): string {
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  const secs = Math.floor(seconds % 60);

  if (hours > 0) {
    return `${hours}:${minutes.toString().padStart(2, '0')}:${secs.toString().padStart(2, '0')}`;
  }
  return `${minutes}:${secs.toString().padStart(2, '0')}`;
}

function formatFileSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} ${translate('B')}`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} ${translate('KB')}`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} ${translate('MB')}`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(1)} ${translate('GB')}`;
}

export function ImportAudioDialog({
  open,
  onOpenChange,
  preselectedFiles,
  onComplete,
}: ImportAudioDialogProps) {
  const router = useRouter();
  const { t } = useI18n();
  const { refetchMeetings } = useSidebar();
  const { selectedLanguage, transcriptModelConfig } = useConfig();

  const [title, setTitle] = useState('');
  const [selectedLang, setSelectedLang] = useState(selectedLanguage || 'auto');
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [titleModifiedByUser, setTitleModifiedByUser] = useState(false);
  const [showLog, setShowLog] = useState(false);
  const [completedResult, setCompletedResult] = useState<ImportResult | null>(null);
  const [isQueueing, setIsQueueing] = useState(false);
  const batch = useImportBatch();
  const { load: loadBatch, clear: clearBatch } = batch;

  const [closeOnFinish, setCloseOnFinish] = useState(true);
  const closeOnFinishRef = useRef(closeOnFinish);
  useEffect(() => {
    closeOnFinishRef.current = closeOnFinish;
  }, [closeOnFinish]);

  const logTextareaRef = useRef<HTMLTextAreaElement>(null);

  const prevOpenRef = useRef(false);

  const {
    availableModels,
    selectedModelKey,
    setSelectedModelKey,
    loadingModels,
    fetchModels,
    resetSelection,
  } = useTranscriptionModels(transcriptModelConfig);

  const handleImportComplete = useCallback((result: ImportResult) => {
    toast.success(translate('Import complete! {count} segments created.', { count: result.segments_count }));
    setCompletedResult(result);

    refetchMeetings();
    onComplete?.();

    if (closeOnFinishRef.current) {
      onOpenChange(false);
      router.push(`/meeting-details?id=${result.meeting_id}`);
    }
  }, [router, refetchMeetings, onComplete, onOpenChange]);

  const handleImportError = useCallback((error: string) => {
    toast.error(translate('Import failed'), { description: error });
  }, []);

  const {
    status,
    fileInfo,
    progress,
    logs,
    error,
    isProcessing,
    isBusy,
    selectFiles,
    validateFile,
    startImport,
    cancelImport,
    reset,
  } = useImportAudio({
    onComplete: handleImportComplete,
    onError: handleImportError,
    onBackgroundComplete: refetchMeetings,
  });

  const takeFiles = useCallback(async (paths: string[]) => {
    if (paths.length > 1) {
      await loadBatch(paths);
      return;
    }
    if (paths.length === 0) return;
    clearBatch();
    const info = await validateFile(paths[0]);
    if (info) {
      setTitle(info.filename);
    }
  }, [loadBatch, clearBatch, validateFile]);

  useEffect(() => {
    const wasOpen = prevOpenRef.current;
    prevOpenRef.current = open;

    if (open && !wasOpen) {
      reset();
      resetSelection();
      setTitle('');
      setTitleModifiedByUser(false);
      setSelectedLang(selectedLanguage || 'auto');
      setShowAdvanced(false);
      setShowLog(false);
      setCloseOnFinish(true);
      setCompletedResult(null);

      clearBatch();
      if (preselectedFiles?.length) {
        void takeFiles(preselectedFiles);
      }

      fetchModels();
    }
  }, [open, preselectedFiles, selectedLanguage, transcriptModelConfig, reset, resetSelection, takeFiles, clearBatch, fetchModels]);

  useEffect(() => {
    if (fileInfo && !title && !titleModifiedByUser) {
      setTitle(fileInfo.filename);
    }
  }, [fileInfo, title, titleModifiedByUser]);

  const selectedModel = useMemo((): ModelOption | undefined => {
    if (!selectedModelKey) return undefined;
    const colonIndex = selectedModelKey.indexOf(':');
    if (colonIndex === -1) return undefined;
    const provider = selectedModelKey.slice(0, colonIndex);
    const name = selectedModelKey.slice(colonIndex + 1);
    return availableModels.find((m) => m.provider === provider && m.name === name);
  }, [selectedModelKey, availableModels]);
  const isParakeetModel = selectedModel?.provider === 'parakeet';
  const isGigaAMModel = selectedModel?.provider === 'gigaam';
  const hasFixedLanguage = isParakeetModel || isGigaAMModel;

  useEffect(() => {
    if (hasFixedLanguage && selectedLang !== 'auto') {
      setSelectedLang('auto');
    }
  }, [hasFixedLanguage, selectedLang]);

  const isComplete = status === 'complete';
  const hasLog = logs.length > 0 && (isProcessing || isComplete || !!error);

  const logText = useMemo(
    () =>
      logs
        .map((line) => {
          const stamp = line.elapsed_seconds.toFixed(1).padStart(7, ' ');
          const prefix = line.level === 'info' ? '' : `${line.level.toUpperCase()}: `;
          return `[${stamp}s] ${prefix}${line.message}`;
        })
        .join('\n'),
    [logs]
  );

  useEffect(() => {
    const element = logTextareaRef.current;
    if (!element || !showLog) return;
    const distanceFromBottom = element.scrollHeight - element.scrollTop - element.clientHeight;
    if (distanceFromBottom < 80) {
      element.scrollTop = element.scrollHeight;
    }
  }, [logText, showLog]);

  const handleCopyLog = async () => {
    try {
      await navigator.clipboard.writeText(logText);
      toast.success(t('Log copied to clipboard'));
    } catch {
      toast.error(t('Could not copy the log'));
    }
  };

  const handleSelectFile = async () => {
    await takeFiles(await selectFiles());
  };

  const isBatch = batch.files.length > 0;
  const chosenLanguage = hasFixedLanguage || selectedLang === 'auto' ? null : selectedLang;

  const handleQueueBatch = async () => {
    setIsQueueing(true);
    try {
      const count = await batch.queue(chosenLanguage, selectedModel?.name || null, selectedModel?.provider || null);
      toast.success(t('{count} files queued for import', { count }), {
        action: { label: t('Tasks'), onClick: () => router.push('/tasks') },
      });
      onOpenChange(false);
    } catch (reason) {
      toast.error(t('Import failed'), { description: String(reason) });
    } finally {
      setIsQueueing(false);
    }
  };

  const handleStartImport = async () => {
    if (!fileInfo) return;

    await startImport(
      fileInfo.path,
      title || fileInfo.filename,
      chosenLanguage,
      selectedModel?.name || null,
      selectedModel?.provider || null
    );
  };

  const handleCancel = async () => {
    if (isProcessing) {
      await cancelImport();
      toast.info(t('Import cancelled'));
    }
    onOpenChange(false);
  };

  const handleOpenChange = (newOpen: boolean) => {
    if (!newOpen && isProcessing) {
      return;
    }
    onOpenChange(newOpen);
  };

  const handleEscapeKeyDown = (event: KeyboardEvent) => {
    if (isProcessing) {
      event.preventDefault();
    }
  };

  const handleInteractOutside = (event: Event) => {
    if (isProcessing) {
      event.preventDefault();
    }
  };

  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <DialogContent
        className={showLog ? 'sm:max-w-[760px]' : 'sm:max-w-[500px]'}
        onEscapeKeyDown={handleEscapeKeyDown}
        onInteractOutside={handleInteractOutside}
      >
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            {isProcessing ? (
              <>
                <Loader2 className="h-5 w-5 animate-spin text-indigo-600" />
                {t('Importing Audio...')}
              </>
            ) : error ? (
              <>
                <AlertCircle className="h-5 w-5 text-red-600" />
                {t('Import Failed')}
              </>
            ) : status === 'complete' ? (
              <>
                <CheckCircle2 className="h-5 w-5 text-green-600" />
                {t('Import Complete')}
              </>
            ) : (
              <>
                <Upload className="h-5 w-5 text-indigo-600" />
                {isBatch ? t('Import Audio Files') : t('Import Audio File')}
              </>
            )}
          </DialogTitle>
          <DialogDescription>
            {isProcessing
              ? t(progress?.message || 'Processing audio...')
              : error
              ? t('An error occurred during import')
              : isComplete
              ? t('The meeting has been created. Review the log below, or open it.')
              : t('Import an audio file to create a new meeting with transcripts')}
          </DialogDescription>
        </DialogHeader>

        <div className="space-y-4 py-4">
          {!isProcessing && !error && !isComplete && (
            <>
              {isBatch ? (
                <ImportBatchList files={batch.files} formatDuration={formatDuration} onRemove={batch.remove} />
              ) : fileInfo ? (
                <div className="bg-slate-50 rounded-lg p-4 space-y-3">
                  <div className="flex items-start gap-3">
                    <FileAudio className="h-8 w-8 text-indigo-600 flex-shrink-0" />
                    <div className="flex-1 min-w-0">
                      <p className="font-medium text-slate-900 truncate">{fileInfo.filename}</p>
                      <div className="flex items-center gap-4 text-sm text-slate-500 mt-1">
                        <span className="flex items-center gap-1">
                          <Clock className="h-3.5 w-3.5" />
                          {formatDuration(fileInfo.duration_seconds)}
                        </span>
                        <span className="flex items-center gap-1">
                          <HardDrive className="h-3.5 w-3.5" />
                          {formatFileSize(fileInfo.size_bytes)}
                        </span>
                        <span className="text-indigo-600 font-medium">{fileInfo.format}</span>
                      </div>
                    </div>
                  </div>

                  <div className="space-y-1">
                    <label className="text-sm font-medium text-slate-700">{t('Meeting Title')}</label>
                    <Input
                      value={title}
                      onChange={(e) => {
                        setTitle(e.target.value);
                        setTitleModifiedByUser(true);
                      }}
                      placeholder={t('Enter meeting title')}
                    />
                  </div>

                  <Button variant="outline" size="sm" onClick={handleSelectFile} className="w-full">
                    {t('Choose Different File')}
                  </Button>
                </div>
              ) : (
                <div className="border-2 border-dashed border-slate-300 rounded-lg p-8 text-center">
                  <FileAudio className="h-12 w-12 text-slate-400 mx-auto mb-4" />
                  <Button onClick={handleSelectFile} disabled={status === 'validating'}>
                    {status === 'validating' ? (
                      <>
                        <Loader2 className="h-4 w-4 mr-2 animate-spin" />
                        {t('Validating...')}
                      </>
                    ) : (
                      <>
                        <Upload className="h-4 w-4 mr-2" />
                        {t('Select Audio Files')}
                      </>
                    )}
                  </Button>
                  <p className="text-sm text-slate-500 mt-2">MP4, WAV, MP3, FLAC, OGG, MKV, WebM, WMA</p>
                </div>
              )}

              {(fileInfo || isBatch) && (
                <div className="border rounded-lg">
                  <button
                    onClick={() => setShowAdvanced(!showAdvanced)}
                    className="w-full flex items-center justify-between p-3 text-sm font-medium text-slate-700 hover:bg-slate-50"
                  >
                    <span>{t('Advanced Options')}</span>
                    {showAdvanced ? (
                      <ChevronUp className="h-4 w-4" />
                    ) : (
                      <ChevronDown className="h-4 w-4" />
                    )}
                  </button>

                  {showAdvanced && (
                    <div className="p-3 pt-0 space-y-4 border-t">
                      {!hasFixedLanguage ? (
                        <div className="space-y-2">
                          <div className="flex items-center gap-2">
                            <Globe className="h-4 w-4 text-muted-foreground" />
                            <span className="text-sm font-medium">{t('Language')}</span>
                          </div>
                          <Select value={selectedLang} onValueChange={setSelectedLang}>
                            <SelectTrigger className="w-full">
                              <SelectValue placeholder={t('Select language')} />
                            </SelectTrigger>
                            <SelectContent className="max-h-60">
                              {LANGUAGES.map((lang) => (
                                <SelectItem key={lang.code} value={lang.code}>
                                  {t(lang.name)}
                                </SelectItem>
                              ))}
                            </SelectContent>
                          </Select>
                        </div>
                      ) : (
                        <div className="space-y-2">
                          <div className="flex items-center gap-2">
                            <Globe className="h-4 w-4 text-muted-foreground" />
                            <span className="text-sm font-medium">{t('Language')}</span>
                          </div>
                          <p className="text-xs text-muted-foreground">
                            {isGigaAMModel ? t(gigaamModel(selectedModel?.name).languages) : t("Language selection isn't supported for Parakeet. It always uses automatic detection.")}
                          </p>
                        </div>
                      )}

                      {availableModels.length > 0 && (
                        <div className="space-y-2">
                          <div className="flex items-center gap-2">
                            <Cpu className="h-4 w-4 text-muted-foreground" />
                            <span className="text-sm font-medium">{t('Model')}</span>
                          </div>
                          <Select
                            value={selectedModelKey}
                            onValueChange={setSelectedModelKey}
                            disabled={loadingModels}
                          >
                            <SelectTrigger className="w-full">
                              <SelectValue placeholder={loadingModels ? t('Loading models...') : t('Select model')} />
                            </SelectTrigger>
                            <SelectContent>
                              {availableModels.map((model) => (
                                <SelectItem
                                  key={`${model.provider}:${model.name}`}
                                  value={`${model.provider}:${model.name}`}
                                >
                                  {model.displayName} ({Math.round(model.size_mb)} {t('MB')})
                                </SelectItem>
                              ))}
                            </SelectContent>
                          </Select>
                        </div>
                      )}
                    </div>
                  )}
                </div>
              )}
            </>
          )}

          {isProcessing && progress && (
            <div className="space-y-2">
              <div className="relative">
                <div className="w-full bg-slate-200 rounded-full h-3">
                  <div
                    className="bg-indigo-500 h-3 rounded-full transition-all duration-300 ease-out"
                    style={{ width: `${Math.min(progress.progress_percentage, 100)}%` }}
                  />
                </div>
                <div className="flex justify-between text-xs text-slate-600 mt-1">
                  <span>{t(progress.stage)}</span>
                  <span>{Math.round(progress.progress_percentage)}%</span>
                </div>
              </div>
              <p className="text-sm text-muted-foreground text-center">{t(progress.message)}</p>
            </div>
          )}

          {isComplete && completedResult && (
            <div className="bg-green-50 border border-green-200 rounded-lg p-3">
              <p className="text-sm text-green-800">
                {t('Created “{title}” with {count} transcript segments from {duration} of audio.', {
                  title: completedResult.title,
                  count: completedResult.segments_count,
                  duration: formatDuration(completedResult.duration_seconds),
                })}
              </p>
            </div>
          )}

          {hasLog && (
            <div className="space-y-2">
              <div className="flex items-center justify-between gap-4">
                <button
                  type="button"
                  onClick={() => setShowLog(!showLog)}
                  className="flex items-center gap-1.5 text-sm font-medium text-indigo-600 hover:text-indigo-700"
                >
                  {showLog ? (
                    <ChevronUp className="h-4 w-4" />
                  ) : (
                    <ChevronDown className="h-4 w-4" />
                  )}
                  {t('Real-time log...')} ({logs.length})
                </button>

                <label className="flex items-center gap-2 text-sm text-slate-600 cursor-pointer select-none">
                  <input
                    type="checkbox"
                    checked={closeOnFinish}
                    onChange={(e) => setCloseOnFinish(e.target.checked)}
                    disabled={!isProcessing}
                  />
                  {t('Close on finish')}
                </label>
              </div>

              {showLog && (
                <div className="space-y-2">
                  <textarea
                    ref={logTextareaRef}
                    readOnly
                    value={logText}
                    spellCheck={false}
                    wrap="off"
                    className="w-full h-64 rounded-md border border-input bg-slate-50 px-3 py-2 font-mono text-xs leading-relaxed text-slate-800 overflow-auto focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring"
                  />
                  <Button variant="outline" size="sm" onClick={handleCopyLog}>
                    <ClipboardCopy className="h-3.5 w-3.5 mr-2" />
                    {t('Copy log')}
                  </Button>
                </div>
              )}
            </div>
          )}

          {error && (
            <div className="bg-red-50 border border-red-200 rounded-lg p-3">
              <p className="text-sm text-red-800">{error}</p>
            </div>
          )}
        </div>

        <DialogFooter>
          {!isProcessing && !error && !isComplete && (
            <>
              <Button variant="outline" onClick={() => onOpenChange(false)}>
                {t('Cancel')}
              </Button>
              <Button
                onClick={isBatch ? handleQueueBatch : handleStartImport}
                className="border border-indigo-600 bg-indigo-600 text-on-accent hover:bg-indigo-700"
                disabled={isBatch ? batch.isChecking || batch.readyCount === 0 || isQueueing : !fileInfo}
              >
                <Upload className="h-4 w-4 mr-2" />
                {isBatch ? t('Import {count} files', { count: batch.readyCount }) : t('Import')}
              </Button>
            </>
          )}
          {isComplete && completedResult && (
            <>
              <Button variant="outline" onClick={() => onOpenChange(false)}>
                {t('Close')}
              </Button>
              <Button
                className="border border-indigo-600 bg-indigo-600 text-on-accent hover:bg-indigo-700"
                onClick={() => {
                  onOpenChange(false);
                  router.push(`/meeting-details?id=${completedResult.meeting_id}`);
                }}
              >
                {t('Open Meeting')}
              </Button>
            </>
          )}
          {isProcessing && (
            <Button variant="outline" onClick={handleCancel}>
              <X className="h-4 w-4 mr-2" />
              {t('Cancel')}
            </Button>
          )}
          {error && (
            <>
              <Button variant="outline" onClick={() => onOpenChange(false)}>
                {t('Close')}
              </Button>
              <Button onClick={reset} variant="outline">
                {t('Try Again')}
              </Button>
            </>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
