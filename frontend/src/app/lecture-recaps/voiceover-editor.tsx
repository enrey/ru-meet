'use client';

import { useCallback, useEffect, useMemo, useRef, useState, type MutableRefObject } from 'react';
import Link from 'next/link';
import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { AlignLeft, AudioLines, Download, FileText, List, Loader2, Pause, Play, RefreshCw, SlidersHorizontal, Square, Trash2, X } from 'lucide-react';
import { toast } from 'sonner';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { EditablePageTitle } from '@/components/EditablePageTitle';
import { PlayerControls, RecapBlockNavigation } from '@/components/MeetingDetails/MeetingPlayerBar';
import { Button } from '@/components/ui/button';
import { Textarea } from '@/components/ui/textarea';
import { useMeetingPlayer, useSpaceToggle, useTrackPlayback } from '@/contexts/MeetingPlaybackContext';
import { useTasks } from '@/contexts/TasksContext';
import { useI18n } from '@/lib/i18n';
import { applyRecapEdits, parseRecapBlocks, recapBlockText, type RecapBlock, type RecapTextSpan } from '@/lib/recap-blocks';
import { type RecapSource } from './create-recap-dialog';
import { type RecapModel } from './recap-scenario-dialog';
import { RecapImproveDialog } from './recap-improve-dialog';
import { RecapSpeechSettings, readsStressMarks } from './recap-speech-settings';
import { RecapStressMarks } from './recap-stress-marks';
import { PRONUNCIATION_CHANGE_EVENT } from '@/components/PronunciationDictionary';
import { RecapBlockSettings, voicingSummary, type TtsVoice } from './recap-block-settings';
import { recapBlockElementId, useRecapBlockKaraoke } from './recap-karaoke';
import { parseBlockVoicing, withBlockVoicing, type BlockVoicing } from '@/lib/recap-expression';
import { useRecapSpeechOptions } from '@/lib/recap-speech-options';
import { sourceName, voiceoverSources, type RecapVoiceover, type VoiceoverGuard } from './voiceovers';

export interface SavedAudioFile {
  path: string;
  duration: number;
}

type RecapFormat = 'text' | 'paragraphs';

/** Where a block's settings are written: the start of its first line of speech. */
function settingsSpan(block: RecapBlock): RecapTextSpan {
  return block.kind === 'paragraph' ? block : block.turns[0];
}

const VOICE_COLORS = [
  'text-indigo-700',
  'text-emerald-700',
  'text-violet-700',
  'text-sky-700',
  'text-rose-700',
  'text-amber-800',
];

/** One voiceover of a recap: its text, its paragraphs and their speech. */
export function VoiceoverEditor({
  recapId,
  recapTitle,
  voiceover,
  primary,
  audio,
  sources,
  busy,
  guardRef,
  onChange,
  onDelete,
  onShowSource,
}: {
  recapId: string;
  recapTitle: string;
  voiceover: RecapVoiceover;
  /** The recap's first voiceover: the one a meeting page plays, without naming it. */
  primary: boolean;
  /** The recap's speech saved whole before it had voiceovers. */
  audio: SavedAudioFile | null;
  sources: RecapSource[];
  /** A new voiceover is being written: the text stays, but nothing long starts. */
  busy: boolean;
  guardRef: MutableRefObject<VoiceoverGuard | null>;
  onChange: (voiceover: RecapVoiceover) => void;
  onDelete: () => void;
  onShowSource: (sourceId: string) => void;
}) {
  const { t } = useI18n();
  const voiceoverId = voiceover.id;
  const [recapFormat, setRecapFormat] = useState<RecapFormat>(voiceover.text.trim() ? 'paragraphs' : 'text');
  const format = recapFormat;
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [settingsIndex, setSettingsIndex] = useState<number | null>(null);
  const [editingIndex, setEditingIndex] = useState<number | null>(null);
  const [draft, setDraft] = useState(voiceover.text);
  const [savedText, setSavedText] = useState(voiceover.text);
  const [blockEdits, setBlockEdits] = useState(new Map<number, RecapTextSpan>());
  /** The edits of the block being edited as they were when its editing began, for the cross. */
  const editStartRef = useRef<Map<number, RecapTextSpan | undefined> | null>(null);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState(false);
  /** Where to go after leaving the Text tab with changes not saved, while asked. */
  const [leavingTo, setLeavingTo] = useState<RecapFormat | null>(null);
  const [deleting, setDeleting] = useState<'asking' | 'deleting' | null>(null);
  const [queueingAudio, setQueueingAudio] = useState(false);
  // The saving of the audio is a task: it goes on when the page is left.
  const { tasks, refresh: refreshTasks } = useTasks();
  const savingAudio = tasks.find((task) => task.kind === 'recap-audio' && task.recapId === recapId && !task.finishedAt && task.status !== 'scheduled');
  const exporting = queueingAudio || Boolean(savingAudio);
  const [improving, setImproving] = useState(false);
  const [ttsModel, setTtsModel] = useState<string | null>(null);
  const [ttsVoice, setTtsVoice] = useState<string | null>(null);
  const [voices, setVoices] = useState<TtsVoice[]>([]);
  const [speechOptions] = useRecapSpeechOptions();
  const [readyTexts, setReadyTexts] = useState(() => new Set<string>());
  const player = useMeetingPlayer();
  const ownBlock = useCallback(
    (block: { recapId: string; voiceoverId?: string } | null | undefined) => Boolean(
      // A meeting page plays the recap's first voiceover without naming it.
      block && block.recapId === recapId && (block.voiceoverId ? block.voiceoverId === voiceoverId : primary),
    ),
    [recapId, voiceoverId, primary],
  );
  const lastReadyBlock = player?.lastReadyRecapBlock;
  const playingBlock = ownBlock(player?.session?.recapBlock) ? player?.session?.recapBlock ?? null : null;
  const blockAudioError = ownBlock(player?.recapAudioError) ? player?.recapAudioError?.message ?? null : null;
  const linkedSources = voiceoverSources(voiceover, sources);

  useEffect(() => {
    if (lastReadyBlock && ownBlock(lastReadyBlock)) {
      setReadyTexts((known) => new Set([...known, lastReadyBlock.text]));
    }
  }, [lastReadyBlock, ownBlock]);

  // Stress marks help only the TTS model that reads them.
  useEffect(() => {
    let cancelled = false;
    void invoke<{ model: string; voice: string }>('tts_get_status').then(
      (status) => {
        if (cancelled) return;
        setTtsModel(status.model);
        setTtsVoice(status.voice);
      },
      (error) => console.error('Could not read the speech settings:', error),
    );
    return () => { cancelled = true; };
  }, []);

  // The recap's settings may add voices: a paragraph can take any of them.
  useEffect(() => {
    let cancelled = false;
    void invoke<TtsVoice[]>('tts_list_voices').then(
      (list) => { if (!cancelled) setVoices(list); },
      (error) => console.error('Could not read the voices:', error),
    );
    return () => { cancelled = true; };
  }, [ttsVoice]);

  const setVisiblePage = player?.setVisiblePage;
  useEffect(() => {
    if (!setVisiblePage) return;
    setVisiblePage({ kind: 'recap', id: recapId, voiceoverId });
    return () => setVisiblePage(null);
  }, [recapId, voiceoverId, setVisiblePage]);

  const blocks = useMemo(() => parseRecapBlocks(draft), [draft]);
  const spanText = useCallback((span: RecapTextSpan) => blockEdits.get(span.start)?.text ?? span.text, [blockEdits]);
  const blockTexts = useMemo(() => blocks.map((block) => recapBlockText(block, spanText)), [blocks, spanText]);
  const text = useMemo(() => blockEdits.size ? applyRecapEdits(draft, blockEdits.values()) : draft, [draft, blockEdits]);
  const activeIndex = Math.min(selectedIndex, blocks.length - 1);
  const settingsOpen = settingsIndex !== null && settingsIndex < blocks.length;
  // The speech saved whole belongs to the text the recap had then: its first voiceover.
  const wholeAudio = primary ? audio : null;
  const playback = useTrackPlayback({
    meetingId: recapId,
    track: 'summary',
    title: recapTitle,
    source: wholeAudio ? `${convertFileSrc(wholeAudio.path)}?v=${wholeAudio.duration}` : null,
    fallbackDuration: wholeAudio?.duration,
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
  const ownsSession = Boolean(playingBlock || (wholeAudio && player?.session?.meetingId === recapId && player.session.track === 'summary'));
  const otherSessionDocked = Boolean(player?.started && !ownsSession);
  useSpaceToggle(Boolean(recapPlayback?.isAvailable && !otherSessionDocked), recapPlayback?.toggle);

  // The page asks before leaving a text with changes not saved.
  const saveRef = useRef(save);
  saveRef.current = save;
  guardRef.current = { dirty: text !== savedText, save: () => saveRef.current() };
  useEffect(() => () => { guardRef.current = null; }, [guardRef]);

  // The pronunciation dictionary changes what the blocks say, as the options do.
  const [pronunciation, setPronunciation] = useState(0);
  useEffect(() => {
    const changed = () => setPronunciation((version) => version + 1);
    window.addEventListener(PRONUNCIATION_CHANGE_EVENT, changed);
    return () => window.removeEventListener(PRONUNCIATION_CHANGE_EVENT, changed);
  }, []);

  // Each combination of the voicing settings keeps its own audio.
  const optionsKey = `${pronunciation}-${speechOptions.stress}-${speechOptions.yo}-${speechOptions.normalizeText}-${speechOptions.evenLoudness}-${ttsVoice}`;
  const [readyFor, setReadyFor] = useState(optionsKey);
  if (readyFor !== optionsKey) {
    setReadyFor(optionsKey);
    setReadyTexts(new Set());
  }

  // A paragraph playing was voiced with the settings before: play anew with the new ones.
  const closePlayer = player?.close;
  const playingThisRecap = Boolean(playingBlock);
  const playingRef = useRef(playingThisRecap);
  playingRef.current = playingThisRecap;
  const optionsSeen = useRef(optionsKey);
  useEffect(() => {
    if (optionsSeen.current === optionsKey) return;
    optionsSeen.current = optionsKey;
    if (playingRef.current) closePlayer?.();
  }, [optionsKey, closePlayer]);

  // The paragraph playing changed (its voice or expression): play its new version once
  // the choice settles, or stop while its text is being typed.
  const changedIndex = playingBlock && player?.isPlaying && blockTexts[playingBlock.index] !== playingBlock.text
    ? playingBlock.index
    : null;
  const changedText = changedIndex === null ? null : blockTexts[changedIndex];
  const typingChanged = changedIndex !== null && editingIndex === changedIndex;
  useRecapBlockKaraoke(
    player,
    playingBlock && format === 'paragraphs' && editingIndex !== playingBlock.index ? playingBlock.index : null,
  );

  const playBlockRef = useRef(playBlock);
  playBlockRef.current = playBlock;
  useEffect(() => {
    if (changedIndex === null || changedText === null) return;
    if (typingChanged || !changedText.trim()) {
      closePlayer?.();
      return;
    }
    const timer = setTimeout(() => playBlockRef.current(changedIndex), 700);
    return () => clearTimeout(timer);
  }, [changedIndex, changedText, typingChanged, closePlayer]);

  useEffect(() => {
    if (format !== 'paragraphs' || !blockTexts.length) return;
    let cancelled = false;
    const timer = setTimeout(() => {
      void invoke<boolean[]>('tts_recap_blocks_ready', { texts: blockTexts, options: speechOptions }).then((available) => {
        if (!cancelled) setReadyTexts((known) => new Set([...known, ...blockTexts.filter((_, index) => available[index])]));
      }).catch((error) => {
        if (!cancelled) console.warn('Could not check saved block audio:', error);
      });
    }, 150);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [blockTexts, format, speechOptions, ttsVoice, pronunciation]);

  // With stress marks on, each paragraph shows what the model is given: the marks and the «ё».
  const showStress = format === 'paragraphs' && speechOptions.stress && readsStressMarks(ttsModel);
  const [spokenTexts, setSpokenTexts] = useState(new Map<string, string>());
  useEffect(() => {
    if (!showStress || !blockTexts.length) return;
    let cancelled = false;
    const timer = setTimeout(() => {
      void invoke<string[] | null>('tts_recap_spoken_texts', { texts: blockTexts, options: speechOptions }).then((spoken) => {
        if (cancelled || !spoken) return;
        setSpokenTexts(new Map(blockTexts.map((text, index) => [text, spoken[index]])));
      }).catch((error) => {
        if (!cancelled) console.warn('Could not mark the stress of the blocks:', error);
      });
    }, 300);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [blockTexts, showStress, speechOptions, ttsModel, pronunciation]);

  function changeFormat(next: RecapFormat) {
    if (next === format) return;
    // The Text tab keeps its own Save: leaving it with changes asks first.
    if (format === 'text' && text !== savedText) {
      setLeavingTo(next);
      return;
    }
    showFormat(next);
  }

  async function leaveText(keep: boolean) {
    const next = leavingTo;
    if (!next) return;
    if (keep) {
      if (!(await save())) return;
    } else {
      setDraft(savedText);
    }
    setLeavingTo(null);
    showFormat(next);
  }

  function showFormat(next: RecapFormat) {
    if (blockEdits.size) {
      setDraft(text);
      setBlockEdits(new Map());
    }
    setEditingIndex(null);
    setRecapFormat(next);
  }

  /** Mark pauses and tempo in the current text, unsaved edits included; the result is saved. */
  async function improve(prompt: string, model: RecapModel) {
    if (improving || !text.trim()) return;
    setImproving(true);
    try {
      const improved = await invoke<string>('improve_recap', {
        voiceoverId, text, prompt, model: model.model, builtinModel: model.model === 'builtIn' ? model.builtinModel : null,
      });
      setDraft(improved);
      setBlockEdits(new Map());
      setEditingIndex(null);
      setSavedText(improved);
      setSaveError(false);
      onChange({ ...voiceover, text: improved });
      toast.success(t('Pauses and tempo are marked'));
    } catch (error) {
      toast.error(t('Could not improve the recap'), { description: t(String(error)) });
    } finally {
      setImproving(false);
    }
  }

  function setBlockVoicing(block: RecapBlock, voicing: BlockVoicing) {
    const span = settingsSpan(block);
    editBlock(span, withBlockVoicing(spanText(span), voicing));
  }

  const voiceName = (voice: string) => {
    const found = voices.find((entry) => entry.id === voice);
    return found && (found.builtIn ? t('Standard voice') : found.name);
  };

  function editBlock(span: RecapTextSpan, value: string) {
    setBlockEdits((previous) => {
      const edits = new Map(previous);
      if (value === span.text) edits.delete(span.start);
      else edits.set(span.start, { start: span.start, end: span.end, text: value });
      return edits;
    });
  }

  /** Save the text; whether it is saved now. */
  async function save(): Promise<boolean> {
    if (text === savedText) return true;
    if (saving) return false;
    setSaving(true);
    setSaveError(false);
    try {
      await invoke('save_voiceover_text', { voiceoverId, text });
      setSavedText(text);
      onChange({ ...voiceover, text });
      return true;
    } catch (error) {
      console.error('Could not save the voiceover:', error);
      setSaveError(true);
      return false;
    } finally {
      setSaving(false);
    }
  }

  async function rename(title: string) {
    try {
      await invoke('rename_voiceover', { voiceoverId, title });
      onChange({ ...voiceover, title });
    } catch (error) {
      toast.error(t('Could not rename the voiceover'), { description: t(String(error)) });
      throw error;
    }
  }

  async function remove() {
    setDeleting('deleting');
    try {
      if (playingBlock) player?.close();
      await invoke('delete_voiceover', { voiceoverId });
      guardRef.current = null;
      onDelete();
    } catch (error) {
      toast.error(t('Could not delete the voiceover'), { description: t(String(error)) });
      setDeleting(null);
    }
  }

  /** Save the voiceover's speech as an MP3 where the user picks; blocks not voiced yet are voiced first. */
  async function saveAudioAs() {
    if (exporting) return;
    const title = `${recapTitle} — ${voiceover.title}`;
    const path = await invoke<string | null>('pick_recap_audio_path', { title }).catch((error) => {
      toast.error(t('Could not save the recap audio'), { description: t(String(error)) });
      return null;
    });
    if (!path) return;
    setQueueingAudio(true);
    try {
      await invoke('tts_recap_export_audio', { recapId, title, texts: blockTexts, options: speechOptions, path });
      await refreshTasks();
      toast.info(t('The audio is being saved in Tasks'), { description: path });
    } catch (error) {
      toast.error(t('Could not save the recap audio'), { description: t(String(error)) });
    } finally {
      setQueueingAudio(false);
    }
  }

  /** Every block with something to say, in order, as the player queues them. */
  function playbackQueue() {
    return blockTexts.flatMap((text, index) => text.trim() ? [{
      index,
      title: t('{voiceover}: block {number} of {total}', { voiceover: voiceover.title, number: index + 1, total: blockTexts.length }),
      text,
    }] : []);
  }

  /** Voice every paragraph from the first, playing as it goes; saved audio is reused. */
  function voiceEverything() {
    if (!player) return;
    const queue = playbackQueue();
    if (!queue.length) return;
    setSelectedIndex(queue[0].index);
    player.playRecapBlocks(recapId, queue, false, 0, voiceoverId);
  }

  function blockPlaying(index: number, text: string) {
    return playingBlock?.index === index && playingBlock.text === text;
  }

  function playBlock(index: number, regenerate = false) {
    if (!player || !blockTexts[index]?.trim()) return;
    setSelectedIndex(index);
    if (!regenerate && blockPlaying(index, blockTexts[index]) && (!blockAudioError || player.isPlaying)) {
      player.toggle();
      return;
    }
    const queue = playbackQueue();
    player.playRecapBlocks(recapId, queue, regenerate, queue.findIndex((block) => block.index === index), voiceoverId);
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
    const block = blocks[index];
    if (block) {
      const spans = block.kind === 'paragraph' ? [block] : block.turns;
      editStartRef.current = new Map(spans.map((span) => [span.start, blockEdits.get(span.start)]));
    }
    setSelectedIndex(index);
    setEditingIndex(index);
  }

  /** Put the block back as it was when its editing began. */
  function cancelBlockEdit(index: number) {
    const before = editStartRef.current;
    if (before) {
      setBlockEdits((previous) => {
        const edits = new Map(previous);
        for (const [start, edit] of before) {
          if (edit) edits.set(start, edit);
          else edits.delete(start);
        }
        return edits;
      });
    }
    editStartRef.current = null;
    finishBlockEdit(index);
  }

  function finishBlockEdit(index: number) {
    setEditingIndex(null);
    requestAnimationFrame(() => document.getElementById(`recap-block-${index}`)?.focus());
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="shrink-0 space-y-2 border-b border-slate-200 pb-3 pr-4 sm:pr-8">
        <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-2">
          <div className="-ml-1.5 flex min-w-0 flex-1">
            <EditablePageTitle level="section" title={voiceover.title} renameLabel={t('Rename the voiceover')} onRename={rename} />
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <RecapImproveDialog disabled={busy || saving || !text.trim()} improving={improving} onImprove={(prompt, model) => void improve(prompt, model)} />
            <RecapSpeechSettings ttsModel={ttsModel} onVoiceChange={setTtsVoice} />
            <Button
              type="button"
              variant="outline"
              disabled={!player || firstPlayableIndex < 0}
              title={t('Voice every paragraph with the voicing settings; saved audio is reused')}
              onClick={voiceEverything}
            >
              <AudioLines aria-hidden />
              {t('Voice everything')}
            </Button>
            <Button
              type="button"
              variant="blue"
              disabled={exporting || improving || firstPlayableIndex < 0}
              title={t('Save the speech of every paragraph as an MP3; paragraphs not voiced yet are voiced first')}
              onClick={() => void saveAudioAs()}
            >
              {exporting ? <Loader2 aria-hidden className="motion-safe:animate-spin" /> : <Download aria-hidden />}
              {exporting
                ? savingAudio?.progress ? t('Saving audio: {done} of {total}', { done: savingAudio.progress[0], total: savingAudio.progress[1] }) : t('Saving audio…')
                : t('Save as…')}
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-label={t('Delete the voiceover')}
              title={t('Delete the voiceover')}
              disabled={deleting !== null}
              onClick={() => setDeleting('asking')}
              className="text-slate-500 hover:text-red-700"
            >
              <Trash2 aria-hidden />
            </Button>
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-1.5 text-xs text-slate-600">
          <span>{t('Written from:')}</span>
          {linkedSources.length ? linkedSources.map((source) => (
            <button
              key={source.id}
              type="button"
              onClick={() => onShowSource(source.id)}
              title={t('Show the source')}
              className="flex min-w-0 max-w-[18rem] items-center gap-1 rounded-full border border-slate-200 bg-white px-2 py-0.5 font-medium text-slate-700 transition-colors hover:border-indigo-300 hover:text-indigo-700 focus-visible:outline focus-visible:outline-2 focus-visible:outline-indigo-500"
            >
              <FileText aria-hidden className="h-3 w-3 shrink-0" />
              <span className="truncate">{sourceName(source, t)}</span>
            </button>
          )) : <span className="italic text-slate-500">{t('its sources were removed')}</span>}
        </div>
        {saveError && <p role="alert" className="text-sm text-red-700">{t('Could not save recap')}</p>}
        <Dialog open={leavingTo !== null} onOpenChange={(open) => { if (!open && !saving) setLeavingTo(null); }}>
          <DialogContent className="max-w-md rounded-2xl border-slate-200">
            <DialogHeader>
              <DialogTitle>{t('Save the text changes?')}</DialogTitle>
              <DialogDescription>{t('The recap text has changes that are not saved.')}</DialogDescription>
            </DialogHeader>
            <DialogFooter>
              <Button type="button" variant="outline" disabled={saving} onClick={() => void leaveText(false)}>{t("Don't save")}</Button>
              <Button type="button" variant="blue" disabled={saving} onClick={() => void leaveText(true)}>
                {saving && <Loader2 aria-hidden className="motion-safe:animate-spin" />}
                {t('Save')}
              </Button>
            </DialogFooter>
          </DialogContent>
        </Dialog>
        <Dialog open={deleting !== null} onOpenChange={(open) => { if (!open && deleting !== 'deleting') setDeleting(null); }}>
          <DialogContent className="max-w-md rounded-2xl border-slate-200">
            <DialogHeader>
              <DialogTitle>{t('Delete the voiceover «{title}»?', { title: voiceover.title })}</DialogTitle>
              <DialogDescription>{t('Its text is deleted; the sources and the other voiceovers stay.')}</DialogDescription>
            </DialogHeader>
            <DialogFooter>
              <Button type="button" variant="outline" disabled={deleting === 'deleting'} onClick={() => setDeleting(null)}>{t('Cancel')}</Button>
              <Button type="button" variant="destructive" disabled={deleting === 'deleting'} onClick={() => void remove()}>
                {deleting === 'deleting' && <Loader2 aria-hidden className="motion-safe:animate-spin" />}
                {t('Delete')}
              </Button>
            </DialogFooter>
          </DialogContent>
        </Dialog>
      </div>

      {recapPlayback && (
        <div className="shrink-0 border-b border-slate-200 pr-4 sm:pr-8">
          <div role="group" aria-label={t('Recap playback')} className="flex items-center gap-2">
            <PlayerControls
              playback={recapPlayback}
              className="min-w-0 flex-1 flex-wrap gap-x-3 gap-y-1 py-2 [&_[role=slider]]:min-w-16"
              label={playingBlock ? <RecapBlockNavigation /> : undefined}
            />
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-label={t('Stop and close player')}
              title={t('Stop and close player')}
              className="h-8 w-8 shrink-0 text-slate-600"
              disabled={!ownsSession || !player?.started}
              onClick={player?.close}
            >
              <X aria-hidden />
            </Button>
          </div>
          {playingBlock && player?.loadingModel ? (
            <p role="status" className="flex items-center gap-1.5 pb-2 text-xs text-slate-600">
              <Loader2 aria-hidden className="h-3.5 w-3.5 motion-safe:animate-spin" />
              {t('Loading the speech model… The first start can take up to a minute.')}
            </p>
          ) : playingBlock && player?.buffering && (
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

      <div className="flex min-h-0 flex-1 flex-col @[48rem]:flex-row">
        <section className="flex min-h-0 min-w-0 flex-1 flex-col">
          <div className="shrink-0 py-3 pr-4">
            <div role="group" aria-label={t('Recap format')} className="flex flex-wrap gap-1 border-b border-slate-200 pb-2">
              <Button type="button" variant="ghost" size="sm" aria-pressed={recapFormat === 'paragraphs'} className="text-sm text-slate-600 aria-pressed:bg-indigo-50 aria-pressed:text-indigo-700" onClick={() => changeFormat('paragraphs')}>
                <List aria-hidden />
                {t('Paragraphs')}
              </Button>
              <Button type="button" variant="ghost" size="sm" aria-pressed={recapFormat === 'text'} className="text-sm text-slate-600 aria-pressed:bg-indigo-50 aria-pressed:text-indigo-700" onClick={() => changeFormat('text')}>
                <AlignLeft aria-hidden />
                {t('Text')}
              </Button>
            </div>
          </div>
          <div className="min-h-0 flex-1 overflow-y-auto pb-8 pr-4 sm:pr-6">
            {format === 'text' && (
              <div className="space-y-3">
                <Textarea
                  aria-label={t('Recap text')}
                  placeholder={t('Enter the recap text')}
                  className="min-h-64 rounded-xl border-slate-200 bg-white p-4 font-mono text-sm leading-6 text-slate-800 [field-sizing:content]"
                  value={draft}
                  onChange={(event) => setDraft(event.target.value)}
                />
                <div className="flex flex-wrap items-center gap-3">
                  <Button type="button" variant="blue" disabled={saving || improving || text === savedText} onClick={() => void save()}>
                    {saving && <Loader2 aria-hidden className="motion-safe:animate-spin" />}
                    {t(saving ? 'Saving' : 'Save')}
                  </Button>
                  {text !== savedText && !saving && <p className="text-sm text-slate-600">{t('The text has changes not saved')}</p>}
                </div>
              </div>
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
                  // Playing or paused: the player holds this block, and its stop shows.
                  const current = blockPlaying(index, spoken);
                  const playing = current && player?.isPlaying;
                  const loading = playing && player.buffering && player.duration === 0;
                  const regenerating = loading && playingBlock?.regenerate;
                  const speechDisabled = !player || !spoken.trim();
                  const own = parseBlockVoicing(spanText(settingsSpan(block)));
                  const shown = (span: RecapTextSpan) => span === settingsSpan(block) ? own.rest : spanText(span);
                  const summary = voicingSummary(own.voicing, voiceName, t);
                  const playLabel = loading && player.loadingModel
                    ? t('Loading the speech model…')
                    : t(playing ? 'Pause block {number}' : 'Play block {number}', { number: index + 1 });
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
                      {showStress && !editing && spokenTexts.has(spoken) && (
                        <RecapStressMarks targetId={recapBlockElementId(index)} spoken={spokenTexts.get(spoken) ?? ''} shown={spoken} />
                      )}
                      {readyTexts.has(spoken) && (
                        <span
                          role="img"
                          aria-label={t('Block audio saved')}
                          title={t('Block audio saved')}
                          className="absolute right-2 top-2 h-2 w-2 rounded-full bg-emerald-500 ring-2 ring-white"
                        />
                      )}
                      <div className="absolute right-4 top-1.5 flex gap-0.5">
                        {current && (
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon"
                            aria-label={t('Stop playback')}
                            title={t('Stop playback')}
                            onClick={player?.close}
                            className="h-9 w-9 text-slate-500"
                          >
                            <Square aria-hidden className="!h-3 !w-3 fill-current" />
                          </Button>
                        )}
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
                          {loading && !regenerating ? <Loader2 aria-hidden className="motion-safe:animate-spin" /> : playing ? <Pause aria-hidden /> : <Play aria-hidden />}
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
                        <div className="space-y-2 p-3 pr-44">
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
                          <div className="flex gap-1">
                            <Button
                              type="button"
                              variant="outline"
                              size="icon"
                              aria-label={t('Done')}
                              title={t('Done')}
                              onClick={() => {
                                finishBlockEdit(index);
                                void save();
                              }}
                              className="h-8 w-8 text-base"
                            >
                              <span aria-hidden>✅</span>
                            </Button>
                            <Button
                              type="button"
                              variant="outline"
                              size="icon"
                              aria-label={t('Discard paragraph changes')}
                              title={t('Discard paragraph changes')}
                              onClick={() => cancelBlockEdit(index)}
                              className="h-8 w-8 text-base"
                            >
                              <span aria-hidden>❌</span>
                            </Button>
                          </div>
                        </div>
                      ) : (
                        <button
                          id={recapBlockElementId(index)}
                          type="button"
                          title={t('Double-click to edit')}
                          aria-pressed={index === activeIndex}
                          onClick={() => {
                            setSelectedIndex(index);
                            // A click on the text pauses the recap's reading, wherever it is.
                            if (playingBlock && player?.isPlaying) player.pause();
                          }}
                          onDoubleClick={() => beginBlockEdit(index)}
                          onKeyDown={(event) => {
                            if (event.key === 'Enter' || event.key === 'F2') {
                              event.preventDefault();
                              beginBlockEdit(index);
                            }
                          }}
                          className="block w-full whitespace-pre-wrap break-words rounded-xl p-3 pr-44 text-left leading-6 text-slate-800 focus-visible:outline focus-visible:outline-2 focus-visible:outline-indigo-500"
                        >
                          {summary.length > 0 && (
                            <span className="mb-1 block text-xs font-medium text-indigo-700">{summary.join(' · ')}</span>
                          )}
                          {block.kind === 'paragraph' ? <span data-spoken>{shown(block) || ' '}</span> : block.turns.map((turn, turnIndex) => (
                            <span key={turnIndex} className="block">
                              <span className={`font-semibold ${VOICE_COLORS[turn.voiceIndex % VOICE_COLORS.length]}`}>{turn.speaker}</span>
                              {': '}<span data-spoken>{shown(turn)}</span>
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
            {settingsOpen && (
              <>
                <p className="mt-1 text-xs text-slate-600">{t('Block {number}', { number: settingsIndex + 1 })}</p>
                <RecapBlockSettings
                  voicing={parseBlockVoicing(spanText(settingsSpan(blocks[settingsIndex]))).voicing}
                  voices={voices}
                  recapVoice={ttsVoice}
                  ttsModel={ttsModel}
                  onChange={(voicing) => setBlockVoicing(blocks[settingsIndex], voicing)}
                />
              </>
            )}
          </aside>
        )}
      </div>
    </div>
  );
}
