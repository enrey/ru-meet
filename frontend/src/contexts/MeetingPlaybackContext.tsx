'use client';

import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { Channel, convertFileSrc, invoke } from '@tauri-apps/api/core';

export const PLAYBACK_RATES = [0.9, 1, 1.25, 1.5, 2] as const;

/** What the player bars show and drive. */
export interface PlaybackControls {
  /** There is a recording the webview can play. */
  isAvailable: boolean;
  isPlaying: boolean;
  /** Seconds into the recording. */
  currentTime: number;
  /** Length of the recording; 0 while unknown. */
  duration: number;
  rate: number;
  volume: number;
  /** Seek to `time` (when given) and play. */
  play: (time?: number) => void;
  pause: () => void;
  toggle: () => void;
  seek: (time: number) => void;
  skip: (seconds: number) => void;
  setRate: (rate: number) => void;
  setVolume: (volume: number) => void;
  /** The exact position right now, for animations finer than `currentTime`'s ticks. */
  getTime: () => number;
}

/** What a meeting can play: its recording, or its summary read aloud. */
export type PlaybackTrack = 'recording' | 'summary';

interface PlaybackSession {
  meetingId: string;
  track: PlaybackTrack;
  title: string;
  /** Webview URL of the recording. */
  source: string;
  fallbackDuration?: number;
  recapBlock?: { recapId: string; index: number; text: string; regenerate: boolean; cachedOnly: boolean };
}

interface RecapPlaybackBlock {
  index: number;
  title: string;
  text: string;
  savedAudio?: { path: string; duration: number };
}

type BlockAudioEvent = {
  kind: 'chunk' | 'ready';
  audio: { path: string; duration: number };
};

interface PlaybackClip {
  source: string;
  duration: number;
}

interface AudioStream {
  clips: (PlaybackClip & { start: number })[];
  index: number;
  duration: number;
  wantsPlayback: boolean;
  finished: boolean;
  onComplete?: () => void;
}

interface PlaybackPage {
  kind: 'meeting' | 'recap';
  id: string;
}

interface PlayerValue extends PlaybackControls {
  session: PlaybackSession | null;
  /** Play was pressed since the session was opened: the player outlives its page. */
  started: boolean;
  /** An open page that shows its own player. */
  visiblePage: PlaybackPage | null;
  setVisiblePage: (page: PlaybackPage | null) => void;
  /** Load a track, paused where it was last left (or at its start). */
  open: (session: PlaybackSession) => void;
  playRecapBlocks: (recapId: string, blocks: RecapPlaybackBlock[], regenerateFirst: boolean) => void;
  lastReadyRecapBlock: { recapId: string; text: string } | null;
  recapAudioError: { recapId: string; message: string } | null;
  buffering: boolean;
  setTitle: (meetingId: string, title: string, track?: PlaybackTrack) => void;
  /** Stop and unload. */
  close: () => void;
}

const PlayerContext = createContext<PlayerValue | null>(null);

/** The app-wide player; null outside `MeetingPlayerProvider`. */
export function useMeetingPlayer(): PlayerValue | null {
  return useContext(PlayerContext);
}

/**
 * One `Audio` element for the whole app, so a recording or a summary reading
 * keeps playing while the user leaves its meeting page, and only one of them
 * ever plays. Mounted once, above the routed pages.
 */
export function MeetingPlayerProvider({ children }: { children: ReactNode }) {
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const sessionRef = useRef<PlaybackSession | null>(null);
  const streamRef = useRef<AudioStream | null>(null);
  const durationRef = useRef(0);
  const positionsRef = useRef(new Map<string, number>());
  const preferencesRef = useRef({ rate: 1, volume: 1 });
  const [session, setSession] = useState<PlaybackSession | null>(null);
  const [started, setStarted] = useState(false);
  const [visiblePage, setVisiblePage] = useState<PlaybackPage | null>(null);
  const [isPlaying, setIsPlaying] = useState(false);
  const [buffering, setBuffering] = useState(false);
  const [currentTime, setCurrentTime] = useState(0);
  const [mediaDuration, setMediaDuration] = useState(0);
  const [rate, setRateState] = useState(1);
  const [volume, setVolumeState] = useState(1);
  const [lastReadyRecapBlock, setLastReadyRecapBlock] = useState<PlayerValue['lastReadyRecapBlock']>(null);
  const [recapAudioError, setRecapAudioError] = useState<PlayerValue['recapAudioError']>(null);

  const audio = useCallback(() => {
    if (!audioRef.current) {
      const element = new Audio();
      element.preload = 'metadata';
      audioRef.current = element;
    }
    return audioRef.current;
  }, []);

  const getTime = useCallback(() => {
    const stream = streamRef.current;
    return audio().currentTime + (stream?.clips[stream.index]?.start ?? 0);
  }, [audio]);

  const loadClip = useCallback((stream: AudioStream, index: number, offset = 0) => {
    const clip = stream.clips[index];
    stream.index = index;
    const element = audio();
    element.src = clip.source;
    element.playbackRate = preferencesRef.current.rate;
    element.volume = preferencesRef.current.volume;
    if (offset > 0) element.currentTime = offset;
    setCurrentTime(clip.start + offset);
    setBuffering(false);
  }, [audio]);

  const playMedia = useCallback(() => {
    const element = audio();
    const stream = streamRef.current;
    const source = element.src;
    void element.play().catch((error) => {
      // A later seek or track switch intentionally aborts the previous play().
      if (error.name === 'AbortError') return;
      if (stream && streamRef.current === stream && element.src === source) {
        stream.wantsPlayback = false;
        setIsPlaying(false);
        setBuffering(false);
      }
      console.warn('Could not play meeting audio:', error);
    });
  }, [audio]);

  const advanceStream = useCallback((stream: AudioStream) => {
    if (!stream.wantsPlayback) return;
    if (stream.index + 1 < stream.clips.length) {
      loadClip(stream, stream.index + 1);
      playMedia();
    } else if (stream.finished) {
      stream.wantsPlayback = false;
      setBuffering(false);
      setIsPlaying(false);
      const onComplete = stream.onComplete;
      stream.onComplete = undefined;
      onComplete?.();
    } else {
      setBuffering(true);
    }
  }, [loadClip, playMedia]);

  useEffect(() => {
    const element = audio();
    const onTime = () => setCurrentTime(getTime());
    const onMetadata = () => {
      if (!streamRef.current) setMediaDuration(Number.isFinite(element.duration) ? element.duration : 0);
    };
    const onPlay = () => { if (!element.paused) setIsPlaying(true); };
    const onPause = () => { if (!streamRef.current && element.paused) setIsPlaying(false); };
    const onEnded = () => {
      const stream = streamRef.current;
      if (stream) {
        if (element.ended) advanceStream(stream);
      } else {
        setIsPlaying(false);
      }
    };
    // play() only rejects with a generic NotSupportedError; the media error
    // says whether the file failed to load (403/404 from the asset protocol)
    // or to decode.
    const onError = () => console.warn('Meeting audio failed to load:', {
      code: element.error?.code,
      message: element.error?.message,
      src: element.currentSrc,
    });
    element.addEventListener('error', onError);
    element.addEventListener('timeupdate', onTime);
    element.addEventListener('seeked', onTime);
    element.addEventListener('loadedmetadata', onMetadata);
    element.addEventListener('durationchange', onMetadata);
    element.addEventListener('play', onPlay);
    element.addEventListener('pause', onPause);
    element.addEventListener('ended', onEnded);
    return () => {
      element.pause();
      element.removeEventListener('error', onError);
      element.removeEventListener('timeupdate', onTime);
      element.removeEventListener('seeked', onTime);
      element.removeEventListener('loadedmetadata', onMetadata);
      element.removeEventListener('durationchange', onMetadata);
      element.removeEventListener('play', onPlay);
      element.removeEventListener('pause', onPause);
      element.removeEventListener('ended', onEnded);
    };
  }, [advanceStream, audio, getTime]);

  // Our own playback is speech too; keep it from starting an automatic recording.
  useEffect(() => {
    void invoke('set_meeting_playback_active', { active: isPlaying })
      .catch((error) => console.warn('Could not report meeting playback:', error));
  }, [isPlaying]);

  const open = useCallback((next: PlaybackSession, resumePosition = true) => {
    const element = audio();
    const previous = sessionRef.current;
    if (previous) positionsRef.current.set(`${previous.meetingId}:${previous.track}`, getTime());
    streamRef.current = null;
    element.pause();
    if (next.source) {
      element.src = next.source;
    } else {
      element.removeAttribute('src');
      element.load();
    }
    element.playbackRate = preferencesRef.current.rate;
    element.volume = preferencesRef.current.volume;
    const resume = resumePosition ? positionsRef.current.get(`${next.meetingId}:${next.track}`) ?? 0 : 0;
    if (resume > 0) element.currentTime = resume;
    sessionRef.current = next;
    durationRef.current = next.fallbackDuration ?? 0;
    setSession(next);
    setStarted(false);
    setBuffering(false);
    setIsPlaying(false);
    setCurrentTime(resume);
    setMediaDuration(0);
  }, [audio, getTime]);

  const close = useCallback(() => {
    const element = audio();
    streamRef.current = null;
    element.pause();
    element.removeAttribute('src');
    element.load();
    sessionRef.current = null;
    durationRef.current = 0;
    setSession(null);
    setStarted(false);
    setBuffering(false);
    setIsPlaying(false);
    setCurrentTime(0);
    setMediaDuration(0);
  }, [audio]);

  const setTitle = useCallback((meetingId: string, title: string, track?: PlaybackTrack) => {
    setSession((current) => (
      current?.meetingId === meetingId && current.title !== title && (!track || current.track === track)
        ? { ...current, title }
        : current
    ));
  }, []);

  const duration = mediaDuration || session?.fallbackDuration || 0;
  durationRef.current = duration;

  const seek = useCallback((time: number) => {
    if (!sessionRef.current || !Number.isFinite(time)) return;
    const element = audio();
    const limit = durationRef.current;
    const position = Math.max(0, limit ? Math.min(limit, time) : time);
    const stream = streamRef.current;
    if (stream) {
      if (!stream.clips.length) return;
      const match = stream.clips.findIndex((clip) => position < clip.start + clip.duration);
      const index = match < 0 ? stream.clips.length - 1 : match;
      const offset = position - stream.clips[index].start;
      const changed = stream.index !== index;
      if (changed) loadClip(stream, index, offset);
      else element.currentTime = offset;
      setCurrentTime(position);
      if (position < stream.duration) {
        setBuffering(false);
        if (stream.wantsPlayback && (changed || element.paused)) playMedia();
      }
      return;
    }
    element.currentTime = position;
    setCurrentTime(element.currentTime);
  }, [audio, loadClip, playMedia]);

  const play = useCallback((time?: number) => {
    if (!sessionRef.current) return;
    if (time !== undefined) seek(time);
    setStarted(true);
    const stream = streamRef.current;
    if (stream) {
      stream.wantsPlayback = true;
      setIsPlaying(true);
      if (!stream.clips.length) {
        advanceStream(stream);
        return;
      }
      if (audio().ended) {
        if (!stream.finished || stream.onComplete || stream.index + 1 < stream.clips.length) {
          advanceStream(stream);
          return;
        }
        loadClip(stream, 0);
      }
    }
    playMedia();
  }, [advanceStream, audio, loadClip, playMedia, seek]);

  const playRecapBlocks = useCallback((recapId: string, blocks: RecapPlaybackBlock[], regenerateFirst: boolean) => {
    if (!blocks.length) return;
    setRecapAudioError(null);

    function startBlock(position: number) {
      const { index, title, text, savedAudio } = blocks[position];
      const regenerate = position === 0 && regenerateFirst;
      const recapBlock = { recapId, index, text, regenerate, cachedOnly: Boolean(savedAudio) };
      open({ meetingId: `recap-block:${recapId}:${index}`, track: 'summary', title, source: '', recapBlock }, false);
      const stream: AudioStream = {
        clips: [],
        index: 0,
        duration: 0,
        wantsPlayback: false,
        finished: false,
        onComplete: position + 1 < blocks.length ? () => startBlock(position + 1) : undefined,
      };
      streamRef.current = stream;
      play();

      function append(clip: PlaybackClip) {
        stream.clips.push({ ...clip, start: stream.duration });
        stream.duration += clip.duration;
        durationRef.current = stream.duration;
        setMediaDuration(stream.duration);
        if (stream.clips.length === 1) {
          loadClip(stream, 0);
          if (stream.wantsPlayback) playMedia();
        } else if (audio().ended) {
          advanceStream(stream);
        }
      }

      function finish() {
        stream.finished = true;
        if (!stream.clips.length || audio().ended) advanceStream(stream);
      }

      if (savedAudio) {
        append({ source: `${convertFileSrc(savedAudio.path)}?v=${Date.now()}`, duration: savedAudio.duration });
        finish();
        return;
      }

      const version = Date.now();
      const onAudio = new Channel<BlockAudioEvent>();
      onAudio.onmessage = ({ kind, audio: clip }) => {
        if (kind === 'ready') setLastReadyRecapBlock({ recapId, text });
        if (streamRef.current !== stream) return;
        if (kind === 'chunk' || !stream.clips.length) {
          append({ source: `${convertFileSrc(clip.path)}?v=${version}`, duration: clip.duration });
        }
        if (kind === 'ready') finish();
      };
      void invoke('tts_recap_block_audio', { text, regenerate, onAudio }).catch((error) => {
        if (streamRef.current !== stream) return;
        stream.onComplete = undefined;
        setRecapAudioError({ recapId, message: String(error) });
        finish();
      });
    }

    startBlock(0);
  }, [advanceStream, audio, loadClip, open, play, playMedia]);

  const pause = useCallback(() => {
    const stream = streamRef.current;
    if (stream) {
      stream.wantsPlayback = false;
      setBuffering(false);
      setIsPlaying(false);
    }
    audio().pause();
  }, [audio]);

  const toggle = useCallback(() => {
    const playing = streamRef.current?.wantsPlayback ?? !audio().paused;
    if (playing) pause();
    else play();
  }, [audio, pause, play]);

  const skip = useCallback((seconds: number) => seek(getTime() + seconds), [getTime, seek]);

  const setRate = useCallback((next: number) => {
    audio().playbackRate = next;
    preferencesRef.current.rate = next;
    setRateState(next);
  }, [audio]);

  const setVolume = useCallback((next: number) => {
    const value = Math.max(0, Math.min(1, next));
    audio().volume = value;
    preferencesRef.current.volume = value;
    setVolumeState(value);
  }, [audio]);

  const value = useMemo<PlayerValue>(() => ({
    session,
    started,
    visiblePage,
    setVisiblePage,
    open,
    playRecapBlocks,
    lastReadyRecapBlock,
    recapAudioError,
    buffering,
    setTitle,
    close,
    isAvailable: Boolean(session),
    isPlaying,
    currentTime,
    duration,
    rate,
    volume,
    play,
    pause,
    toggle,
    seek,
    skip,
    setRate,
    setVolume,
    getTime,
  }), [session, started, visiblePage, open, playRecapBlocks, lastReadyRecapBlock, recapAudioError, buffering, setTitle, close, isPlaying, currentTime, duration, rate, volume, play, pause, toggle, seek, skip, setRate, setVolume, getTime]);

  return <PlayerContext.Provider value={value}>{children}</PlayerContext.Provider>;
}

const ScopeContext = createContext<PlaybackControls | null>(null);

/** The recording as seen by the open meeting page; null outside a meeting page. */
export function useMeetingPlayback(): PlaybackControls | null {
  return useContext(ScopeContext);
}

/**
 * One track of one meeting as seen by its page. While something else is
 * loaded in the app-wide player the track shows as stopped, and playing or
 * seeking it switches the player over (resuming where the track was left).
 */
export function useTrackPlayback({
  meetingId,
  track,
  title,
  source,
  fallbackDuration,
}: {
  meetingId: string;
  track: PlaybackTrack;
  title: string;
  /** Webview URL of the audio; null while there is none. */
  source: string | null;
  /** Shown before the audio's own metadata has loaded. */
  fallbackDuration?: number;
}): PlaybackControls | null {
  const player = useMeetingPlayer();
  const owns = Boolean(player?.session && player.session.meetingId === meetingId && player.session.track === track);

  // A new file under a loaded track (a summary read again): load it.
  const openPlayer = player?.open;
  const loadedSource = owns ? player?.session?.source : undefined;
  useEffect(() => {
    if (loadedSource && source && loadedSource !== source) {
      openPlayer?.({ meetingId, track, title, source, fallbackDuration });
    }
  }, [loadedSource, source, openPlayer, meetingId, track, title, fallbackDuration]);

  return useMemo<PlaybackControls | null>(() => {
    if (!player) return null;
    if (owns) return player;
    // Something else is loaded: act on this track only once asked to.
    const take = () => {
      if (source) player.open({ meetingId, track, title, source, fallbackDuration });
    };
    return {
      isAvailable: Boolean(source),
      isPlaying: false,
      currentTime: 0,
      duration: fallbackDuration ?? 0,
      rate: player.rate,
      volume: player.volume,
      play: (time) => {
        take();
        player.play(time);
      },
      pause: () => undefined,
      toggle: () => {
        take();
        player.play();
      },
      seek: (time) => {
        take();
        player.seek(time);
      },
      skip: (seconds) => {
        take();
        player.skip(seconds);
      },
      setRate: player.setRate,
      setVolume: player.setVolume,
      getTime: () => 0,
    };
  }, [player, owns, source, meetingId, track, title, fallbackDuration]);
}

/**
 * The app-wide player from the point of view of one meeting page: provides
 * the meeting's recording to `useMeetingPlayback`. An idle player is taken
 * over right away, so the bar shows the real length and seeking works before
 * the first play.
 */
export function MeetingPlaybackProvider({
  meetingId,
  title,
  fallbackDuration,
  spaceToggle = true,
  children,
}: {
  meetingId: string;
  title: string;
  /** Shown before the recording's own metadata has loaded. */
  fallbackDuration?: number;
  /** Space plays and pauses the recording; off when the page's player decides what Space drives. */
  spaceToggle?: boolean;
  children: ReactNode;
}) {
  const player = useMeetingPlayer();
  const [source, setSource] = useState<string | null>(null);

  // The command also grants the webview read access to the recording, so it
  // must resolve before anything plays.
  useEffect(() => {
    let cancelled = false;
    setSource(null);
    void invoke<string | null>('get_meeting_audio_path', { meetingId })
      .then((path) => {
        if (!cancelled && path) setSource(convertFileSrc(path));
      })
      .catch((error) => {
        // Not fatal: the transcript is still readable, just not playable.
        console.warn('No playable recording for this meeting:', error);
      });
    return () => {
      cancelled = true;
    };
  }, [meetingId]);

  const setVisiblePage = player?.setVisiblePage;
  useEffect(() => {
    setVisiblePage?.({ kind: 'meeting', id: meetingId });
    return () => setVisiblePage?.(null);
  }, [meetingId, setVisiblePage]);

  const owns = Boolean(player?.session && player.session.meetingId === meetingId && player.session.track === 'recording');
  const openPlayer = player?.open;
  const idle = !player?.session || !player.started;
  useEffect(() => {
    if (source && idle && !owns) openPlayer?.({ meetingId, track: 'recording', title, source, fallbackDuration });
  }, [source, idle, owns, openPlayer, meetingId, title, fallbackDuration]);

  const setTitle = player?.setTitle;
  useEffect(() => {
    setTitle?.(meetingId, title, 'recording');
  }, [setTitle, meetingId, title]);

  const value = useTrackPlayback({ meetingId, track: 'recording', title, source, fallbackDuration });

  useSpaceToggle(spaceToggle && Boolean(value?.isAvailable), value?.toggle);

  return <ScopeContext.Provider value={value}>{children}</ScopeContext.Provider>;
}

/** Space plays and pauses unless it is typing or pressing a control. */
export function useSpaceToggle(enabled: boolean, toggle: (() => void) | undefined) {
  const toggleRef = useRef(toggle);
  toggleRef.current = toggle;
  useEffect(() => {
    if (!enabled) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.code !== 'Space' || event.repeat || event.ctrlKey || event.metaKey || event.altKey) return;
      const target = event.target as HTMLElement | null;
      if (target?.closest('input, textarea, select, button, a, [contenteditable=""], [contenteditable="true"], [role="menuitem"], [role="slider"]')) return;
      event.preventDefault();
      toggleRef.current?.();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [enabled]);
}

/** Recording-relative time: MM:SS, or H:MM:SS past an hour. */
export function formatPlaybackTime(seconds: number): string {
  const total = Math.max(0, Math.floor(Number.isFinite(seconds) ? seconds : 0));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const secs = String(total % 60).padStart(2, '0');
  return hours ? `${hours}:${String(minutes).padStart(2, '0')}:${secs}` : `${String(minutes).padStart(2, '0')}:${secs}`;
}
