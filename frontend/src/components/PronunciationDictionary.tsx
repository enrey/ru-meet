'use client';

import { useEffect, useId, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Plus, Trash2 } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { useI18n } from '@/lib/i18n';

interface Entry {
  find: string;
  say: string;
  /** A speech model id; empty for every model. */
  model: string;
  enabled: boolean;
}

const MODELS: { id: string; label: string }[] = [
  { id: '', label: 'All models' },
  { id: 'higgs-v3-q8', label: 'Higgs Audio' },
  { id: '1.7b-ru-stress', label: 'Qwen RU-Stress' },
  { id: '1.7b', label: 'Qwen 1.7B' },
  { id: '0.6b', label: 'Qwen 0.6B' },
];

export const PRONUNCIATION_CHANGE_EVENT = 'tts-pronunciation-change';

/**
 * Words the speech models say wrong and how to write them for synthesis
 * instead. Only the text sent to the model changes; it is saved as it is
 * typed, and the recap pages voice the affected paragraphs anew.
 */
export function PronunciationDictionary() {
  const { t } = useI18n();
  const id = useId();
  const [entries, setEntries] = useState<Entry[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const saveTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    void invoke<Entry[]>('tts_pronunciation_entries').then(setEntries, (reason) => setError(String(reason)));
  }, []);

  useEffect(() => () => {
    if (saveTimer.current) clearTimeout(saveTimer.current);
  }, []);

  const change = (next: Entry[]) => {
    setEntries(next);
    if (saveTimer.current) clearTimeout(saveTimer.current);
    saveTimer.current = setTimeout(() => {
      invoke('tts_save_pronunciation_entries', { entries: next }).then(
        () => {
          setError(null);
          window.dispatchEvent(new CustomEvent(PRONUNCIATION_CHANGE_EVENT));
        },
        (reason) => setError(String(reason)),
      );
    }, 500);
  };
  const update = (index: number, patch: Partial<Entry>) =>
    entries && change(entries.map((entry, at) => (at === index ? { ...entry, ...patch } : entry)));

  return (
    <section aria-labelledby={`${id}-title`} className="space-y-2 rounded-xl border border-slate-200 p-3">
      <div>
        <h3 id={`${id}-title`} className="text-sm font-medium text-slate-900">{t('Pronunciation dictionary')}</h3>
        <p className="mt-0.5 text-xs leading-5 text-slate-600">
          {t('A word the model says wrong, and how to write it so that it says it right: «более» → «б+олие». «+» before or right after a vowel stresses it. Only the text for the model changes.')}
        </p>
      </div>
      {entries === null ? null : (
        <ul className="space-y-1.5">
          {entries.map((entry, index) => (
            <li key={index} className="flex items-center gap-1.5">
              <input
                type="checkbox"
                aria-label={t('Use this correction')}
                checked={entry.enabled}
                onChange={(event) => update(index, { enabled: event.target.checked })}
                className="h-4 w-4 shrink-0 cursor-pointer accent-indigo-600"
              />
              <Input
                aria-label={t('Word')}
                placeholder={t('Word')}
                value={entry.find}
                onChange={(event) => update(index, { find: event.target.value })}
                className="h-8 min-w-0 flex-1 text-sm"
              />
              <span aria-hidden className="text-slate-400">→</span>
              <Input
                aria-label={t('How to say it')}
                placeholder={t('How to say it')}
                value={entry.say}
                onChange={(event) => update(index, { say: event.target.value })}
                className="h-8 min-w-0 flex-1 text-sm"
              />
              <select
                aria-label={t('Model')}
                value={entry.model}
                onChange={(event) => update(index, { model: event.target.value })}
                className="h-8 shrink-0 rounded-md border border-slate-200 bg-white px-1.5 text-xs text-slate-700"
              >
                {MODELS.map((model) => <option key={model.id} value={model.id}>{t(model.label)}</option>)}
              </select>
              <Button
                type="button"
                variant="ghost"
                size="icon"
                aria-label={t('Remove')}
                title={t('Remove')}
                onClick={() => change(entries.filter((_, at) => at !== index))}
                className="h-8 w-8 shrink-0 text-slate-500"
              >
                <Trash2 aria-hidden />
              </Button>
            </li>
          ))}
        </ul>
      )}
      <Button
        type="button"
        variant="outline"
        size="sm"
        disabled={entries === null}
        onClick={() => entries && change([...entries, { find: '', say: '', model: '', enabled: true }])}
      >
        <Plus aria-hidden />
        {t('Add a word')}
      </Button>
      {error && <p className="text-xs text-red-600">{t(error)}</p>}
    </section>
  );
}
