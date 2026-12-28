'use client'

import './globals.css'
import TopNav from '@/components/TopNav'
import { TasksProvider } from '@/contexts/TasksContext'
import { SidebarProvider } from '@/components/Sidebar/SidebarProvider'
import MainContent from '@/components/MainContent'
import { Toaster, toast } from 'sonner'
import "sonner/dist/styles.css"
import { useState, useEffect, useCallback } from 'react'
import { listen, UnlistenFn } from '@tauri-apps/api/event'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { TooltipProvider } from '@/components/ui/tooltip'
import { RecordingStateProvider } from '@/contexts/RecordingStateContext'
import { OllamaDownloadProvider } from '@/contexts/OllamaDownloadContext'
import { TranscriptProvider } from '@/contexts/TranscriptContext'
import { ConfigProvider, useConfig } from '@/contexts/ConfigContext'
import { OnboardingProvider, useOnboarding } from '@/contexts/OnboardingContext'
import { OnboardingFlow } from '@/components/onboarding'
import { loadBetaFeatures } from '@/types/betaFeatures'
import { DownloadProgressToastProvider } from '@/components/shared/DownloadProgressToast'
import { UpdateCheckProvider } from '@/components/UpdateCheckProvider'
import { RecordingPostProcessingProvider } from '@/contexts/RecordingPostProcessingProvider'
import { ImportAudioDialog, ImportDropOverlay } from '@/components/ImportAudio'
import { ImportDialogProvider } from '@/contexts/ImportDialogContext'
import { TranscriptRecoveryProvider } from '@/contexts/TranscriptRecoveryContext'
import { isAudioExtension, getAudioFormatsDisplayList } from '@/constants/audioFormats'
import { DatabaseRecovery, type DatabaseStartupError } from '@/components/DatabaseRecovery'
import { I18nProvider, getLocale, translate as t } from '@/lib/i18n'
import { THEME_INIT_SCRIPT, useTheme } from '@/lib/theme'



function ConditionalImportDialog({
  showImportDialog,
  handleImportDialogClose,
  importFilePaths,
}: {
  showImportDialog: boolean;
  handleImportDialogClose: (open: boolean) => void;
  importFilePaths: string[];
}) {
  const { betaFeatures } = useConfig();

  if (!betaFeatures.importAudio) {
    return null;
  }

  return (
    <ImportAudioDialog
      open={showImportDialog}
      onOpenChange={handleImportDialogClose}
      preselectedFiles={importFilePaths}
    />
  );
}

/** First-run flow replayed on demand (Shift+click on Settings). */
function OnboardingPreview() {
  const { isPreview } = useOnboarding();
  return isPreview ? <OnboardingFlow onComplete={() => {}} /> : null;
}

export default function RootLayout({
  children,
}: {
  children: React.ReactNode
}) {
  const theme = useTheme()
  const [showOnboarding, setShowOnboarding] = useState(false)
  const [onboardingCompleted, setOnboardingCompleted] = useState(false)
  const [databaseStartupError, setDatabaseStartupError] = useState<DatabaseStartupError | null>()

  const [showDropOverlay, setShowDropOverlay] = useState(false)
  const [showImportDialog, setShowImportDialog] = useState(false)
  const [importFilePaths, setImportFilePaths] = useState<string[]>([])

  useEffect(() => {
    if (!isTauri()) {
      setDatabaseStartupError(null)
      return
    }

    invoke<DatabaseStartupError | null>('get_database_startup_error')
      .then(setDatabaseStartupError)
      .catch((error) => setDatabaseStartupError({ kind: 'unavailable', message: String(error) }))
  }, [])

  useEffect(() => {
    if (databaseStartupError !== null) return

    invoke<{ completed: boolean } | null>('get_onboarding_status')
      .then((status) => {
        const isComplete = status?.completed ?? false
        setOnboardingCompleted(isComplete)

        if (!isComplete) {
          console.log('[Layout] Onboarding not completed, showing onboarding flow')
          setShowOnboarding(true)
        } else {
          console.log('[Layout] Onboarding completed, showing main app')
        }
      })
      .catch((error) => {
        console.error('[Layout] Failed to check onboarding status:', error)
        setShowOnboarding(true)
        setOnboardingCompleted(false)
      })
  }, [databaseStartupError])

  useEffect(() => {
    if (process.env.NODE_ENV === 'production') {
      const handleContextMenu = (e: MouseEvent) => e.preventDefault();
      document.addEventListener('contextmenu', handleContextMenu);
      return () => document.removeEventListener('contextmenu', handleContextMenu);
    }
  }, []);
  useEffect(() => {
    if (!navigator.userAgent.includes('Mac')) return;
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'F12') return;
      event.preventDefault();
      invoke('open_devtools').catch(error => console.error('Could not open the console:', error));
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, []);
  useEffect(() => {
    if (databaseStartupError !== null) return;
    const unlisten = listen('request-recording-toggle', () => {
      console.log('[Layout] Received request-recording-toggle from tray');

      if (showOnboarding) {
        toast.error(t('Please complete setup first'), {
          description: t('You need to finish onboarding before you can start recording.')
        });
      } else {
        console.log('[Layout] Forwarding to start-recording-from-sidebar');
        window.dispatchEvent(new CustomEvent('start-recording-from-sidebar'));
      }
    });

    return () => {
      unlisten.then(fn => fn());
    };
  }, [databaseStartupError, showOnboarding]);

  const handleFileDrop = useCallback((paths: string[]) => {
    const betaFeatures = loadBetaFeatures();

    if (!betaFeatures.importAudio) {
      toast.error(t('Beta feature disabled'), {
        description: t('Enable "Import Audio" in Settings > Beta to use this feature.')
      });
      return;
    }

    const audioFiles = paths.filter(p => {
      const ext = p.split('.').pop()?.toLowerCase();
      return !!ext && isAudioExtension(ext);
    });

    if (audioFiles.length > 0) {
      if (audioFiles.length < paths.length) {
        toast.info(t('Some files were skipped'), {
          description: t('Supported formats: {formats}', { formats: getAudioFormatsDisplayList() })
        });
      }
      setImportFilePaths(audioFiles);
      setShowImportDialog(true);
    } else if (paths.length > 0) {
      toast.error(t('Please drop an audio file'), {
        description: t('Supported formats: {formats}', { formats: getAudioFormatsDisplayList() })
      });
    }
  }, []);

  useEffect(() => {
    if (databaseStartupError !== null || showOnboarding) return;

    const unlisteners: UnlistenFn[] = [];
    const cleanedUpRef = { current: false };

    const setupListeners = async () => {
      const unlistenDragEnter = await listen('tauri://drag-enter', () => {
        if (loadBetaFeatures().importAudio) {
          setShowDropOverlay(true);
        }
      });
      if (cleanedUpRef.current) {
        unlistenDragEnter();
        return;
      }
      unlisteners.push(unlistenDragEnter);

      const unlistenDragLeave = await listen('tauri://drag-leave', () => {
        setShowDropOverlay(false);
      });
      if (cleanedUpRef.current) {
        unlistenDragLeave();
        unlisteners.forEach(u => u());
        return;
      }
      unlisteners.push(unlistenDragLeave);

      const unlistenDrop = await listen<{ paths: string[] }>('tauri://drag-drop', (event) => {
        setShowDropOverlay(false);
        handleFileDrop(event.payload.paths);
      });
      if (cleanedUpRef.current) {
        unlistenDrop();
        unlisteners.forEach(u => u());
        return;
      }
      unlisteners.push(unlistenDrop);
    };

    setupListeners();

    return () => {
      cleanedUpRef.current = true;
      unlisteners.forEach((unlisten) => unlisten());
    };
  }, [databaseStartupError, showOnboarding, handleFileDrop]);

  const handleImportDialogClose = useCallback((open: boolean) => {
    setShowImportDialog(open);
    if (!open) {
      setImportFilePaths([]);
    }
  }, []);

  const handleOpenImportDialog = useCallback((filePath?: string | null) => {
    setImportFilePaths(filePath ? [filePath] : []);
    setShowImportDialog(true);
  }, []);

  const handleOnboardingComplete = () => {
    console.log('[Layout] Onboarding completed, reloading app')
    setShowOnboarding(false)
    setOnboardingCompleted(true)
    window.location.reload()
  }

  return (
    <html lang={getLocale()} suppressHydrationWarning>
      <head>
        <script dangerouslySetInnerHTML={{ __html: THEME_INIT_SCRIPT }} />
      </head>
      <body className="font-sans antialiased">
        <I18nProvider>
          {databaseStartupError ? (
            <DatabaseRecovery error={databaseStartupError} />
          ) : databaseStartupError === null && (
        <RecordingStateProvider>
            <TranscriptProvider>
              <ConfigProvider>
                <OllamaDownloadProvider>
                  <OnboardingProvider>
                    <UpdateCheckProvider>
                      <SidebarProvider>
                        <TooltipProvider>
                          <RecordingPostProcessingProvider>
                            <ImportDialogProvider onOpen={handleOpenImportDialog}>
                              <DownloadProgressToastProvider />

                              {showOnboarding ? (
                                <OnboardingFlow onComplete={handleOnboardingComplete} />
                              ) : (
                                <TranscriptRecoveryProvider>
                                  <TasksProvider>
                                  <div className="flex h-screen flex-col">
                                    <TopNav />
                                    <MainContent>{children}</MainContent>
                                  </div>
                                  </TasksProvider>
                                  <OnboardingPreview />
                                </TranscriptRecoveryProvider>
                              )}
                              <ImportDropOverlay visible={showDropOverlay} />
                              <ConditionalImportDialog
                                showImportDialog={showImportDialog}
                                handleImportDialogClose={handleImportDialogClose}
                                importFilePaths={importFilePaths}
                              />
                            </ImportDialogProvider>
                          </RecordingPostProcessingProvider>
                        </TooltipProvider>
                      </SidebarProvider>
                    </UpdateCheckProvider>
                  </OnboardingProvider>

                </OllamaDownloadProvider>
              </ConfigProvider>
            </TranscriptProvider>
          </RecordingStateProvider>
          )}
        </I18nProvider>

        <Toaster position="bottom-center" richColors closeButton theme={theme} />
      </body>
    </html>
  )
}
