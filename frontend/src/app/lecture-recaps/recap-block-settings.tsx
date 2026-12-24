'use client';

import { useId } from 'react';
import { Button } from '@/components/ui/button';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { useI18n } from '@/lib/i18n';
import {
  EMOTIONS, EXPRESSIVENESS, PITCHES, SPEEDS, STYLES, VOICING_LABELS,
  type BlockVoicing,
} from '@/lib/recap-expression';

/** Higgs Audio v3: the model that reads the expression tags. */
export const EXPRESSIVE_TTS_MODEL = 'higgs-v3-q8';

export interface TtsVoice {
  id: string;
  /** Empty for the bundled voice. */
  name: string;
  builtIn: boolean;
}

const NONE = 'none';

/** One paragraph's voicing: its voice, and for Higgs how it is said. */
export function RecapBlockSettings({
  voicing,
  voices,
  recapVoice,
  ttsModel,
  onChange,
}: {
  voicing: BlockVoicing;
  voices: TtsVoice[];
  /** The voice the recap is read with, which a block follows by default. */
  recapVoice: string | null;
  ttsModel: string | null;
  onChange: (voicing: BlockVoicing) => void;
}) {
  const { t } = useI18n();
  const id = useId();
  const expressive = ttsModel === EXPRESSIVE_TTS_MODEL;

  const voiceName = (voice: TtsVoice | undefined) => !voice ? '' : voice.builtIn ? t('Standard voice') : voice.name;
  const recapVoiceName = voiceName(voices.find((voice) => voice.id === recapVoice) ?? voices.find((voice) => voice.builtIn));
  const set = (key: keyof BlockVoicing, value: string) => onChange({ ...voicing, [key]: value === NONE ? undefined : value });
  const customized = Object.entries(voicing).some(([key, value]) => key !== 'source' && Boolean(value));

  const choice = (key: keyof BlockVoicing, label: string, values: readonly string[], noneLabel: string) => (
    <div className="space-y-1">
      <label htmlFor={`${id}-${key}`} className="text-xs font-medium text-slate-700">{t(label)}</label>
      <Select value={voicing[key] ?? NONE} onValueChange={(value) => set(key, value)}>
        <SelectTrigger id={`${id}-${key}`} className="h-8 text-sm">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          <SelectItem value={NONE}>{t(noneLabel)}</SelectItem>
          {values.map((value) => (
            <SelectItem key={value} value={value}>{t(VOICING_LABELS[value] ?? value)}</SelectItem>
          ))}
        </SelectContent>
      </Select>
    </div>
  );

  return (
    <div className="mt-4 space-y-4">
      <div className="space-y-1">
        <label htmlFor={`${id}-voice`} className="text-xs font-medium text-slate-700">{t('Voice')}</label>
        <Select value={voicing.voice && voices.some((voice) => voice.id === voicing.voice) ? voicing.voice : NONE} onValueChange={(value) => set('voice', value)}>
          <SelectTrigger id={`${id}-voice`} className="h-8 text-sm">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value={NONE}>{t('As in the recap ({voice})', { voice: recapVoiceName })}</SelectItem>
            {voices.map((voice) => (
              <SelectItem key={voice.id} value={voice.id}>{voiceName(voice)}</SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>

      <fieldset className="space-y-3 border-t border-slate-100 pt-3">
        <legend className="pt-3 text-xs font-semibold uppercase tracking-wide text-slate-500">{t('Expression')}</legend>
        <p className={`text-xs ${expressive ? 'text-slate-500' : 'text-amber-700'}`}>
          {t(expressive
            ? 'Applies to every sentence of the paragraph.'
            : 'Only Higgs Audio reads expression; the current model ignores it.')}
        </p>
        {choice('emotion', 'Emotion', EMOTIONS, 'Neutral')}
        {choice('speed', 'Tempo', SPEEDS, 'Normal')}
        {choice('pitch', 'Pitch', PITCHES, 'Normal')}
        {choice('expressive', 'Expressiveness', EXPRESSIVENESS, 'Normal')}
        {choice('style', 'Style', STYLES, 'Ordinary speech')}
      </fieldset>

      <Button type="button" variant="outline" size="sm" disabled={!customized} onClick={() => onChange({ source: voicing.source })}>
        {t('Reset paragraph settings')}
      </Button>
    </div>
  );
}

/** A short line of what a paragraph's settings change, for its card. */
export function voicingSummary(voicing: BlockVoicing, voiceName: (id: string) => string | undefined, t: (key: string) => string): string[] {
  const parts: string[] = [];
  if (voicing.voice) parts.push(voiceName(voicing.voice) ?? voicing.voice);
  for (const value of [voicing.emotion, voicing.speed, voicing.pitch, voicing.expressive, voicing.style]) {
    if (value) parts.push(t(VOICING_LABELS[value] ?? value));
  }
  return parts;
}
