'use client';

import { useState, type FormEvent } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { ExternalLink, Loader2 } from 'lucide-react';
import { type PhoneStatusDto } from '@/bindings/PhoneStatusDto';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { useI18n } from '@/lib/i18n';

export function PhoneConnect({ onConnected }: { onConnected: (status: PhoneStatusDto) => void }) {
  const { t } = useI18n();
  const [url, setUrl] = useState<string | null>(null);
  const [code, setCode] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function open() {
    setError(null);
    try {
      const address = await invoke<string>('phone_login_start');
      setUrl(address);
      await invoke('open_external_url', { url: address });
    } catch (reason) {
      setError(String(reason));
    }
  }

  async function finish(event: FormEvent) {
    event.preventDefault();
    if (busy || !code.trim()) return;
    setBusy(true);
    setError(null);
    try {
      onConnected(await invoke<PhoneStatusDto>('phone_login_finish', { code }));
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="space-y-3">
      <Button type="button" variant={url ? 'outline' : 'blue'} onClick={() => void open()}>
        <ExternalLink aria-hidden />
        {t(url ? 'Open the Yandex page again' : 'Log in with Yandex')}
      </Button>
      {url && (
        <form onSubmit={(event) => void finish(event)} className="space-y-1.5">
          <label htmlFor="phone-login-code" className="block text-sm font-medium text-slate-900">{t('Code from the Yandex page')}</label>
          <div className="flex flex-wrap gap-2">
            <Input
              id="phone-login-code"
              value={code}
              onChange={(event) => setCode(event.target.value)}
              autoComplete="off"
              autoFocus
              spellCheck={false}
              className="w-60 font-mono"
            />
            <Button type="submit" variant="blue" disabled={busy || !code.trim()}>
              {busy && <Loader2 aria-hidden className="motion-safe:animate-spin" />}
              {t('Connect')}
            </Button>
          </div>
        </form>
      )}
      {error && <p role="alert" className="text-sm text-red-700">{t(error)}</p>}
    </div>
  );
}
