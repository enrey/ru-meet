'use client';

import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { type PhoneStatusDto } from '@/bindings/PhoneStatusDto';
import { Button } from '@/components/ui/button';
import { getIntlLocale, useI18n } from '@/lib/i18n';
import { PhoneConnect } from './PhoneConnect';
import { PhoneConnection } from './PhoneConnection';

const SOON = 14 * 24 * 60 * 60 * 1000;

export function PhoneSettings() {
  const { t, locale } = useI18n();
  const [status, setStatus] = useState<PhoneStatusDto | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    invoke<PhoneStatusDto>('phone_status').then(
      (next) => { if (active) setStatus(next); },
      (reason) => { if (active) setError(String(reason)); },
    );
    return () => { active = false; };
  }, []);

  async function disconnect() {
    try {
      await invoke('phone_disconnect');
      setStatus({ connected: false, expired: false, expiresAt: null });
    } catch (reason) {
      toast.error(t('Could not disconnect Yandex Disk'), { description: t(String(reason)) });
    }
  }

  const until = status?.expiresAt ? new Date(status.expiresAt) : null;
  const ending = Boolean(status?.connected && until && until.getTime() - Date.now() < SOON);
  const connecting = status && (!status.connected || ending);

  return (
    <div className="rounded-lg border border-slate-200 bg-white p-6 shadow-sm">
      <h3 className="mb-2 text-lg font-semibold text-slate-900">{t('Yandex Disk')}</h3>
      <p className="mb-4 max-w-prose text-sm text-slate-600">
        {t('Turn on «To the phone» for a recap in the recaps table. Its voiceovers get into your Yandex Disk, Apps / Ru-Meet / audio, and are updated by themselves. You can listen to them in the Yandex Disk app. Ru-Meet cannot see the rest of the Disk. Files are not encrypted: Yandex can technically read them.')}
      </p>
      {error && <p role="alert" className="text-sm text-red-700">{t(error)}</p>}
      {status?.connected && until && (
        <div className="mb-3 flex flex-wrap items-center gap-3">
          <p className={`text-sm font-medium ${ending ? 'text-amber-800' : 'text-slate-900'}`}>
            {status.expired
              ? t('The Yandex login has expired')
              : t('Yandex Disk is connected until {date}', { date: until.toLocaleDateString(getIntlLocale(locale), { day: 'numeric', month: 'long', year: 'numeric' }) })}
          </p>
          <Button type="button" variant="outline" size="sm" onClick={() => void disconnect()}>{t('Log out')}</Button>
        </div>
      )}
      {connecting && (
        <PhoneConnect
          onConnected={(next) => {
            setStatus(next);
            toast.success(t('Yandex Disk is connected'));
          }}
        />
      )}
      {status?.connected && !connecting && (
        <p className="text-sm text-slate-600">{t('After logging out, the files already sent stay on the Disk.')}</p>
      )}
      <PhoneConnection />
    </div>
  );
}
