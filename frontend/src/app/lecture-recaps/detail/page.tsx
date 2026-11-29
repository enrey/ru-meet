'use client';

import { Suspense, useCallback, useEffect, useMemo, useState } from 'react';
import Link from 'next/link';
import { useSearchParams } from 'next/navigation';
import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { AlignLeft, ArrowLeft, ClipboardList, List, Loader2, Pause, Play, RefreshCw, SlidersHorizontal, Square } from 'lucide-react';
import { toast } from 'sonner';
import { EditablePageTitle } from '@/components/EditablePageTitle';
import { PlayerControls } from '@/components/MeetingDetails/MeetingPlayerBar';
import { Button } from '@/components/ui/button';
import { Textarea } from '@/components/ui/textarea';
import { useMeetingPlayer, useSpaceToggle, useTrackPlayback } from '@/contexts/MeetingPlaybackContext';
import { useI18n } from '@/lib/i18n';
import { applyRecapEdits, parseRecapBlocks, recapBlockText, type RecapTextSpan } from '@/lib/recap-blocks';
import { type RecapSource } from '../create-recap-dialog';
import { type RecapModel } from '../recap-scenario-dialog';
import { RecapSources } from '../recap-sources';

interface SavedAudioFile {
  path: string;
  duration: number;
}

interface SavedRecap {
  title: string;
  sources: RecapSource[];
  text: string;
  audio: SavedAudioFile | null;
}

type LoadState =
  | { kind: 'loading' | 'missing' | 'error' }
  | { kind: 'ready'; recap: SavedRecap };

type RecapFormat = 'text' | 'paragraphs';

const VOICE_COLORS = [
  'text-indigo-700',
  'text-emerald-700',
  'text-violet-700',
  'text-sky-700',
  'text-rose-700',
  'text-amber-800',
];

function LoadingRecap() {
  const { t } = useI18n();
  return (
    <p role="status" className="flex items-center gap-2 py-6 text-sm text-slate-600">
      <Loader2 aria-hidden className="h-4 w-4 motion-safe:animate-spin" />
      {t('Loading...')}
    </p>
  );
}

function RecapDetails({ id, openParagraphs }: { id: string | null; openParagraphs: boolean }) {
  const { t } = useI18n();
  const [load, setLoad] = useState<LoadState>({ kind: id ? 'loading' : 'missing' });
  const [attempt, setAttempt] = useState(0);
  const [section, setSection] = useState<'sources' | 'recap'>('sources');
  const [recapFormat, setRecapFormat] = useState<RecapFormat>('text');
  const format = section === 'sources' ? 'source' : recapFormat;
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [settingsIndex, setSettingsIndex] = useState<number | null>(null);
  const [editingIndex, setEditingIndex] = useState<number | null>(null);
  const [draft, setDraft] = useState('');
  const [savedText, setSavedText] = useState('');
  const [blockEdits, setBlockEdits] = useState(new Map<number, RecapTextSpan>());
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState(false);
  const [generating, setGenerating] = useState(false);
  const [generationError, setGenerationError] = useState<string | null>(null);
  const [readyTexts, setReadyTexts] = useState(() => new Set<string>());
  const player = useMeetingPlayer();
  const lastReadyBlock = player?.lastReadyRecapBlock;
  const playingBlock = player?.session?.recapBlock?.recapId === id ? player.session.recapBlock : null;
  const blockAudioError = player?.recapAudioError?.recapId === id ? player.recapAudioError.message : null;

  useEffect(() => {
    if (lastReadyBlock && lastReadyBlock.recapId === id) {
      setReadyTexts((known) => new Set([...known, lastReadyBlock.text]));
    }
  }, [id, lastReadyBlock]);

  useEffect(() => {
    if (!id) return;
    let cancelled = false;
    void invoke<SavedRecap | null>('get_recap', { id }).then(
      (recap) => {
        if (cancelled) return;
        const text = recap?.text ?? '';
        const showParagraphs = openParagraphs || Boolean(text.trim() || recap?.audio);
        setDraft(text);
        setSavedText(text);
        setSection(showParagraphs ? 'recap' : 'sources');
        setRecapFormat(showParagraphs ? 'paragraphs' : 'text');
        setLoad(recap ? { kind: 'ready', recap } : { kind: 'missing' });
      },
      (error) => {
        if (cancelled) return;
        console.error('Could not load recap:', error);
        setLoad({ kind: 'error' });
      },
    );
    return () => { cancelled = true; };
  }, [id, attempt, openParagraphs]);

  const recap = load.kind === 'ready' ? load.recap : null;
  const visibleRecapId = recap ? id : null;
  const setVisiblePage = player?.setVisiblePage;
  useEffect(() => {
    if (!visibleRecapId || !setVisiblePage) return;
    setVisiblePage({ kind: 'recap', id: visibleRecapId });
    return () => setVisiblePage(null);
  }, [visibleRecapId, setVisiblePage]);

  const blocks = useMemo(() => parseRecapBlocks(draft), [draft]);
  const spanText = useCallback((span: RecapTextSpan) => blockEdits.get(span.start)?.text ?? span.text, [blockEdits]);
  const blockTexts = useMemo(() => blocks.map((block) => recapBlockText(block, spanText)), [blocks, spanText]);
  const text = useMemo(() => blockEdits.size ? applyRecapEdits(draft, blockEdits.values()) : draft, [draft, blockEdits]);
  const activeIndex = Math.min(selectedIndex, blocks.length - 1);
  const settingsOpen = settingsIndex !== null && settingsIndex < blocks.length;
  const audio = recap?.audio;
  const playback = useTrackPlayback({
    meetingId: id ?? '',
    track: 'summary',
    title: recap?.title ?? '',
    source: audio ? `${convertFileSrc(audio.path)}?v=${audio.duration}` : null,
    fallbackDuration: audio?.duration,
  });

  const firstPlayableIndex = blockTexts.findIndex((text) => text.trim());
  const currentPlayback = playingBlock ? player : playback;
  const recapPlayback = currentPlayback && {
    ...currentPlayback,
    isAvailable: currentPlayback.isAvailable || firstPlayableIndex >= 0,
    toggle: () => {
      if (playingBlock && blockAudioError && !currentPlayback.isPlaying) {
        playBlock(playingBlock.index);
      } else if (currentPlayback.isAvailable) {
        currentPlayback.toggle();
      } else {
        playBlock(firstPlayableIndex);
      }
    },
  };
  const ownsSession = Boolean(playingBlock || (player?.session?.meetingId === id && player.session.track === 'summary'));
  const otherSessionDocked = Boolean(player?.started && !ownsSession);
  useSpaceToggle(Boolean(recap && recapPlayback?.isAvailable && !otherSessionDocked), recapPlayback?.toggle);

  useEffect(() => {
    if (format !== 'paragraphs' || !blockTexts.length) return;
    let cancelled = false;
    const timer = setTimeout(() => {
      void invoke<boolean[]>('tts_recap_blocks_ready', { texts: blockTexts }).then((available) => {
        if (!cancelled) setReadyTexts((known) => new Set([...known, ...blockTexts.filter((_, index) => available[index])]));
      }).catch((error) => {
        if (!cancelled) console.warn('Could not check saved block audio:', error);
      });
    }, 150);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [blockTexts, format]);

  function changeFormat(next: RecapFormat | 'source') {
    if (next === format) return;
    if (blockEdits.size) {
      setDraft(text);
      setBlockEdits(new Map());
    }
    setEditingIndex(null);
    setSection(next === 'source' ? 'sources' : 'recap');
    if (next !== 'source') setRecapFormat(next);
  }

  function applySource(text: string) {
    setDraft(text);
    setBlockEdits(new Map());
    setEditingIndex(null);
    setSelectedIndex(0);
    setSettingsIndex(null);
    setGenerationError(null);
    setSaveError(false);
    setSection('recap');
    setRecapFormat('text');
  }

  async function generate(source: string, prompt: string, model: RecapModel) {
    if (!id || generating || !source.trim()) return;
    setGenerating(true);
    setGenerationError(null);
    try {
      const text = await invoke<string>('generate_recap', {
        id, source, prompt, model: model.model, builtinModel: model.model === 'builtIn' ? model.builtinModel : null,
      });
      applySource(text);
      setSavedText(text);
    } catch (error) {
      setGenerationError(String(error));
    } finally {
      setGenerating(false);
    }
  }

  function editBlock(span: RecapTextSpan, value: string) {
    setBlockEdits((previous) => {
      const edits = new Map(previous);
      if (value === span.text) edits.delete(span.start);
      else edits.set(span.start, { start: span.start, end: span.end, text: value });
      return edits;
    });
  }

  async function save() {
    if (!id || saving || text === savedText) return;
    setSaving(true);
    setSaveError(false);
    try {
      await invoke('save_recap_text', { id, text });
      setSavedText(text);
    } catch (error) {
      console.error('Could not save recap:', error);
      setSaveError(true);
    } finally {
      setSaving(false);
    }
  }

  async function rename(title: string) {
    if (!id) return;
    try {
      await invoke('rename_recap', { id, title });
      setLoad((current) => current.kind === 'ready' ? { ...current, recap: { ...current.recap, title } } : current);
      player?.setTitle(id, title, 'summary');
      toast.success(t('Recap title updated'));
    } catch (error) {
      toast.error(t('Could not rename recap'), { description: t(String(error)) });
      throw error;
    }
  }

  function blockPlaying(index: number, text: string) {
    return playingBlock?.index === index && playingBlock.text === text;
  }

  function playBlock(index: number, regenerate = false) {
    if (!id || !player || !blockTexts[index]?.trim()) return;
    setSelectedIndex(index);
    if (!regenerate && blockPlaying(index, blockTexts[index]) && (!blockAudioError || player.isPlaying)) {
      player.toggle();
      return;
    }
    const queue = blockTexts.slice(index).flatMap((text, offset) => text.trim() ? [{
      index: index + offset,
      title: t('Block {number}', { number: index + offset + 1 }),
      text,
    }] : []);
    player.playRecapBlocks(id, queue, regenerate);
  }

  const blockInput = (span: RecapTextSpan, label: string, focus: boolean) => (
    <Textarea
      aria-label={label}
      value={spanText(span)}
      onChange={(event) => editBlock(span, event.target.value)}
      autoFocus={focus}
      rows={1}
      className="min-h-10 bg-white text-sm leading-6 text-slate-800 [field-sizing:content]"
    />
  );

  function beginBlockEdit(index: number) {
    setSelectedIndex(index);
    setEditingIndex(index);
  }

  function finishBlockEdit(index: number) {
    setEditingIndex(null);
    requestAnimationFrame(() => document.getElementById(`recap-block-${index}`)?.focus());
  }

  return (
    <div className="@container flex h-full min-h-0 flex-col">
      <header className="shrink-0 border-b border-slate-200 pb-4 pr-4 pt-5 sm:pr-8">
        <Button asChild variant="ghost" size="sm" className="-ml-2 mb-2 px-2 text-slate-600">
          <Link href="/lecture-recaps">
            <ArrowLeft aria-hidden />
            {t('Lecture recaps')}
          </Link>
        </Button>
        <div className="flex items-center justify-between gap-3">
          <div className="flex min-w-0 flex-1">
            {recap
              ? <EditablePageTitle title={recap.title} renameLabel={t('Rename recap')} onRename={rename} />
              : <h1 className="text-lg font-semibold tracking-tight text-slate-900">{t('Recap')}</h1>}
          </div>
          <div className="flex items-center gap-2">
            {recap && (
              <Button type="button" variant="blue" disabled={saving || generating || text === savedText} onClick={() => void save()}>
                {saving && <Loader2 aria-hidden className="motion-safe:animate-spin" />}
                {t(saving ? 'Saving' : 'Save')}
              </Button>
            )}
          </div>
        </div>
        {saveError && <p role="alert" className="mt-2 text-sm text-red-700">{t('Could not save recap')}</p>}
      </header>

      {recap && recapPlayback && (
        <div className="shrink-0 border-b border-slate-200 pr-4 sm:pr-8">
          <div role="group" aria-label={t('Recap playback')} className="flex items-center gap-2">
            <PlayerControls
              playback={recapPlayback}
              className="min-w-0 flex-1 flex-wrap gap-x-3 gap-y-1 py-2 [&_[role=slider]]:min-w-16"
              label={playingBlock
                ? <span className="shrink-0 text-xs font-medium text-slate-700">{player?.session?.title}</span>
                : undefined}
            />
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-label={t('Stop playback')}
              title={t('Stop playback')}
              className="h-8 w-8 shrink-0 text-slate-600"
              disabled={!ownsSession || !player?.started}
              onClick={player?.close}
            >
              <Square aria-hidden />
            </Button>
          </div>
          {playingBlock && player?.buffering && (
            <p role="status" className="pb-2 text-xs text-slate-600">{t('Waiting for the next speech fragment')}</p>
          )}
          {blockAudioError && (
            <div role="alert" className="mb-2 space-y-1 rounded-lg border border-red-200 bg-red-50 p-3 text-sm text-red-800">
              <p>{t('Could not play block audio')}</p>
              <p className="break-words text-xs">{t(blockAudioError)}</p>
              {blockAudioError === 'Recap speech is turned off or not installed' && (
                <Link href="/settings#recaps" className="text-xs underline">{t('Open reading aloud settings')}</Link>
              )}
            </div>
          )}
        </div>
      )}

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

      {recap && (
        <div className="flex min-h-0 flex-1 flex-col @[48rem]:flex-row">
          <section className="flex min-h-0 min-w-0 flex-1 flex-col">
            <div className="shrink-0 space-y-3 py-3 pr-4">
              <div role="group" aria-label={t('Recap section')} className="inline-flex gap-0.5 rounded-lg border border-slate-200 bg-slate-100 p-0.5">
                <Button type="button" variant="ghost" size="sm" aria-pressed={format === 'source'} className="text-sm aria-pressed:bg-white aria-pressed:text-indigo-700 aria-pressed:shadow-sm" onClick={() => changeFormat('source')}>
                  <ClipboardList aria-hidden />
                  {t('Sources')}
                </Button>
                <Button type="button" variant="ghost" size="sm" disabled={generating} aria-pressed={section === 'recap'} className="text-sm aria-pressed:bg-white aria-pressed:text-indigo-700 aria-pressed:shadow-sm" onClick={() => changeFormat(recapFormat)}>
                  <AlignLeft aria-hidden />
                  {t('Recap')}
                </Button>
              </div>
              {section === 'recap' && (
                <div role="group" aria-label={t('Recap format')} className="flex flex-wrap gap-1 border-b border-slate-200 pb-2">
                  <Button type="button" variant="ghost" size="sm" aria-pressed={recapFormat === 'text'} className="text-sm text-slate-600 aria-pressed:bg-indigo-50 aria-pressed:text-indigo-700" onClick={() => changeFormat('text')}>
                    <AlignLeft aria-hidden />
                    {t('Text')}
                  </Button>
                  <Button type="button" variant="ghost" size="sm" aria-pressed={recapFormat === 'paragraphs'} className="text-sm text-slate-600 aria-pressed:bg-indigo-50 aria-pressed:text-indigo-700" onClick={() => changeFormat('paragraphs')}>
                    <List aria-hidden />
                    {t('Paragraphs')}
                  </Button>
                </div>
              )}
            </div>
            <div className="min-h-0 flex-1 overflow-y-auto pb-8 pr-4 sm:pr-6">
              {id && (
                <div hidden={format !== 'source'}>
                  <RecapSources
                    id={id}
                    sources={recap.sources}
                    savingRecap={saving}
                    hasRecap={!!(text.trim() || savedText.trim())}
                    generating={generating}
                    generationError={generationError}
                    onChange={(sources) => setLoad((current) => current.kind === 'ready'
                      ? { kind: 'ready', recap: { ...current.recap, sources } }
                      : current)}
                    onCopy={applySource}
                    onGenerate={(source, prompt, model) => void generate(source, prompt, model)}
                  />
                </div>
              )}
              {format === 'text' && (
                <Textarea
                  aria-label={t('Recap text')}
                  placeholder={t('Enter the recap text')}
                  className="min-h-64 rounded-xl border-slate-200 bg-white p-4 font-mono text-sm leading-6 text-slate-800 [field-sizing:content]"
                  value={draft}
                  onChange={(event) => setDraft(event.target.value)}
                />
              )}
              {format === 'paragraphs' && blocks.length === 0 && (
                <p className="py-3 text-sm text-slate-600">{t('Open the Text view to enter recap text.')}</p>
              )}
              {format === 'paragraphs' && blocks.length > 0 && (
                <ul className="space-y-2 pb-1 pl-0.5 pt-0.5">
                  {blocks.map((block, index) => {
                    const label = t('Block {number}', { number: index + 1 });
                    const editing = editingIndex === index;
                    const spoken = blockTexts[index];
                    const playing = blockPlaying(index, spoken) && player?.isPlaying;
                    const busy = playing && player.buffering && player.duration === 0;
                    const regenerating = busy && playingBlock?.regenerate;
                    const speechDisabled = !player || !spoken.trim();
                    const playLabel = t(playing ? 'Pause block {number}' : 'Play block {number}', { number: index + 1 });
                    return (
                      <li
                        key={index}
                        onFocus={() => setSelectedIndex(index)}
                        onBlur={(event) => {
                          if (editing && !event.currentTarget.contains(event.relatedTarget)) setEditingIndex(null);
                        }}
                        onKeyDown={(event) => {
                          if (editing && event.key === 'Escape') finishBlockEdit(index);
                        }}
                        aria-current={playing || undefined}
                        className={`relative rounded-xl border text-sm ${playing || index === activeIndex ? 'border-indigo-300 bg-indigo-50' : 'border-slate-200 bg-white'}`}
                      >
                        {readyTexts.has(spoken) && (
                          <span
                            role="img"
                            aria-label={t('Block audio saved')}
                            title={t('Block audio saved')}
                            className="absolute right-2 top-2 h-2 w-2 rounded-full bg-emerald-500 ring-2 ring-white"
                          />
                        )}
                        <div className="absolute right-4 top-1.5 flex gap-0.5">
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon"
                            aria-label={playLabel}
                            title={playLabel}
                            disabled={speechDisabled}
                            onClick={() => playBlock(index)}
                            className="h-9 w-9 text-indigo-700"
                          >
                            {busy && !regenerating ? <Loader2 aria-hidden className="motion-safe:animate-spin" /> : playing ? <Pause aria-hidden /> : <Play aria-hidden />}
                          </Button>
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon"
                            aria-label={t('New generation')}
                            title={t('New generation')}
                            disabled={speechDisabled || regenerating}
                            onClick={() => playBlock(index, true)}
                            className="h-9 w-9 text-slate-500"
                          >
                            <RefreshCw aria-hidden className={regenerating ? 'motion-safe:animate-spin' : undefined} />
                          </Button>
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon"
                            aria-label={t('Settings')}
                            title={t('Settings')}
                            aria-controls="recap-block-settings"
                            aria-expanded={settingsIndex === index}
                            onClick={() => {
                              setSelectedIndex(index);
                              setSettingsIndex((current) => current === index ? null : index);
                            }}
                            className="h-9 w-9 text-slate-500 aria-expanded:bg-indigo-100 aria-expanded:text-indigo-700"
                          >
                            <SlidersHorizontal aria-hidden />
                          </Button>
                        </div>
                        {editing ? (
                          <div className="space-y-2 p-3 pr-36">
                            {block.kind === 'paragraph' ? blockInput(block, label, true) : (
                              <div className="space-y-2">
                                {block.turns.map((turn, turnIndex) => (
                                  <label key={turnIndex} className="block space-y-1">
                                    <span className={`block font-semibold ${VOICE_COLORS[turn.voiceIndex % VOICE_COLORS.length]}`}>{turn.speaker}</span>
                                    {blockInput(turn, turn.speaker, turnIndex === 0)}
                                  </label>
                                ))}
                              </div>
                            )}
                            <Button type="button" variant="outline" size="sm" onClick={() => finishBlockEdit(index)}>{t('Done')}</Button>
                          </div>
                        ) : (
                          <button
                            id={`recap-block-${index}`}
                            type="button"
                            title={t('Double-click to edit')}
                            aria-pressed={index === activeIndex}
                            onClick={() => setSelectedIndex(index)}
                            onDoubleClick={() => beginBlockEdit(index)}
                            onKeyDown={(event) => {
                              if (event.key === 'Enter' || event.key === 'F2') {
                                event.preventDefault();
                                beginBlockEdit(index);
                              }
                            }}
                            className="block w-full whitespace-pre-wrap break-words rounded-xl p-3 pr-36 text-left leading-6 text-slate-800 focus-visible:outline focus-visible:outline-2 focus-visible:outline-indigo-500"
                          >
                            {block.kind === 'paragraph' ? (spanText(block) || '\u00a0') : block.turns.map((turn, turnIndex) => (
                              <span key={turnIndex} className="block">
                                <span className={`font-semibold ${VOICE_COLORS[turn.voiceIndex % VOICE_COLORS.length]}`}>{turn.speaker}</span>
                                {': '}{spanText(turn)}
                              </span>
                            ))}
                          </button>
                        )}
                      </li>
                    );
                  })}
                </ul>
              )}
            </div>
          </section>
          {format === 'paragraphs' && (
            <aside id="recap-block-settings" aria-labelledby="recap-block-settings-title" hidden={!settingsOpen} className="shrink-0 border-t border-slate-200 bg-white py-4 pr-4 @[48rem]:w-[300px] @[48rem]:border-l @[48rem]:border-t-0 @[48rem]:px-5">
              <h2 id="recap-block-settings-title" className="text-sm font-semibold text-slate-900">{t('Block settings')}</h2>
              {settingsIndex !== null && <p className="mt-1 text-xs text-slate-600">{t('Block {number}', { number: settingsIndex + 1 })}</p>}
            </aside>
          )}
        </div>
      )}
    </div>
  );
}

function RecapRoute() {
  const params = useSearchParams();
  const id = params.get('id');
  const openParagraphs = params.get('view') === 'paragraphs';
  return <RecapDetails key={`${id}:${openParagraphs}`} id={id} openParagraphs={openParagraphs} />;
}

export default function RecapPage() {
  return (
    <Suspense fallback={<LoadingRecap />}>
      <RecapRoute />
    </Suspense>
  );
}
