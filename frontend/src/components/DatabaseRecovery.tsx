'use client';

import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { relaunch } from '@tauri-apps/plugin-process';
import { check } from '@tauri-apps/plugin-updater';
import { useI18n } from '@/lib/i18n';
import { updateService } from '@/services/updateService';
import { Button } from './ui/button';

export type DatabaseStartupError =
  | { kind: 'incompatible_schema'; migration: number }
  | { kind: 'unavailable'; message: string };

type RecoveryStatus =
  | { kind: 'idle' | 'checking' | 'unavailable' | 'restarting' }
  | { kind: 'installing'; percentage: number }
  | { kind: 'error'; message: string };

export function DatabaseRecovery({ error }: { error: DatabaseStartupError }) {
  const { t } = useI18n();
  const [status, setStatus] = useState<RecoveryStatus>({ kind: 'idle' });
  const [folderError, setFolderError] = useState<string | null>(null);
  const needsUpdate = error.kind === 'incompatible_schema';
  const busy = status.kind === 'checking' || status.kind === 'installing' || status.kind === 'restarting';

  const installUpdate = async () => {
    setStatus({ kind: 'checking' });
    try {
      const update = await check();
      if (!update?.available) {
        setStatus({ kind: 'unavailable' });
        return;
      }

      setStatus({ kind: 'installing', percentage: 0 });
      await updateService.downloadAndInstall(update, ({ percentage }) => {
        setStatus({ kind: 'installing', percentage });
      });
    } catch (error) {
      setStatus({ kind: 'error', message: String(error) });
    }
  };

  const retryStartup = async () => {
    setStatus({ kind: 'restarting' });
    try {
      await relaunch();
    } catch (error) {
      setStatus({ kind: 'error', message: String(error) });
    }
  };

  const openFolder = async () => {
    setFolderError(null);
    try {
      await invoke('open_database_folder');
    } catch (error) {
      setFolderError(String(error));
    }
  };

  return (
    <main className="flex min-h-screen items-center justify-center bg-background px-6 py-10">
      <section className="w-full max-w-xl space-y-5 rounded-xl border border-border bg-card p-6 text-card-foreground shadow-sm">
        <div className="space-y-2">
          <h1 className="text-xl font-semibold">
            {needsUpdate ? t('Update Ru-Meet to open your recordings') : t('Database could not be opened')}
          </h1>
          <p className="text-sm text-muted-foreground">{needsUpdate
            ? t('Your recordings are still in the existing database. Install a newer version of Ru-Meet to open it.')
            : t('Restart Ru-Meet to try opening the database again.')}</p>
        </div>

        <div aria-live="polite" className="space-y-2 text-sm">
          {status.kind === 'checking' && <p>{t('Checking for updates...')}</p>}
          {status.kind === 'unavailable' && (
            <p>{t('This installation is waiting for a newer published update. Check again later.')}</p>
          )}
          {status.kind === 'installing' && (
            <>
              <p>{status.percentage === 100 ? t('Installing the update…') : t('Downloading the latest version...')}</p>
              <progress
                className="w-full"
                aria-label={t('Downloading the latest version...')}
                value={status.percentage || undefined}
                max={100}
              />
              <p>{t('The app will restart automatically after installation')}</p>
            </>
          )}
          {status.kind === 'error' && (
            <p className="break-words text-destructive">
              {needsUpdate ? t('Update failed: {error}', { error: status.message }) : status.message}
            </p>
          )}
          {folderError && <p className="break-words text-destructive">{t('Could not open the database folder')} · {folderError}</p>}
        </div>

        <div className="flex flex-wrap gap-2">
          <Button disabled={busy} onClick={needsUpdate ? installUpdate : retryStartup}>
            {needsUpdate ? t('Update and open recordings') : t('Restart Ru-Meet')}
          </Button>
          <Button variant="outline" onClick={openFolder}>{t('Open database folder')}</Button>
        </div>

        <details className="text-xs text-muted-foreground">
          <summary>{t('Error details')}</summary>
          <p className="mt-2 break-words">
            {needsUpdate
              ? t('Required database migration {migration}', { migration: error.migration })
              : error.message}
          </p>
        </details>
      </section>
    </main>
  );
}
