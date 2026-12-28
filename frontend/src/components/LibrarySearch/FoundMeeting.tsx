import { memo, useMemo, useState } from 'react';
import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { FileText } from 'lucide-react';
import type { FoundLineDto } from '@/bindings/FoundLineDto';
import type { FoundMeetingDto } from '@/bindings/FoundMeetingDto';
import type { MeetingListItem } from '@/components/Sidebar/SidebarProvider';
import { formatPlaybackTime, useMeetingPlayer } from '@/contexts/MeetingPlaybackContext';
import { SPEAKER_COLORS } from '@/contexts/MeetingSpeakersContext';
import { highlightWords } from '@/lib/highlight-words';
import { useI18n } from '@/lib/i18n';
import { stripMarks, tellingLines } from '@/lib/search-timeline';
import { speakerDisplayName } from '@/lib/speaker-label';

const SHOWN_LINES = 2;
const MORE_LINES = 50;
const PLAY_LEAD_SECONDS = 1;

export const FoundMeeting = memo(function FoundMeeting({ meeting, found, words, folder, date, selected, onOpen }: {
  meeting: MeetingListItem;
  found: FoundMeetingDto;
  words: ReadonlySet<string>;
  folder: string;
  date: string;
  selected: boolean;
  onOpen: (meeting: MeetingListItem, lineId?: string) => void;
}) {
  const { t } = useI18n();
  const player = useMeetingPlayer();
  const [limit, setLimit] = useState(SHOWN_LINES);
  const { lines, summary } = found;
  const duration = meeting.durationSeconds ?? (lines[lines.length - 1]?.start ?? 0);
  const marks = useMemo(() => stripMarks(lines, duration), [lines, duration]);
  const shown = limit > SHOWN_LINES ? lines.slice(0, limit) : tellingLines(lines, SHOWN_LINES);

  const current = player?.session?.meetingId === meeting.id && player.session.track === 'recording' && player.started;
  const colorOf = (speaker: string | null) => {
    const index = speaker ? found.speakers.indexOf(speaker) : -1;
    return index < 0 ? '#94a3b8' : SPEAKER_COLORS[index % SPEAKER_COLORS.length];
  };

  const listen = async (line: FoundLineDto) => {
    if (!player || line.start === null) return onOpen(meeting, line.id);
    const from = Math.max(0, line.start - PLAY_LEAD_SECONDS);
    if (current) return player.play(from);
    const path = await invoke<string | null>('get_meeting_audio_path', { meetingId: meeting.id }).catch(() => null);
    if (!path) return onOpen(meeting, line.id);
    player.open({
      meetingId: meeting.id,
      track: 'recording',
      title: meeting.title,
      source: convertFileSrc(path),
      fallbackDuration: meeting.durationSeconds ?? undefined,
    });
    player.play(from);
  };

  return (
    <article
      id={`found-${meeting.id}`}
      className={`scroll-mt-3 rounded-xl border bg-white px-4 py-3 ${selected ? 'border-slate-900' : 'border-slate-200'}`}
    >
      <header className="flex flex-wrap items-baseline gap-x-3 gap-y-0.5">
        <h3 className="min-w-0 text-[15px] font-semibold text-slate-900">
          <button type="button" onClick={() => onOpen(meeting)} className="text-left underline-offset-2 hover:underline focus-visible:underline focus-visible:outline-none">
            {highlightWords(meeting.title, words)}
          </button>
        </h3>
        <span className="text-xs text-slate-500">{date}, {folder}</span>
        <span className="ml-auto text-xs font-semibold tabular-nums text-slate-700">
          {lines.length > 0 ? t('{count} mentions', { count: lines.length }) : t(found.inTitle ? 'In the title' : 'Only in the summary')}
        </span>
      </header>

      {marks.length > 0 && (
        <>
          <div className="relative mt-2.5 h-8 rounded-md bg-slate-100">
            {current && (
              <div aria-hidden className="absolute inset-y-0 left-0 rounded-md bg-slate-200" style={{ width: `${Math.min(100, (player.currentTime / duration) * 100)}%` }} />
            )}
            {marks.map(({ position, line, count }) => {
              const speaker = line.speaker ? speakerDisplayName(line.speaker, t) : '';
              const label = [formatPlaybackTime(line.start ?? 0), speaker, count > 1 ? t('{count} mentions', { count }) : ''].filter(Boolean).join(', ');
              return (
                <button
                  key={line.id}
                  type="button"
                  onClick={() => void listen(line)}
                  title={`${label}\n${line.text}`}
                  aria-label={t('Listen from {place}', { place: label })}
                  style={{ left: `calc(6px + (100% - 12px) * ${position})` }}
                  className="group absolute inset-y-0 w-2.5 -translate-x-1/2 outline-none"
                >
                  <span
                    className="mx-auto block h-5 w-1 rounded-full transition-[height] group-hover:h-8 group-focus-visible:h-8 group-focus-visible:ring-2 group-focus-visible:ring-slate-900"
                    style={{ backgroundColor: colorOf(line.speaker) }}
                  />
                </button>
              );
            })}
          </div>
          <div className="mt-0.5 flex justify-between font-mono text-[11px] tabular-nums text-slate-500">
            <span>00:00</span>
            <span>{formatPlaybackTime(duration)}</span>
          </div>
        </>
      )}

      {shown.map((line) => (
        <div key={line.id} className="group/line -mx-2 flex items-start rounded-md hover:bg-slate-50">
          <button
            type="button"
            onClick={() => void listen(line)}
            title={t('Listen from this place')}
            className="flex min-w-0 flex-1 gap-3 rounded-md px-2 py-1.5 text-left text-sm leading-5 text-slate-800 outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-slate-900"
          >
            <span className="w-14 shrink-0 font-mono text-xs leading-5 tabular-nums text-slate-500">
              {line.start === null ? '' : formatPlaybackTime(line.start)}
            </span>
            <span className="min-w-0 break-words">
              {line.speaker && (
                <span className="font-semibold">
                  <span aria-hidden className="mr-1.5 inline-block h-2 w-2 rounded-full" style={{ backgroundColor: colorOf(line.speaker) }} />
                  {speakerDisplayName(line.speaker, t)}:{' '}
                </span>
              )}
              {highlightWords(line.text, words)}
            </span>
          </button>
          <button
            type="button"
            onClick={() => onOpen(meeting, line.id)}
            title={t('Open in the transcript')}
            aria-label={t('Open in the transcript')}
            className="m-0.5 grid h-7 w-7 shrink-0 place-items-center rounded text-slate-400 hover:bg-slate-100 hover:text-slate-900 focus-visible:outline focus-visible:outline-2 focus-visible:outline-slate-900"
          >
            <FileText className="h-4 w-4" />
          </button>
        </div>
      ))}
      {lines.length === 0 && summary.slice(0, SHOWN_LINES).map((line, index) => (
        <p key={index} className="mt-1.5 text-sm leading-5 text-slate-800">{highlightWords(line.text, words)}</p>
      ))}
      {lines.length > SHOWN_LINES && (
        <button
          type="button"
          onClick={() => setLimit(limit >= lines.length ? SHOWN_LINES : limit === SHOWN_LINES ? MORE_LINES : limit + MORE_LINES)}
          className="mt-1 text-xs font-medium text-slate-600 underline underline-offset-2 hover:text-slate-900"
        >
          {limit >= lines.length ? t('Collapse') : t('Show {count} more', { count: Math.min(lines.length - (limit === SHOWN_LINES ? SHOWN_LINES : limit), MORE_LINES) })}
        </button>
      )}
    </article>
  );
});
