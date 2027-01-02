import { useCallback, useMemo } from 'react';
import { parseSummaryOutline, type SummarySection } from '@/lib/summary-outline';
import { useSummaryTaskMarks } from './useSummaryTaskMarks';

export type SummaryOutlineState = ReturnType<typeof useSummaryOutline>;

export function useSummaryOutline(meetingId: string, markdown: string) {
  const outline = useMemo(() => parseSummaryOutline(markdown), [markdown]);
  const allTasks = useMemo(() => outline.sections.flatMap((section) => section.tasks), [outline]);
  const taskSections = useMemo(() => outline.sections.filter((section) => section.tasks.length > 0), [outline]);
  const marks = useSummaryTaskMarks(meetingId, allTasks);
  const tasksFor = useCallback(
    (section: SummarySection) => marks.tasks.filter((_, index) => section.tasks.includes(allTasks[index])),
    [marks.tasks, allTasks],
  );
  return { outline, taskSections, marks, tasksFor };
}
