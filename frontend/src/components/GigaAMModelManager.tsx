import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { Cpu, Download, Loader2, PlayCircle, Trash2, Zap } from 'lucide-react';
import { toast } from 'sonner';
import { Button } from './ui/button';
import type { RawModelInfo } from '@/hooks/useTranscriptionModels';
import { GIGAAM_V3, gigaamModel } from '@/lib/gigaam-models';
import { translate, useI18n } from '@/lib/i18n';

interface Props {
  selectedModel?: string;
  onModelSelect?: (modelName: string) => void;
  autoSave?: boolean;
}

interface ActiveProviderStatus {
  model: string | null;
  label: string | null;
  fallback_reason: string | null;
  provider_assignments: Array<{ provider: string; node_count: number }>;
  is_live: boolean;
}

export function GigaAMModelManager({ selectedModel, onModelSelect, autoSave = false }: Props) {
  const [models, setModels] = useState<RawModelInfo[]>([]);
  const [loading, setLoading] = useState(true);
  const [progress, setProgress] = useState<Record<string, number>>({});
  const [providerStatus, setProviderStatus] = useState<ActiveProviderStatus | null>(null);

  const finish = (name: string) => setProgress(({ [name]: _, ...rest }) => rest);

  const fetchProviderStatus = async () => {
    try {
      const status = await invoke<ActiveProviderStatus>('gigaam_get_active_provider');
      setProviderStatus(status);
    } catch {
    }
  };

  const refresh = async () => {
    const models = await invoke<RawModelInfo[]>('gigaam_get_available_models');
    setModels(models);
  };

  const select = async (name: string) => {
    onModelSelect?.(name);
    if (autoSave) {
      await invoke('api_save_transcript_config', { provider: 'gigaam', model: name, apiKey: null });
    }
  };

  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<() => void> = [];

    Promise.all([
      listen<{ modelName: string; progress: number }>('gigaam-model-download-progress', ({ payload }) => {
        if (!disposed) setProgress((current) => ({ ...current, [payload.modelName]: payload.progress }));
      }),
      listen<{ modelName: string }>('gigaam-model-download-complete', async ({ payload }) => {
        if (disposed) return;
        finish(payload.modelName);
        await refresh();
        toast.success(translate('{model} is ready', { model: gigaamModel(payload.modelName).name }));
        await select(payload.modelName);
      }),
      listen<{ modelName: string; error: string }>('gigaam-model-download-error', ({ payload }) => {
        if (disposed) return;
        finish(payload.modelName);
        toast.error(translate('{model} download failed', { model: gigaamModel(payload.modelName).name }), { description: payload.error });
      }),
    ]).then((items) => unlisteners.push(...items));

    invoke('gigaam_init')
      .then(refresh)
      .catch((error) => toast.error(translate('Failed to initialize GigaAM'), { description: String(error) }))
      .finally(() => { if (!disposed) setLoading(false); });

    return () => {
      disposed = true;
      unlisteners.forEach((unlisten) => unlisten());
    };
  }, []);

  useEffect(() => {
    fetchProviderStatus();
    const interval = setInterval(fetchProviderStatus, 3000);
    return () => clearInterval(interval);
  }, []);

  const download = async (name: string) => {
    setProgress((current) => ({ ...current, [name]: 0 }));
    try {
      await invoke('gigaam_download_model', { modelName: name });
    } catch {
      finish(name);
    }
  };

  if (loading) {
    return <div className="h-24 rounded-lg bg-slate-100 animate-pulse" />;
  }

  return (
    <div className="space-y-3">
      {models.map((model) => (
        <GigaAMModelCard
          key={model.name}
          model={model}
          selected={selectedModel === model.name}
          progress={progress[model.name] ?? null}
          providerStatus={(providerStatus?.model ?? GIGAAM_V3) === model.name ? providerStatus : null}
          onSelect={() => void select(model.name)}
          onDownload={() => void download(model.name)}
          onDeleted={refresh}
          onProviderChecked={fetchProviderStatus}
        />
      ))}
    </div>
  );
}

interface CardProps {
  model: RawModelInfo;
  selected: boolean;
  progress: number | null;
  providerStatus: ActiveProviderStatus | null;
  onSelect: () => void;
  onDownload: () => void;
  onDeleted: () => Promise<void>;
  onProviderChecked: () => Promise<void>;
}

function GigaAMModelCard({ model, selected, progress, providerStatus, onSelect, onDownload, onDeleted, onProviderChecked }: CardProps) {
  const { t } = useI18n();
  const [testing, setTesting] = useState(false);
  const info = gigaamModel(model.name);
  const available = model.status === 'Available';
  const assignmentDetails = providerStatus?.provider_assignments
    .map(({ provider, node_count }) => t('{provider}: {count} operations', { provider, count: node_count }))
    .join('\n');
  const isAccelerated = providerStatus?.label?.startsWith('GPU') || providerStatus?.label?.startsWith('CoreML');

  const testProvider = async () => {
    setTesting(true);
    try {
      await invoke('gigaam_load_model', { modelName: model.name });
      await onProviderChecked();
    } catch (error) {
      toast.error(t('Failed to load {model}', { model: info.name }), { description: String(error) });
    } finally {
      try {
        await invoke('gigaam_unload_model');
      } catch {
      }
      await onProviderChecked();
      setTesting(false);
    }
  };
  const remove = async () => {
    await invoke('gigaam_delete_model', { modelName: model.name });
    await onDeleted();
    toast.success(t('{model} deleted', { model: info.name }));
  };

  return (
    <div
      className={`rounded-lg border-2 p-4 ${selected && available ? 'border-indigo-500 bg-indigo-50' : 'border-slate-200 bg-white'}`}
      onClick={() => { if (available) onSelect(); }}
    >
      <div className="flex items-center justify-between gap-4">
        <div>
          <div className="flex items-center gap-2">
            <span className="font-semibold text-slate-900">🇷🇺 {info.name}</span>
            <span
              className={`flex items-center gap-1 rounded-full px-2 py-0.5 text-xs font-medium ${
                isAccelerated
                  ? 'bg-purple-100 text-purple-700'
                  : providerStatus?.label
                  ? 'bg-slate-100 text-slate-600'
                  : 'bg-slate-100 text-slate-400'
              }`}
              title={
                !providerStatus?.label
                  ? t('Not known yet - nothing has loaded GigaAM this session. Run an import or a recording with GigaAM selected, then check back here.')
                  : ([
                      providerStatus.label.includes('+ CPU')
                        ? t('ONNX Runtime split the graph between {provider} and CPU', { provider: providerStatus.label.replace(' + CPU', '') })
                        : isAccelerated
                        ? t('All reported graph operations were assigned to {provider}', { provider: providerStatus.label })
                        : providerStatus.fallback_reason || t('All reported graph operations were assigned to {provider}', { provider: 'CPU' }),
                      assignmentDetails,
                    ].filter(Boolean).join('\n')) +
                    (providerStatus.is_live
                      ? `\n${t('Currently loaded')}`
                      : `\n${t('From the last transcription; the model is not loaded now')}`)
              }
            >
              {isAccelerated ? (
                <Zap className="h-3 w-3" />
              ) : (
                <Cpu className="h-3 w-3" />
              )}
              {providerStatus?.label ?? t('Unknown')}
              {providerStatus?.label && !providerStatus.is_live && (
                <span className="opacity-60">({t('last run')})</span>
              )}
            </span>
            {available && (
              <Button
                variant="ghost"
                size="icon"
                className="h-5 w-5"
                title={t('Load the model, check which provider it actually uses, then unload it again')}
                disabled={testing}
                onClick={(event) => { event.stopPropagation(); void testProvider(); }}
              >
                {testing ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <PlayCircle className="h-3.5 w-3.5" />
                )}
              </Button>
            )}
          </div>
          <p className="mt-1 text-sm text-slate-600">{t(info.description)} · {info.sizeMb} {t('MB')}</p>
        </div>
        {available ? (
          <div className="flex items-center gap-2">
            <span className="text-xs font-medium text-green-600">{t('Ready')}</span>
            <Button variant="ghost" size="icon" title={t('Delete model')} onClick={(event) => { event.stopPropagation(); void remove(); }}>
              <Trash2 className="h-4 w-4" />
            </Button>
          </div>
        ) : progress !== null ? (
          <div className="flex min-w-20 items-center gap-2 text-sm text-indigo-600">
            <Loader2 className="h-4 w-4 animate-spin" /> {progress}%
          </div>
        ) : (
          <Button size="sm" onClick={(event) => { event.stopPropagation(); onDownload(); }}>
            <Download className="mr-2 h-4 w-4" /> {t('Download')}
          </Button>
        )}
      </div>
      {progress !== null && (
        <div className="mt-3 h-2 overflow-hidden rounded-full bg-slate-200">
          <div className="h-full bg-indigo-500 transition-all" style={{ width: `${progress}%` }} />
        </div>
      )}
    </div>
  );
}
