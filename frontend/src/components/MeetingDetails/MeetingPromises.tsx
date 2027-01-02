import { useMemo, type ReactNode } from 'react';
import { Copy, ListChecks, Loader2 } from 'lucide-react';
import { toast } from 'sonner';
import { Button } from '@/components/ui/button';
import { type SummaryOutlineState } from '@/hooks/meeting-details/useSummaryOutline';
import { useSummaryLinks } from '@/hooks/meeting-details/useSummaryLinks';
import { useI18n } from '@/lib/i18n';
import { tasksClipboardText } from '@/lib/summary-outline';
import type { MeetingSummaryState } from './MeetingHeader';
import { MomentLink, type ShowMoment } from './SummaryReader/MomentLink';
import { SummaryTasks } from './SummaryReader/SummaryTasks';

export function MeetingPromises({ meetingId, outline, summaryState, createSummary, onShowMoment }: {
  meetingId: string;
  outline: SummaryOutlineState;
  summaryState: MeetingSummaryState;
  createSummary: ReactNode;
  onShowMoment: ShowMoment;
}) {
  const { t } = useI18n();
  const { taskSections, marks, tasksFor } = outline;
  const texts = marks.tasks.map((task) => task.text).join('\n');
  const findLink = useSummaryLinks(meetingId, useMemo(() => texts.split('\n').filter(Boolean), [texts]));
  const open = marks.tasks.filter((task) => !task.done).length;

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(tasksClipboardText(marks.tasks));
      toast.success(t('Tasks copied to clipboard'));
    } catch (error) {
      toast.error(t('Failed to copy tasks'), { description: String(error) });
    }
  };

  if (summaryState === 'processing' || (taskSections.length === 0 && marks.lost.length === 0)) {
    const processing = summaryState === 'processing';
    const ready = summaryState === 'ready';
    const Icon = processing ? Loader2 : ListChecks;
    return (
      <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-2 p-8 text-center">
        <Icon aria-hidden className={`h-8 w-8 text-slate-400 ${processing ? 'motion-safe:animate-spin' : ''}`} />
        <p role="status" className="font-semibold text-slate-700">
          {t(processing ? 'The summary is being written' : ready ? 'No tasks in this summary' : 'No summary yet')}
        </p>
        {!ready && <p className="max-w-sm text-sm text-slate-500">{t('Tasks and agreements are taken from the summary.')}</p>}
        {!ready && !processing && createSummary}
      </div>
    );
  }

  const list = (tasks: typeof marks.tasks, lost: typeof marks.lost) => (
    <SummaryTasks
      tasks={tasks}
      lost={lost}
      disabled={!marks.ready}
      moment={(text) => {
        const link = findLink(text);
        return link && <MomentLink link={link} onShow={onShowMoment} />;
      }}
      onToggle={(task) => void marks.toggle(task)}
      onDismiss={(task) => void marks.dismiss(task)}
    />
  );

  return (
    <div className="min-h-0 flex-1 overflow-y-auto px-8 py-6">
      <div className="mx-auto w-full max-w-3xl">
        {marks.tasks.length > 0 && (
          <div className="mb-5 flex items-center justify-between gap-3 border-b border-slate-200 pb-3">
            <p role="status" className="text-sm tabular-nums text-slate-500">
              {open > 0 ? t('Open: {open} of {total}', { open, total: marks.tasks.length }) : t('Everything is done')}
            </p>
            <Button variant="ghost" size="sm" disabled={!marks.ready} onClick={() => void copy()}><Copy />{t('Copy tasks')}</Button>
          </div>
        )}
        <div className="space-y-6">
          {taskSections.map((section, index) => (
            <section key={section.id} className="rounded-xl border border-slate-200 bg-white px-5 py-4">
              <h2 className="mb-1 text-lg font-semibold text-slate-900">{section.title}</h2>
              {list(tasksFor(section), index === 0 ? marks.lost : [])}
            </section>
          ))}
          {taskSections.length === 0 && list([], marks.lost)}
        </div>
      </div>
    </div>
  );
}
