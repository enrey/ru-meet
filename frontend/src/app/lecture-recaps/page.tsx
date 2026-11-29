'use client';

import { useEffect, useState } from 'react';
import Link from 'next/link';
import { useRouter } from 'next/navigation';
import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { Loader2, NotebookText, Pause, Play } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { formatPlaybackTime, useMeetingPlayer } from '@/contexts/MeetingPlaybackContext';
import { getIntlLocale, useI18n } from '@/lib/i18n';
import { CreateRecapDialog } from './create-recap-dialog';

interface RecapListItem {
  id: string;
  title: string;
  createdAt: string;
  audio: { path: string; duration: number } | null;
}

const recapHref = (id: string) => `/lecture-recaps/detail?id=${encodeURIComponent(id)}`;

export default function LectureRecapsPage() {
  const { t, locale } = useI18n();
  const router = useRouter();
  const player = useMeetingPlayer();
  const [readings, setReadings] = useState<RecapListItem[] | null>(null);
  const [error, setError] = useState(false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let disposed = false;
    void invoke<RecapListItem[]>('list_recaps').then((result) => {
      if (disposed) return;
      setReadings(result);
      setError(false);
    }, (reason) => {
      if (disposed) return;
      console.error('Could not load recaps:', reason);
      setError(true);
    });
    return () => { disposed = true; };
  }, [attempt]);

  const dateFormat = new Intl.DateTimeFormat(getIntlLocale(locale), { dateStyle: 'medium' });

  return (
    <div className="h-full overflow-y-auto pb-12 pr-4 sm:pr-8">
      <div className="mx-auto max-w-5xl py-8">
        <header className="mb-7 flex flex-wrap items-center justify-between gap-3">
          <h1 className="text-3xl font-semibold tracking-tight text-slate-900">{t('Lecture recaps')}</h1>
          <CreateRecapDialog onCreated={(id) => {
            setAttempt((value) => value + 1);
            router.push(recapHref(id));
          }} />
        </header>

        {error && (
          <div role="alert" className="mb-4 flex flex-wrap items-center justify-between gap-3 rounded-xl border border-red-200 bg-red-50 p-4 text-sm text-red-800">
            <p>{t('Could not load recaps')}</p>
            <Button variant="outline" onClick={() => { setError(false); setAttempt((value) => value + 1); }}>
              {t('Retry')}
            </Button>
          </div>
        )}

        {!error && readings === null && (
          <p role="status" className="flex items-center gap-2 text-sm text-slate-600">
            <Loader2 aria-hidden className="h-4 w-4 motion-safe:animate-spin" />
            {t('Loading...')}
          </p>
        )}

        {!error && readings?.length === 0 && (
          <div className="flex flex-col items-center rounded-2xl border border-slate-200 bg-white px-6 py-12 text-center">
            <NotebookText aria-hidden className="mb-3 h-8 w-8 text-slate-400" />
            <p className="font-medium text-slate-900">{t('No recaps yet')}</p>
            <p className="mt-2 text-sm text-slate-600">{t('Create a recap from text, transcripts, or media.')}</p>
          </div>
        )}

        {readings && readings.length > 0 && (
          <ul className="divide-y divide-slate-100 rounded-2xl border border-slate-200 bg-white">
            {readings.map((reading) => {
              const { id, title, createdAt, audio } = reading;
              const source = audio ? `${convertFileSrc(audio.path)}?v=${audio.duration}` : null;
              const active = player?.session?.meetingId === id
                && player.session.track === 'summary'
                && player.session.source === source;
              const playing = active && player?.isPlaying;
              const Icon = playing ? Pause : Play;
              const toggle = () => {
                if (!player || !source || !audio) return;
                if (active) {
                  player.toggle();
                } else {
                  player.open({ meetingId: id, title, track: 'summary', source, fallbackDuration: audio.duration });
                  player.play();
                }
              };

              return (
                <li key={id} className="relative flex flex-wrap items-center gap-x-4 gap-y-2 px-4 py-3 hover:bg-slate-50">
                  <div className="min-w-0 flex-1 basis-40">
                    <Link
                      href={recapHref(id)}
                      className="break-words rounded text-sm font-semibold text-slate-900 underline-offset-4 after:absolute after:inset-0 hover:text-indigo-700 hover:underline focus-visible:outline focus-visible:outline-2 focus-visible:outline-indigo-500"
                    >
                      {title}
                    </Link>
                    <time dateTime={createdAt} className="mt-1 block text-xs text-slate-600">
                      {dateFormat.format(new Date(createdAt))}
                    </time>
                  </div>
                  {audio && (
                    <>
                      <span className="text-sm tabular-nums text-slate-600">{formatPlaybackTime(audio.duration)}</span>
                      <Button
                        variant="outline"
                        size="icon"
                        className="relative z-10 h-11 w-11 shrink-0 text-indigo-700"
                        title={t(playing ? 'Pause' : 'Play')}
                        aria-label={t(playing ? 'Pause {title}' : 'Play {title}', { title })}
                        onClick={toggle}
                      >
                        <Icon aria-hidden className="h-4 w-4" />
                      </Button>
                    </>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </div>
    </div>
  );
}
