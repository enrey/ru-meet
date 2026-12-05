'use client';

import { useId } from 'react';
import { SlidersHorizontal } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Dialog, DialogClose, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, DialogTrigger } from '@/components/ui/dialog';
import { TtsVoicePicker } from '@/components/TtsVoicePicker';
import { PronunciationDictionary } from '@/components/PronunciationDictionary';
import { useI18n } from '@/lib/i18n';
import { useRecapSpeechOptions, type RecapSpeechOptions } from '@/lib/recap-speech-options';

/** The Qwen3-TTS checkpoint that reads stress marks (U+0301 after the vowel). */
export const STRESS_TTS_MODEL = '1.7b-ru-stress';
/** The speech models that follow stress marks: RU-Stress was trained on them, Higgs Audio v3 reads them too. */
const STRESS_READING_MODELS = [STRESS_TTS_MODEL, 'higgs-v3-q8'];

/** Whether the speech model `model` follows stress marks. */
export const readsStressMarks = (model: string | null) => model !== null && STRESS_READING_MODELS.includes(model);

const OPTIONS: { key: keyof RecapSpeechOptions; label: string; hint: string }[] = [
  {
    key: 'stress',
    label: 'Place stress marks',
    hint: 'RUAccent marks the stressed vowels, homographs by the sentence. Marks already in the text stay. The dictionary (~34 MB) downloads on first use.',
  },
  {
    key: 'yo',
    label: 'Restore «ё»',
    hint: 'RUAccent puts «ё» back where its dictionary is sure: «елка» → «ёлка». Words read both ways, like «все/всё», stay as written. Works with every model; the dictionary (~34 MB) downloads on first use.',
  },
  {
    key: 'normalizeText',
    label: 'Normalize the text',
    hint: 'Numbers, dates, times, money and units are read as words in the right case: «в 2026 году» → «в две тысячи двадцать шестом году».',
  },
  {
    key: 'evenLoudness',
    label: 'Even the loudness',
    hint: 'Silence around each sentence is trimmed and every sentence is brought to −16 LUFS, so paragraphs sound alike.',
  },
];

/**
 * What every voicing of the recap uses: «Voice everything», a paragraph and its
 * regeneration. The choice is remembered; each combination keeps its own audio,
 * so a paragraph can be heard with and without.
 */
export function RecapSpeechSettings({
  ttsModel,
  disabled,
  onVoiceChange,
}: {
  ttsModel: string | null;
  disabled?: boolean;
  onVoiceChange?: (voice: string) => void;
}) {
  const { t } = useI18n();
  const id = useId();
  const [options, setOptions] = useRecapSpeechOptions();
  const stressReadable = readsStressMarks(ttsModel);
  const active = OPTIONS.filter(({ key }) => options[key] && (key !== 'stress' || stressReadable)).length;

  return (
    <Dialog>
      <DialogTrigger asChild>
        <Button type="button" variant="outline" disabled={disabled}>
          <SlidersHorizontal aria-hidden />
          {t('Settings…')}
          {active > 0 && (
            <span className="rounded-full bg-indigo-100 px-1.5 text-xs font-semibold tabular-nums text-indigo-700">{active}</span>
          )}
        </Button>
      </DialogTrigger>
      <DialogContent className="max-h-[90vh] max-w-2xl overflow-y-auto rounded-2xl border-slate-200">
        <DialogHeader>
          <DialogTitle>{t('Voicing settings')}</DialogTitle>
          <DialogDescription>{t('Used by «Voice everything» and by voicing or regenerating a paragraph. Each combination keeps its own audio.')}</DialogDescription>
        </DialogHeader>
        <section aria-labelledby={`${id}-voice-title`} className="space-y-2 rounded-xl border border-slate-200 p-3">
          <div>
            <label id={`${id}-voice-title`} htmlFor={`${id}-voice`} className="block text-sm font-medium text-slate-900">{t('Voice')}</label>
            <p className="mt-0.5 text-xs leading-5 text-slate-600">
              {t('The model clones the voice of a short recording. Add any recording of clear speech: it is cut to 10 seconds at a pause. Each voice keeps its own audio.')}
            </p>
          </div>
          <TtsVoicePicker id={`${id}-voice`} onChange={onVoiceChange} />
        </section>
        <div className="space-y-2">
          {OPTIONS.map(({ key, label, hint }) => {
            const unavailable = key === 'stress' && !stressReadable;
            return (
              <label
                key={key}
                htmlFor={`${id}-${key}`}
                className={`flex gap-3 rounded-xl border p-3 transition-colors ${
                  unavailable ? 'cursor-not-allowed border-slate-200 bg-slate-50 opacity-70' : 'cursor-pointer border-slate-200 hover:bg-slate-50'
                }`}
              >
                <input
                  id={`${id}-${key}`}
                  type="checkbox"
                  checked={options[key] && !unavailable}
                  disabled={unavailable}
                  onChange={(event) => setOptions({ ...options, [key]: event.target.checked })}
                  className="mt-0.5 h-4 w-4 shrink-0 cursor-pointer accent-indigo-600 disabled:cursor-not-allowed"
                />
                <span className="min-w-0">
                  <span className="block text-sm font-medium text-slate-900">{t(label)}</span>
                  <span className="mt-0.5 block text-xs leading-5 text-slate-600">
                    {unavailable
                      ? t('The selected speech model does not read stress marks; choose Qwen3-TTS 1.7B RU-Stress or Higgs Audio in settings')
                      : t(hint)}
                  </span>
                </span>
              </label>
            );
          })}
        </div>
        <PronunciationDictionary />
        <DialogFooter>
          <DialogClose asChild>
            <Button type="button" variant="blue">{t('Done')}</Button>
          </DialogClose>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
