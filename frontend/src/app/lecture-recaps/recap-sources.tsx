import { useState } from 'react';
import { Copy, Loader2, Pencil, Trash2 } from 'lucide-react';
import { invoke } from '@tauri-apps/api/core';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Textarea } from '@/components/ui/textarea';
import { useI18n } from '@/lib/i18n';
import { AddRecapSourceDialog, SOURCE_TYPES, type RecapSource } from './create-recap-dialog';
import { RecapScenarioDialog, type RecapModel } from './recap-scenario-dialog';

type CreationMode = 'scenario' | 'copy';

export function RecapSources({ id, sources, savingRecap, hasRecap, generating, generationError, onChange, onCopy, onGenerate }: {
  id: string;
  sources: RecapSource[];
  savingRecap: boolean;
  hasRecap: boolean;
  generating: boolean;
  generationError: string | null;
  onChange: (sources: RecapSource[]) => void;
  onCopy: (text: string) => void;
  onGenerate: (source: string, prompt: string, model: RecapModel) => void;
}) {
  const { t } = useI18n();
  const [edit, setEdit] = useState<{ id: string; text: string } | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);
  const [savingSource, setSavingSource] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [scenarioOpen, setScenarioOpen] = useState(false);
  const [pendingCreation, setPendingCreation] = useState<CreationMode | null>(null);
  const sourceText = sources.map((source) => source.text).filter((text) => text.trim()).join('\n\n');
  const actionsDisabled = savingRecap || generating || savingSource || edit !== null || removing !== null;

  function create(mode: CreationMode) {
    if (mode === 'scenario') setScenarioOpen(true);
    else onCopy(sourceText);
  }

  function requestCreation(mode: CreationMode) {
    if (actionsDisabled || !sourceText) return;
    if (hasRecap) setPendingCreation(mode);
    else create(mode);
  }

  async function changeSource(command: 'edit_recap_source' | 'remove_recap_source', sourceId: string, text?: string) {
    if (savingSource) return;
    setSavingSource(true);
    setError(null);
    try {
      onChange(await invoke<RecapSource[]>(command, { id, sourceId, text }));
      setEdit(null);
      setRemoving(null);
    } catch (reason) {
      setError(String(reason));
    } finally {
      setSavingSource(false);
    }
  }

  return (
    <div className="max-w-5xl space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap gap-2">
          <RecapScenarioDialog
            open={scenarioOpen}
            onOpenChange={(open) => {
              if (open) requestCreation('scenario');
              else setScenarioOpen(false);
            }}
            disabled={actionsDisabled || !sourceText}
            generating={generating}
            onGenerate={(prompt, model) => onGenerate(sourceText, prompt, model)}
          />
          <Button type="button" variant="outline" disabled={actionsDisabled || !sourceText} onClick={() => requestCreation('copy')}>
            <Copy aria-hidden />
            {t('Create 1:1')}
          </Button>
        </div>
        <AddRecapSourceDialog recapId={id} disabled={actionsDisabled} onAdded={onChange} />
      </div>
      <Dialog open={pendingCreation !== null} onOpenChange={(open) => { if (!open) setPendingCreation(null); }}>
        <DialogContent className="max-w-md rounded-2xl border-slate-200">
          <DialogHeader>
            <DialogTitle>{t('Overwrite the recap?')}</DialogTitle>
            <DialogDescription>{t('The existing recap text will be replaced.')}</DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => setPendingCreation(null)}>{t('Cancel')}</Button>
            <Button type="button" variant="blue" onClick={() => {
              if (!pendingCreation) return;
              setPendingCreation(null);
              create(pendingCreation);
            }}>{t('Continue')}</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      {generationError && (
        <div role="alert" className="space-y-1 rounded-lg border border-red-200 bg-red-50 p-3 text-sm text-red-800">
          <p>{t('Could not generate recap')}</p>
          <p className="break-words text-xs">{t(generationError)}</p>
        </div>
      )}
      {sources.length === 0 && (
        <p className="rounded-xl border border-dashed border-slate-300 p-4 text-sm text-slate-600">{t('Add a source to start your recap.')}</p>
      )}
      <ul className="space-y-3">
        {sources.map((source) => {
          const { label, icon: Icon } = SOURCE_TYPES[source.kind];
          const name = source.kind === 'videoLink' ? t(label) : source.title ?? t(label);
          const editing = edit?.id === source.id ? edit : null;
          const confirming = removing === source.id;
          return (
            <li key={source.id} className="rounded-xl border border-slate-200 bg-white px-4 pb-4 pt-2">
              <div className="flex min-h-11 items-center gap-3">
                <Icon aria-hidden className="h-4 w-4 shrink-0 text-indigo-700" />
                <div className="min-w-0 flex-1">
                  <h2 className="break-words text-sm font-semibold text-slate-900">{name}</h2>
                  {source.title && source.kind !== 'videoLink' && (
                    <p className="mt-0.5 text-xs text-slate-600">{t(label)}</p>
                  )}
                </div>
                {source.kind === 'text' && (
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon"
                    className="h-11 w-11 shrink-0 text-slate-600"
                    title={t('Edit source')}
                    aria-label={t('Edit source')}
                    disabled={actionsDisabled}
                    onClick={() => { setEdit({ id: source.id, text: source.text }); setError(null); }}
                  >
                    <Pencil aria-hidden />
                  </Button>
                )}
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  className="h-11 w-11 shrink-0 text-slate-600 hover:text-red-700"
                  title={t('Remove source')}
                  aria-label={t('Remove source')}
                  disabled={actionsDisabled}
                  onClick={() => { setRemoving(source.id); setError(null); }}
                >
                  <Trash2 aria-hidden />
                </Button>
              </div>
              {source.kind === 'videoLink' && source.title && (
                <p className="mb-2 break-all text-xs text-slate-600">{source.title}</p>
              )}
              {source.kind === 'text' ? (
                <Textarea
                  key={editing ? 'editing' : 'preview'}
                  aria-label={t('Source text')}
                  value={editing?.text ?? source.text}
                  onChange={(event) => setEdit({ id: source.id, text: event.target.value })}
                  readOnly={!editing}
                  disabled={savingSource && !!editing}
                  autoFocus={!!editing}
                  rows={4}
                  className="mt-1 min-h-24 resize-y bg-slate-50 text-sm leading-6 text-slate-800"
                />
              ) : (
                <details className="text-sm text-slate-700">
                  <summary className="w-fit cursor-pointer rounded py-1 text-indigo-700 focus-visible:outline-indigo-500">
                    {t('Show transcript')}
                  </summary>
                  <div className="mt-2 max-h-72 overflow-y-auto whitespace-pre-wrap break-words rounded-lg bg-slate-50 p-3 leading-6">
                    {source.text}
                  </div>
                </details>
              )}
              {(editing || confirming) && (
                <div className="mt-3 space-y-2">
                  {error && <p role="alert" className="break-words text-sm text-red-700">{t('Could not update source')} · {t(error)}</p>}
                  {confirming && <p className="text-sm text-slate-600">{t('Remove this source from the recap?')}</p>}
                  <div className="flex flex-wrap items-center gap-2">
                    <Button
                      type="button"
                      variant={confirming ? 'destructive' : 'blue'}
                      disabled={savingSource || !!(editing && (!editing.text.trim() || editing.text === source.text))}
                      onClick={() => void changeSource(confirming ? 'remove_recap_source' : 'edit_recap_source', source.id, editing?.text)}
                    >
                      {savingSource && <Loader2 aria-hidden className="motion-safe:animate-spin" />}
                      {t(confirming ? 'Remove' : 'Save')}
                    </Button>
                    <Button type="button" variant="outline" disabled={savingSource} onClick={() => { setEdit(null); setRemoving(null); setError(null); }}>
                      {t('Cancel')}
                    </Button>
                  </div>
                </div>
              )}
            </li>
          );
        })}
      </ul>
    </div>
  );
}
