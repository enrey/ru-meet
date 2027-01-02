import { useMemo } from 'react';
import { Check } from 'lucide-react';
import { useRouter } from 'next/navigation';
import type { LibraryTaskDto } from '@/bindings/LibraryTaskDto';
import type { MeetingTasksDto } from '@/bindings/MeetingTasksDto';
import { MomentLink } from '@/components/MeetingDetails/SummaryReader/MomentLink';
import { useSummaryLinks } from '@/hooks/meeting-details/useSummaryLinks';
import { useListenToMeeting } from '@/hooks/useListenToMeeting';
import { useI18n } from '@/lib/i18n';

export function MeetingPromises({ meeting, date, onSet }: {
  meeting: MeetingTasksDto;
  date: string;
  onSet: (meetingId: string, tasks: LibraryTaskDto[], done: boolean) => void;
}) {
  const { t } = useI18n();
  const router = useRouter();
  const listen = useListenToMeeting(meeting);
  const texts = meeting.tasks.map((task) => task.text).join('\n');
  const findLink = useSummaryLinks(meeting.id, useMemo(() => texts.split('\n'), [texts]));
  const open = meeting.tasks.filter((task) => !task.done);
  const page = `/meeting-details?id=${encodeURIComponent(meeting.id)}`;

  return (
    <article className="rounded-xl border border-slate-200 bg-white px-4 pb-1 pt-3">
      <header className="flex flex-wrap items-baseline gap-x-3 gap-y-0.5">
        <h3 className="min-w-0 text-[15px] font-semibold text-slate-900">
          <button
            type="button"
            onClick={() => router.push(`${page}&view=summary`)}
            title={t('Open the summary')}
            className="text-left underline-offset-2 hover:underline focus-visible:underline focus-visible:outline-none"
          >
            {meeting.title}
          </button>
        </h3>
        <span className="text-xs text-slate-500">{date}</span>
        {open.length > 1 && (
          <button
            type="button"
            onClick={() => onSet(meeting.id, open, true)}
            className="ml-auto rounded text-xs font-medium text-slate-600 underline underline-offset-2 hover:text-slate-900 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500"
          >
            {t('Close all here')}
          </button>
        )}
      </header>
      <ul className="mt-1 divide-y divide-slate-100">
        {meeting.tasks.map((task, index) => {
          const link = findLink(task.text);
          return (
            <li key={`${index}-${task.text}`} className="flex items-start gap-2">
              <label className="flex min-w-0 flex-1 cursor-pointer items-start gap-3 py-2">
                <input type="checkbox" className="peer sr-only" checked={task.done} onChange={() => onSet(meeting.id, [task], !task.done)} />
                <span
                  aria-hidden
                  className={`flex h-5 w-5 shrink-0 items-center justify-center rounded-md border peer-focus-visible:ring-2 peer-focus-visible:ring-indigo-400 ${
                    task.done ? 'border-indigo-600 bg-indigo-600 text-on-accent' : 'border-slate-400 bg-white'
                  }`}
                >
                  {task.done && <Check className="h-3.5 w-3.5" strokeWidth={3} />}
                </span>
                <span className="min-w-0 flex-1 break-words text-sm leading-5">
                  <span className={task.done ? 'text-slate-500 line-through' : 'text-slate-900'}>{task.text}</span>
                  {(task.owner || task.due) && (
                    <span className="mt-0.5 block text-xs font-medium text-slate-600">{[task.owner, task.due].filter(Boolean).join(', ')}</span>
                  )}
                </span>
              </label>
              {link && (
                <span className="shrink-0 py-2">
                  <MomentLink
                    link={link}
                    onPlay={(time) => void listen(time).then((playing) => { if (!playing) router.push(`${page}&time=${time}`); })}
                    onShow={(time) => router.push(`${page}&time=${time}`)}
                  />
                </span>
              )}
            </li>
          );
        })}
      </ul>
    </article>
  );
}
