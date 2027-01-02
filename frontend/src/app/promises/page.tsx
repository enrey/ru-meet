'use client';

import { useCallback, useEffect, useMemo, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Copy, ListChecks, Search } from 'lucide-react';
import { toast } from 'sonner';
import type { LibraryTaskDto } from '@/bindings/LibraryTaskDto';
import type { MeetingTasksDto } from '@/bindings/MeetingTasksDto';
import { MeetingPromises } from '@/components/Promises/MeetingPromises';
import { Button } from '@/components/ui/button';
import { groupByDate } from '@/lib/date-groups';
import { getIntlLocale, useI18n } from '@/lib/i18n';
import { countTasks, filterPromises, setTasksDone, taskKey, type PromiseStatus } from '@/lib/promised-tasks';
import { tasksClipboardText } from '@/lib/summary-outline';

const DAY = 24 * 60 * 60 * 1000;
const PAGE = 15;
const STATUSES: { value: PromiseStatus; label: string }[] = [
  { value: 'open', label: 'Open tasks' },
  { value: 'done', label: 'Closed tasks' },
];
const PERIODS: { days: number | null; label: string }[] = [
  { days: 7, label: 'Week' },
  { days: 30, label: 'Month' },
  { days: null, label: 'All time' },
];

function Choice({ selected, onClick, children }: { selected: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      type="button"
      aria-pressed={selected}
      onClick={onClick}
      className={`rounded-full border px-2.5 py-1.5 text-xs font-semibold transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 ${
        selected ? 'border-slate-900 bg-slate-900 text-white dark:border-indigo-500 dark:bg-indigo-500 dark:text-slate-50' : 'border-slate-200 bg-white text-slate-600 hover:border-slate-400 hover:text-slate-900'
      }`}
    >
      {children}
    </button>
  );
}

export default function PromisesPage() {
  const { t } = useI18n();
  const [library, setLibrary] = useState<MeetingTasksDto[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState<PromiseStatus>('open');
  const [days, setDays] = useState<number | null>(30);
  const [text, setText] = useState('');
  const [kept, setKept] = useState<ReadonlySet<string>>(new Set());
  const [limit, setLimit] = useState(PAGE);
  const locale = getIntlLocale();
  const dayFormat = useMemo(() => new Intl.DateTimeFormat(locale, { day: 'numeric', month: 'long', hour: '2-digit', minute: '2-digit' }), [locale]);

  const load = useCallback(async () => {
    try {
      setLibrary(await invoke<MeetingTasksDto[]>('summary_tasks_library'));
      setError(null);
    } catch (reason) {
      setError(String(reason));
    }
  }, []);
  useEffect(() => { void load(); }, [load]);

  const change = (apply: () => void) => {
    apply();
    setKept(new Set());
    setLimit(PAGE);
  };

  const since = useMemo(() => (days === null ? null : new Date().setHours(0, 0, 0, 0) - (days - 1) * DAY), [days]);
  const shown = useMemo(() => filterPromises(library ?? [], { status, text, since, kept }), [library, status, text, since, kept]);
  const elsewhere = useMemo(
    () => (since === null || shown.length > 0 ? 0 : countTasks(filterPromises(library ?? [], { status, text, since: null, kept }))),
    [library, status, text, since, kept, shown],
  );
  const groups = groupByDate(shown.slice(0, limit), t);

  const setDone = useCallback(async (meetingId: string, tasks: LibraryTaskDto[], done: boolean) => {
    const texts = new Set(tasks.map((task) => task.text));
    setKept((current) => new Set([...Array.from(current), ...Array.from(texts, (task) => taskKey(meetingId, task))]));
    setLibrary((current) => current && setTasksDone(current, meetingId, texts, done));
    try {
      for (const task of tasks) {
        await invoke('summary_task_mark_set', { meetingId, task: task.text, done, replaces: task.mark });
      }
    } catch (reason) {
      toast.error(t('Could not save the task mark'), { description: String(reason) });
      await load();
    }
  }, [load, t]);

  const copy = async () => {
    const lists = shown.map((meeting) => `${meeting.title}, ${dayFormat.format(new Date(meeting.createdAt))}\n${tasksClipboardText(meeting.tasks)}`);
    try {
      await navigator.clipboard.writeText(lists.join('\n\n'));
      toast.success(t('Tasks copied to clipboard'));
    } catch (reason) {
      toast.error(t('Failed to copy tasks'), { description: String(reason) });
    }
  };

  return (
    <div className="h-full overflow-y-auto px-6 pb-12">
      <div className="mx-auto max-w-4xl py-8">
        <h1 className="text-3xl font-semibold tracking-tight text-slate-900">{t('Promised')}</h1>
        <p className="mt-2 text-sm leading-6 text-slate-500">{t('Tasks and agreements from the summaries of all meetings.')}</p>

        <div className="mt-5 flex flex-wrap items-center gap-2">
          <label className="relative min-w-52 flex-1">
            <Search aria-hidden className="absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-slate-400" />
            <input
              type="search"
              value={text}
              onChange={(event) => change(() => setText(event.target.value))}
              placeholder={t('Name or word')}
              aria-label={t('Name or word')}
              className="h-9 w-full rounded-lg border border-slate-200 bg-white pl-9 pr-3 text-sm text-slate-900 placeholder:text-slate-500 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
            />
          </label>
          <div role="group" aria-label={t('Status')} className="flex gap-1">
            {STATUSES.map(({ value, label }) => (
              <Choice key={value} selected={status === value} onClick={() => change(() => setStatus(value))}>{t(label)}</Choice>
            ))}
          </div>
          <div role="group" aria-label={t('Period')} className="flex gap-1">
            {PERIODS.map(({ days: value, label }) => (
              <Choice key={label} selected={days === value} onClick={() => change(() => setDays(value))}>{t(label)}</Choice>
            ))}
          </div>
        </div>

        {error && (
          <div role="alert" className="mt-6 rounded-xl border border-red-200 bg-red-50 p-4 text-sm text-red-800">
            <p>{t('Could not load tasks')}</p>
            <p className="mt-1 break-words">{error}</p>
            <Button variant="outline" className="mt-3" onClick={() => void load()}>{t('Refresh')}</Button>
          </div>
        )}

        {shown.length > 0 && (
          <div className="mt-6 flex items-center justify-between gap-3">
            <p role="status" className="text-sm text-slate-600">{t('{count} tasks', { count: countTasks(shown) })}, {t('{count} meetings', { count: shown.length })}</p>
            <button
              type="button"
              onClick={() => void copy()}
              className="inline-flex items-center gap-1.5 rounded-lg px-2 py-1 text-xs font-semibold text-slate-600 hover:bg-slate-100 hover:text-slate-900 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
            >
              <Copy aria-hidden className="h-3.5 w-3.5" />
              {t('Copy')}
            </button>
          </div>
        )}

        {groups.map((group) => (
          <section key={group.label} aria-label={group.label} className="mt-4">
            <h2 className="mb-2 text-sm font-semibold text-slate-500">{group.label}</h2>
            <div className="flex flex-col gap-3">
              {group.items.map((meeting) => (
                <MeetingPromises key={meeting.id} meeting={meeting} date={dayFormat.format(new Date(meeting.createdAt))} onSet={(...change) => void setDone(...change)} />
              ))}
            </div>
          </section>
        ))}

        {shown.length > limit && (
          <Button variant="outline" className="mt-4 w-full" onClick={() => setLimit(limit + PAGE)}>
            {t('Show {count} more', { count: Math.min(PAGE, shown.length - limit) })}
          </Button>
        )}

        {library && !error && shown.length === 0 && (
          <div className="mt-16 text-center">
            <ListChecks aria-hidden className="mx-auto mb-2 h-8 w-8 text-slate-400" />
            <p className="font-semibold text-slate-700">{t(library.length === 0 ? 'No tasks in the summaries yet' : 'Nothing here')}</p>
            {library.length === 0 && <p className="mt-1 text-sm text-slate-500">{t('They appear when a meeting has a summary with tasks.')}</p>}
            {elsewhere > 0 && (
              <Button variant="outline" className="mt-3" onClick={() => change(() => setDays(null))}>
                {t('Show for all time ({count})', { count: elsewhere })}
              </Button>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
