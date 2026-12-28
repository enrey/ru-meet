import { useCallback, useEffect, useMemo, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import type { SummaryTaskMarkDto } from '@/bindings/SummaryTaskMarkDto';
import { applyTaskMarks, type MarkedTask, type SummaryTask } from '@/lib/summary-outline';
import { translate } from '@/lib/i18n';

export function useSummaryTaskMarks(meetingId: string, tasks: SummaryTask[]) {
  const [marks, setMarks] = useState<SummaryTaskMarkDto[] | null>(null);

  const reload = useCallback(async () => {
    setMarks(await invoke<SummaryTaskMarkDto[]>('summary_task_marks_get', { meetingId }));
  }, [meetingId]);

  useEffect(() => {
    let active = true;
    invoke<SummaryTaskMarkDto[]>('summary_task_marks_get', { meetingId })
      .then((loaded) => { if (active) setMarks(loaded); })
      .catch((error) => {
        if (active) toast.error(translate('Could not load task marks'), { description: String(error) });
      });
    return () => { active = false; };
  }, [meetingId]);

  const persist = useCallback(async (save: () => Promise<unknown>) => {
    try {
      await save();
    } catch (error) {
      toast.error(translate('Could not save the task mark'), { description: String(error) });
      await reload().catch(console.error);
    }
  }, [reload]);

  const toggle = useCallback((task: MarkedTask) => {
    const done = !task.done;
    setMarks((current) => [
      ...(current ?? []).filter((mark) => mark.task !== task.mark && mark.task !== task.text),
      { task: task.text, done },
    ]);
    return persist(() => invoke('summary_task_mark_set', { meetingId, task: task.text, done, replaces: task.mark }));
  }, [meetingId, persist]);

  const dismiss = useCallback((task: string) => {
    setMarks((current) => (current ?? []).filter((mark) => mark.task !== task));
    return persist(() => invoke('summary_task_mark_remove', { meetingId, task }));
  }, [meetingId, persist]);

  const applied = useMemo(() => applyTaskMarks(tasks, marks ?? []), [tasks, marks]);

  return { ...applied, ready: marks !== null, toggle, dismiss };
}
