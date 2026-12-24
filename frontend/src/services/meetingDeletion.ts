import { invoke } from '@tauri-apps/api/core';

/** Window event the app player listens to, with the deleted meeting id as `detail`. */
export const MEETING_DELETED = 'ru-meet:meeting-deleted';

/** Deletes the meeting and lets the open parts of the UI, such as the player, let go of it. */
export async function deleteMeeting(meetingId: string): Promise<void> {
  await invoke('api_delete_meeting', { meetingId });
  window.dispatchEvent(new CustomEvent<string>(MEETING_DELETED, { detail: meetingId }));
}
