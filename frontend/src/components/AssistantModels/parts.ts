'use client';

import { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { emit, listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import type { ModelConfig } from '@/components/ModelSettingsModal';
import { EXTERNAL_SERVER_EVENT, useRecapModel } from '@/components/RecapModelSelect';
import { useConfig } from '@/contexts/ConfigContext';
import type { RawModelInfo } from '@/hooks/useTranscriptionModels';
import { DIARIZATION_MODELS, type DiarizationEngineId } from '@/lib/diarization-models';
import { gigaamModel } from '@/lib/gigaam-models';
import { useI18n } from '@/lib/i18n';
import type { RecordingPreferences } from '@/services/configService';

export interface PartOption {
  value: string;
  label: string;
  hint?: string;
  disabled?: boolean;
}

export interface PartState {
  value: string;
  options: PartOption[];
  note?: string;
  progress: number | 'busy' | null;
  disabled?: boolean;
  choose: (value: string) => void;
}

export const OFF = 'off';

const PROVIDER_NAMES: Record<ModelConfig['provider'], string> = {
  ollama: 'Ollama',
  groq: 'Groq',
  claude: 'Claude',
  openai: 'OpenAI',
  openrouter: 'OpenRouter',
  'builtin-ai': '',
  'custom-openai': '',
};

function megabytes(size: number, t: ReturnType<typeof useI18n>['t']) {
  return size >= 1000 ? `${(size / 1024).toFixed(1)} ${t('GB')}` : `${Math.round(size)} ${t('MB')}`;
}

function useProgressEvent<T>(event: string, read: (payload: T) => number) {
  const [progress, setProgress] = useState<number | 'busy' | null>(null);
  const running = useRef(false);
  const reader = useRef(read);
  reader.current = read;

  useEffect(() => {
    const unlisten = listen<T>(event, ({ payload }) => {
      const next = reader.current(payload);
      setProgress(next >= 100 && !running.current ? null : Math.min(next, 100));
    });
    return () => { void unlisten.then((stop) => stop()); };
  }, [event]);

  const run = useCallback(async (work: () => Promise<void>) => {
    if (running.current) return;
    running.current = true;
    setProgress(0);
    try {
      await work();
    } finally {
      running.current = false;
      setProgress(null);
    }
  }, []);
  return { progress, run };
}

export function useSpeechRecognition(revision: number): PartState {
  const { t } = useI18n();
  const { transcriptModelConfig, setTranscriptModelConfig } = useConfig();
  const [options, setOptions] = useState<PartOption[]>([]);
  const [missing, setMissing] = useState<Set<string>>(new Set());
  const { progress, run } = useProgressEvent<{ progress: number }>('gigaam-model-download-progress', (payload) => payload.progress);

  const refresh = useCallback(async () => {
    const list = (command: string) => invoke<RawModelInfo[]>(command).catch(() => []);
    const [gigaam, parakeet, whisper] = await Promise.all([
      list('gigaam_get_available_models'),
      list('parakeet_get_available_models'),
      list('whisper_get_available_models'),
    ]);
    const absent = gigaam.filter((model) => model.status !== 'Available');
    const installed = (models: RawModelInfo[], provider: string, label: string) => models
      .filter((model) => model.status === 'Available')
      .map((model) => ({ value: `${provider}:${model.name}`, label: `${label} ${model.name}` }));
    setMissing(new Set(absent.map((model) => `gigaam:${model.name}`)));
    setOptions([
      ...gigaam.map((model) => ({
        value: `gigaam:${model.name}`,
        label: gigaamModel(model.name).name,
        hint: model.status === 'Available' ? undefined : t('download {size}', { size: megabytes(gigaamModel(model.name).sizeMb, t) }),
      })),
      ...installed(parakeet, 'parakeet', 'Parakeet'),
      ...installed(whisper, 'localWhisper', 'Whisper'),
    ]);
  }, [t]);

  useEffect(() => { void refresh(); }, [refresh, revision]);

  const save = async (value: string) => {
    const split = value.indexOf(':');
    const provider = value.slice(0, split) as typeof transcriptModelConfig.provider;
    const model = value.slice(split + 1);
    await invoke('api_save_transcript_config', { provider, model, apiKey: null });
    setTranscriptModelConfig({ provider, model, apiKey: null });
  };

  const choose = async (value: string) => {
    try {
      if (missing.has(value)) {
        await run(() => invoke('gigaam_download_model', { modelName: value.slice('gigaam:'.length) }));
        await refresh();
      }
      await save(value);
    } catch (error) {
      toast.error(t('Could not switch the model'), { description: String(error) });
    }
  };

  const value = `${transcriptModelConfig.provider}:${transcriptModelConfig.model}`;
  return {
    value,
    options: options.length && !options.some((option) => option.value === value)
      ? [{ value, label: transcriptModelConfig.model, hint: t('not installed'), disabled: true }, ...options]
      : options,
    note: transcriptModelConfig.provider === 'gigaam' ? t(gigaamModel(transcriptModelConfig.model).languages) : undefined,
    progress,
    choose: (next) => void choose(next),
  };
}

export function useTermCorrection(revision: number): PartState {
  const { t } = useI18n();
  const { transcriptModelConfig } = useConfig();
  const [enabled, setEnabled] = useState<boolean | null>(null);
  const [installed, setInstalled] = useState(false);
  const [installing, setInstalling] = useState(false);

  useEffect(() => {
    let active = true;
    Promise.all([
      invoke<RecordingPreferences | null>('get_recording_preferences'),
      invoke<boolean>('term_correction_model_available'),
    ]).then(([preferences, available]) => {
      if (!active) return;
      setEnabled(preferences?.post_recording_transcription ?? true);
      setInstalled(Boolean(available));
    }).catch((error) => console.error('Could not read the term correction state:', error));
    return () => { active = false; };
  }, [revision]);

  const choose = async (value: string) => {
    try {
      if (value === 'terms' && !installed) {
        setInstalling(true);
        await invoke('install_term_correction_model');
        setInstalled(true);
      }
      const preferences = await invoke<RecordingPreferences>('get_recording_preferences');
      const next = value !== OFF;
      await invoke('set_recording_preferences', { preferences: { ...preferences, post_recording_transcription: next } });
      setEnabled(next);
    } catch (error) {
      toast.error(t('Could not switch the model'), { description: String(error) });
    } finally {
      setInstalling(false);
    }
  };

  const works = transcriptModelConfig.provider === 'gigaam';
  return {
    value: enabled === null ? '' : !enabled ? OFF : installed ? 'terms' : 'plain',
    options: [
      { value: 'terms', label: 'GigaAM Multilingual', hint: installed ? undefined : t('download {size}', { size: megabytes(225, t) }) },
      ...(installed ? [] : [{ value: 'plain', label: t('Without term correction') }]),
      { value: OFF, label: t('Off') },
    ],
    note: works ? t('After a recording, listens again and corrects terms') : t('Works only with GigaAM'),
    progress: installing ? 'busy' : null,
    disabled: !works,
    choose: (next) => void choose(next),
  };
}

interface BuiltinModel {
  name: string;
  display_name: string;
  size_mb: number;
  status: { type: string };
}

export function useSummaryModel(revision: number): PartState {
  const { t } = useI18n();
  const { modelConfig, setModelConfig } = useConfig();
  const [builtin, setBuiltin] = useState<BuiltinModel[]>([]);
  const [server, setServer] = useState<{ endpoint: string; model: string; apiKey: string | null; maxTokens: number | null; temperature: number | null; topP: number | null } | null>(null);

  useEffect(() => {
    let active = true;
    const refresh = async () => {
      const [models, connection] = await Promise.all([
        invoke<BuiltinModel[]>('builtin_ai_list_models').catch(() => []),
        invoke<typeof server>('api_get_custom_openai_config').catch(() => null),
      ]);
      if (!active) return;
      setBuiltin(models.filter((model) => model.status.type === 'available'));
      setServer(connection?.endpoint.trim() && connection.model.trim() ? connection : null);
    };
    const reload = () => void refresh();
    reload();
    window.addEventListener(EXTERNAL_SERVER_EVENT, reload);
    return () => { active = false; window.removeEventListener(EXTERNAL_SERVER_EVENT, reload); };
  }, [revision]);

  const choose = async (value: string) => {
    const external = value === 'custom-openai' ? server : null;
    if (value === 'custom-openai' && !external) return;
    const next: ModelConfig = {
      ...modelConfig,
      provider: external ? 'custom-openai' : 'builtin-ai',
      model: external ? external.model : value.slice('builtin-ai:'.length),
      apiKey: null,
      customOpenAIEndpoint: external?.endpoint ?? null,
      customOpenAIModel: external?.model ?? null,
      customOpenAIApiKey: external?.apiKey ?? null,
      maxTokens: external?.maxTokens ?? null,
      temperature: external?.temperature ?? null,
      topP: external?.topP ?? null,
    };
    try {
      await invoke('api_save_model_config', {
        provider: next.provider,
        model: next.model,
        whisperModel: next.whisperModel,
        apiKey: null,
        ollamaEndpoint: next.ollamaEndpoint ?? null,
      });
      setModelConfig(next);
      await emit('model-config-updated', next);
    } catch (error) {
      toast.error(t('Could not switch the model'), { description: String(error) });
    }
  };

  const local = modelConfig.provider === 'builtin-ai' || modelConfig.provider === 'ollama';
  const value = modelConfig.provider === 'custom-openai' ? 'custom-openai' : `${modelConfig.provider}:${modelConfig.model}`;
  const options: PartOption[] = [
    ...builtin.map((model) => ({ value: `builtin-ai:${model.name}`, label: model.display_name || model.name, hint: t('on this computer') })),
    ...(server ? [{ value: 'custom-openai', label: server.model.split('/').pop() || server.model, hint: t('external server') }] : []),
  ];
  if (!options.some((option) => option.value === value)) {
    options.unshift({ value, label: [PROVIDER_NAMES[modelConfig.provider], modelConfig.model].filter(Boolean).join(' '), disabled: true });
  }
  return {
    value,
    options,
    note: local ? t('Meeting texts stay on this computer') : t('Meeting texts are sent to an external server'),
    progress: null,
    choose: (next) => void choose(next),
  };
}

interface TtsStatus {
  enabled: boolean;
  model: string;
  unloadAfterMinutes: number;
  voice: string;
  models: { id: string; label: string; installed: boolean; downloadable: boolean }[];
  problem: string | null;
}

export function useSpeech(revision: number): PartState {
  const { t } = useI18n();
  const [status, setStatus] = useState<TtsStatus | null>(null);
  const { progress, run } = useProgressEvent<{ progress: number }>('tts-download-progress', (payload) => payload.progress);

  const refresh = useCallback(async () => {
    try {
      setStatus(await invoke<TtsStatus | null>('tts_get_status'));
    } catch (error) {
      console.error('Could not read TTS status:', error);
    }
  }, []);
  useEffect(() => { void refresh(); }, [refresh, revision]);

  const choose = async (value: string) => {
    if (!status) return;
    const model = status.models.find((entry) => entry.id === value);
    try {
      if (model && !model.installed) {
        await run(() => invoke('tts_download_model', { model: value }));
      } else {
        await invoke('tts_set_settings', {
          settings: {
            enabled: value !== OFF,
            model: model?.id ?? status.model,
            unloadAfterMinutes: status.unloadAfterMinutes,
            voice: status.voice,
          },
        });
      }
    } catch (error) {
      toast.error(t('Could not switch the model'), { description: String(error) });
    }
    await refresh();
  };

  const models = (status?.models ?? []).filter((model) => model.installed || model.downloadable);
  const speaks = Boolean(status?.enabled && models.some((model) => model.installed && model.id === status.model));
  return {
    value: !status ? '' : speaks ? status.model : OFF,
    options: [
      ...models.map((model) => ({
        value: model.id,
        label: model.label,
        hint: model.installed ? undefined : t('download {size}', { size: model.id === 'higgs-v3-q8' ? `5.2 ${t('GB')}` : `1.5 ${t('GB')}` }),
      })),
      { value: OFF, label: t('Off') },
    ],
    note: status?.model === 'higgs-v3-q8' && speaks ? t('For non-commercial use only') : t('Reads recaps and summaries aloud'),
    progress,
    choose: (next) => void choose(next),
  };
}

interface DiarizationState {
  enabled: boolean;
  engine: string;
  collapseMinorSpeakers: boolean;
}

export function useSpeakers(revision: number): PartState {
  const { t } = useI18n();
  const [settings, setSettings] = useState<DiarizationState | null>(null);
  const [ready, setReady] = useState<Record<string, boolean>>({});
  const { progress, run } = useProgressEvent<{ progress: number }>('diarization-download-progress', (payload) => payload.progress);

  const refresh = useCallback(async () => {
    try {
      const [value, statuses] = await Promise.all([
        invoke<DiarizationState | null>('get_diarization_settings'),
        invoke<{ engine: string; ready: boolean }[]>('get_diarization_model_statuses'),
      ]);
      setSettings(value);
      setReady(Object.fromEntries(statuses.map((status) => [status.engine, status.ready])));
    } catch (error) {
      console.error('Could not read speaker diarization settings:', error);
    }
  }, []);
  useEffect(() => { void refresh(); }, [refresh, revision]);

  const choose = async (value: string) => {
    if (!settings) return;
    try {
      if (value !== OFF && !ready[value]) {
        await run(() => invoke('download_diarization_models', { engine: value }));
      }
      const next = value === OFF ? { ...settings, enabled: false } : { ...settings, enabled: true, engine: value };
      await invoke('set_diarization_settings', { settings: next });
    } catch (error) {
      toast.error(t('Could not switch the model'), { description: String(error) });
    }
    await refresh();
  };

  return {
    value: !settings ? '' : settings.enabled ? settings.engine : OFF,
    options: [
      ...(Object.keys(DIARIZATION_MODELS) as DiarizationEngineId[]).map((id) => ({
        value: id as string,
        label: DIARIZATION_MODELS[id].name.replace(/ \(.*\)$/, ''),
        hint: ready[id] ? undefined : t('download {size}', { size: DIARIZATION_MODELS[id].size.replace('MB', t('MB')) }),
      })),
      { value: OFF, label: t('Off') },
    ],
    note: t('Tells apart who is speaking'),
    progress,
    choose: (next) => void choose(next),
  };
}

export function useRecapWriter(): PartState {
  const { t } = useI18n();
  const recap = useRecapModel();
  return {
    value: recap.value,
    options: [
      ...recap.builtinModels.map((model) => ({ value: `builtIn:${model.name}`, label: model.display_name || model.name, hint: t('on this computer') })),
      ...(recap.externalModel ? [{ value: 'external', label: recap.externalModel.split('/').pop() || recap.externalModel, hint: t('external server') }] : []),
    ],
    note: t('Writes lecture recaps'),
    progress: null,
    disabled: recap.loading,
    choose: recap.choose,
  };
}
