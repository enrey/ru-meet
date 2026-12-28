import type { ReactNode } from 'react';
import { Check, X } from 'lucide-react';
import type { MarkedTask, TaskMark } from '@/lib/summary-outline';
import { useI18n } from '@/lib/i18n';

interface SummaryTasksProps {
  tasks: MarkedTask[];
  lost: TaskMark[];
  disabled: boolean;
  moment: (text: string) => ReactNode;
  onToggle: (task: MarkedTask) => void;
  onDismiss: (task: string) => void;
}

export function SummaryTasks({ tasks, lost, disabled, moment, onToggle, onDismiss }: SummaryTasksProps) {
  const { t } = useI18n();

  return (
    <>
      <ul className="divide-y divide-slate-200">
        {tasks.map((task, index) => (
          <li key={`${index}-${task.text}`} className="flex items-start gap-2">
            <label className="flex min-w-0 flex-1 cursor-pointer items-start gap-3 py-2.5">
              <input
                type="checkbox"
                className="peer sr-only"
                checked={task.done}
                disabled={disabled}
                onChange={() => onToggle(task)}
              />
              <span
                aria-hidden
                className={`mt-0.5 flex h-5 w-5 shrink-0 items-center justify-center rounded-md border peer-focus-visible:ring-2 peer-focus-visible:ring-indigo-400 ${
                  task.done ? 'border-indigo-600 bg-indigo-600 text-on-accent' : 'border-slate-400 bg-white'
                }`}
              >
                {task.done && <Check className="h-3.5 w-3.5" strokeWidth={3} />}
              </span>
              <span className="min-w-0 flex-1">
                <span className={`block ${task.done ? 'text-slate-500 line-through' : 'text-slate-900'}`}>{task.text}</span>
                <span className="mt-0.5 flex flex-wrap gap-x-3 text-sm">
                  <span className={task.owner ? 'font-medium text-slate-700' : 'text-slate-500'}>{task.owner ?? t('not assigned')}</span>
                  <span className={task.due ? 'font-medium text-slate-700' : 'text-slate-500'}>{task.due ?? t('no deadline')}</span>
                </span>
              </span>
            </label>
            <span className="shrink-0 py-2.5">{moment(task.text)}</span>
          </li>
        ))}
      </ul>
      {lost.length > 0 && (
        <div className="mt-3 rounded-lg border border-slate-200 bg-slate-50 p-3">
          <p className="text-sm font-medium text-slate-700">{t('Marked as done earlier, not found in this version of the summary')}</p>
          <ul className="mt-1">
            {lost.map((mark) => (
              <li key={mark.task} className="flex items-start gap-2 py-1 text-sm text-slate-600">
                <span className="min-w-0 flex-1">{mark.task}</span>
                <button
                  type="button"
                  onClick={() => onDismiss(mark.task)}
                  aria-label={t('Remove {name} from the list', { name: mark.task })}
                  className="shrink-0 rounded-md p-0.5 text-slate-500 hover:bg-slate-100 hover:text-slate-900"
                >
                  <X className="h-4 w-4" />
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}
    </>
  );
}
