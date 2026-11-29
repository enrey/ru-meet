'use client';

import { useState, type FormEvent } from 'react';
import Link from 'next/link';
import { Loader2, Settings, Sparkles } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, DialogTrigger } from '@/components/ui/dialog';
import { Textarea } from '@/components/ui/textarea';
import { RecapModelSelect, useRecapModel, type RecapModelChoice } from '@/components/RecapModelSelect';
import { useI18n } from '@/lib/i18n';

export type RecapModel = RecapModelChoice;

export function RecapScenarioDialog({
  open,
  onOpenChange,
  disabled,
  generating,
  onGenerate,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  disabled: boolean;
  generating: boolean;
  onGenerate: (prompt: string, model: RecapModel) => void;
}) {
  const { t } = useI18n();
  const [prompt, setPrompt] = useState<string | null>(null);
  const recapModel = useRecapModel();
  const promptText = prompt ?? t('Create a five-minute recap of this text:');

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (disabled || generating || !promptText.trim() || !recapModel.ready) return;
    onOpenChange(false);
    onGenerate(promptText, recapModel.choice);
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogTrigger asChild>
        <Button type="button" variant="blue" disabled={disabled || generating}>
          {generating ? <Loader2 aria-hidden className="motion-safe:animate-spin" /> : <Sparkles aria-hidden />}
          {t(generating ? 'Writing the recap…' : 'Create from a scenario')}
        </Button>
      </DialogTrigger>
      <DialogContent className="max-h-[90vh] w-[calc(100%_-_2rem)] max-w-xl overflow-y-auto rounded-2xl border-slate-200">
        <DialogHeader>
          <DialogTitle>{t('From a scenario')}</DialogTitle>
          <DialogDescription>{t('Source texts will be added to your prompt.')}</DialogDescription>
        </DialogHeader>
        <form className="space-y-4" onSubmit={submit}>
          <div className="space-y-1.5">
            <label htmlFor="recap-scenario-model" className="block text-sm font-medium">{t('Model')}</label>
            <RecapModelSelect id="recap-scenario-model" recap={recapModel} />
            <div className="space-y-1.5 pt-1">
              {recapModel.choice.model === 'external' && (
                <p className="text-xs text-slate-600">{t('Source texts will be sent to the configured OpenAI-compatible server.')}</p>
              )}
              <Button asChild variant="link" size="sm" className="h-auto p-0 text-indigo-700">
                <Link href="/settings#recaps" onClick={() => onOpenChange(false)}>
                  <Settings aria-hidden />
                  {t('Model settings for recaps')}
                </Link>
              </Button>
            </div>
          </div>
          <div className="space-y-1.5">
            <label htmlFor="recap-scenario-prompt" className="block text-sm font-medium">{t('Scenario prompt')}</label>
            <Textarea id="recap-scenario-prompt" value={promptText} onChange={(event) => setPrompt(event.target.value)} rows={5} required />
          </div>
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => onOpenChange(false)}>{t('Cancel')}</Button>
            <Button type="submit" variant="blue" disabled={!promptText.trim() || !recapModel.ready}>
              <Sparkles aria-hidden />
              {t('Generate recap')}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
