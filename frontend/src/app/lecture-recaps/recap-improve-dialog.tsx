'use client';

import { useId, useState, type FormEvent } from 'react';
import Link from 'next/link';
import { Info, Loader2, Settings, Wand2 } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, DialogTrigger } from '@/components/ui/dialog';
import { Textarea } from '@/components/ui/textarea';
import { RecapModelSelect, useRecapModel, type RecapModelChoice } from '@/components/RecapModelSelect';
import { useI18n } from '@/lib/i18n';
import { IMPROVE_PROMPT_TEMPLATE } from './default-improve-prompt';

const OPTIONS_KEY = 'recap-improve-options';

interface ImproveOptions {
  /** `[pause …]` and `[rate:…]` tags, which the voicing carries out. */
  markup: boolean;
}

function loadOptions(): ImproveOptions {
  if (typeof window === 'undefined') return { markup: true };
  try {
    const saved = JSON.parse(window.localStorage.getItem(OPTIONS_KEY) ?? 'null') as Partial<ImproveOptions> | null;
    return { markup: saved?.markup !== false };
  } catch {
    return { markup: true };
  }
}

/**
 * A second model pass over the finished recap. For now it marks pauses and
 * tempo; the words stay, only the tags are taken from the model's answer.
 */
export function RecapImproveDialog({
  disabled,
  improving,
  onImprove,
}: {
  disabled: boolean;
  improving: boolean;
  onImprove: (prompt: string, model: RecapModelChoice) => void;
}) {
  const { t } = useI18n();
  const id = useId();
  const [open, setOpen] = useState(false);
  const [options, setOptions] = useState<ImproveOptions>(loadOptions);
  const [prompt, setPrompt] = useState<string | null>(null);
  const recapModel = useRecapModel();
  const promptText = prompt ?? IMPROVE_PROMPT_TEMPLATE;
  const ready = options.markup && Boolean(promptText.trim()) && recapModel.ready;

  function changeOptions(next: ImproveOptions) {
    setOptions(next);
    try {
      window.localStorage.setItem(OPTIONS_KEY, JSON.stringify(next));
    } catch {
      // Storage unavailable: the choice lasts for this session.
    }
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (disabled || improving || !ready) return;
    setOpen(false);
    onImprove(promptText, recapModel.choice);
  }

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>
        <Button type="button" variant="outline" disabled={disabled || improving}>
          {improving ? <Loader2 aria-hidden className="motion-safe:animate-spin" /> : <Wand2 aria-hidden />}
          {t(improving ? 'Improving…' : 'Improvement')}
        </Button>
      </DialogTrigger>
      <DialogContent className="max-h-[90vh] w-[calc(100%_-_2rem)] max-w-3xl overflow-y-auto rounded-2xl border-slate-200">
        <DialogHeader>
          <DialogTitle>{t('Recap improvement')}</DialogTitle>
          <DialogDescription>{t('A second model pass over the finished recap text.')}</DialogDescription>
        </DialogHeader>
        <form className="space-y-4" onSubmit={submit}>
          <div className="space-y-1.5">
            <label htmlFor={`${id}-model`} className="block text-sm font-medium">{t('Model')}</label>
            <RecapModelSelect id={`${id}-model`} recap={recapModel} />
            <div className="space-y-1.5 pt-1">
              {recapModel.choice.model === 'external' && (
                <p className="text-xs text-slate-600">{t('The recap text will be sent to the configured OpenAI-compatible server.')}</p>
              )}
              <Button asChild variant="link" size="sm" className="h-auto p-0 text-indigo-700">
                <Link href="/settings#recaps" onClick={() => setOpen(false)}>
                  <Settings aria-hidden />
                  {t('Model settings for recaps')}
                </Link>
              </Button>
            </div>
          </div>

          <label
            htmlFor={`${id}-markup`}
            className="flex cursor-pointer gap-3 rounded-xl border border-slate-200 p-3 transition-colors hover:bg-slate-50"
          >
            <input
              id={`${id}-markup`}
              type="checkbox"
              checked={options.markup}
              onChange={(event) => changeOptions({ ...options, markup: event.target.checked })}
              className="mt-0.5 h-4 w-4 shrink-0 cursor-pointer accent-indigo-600"
            />
            <span className="min-w-0">
              <span className="block text-sm font-medium text-slate-900">{t('Pause and tempo markup')}</span>
              <span className="mt-0.5 block text-xs leading-5 text-slate-600">
                {t('The model marks pauses as [pause 800ms] and tempo as [rate:0.9]; the voicing puts the silence in and changes the tempo.')}
              </span>
            </span>
          </label>

          <div className="flex gap-3 rounded-lg border border-sky-200 bg-sky-50 p-3 text-sm text-sky-900">
            <Info aria-hidden className="mt-0.5 h-4 w-4 shrink-0 text-sky-600" />
            <p>{t('The recap text is run through the model once more, part by part. Its words stay as they are: only the tags are taken from the answer, and earlier markup is replaced. The result is saved together with unsaved edits.')}</p>
          </div>

          <div className="space-y-1.5">
            <div className="flex items-center justify-between gap-3">
              <label htmlFor={`${id}-prompt`} className="block text-sm font-medium">{t('Improvement prompt')}</label>
              {prompt !== null && prompt !== IMPROVE_PROMPT_TEMPLATE && (
                <Button type="button" variant="link" size="sm" className="h-auto p-0 text-indigo-700" onClick={() => setPrompt(null)}>
                  {t('Restore the default prompt')}
                </Button>
              )}
            </div>
            <Textarea
              id={`${id}-prompt`}
              value={promptText}
              onChange={(event) => setPrompt(event.target.value)}
              disabled={!options.markup}
              rows={12}
              required
              className="min-h-48 resize-y text-sm leading-6"
            />
          </div>

          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => setOpen(false)}>{t('Cancel')}</Button>
            <Button type="submit" variant="blue" disabled={!ready}>
              <Wand2 aria-hidden />
              {t('Improve')}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
