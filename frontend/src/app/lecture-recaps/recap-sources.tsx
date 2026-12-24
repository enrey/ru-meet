import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react';
import { AlertCircle, ChevronDown, ChevronRight, Copy, GripVertical, Loader2, Pencil, Sparkles, Trash2 } from 'lucide-react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import { Button } from '@/components/ui/button';
import { Textarea } from '@/components/ui/textarea';
import { getIntlLocale, useI18n } from '@/lib/i18n';
import { AddRecapSourceDialog, SOURCE_TYPES, type RecapSource } from './create-recap-dialog';
import { RecapScenarioDialog, type RecapModel, type ScenarioPart } from './recap-scenario-dialog';
import { sourceName, type RecapVoiceover } from './voiceovers';

/** How near the edge of the scrolled list a dragged source scrolls it. */
const SCROLL_EDGE = 48;

const ICON_BUTTON = 'h-8 w-8 shrink-0 text-slate-500';

/**
 * The recap's sources. Voiceovers are written from the ones ticked, or from
 * one of them by its own buttons; each source links to the voiceovers made of it.
 * Dragged by their grip, the sources take another order.
 */
/** A source whose link is still to download or whose media is still to transcribe. */
const isPending = (source: RecapSource) => Boolean(source.mediaPath || source.link);

export function RecapSources({ id, sources, voiceovers, generating, generationError, highlighted, onChange, onCopy, onGenerate, onOpenVoiceover }: {
  id: string;
  sources: RecapSource[];
  voiceovers: RecapVoiceover[];
  /** A voiceover is being written: another waits until it is done. */
  generating: boolean;
  generationError: string | null;
  /** The source to bring into view, as a voiceover's link asked. */
  highlighted: string | null;
  onChange: (sources: RecapSource[]) => void;
  onCopy: (sourceIds: string[]) => void;
  onGenerate: (sourceIds: string[], prompt: string, model: RecapModel, parts: ScenarioPart[] | null) => void;
  onOpenVoiceover: (voiceoverId: string) => void;
}) {
  const { t, locale } = useI18n();
  const numberFormat = new Intl.NumberFormat(getIntlLocale(locale));
  const [edit, setEdit] = useState<{ id: string; text: string } | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);
  const [savingSource, setSavingSource] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [expanded, setExpanded] = useState(() => new Set<string>());
  /** The sources the scenario dialog writes from, while it is open. */
  const [scenarioFor, setScenarioFor] = useState<string[] | null>(null);
  const [picked, setPicked] = useState(() => new Set(sources
    .filter((source) => !voiceovers.some((voiceover) => voiceover.sourceIds.includes(source.id)))
    .map((source) => source.id)));
  /** The source being dragged and the order it makes, while dragged. */
  const [drag, setDrag] = useState<{ id: string; order: string[] } | null>(null);
  const items = useRef(new Map<string, HTMLLIElement>());
  const selected = sources.filter((source) => picked.has(source.id));
  const actionsDisabled = savingSource || edit !== null || removing !== null;
  const awaiting = sources.filter(isPending).length;
  /** Whether a voiceover can be written from these sources now. */
  const writable = (chosen: RecapSource[]) => !actionsDisabled && !generating && chosen.length > 0
    && chosen.every((source) => !isPending(source)) && chosen.some((source) => source.text.trim());
  const many = sources.length > 1;
  const shown = drag
    ? drag.order.flatMap((sourceId) => sources.filter((source) => source.id === sourceId))
    : sources;

  const onChangeRef = useRef(onChange);
  onChangeRef.current = onChange;
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<{ id: string; sources: RecapSource[] }>('recap-sources-changed', (event) => {
      if (event.payload.id === id) onChangeRef.current(event.payload.sources);
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [id]);

  useEffect(() => {
    if (!highlighted) return;
    items.current.get(highlighted)?.scrollIntoView({ behavior: 'smooth', block: 'center' });
  }, [highlighted]);

  function toggle(set: (update: (current: Set<string>) => Set<string>) => void, sourceId: string) {
    set((current) => {
      const next = new Set(current);
      if (!next.delete(sourceId)) next.add(sourceId);
      return next;
    });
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

  /** Show the sources in `order` at once and save it; put them back if it is not saved. */
  async function saveOrder(order: string[]) {
    const before = sources;
    if (order.join('\n') === before.map((source) => source.id).join('\n')) return;
    onChange(order.flatMap((sourceId) => before.filter((source) => source.id === sourceId)));
    try {
      onChange(await invoke<RecapSource[]>('reorder_recap_sources', { id, sourceIds: order }));
    } catch (reason) {
      onChange(before);
      toast.error(t('Could not change the order of the sources'), { description: t(String(reason)) });
    }
  }

  function startDrag(event: PointerEvent<HTMLButtonElement>, sourceId: string) {
    if (event.button !== 0 || actionsDisabled) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    setDrag({ id: sourceId, order: sources.map((source) => source.id) });
  }

  function moveDrag(event: PointerEvent<HTMLButtonElement>) {
    if (!drag) return;
    const y = event.clientY;
    const list = event.currentTarget.closest('.overflow-y-auto');
    if (list) {
      const bounds = list.getBoundingClientRect();
      if (y < bounds.top + SCROLL_EDGE) list.scrollBy(0, -12);
      else if (y > bounds.bottom - SCROLL_EDGE) list.scrollBy(0, 12);
    }
    const others = drag.order.filter((sourceId) => sourceId !== drag.id);
    const index = others.filter((sourceId) => {
      const rect = items.current.get(sourceId)?.getBoundingClientRect();
      return rect && y > rect.top + rect.height / 2;
    }).length;
    const order = [...others.slice(0, index), drag.id, ...others.slice(index)];
    if (order.join('\n') !== drag.order.join('\n')) setDrag({ id: drag.id, order });
  }

  function endDrag() {
    if (!drag) return;
    setDrag(null);
    void saveOrder(drag.order);
  }

  /** The arrows move the source with its grip focused up or down one place. */
  function moveByKey(event: KeyboardEvent<HTMLButtonElement>, sourceId: string) {
    const step = event.key === 'ArrowUp' ? -1 : event.key === 'ArrowDown' ? 1 : 0;
    if (!step || actionsDisabled) return;
    event.preventDefault();
    const order = sources.map((source) => source.id);
    const from = order.indexOf(sourceId);
    const to = from + step;
    if (to < 0 || to >= order.length) return;
    [order[from], order[to]] = [order[to], order[from]];
    void saveOrder(order);
    requestAnimationFrame(() => items.current.get(sourceId)?.querySelector<HTMLButtonElement>('[data-grip]')?.focus());
  }

  const scenarioSources = useMemo(() => sources
    .filter((source) => scenarioFor?.includes(source.id))
    .map((source) => ({
      id: source.id,
      name: source.kind === 'videoLink' && source.title ? source.title : sourceName(source, t),
      chars: source.text.length,
      words: source.text.split(/\s+/).filter(Boolean).length,
    })), [sources, scenarioFor, t]);

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-2 rounded-xl border border-slate-200 bg-slate-50 px-3 py-2">
        <AddRecapSourceDialog recapId={id} disabled={actionsDisabled} onAdded={(next) => {
          const known = new Set(sources.map((source) => source.id));
          setPicked((current) => new Set([...current, ...next.filter((source) => !known.has(source.id)).map((source) => source.id)]));
          onChange(next);
        }} />
        <span aria-hidden className="mx-1 h-6 w-px bg-slate-200" />
        <div className="flex flex-wrap items-center gap-2">
          {many && (
            <label className="mr-1 flex cursor-pointer items-center gap-2 text-sm text-slate-700">
              <input
                type="checkbox"
                className="h-4 w-4 cursor-pointer accent-indigo-500"
                checked={selected.length === sources.length}
                ref={(input) => { if (input) input.indeterminate = selected.length > 0 && selected.length < sources.length; }}
                onChange={() => setPicked(new Set(selected.length === sources.length ? [] : sources.map((source) => source.id)))}
              />
              {t('Selected {count} of {total}', { count: selected.length, total: sources.length })}
            </label>
          )}
          <Button
            type="button"
            variant="blue"
            disabled={!writable(selected)}
            title={t('Write a new voiceover from the selected sources with a model')}
            onClick={() => setScenarioFor(selected.map((source) => source.id))}
          >
            {generating ? <Loader2 aria-hidden className="motion-safe:animate-spin" /> : <Sparkles aria-hidden />}
            {t(generating ? 'Writing the scenario…' : 'Create from a scenario')}
          </Button>
          <Button
            type="button"
            variant="outline"
            disabled={!writable(selected)}
            title={t('A new voiceover with the text of the selected sources as it is')}
            onClick={() => onCopy(selected.map((source) => source.id))}
          >
            <Copy aria-hidden />
            {t('Create 1:1')}
          </Button>
          {awaiting > 0 && (
            <p role="status" className="flex items-center gap-1.5 text-sm text-slate-600">
              <Loader2 aria-hidden className="h-4 w-4 motion-safe:animate-spin" />
              {t('Waiting for transcription: {count}', { count: awaiting })}
            </p>
          )}
        </div>
      </div>
      <RecapScenarioDialog
        open={scenarioFor !== null}
        onOpenChange={(open) => { if (!open) setScenarioFor(null); }}
        sources={scenarioSources}
        onGenerate={(prompt, model, parts) => {
          if (scenarioFor) onGenerate(scenarioFor, prompt, model, parts);
        }}
      />
      {generationError && (
        <div role="alert" className="space-y-1 rounded-lg border border-red-200 bg-red-50 p-3 text-sm text-red-800">
          <p>{t('Could not generate recap')}</p>
          <p className="break-words text-xs">{t(generationError)}</p>
        </div>
      )}
      {sources.length === 0 && (
        <p className="rounded-xl border border-dashed border-slate-300 p-4 text-sm text-slate-600">{t('Add a source to start your recap.')}</p>
      )}
      <ul className={`space-y-1.5 ${drag ? 'select-none' : ''}`}>
        {shown.map((source) => {
          const { label, icon: Icon } = SOURCE_TYPES[source.kind];
          const name = source.kind === 'videoLink' ? source.title ?? t(label) : sourceName(source, t);
          const editing = edit?.id === source.id ? edit : null;
          const confirming = removing === source.id;
          const open = expanded.has(source.id) || Boolean(editing);
          const isPicked = picked.has(source.id);
          const dragged = drag?.id === source.id;
          const made = voiceovers.filter((voiceover) => voiceover.sourceIds.includes(source.id));
          const hasText = !isPending(source) && source.text.trim();
          return (
            <li
              key={source.id}
              ref={(element) => {
                if (element) items.current.set(source.id, element);
                else items.current.delete(source.id);
              }}
              className={`rounded-lg border bg-white transition-shadow ${dragged ? 'relative z-10 border-indigo-300 shadow-lg ring-2 ring-indigo-200' : many && isPicked ? 'border-indigo-200' : 'border-slate-200'} ${highlighted === source.id ? 'ring-2 ring-indigo-400 ring-offset-2' : ''}`}
            >
              <div className="flex items-center gap-2 py-1.5 pl-1 pr-2">
                {many && (
                  <button
                    type="button"
                    data-grip
                    aria-label={t('Move «{name}»', { name })}
                    title={t('Drag to change the order; or use the arrow keys')}
                    disabled={actionsDisabled}
                    onPointerDown={(event) => startDrag(event, source.id)}
                    onPointerMove={moveDrag}
                    onPointerUp={endDrag}
                    onPointerCancel={endDrag}
                    onKeyDown={(event) => moveByKey(event, source.id)}
                    className="grid h-8 w-5 shrink-0 cursor-grab touch-none place-items-center rounded text-slate-400 hover:bg-slate-100 hover:text-slate-600 focus-visible:outline focus-visible:outline-2 focus-visible:outline-indigo-500 active:cursor-grabbing disabled:cursor-default disabled:opacity-40"
                  >
                    <GripVertical aria-hidden className="h-4 w-4" />
                  </button>
                )}
                {many && (
                  <input
                    type="checkbox"
                    aria-label={t('Select «{name}» for a voiceover', { name })}
                    className="h-4 w-4 shrink-0 cursor-pointer accent-indigo-500"
                    checked={isPicked}
                    onChange={() => toggle(setPicked, source.id)}
                  />
                )}
                <Icon aria-hidden className={`h-4 w-4 shrink-0 text-indigo-700 ${many ? '' : 'ml-2'}`} />
                <div className="min-w-0 flex-1">
                  <h2 className="truncate text-sm font-semibold text-slate-900" title={name}>{name}</h2>
                  <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-0.5 text-xs text-slate-500">
                    <span>{t(label)}</span>
                    {isPending(source) && !source.error && (
                      <span role="status" className="flex items-center gap-1">
                        <Loader2 aria-hidden className="h-3 w-3 motion-safe:animate-spin" />
                        {t(source.link ? 'Downloading in the background…' : 'Transcribing in the background…')}
                      </span>
                    )}
                    {hasText && (
                      <button
                        type="button"
                        title={t(open ? 'Hide text' : 'Show text')}
                        aria-expanded={open}
                        disabled={Boolean(editing)}
                        onClick={() => toggle(setExpanded, source.id)}
                        className="-mx-1 flex items-center gap-0.5 rounded px-1 text-slate-500 transition-colors hover:bg-slate-100 hover:text-indigo-700 focus-visible:outline focus-visible:outline-2 focus-visible:outline-indigo-500 disabled:pointer-events-none"
                      >
                        {t('{count} characters', { count: numberFormat.format(source.text.length) })}
                        <ChevronDown aria-hidden className={`h-3.5 w-3.5 transition-transform ${open ? 'rotate-180' : ''}`} />
                      </button>
                    )}
                    {made.length > 0 && <span aria-hidden className="text-slate-300">·</span>}
                    {made.map((voiceover) => (
                      <button
                        key={voiceover.id}
                        type="button"
                        onClick={() => onOpenVoiceover(voiceover.id)}
                        title={t('Open the voiceover')}
                        className="flex min-w-0 max-w-[14rem] items-center gap-0.5 rounded-full bg-indigo-50 py-px pl-2 pr-1 font-medium text-indigo-800 transition-colors hover:bg-indigo-100 focus-visible:outline focus-visible:outline-2 focus-visible:outline-indigo-500"
                      >
                        <span className="truncate">{voiceover.title}</span>
                        <ChevronRight aria-hidden className="h-3 w-3 shrink-0" />
                      </button>
                    ))}
                  </div>
                </div>
                {many && (
                  <>
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      disabled={!writable([source])}
                      title={t('Write a new voiceover from this source alone with a model')}
                      onClick={() => setScenarioFor([source.id])}
                      className="h-8 shrink-0 px-2 text-indigo-700"
                    >
                      <Sparkles aria-hidden />
                      <span className="hidden @[40rem]:inline">{t('From a scenario')}</span>
                    </Button>
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      disabled={!writable([source])}
                      title={t('A new voiceover with the text of this source as it is')}
                      onClick={() => onCopy([source.id])}
                      className="h-8 shrink-0 px-2 text-slate-600"
                    >
                      <Copy aria-hidden />
                      <span className="hidden @[40rem]:inline">1:1</span>
                    </Button>
                  </>
                )}
                {source.kind === 'text' && (
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon"
                    className={ICON_BUTTON}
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
                  className={`${ICON_BUTTON} hover:text-red-700`}
                  title={t('Remove source')}
                  aria-label={t('Remove source')}
                  disabled={actionsDisabled}
                  onClick={() => { setRemoving(source.id); setError(null); }}
                >
                  <Trash2 aria-hidden />
                </Button>
              </div>
              {isPending(source) && source.error && (
                <div role="alert" className="mx-3 mb-3 flex items-start gap-2 rounded-lg border border-red-200 bg-red-50 p-3 text-sm text-red-800">
                  <AlertCircle aria-hidden className="mt-0.5 h-4 w-4 shrink-0" />
                  <div>
                    <p className="break-words">{t(source.link ? 'Could not download: {error}' : 'Could not transcribe: {error}', { error: t(source.error) })}</p>
                    <p className="mt-1 text-xs">{t('Retry it in Tasks or remove the source.')}</p>
                  </div>
                </div>
              )}
              {open && hasText && (
                <div className="px-3 pb-3">
                  {editing ? (
                    <Textarea
                      aria-label={t('Source text')}
                      value={editing.text}
                      onChange={(event) => setEdit({ id: source.id, text: event.target.value })}
                      disabled={savingSource}
                      autoFocus
                      rows={6}
                      className="min-h-24 resize-y bg-slate-50 text-sm leading-6 text-slate-800"
                    />
                  ) : (
                    <div className="max-h-72 overflow-y-auto whitespace-pre-wrap break-words rounded-lg bg-slate-50 p-3 text-sm leading-6 text-slate-700">
                      {source.text}
                    </div>
                  )}
                </div>
              )}
              {(editing || confirming) && (
                <div className="space-y-2 px-3 pb-3">
                  {error && <p role="alert" className="break-words text-sm text-red-700">{t('Could not update source')} · {t(error)}</p>}
                  {confirming && (
                    <p className="text-sm text-slate-600">
                      {t('Remove this source from the recap?')}
                      {made.length > 0 && ` ${t('Its voiceovers stay.')}`}
                    </p>
                  )}
                  <div className="flex flex-wrap items-center gap-2">
                    <Button
                      type="button"
                      size="sm"
                      variant={confirming ? 'destructive' : 'blue'}
                      disabled={savingSource || !!(editing && (!editing.text.trim() || editing.text === source.text))}
                      onClick={() => void changeSource(confirming ? 'remove_recap_source' : 'edit_recap_source', source.id, editing?.text)}
                    >
                      {savingSource && <Loader2 aria-hidden className="motion-safe:animate-spin" />}
                      {t(confirming ? 'Remove' : 'Save')}
                    </Button>
                    <Button type="button" size="sm" variant="outline" disabled={savingSource} onClick={() => { setEdit(null); setRemoving(null); setError(null); }}>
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
