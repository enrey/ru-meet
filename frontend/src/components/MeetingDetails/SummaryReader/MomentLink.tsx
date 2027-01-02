import { Play, TextSearch } from 'lucide-react';
import type { SummaryLinkDto } from '@/bindings/SummaryLinkDto';
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip';
import { formatPlaybackTime, useMeetingPlayback } from '@/contexts/MeetingPlaybackContext';
import { useI18n } from '@/lib/i18n';
import { speakerDisplayName } from '@/lib/speaker-label';

export type ShowMoment = (time: number, speaker: string | null) => void;

const QUOTE_LENGTH = 220;

export function MomentLink({ link, onShow, onPlay }: { link: SummaryLinkDto; onShow: ShowMoment; onPlay?: (time: number) => void }) {
  const { t } = useI18n();
  const recording = useMeetingPlayback();
  const play = onPlay ?? (recording?.isAvailable ? recording.play : undefined);
  const time = formatPlaybackTime(link.time);
  const show = () => {
    if (recording?.isAvailable) recording.seek(link.time);
    onShow(link.time, link.speaker);
  };
  const quote = link.quote.length > QUOTE_LENGTH ? `${link.quote.slice(0, QUOTE_LENGTH).trimEnd()}…` : link.quote;
  const part = 'inline-flex h-5 items-center gap-1 px-1.5 text-slate-600 transition-colors hover:bg-indigo-100 hover:text-slate-900 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-indigo-500';

  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <span className="not-prose ml-1.5 inline-flex divide-x divide-slate-200 overflow-hidden whitespace-nowrap rounded-md border border-slate-200 bg-slate-50 align-[1px] text-xs font-medium tabular-nums">
          {play && (
            <button type="button" onClick={() => play(link.time)} aria-label={t('Play from {time}', { time })} className={part}>
              <Play aria-hidden className="h-2.5 w-2.5 fill-current" />
              {time}
            </button>
          )}
          <button type="button" onClick={show} aria-label={t('Show {time} in the transcript', { time })} className={part}>
            <TextSearch aria-hidden className="h-3 w-3" />
            {!play && time}
          </button>
        </span>
      </TooltipTrigger>
      <TooltipContent side="top" className="max-w-sm text-left font-normal">
        {link.speaker && <span className="block font-semibold">{speakerDisplayName(link.speaker, t)}</span>}
        <span>«{quote}»</span>
      </TooltipContent>
    </Tooltip>
  );
}
