'use client';

import { Suspense, useEffect, useRef, useState } from 'react';
import Link from 'next/link';
import { useSearchParams } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { ArrowLeft, AudioLines, ClipboardList, Loader2, Sparkles } from 'lucide-react';
import { VoiceoverSourceFilter } from '../voiceover-source-filter';
import { toast } from 'sonner';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { PhoneToggle } from '@/components/Phone/PhoneSync';
import { EditablePageTitle } from '@/components/EditablePageTitle';
import { Button } from '@/components/ui/button';
import { useMeetingPlayer } from '@/contexts/MeetingPlaybackContext';
import { useI18n } from '@/lib/i18n';
import { type RecapSource } from '../create-recap-dialog';
import { type RecapModel, type ScenarioPart } from '../recap-scenario-dialog';
import { RecapSources } from '../recap-sources';
import { VoiceoverEditor, type SavedAudioFile } from '../voiceover-editor';
import { useTasks, type ScenarioWritten } from '@/contexts/TasksContext';
import { voiceoverSources, type RecapVoiceover, type VoiceoverGuard } from '../voiceovers';

interface SavedRecap {
  title: string;
  sources: RecapSource[];
  voiceovers: RecapVoiceover[];
  audio: SavedAudioFile | null;
}

type LoadState =
  | { kind: 'loading' | 'missing' | 'error' }
  | { kind: 'ready'; recap: SavedRecap };

type Tab = 'sources' | 'voiceovers';

function LoadingRecap() {
  const { t } = useI18n();
  return (
    <p role="status" className="flex items-center gap-2 py-6 text-sm text-slate-600">
      <Loader2 aria-hidden className="h-4 w-4 motion-safe:animate-spin" />
      {t('Loading...')}
    </p>
  );
}

function TabCount({ count }: { count: number }) {
  return (
    <span className="ml-0.5 min-w-5 rounded-full bg-slate-200 px-1.5 text-center text-xs tabular-nums text-slate-700 group-aria-pressed:bg-indigo-100 group-aria-pressed:text-indigo-700">
      {count}
    </span>
  );
}

function RecapDetails({ id, openVoiceovers, openVoiceover }: { id: string | null; openVoiceovers: boolean; openVoiceover: string | null }) {
  const { t } = useI18n();
  const player = useMeetingPlayer();
  const [load, setLoad] = useState<LoadState>({ kind: id ? 'loading' : 'missing' });
  const [attempt, setAttempt] = useState(0);
  const [tab, setTab] = useState<Tab>('sources');
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [highlighted, setHighlighted] = useState<string | null>(null);
  const [sourceFilter, setSourceFilter] = useState<string | null>(null);
  const tasks = useTasks();
  const generating = tasks.tasks.some((task) => task.kind === 'recap-scenario' && task.recapId === id && !task.finishedAt && task.status !== 'scheduled');
  const [generationError, setGenerationError] = useState<string | null>(null);
  /** The editor shown, so that leaving its text with changes asks first. */
  const guardRef = useRef<VoiceoverGuard | null>(null);
  /** Where to go once the text changes not saved are kept or dropped, while asked. */
  const [leaving, setLeaving] = useState<(() => void) | null>(null);
  const [savingToLeave, setSavingToLeave] = useState(false);

  useEffect(() => {
    if (!id) return;
    let cancelled = false;
    void invoke<SavedRecap | null>('get_recap', { id }).then(
      (recap) => {
        if (cancelled) return;
        const asked = recap?.voiceovers.find((voiceover) => voiceover.id === openVoiceover);
        const first = asked ?? recap?.voiceovers[0];
        setSelectedId(first?.id ?? null);
        setTab(first && (openVoiceovers || asked || first.text.trim()) ? 'voiceovers' : 'sources');
        setLoad(recap ? { kind: 'ready', recap } : { kind: 'missing' });
      },
      (error) => {
        if (cancelled) return;
        console.error('Could not load recap:', error);
        setLoad({ kind: 'error' });
      },
    );
    return () => { cancelled = true; };
  }, [id, attempt, openVoiceovers, openVoiceover]);

  useEffect(() => {
    const stop = listen<number>('stress-download-progress', (event) => {
      if (event.payload >= 100) toast.success(t('The stress dictionary is ready'), { id: 'stress-download' });
      else toast.loading(t('Downloading the stress dictionary… {percent}%', { percent: event.payload }), { id: 'stress-download' });
    });
    return () => void stop.then((unlisten) => unlisten());
  }, [t]);

  useEffect(() => {
    const stop = listen<{ id: string; title?: string }>('recap-sources-changed', (event) => {
      const { title } = event.payload;
      if (event.payload.id !== id || !title) return;
      setLoad((current) => current.kind === 'ready' ? { kind: 'ready', recap: { ...current.recap, title } } : current);
      player?.setTitle(id, title, 'summary');
    });
    return () => void stop.then((unlisten) => unlisten());
  }, [id, player]);

  useEffect(() => {
    if (!highlighted) return;
    const timer = setTimeout(() => setHighlighted(null), 2400);
    return () => clearTimeout(timer);
  }, [highlighted]);

  const recap = load.kind === 'ready' ? load.recap : null;
  const voiceovers = recap?.voiceovers ?? [];
  const selected = voiceovers.find((voiceover) => voiceover.id === selectedId) ?? null;

  useEffect(() => setSourceFilter(null), [selectedId]);

  function update(change: (recap: SavedRecap) => SavedRecap) {
    setLoad((current) => current.kind === 'ready' ? { kind: 'ready', recap: change(current.recap) } : current);
  }

  /** Run `go` once the shown voiceover's text is saved or its changes dropped. */
  function guarded(go: () => void) {
    if (guardRef.current?.dirty) setLeaving(() => go);
    else go();
  }

  async function leave(keep: boolean) {
    const go = leaving;
    if (!go) return;
    if (keep) {
      setSavingToLeave(true);
      const saved = await guardRef.current?.save();
      setSavingToLeave(false);
      if (saved === false) return;
    }
    setLeaving(null);
    go();
  }

  function openVoiceoverTab(voiceoverId: string) {
    guarded(() => {
      setSelectedId(voiceoverId);
      setTab('voiceovers');
    });
  }

  function showSource(sourceId: string) {
    guarded(() => {
      setTab('sources');
      setHighlighted(null);
      requestAnimationFrame(() => setHighlighted(sourceId));
    });
  }

  function added(voiceover: RecapVoiceover) {
    update((recap) => ({ ...recap, voiceovers: [...recap.voiceovers, voiceover] }));
    openVoiceoverTab(voiceover.id);
  }

  useEffect(() => {
    const stop = listen<ScenarioWritten>('recap-scenario-written', ({ payload }) => {
      if (payload.recapId !== id) return;
      const voiceover = payload.voiceover;
      if (!voiceover) {
        setGenerationError(payload.error);
        return;
      }
      setLoad((current) => current.kind === 'ready' && !current.recap.voiceovers.some((saved) => saved.id === voiceover.id)
        ? { kind: 'ready', recap: { ...current.recap, voiceovers: [...current.recap.voiceovers, voiceover] } }
        : current);
      if (guardRef.current?.dirty) return;
      setSelectedId(voiceover.id);
      setTab('voiceovers');
    });
    return () => void stop.then((unlisten) => unlisten());
  }, [id]);

  async function generate(sourceIds: string[], prompt: string, model: RecapModel, parts: ScenarioPart[] | null) {
    if (!id || !recap || generating) return;
    setGenerationError(null);
    try {
      await invoke('generate_recap', {
        id, title: recap.title, sourceIds, prompt, model: model.model, builtinModel: model.model === 'builtIn' ? model.builtinModel : null, parts,
      });
      await tasks.refresh();
    } catch (error) {
      setGenerationError(String(error));
    }
  }

  async function copy(sourceIds: string[]) {
    if (!id) return;
    setGenerationError(null);
    try {
      added(await invoke<RecapVoiceover>('create_recap_voiceover', { id, sourceIds }));
    } catch (error) {
      setGenerationError(String(error));
    }
  }

  async function rename(title: string) {
    if (!id) return;
    try {
      await invoke('rename_recap', { id, title });
      update((recap) => ({ ...recap, title }));
      player?.setTitle(id, title, 'summary');
      toast.success(t('Recap title updated'));
    } catch (error) {
      toast.error(t('Could not rename recap'), { description: t(String(error)) });
      throw error;
    }
  }

  const tabButton = 'group text-sm aria-pressed:bg-white aria-pressed:text-indigo-700 aria-pressed:shadow-sm';

  return (
    <div className="@container flex h-full min-h-0 flex-col bg-white pl-6">
      <header className="shrink-0 pb-3 pr-4 pt-5 sm:pr-8">
        <Button asChild variant="ghost" size="sm" className="-ml-2 mb-2 px-2 text-slate-600">
          <Link href="/lecture-recaps">
            <ArrowLeft aria-hidden />
            {t('Lecture recaps')}
          </Link>
        </Button>
        <div className="flex min-w-0 items-center justify-between gap-3">
          <div className="flex min-w-0">
            {recap
              ? <EditablePageTitle title={recap.title} renameLabel={t('Rename recap')} onRename={rename} />
              : <h1 className="text-lg font-semibold tracking-tight text-slate-900">{t('Recap')}</h1>}
          </div>
          {recap && id && <div className="shrink-0"><PhoneToggle recapId={id} title={recap.title} /></div>}
        </div>
        <Dialog open={leaving !== null} onOpenChange={(open) => { if (!open && !savingToLeave) setLeaving(null); }}>
          <DialogContent className="max-w-md rounded-2xl border-slate-200">
            <DialogHeader>
              <DialogTitle>{t('Save the text changes?')}</DialogTitle>
              <DialogDescription>{t('The recap text has changes that are not saved.')}</DialogDescription>
            </DialogHeader>
            <DialogFooter>
              <Button type="button" variant="outline" disabled={savingToLeave} onClick={() => void leave(false)}>{t("Don't save")}</Button>
              <Button type="button" variant="blue" disabled={savingToLeave} onClick={() => void leave(true)}>
                {savingToLeave && <Loader2 aria-hidden className="motion-safe:animate-spin" />}
                {t('Save')}
              </Button>
            </DialogFooter>
          </DialogContent>
        </Dialog>
      </header>

      {load.kind === 'loading' && <LoadingRecap />}
      {load.kind === 'missing' && <p className="py-6 text-sm text-slate-600">{t('Recap missing')}</p>}
      {load.kind === 'error' && (
        <div role="alert" className="mr-4 mt-4 flex flex-wrap items-center gap-3 rounded-xl border border-red-200 bg-red-50 p-4 text-sm text-red-800 sm:mr-8">
          {t('Could not load recap')}
          <Button variant="outline" size="sm" onClick={() => { setLoad({ kind: 'loading' }); setAttempt((n) => n + 1); }}>
            {t('Retry')}
          </Button>
        </div>
      )}

      {recap && id && (
        <>
          <div className="shrink-0 space-y-3 border-b border-slate-200 pb-3 pr-4 sm:pr-8">
            <div role="group" aria-label={t('Recap section')} className="inline-flex gap-0.5 rounded-lg border border-slate-200 bg-slate-100 p-0.5">
              <Button type="button" variant="ghost" size="sm" aria-pressed={tab === 'sources'} className={tabButton} onClick={() => guarded(() => setTab('sources'))}>
                <ClipboardList aria-hidden />
                {t('Sources')}
                <TabCount count={recap.sources.length} />
              </Button>
              <Button type="button" variant="ghost" size="sm" aria-pressed={tab === 'voiceovers'} className={tabButton} onClick={() => setTab('voiceovers')}>
                <AudioLines aria-hidden />
                {t('Voiceovers')}
                <TabCount count={voiceovers.length} />
              </Button>
            </div>
            {tab === 'voiceovers' && (voiceovers.length > 0 || generating) && (
              <div className="flex flex-wrap items-start gap-x-6 gap-y-2">
              <ul aria-label={t('Voiceovers of the recap')} className="flex flex-wrap gap-2">
                {voiceovers.map((voiceover) => {
                  const current = voiceover.id === selected?.id;
                  const from = voiceoverSources(voiceover, recap.sources).length;
                  return (
                    <li key={voiceover.id} className="min-w-0">
                      <button
                        type="button"
                        aria-current={current || undefined}
                        onClick={() => { if (!current) openVoiceoverTab(voiceover.id); }}
                        className={`flex min-w-0 max-w-[20rem] items-center gap-2 rounded-lg border px-3 py-1.5 text-left transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-indigo-500 ${current ? 'border-indigo-300 bg-indigo-50 text-indigo-800' : 'border-slate-200 bg-white text-slate-700 hover:border-slate-300 hover:bg-slate-50'}`}
                      >
                        <AudioLines aria-hidden className={`h-4 w-4 shrink-0 ${current ? 'text-indigo-600' : 'text-slate-400'}`} />
                        <span className="min-w-0">
                          <span className="block truncate text-sm font-medium">{voiceover.title}</span>
                          <span className="block text-xs text-slate-500">{t('{count} sources', { count: from })}</span>
                        </span>
                      </button>
                    </li>
                  );
                })}
                {generating && (
                  <li role="status" className="flex items-center gap-2 rounded-lg border border-dashed border-indigo-300 px-3 py-1.5 text-sm text-indigo-700">
                    <Loader2 aria-hidden className="h-4 w-4 motion-safe:animate-spin" />
                    {t('Writing the scenario…')}
                  </li>
                )}
              </ul>
              {selected && (
                <VoiceoverSourceFilter
                  voiceover={selected}
                  sources={recap.sources}
                  filter={sourceFilter}
                  onFilter={setSourceFilter}
                  onShowSource={showSource}
                />
              )}
              </div>
            )}
          </div>

          {tab === 'sources' && (
            <div className="min-h-0 flex-1 overflow-y-auto py-3 pb-8 pr-4 sm:pr-6">
              <RecapSources
                id={id}
                sources={recap.sources}
                voiceovers={voiceovers}
                generating={generating}
                generationError={generationError}
                highlighted={highlighted}
                onChange={(sources) => update((recap) => ({ ...recap, sources }))}
                onCopy={(sourceIds) => void copy(sourceIds)}
                onGenerate={(sourceIds, prompt, model, parts) => void generate(sourceIds, prompt, model, parts)}
                onOpenVoiceover={openVoiceoverTab}
              />
            </div>
          )}

          {tab === 'voiceovers' && selected && (
            <div className="flex min-h-0 flex-1 flex-col pt-3">
              <VoiceoverEditor
                key={selected.id}
                recapId={id}
                recapTitle={recap.title}
                voiceover={selected}
                primary={selected.id === voiceovers[0]?.id}
                audio={recap.audio}
                sources={recap.sources}
                busy={generating}
                guardRef={guardRef}
                onChange={(voiceover) => update((recap) => ({
                  ...recap,
                  voiceovers: recap.voiceovers.map((known) => known.id === voiceover.id ? voiceover : known),
                }))}
                onDelete={() => {
                  const rest = voiceovers.filter((voiceover) => voiceover.id !== selected.id);
                  update((recap) => ({ ...recap, voiceovers: rest }));
                  setSelectedId(rest[0]?.id ?? null);
                  toast.success(t('The voiceover is deleted'));
                }}
                sourceFilter={sourceFilter}
              />
            </div>
          )}

          {tab === 'voiceovers' && !selected && !generating && (
            <div className="mr-4 mt-4 max-w-xl space-y-3 rounded-xl border border-dashed border-slate-300 p-5 sm:mr-8">
              <p className="flex items-center gap-2 text-sm font-semibold text-slate-900">
                <Sparkles aria-hidden className="h-4 w-4 text-indigo-600" />
                {t('No voiceovers yet')}
              </p>
              <p className="text-sm text-slate-600">
                {t('A voiceover is the text to read aloud and its speech. Write it from one source or from several: tick them in Sources and choose «Create from a scenario» or «Create 1:1».')}
              </p>
              <Button type="button" variant="outline" onClick={() => setTab('sources')}>
                <ClipboardList aria-hidden />
                {t('Open the sources')}
              </Button>
            </div>
          )}
        </>
      )}
    </div>
  );
}

function RecapRoute() {
  const params = useSearchParams();
  const id = params.get('id');
  const openVoiceovers = params.get('view') === 'paragraphs';
  const openVoiceover = params.get('voiceover');
  return <RecapDetails key={`${id}:${openVoiceovers}:${openVoiceover}`} id={id} openVoiceovers={openVoiceovers} openVoiceover={openVoiceover} />;
}

export default function RecapPage() {
  return (
    <Suspense fallback={<LoadingRecap />}>
      <RecapRoute />
    </Suspense>
  );
}
