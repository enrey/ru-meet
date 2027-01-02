'use client';

import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Loader2 } from 'lucide-react';
import { toast } from 'sonner';
import { type PhoneConnectionDto } from '@/bindings/PhoneConnectionDto';
import { type PhoneRouteDto } from '@/bindings/PhoneRouteDto';
import { type PhoneRoutesDto } from '@/bindings/PhoneRoutesDto';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Switch } from '@/components/ui/switch';
import { useI18n } from '@/lib/i18n';

export function PhoneConnection() {
  const { t } = useI18n();
  const [saved, setSaved] = useState<PhoneConnectionDto | null>(null);
  const [address, setAddress] = useState('');
  const [routes, setRoutes] = useState<PhoneRoutesDto | null>(null);
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    invoke<PhoneConnectionDto>('phone_connection_get').then(
      (connection) => {
        if (!active) return;
        setSaved(connection);
        setAddress(connection.proxy);
      },
      (reason) => { if (active) setError(String(reason)); },
    );
    return () => { active = false; };
  }, []);

  async function save(useProxy: boolean): Promise<boolean> {
    const connection = { useProxy, proxy: address.trim() };
    if (saved?.useProxy === useProxy && saved.proxy === connection.proxy) return true;
    try {
      await invoke('phone_connection_set', { connection });
      if (saved?.proxy !== connection.proxy) setRoutes(null);
      setSaved(connection);
      setError(null);
      return true;
    } catch (reason) {
      toast.error(t('Could not save the connection'), { description: t(String(reason)) });
      return false;
    }
  }

  async function check() {
    if (!saved || checking) return;
    setChecking(true);
    setError(null);
    try {
      if (await save(saved.useProxy)) setRoutes(await invoke<PhoneRoutesDto>('phone_connection_test'));
    } catch (reason) {
      setError(String(reason));
    } finally {
      setChecking(false);
    }
  }

  const row = (label: string, route: PhoneRouteDto, used: boolean) => (
    <tr>
      <th scope="row" className="py-1 pr-6 text-left font-medium text-slate-900">
        {t(label)}{used && <span className="ml-2 font-normal text-slate-500">{t('in use')}</span>}
      </th>
      <td className="py-1 pr-6 tabular-nums text-slate-900">
        {route.milliseconds === null ? t('no answer') : t('{ms} ms', { ms: route.milliseconds })}
      </td>
      <td className={`py-1 tabular-nums ${route.answered < route.asked ? 'font-medium text-amber-800' : 'text-slate-600'}`}>
        {t('answered {answered} of {asked}', { answered: route.answered, asked: route.asked })}
      </td>
    </tr>
  );

  return (
    <div className="mt-6 space-y-4 border-t border-slate-200 pt-5">
      <div className="flex items-center justify-between gap-6">
        <div>
          <h4 id="phone-proxy-label" className="text-sm font-medium text-slate-900">{t('Use a proxy')}</h4>
          <p id="phone-proxy-hint" className="text-sm text-slate-600">{t('Off: Ru-Meet reaches Yandex directly, past the system proxy.')}</p>
        </div>
        <Switch
          aria-labelledby="phone-proxy-label"
          aria-describedby="phone-proxy-hint"
          checked={saved?.useProxy ?? false}
          disabled={!saved || checking}
          onCheckedChange={(on) => void save(on)}
          className="shrink-0"
        />
      </div>
      <div className="flex flex-wrap items-end gap-3">
        <div className="space-y-1.5">
          <label htmlFor="phone-proxy-address" className="block text-sm font-medium text-slate-900">{t('Proxy address')}</label>
          <Input
            id="phone-proxy-address"
            value={address}
            placeholder="127.0.0.1:8080"
            autoComplete="off"
            spellCheck={false}
            disabled={!saved || checking}
            onChange={(event) => setAddress(event.target.value)}
            onBlur={() => { if (saved) void save(saved.useProxy); }}
            className="w-60 font-mono"
          />
        </div>
        <Button type="button" variant="outline" disabled={!saved || checking} onClick={() => void check()}>
          {checking && <Loader2 aria-hidden className="motion-safe:animate-spin" />}
          {t(checking ? 'Checking the connection…' : 'Check the connection')}
        </Button>
      </div>
      <div aria-live="polite">
        {routes && (
          <table className="text-sm" aria-label={t('Connection to Yandex')}>
            <tbody>
              {row('Directly', routes.direct, !saved?.useProxy)}
              {routes.proxy && row('Through the proxy', routes.proxy, Boolean(saved?.useProxy))}
            </tbody>
          </table>
        )}
      </div>
      {error && <p role="alert" className="text-sm text-red-700">{t(error)}</p>}
    </div>
  );
}
