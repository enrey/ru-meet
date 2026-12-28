import { useCallback, useEffect, useMemo, useState } from 'react';
import { SearchX } from 'lucide-react';
import type { FoundMeetingDto } from '@/bindings/FoundMeetingDto';
import type { LibrarySearchDto } from '@/bindings/LibrarySearchDto';
import type { MeetingListItem } from '@/components/Sidebar/SidebarProvider';
import { highlightWords } from '@/lib/highlight-words';
import { getIntlLocale, useI18n } from '@/lib/i18n';
import type { TimeSpan } from '@/lib/search-timeline';
import { summarySectionKind, type SummarySectionKind } from '@/lib/summary-outline';
import { FoundMeeting } from './FoundMeeting';
import { SearchTimeline, type TimelineLane } from './SearchTimeline';

const NO_FOLDER = 'none';
const OTHER_FOLDERS = 'others';
const MAX_LANES = 7;
const PAGE = 20;
const SHOWN_FACTS = 6;
const FACT_ORDER: SummarySectionKind[] = ['tasks', 'gist', 'risks', 'questions', 'topics'];

export function LibrarySearch({ result, query, meetings, folders, assignments, onOpen }: {
  result: LibrarySearchDto;
  query: string;
  meetings: MeetingListItem[];
  folders: { id: string; name: string }[];
  assignments: Record<string, string | null>;
  onOpen: (meeting: MeetingListItem, lineId?: string) => void;
}) {
  const { t } = useI18n();
  const [period, setPeriod] = useState<TimeSpan | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [limit, setLimit] = useState(PAGE);
  const [allFacts, setAllFacts] = useState(false);
  const locale = getIntlLocale();
  const dayFormat = useMemo(() => new Intl.DateTimeFormat(locale, { day: 'numeric', month: 'long', year: 'numeric' }), [locale]);
  const words = useMemo(() => new Set(result.words), [result.words]);

  useEffect(() => {
    setPeriod(null);
    setSelected(null);
    setLimit(PAGE);
    setAllFacts(false);
  }, [result]);

  const folderNames = useMemo(() => new Map(folders.map((folder) => [folder.id, folder.name])), [folders]);
  const folderOf = useCallback((id: string) => {
    const folder = assignments[id];
    return folder && folderNames.has(folder) ? folder : NO_FOLDER;
  }, [assignments, folderNames]);
  const folderName = useCallback((id: string) => folderNames.get(id) ?? t('Unfiled'), [folderNames, t]);

  const hits = useMemo(() => {
    const found = new Map(result.meetings.map((meeting) => [meeting.id, meeting]));
    return meetings.flatMap((meeting) => {
      const hit = found.get(meeting.id);
      return hit ? [{ meeting, found: hit, time: new Date(meeting.createdAt).getTime() }] : [];
    });
  }, [meetings, result.meetings]);

  const { lanes, quietLanes } = useMemo(() => {
    const found = new Map<string, FoundMeetingDto>(hits.map((hit) => [hit.meeting.id, hit.found]));
    const all = new Map<string, TimelineLane>(
      [...folders, { id: NO_FOLDER, name: t('Unfiled') }].map(({ id, name }) => [id, { id, name, meetings: [] }]),
    );
    for (const meeting of meetings) {
      const hit = found.get(meeting.id);
      all.get(folderOf(meeting.id))?.meetings.push({
        meeting,
        time: new Date(meeting.createdAt).getTime(),
        found: Boolean(hit),
        mentions: hit?.lines.length ?? 0,
      });
    }
    const filled = [...all.values()].filter((lane) => lane.meetings.length > 0);
    const active = filled.filter((lane) => lane.meetings.some((entry) => entry.found));
    const quiet = filled.filter((lane) => !active.includes(lane)).map((lane) => lane.name);
    if (active.length <= MAX_LANES) return { lanes: active, quietLanes: quiet };
    const foundIn = (lane: TimelineLane) => lane.meetings.filter((entry) => entry.found).length;
    const main = new Set([...active].sort((a, b) => foundIn(b) - foundIn(a)).slice(0, MAX_LANES - 1));
    const others = active.filter((lane) => !main.has(lane)).flatMap((lane) => lane.meetings);
    return {
      lanes: [...active.filter((lane) => main.has(lane)), { id: OTHER_FOLDERS, name: t('Other folders'), meetings: others }],
      quietLanes: quiet,
    };
  }, [folders, folderOf, hits, meetings, t]);

  const visible = useMemo(
    () => (period ? hits.filter((hit) => hit.time >= period.from && hit.time <= period.to) : hits),
    [hits, period],
  );
  const facts = useMemo(() => visible
    .flatMap(({ meeting, found, time }) => found.summary.map((line) => ({
      meeting,
      time,
      line,
      order: FACT_ORDER.indexOf(summarySectionKind(line.section)),
    })))
    .sort((a, b) => a.order - b.order || b.time - a.time), [visible]);
  const mentions = visible.reduce((sum, hit) => sum + hit.found.lines.length, 0);

  const select = useCallback((id: string) => {
    const hit = hits.find((entry) => entry.meeting.id === id);
    if (!hit) return;
    if (period && (hit.time < period.from || hit.time > period.to)) setPeriod(null);
    const index = hits.indexOf(hit);
    setLimit((current) => Math.max(current, index + 1));
    setSelected(id);
    window.setTimeout(() => {
      const calm = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
      document.getElementById(`found-${id}`)?.scrollIntoView({ behavior: calm ? 'auto' : 'smooth', block: 'center' });
    }, 0);
  }, [hits, period]);

  if (hits.length === 0) {
    return (
      <div className="grid flex-1 place-items-center p-10 text-center">
        <div>
          <SearchX aria-hidden className="mx-auto mb-2 h-8 w-8 text-slate-400" />
          <p className="font-semibold text-slate-700">{t('Nothing found for “{query}”', { query })}</p>
          <p className="text-sm text-slate-500">{t('Try a different query or filter.')}</p>
        </div>
      </div>
    );
  }

  return (
    <div className="@container flex flex-col gap-5 pb-6">
      <section aria-label={t('Timeline')} className="rounded-xl border border-slate-200 bg-white p-4 shadow-sm">
        <div className="mb-3 flex min-h-8 flex-wrap items-center gap-x-3 gap-y-1">
          <h2 className="text-lg font-bold text-slate-900">
            {t('{count} meetings', { count: visible.length })}, {t('{count} mentions', { count: mentions })}
          </h2>
          <span className="text-sm text-slate-500">
            {result.corrected && `${t('Showing results for “{query}”', { query: result.corrected })}. `}
            {result.scattered && t('No phrase has all the words, so meetings where each of them was said are shown.')}
          </span>
          {period && (
            <button
              type="button"
              onClick={() => setPeriod(null)}
              className="ml-auto rounded-lg border border-slate-300 bg-white px-2.5 py-1.5 text-xs font-semibold text-slate-700 hover:border-slate-600"
            >
              {dayFormat.formatRange(period.from, period.to)}: {t('reset')}
            </button>
          )}
        </div>
        <SearchTimeline lanes={lanes} quietLanes={quietLanes} period={period} onPeriod={setPeriod} selected={selected} onSelect={select} />
      </section>

      {facts.length > 0 && (
        <section aria-label={t('From summaries')}>
          <h2 className="mb-2 text-base font-bold text-slate-900">{t('From summaries')}</h2>
          <div className="grid items-start gap-2.5 @2xl:grid-cols-2 @5xl:grid-cols-3">
            {(allFacts ? facts : facts.slice(0, SHOWN_FACTS)).map(({ meeting, time, line }, index) => (
              <button
                key={`${meeting.id}-${index}`}
                type="button"
                onClick={() => select(meeting.id)}
                className="rounded-xl bg-indigo-50 px-3.5 py-2.5 text-left outline-none hover:ring-1 hover:ring-slate-400 focus-visible:ring-2 focus-visible:ring-slate-900"
              >
                {line.section && <span className="block text-xs font-semibold text-indigo-900">{line.section}</span>}
                <span className="block break-words text-sm leading-5 text-slate-900">{highlightWords(line.text, words)}</span>
                <span className="mt-1 block text-xs text-slate-600">{meeting.title}, {dayFormat.format(time)}</span>
              </button>
            ))}
          </div>
          {facts.length > SHOWN_FACTS && (
            <button type="button" onClick={() => setAllFacts(!allFacts)} className="mt-2 text-xs font-medium text-slate-600 underline underline-offset-2 hover:text-slate-900">
              {allFacts ? t('Collapse') : t('Show {count} more', { count: facts.length - SHOWN_FACTS })}
            </button>
          )}
        </section>
      )}

      <section aria-label={t('Meetings')} className="flex flex-col gap-2.5">
        <h2 className="text-base font-bold text-slate-900">{t('Meetings')}</h2>
        {visible.length === 0 && <p className="text-sm text-slate-500">{t('Nothing was found in this period.')}</p>}
        {visible.slice(0, limit).map(({ meeting, found, time }) => (
          <FoundMeeting
            key={meeting.id}
            meeting={meeting}
            found={found}
            words={words}
            folder={folderName(folderOf(meeting.id))}
            date={dayFormat.format(time)}
            selected={selected === meeting.id}
            onOpen={onOpen}
          />
        ))}
        {visible.length > limit && (
          <button
            type="button"
            onClick={() => setLimit(limit + PAGE)}
            className="self-start rounded-lg border border-slate-300 bg-white px-3 py-2 text-xs font-semibold text-slate-700 hover:border-slate-600"
          >
            {t('Show {count} more', { count: Math.min(PAGE, visible.length - limit) })}
          </button>
        )}
      </section>
    </div>
  );
}
