import { useCallback } from 'react';
import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { useMeetingPlayer } from '@/contexts/MeetingPlaybackContext';

const PLAY_LEAD_SECONDS = 1;

export function useListenToMeeting(meeting: { id: string; title: string; durationSeconds?: number | null }) {
  const player = useMeetingPlayer();
  const { id, title, durationSeconds } = meeting;
  const current = player?.session?.meetingId === id && player.session.track === 'recording' && player.started;

  return useCallback(async (time: number): Promise<boolean> => {
    if (!player) return false;
    const from = Math.max(0, time - PLAY_LEAD_SECONDS);
    if (!current) {
      const path = await invoke<string | null>('get_meeting_audio_path', { meetingId: id }).catch(() => null);
      if (!path) return false;
      player.open({
        meetingId: id,
        track: 'recording',
        title,
        source: convertFileSrc(path),
        fallbackDuration: durationSeconds ?? undefined,
      });
    }
    player.play(from);
    return true;
  }, [player, current, id, title, durationSeconds]);
}
