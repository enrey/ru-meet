'use client';

import { useEffect, useState, type FormEvent } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Loader2 } from 'lucide-react';
import { toast } from 'sonner';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { useI18n } from '@/lib/i18n';
import { EXTERNAL_SERVER_EVENT } from '@/components/RecapModelSelect';

export interface OpenAICompatibleConnection {
  endpoint: string;
  model: string;
  apiKey: string | null;
  maxTokens: number | null;
  temperature: number | null;
  topP: number | null;
}

const EMPTY_CONNECTION: OpenAICompatibleConnection = {
  endpoint: '',
  model: '',
  apiKey: null,
  maxTokens: null,
  temperature: null,
  topP: null,
};

export function OpenAICompatibleSettings({
  onConnectionChange,
}: {
  onConnectionChange: (connection: OpenAICompatibleConnection | null) => void;
}) {
  const { t } = useI18n();
  const [form, setForm] = useState(EMPTY_CONNECTION);
  const [saved, setSaved] = useState(EMPTY_CONNECTION);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    void invoke<OpenAICompatibleConnection | null>('api_get_custom_openai_config').then((connection) => {
      if (cancelled) return;
      const initial = connection ?? EMPTY_CONNECTION;
      setForm(initial);
      setSaved(initial);
      onConnectionChange(connection?.endpoint.trim() && connection.model.trim() ? connection : null);
    }).catch(() => {
      if (!cancelled) setError('Could not load the external server settings');
    }).finally(() => {
      if (!cancelled) setLoading(false);
    });
    return () => { cancelled = true; };
  }, [onConnectionChange]);

  const dirty = form.endpoint !== saved.endpoint || form.model !== saved.model || form.apiKey !== saved.apiKey
    || form.maxTokens !== saved.maxTokens || form.temperature !== saved.temperature || form.topP !== saved.topP;
  const busy = loading || saving || testing;
  const valid = Boolean(form.endpoint.trim() && form.model.trim());

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy || !dirty || !valid) return;
    const connection = {
      ...form,
      endpoint: form.endpoint.trim(),
      model: form.model.trim(),
      apiKey: form.apiKey?.trim() || null,
    };
    setSaving(true);
    setError(null);
    try {
      await invoke('api_save_custom_openai_config', { ...connection });
      setForm(connection);
      setSaved(connection);
      onConnectionChange(connection);
      window.dispatchEvent(new Event(EXTERNAL_SERVER_EVENT));
      toast.success(t('External server settings saved'));
    } catch (reason) {
      setError(String(reason));
    } finally {
      setSaving(false);
    }
  }

  async function testConnection() {
    if (busy || !valid) return;
    setTesting(true);
    setError(null);
    try {
      await invoke('api_test_custom_openai_connection', {
        endpoint: form.endpoint.trim(),
        model: form.model.trim(),
        apiKey: form.apiKey?.trim() || null,
      });
      toast.success(t('Connection successful!'));
    } catch (reason) {
      setError(String(reason));
    } finally {
      setTesting(false);
    }
  }

  return (
    <form onSubmit={(event) => void save(event)} className="space-y-4 rounded-lg border border-slate-200 bg-white p-6 shadow-sm">
      <div>
        <h3 className="text-lg font-semibold text-slate-900">{t('External OpenAI-compatible server')}</h3>
        <p className="mt-1 text-sm text-slate-600">{t('Connect a server once, then choose it as the model for summaries or recaps.')}</p>
      </div>
      <div className="grid gap-4 md:grid-cols-2">
        <div className="space-y-1.5">
          <Label htmlFor="external-server-url">{t('Endpoint URL')}</Label>
          <Input id="external-server-url" type="url" value={form.endpoint} placeholder="https://example.com/v1" required disabled={busy} onChange={(event) => setForm({ ...form, endpoint: event.target.value })} />
        </div>
        <div className="space-y-1.5">
          <Label htmlFor="external-server-model">{t('Model Name')}</Label>
          <Input id="external-server-model" value={form.model} required disabled={busy} onChange={(event) => setForm({ ...form, model: event.target.value })} />
        </div>
        <div className="space-y-1.5 md:col-span-2">
          <Label htmlFor="external-server-key">{t('API Key (optional)')}</Label>
          <Input id="external-server-key" type="password" autoComplete="off" value={form.apiKey ?? ''} disabled={busy} onChange={(event) => setForm({ ...form, apiKey: event.target.value || null })} />
        </div>
      </div>
      <details className="text-sm text-slate-700">
        <summary className="cursor-pointer">{t('Advanced Options')}</summary>
        <div className="mt-3 grid gap-3 sm:grid-cols-3">
          {([
            { field: 'maxTokens', label: 'Max Tokens', min: 1, max: undefined, step: 1 },
            { field: 'temperature', label: 'Temperature', min: 0, max: 2, step: 0.1 },
            { field: 'topP', label: 'Top P', min: 0, max: 1, step: 0.1 },
          ] as const).map(({ field, label, ...bounds }) => (
            <div key={field} className="space-y-1.5">
              <Label htmlFor={`external-server-${field}`}>{t(label)}</Label>
              <Input id={`external-server-${field}`} type="number" {...bounds} value={form[field] ?? ''} disabled={busy}
                onChange={(event) => setForm({ ...form, [field]: event.target.value === '' ? null : event.target.valueAsNumber })}
              />
            </div>
          ))}
        </div>
      </details>
      {error && <p role="alert" className="break-words text-sm text-red-700">{t(error)}</p>}
      <div className="flex flex-wrap gap-2">
        <Button type="submit" variant="blue" disabled={busy || !dirty || !valid}>
          {saving && <Loader2 aria-hidden className="motion-safe:animate-spin" />}
          {t(saving ? 'Saving' : 'Save server settings')}
        </Button>
        <Button type="button" variant="outline" disabled={busy || !valid} onClick={() => void testConnection()}>
          {testing && <Loader2 aria-hidden className="motion-safe:animate-spin" />}
          {t(testing ? 'Testing Connection...' : 'Test Connection')}
        </Button>
      </div>
    </form>
  );
}
