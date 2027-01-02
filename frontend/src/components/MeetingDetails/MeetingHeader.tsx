'use client';

import { useEffect, type ReactNode } from 'react';
import { ArrowLeft, Loader2, Star } from 'lucide-react';
import { useRouter } from 'next/navigation';
import { EditablePageTitle } from '@/components/EditablePageTitle';
import { getIntlLocale, useI18n, type TranslateFn } from '@/lib/i18n';
import { useMeetingSpeakers } from '@/contexts/MeetingSpeakersContext';

export type MeetingSummaryState = 'none' | 'processing' | 'ready' | 'error';
export type MeetingDetailsTab = 'transcript' | 'summary' | 'promises';

const TABS: { value: MeetingDetailsTab; label: string }[] = [
  { value: 'transcript', label: 'Transcript' },
  { value: 'summary', label: 'Summary' },
  { value: 'promises', label: 'Promised' },
];

interface MeetingHeaderProps {
  title: string;
  createdAt?: string;
  durationSeconds?: number | null;
  speakerCount?: number;
  summaryState: MeetingSummaryState;
  /** Why the summary failed, shown on hover over the error chip. */
  summaryError?: string | null;
  /** Persist a new title; rejecting keeps the editor open. */
  onRename: (title: string) => Promise<void>;
  isFavorite?: boolean;
  onToggleFavorite?: () => void;
  /** Meeting actions, right-aligned next to the title. */
  children?: ReactNode;
}

function formatDuration(seconds: number, t: TranslateFn): string {
  const totalMinutes = Math.round(seconds / 60);
  if (totalMinutes < 1) return t('Less than a minute');
  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  return hours > 0 ? t('{hours} h {minutes} min', { hours, minutes }) : t('{minutes} min', { minutes });
}

function SummaryChip({ state, error, t }: { state: MeetingSummaryState; error?: string | null; t: TranslateFn }) {
  switch (state) {
    case 'processing':
      return (
        <span className="inline-flex items-center gap-1.5 rounded-full bg-amber-50 px-2 py-0.5 text-xs font-medium text-amber-700">
          <Loader2 className="h-3 w-3 animate-spin" />
          {t('Processing')}
        </span>
      );
    case 'ready':
      return (
        <span className="inline-flex items-center gap-1.5 rounded-full border border-indigo-300 bg-indigo-50 px-2 py-0.5 text-xs font-medium text-indigo-800">
          <span className="h-1.5 w-1.5 rounded-full bg-current" />
          {t('Summary')}
        </span>
      );
    case 'error': {
      const title = error ? t('Summary failed: {error}', { error: t(error) }) : t('Summary failed');
      return (
        <span title={title} aria-label={title} className="cursor-help rounded-full bg-red-50 px-2 py-0.5 text-xs font-medium text-red-700">
          {t('Error')}
        </span>
      );
    }
    default:
      return <span className="rounded-full bg-slate-100 px-2 py-0.5 text-xs font-medium text-slate-600">{t('Transcript')}</span>;
  }
}

/**
 * Header of an opened meeting: back to the library (also Alt+← and the mouse
 * "back" button), the title — renamed in place by clicking it — and its facts.
 */
export function MeetingHeader({
  title,
  createdAt,
  durationSeconds,
  speakerCount,
  summaryState,
  summaryError,
  onRename,
  isFavorite = false,
  onToggleFavorite,
  children,
}: MeetingHeaderProps) {
  const router = useRouter();
  const { t } = useI18n();
  const liveSpeakerCount = useMeetingSpeakers()?.speakers.length;

  useEffect(() => {
    const back = () => router.push('/meetings');
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.altKey && event.key === 'ArrowLeft') {
        event.preventDefault();
        back();
      }
    };
    const onMouseUp = (event: MouseEvent) => {
      if (event.button === 3) {
        event.preventDefault();
        back();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    window.addEventListener('mouseup', onMouseUp);
    return () => {
      window.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('mouseup', onMouseUp);
    };
  }, [router]);

  const created = createdAt ? new Date(createdAt) : null;
  const date = created && !Number.isNaN(created.getTime())
    ? new Intl.DateTimeFormat(getIntlLocale(), { day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit' }).format(created)
    : null;
  const facts = [
    date,
    durationSeconds != null && Number.isFinite(durationSeconds) ? formatDuration(durationSeconds, t) : null,
    (liveSpeakerCount || speakerCount) ? t('{count} speakers', { count: liveSpeakerCount || speakerCount || 0 }) : null,
  ].filter((fact): fact is string => Boolean(fact));

  return (
    <header className="@container flex shrink-0 items-center gap-4 border-b border-slate-200 bg-white px-6 py-3">
      <div className="flex min-w-0 flex-1 items-center gap-3">
        <button
          type="button"
          onClick={() => router.push('/meetings')}
          title={`${t('Back to meetings')} (Alt+←)`}
          className="inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-slate-200 bg-white px-2.5 py-1 text-sm font-medium text-slate-700 transition-colors hover:border-slate-400 hover:text-slate-900"
        >
          <ArrowLeft className="h-4 w-4" />
          {t('Meetings')}
        </button>
        <span aria-hidden className="h-1 w-1 shrink-0 rounded-full bg-slate-300" />
        <EditablePageTitle title={title} renameLabel={t('Rename meeting')} onRename={onRename} />
        {onToggleFavorite && (
          <button
            type="button"
            onClick={onToggleFavorite}
            aria-pressed={isFavorite}
            aria-label={isFavorite ? t('Remove from favorites') : t('Add to favorites')}
            title={isFavorite ? t('Remove from favorites') : t('Add to favorites')}
            className={`shrink-0 rounded-md p-1 transition-colors hover:bg-slate-50 ${
              isFavorite ? 'text-amber-500' : 'text-slate-300 hover:text-amber-500'
            }`}
          >
            <Star className={`h-4 w-4 ${isFavorite ? 'fill-amber-400' : ''}`} />
          </button>
        )}
        <span className="shrink-0"><SummaryChip state={summaryState} error={summaryError} t={t} /></span>
      </div>
      {facts.length > 0 && (
        <div className="hidden shrink-0 items-center gap-2 text-xs tabular-nums text-slate-400 @[64rem]:flex">
          {facts.map((fact, index) => (
            <span key={fact} className="inline-flex items-center gap-2">
              {index > 0 && <span aria-hidden>·</span>}
              {fact}
            </span>
          ))}
        </div>
      )}
      {children}
    </header>
  );
}

/** Section tabs of a meeting; `tools` sit right-aligned in the same row. */
export function MeetingTabs({
  activeTab,
  onTabChange,
  transcriptCount,
  openTasks = 0,
  summaryMissing = false,
  summaryAction,
  tools,
}: {
  activeTab: MeetingDetailsTab;
  onTabChange: (tab: MeetingDetailsTab) => void;
  transcriptCount?: number;
  openTasks?: number;
  /** No summary yet: the tab is drawn dashed, as something optional to create. */
  summaryMissing?: boolean;
  /** Small action right after the summary tab: create it, or listen to it. */
  summaryAction?: ReactNode;
  tools?: ReactNode;
}) {
  const { t } = useI18n();
  return (
    <div className="flex shrink-0 items-center justify-between gap-4 px-6 py-3">
      <div role="tablist" aria-label={t('Meeting sections')} className="flex items-center gap-1">
        {TABS.map(({ value, label }) => {
          const selected = activeTab === value;
          const dashed = value !== 'transcript' && summaryMissing && !selected;
          const count = value === 'transcript' ? transcriptCount : value === 'promises' ? openTasks : 0;
          return (
            <div key={value} className="flex items-center gap-0.5">
            <button
              type="button"
              role="tab"
              id={`meeting-tab-${value}`}
              aria-selected={selected}
              aria-controls={`meeting-panel-${value}`}
              onClick={() => onTabChange(value)}
              className={`flex items-center gap-2 rounded-lg border px-3.5 py-1.5 text-sm transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-indigo-400 ${
                selected ? 'border-indigo-600 bg-indigo-50 font-semibold text-slate-900 dark:bg-slate-100 dark:text-indigo-600'
                  : dashed ? 'border-dashed border-slate-300 text-slate-400 hover:bg-slate-50 hover:text-slate-700'
                  : 'border-transparent text-slate-500 hover:bg-slate-50 hover:text-slate-900'
              }`}
            >
              {t(label)}
              {Boolean(count) && (
                <span className={`rounded-full px-1.5 font-mono text-[11px] tabular-nums ${selected ? 'bg-white text-slate-700' : 'bg-slate-100 text-slate-500'}`}>
                  {count}
                </span>
              )}
            </button>
            {value === 'summary' && summaryAction}
            </div>
          );
        })}
      </div>
      <div className="flex h-8 min-w-0 items-center justify-end">{tools}</div>
    </div>
  );
}
