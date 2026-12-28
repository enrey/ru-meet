'use client';

import { useState } from 'react';
import { Pin, Thermometer, Zap } from 'lucide-react';
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
import { useI18n } from '@/lib/i18n';
import { Dial } from './Dial';
import { HISTORY, useSystemLoad, type LoadSample } from './useSystemLoad';

const PIN_KEY = 'systemMonitorPinned';
const GPU_COLOR = '#B8FF3C';
const CPU_COLOR = '#F2F0E8';

const gigabytes = (bytes: number) => {
  const value = bytes / 1024 ** 3;
  return value.toFixed(value < 10 ? 1 : 0);
};
const gpuName = (name: string) => name.replace(/^NVIDIA\s+/, '').replace(/^GeForce\s+/, '');
const cpuName = (name: string) => name.replace(/\((R|TM)\)/gi, '').replace(/^(AMD|Intel)\s+/, '').replace(/\s+(\d+-Core Processor|CPU.*)$/, '');

export function SystemMonitor() {
  const { t } = useI18n();
  const [pinned, setPinned] = useState(() => typeof window !== 'undefined' && localStorage.getItem(PIN_KEY) === 'true');
  const [open, setOpen] = useState(pinned);
  const { load, history } = useSystemLoad(open);
  if (!load) return null;

  const { gpu, app } = load;
  const memory = load.memoryUsed / load.memoryTotal;
  const levels = [
    ...(gpu ? [gpu.usage / 100, gpu.memoryUsed / gpu.memoryTotal] : []),
    load.cpuUsage / 100,
    memory,
  ];
  const summary = [
    ...(gpu ? [`GPU ${Math.round(gpu.usage)}%`, `VRAM ${gigabytes(gpu.memoryUsed)} / ${gigabytes(gpu.memoryTotal)} ${t('GB')}`] : []),
    `CPU ${Math.round(load.cpuUsage)}%`,
    `RAM ${gigabytes(load.memoryUsed)} / ${gigabytes(load.memoryTotal)} ${t('GB')}`,
  ].join(' · ');

  const savePin = (next: boolean) => {
    setPinned(next);
    localStorage.setItem(PIN_KEY, String(next));
  };
  const keepWhenPinned = (event: Event) => { if (pinned) event.preventDefault(); };

  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (!next) savePin(false);
      }}
    >
      <PopoverTrigger asChild>
        <button
          type="button"
          title={open ? undefined : summary}
          aria-label={`${t('Computer load')}: ${summary}`}
          className="hidden h-9 shrink-0 items-center gap-2 rounded-lg border border-slate-200 bg-white pl-1 pr-1 text-slate-700 transition-colors hover:border-slate-400 hover:text-slate-900 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500 data-[state=open]:border-slate-400 min-[900px]:inline-flex xl:pr-2.5"
        >
          <span aria-hidden className="flex h-[26px] items-end gap-[3px] rounded-md bg-[#0D0E10] px-[6px] py-[5px]">
            {levels.map((level, index) => (
              <span key={index} className="relative h-4 w-[3px] overflow-hidden rounded-full bg-[#3A3E45]">
                <span
                  className="absolute inset-0 origin-bottom rounded-full motion-safe:transition-transform motion-safe:duration-700"
                  style={{ backgroundColor: gpu && index < 2 ? GPU_COLOR : CPU_COLOR, transform: `scaleY(${Math.min(Math.max(level, 0.08), 1)})` }}
                />
              </span>
            ))}
          </span>
          <span aria-hidden className="hidden items-baseline gap-1.5 text-[13px] font-semibold tabular-nums xl:flex">
            <span className="min-w-[4ch] text-right">{Math.round(gpu ? gpu.usage : load.cpuUsage)}%</span>
            <span className="font-normal text-slate-500">
              {gigabytes(gpu ? gpu.memoryUsed : load.memoryUsed)}/{gigabytes(gpu ? gpu.memoryTotal : load.memoryTotal)} {t('GB')}
            </span>
          </span>
        </button>
      </PopoverTrigger>
      <PopoverContent
        align="end"
        sideOffset={8}
        collisionPadding={12}
        aria-label={t('Computer load')}
        onOpenAutoFocus={(event) => event.preventDefault()}
        onInteractOutside={keepWhenPinned}
        onEscapeKeyDown={keepWhenPinned}
        className={`rounded-2xl border-[#2E3238] bg-[#0D0E10] p-4 text-[#F2F0E8] shadow-2xl max-[899px]:hidden ${gpu ? 'w-[340px]' : 'w-[200px]'}`}
      >
        <div className="mb-3 flex items-center justify-between">
          <h2 className="text-sm font-semibold">{t('Computer load')}</h2>
          <button
            type="button"
            aria-pressed={pinned}
            aria-label={t('Keep open')}
            title={t('Keep open')}
            onClick={() => savePin(!pinned)}
            className={`grid h-7 w-7 place-items-center rounded-md transition-colors hover:bg-[#23272C] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#B8FF3C] ${pinned ? 'bg-[#23272C] text-[#B8FF3C]' : 'text-[#9A9CA2]'}`}
          >
            <Pin className={`h-4 w-4 ${pinned ? 'fill-current' : ''}`} />
          </button>
        </div>

        <div className={gpu ? 'grid grid-cols-2 gap-5' : ''}>
          {gpu && (
            <div className="min-w-0">
              <Dial label="GPU" usage={gpu.usage} memory={gpu.memoryUsed / gpu.memoryTotal} color={GPU_COLOR} />
              <Memory label="VRAM" used={gpu.memoryUsed} total={gpu.memoryTotal} name={gpuName(gpu.name)} />
            </div>
          )}
          <div className="min-w-0">
            <Dial label="CPU" usage={load.cpuUsage} memory={memory} color={CPU_COLOR} />
            <Memory label="RAM" used={load.memoryUsed} total={load.memoryTotal} name={cpuName(load.cpuName)} />
          </div>
        </div>

        <Pulse history={history} withGpu={gpu !== null} />

        <div className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-1 border-t border-[#23272C] pt-3 text-xs tabular-nums text-[#9A9CA2]">
          {gpu?.temperature != null && (
            <span className="inline-flex items-center gap-1" title={t('GPU temperature')}><Thermometer className="h-3.5 w-3.5" />{gpu.temperature}°</span>
          )}
          {gpu?.powerWatts != null && (
            <span className="inline-flex items-center gap-1" title={t('GPU power')}>
              <Zap className="h-3.5 w-3.5" />
              {Math.round(gpu.powerWatts)}{gpu.powerLimitWatts != null && `/${Math.round(gpu.powerLimitWatts)}`} {t('W')}
            </span>
          )}
          {app && (
            <span className="ml-auto" title={t('Processor and memory used by Ru-Meet and its helpers')}>
              <span className="font-semibold text-[#F2F0E8]">Ru-Meet</span> {Math.round(app.cpuUsage)}% · {gigabytes(app.memoryUsed)} {t('GB')}
            </span>
          )}
        </div>
      </PopoverContent>
    </Popover>
  );
}

function Memory({ label, used, total, name }: { label: string; used: number; total: number; name: string }) {
  const { t } = useI18n();
  return (
    <div className="mt-1 text-center">
      <p className="text-[13px] tabular-nums">
        <span className="text-[#9A9CA2]">{label}</span> <span className="font-semibold">{gigabytes(used)}</span>
        <span className="text-[#9A9CA2]"> / {gigabytes(total)} {t('GB')}</span>
      </p>
      <p className="truncate text-xs text-[#8C8D91]" title={name}>{name}</p>
    </div>
  );
}

function Pulse({ history, withGpu }: { history: LoadSample[]; withGpu: boolean }) {
  const { t } = useI18n();
  const offset = HISTORY - history.length;
  const height = (value: number) => Math.max(1, (value / 100) * 21);
  return (
    <figure className="mt-4">
      <svg viewBox={`0 0 ${HISTORY * 5} 46`} className="block w-full" aria-hidden="true">
        <line x1="0" x2={HISTORY * 5} y1="23" y2="23" stroke="#2E3238" />
        {history.map((sample, index) => {
          const x = (offset + index) * 5 + 1;
          return (
            <g key={sample.id}>
              <rect x={x} y={22 - height(withGpu ? sample.gpu : sample.cpu)} width="3" height={height(withGpu ? sample.gpu : sample.cpu)} rx="1.5" fill={withGpu ? GPU_COLOR : CPU_COLOR} />
              <rect x={x} y={24} width="3" height={height(sample.cpu)} rx="1.5" fill={CPU_COLOR} opacity=".75" />
            </g>
          );
        })}
      </svg>
      <figcaption className="mt-1 flex justify-between text-[11px] text-[#8C8D91]">
        <span>{t('2 minutes ago')}</span>
        <span>{t('now')}</span>
      </figcaption>
    </figure>
  );
}
