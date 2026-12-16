'use client';

import { useCallback, useRef, useReducer, startTransition, useEffect, useState, memo } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { useAutoScroll } from "@/hooks/useAutoScroll";
import { useTranscriptStreaming } from "@/hooks/useTranscriptStreaming";
import { ConfidenceIndicator } from "./ConfidenceIndicator";
import { Tooltip, TooltipContent, TooltipTrigger } from "./ui/tooltip";
import { motion } from "framer-motion";
import { TranscriptSegmentData } from "@/types";
import { Play, Square } from "lucide-react";
import { usePhrasePlayback } from "@/hooks/usePhrasePlayback";
import { SpeakerName } from "@/components/MeetingDetails/SpeakerName";
import { useI18n } from "@/lib/i18n";

export interface VirtualizedTranscriptViewProps {
    /** Transcript segments to display */
    segments: TranscriptSegmentData[];
    /** Whether recording is in progress */
    isRecording?: boolean;
    /** Whether recording is paused */
    isPaused?: boolean;
    /** Whether processing/finalizing transcription */
    isProcessing?: boolean;
    /** Whether stopping */
    isStopping?: boolean;
    /** Enable streaming effect for latest segment */
    enableStreaming?: boolean;
    /** Show confidence indicators */
    showConfidence?: boolean;
    /** Completely disable auto-scroll behavior (for meeting details page) */
    disableAutoScroll?: boolean;
    /** Meeting whose recording backs the per-phrase play buttons. Omit to hide them. */
    meetingId?: string;

    hasMore?: boolean;
    isLoadingMore?: boolean;
    isLoadingPrevious?: boolean;
    hasPrevious?: boolean;
    totalCount?: number;
    loadedCount?: number;
    onLoadMore?: () => void;
    onLoadPrevious?: () => void;
    scrollTarget?: { id: string; request: number } | null;
    /** Transcript search query to highlight in every line. */
    highlightQuery?: string;
}

const VIRTUALIZATION_THRESHOLD = 10;

function formatRecordingTime(seconds: number | undefined): string {
    if (seconds === undefined) return '--:--';

    const totalSeconds = Math.floor(seconds);
    const hours = Math.floor(totalSeconds / 3600);
    const minutes = Math.floor((totalSeconds % 3600) / 60);
    const secs = totalSeconds % 60;
    const clock = `${minutes.toString().padStart(2, '0')}:${secs.toString().padStart(2, '0')}`;
    return hours > 0 ? `${hours}:${clock}` : clock;
}

/** `text` with every case-insensitive occurrence of `query` wrapped in <mark>. */
function highlightMatches(text: string, query: string | undefined): React.ReactNode {
    const needle = query?.trim().toLowerCase();
    if (!needle) return text;
    const haystack = text.toLowerCase();
    if (haystack.length !== text.length) return text;
    const parts: React.ReactNode[] = [];
    let from = 0;
    for (let at = haystack.indexOf(needle); at >= 0; at = haystack.indexOf(needle, at + needle.length)) {
        if (at > from) parts.push(text.slice(from, at));
        parts.push(<mark key={at} className="rounded-sm bg-yellow-200 px-0.5 text-inherit">{text.slice(at, at + needle.length)}</mark>);
        from = at + needle.length;
    }
    if (from === 0) return text;
    parts.push(text.slice(from));
    return parts;
}

function cleanStopWords(text: string): string {
    const stopWords = ['uh', 'um', 'er', 'ah', 'hmm', 'hm', 'eh', 'oh'];

    let cleanedText = text;
    stopWords.forEach(word => {
        const pattern = new RegExp(`\\b${word}\\b[,\\s]*`, 'gi');
        cleanedText = cleanedText.replace(pattern, ' ');
    });

    return cleanedText.replace(/\s+/g, ' ').trim();
}

const TranscriptSegment = memo(function TranscriptSegment({
    id,
    timestamp,
    endTime,
    text,
    confidence,
    speaker,
    isHighlighted,
    isStreaming,
    showConfidence,
    showSpeaker,
    tightBelow,
    canPlay,
    isPlaying,
    onTogglePlay,
    highlightQuery,
}: {
    id: string;
    timestamp: number;
    endTime?: number;
    text: string;
    confidence?: number;
    speaker?: string;
    isHighlighted?: boolean;
    isStreaming: boolean;
    showConfidence: boolean;
    showSpeaker: boolean;
    /** The next line is the same speaker continuing, so sit closer to it. */
    tightBelow: boolean;
    canPlay: boolean;
    isPlaying: boolean;
    onTogglePlay: (id: string, start: number, end?: number) => void;
    /** Transcript search query to highlight in the text. */
    highlightQuery?: string;
}) {
    const { t } = useI18n();
    const displayText = cleanStopWords(text) || (text.trim() === '' ? `[${t('Silence')}]` : text);

    return (
        <div id={`segment-${id}`} className={`${tightBelow ? 'mb-1' : 'mb-3'} rounded-md ${isHighlighted ? 'bg-indigo-50 ring-2 ring-indigo-400 ring-offset-2' : ''}`}>
            {speaker && showSpeaker && (
                <div className={`mb-1 ${canPlay ? 'pl-[84px]' : 'pl-16'}`}>
                    <SpeakerName speaker={speaker} />
                </div>
            )}
            <div className="flex items-start gap-2">
                {canPlay && (
                    <button
                        type="button"
                        onClick={() => onTogglePlay(id, timestamp, endTime)}
                        className="mt-1 flex-shrink-0 leading-none text-slate-400 transition-colors hover:text-indigo-600 focus:outline-none focus:ring-1 focus:ring-indigo-500 focus:ring-offset-1 rounded-sm"
                        aria-label={isPlaying ? t('Stop playback') : t('Play this phrase')}
                        title={isPlaying ? t('Stop') : t('Play this phrase')}
                    >
                        {isPlaying ? <Square className="h-3 w-3 fill-current" /> : <Play className="h-3 w-3" />}
                    </button>
                )}
                <Tooltip>
                    <TooltipTrigger asChild>
                        <button
                            type="button"
                            disabled={!canPlay}
                            onClick={() => onTogglePlay(id, timestamp, endTime)}
                            aria-label={canPlay ? t('Play from {time}', { time: formatRecordingTime(timestamp) }) : undefined}
                            className={`mt-1 w-14 flex-shrink-0 rounded-sm text-left font-mono text-xs tabular-nums transition-colors enabled:cursor-pointer enabled:hover:text-indigo-600 focus:outline-none focus-visible:ring-1 focus-visible:ring-indigo-500 disabled:cursor-default ${isPlaying ? 'text-indigo-600 font-medium' : 'text-slate-400'}`}
                        >
                            {formatRecordingTime(timestamp)}
                        </button>
                    </TooltipTrigger>
                    <TooltipContent>
                        {confidence !== undefined && showConfidence && (
                            <ConfidenceIndicator confidence={confidence} showIndicator={showConfidence} />
                        )}
                    </TooltipContent>
                </Tooltip>
                <div className="min-w-0 flex-1">
                    {isStreaming ? (
                        <div className="bg-slate-100 border border-slate-200 rounded-lg px-3 py-2">
                            <p className="text-base text-slate-800 leading-relaxed">{displayText}</p>
                        </div>
                    ) : (
                        <p className="text-base text-slate-800 leading-relaxed">{highlightMatches(displayText, highlightQuery)}</p>
                    )}
                </div>
            </div>
        </div>
    );
});

export const VirtualizedTranscriptView: React.FC<VirtualizedTranscriptViewProps> = ({
    segments,
    isRecording = false,
    isPaused = false,
    isProcessing = false,
    isStopping = false,
    enableStreaming = false,
    showConfidence = true,
    disableAutoScroll = false,
    meetingId,
    hasMore = false,
    isLoadingMore = false,
    isLoadingPrevious = false,
    hasPrevious = false,
    totalCount = 0,
    loadedCount = 0,
    onLoadMore,
    onLoadPrevious,
    scrollTarget,
    highlightQuery,
}) => {
    const playback = usePhrasePlayback(meetingId);
    const { t } = useI18n();

    const scrollRef = useRef<HTMLDivElement>(null);
    const contentRef = useRef<HTMLDivElement>(null);
    const lastAppliedJumpRef = useRef<string | null>(null);
    const loadMoreTriggerRef = useRef<HTMLDivElement>(null);

    const [, rerender] = useReducer((x: number) => x + 1, 0);

    const virtualizer = useVirtualizer({
        count: segments.length,
        getScrollElement: () => scrollRef.current,
        estimateSize: () => 60,
        overscan: 10,
        onChange: () => {
            startTransition(() => {
                rerender();
            });
        },
    });

    useAutoScroll({
        scrollRef,
        contentRef,
        segments,
        isRecording,
        isPaused,
        virtualizer,
        virtualizationThreshold: VIRTUALIZATION_THRESHOLD,
        disableAutoScroll,
    });

    useEffect(() => {
        if (!scrollTarget || !scrollRef.current) return;
        const jumpKey = `${scrollTarget.request}:${scrollTarget.id}`;
        if (lastAppliedJumpRef.current === jumpKey) return;
        const index = segments.findIndex((segment) => segment.id === scrollTarget.id);
        if (index < 0) return;
        lastAppliedJumpRef.current = jumpKey;
        if (segments.length >= VIRTUALIZATION_THRESHOLD) {
            virtualizer.scrollToIndex(index, { align: 'center' });
        } else {
            document.getElementById(`segment-${scrollTarget.id}`)?.scrollIntoView({ block: 'center' });
        }
    }, [scrollTarget, segments, virtualizer]);

    const { streamingSegmentId, getDisplayText } = useTranscriptStreaming(
        segments,
        isRecording,
        enableStreaming
    );

    useEffect(() => {
        if (!onLoadMore || !hasMore || isLoadingMore || isRecording || segments.length === 0) {
            return;
        }

        const triggerElement = loadMoreTriggerRef.current;
        if (!triggerElement) return;

        const observer = new IntersectionObserver(
            (entries) => {
                if (entries[0].isIntersecting && hasMore && !isLoadingMore) {
                    onLoadMore();
                }
            },
            {
                root: null,
                rootMargin: '100px',
                threshold: 0,
            }
        );

        observer.observe(triggerElement);

        return () => observer.disconnect();
    }, [hasMore, isLoadingMore, onLoadMore, isRecording, segments.length]);

    useEffect(() => {
        if (!onLoadMore || !hasMore || isLoadingMore || isRecording) return;

        const scrollElement = scrollRef.current;
        if (!scrollElement) return;

        let ticking = false;

        const handleScroll = () => {
            if (ticking || isLoadingMore || !hasMore) return;

            ticking = true;
            requestAnimationFrame(() => {
                const { scrollTop, scrollHeight, clientHeight } = scrollElement;
                const scrollBottom = scrollHeight - scrollTop - clientHeight;

                if (scrollBottom < 200 && hasMore && !isLoadingMore) {
                    onLoadMore();
                }
                ticking = false;
            });
        };

        scrollElement.addEventListener('scroll', handleScroll, { passive: true });
        return () => scrollElement.removeEventListener('scroll', handleScroll);
    }, [onLoadMore, hasMore, isLoadingMore, isRecording]);

    const useVirtualization = segments.length >= VIRTUALIZATION_THRESHOLD;

    return (
        <div ref={scrollRef} className="h-full overflow-y-auto px-4 py-2">
            {hasPrevious && !isRecording && (
                <button
                    type="button"
                    className="mb-2 shrink-0 self-center rounded px-3 py-1 text-sm text-indigo-600 hover:bg-indigo-50 disabled:text-slate-400"
                    disabled={isLoadingPrevious}
                    onClick={onLoadPrevious}
                >
                    {isLoadingPrevious ? t('Loading earlier…') : t('Load earlier transcript')}
                </button>
            )}
            <div ref={contentRef} className={`shrink-0 ${isRecording ? 'pt-2' : ''}`}>
            {segments.length === 0 ? (
                <motion.div
                    initial={{ opacity: 0 }}
                    animate={{ opacity: 1 }}
                    className="text-center text-slate-500 mt-8"
                >
                    {isRecording ? (
                        <>
                            <div className="flex items-center justify-center mb-3">
                                <div className={`w-3 h-3 rounded-full ${isPaused ? 'bg-orange-500' : 'bg-indigo-500 animate-pulse'}`}></div>
                            </div>
                            <p className="text-sm text-slate-600">
                                {isPaused ? t('Recording paused') : t('Listening for speech...')}
                            </p>
                            <p className="text-xs mt-1 text-slate-400">
                                {isPaused ? t('Click resume to continue recording') : t('Speak to see live transcription')}
                            </p>
                        </>
                    ) : (
                        <>
                            <p className="text-lg font-semibold">{t('Welcome to Ru-Meet!')}</p>
                            <p className="text-xs mt-1">{t('Start recording to see live transcription')}</p>
                        </>
                    )}
                </motion.div>
            ) : useVirtualization ? (
                <>
                    <div
                        style={{
                            height: virtualizer.getTotalSize(),
                            width: "100%",
                            position: "relative",
                        }}
                    >
                        {virtualizer.getVirtualItems().map((virtualRow) => {
                            const segment = segments[virtualRow.index];
                            const isStreaming = streamingSegmentId === segment.id;
                            const startsTurn = segments[virtualRow.index - 1]?.speaker !== segment.speaker;
                            const continuesBelow = segments[virtualRow.index + 1]?.speaker === segment.speaker;

                            return (
                                <div
                                    key={segment.id}
                                    data-index={virtualRow.index}
                                    ref={virtualizer.measureElement}
                                    style={{
                                        position: "absolute",
                                        top: 0,
                                        left: 0,
                                        width: "100%",
                                        transform: `translateY(${virtualRow.start}px)`,
                                    }}
                                >
                                    <TranscriptSegment
                                        id={segment.id}
                                        timestamp={segment.timestamp}
                                        endTime={segment.endTime}
                                        text={getDisplayText(segment)}
                                        confidence={segment.confidence}
                                        speaker={segment.speaker}
                                        isHighlighted={scrollTarget?.id === segment.id}
                                        isStreaming={isStreaming}
                                        showConfidence={showConfidence}
                                        showSpeaker={startsTurn}
                                        tightBelow={continuesBelow}
                                        canPlay={playback.isAvailable}
                                        isPlaying={playback.playingId === segment.id}
                                        onTogglePlay={playback.toggle}
                                        highlightQuery={highlightQuery}
                                    />
                                </div>
                            );
                        })}
                    </div>

                    {(hasMore || isLoadingMore) && !isRecording && segments.length > 0 && (
                        <div ref={loadMoreTriggerRef} className="flex justify-center items-center py-4 mt-2">
                            {isLoadingMore ? (
                                <div className="flex items-center gap-2 text-slate-500">
                                    <div className="w-4 h-4 border-2 border-slate-300 border-t-slate-600 rounded-full animate-spin" />
                                    <span className="text-sm">{t('Loading more...')}</span>
                                </div>
                            ) : hasMore && totalCount > 0 ? (
                                <span className="text-sm text-slate-400">
                                    Showing {loadedCount} of {totalCount} segments
                                </span>
                            ) : null}
                        </div>
                    )}

                    {!isStopping && isRecording && !isPaused && !isProcessing && segments.length > 0 && (
                        <motion.div
                            initial={{ opacity: 0 }}
                            animate={{ opacity: 1 }}
                            exit={{ opacity: 0 }}
                            className="flex items-center gap-2 mt-4 text-slate-500"
                        >
                            <div className="w-2 h-2 bg-indigo-500 rounded-full animate-pulse"></div>
                            <span className="text-sm">{t('Listening...')}</span>
                        </motion.div>
                    )}
                </>
            ) : (
                <>
                    <div className="space-y-1">
                        {segments.map((segment, segmentIndex) => {
                            const isStreaming = streamingSegmentId === segment.id;

                            return (
                                <motion.div
                                    key={segment.id}
                                    initial={{ opacity: 0, y: 5 }}
                                    animate={{ opacity: 1, y: 0 }}
                                    transition={{ duration: 0.15 }}
                                >
                                    <TranscriptSegment
                                        id={segment.id}
                                        timestamp={segment.timestamp}
                                        endTime={segment.endTime}
                                        text={getDisplayText(segment)}
                                        confidence={segment.confidence}
                                        speaker={segment.speaker}
                                        isHighlighted={scrollTarget?.id === segment.id}
                                        isStreaming={isStreaming}
                                        showConfidence={showConfidence}
                                        showSpeaker={segments[segmentIndex - 1]?.speaker !== segment.speaker}
                                        tightBelow={segments[segmentIndex + 1]?.speaker === segment.speaker}
                                        canPlay={playback.isAvailable}
                                        isPlaying={playback.playingId === segment.id}
                                        onTogglePlay={playback.toggle}
                                        highlightQuery={highlightQuery}
                                    />
                                </motion.div>
                            );
                        })}
                    </div>

                    {(hasMore || isLoadingMore) && !isRecording && segments.length > 0 && (
                        <div ref={loadMoreTriggerRef} className="flex justify-center items-center py-4 mt-2">
                            {isLoadingMore ? (
                                <div className="flex items-center gap-2 text-slate-500">
                                    <div className="w-4 h-4 border-2 border-slate-300 border-t-slate-600 rounded-full animate-spin" />
                                    <span className="text-sm">{t('Loading more...')}</span>
                                </div>
                            ) : hasMore && totalCount > 0 ? (
                                <span className="text-sm text-slate-400">
                                    Showing {loadedCount} of {totalCount} segments
                                </span>
                            ) : null}
                        </div>
                    )}

                    {!isStopping && isRecording && !isPaused && !isProcessing && segments.length > 0 && (
                        <motion.div
                            initial={{ opacity: 0 }}
                            animate={{ opacity: 1 }}
                            exit={{ opacity: 0 }}
                            className="flex items-center gap-2 mt-4 text-slate-500"
                        >
                            <div className="w-2 h-2 bg-indigo-500 rounded-full animate-pulse"></div>
                            <span className="text-sm">{t('Listening...')}</span>
                        </motion.div>
                    )}
                </>
            )}
            </div>
        </div>
    );
};
