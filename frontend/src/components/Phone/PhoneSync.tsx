'use client';

import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { AlertCircle, Check, Clock3, Loader2, Smartphone } from 'lucide-react';
import { toast } from 'sonner';
import { type PhoneSyncDto } from '@/bindings/PhoneSyncDto';
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { useTasks } from '@/contexts/TasksContext';
import { useI18n } from '@/lib/i18n';
import { nextPhoneSends, type PhoneQueue } from '@/lib/phone-sync';
import { parseRecapBlocks, recapBlockShown, recapBlockText } from '@/lib/recap-blocks';
import { getRecapSpeechOptions } from '@/lib/recap-speech-options';
import { PhoneConnect } from './PhoneConnect';

const CHECK_EVERY = 15_000;
const AUDIO_SETTLES = 60_000;

interface PhoneSync {
  sync: PhoneSyncDto | null;
  toggle: (recapId: string) => void;
  connect: () => void;
}

const PhoneSyncContext = createContext<PhoneSync | null>(null);

export function PhoneSyncProvider({ children }: { children: ReactNode }) {
  const { t } = useI18n();
  const { refresh: refreshTasks } = useTasks();
  const [sync, setSync] = useState<PhoneSyncDto | null>(null);
  const [connecting, setConnecting] = useState<{ recapId: string | null } | null>(null);
  const queue = useRef<PhoneQueue>(new Map());
  const audioCheckAt = useRef(Date.now() + AUDIO_SETTLES);
  const running = useRef<Promise<void> | null>(null);

  const check = useCallback((): Promise<void> => {
    if (running.current) return running.current;
    const run = (async () => {
      const next = await invoke<PhoneSyncDto>('phone_sync_get');
      setSync(next);
      if (!next.status.connected || next.status.expired) return;
      const options = getRecapSpeechOptions();
      const sends = new Set(nextPhoneSends(next.voiceovers, queue.current, Date.now()));
      const described = (text: string) => {
        const blocks = parseRecapBlocks(text);
        return { texts: blocks.map((block) => recapBlockText(block)), shown: blocks.map((block) => recapBlockShown(block)) };
      };
      if (audioCheckAt.current && Date.now() >= audioCheckAt.current) {
        audioCheckAt.current = 0;
        for (const voiceover of next.voiceovers) {
          if (!voiceover.sent || voiceover.outdated) continue;
          const { texts } = described(voiceover.text);
          if (await invoke<boolean>('phone_audio_changed', { voiceoverId: voiceover.id, texts, options })) sends.add(voiceover);
        }
      }
      for (const voiceover of sends) {
        queue.current.set(voiceover.id, { text: voiceover.text, seenAt: Date.now(), queuedAt: Date.now() });
        try {
          await invoke('phone_voiceover_send', {
            request: { recapId: voiceover.recapId, voiceoverId: voiceover.id, title: voiceover.title, ...described(voiceover.text), options },
          });
        } catch (error) {
          console.warn('Could not queue a voiceover for the phone:', error);
        }
      }
      if (sends.size) await refreshTasks();
    })()
      .catch((error) => console.error('Could not sync recaps with the phone:', error))
      .finally(() => { running.current = null; });
    running.current = run;
    return run;
  }, [refreshTasks]);

  const checkAgain = useCallback(async () => {
    await running.current;
    await check();
  }, [check]);

  useEffect(() => {
    void check();
    const timer = setInterval(() => void check(), CHECK_EVERY);
    const stops = [
      listen('phone-voiceover-sent', () => void checkAgain()),
      listen('recap-block-voiced', () => { audioCheckAt.current = Date.now() + AUDIO_SETTLES; }),
    ];
    return () => {
      clearInterval(timer);
      stops.forEach((stop) => void stop.then((unlisten) => unlisten()));
    };
  }, [check, checkAgain]);

  const set = useCallback(async (recapId: string, on: boolean) => {
    try {
      await invoke('phone_recap_set', { recapId, on });
      queue.current.clear();
      setSync((current) => current && {
        ...current,
        recaps: on ? [...current.recaps, recapId] : current.recaps.filter((id) => id !== recapId),
      });
      await checkAgain();
    } catch (error) {
      toast.error(t('Could not change what is on the phone'), { description: t(String(error)) });
    }
  }, [checkAgain, t]);

  const toggle = useCallback((recapId: string) => {
    if (!sync) return;
    const on = sync.recaps.includes(recapId);
    if (!on && (!sync.status.connected || sync.status.expired)) setConnecting({ recapId });
    else void set(recapId, !on);
  }, [set, sync]);

  const connect = useCallback(() => setConnecting({ recapId: null }), []);
  const value = useMemo(() => ({ sync, toggle, connect }), [sync, toggle, connect]);

  return (
    <PhoneSyncContext.Provider value={value}>
      {children}
      <Dialog open={connecting !== null} onOpenChange={(open) => { if (!open) setConnecting(null); }}>
        <DialogContent className="max-w-md rounded-2xl border-slate-200">
          <DialogHeader>
            <DialogTitle>{t('Connect Yandex Disk')}</DialogTitle>
            <DialogDescription>
              {t('Recaps get to the phone through your Yandex Disk. Ru-Meet sees only its own folder there. Files are not encrypted: Yandex can technically read them.')}
            </DialogDescription>
          </DialogHeader>
          <PhoneConnect
            onConnected={() => {
              const recapId = connecting?.recapId;
              setConnecting(null);
              if (recapId) void set(recapId, true);
              else void checkAgain();
            }}
          />
        </DialogContent>
      </Dialog>
    </PhoneSyncContext.Provider>
  );
}

export function PhoneToggle({ recapId, title }: { recapId: string; title: string }) {
  const { t } = useI18n();
  const phone = useContext(PhoneSyncContext);
  const { tasks } = useTasks();
  const sync = phone?.sync;
  const on = Boolean(sync?.recaps.includes(recapId));
  const voiceovers = sync?.voiceovers.filter((voiceover) => voiceover.recapId === recapId) ?? [];
  const mine = tasks.filter((task) => task.kind === 'phone-send' && task.recapId === recapId);
  const sending = mine.find((task) => !task.finishedAt && task.status !== 'scheduled');
  const offline = on && sync && (!sync.status.connected || sync.status.expired);
  const ready = voiceovers.length > 0 && voiceovers.every((voiceover) => voiceover.sent && !voiceover.outdated);
  const failed = !ready && !sending && mine.some((task) => task.status === 'failed' || task.status === 'scheduled');

  let Icon = Smartphone;
  let label = t('To the phone');
  let hint = t('Keep this recap on the phone: new and changed voiceovers are sent by themselves');
  let style = 'border-slate-200 bg-white text-slate-700 hover:border-indigo-300 hover:text-indigo-700';
  if (on) {
    style = 'border-indigo-300 bg-indigo-50 text-indigo-800 hover:bg-indigo-100';
    hint = t('Kept on the phone and updated by itself. Press to remove it from the phone');
    if (offline) {
      Icon = AlertCircle;
      label = t('Log in to Yandex');
      hint = t('Recaps are not sent until you log in to Yandex');
      style = 'border-amber-300 bg-amber-50 text-amber-900 hover:bg-amber-100';
    } else if (sending) {
      Icon = Loader2;
      const [done, total] = sending.progress ?? [0, 0];
      label = sending.status === 'queued' || sending.status === 'paused' ? t('In the queue') : done < total ? t('Voicing {percent}%', { percent: Math.floor((done / total) * 100) }) : t('Sending…');
      if (done < total) {
        hint = t('The text is voiced first: {done} of {total} paragraphs are ready. Voiced paragraphs are kept', { done, total });
        const spent = sending.startedAt ? (Date.now() - Date.parse(sending.startedAt)) / 60_000 : 0;
        if (done >= 3 && spent > 0) label = t('{voicing}, ~{count} min', { voicing: label, count: Math.max(1, Math.round((spent / done) * (total - done))) });
      }
    } else if (failed) {
      Icon = AlertCircle;
      label = t('Not sent');
      hint = t('The reason is in Tasks. Press to remove the recap from the phone');
      style = 'border-red-200 bg-red-50 text-red-800 hover:bg-red-100';
    } else if (!voiceovers.length) {
      Icon = Clock3;
      label = t('Waits for a voiceover');
      hint = t('It is sent once the recap has a voiceover. Press to cancel');
    } else if (ready) {
      Icon = Check;
      label = t('On the phone');
    } else {
      Icon = Clock3;
      label = t('Will be updated');
    }
  }

  return (
    <button
      type="button"
      aria-pressed={on}
      aria-label={`${label}: ${title}`}
      title={hint}
      disabled={!sync}
      onClick={(event) => {
        event.stopPropagation();
        if (offline) phone?.connect();
        else phone?.toggle(recapId);
      }}
      className={`inline-flex h-8 max-w-full items-center gap-1.5 rounded-md border px-2.5 text-xs font-semibold shadow-sm outline-none transition-colors focus-visible:ring-2 focus-visible:ring-indigo-500 disabled:opacity-50 ${style}`}
    >
      <Icon aria-hidden className={`h-3.5 w-3.5 shrink-0 ${Icon === Loader2 ? 'motion-safe:animate-spin' : ''}`} />
      <span className="truncate">{label}</span>
    </button>
  );
}
