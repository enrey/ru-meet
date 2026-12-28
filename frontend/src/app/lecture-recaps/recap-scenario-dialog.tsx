'use client';

import { useEffect, useId, useState, type FormEvent } from 'react';
import Link from 'next/link';
import { FileText, Settings, Sparkles } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Textarea } from '@/components/ui/textarea';
import { RecapModelSelect, useRecapModel, type RecapModelChoice } from '@/components/RecapModelSelect';
import { getIntlLocale, useI18n } from '@/lib/i18n';
import {
  applyScenarioParams,
  DEFAULT_PACE,
  DURATION_RANGE,
  durationScale,
  PACES,
  PART_BY_PART_CHARS,
  partPrompt,
  recommendedMinutes,
  SCENARIO_PROMPT_TEMPLATE,
  sourceShares,
  targetVolume,
  type ScenarioParams,
} from './default-scenario-prompt';

export type RecapModel = RecapModelChoice;

/** A source the voiceover is written from, with its text length. */
export interface ScenarioSource {
  id: string;
  name: string;
  chars: number;
  words: number;
}

/** One source retold on its own, with the prompt of its share. */
export interface ScenarioPart {
  sourceId: string;
  prompt: string;
}

const PARAMS_KEY = 'recap-scenario-params';

/** The pace saved last time; the duration starts at the recommended one for the sources. */
function loadPace(): number {
  if (typeof window === 'undefined') return DEFAULT_PACE;
  try {
    const saved = JSON.parse(window.localStorage.getItem(PARAMS_KEY) ?? 'null') as Partial<ScenarioParams> | null;
    const pace = Number(saved?.wordsPerMinute);
    return PACES.some((option) => option.wordsPerMinute === pace) ? pace : DEFAULT_PACE;
  } catch {
    return DEFAULT_PACE;
  }
}

/** How long the recap reads aloud, at what pace, and the text volume that takes. */
function VolumeCalculator({ params, recommended, sourceChars, onChange }: {
  params: ScenarioParams;
  recommended: number;
  /** The sources' total length: the slider reaches half the time they took to say. */
  sourceChars: number;
  onChange: (params: ScenarioParams) => void;
}) {
  const { t, locale } = useI18n();
  const id = useId();
  const numberFormat = new Intl.NumberFormat(getIntlLocale(locale));
  const volume = targetVolume(params);
  const { max, ticks } = durationScale(sourceChars, recommended);
  const span = max - DURATION_RANGE.min;
  const position = (value: number) => `${((value - DURATION_RANGE.min) / span) * 100}%`;

  return (
    <section aria-labelledby={`${id}-title`} className="rounded-xl border border-slate-200 bg-slate-50/60 p-4">
      <h3 id={`${id}-title`} className="text-sm font-semibold text-slate-900">{t('Audio lecture volume calculator')}</h3>
      <div className="mt-3 grid gap-5 sm:grid-cols-2">
        <div>
          <div className="flex items-baseline justify-between gap-2">
            <label htmlFor={`${id}-duration`} className="text-sm text-slate-600">{t('Duration')}</label>
            {params.minutes !== recommended && (
              <button
                type="button"
                onClick={() => onChange({ ...params, minutes: recommended })}
                className="ml-auto text-xs text-indigo-700 hover:underline"
              >
                {t('Recommended: {minutes} min', { minutes: recommended })}
              </button>
            )}
            <span className="text-base font-semibold tabular-nums text-slate-900">{t('{minutes} min', { minutes: params.minutes })}</span>
          </div>
          <input
            id={`${id}-duration`}
            type="range"
            min={DURATION_RANGE.min}
            max={max}
            step={1}
            value={params.minutes}
            onChange={(event) => onChange({ ...params, minutes: Number(event.target.value) })}
            className="mt-3 w-full cursor-pointer accent-indigo-500"
          />
          <div aria-hidden className="relative mt-1 h-4 text-[11px] tabular-nums text-slate-500">
            {ticks.map((tick, index) => (
              <span
                key={tick}
                className="absolute"
                style={{
                  left: position(tick),
                  transform: index === 0 ? 'none' : index === ticks.length - 1 ? 'translateX(-100%)' : 'translateX(-50%)',
                }}
              >
                {tick}
              </span>
            ))}
          </div>
        </div>
        <fieldset>
          <legend className="text-sm text-slate-600">{t('Narration pace')}</legend>
          <div className="mt-2 space-y-1">
            {PACES.map(({ wordsPerMinute, label }) => (
              <label key={wordsPerMinute} className="flex cursor-pointer items-center gap-2.5 rounded-md px-1 py-0.5 text-sm text-slate-800 hover:bg-white">
                <input
                  type="radio"
                  name={`${id}-pace`}
                  value={wordsPerMinute}
                  checked={params.wordsPerMinute === wordsPerMinute}
                  onChange={() => onChange({ ...params, wordsPerMinute })}
                  className="h-4 w-4 cursor-pointer accent-indigo-500"
                />
                <span>
                  <span className="font-medium tabular-nums">{t('{count} words/min', { count: wordsPerMinute })}</span>
                  <span className="text-slate-500"> — {t(label)}</span>
                </span>
              </label>
            ))}
          </div>
        </fieldset>
      </div>
      <div className="mt-4 flex flex-wrap items-baseline gap-x-4 gap-y-1 border-t border-slate-200 pt-3" aria-live="polite">
        <span className="text-sm text-slate-600">{t('Target text volume')}</span>
        <span className="text-xl font-bold tabular-nums text-slate-900">{t('{count} words', { count: numberFormat.format(volume.words) })}</span>
        <span className="text-xs tabular-nums text-slate-500">
          {t('Allowed range: {min}–{max} words', { min: numberFormat.format(volume.min), max: numberFormat.format(volume.max) })}
        </span>
      </div>
    </section>
  );
}

/** Writes a new voiceover from the sources named; opened from the sources list. */
export function RecapScenarioDialog({
  open,
  onOpenChange,
  sources,
  onGenerate,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** The sources the voiceover is written from, in the recap's order. */
  sources: ScenarioSource[];
  /** `parts` is set when each source is retold on its own in its share of the duration. */
  onGenerate: (prompt: string, model: RecapModel, parts: ScenarioPart[] | null) => void;
}) {
  const { t, locale } = useI18n();
  const numberFormat = new Intl.NumberFormat(getIntlLocale(locale));
  const totalChars = sources.reduce((sum, source) => sum + source.chars, 0);
  const recommended = recommendedMinutes(totalChars);
  const [prompt, setPrompt] = useState<string | null>(null);
  const [params, setParams] = useState<ScenarioParams>(() => ({ minutes: recommended, wordsPerMinute: loadPace() }));
  const recapModel = useRecapModel();
  const promptText = applyScenarioParams(prompt ?? SCENARIO_PROMPT_TEMPLATE, params);
  const isDefaultPrompt = promptText === applyScenarioParams(SCENARIO_PROMPT_TEMPLATE, params);
  const shares = sourceShares(sources, params.minutes);
  const partByPart = sources.length > 1 && totalChars > PART_BY_PART_CHARS;
  const sourceKey = sources.map((source) => source.id).join(' ');

  useEffect(() => {
    if (open) setParams((current) => ({ ...current, minutes: recommended }));
  }, [open, sourceKey, recommended]);

  function changeParams(next: ScenarioParams) {
    setParams(next);
    try {
      window.localStorage.setItem(PARAMS_KEY, JSON.stringify({ wordsPerMinute: next.wordsPerMinute }));
    } catch {
    }
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!sources.length || !promptText.trim() || !recapModel.ready) return;
    const template = prompt ?? SCENARIO_PROMPT_TEMPLATE;
    const parts = partByPart
      ? sources.map((source, index) => ({
        sourceId: source.id,
        prompt: partPrompt(template, params, shares[index], index, sources.length, source.name),
      }))
      : null;
    onOpenChange(false);
    onGenerate(promptText, recapModel.choice, parts);
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[90vh] w-[calc(100%_-_2rem)] max-w-3xl overflow-y-auto rounded-2xl border-slate-200">
        <DialogHeader>
          <DialogTitle>{t('New voiceover from a scenario')}</DialogTitle>
          <DialogDescription>{t('The texts of these sources will be added to your prompt; the other voiceovers stay.')}</DialogDescription>
        </DialogHeader>
        <form className="space-y-4" onSubmit={submit}>
          <div>
            <ul aria-label={t('Voiceover sources')} className="divide-y divide-slate-100 rounded-xl border border-slate-200">
              {sources.map((source, index) => {
                const target = Math.round(shares[index] * params.wordsPerMinute);
                const kept = source.words ? Math.min(100, Math.max(1, Math.round((target / source.words) * 100))) : 100;
                return (
                  <li key={source.id} className="flex min-w-0 items-center gap-2 px-3 py-1.5 text-sm">
                    <span aria-hidden className="w-5 shrink-0 text-right text-xs font-semibold tabular-nums text-slate-400">{index + 1}</span>
                    <FileText aria-hidden className="h-4 w-4 shrink-0 text-indigo-600" />
                    <div className="min-w-0 flex-1">
                      <p className="truncate" title={source.name}>{source.name}</p>
                      <p className="truncate text-xs tabular-nums text-slate-500">
                        {t('{chars} characters · {words} words → ≈ {target} words', {
                          chars: numberFormat.format(source.chars),
                          words: numberFormat.format(source.words),
                          target: numberFormat.format(target),
                        })}
                        {kept < 100 && <span className="ml-1 font-medium text-slate-700">{t('({percent}% of the original)', { percent: kept })}</span>}
                      </p>
                    </div>
                    <span className="shrink-0 tabular-nums text-slate-600" title={t('Share of the voiceover by the source length')}>
                      {t('≈ {minutes} min', { minutes: shares[index] < 1 ? '<1' : Math.round(shares[index]) })}
                    </span>
                  </li>
                );
              })}
            </ul>
            {partByPart && (
              <p className="mt-1.5 text-xs text-slate-600">
                {t('Each source is retold on its own in its share of the duration, then the parts follow in this order.')}
              </p>
            )}
          </div>
          <div className="space-y-1.5">
            <label htmlFor="recap-scenario-model" className="block text-sm font-medium">{t('Model')}</label>
            <RecapModelSelect id="recap-scenario-model" recap={recapModel} />
            <div className="space-y-1.5 pt-1">
              {recapModel.choice.model === 'external' && (
                <p className="text-xs text-slate-600">{t('Source texts will be sent to the configured OpenAI-compatible server.')}</p>
              )}
              <Button asChild variant="link" size="sm" className="h-auto p-0 text-indigo-700">
                <Link href="/settings#general" onClick={() => onOpenChange(false)}>
                  <Settings aria-hidden />
                  {t('Model settings for recaps')}
                </Link>
              </Button>
            </div>
          </div>
          <VolumeCalculator params={params} recommended={recommended} sourceChars={totalChars} onChange={changeParams} />
          <div className="space-y-1.5">
            <div className="flex items-center justify-between gap-3">
              <label htmlFor="recap-scenario-prompt" className="block text-sm font-medium">{t('Scenario prompt')}</label>
              {!isDefaultPrompt && (
                <Button type="button" variant="link" size="sm" className="h-auto p-0 text-indigo-700" onClick={() => setPrompt(null)}>
                  {t('Restore the default prompt')}
                </Button>
              )}
            </div>
            <Textarea
              id="recap-scenario-prompt"
              value={promptText}
              onChange={(event) => setPrompt(event.target.value)}
              rows={14}
              required
              className="min-h-56 resize-y text-sm leading-6"
            />
          </div>
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => onOpenChange(false)}>
              {t('Cancel')}
            </Button>
            <Button type="submit" variant="blue" disabled={!sources.length || !promptText.trim() || !recapModel.ready}>
              <Sparkles aria-hidden />
              {t('Write the voiceover')}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
