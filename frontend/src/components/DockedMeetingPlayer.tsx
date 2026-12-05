'use client';

import { AudioLines, Sparkles, X } from 'lucide-react';
import { useRouter } from 'next/navigation';
import { useMeetingPlayer, useSpaceToggle } from '@/contexts/MeetingPlaybackContext';
import { PlayerControls, RecapBlockNavigation, TrackBadge } from '@/components/MeetingDetails/MeetingPlayerBar';
import { useI18n } from '@/lib/i18n';

/**
 * The meeting player after its page was left: keeps playing the recording or
 * the summary reading under the recording bar on every other page until
 * closed with the cross.
 */
export function DockedMeetingPlayer() {
  const { t } = useI18n();
  const router = useRouter();
  const player = useMeetingPlayer();
  const session = player?.session;
  const page = player?.visiblePage;
  const sessionPageId = session?.recapBlock?.recapId ?? session?.meetingId;
  // A recap's page plays the blocks of the voiceover it shows; another one's stay docked.
  const sameVoiceover = !page?.voiceoverId || !session?.recapBlock?.voiceoverId || page.voiceoverId === session.recapBlock.voiceoverId;
  const hasPagePlayer = page?.id === sessionPageId && sameVoiceover && (page?.kind === 'meeting' || session?.track === 'summary');
  const visible = Boolean(session && player.started && !hasPagePlayer);

  useSpaceToggle(visible, player?.toggle);

  if (!player?.session || !visible) return null;
  const { meetingId, title, track, recapBlock } = player.session;
  const recapId = track === 'summary' ? recapBlock?.recapId ?? meetingId : null;

  return (
    <div className="@container relative shrink-0 border-b border-slate-200">
      <PlayerControls
        playback={player}
        className="py-2 pl-8 pr-12"
        label={(
          <>
            <button
              type="button"
              onClick={() => router.push(recapId
                ? `/lecture-recaps/detail?id=${encodeURIComponent(recapId)}&view=paragraphs${recapBlock?.voiceoverId ? `&voiceover=${encodeURIComponent(recapBlock.voiceoverId)}` : ''}`
                : `/meeting-details?id=${encodeURIComponent(meetingId)}`)}
              title={t(recapId ? 'Open recap' : 'Open meeting')}
              className="flex min-w-0 max-w-[16rem] shrink items-center gap-1.5 rounded-md px-1.5 py-1 text-left text-sm font-medium text-slate-700 transition-colors hover:bg-slate-100 hover:text-slate-950"
            >
              {track === 'summary'
                ? <Sparkles className="h-4 w-4 shrink-0 text-violet-500" />
                : <AudioLines className="h-4 w-4 shrink-0 text-indigo-500" />}
              <span className="truncate">{title}</span>
            </button>
            {recapBlock
              ? <RecapBlockNavigation showTitle={false} />
              : track === 'summary' && <TrackBadge track="summary" />}
            {player.buffering && (
              <span role="status" className="min-w-0 truncate text-xs text-slate-600">{t('Waiting for the next speech fragment')}</span>
            )}
          </>
        )}
      />
      <button
        type="button"
        onClick={player.close}
        title={t('Stop and close player')}
        aria-label={t('Stop and close player')}
        className="absolute right-2 top-1.5 grid h-5 w-5 place-items-center rounded text-slate-400 transition-colors hover:bg-slate-100 hover:text-slate-600"
      >
        <X className="h-3.5 w-3.5" />
      </button>
    </div>
  );
}
