'use client';

import { useEffect, useState } from 'react';
import Link from 'next/link';
import { useRouter } from 'next/navigation';
import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { getRecapSpeechOptions } from '@/lib/recap-speech-options';
import { ArrowUpRight, CircleAlert, Loader2, Pause, Play } from 'lucide-react';
import { toast } from 'sonner';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { useMeetingPlayer } from '@/contexts/MeetingPlaybackContext';
import { useI18n } from '@/lib/i18n';
import { parseRecapBlocks, recapBlockText } from '@/lib/recap-blocks';

interface AudioFile {
  path: string;
  duration: number;
}

interface LinkedRecap {
  title: string;
  text: string;
  audio: AudioFile | null;
}

type RecapStatus =
  | { kind: 'loading' | 'missing' | 'incomplete' | 'error' }
  | { kind: 'audio'; title: string; audio: AudioFile }
  | { kind: 'blocks'; total: number; blocks: { index: number; text: string; savedAudio: AudioFile }[] };

const ICON_BUTTON =
  'inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-md transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-400';

export function MeetingRecapAction({ meetingId, hasSummary }: { meetingId: string; hasSummary: boolean }) {
  const { t } = useI18n();
  const router = useRouter();
  const player = useMeetingPlayer();
  const [status, setStatus] = useState<RecapStatus>({ kind: 'loading' });
  const [confirming, setConfirming] = useState(false);
  const [creating, setCreating] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const lastReady = player?.lastReadyRecapBlock;
  const lastReadyText = lastReady?.recapId === meetingId ? lastReady.text : null;
  const href = `/lecture-recaps/detail?id=${encodeURIComponent(meetingId)}&view=paragraphs`;

  useEffect(() => {
    let cancelled = false;
    async function load() {
      const recap = await invoke<LinkedRecap | null>('meeting_recap_status', { meetingId });
      if (!recap) return { kind: 'missing' } as const;
      if (recap.audio) return { kind: 'audio', title: recap.title, audio: recap.audio } as const;
      const parsed = parseRecapBlocks(recap.text);
      const blocks = parsed
        .map((block, index) => ({ index, text: recapBlockText(block) }))
        .filter((block) => block.text.trim());
      if (!blocks.length) return { kind: 'incomplete' } as const;
      const audio = await invoke<AudioFile[] | null>('tts_recap_cached_audio', { texts: blocks.map((block) => block.text), options: getRecapSpeechOptions() });
      if (audio?.length !== blocks.length) return { kind: 'incomplete' } as const;
      return { kind: 'blocks', total: parsed.length, blocks: blocks.map((block, index) => ({ ...block, savedAudio: audio[index] })) } as const;
    }
    void load().then((next) => {
      if (!cancelled) setStatus(next);
    }, (error) => {
      console.error('Could not check meeting recap:', error);
      if (!cancelled) setStatus({ kind: 'error' });
    });
    return () => { cancelled = true; };
  }, [meetingId, lastReadyText, attempt]);

  async function create() {
    if (creating) return;
    setCreating(true);
    try {
      await invoke('create_meeting_recap', { meetingId });
      router.push(href);
      setConfirming(false);
      setAttempt((value) => value + 1);
    } catch (error) {
      toast.error(t('Could not create recap'), { description: t(String(error)) });
    } finally {
      setCreating(false);
    }
  }

  const ready = status.kind === 'audio' || status.kind === 'blocks';
  const active = player?.session?.track === 'summary'
    && (player.session.recapBlock?.recapId ?? player.session.meetingId) === meetingId;
  const playing = active && player.isPlaying;
  function play() {
    if (!player) return;
    const currentBlock = player.session?.recapBlock;
    const canResumeSaved = status.kind === 'audio' ? !currentBlock : currentBlock?.cachedOnly;
    if (active && player.started && (player.isPlaying || canResumeSaved)) {
      player.toggle();
    } else if (status.kind === 'audio') {
      const { audio, title } = status;
      const source = `${convertFileSrc(audio.path)}?v=${audio.duration}`;
      player.open({ meetingId, track: 'summary', title, source, fallbackDuration: audio.duration });
      player.play();
    } else if (status.kind === 'blocks') {
      player.playRecapBlocks(meetingId, status.blocks.map((block) => ({
        ...block, title: t('Block {number} of {total}', { number: block.index + 1, total: status.total }),
      })), false);
    }
  }

  if (status.kind === 'loading') {
    return <span role="status" aria-label={t('Loading...')} className={`${ICON_BUTTON} text-slate-400`}><Loader2 aria-hidden className="h-4 w-4 motion-safe:animate-spin" /></span>;
  }
  if (status.kind === 'error') {
    const label = t('Could not load recap. Check again');
    return (
      <button type="button" title={label} aria-label={label} onClick={() => { setStatus({ kind: 'loading' }); setAttempt((value) => value + 1); }} className={`${ICON_BUTTON} text-amber-700 hover:bg-amber-50`}>
        <CircleAlert aria-hidden className="h-4 w-4" />
      </button>
    );
  }

  const incomplete = t('The recap is incomplete. Open it to finish.');
  const mainLabel = t(ready ? (playing ? 'Pause' : 'Play recap') : 'Create recap from summary');
  return (
    <div className="flex shrink-0 items-center">
      {status.kind === 'incomplete' ? (
        <span role="img" aria-label={incomplete} title={incomplete} className={`${ICON_BUTTON} text-amber-700`}>
          <CircleAlert aria-hidden className="h-4 w-4" />
        </span>
      ) : (
        <button
          type="button"
          aria-label={mainLabel}
          title={!ready && !hasSummary ? t('The recording has no summary yet') : mainLabel}
          disabled={ready ? !player : !hasSummary}
          onClick={ready ? play : () => setConfirming(true)}
          className={`${ICON_BUTTON} disabled:opacity-50 ${ready ? 'text-indigo-600 hover:bg-indigo-50' : 'text-slate-400 enabled:hover:bg-slate-100 enabled:hover:text-slate-700'}`}
        >
          {playing && ready ? <Pause aria-hidden className="h-4 w-4 fill-current" /> : <Play aria-hidden className="h-4 w-4 fill-current" />}
        </button>
      )}
      {(ready || status.kind === 'incomplete') && (
        <Link href={href} aria-label={t('Open recap')} title={t('Open recap')} className={`${ICON_BUTTON} text-slate-600 hover:bg-indigo-50 hover:text-indigo-700`}>
          <ArrowUpRight aria-hidden className="h-4 w-4" />
        </Link>
      )}
      <Dialog open={confirming} onOpenChange={(open) => { if (!creating) setConfirming(open); }}>
        <DialogContent className="max-w-md rounded-2xl border-slate-200">
          <DialogHeader>
            <DialogTitle>{t('Create a recap from this recording?')}</DialogTitle>
            <DialogDescription>{t('The summary will become the source and be copied into the recap as is. The recap will open in Paragraphs.')}</DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button type="button" variant="outline" disabled={creating} onClick={() => setConfirming(false)}>{t('Cancel')}</Button>
            <Button type="button" variant="blue" disabled={creating} onClick={() => void create()}>
              {creating && <Loader2 aria-hidden className="motion-safe:animate-spin" />}
              {t('Create recap')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
