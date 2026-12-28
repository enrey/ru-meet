'use client';

import { useEffect, useRef, useState } from 'react';
import { invoke, isTauri } from '@tauri-apps/api/core';
import type { SystemLoadDto } from '@/bindings/SystemLoadDto';

export const POLL_MS = 2000;
export const HISTORY = 60;

export interface LoadSample {
  id: number;
  gpu: number;
  cpu: number;
}

export function useSystemLoad(withApp: boolean) {
  const [load, setLoad] = useState<SystemLoadDto | null>(null);
  const [history, setHistory] = useState<LoadSample[]>([]);
  const warm = useRef(false);

  useEffect(() => {
    if (!isTauri()) return;
    let active = true;
    let timer: number | undefined;

    const poll = async () => {
      window.clearTimeout(timer);
      if (document.hidden) return;
      let delay = POLL_MS;
      try {
        const next = await invoke<SystemLoadDto | null>('get_system_load', { withApp });
        if (!active) return;
        if (next && warm.current) {
          setLoad(next);
          setHistory((samples) => [
            ...samples.slice(1 - HISTORY),
            { id: (samples.at(-1)?.id ?? 0) + 1, gpu: next.gpu?.usage ?? 0, cpu: next.cpuUsage },
          ]);
        } else {
          warm.current = true;
          delay = 400;
        }
      } catch (error) {
        console.error('Could not read the system load:', error);
        delay = POLL_MS * 5;
      }
      if (active) {
        window.clearTimeout(timer);
        timer = window.setTimeout(() => void poll(), delay);
      }
    };

    const onVisibility = () => { if (!document.hidden) void poll(); };
    void poll();
    document.addEventListener('visibilitychange', onVisibility);
    return () => {
      active = false;
      window.clearTimeout(timer);
      document.removeEventListener('visibilitychange', onVisibility);
    };
  }, [withApp]);

  return { load, history };
}
