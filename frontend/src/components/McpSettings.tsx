'use client';

import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Copy } from 'lucide-react';
import { toast } from 'sonner';
import { useI18n } from '@/lib/i18n';

function Snippet({ label, text }: { label: string; text: string }) {
  const { t } = useI18n();
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      toast.success(t('Copied'));
    } catch (error) {
      toast.error(t('Could not copy'), { description: String(error) });
    }
  };
  return (
    <div>
      <div className="mb-1 flex items-center justify-between gap-3">
        <span className="text-sm font-medium text-slate-900">{label}</span>
        <button
          type="button"
          onClick={() => void copy()}
          aria-label={`${t('Copy')}: ${label}`}
          className="inline-flex items-center gap-1.5 rounded-md px-2 py-1 text-xs font-semibold text-slate-600 hover:bg-slate-100 hover:text-slate-900 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-600"
        >
          <Copy aria-hidden className="h-3.5 w-3.5" />
          {t('Copy')}
        </button>
      </div>
      <pre className="overflow-x-auto whitespace-pre-wrap break-all rounded-md bg-slate-50 p-3 font-mono text-xs text-slate-700">{text}</pre>
    </div>
  );
}

export function McpSettings() {
  const { t } = useI18n();
  const [path, setPath] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    invoke<string>('mcp_server_path')
      .then((found) => { if (active) setPath(found); })
      .catch((error) => console.error('Could not find the program path:', error));
    return () => { active = false; };
  }, []);

  if (!path) return null;
  return (
    <div className="rounded-lg border border-slate-200 bg-white p-6 shadow-sm">
      <h3 className="mb-2 text-lg font-semibold text-slate-900">{t('Meetings in Claude and other AI apps')}</h3>
      <p className="mb-4 max-w-prose text-sm text-slate-600">
        {t('An AI app can search your meetings, read summaries and transcripts, and see tasks. It cannot change anything. What it reads is sent to the model you use there.')}
      </p>
      <div className="space-y-4">
        <Snippet label="Claude Code" text={`claude mcp add --scope user ru-meet -- "${path}" --mcp`} />
        <Snippet label={t('Other apps with MCP')} text={JSON.stringify({ mcpServers: { 'ru-meet': { command: path, args: ['--mcp'] } } }, null, 2)} />
      </div>
    </div>
  );
}
