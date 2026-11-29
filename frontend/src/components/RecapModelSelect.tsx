'use client';

import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Select, SelectContent, SelectGroup, SelectItem, SelectLabel, SelectTrigger, SelectValue } from '@/components/ui/select';
import { useI18n } from '@/lib/i18n';

/** Stored choice: `external`, or `builtIn:<model name>` (legacy `builtIn` means "pick automatically"). */
const PREFERENCE_KEY = 'recapScenarioModel';
const PREFERENCE_EVENT = 'recap-model-preference-changed';
/** Fired by the external server form after it saves, so every model picker refreshes. */
export const EXTERNAL_SERVER_EVENT = 'external-openai-server-changed';

export type RecapModelChoice = { model: 'builtIn'; builtinModel: string | null } | { model: 'external' };

interface BuiltinModel {
  name: string;
  display_name: string;
  status: { type: string };
}

function readPreference(): string {
  try {
    return localStorage.getItem(PREFERENCE_KEY) ?? 'builtIn';
  } catch {
    return 'builtIn';
  }
}

function writePreference(value: string) {
  try {
    localStorage.setItem(PREFERENCE_KEY, value);
  } catch {
    // The choice still applies to this page when persistence is unavailable.
  }
  window.dispatchEvent(new Event(PREFERENCE_EVENT));
}

export function useRecapModel() {
  const [preference, setPreference] = useState<string>('builtIn');
  const [builtinModels, setBuiltinModels] = useState<BuiltinModel[] | null>(null);
  const [summaryModel, setSummaryModel] = useState<string | null>(null);
  const [externalModel, setExternalModel] = useState<string | null>(null);

  const loadExternal = useCallback(() => {
    invoke<{ endpoint: string; model: string } | null>('api_get_custom_openai_config')
      .then((config) => setExternalModel(config?.endpoint.trim() && config.model.trim() ? config.model.trim() : null))
      .catch(() => setExternalModel(null));
  }, []);

  useEffect(() => {
    setPreference(readPreference());
    const syncPreference = () => setPreference(readPreference());
    window.addEventListener(PREFERENCE_EVENT, syncPreference);
    window.addEventListener(EXTERNAL_SERVER_EVENT, loadExternal);
    loadExternal();
    invoke<BuiltinModel[]>('builtin_ai_list_models')
      .then((models) => setBuiltinModels(models.filter((model) => model.status.type === 'available')))
      .catch(() => setBuiltinModels([]));
    invoke<{ provider: string; model: string } | null>('api_get_model_config')
      .then((config) => setSummaryModel(config?.provider === 'builtin-ai' ? config.model : null))
      .catch(() => setSummaryModel(null));
    return () => {
      window.removeEventListener(PREFERENCE_EVENT, syncPreference);
      window.removeEventListener(EXTERNAL_SERVER_EVENT, loadExternal);
    };
  }, [loadExternal]);

  const installed = builtinModels ?? [];
  const fallbackBuiltin = installed.find((model) => model.name === summaryModel)?.name ?? installed[0]?.name ?? null;
  const preferredBuiltin = preference.startsWith('builtIn:') ? preference.slice('builtIn:'.length) : null;
  const builtinModel = installed.some((model) => model.name === preferredBuiltin) ? preferredBuiltin : fallbackBuiltin;
  const useExternal = preference === 'external' && externalModel !== null;
  const value = useExternal ? 'external' : builtinModel ? `builtIn:${builtinModel}` : '';
  const choice: RecapModelChoice = useExternal ? { model: 'external' } : { model: 'builtIn', builtinModel };

  return {
    loading: builtinModels === null,
    value,
    choice,
    builtinModels: installed,
    externalModel,
    ready: useExternal || builtinModel !== null,
    choose: writePreference,
  };
}

export function RecapModelSelect({ id, recap }: { id: string; recap: ReturnType<typeof useRecapModel> }) {
  const { t } = useI18n();
  const { loading, value, builtinModels, externalModel, choose } = recap;

  return (
    <Select value={value} disabled={loading} onValueChange={choose}>
      <SelectTrigger id={id}>
        <SelectValue placeholder={t(loading ? 'Loading models...' : 'No model available')} />
      </SelectTrigger>
      <SelectContent>
        <SelectGroup>
          <SelectLabel>{t('Built-in (offline)')}</SelectLabel>
          {builtinModels.length > 0 ? builtinModels.map((model) => (
            <SelectItem key={model.name} value={`builtIn:${model.name}`}>{model.display_name || model.name}</SelectItem>
          )) : (
            <SelectItem value="builtIn:none" disabled>{t('No built-in model is installed')}</SelectItem>
          )}
        </SelectGroup>
        <SelectGroup>
          <SelectLabel>{t('External OpenAI-compatible server')}</SelectLabel>
          {externalModel ? (
            <SelectItem value="external">{externalModel}</SelectItem>
          ) : (
            <SelectItem value="external" disabled>{t('Not set up')}</SelectItem>
          )}
        </SelectGroup>
      </SelectContent>
    </Select>
  );
}

export function RecapModelSettings() {
  const { t } = useI18n();
  const recap = useRecapModel();

  return (
    <div className="bg-white rounded-lg border border-slate-200 p-6 shadow-sm">
      <div className="flex flex-col gap-4 sm:flex-row sm:items-start sm:justify-between">
        <div>
          <h3 className="text-lg font-semibold text-slate-900 mb-2">{t('Recap Model')}</h3>
          <p className="text-sm text-slate-600">{t('The model that writes recaps from a scenario. You can also change it right before generating.')}</p>
          {recap.choice.model === 'external' && (
            <p className="mt-2 text-xs text-slate-500">{t('Source texts will be sent to the configured OpenAI-compatible server.')}</p>
          )}
          {!recap.loading && !recap.ready && (
            <p className="mt-2 text-xs text-amber-700">{t('Install a built-in model or set up the external server in the Summary section.')}</p>
          )}
        </div>
        <div className="w-full shrink-0 sm:w-72">
          <RecapModelSelect id="recap-model" recap={recap} />
        </div>
      </div>
    </div>
  );
}
