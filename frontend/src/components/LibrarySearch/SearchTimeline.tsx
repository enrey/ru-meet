import { useEffect, useMemo, useRef, useState, type PointerEvent } from 'react';
import type { MeetingListItem } from '@/components/Sidebar/SidebarProvider';
import { getIntlLocale, useI18n } from '@/lib/i18n';
import { bubbleRadius, packLane, positionOf, timeAt, timelineSpan, timelineTicks, type TimeSpan } from '@/lib/search-timeline';

const LANE_LABEL = 22;
const LANE_GAP = 8;
const MIN_PERIOD_PX = 8;

export interface TimelineMeeting {
  meeting: MeetingListItem;
  time: number;
  found: boolean;
  mentions: number;
}

export interface TimelineLane {
  id: string;
  name: string;
  meetings: TimelineMeeting[];
}

export function SearchTimeline({ lanes, quietLanes, period, onPeriod, selected, onSelect }: {
  lanes: TimelineLane[];
  quietLanes: string[];
  period: TimeSpan | null;
  onPeriod: (period: TimeSpan | null) => void;
  selected: string | null;
  onSelect: (meetingId: string) => void;
}) {
  const { t } = useI18n();
  const boxRef = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  const [dragFrom, setDragFrom] = useState<number | null>(null);
  const [hovered, setHovered] = useState<{ entry: TimelineMeeting; x: number; top: number } | null>(null);
  const locale = getIntlLocale();
  const dayFormat = useMemo(() => new Intl.DateTimeFormat(locale, { day: 'numeric', month: 'long', year: 'numeric' }), [locale]);

  useEffect(() => {
    const box = boxRef.current;
    if (!box) return;
    const observer = new ResizeObserver(() => setWidth(box.clientWidth));
    observer.observe(box);
    setWidth(box.clientWidth);
    return () => observer.disconnect();
  }, []);

  const span = useMemo(() => timelineSpan(lanes.flatMap((lane) => lane.meetings.map((entry) => entry.time))), [lanes]);
  const ticks = useMemo(() => timelineTicks(span, locale, width < 560 ? 4 : 8), [span, locale, width]);
  const rows = useMemo(() => {
    const most = lanes.reduce((max, lane) => lane.meetings.reduce((top, entry) => Math.max(top, entry.mentions), max), 1);
    const [small, large] = width < 560 ? [6, 15] : [7, 18];
    let top = 0;
    return lanes.map((lane) => {
      const radii = new Map(lane.meetings.map((entry) => [
        entry.meeting.id,
        !entry.found ? 3.5 : entry.mentions === 0 ? 6 : bubbleRadius(entry.mentions, most, small, large),
      ]));
      const packed = packLane(lane.meetings.map((entry) => ({
        id: entry.meeting.id,
        x: positionOf(entry.time, span) * width,
        radius: radii.get(entry.meeting.id) ?? 0,
      })));
      const height = LANE_LABEL + packed.above + packed.below + LANE_GAP;
      const laneTop = top;
      top += height;
      return { ...lane, ...packed, radii, height, top: laneTop };
    });
  }, [lanes, span, width]);

  const timeOf = (event: PointerEvent) => {
    const box = boxRef.current?.getBoundingClientRect();
    return box ? timeAt((event.clientX - box.left) / box.width, span) : span.from;
  };
  const drag = (event: PointerEvent) => {
    if (dragFrom === null) return;
    const now = timeOf(event);
    const pixels = Math.abs(positionOf(now, span) - positionOf(dragFrom, span)) * width;
    if (pixels >= MIN_PERIOD_PX) onPeriod({ from: Math.min(dragFrom, now), to: Math.max(dragFrom, now) });
  };
  const inPeriod = (time: number) => !period || (time >= period.from && time <= period.to);
  const left = (time: number) => `${positionOf(time, span) * 100}%`;

  return (
    <div>
      <div
        ref={boxRef}
        className="relative cursor-crosshair touch-pan-y select-none"
        onPointerDown={(event) => {
          if (event.button !== 0 || (event.target as HTMLElement).closest('button')) return;
          event.currentTarget.setPointerCapture(event.pointerId);
          setHovered(null);
          setDragFrom(timeOf(event));
        }}
        onPointerMove={drag}
        onPointerUp={() => setDragFrom(null)}
        onPointerCancel={() => setDragFrom(null)}
        onPointerLeave={() => setHovered(null)}
      >
        {width > 0 && rows.map((row) => (
          <div key={row.id} className="relative border-t border-slate-200" style={{ height: row.height }}>
            <span className="pointer-events-none absolute left-0 top-0.5 max-w-full truncate text-xs font-medium text-slate-600">{row.name}</span>
            {row.meetings.map((entry) => {
              const { meeting, time, found, mentions } = entry;
              const radius = row.radii.get(meeting.id) ?? 0;
              const style = {
                left: left(time),
                top: LANE_LABEL + row.above + (row.offsets.get(meeting.id) ?? 0),
                width: radius * 2,
                height: radius * 2,
              };
              const faded = inPeriod(time) ? '' : 'opacity-25';
              const hover = {
                onPointerEnter: () => {
                  if (dragFrom === null) setHovered({ entry, x: positionOf(time, span), top: row.top + style.top - radius - 8 });
                },
                onPointerLeave: () => setHovered(null),
              };
              if (!found) {
                return <span key={meeting.id} {...hover} style={style} className={`absolute -translate-x-1/2 -translate-y-1/2 rounded-full bg-[#B9B7AE] dark:bg-[#5A5F67] ${faded}`} />;
              }
              return (
                <button
                  key={meeting.id}
                  type="button"
                  {...hover}
                  onClick={() => onSelect(meeting.id)}
                  aria-label={`${meeting.title}, ${dayFormat.format(time)}, ${t('{count} mentions', { count: mentions })}`}
                  style={{ ...style, fontSize: radius >= 11 ? 12 : 10 }}
                  className={`absolute grid -translate-x-1/2 -translate-y-1/2 cursor-pointer place-items-center rounded-full border font-bold leading-none tabular-nums outline-none ring-slate-900/20 transition-shadow hover:z-10 hover:ring-4 focus-visible:z-10 focus-visible:ring-4 ${
                    mentions > 0 ? 'border-[#0D0E10] bg-[#B8FF3C] text-[#0D0E10]' : 'border-2 border-[#7DBA16] bg-white'
                  } ${selected === meeting.id ? 'z-10 ring-4' : ''} ${faded}`}
                >
                  {mentions > 0 && radius >= (mentions < 10 ? 7 : 9) ? mentions : ''}
                </button>
              );
            })}
          </div>
        ))}
        <div className="relative h-7 border-t border-slate-200">
          {ticks.map((tick, index) => {
            const next = ticks[index + 1];
            const room = ((next ? positionOf(next.time, span) : 1) - positionOf(tick.time, span)) * width;
            if (room < 34) return null;
            return (
              <button
                key={tick.time}
                type="button"
                onClick={() => onPeriod({ from: tick.time, to: tick.end })}
                title={t('Show only this period')}
                style={{ left: left(tick.time), maxWidth: room }}
                className="absolute top-1 truncate rounded pr-1 text-left text-xs text-slate-500 hover:text-slate-900 hover:underline focus-visible:outline focus-visible:outline-2 focus-visible:outline-slate-900"
              >
                {tick.label}
              </button>
            );
          })}
        </div>
        {period && (
          <div
            aria-hidden
            className="pointer-events-none absolute bottom-7 top-0 border-x border-slate-900 bg-indigo-600/20"
            style={{ left: left(Math.max(period.from, span.from)), right: `${(1 - positionOf(Math.min(period.to, span.to), span)) * 100}%` }}
          />
        )}
        {hovered && (
          <div
            role="tooltip"
            className="pointer-events-none absolute z-20 w-max -translate-y-full max-w-[18rem] rounded-lg bg-slate-900 px-3 py-2 text-xs text-white shadow-lg"
            style={{ top: hovered.top, ...(hovered.x > 0.5 ? { right: `${(1 - hovered.x) * 100}%` } : { left: `${hovered.x * 100}%` }) }}
          >
            <p className="font-semibold">{hovered.entry.meeting.title}</p>
            <p>{dayFormat.format(hovered.entry.time)}</p>
            <p>{hovered.entry.mentions > 0
              ? t('{count} mentions', { count: hovered.entry.mentions })
              : hovered.entry.found ? t('Only in the title or summary') : t('Not mentioned')}</p>
          </div>
        )}
      </div>
      <p className="mt-1 text-xs text-slate-500">
        {t('The larger the circle, the more often it was mentioned. Drag across the timeline or click a date to choose a period.')}
        {quietLanes.length > 0 && ` ${t('No mentions: {folders}.', { folders: quietLanes.join(', ') })}`}
      </p>
    </div>
  );
}
