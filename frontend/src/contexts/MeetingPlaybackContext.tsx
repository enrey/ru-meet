'use client';

import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { Channel, convertFileSrc, invoke } from '@tauri-apps/api/core';
import { getRecapSpeechOptions } from '@/lib/recap-speech-options';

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

/** A word of a recap block's speech and when it is heard, in seconds into the block. */
export interface SpokenWord {
  text: string;
  start: number;
  end: number;
}

interface AudioFile {
  path: string;
  duration: number;
  /** Estimated by the backend; missing for audio saved without them. */
  words?: SpokenWord[];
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
  recapBlock?: {
    recapId: string;
    /** The voiceover of the recap the block is of. */
    voiceoverId?: string;
    index: number;
    text: string;
    regenerate: boolean;
    cachedOnly: boolean;
    /** There is a block before or after it in the queue, to skip to. */
    hasPrevious: boolean;
    hasNext: boolean;
  };
}

interface RecapPlaybackBlock {
  index: number;
  title: string;
  text: string;
  savedAudio?: AudioFile;
}

type BlockAudioEvent =
  | { kind: 'loading' }
  | { kind: 'chunk' | 'ready'; audio: AudioFile };

type BlockFeedEvent = BlockAudioEvent | { kind: 'error'; message: string };

/** A block's audio as it is voiced, kept until the player reaches the block. */
interface BlockFeed {
  events: BlockFeedEvent[];
  done: boolean;
  failed: boolean;
  /** The block playing, fed every event from now on. */
  listener: ((event: BlockFeedEvent) => void) | null;
}

/** Ids of the voicing queues, rising even across page reloads. */
let lastQueueId = 0;
function nextQueueId() {
  lastQueueId = Math.max(Date.now(), lastQueueId + 1);
  return lastQueueId;
}

interface PlaybackClip {
  source: string;
  duration: number;
}

interface AudioStream {
  clips: (PlaybackClip & { start: number })[];
  /** The words of every clip so far, on the stream's time. */
  words: SpokenWord[];
  index: number;
  duration: number;
  wantsPlayback: boolean;
  finished: boolean;
  onComplete?: () => void;
}

interface PlaybackPage {
  /** On a recap's page: the voiceover it shows, whose blocks play in its own player. */
  voiceoverId?: string;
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
  /** Play `blocks` one after another from `startAt`, voicing each the player reaches. */
  playRecapBlocks: (recapId: string, blocks: RecapPlaybackBlock[], regenerateFirst: boolean, startAt?: number, voiceoverId?: string) => void;
  /** Go to the block `step` places away in the queue playing. */
  skipRecapBlock: (step: number) => void;
  lastReadyRecapBlock: { recapId: string; voiceoverId?: string; text: string } | null;
  recapAudioError: { recapId: string; voiceoverId?: string; message: string } | null;
  buffering: boolean;
  /** The speech model is loading before the first sentence of the block. */
  loadingModel: boolean;
  setTitle: (meetingId: string, title: string, track?: PlaybackTrack) => void;
  /** Stop and unload. */
  close: () => void;
  /** The words of the recap block playing, as far as it is voiced; read every frame. */
  getSpokenWords: () => SpokenWord[];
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
  /** The recap blocks queue playing; voicing ahead stops once it is replaced. */
  const queueRef = useRef<number | null>(null);
  const skipBlockRef = useRef<((step: number) => void) | null>(null);
  const durationRef = useRef(0);
  const positionsRef = useRef(new Map<string, number>());
  const preferencesRef = useRef({ rate: 1, volume: 1 });
  const [session, setSession] = useState<PlaybackSession | null>(null);
  const [started, setStarted] = useState(false);
  const [visiblePage, setVisiblePage] = useState<PlaybackPage | null>(null);
  const [isPlaying, setIsPlaying] = useState(false);
  const [buffering, setBuffering] = useState(false);
  const [loadingModel, setLoadingModel] = useState(false);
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

  /** Stop voicing the blocks of the queue left. */
  const leaveQueue = useCallback(() => {
    const queue = queueRef.current;
    if (queue === null) return;
    queueRef.current = null;
    skipBlockRef.current = null;
    void invoke('tts_recap_stop', { queue }).catch((error) => console.warn('Could not stop voicing the recap:', error));
  }, []);

  /** Another track takes the player from the recap blocks. */
  const openTrack = useCallback((next: PlaybackSession) => {
    leaveQueue();
    open(next);
  }, [leaveQueue, open]);

  const close = useCallback(() => {
    leaveQueue();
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
    setLoadingModel(false);
    setIsPlaying(false);
    setCurrentTime(0);
    setMediaDuration(0);
  }, [audio, leaveQueue]);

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

  const playRecapBlocks = useCallback((
    recapId: string,
    blocks: RecapPlaybackBlock[],
    regenerateFirst: boolean,
    startAt = 0,
    voiceoverId?: string,
    voiced: (BlockFeed | undefined)[] = [],
  ) => {
    if (startAt < 0 || startAt >= blocks.length) return;
    setRecapAudioError(null);
    // A new queue id stops the blocks the last queue was voicing ahead.
    const queue = nextQueueId();
    queueRef.current = queue;
    // The blocks voiced in full are kept; the rest are voiced anew, from their saved sentences.
    const feeds: (BlockFeed | undefined)[] = voiced.map((feed) => (
      feed?.done && !feed.failed ? { ...feed, listener: null } : undefined
    ));
    let playingPosition = startAt;

    /** Voice one block, sentence by sentence, into its feed. */
    function voice(position: number) {
      const { text, savedAudio } = blocks[position];
      const feed: BlockFeed = { events: [], done: false, failed: false, listener: null };
      feeds[position] = feed;
      const emit = (event: BlockFeedEvent) => {
        feed.events.push(event);
        feed.listener?.(event);
      };
      const end = (failed: boolean) => {
        feed.done = true;
        feed.failed = failed;
        voiceAhead();
      };
      if (savedAudio) {
        emit({ kind: 'ready', audio: { ...savedAudio, path: `${convertFileSrc(savedAudio.path)}?v=${Date.now()}` } });
        end(false);
        return;
      }
      const version = Date.now();
      const onAudio = new Channel<BlockAudioEvent>();
      onAudio.onmessage = (event) => {
        if (event.kind === 'ready') setLastReadyRecapBlock({ recapId, voiceoverId, text });
        emit(event.kind === 'loading' ? event : { ...event, audio: { ...event.audio, path: `${convertFileSrc(event.audio.path)}?v=${version}` } });
        if (event.kind === 'ready') end(false);
      };
      const regenerate = position === startAt && regenerateFirst;
      void invoke('tts_recap_block_audio', { text, regenerate, options: getRecapSpeechOptions(), queue, onAudio }).catch((error) => {
        if (feed.done) return;
        emit({ kind: 'error', message: String(error) });
        end(true);
      });
    }

    /**
     * The blocks are one text: while one plays, the next is voiced, so it
     * starts without a pause. One block ahead, one block at a time.
     */
    function voiceAhead() {
      if (queueRef.current !== queue) return;
      for (let position = playingPosition; position < blocks.length && position <= playingPosition + 1; position += 1) {
        const feed = feeds[position];
        if (!feed) {
          voice(position);
          return;
        }
        if (!feed.done || feed.failed) return;
      }
    }

    function startBlock(position: number) {
      if (queueRef.current !== queue) return;
      playingPosition = position;
      setLoadingModel(false);
      const { index, title, text, savedAudio } = blocks[position];
      const regenerate = position === startAt && regenerateFirst;
      const recapBlock = {
        recapId, voiceoverId, index, text, regenerate, cachedOnly: Boolean(savedAudio),
        hasPrevious: position > 0, hasNext: position + 1 < blocks.length,
      };
      open({ meetingId: `recap-block:${voiceoverId ?? recapId}:${index}`, track: 'summary', title, source: '', recapBlock }, false);
      const stream: AudioStream = {
        clips: [],
        words: [],
        index: 0,
        duration: 0,
        wantsPlayback: false,
        finished: false,
        onComplete: position + 1 < blocks.length ? () => startBlock(position + 1) : undefined,
      };
      streamRef.current = stream;
      play();

      function append(clip: PlaybackClip, words: SpokenWord[] = []) {
        for (const word of words) {
          stream.words.push({ text: word.text, start: word.start + stream.duration, end: word.end + stream.duration });
        }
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

      function receive(event: BlockFeedEvent) {
        if (streamRef.current !== stream) return;
        if (event.kind === 'loading') {
          setLoadingModel(true);
          return;
        }
        setLoadingModel(false);
        if (event.kind === 'error') {
          stream.onComplete = undefined;
          setRecapAudioError({ recapId, voiceoverId, message: event.message });
          finish();
          return;
        }
        // The packed block replaces nothing already streamed sentence by sentence.
        if (event.kind === 'chunk' || !stream.clips.length) {
          append({ source: event.audio.path, duration: event.audio.duration }, event.audio.words);
        }
        if (event.kind === 'ready') finish();
      }

      voiceAhead();
      const feed = feeds[position];
      if (!feed) return;
      // A block voiced before plays from its packed file alone.
      const ready = feed.done && feed.events.find((event) => event.kind === 'ready');
      for (const event of ready ? [ready] : feed.events) receive(event);
      feed.listener = receive;
    }

    skipBlockRef.current = (step) => {
      const target = playingPosition + step;
      if (target >= 0 && target < blocks.length) playRecapBlocksRef.current(recapId, blocks, false, target, voiceoverId, feeds);
    };
    startBlock(startAt);
  }, [advanceStream, audio, loadClip, open, play, playMedia]);
  const playRecapBlocksRef = useRef(playRecapBlocks);
  playRecapBlocksRef.current = playRecapBlocks;

  const skipRecapBlock = useCallback((step: number) => skipBlockRef.current?.(step), []);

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
  const getSpokenWords = useCallback(() => streamRef.current?.words ?? [], []);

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
    open: openTrack,
    playRecapBlocks,
    skipRecapBlock,
    lastReadyRecapBlock,
    recapAudioError,
    buffering,
    loadingModel,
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
    getSpokenWords,
  }), [getSpokenWords, session, started, visiblePage, openTrack, playRecapBlocks, skipRecapBlock, lastReadyRecapBlock, recapAudioError, buffering, loadingModel, setTitle, close, isPlaying, currentTime, duration, rate, volume, play, pause, toggle, seek, skip, setRate, setVolume, getTime]);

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
