'use client';

import { useCallback, useRef, useState, type ReactNode } from 'react';
import { motion } from 'framer-motion';
import { Mic, Pause, Play, RotateCcw, RotateCw, SkipBack, SkipForward, Sparkles, Square, Volume2, VolumeX, type LucideIcon } from 'lucide-react';
import { formatPlaybackTime, PLAYBACK_RATES, useMeetingPlayback, useMeetingPlayer, useSpaceToggle, type PlaybackControls, type PlaybackTrack } from '@/contexts/MeetingPlaybackContext';
import { useMeetingSpeakers } from '@/contexts/MeetingSpeakersContext';
import { useI18n } from '@/lib/i18n';

const SKIP_SECONDS = 10;

/** A circular arrow with the skip length written inside it. */
function SkipIcon({ icon: Icon }: { icon: LucideIcon }) {
  return (
    <span className="relative grid h-5 w-5 place-items-center">
      <Icon className="absolute inset-0 h-5 w-5" strokeWidth={1.75} />
      <span className="relative text-[7px] font-bold leading-none tabular-nums">{SKIP_SECONDS}</span>
    </span>
  );
}

/** Names the track a player plays. */
export function TrackBadge({ track }: { track: PlaybackTrack }) {
  const { t } = useI18n();
  const summary = track === 'summary';
  return (
    <motion.span
      key={track}
      initial={{ opacity: 0, y: -2 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.2 }}
      className={`flex shrink-0 items-center gap-1.5 rounded-full px-2 py-0.5 text-xs font-medium ${summary ? 'bg-violet-50 text-violet-700' : 'bg-slate-100 text-slate-600'}`}
    >
      {summary ? <Sparkles className="h-3.5 w-3.5" /> : <Mic className="h-3.5 w-3.5" />}
      {summary ? t('Recap playback') : t('Original recording')}
    </motion.span>
  );
}

/** The recap block playing, «Block 10 of 55», between buttons to the block before and after. */
export function RecapBlockNavigation({ showTitle = true }: { showTitle?: boolean }) {
  const { t } = useI18n();
  const player = useMeetingPlayer();
  const block = player?.session?.recapBlock;
  if (!player || !block) return null;
  const button = 'grid h-7 w-7 shrink-0 place-items-center rounded-full text-slate-500 transition-colors enabled:hover:bg-slate-100 enabled:hover:text-slate-900 disabled:opacity-40';
  return (
    <span className="flex shrink-0 items-center gap-0.5">
      <button
        type="button"
        disabled={!block.hasPrevious}
        onClick={() => player.skipRecapBlock(-1)}
        title={t('Previous block')}
        aria-label={t('Previous block')}
        className={button}
      >
        <SkipBack aria-hidden className="h-3.5 w-3.5 fill-current" />
      </button>
      {showTitle && <span className="text-xs font-medium tabular-nums text-slate-700">{player.session?.title}</span>}
      <button
        type="button"
        disabled={!block.hasNext}
        onClick={() => player.skipRecapBlock(1)}
        title={t('Next block')}
        aria-label={t('Next block')}
        className={button}
      >
        <SkipForward aria-hidden className="h-3.5 w-3.5 fill-current" />
      </button>
    </span>
  );
}

/** Play the recording or the linked recap currently loaded in the shared player. */
export function MeetingPlayerBar({
  recap,
  onSeek,
}: {
  recap: PlaybackControls | null;
  onSeek?: (time: number, speaker?: string) => void;
}) {
  const { t } = useI18n();
  const player = useMeetingPlayer();
  const recording = useMeetingPlayback();
  const meetingSpeakers = useMeetingSpeakers();
  const playback = recap ?? recording;
  const otherSessionDocked = player?.started && !recap && player !== recording;
  useSpaceToggle(Boolean(playback?.isAvailable && !otherSessionDocked), playback?.toggle);

  if (!playback?.isAvailable) return null;
  return (
    <PlayerControls
      playback={playback}
      onSeek={recap ? undefined : (time) => onSeek?.(time, meetingSpeakers?.speakerAt(time))}
      className="border-b border-slate-100 px-8 py-2"
      label={(
        <>
          <TrackBadge track={recap ? 'summary' : 'recording'} />
          {recap && <RecapBlockNavigation />}
          {recap && (
            <button type="button" onClick={player?.close} title={t('Stop playback')} aria-label={t('Stop playback')} className="rounded p-1.5 text-slate-500 hover:bg-slate-100 hover:text-slate-900">
              <Square aria-hidden className="h-3.5 w-3.5" />
            </button>
          )}
        </>
      )}
    />
  );
}


/** Transport, position and speed of `playback`; `label` sits after the buttons. */
export function PlayerControls({
  playback,
  onSeek,
  label,
  className = '',
}: {
  playback: PlaybackControls;
  onSeek?: (time: number) => void;
  label?: ReactNode;
  className?: string;
}) {
  const { t } = useI18n();
  const trackRef = useRef<HTMLDivElement>(null);
  // While dragging, the knob follows the pointer and the audio seeks on release.
  const [dragTime, setDragTime] = useState<number | null>(null);

  const duration = playback.duration;
  const canSeek = playback.isAvailable && duration > 0;

  const timeAt = useCallback((clientX: number) => {
    const rect = trackRef.current?.getBoundingClientRect();
    if (!rect || !rect.width || !duration) return 0;
    return Math.max(0, Math.min(1, (clientX - rect.left) / rect.width)) * duration;
  }, [duration]);

  const seekTo = (time: number) => {
    const clamped = Math.max(0, duration ? Math.min(duration, time) : time);
    playback.seek(clamped);
    onSeek?.(clamped);
  };

  const shown = dragTime ?? playback.currentTime;
  const percent = duration ? Math.min(100, (shown / duration) * 100) : 0;

  return (
    <div className={`flex shrink-0 items-center gap-4 bg-white ${className}`}>
      <div className="flex shrink-0 items-center gap-1.5">
        <button
          type="button"
          disabled={!canSeek}
          onClick={() => seekTo(playback.currentTime - SKIP_SECONDS)}
          title={t('Back {seconds} s', { seconds: SKIP_SECONDS })}
          aria-label={t('Back {seconds} s', { seconds: SKIP_SECONDS })}
          className="grid h-8 w-8 place-items-center rounded-full text-slate-500 transition-colors enabled:hover:bg-slate-100 enabled:hover:text-slate-900 disabled:opacity-40"
        >
          <SkipIcon icon={RotateCcw} />
        </button>
        <button
          type="button"
          disabled={!playback.isAvailable}
          onClick={playback.toggle}
          title={`${playback.isPlaying ? t('Pause') : t('Play')} (${t('Space')})`}
          aria-label={playback.isPlaying ? t('Pause') : t('Play')}
          className="grid h-8 w-8 place-items-center rounded-full bg-indigo-600 text-white shadow-sm shadow-indigo-600/25 transition-transform enabled:hover:bg-indigo-700 enabled:active:scale-95 disabled:opacity-40"
        >
          {playback.isPlaying
            ? <Pause className="h-3.5 w-3.5 fill-current" />
            : <Play className="ml-0.5 h-3.5 w-3.5 fill-current" />}
        </button>
        <button
          type="button"
          disabled={!canSeek || (!playback.isPlaying && playback.currentTime === 0)}
          onClick={() => {
            playback.pause();
            seekTo(0);
          }}
          title={t('Stop')}
          aria-label={t('Stop')}
          className="grid h-8 w-8 place-items-center rounded-full bg-slate-100 text-slate-700 transition-transform enabled:hover:bg-slate-200 enabled:hover:text-slate-900 enabled:active:scale-95 disabled:opacity-40"
        >
          <Square className="h-3 w-3 fill-current" />
        </button>
        <button
          type="button"
          disabled={!canSeek}
          onClick={() => seekTo(playback.currentTime + SKIP_SECONDS)}
          title={t('Forward {seconds} s', { seconds: SKIP_SECONDS })}
          aria-label={t('Forward {seconds} s', { seconds: SKIP_SECONDS })}
          className="grid h-8 w-8 place-items-center rounded-full text-slate-500 transition-colors enabled:hover:bg-slate-100 enabled:hover:text-slate-900 disabled:opacity-40"
        >
          <SkipIcon icon={RotateCw} />
        </button>
      </div>

      {label}

      <div className="flex shrink-0 items-center gap-1 font-mono text-xs tabular-nums">
        <span className="font-medium text-slate-900">{formatPlaybackTime(shown)}</span>
        <span className="text-slate-400">/</span>
        <span className="text-slate-400">{formatPlaybackTime(duration)}</span>
      </div>

      <div
        ref={trackRef}
        role="slider"
        tabIndex={canSeek ? 0 : -1}
        aria-label={t('Playback position')}
        aria-disabled={!canSeek}
        aria-valuemin={0}
        aria-valuemax={Math.round(duration)}
        aria-valuenow={Math.round(shown)}
        aria-valuetext={formatPlaybackTime(shown)}
        className="group relative flex min-w-0 flex-1 items-center py-2 focus:outline-none aria-disabled:opacity-50 [&:not([aria-disabled=true])]:cursor-pointer"
        onPointerDown={(event) => {
          if (!canSeek) return;
          event.preventDefault();
          event.currentTarget.setPointerCapture(event.pointerId);
          event.currentTarget.focus();
          setDragTime(timeAt(event.clientX));
        }}
        onPointerMove={(event) => {
          if (dragTime !== null) setDragTime(timeAt(event.clientX));
        }}
        onPointerUp={(event) => {
          if (dragTime === null) return;
          setDragTime(null);
          if (canSeek) seekTo(timeAt(event.clientX));
        }}
        onPointerCancel={() => setDragTime(null)}
        onKeyDown={(event) => {
          if (!canSeek) return;
          const step = event.shiftKey ? 30 : 5;
          const next =
            event.key === 'ArrowLeft' ? playback.currentTime - step :
            event.key === 'ArrowRight' ? playback.currentTime + step :
            event.key === 'Home' ? 0 :
            event.key === 'End' ? duration :
            null;
          if (next === null) return;
          event.preventDefault();
          seekTo(next);
        }}
      >
        <div className="h-[3px] w-full overflow-hidden rounded-full bg-slate-200 transition-[height] group-hover:h-1">
          <div className="h-full rounded-full bg-indigo-600" style={{ width: `${percent}%` }} />
        </div>
        <div
          aria-hidden
          className={`pointer-events-none absolute h-3 w-3 -translate-x-1/2 rounded-full bg-indigo-600 shadow-sm ring-2 ring-white transition-opacity ${canSeek ? 'group-hover:opacity-100 group-focus-visible:opacity-100' : 'hidden'} ${dragTime !== null ? 'opacity-100' : 'opacity-0'}`}
          style={{ left: `${percent}%` }}
        />
      </div>

      <div className="flex shrink-0 items-center gap-3">
        <div role="group" aria-label={t('Playback speed')} className="flex items-center rounded-lg bg-slate-100 p-0.5 font-mono text-[11px] text-slate-500">
          {PLAYBACK_RATES.map((rate) => {
            const selected = playback.rate === rate;
            return (
              <button
                key={rate}
                type="button"
                aria-pressed={selected}
                onClick={() => playback.setRate(rate)}
                className={`rounded-md px-1.5 py-0.5 transition-colors ${selected ? 'bg-white font-semibold text-indigo-600 shadow-sm' : 'hover:text-slate-900'}`}
              >
                {rate}x
              </button>
            );
          })}
        </div>
        <div className="hidden items-center gap-1.5 text-slate-500 @[56rem]:flex">
          <button
            type="button"
            onClick={() => playback.setVolume(playback.volume > 0 ? 0 : 1)}
            title={playback.volume > 0 ? t('Mute') : t('Unmute')}
            aria-label={playback.volume > 0 ? t('Mute') : t('Unmute')}
            className="rounded hover:text-slate-900"
          >
            {playback.volume > 0 ? <Volume2 className="h-4 w-4" /> : <VolumeX className="h-4 w-4" />}
          </button>
          <input
            type="range"
            min={0}
            max={1}
            step={0.05}
            value={playback.volume}
            onChange={(event) => playback.setVolume(Number(event.target.value))}
            aria-label={t('Volume')}
            className="h-1 w-16 cursor-pointer accent-indigo-600"
          />
        </div>
      </div>
    </div>
  );
}
