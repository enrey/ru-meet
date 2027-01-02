import type { LibraryTaskDto } from '@/bindings/LibraryTaskDto';
import type { MeetingTasksDto } from '@/bindings/MeetingTasksDto';

export type PromiseStatus = 'open' | 'done';

export const taskKey = (meetingId: string, text: string) => `${meetingId}\n${text}`;

const plain = (text: string) => text.toLowerCase().replace(/ё/g, 'е');

export interface PromiseFilter {
  status: PromiseStatus;
  text: string;
  since: number | null;
  kept: ReadonlySet<string>;
}

export function filterPromises(meetings: MeetingTasksDto[], { status, text, since, kept }: PromiseFilter): MeetingTasksDto[] {
  const words = plain(text).split(/\s+/).filter(Boolean);
  const wanted = (meetingId: string, task: LibraryTaskDto) => {
    if (task.done !== (status === 'done') && !kept.has(taskKey(meetingId, task.text))) return false;
    const line = plain([task.text, task.owner, task.due].filter(Boolean).join(' '));
    return words.every((word) => line.includes(word));
  };
  return meetings
    .filter((meeting) => since === null || new Date(meeting.createdAt).getTime() >= since)
    .map((meeting) => ({ ...meeting, tasks: meeting.tasks.filter((task) => wanted(meeting.id, task)) }))
    .filter((meeting) => meeting.tasks.length > 0);
}

export function setTasksDone(meetings: MeetingTasksDto[], meetingId: string, texts: ReadonlySet<string>, done: boolean): MeetingTasksDto[] {
  return meetings.map((meeting) => (meeting.id !== meetingId ? meeting : {
    ...meeting,
    tasks: meeting.tasks.map((task) => (texts.has(task.text) ? { ...task, done, mark: task.text } : task)),
  }));
}

export const countTasks = (meetings: MeetingTasksDto[]) => meetings.reduce((sum, meeting) => sum + meeting.tasks.length, 0);
