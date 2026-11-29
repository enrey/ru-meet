'use client';

import { ArrowRightLeft, AudioLines } from 'lucide-react';
import { formatPlaybackTime, useMeetingPlayback, type PlaybackControls } from '@/contexts/MeetingPlaybackContext';
import { useI18n } from '@/lib/i18n';

export function PlaybackSourceNotice({ recap }: { recap: PlaybackControls | null }) {
  const { t } = useI18n();
  const recording = useMeetingPlayback();

  if (!recap?.isPlaying || !recording?.isAvailable) return null;
  return (
    <div className="mx-8 mt-3 flex shrink-0 items-center gap-2 rounded-lg border border-violet-100 bg-violet-50 px-3 py-2 text-sm text-violet-900">
      <AudioLines className="h-4 w-4 shrink-0 text-violet-500" />
      <span className="min-w-0 truncate">{t('The recap is playing ({time})', { time: formatPlaybackTime(recap.currentTime) })}</span>
      <span className="text-violet-300">·</span>
      <button
        type="button"
        onClick={() => recording.play()}
        className="flex shrink-0 items-center gap-1 font-medium text-violet-700 hover:text-violet-900 hover:underline"
      >
        <ArrowRightLeft className="h-3.5 w-3.5" />
        {t('Switch to the recording')}
      </button>
    </div>
  );
}
