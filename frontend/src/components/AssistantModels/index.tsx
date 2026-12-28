'use client';

import { useLayoutEffect, useRef, useState, type ComponentType, type CSSProperties } from 'react';
import { AudioLines, BrainCircuit, Mic, PenLine, Settings2, UsersRound, Volume2 } from 'lucide-react';
import { DiarizationSettings } from '@/components/DiarizationSettings';
import { SummaryModelSettings } from '@/components/SummaryModelSettings';
import { SummarySpeechSettings } from '@/components/SummarySpeechSettings';
import { TranscriptSettings } from '@/components/TranscriptSettings';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Progress } from '@/components/ui/progress';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { useConfig } from '@/contexts/ConfigContext';
import { useI18n } from '@/lib/i18n';
import { cn } from '@/lib/utils';
import { useRecapWriter, useSpeakers, useSpeech, useSpeechRecognition, useSummaryModel, useTermCorrection, type PartState } from './parts';
import { Robot, ROBOT_ANCHORS, ROBOT_VIEW, type RobotPart } from './Robot';

interface PartInfo {
  title: string;
  icon: ComponentType<{ className?: string; style?: CSSProperties }>;
  color: string;
  details?: 'ears' | 'brain' | 'mouth' | 'eyes';
  area: string;
}

const PARTS: Record<RobotPart, PartInfo> = {
  brain: { title: 'Brain: summaries', icon: BrainCircuit, color: '#9333ea', details: 'brain', area: 'brain' },
  ears: { title: 'Ear: speech recognition', icon: Mic, color: '#0d9488', details: 'ears', area: 'ears' },
  eyes: { title: 'Eyes: who is speaking', icon: UsersRound, color: '#0284c7', details: 'eyes', area: 'eyes' },
  terms: { title: 'Second ear: terms', icon: AudioLines, color: '#059669', details: 'ears', area: 'terms' },
  mouth: { title: 'Mouth: reading aloud', icon: Volume2, color: '#ea580c', details: 'mouth', area: 'mouth' },
  hands: { title: 'Hands: recaps', icon: PenLine, color: '#db2777', details: 'brain', area: 'hands' },
};
const ORDER: RobotPart[] = ['brain', 'ears', 'eyes', 'terms', 'mouth', 'hands'];
const DETAILS_TITLES = { ears: 'Speech recognition', brain: 'Summary and recap models', mouth: 'Reading aloud', eyes: 'Speaker diarization' } as const;
const WIDE = 860;
const WIDE_AREAS = '". brain ." "ears robot eyes" "ears robot terms" "hands robot mouth"';
const NARROW_AREAS = '"robot robot" "brain ears" "eyes terms" "mouth hands"';

interface Line { part: RobotPart; path: string; x: number; y: number }

export function AssistantModels() {
  const { t } = useI18n();
  const { transcriptModelConfig, setTranscriptModelConfig } = useConfig();
  const [revision, setRevision] = useState(0);
  const [hovered, setHovered] = useState<RobotPart | null>(null);
  const [open, setOpen] = useState<RobotPart | null>(null);
  const [details, setDetails] = useState<keyof typeof DETAILS_TITLES | null>(null);
  const [wide, setWide] = useState(true);
  const [lines, setLines] = useState<Line[]>([]);
  const boardRef = useRef<HTMLDivElement>(null);
  const robotRef = useRef<HTMLDivElement>(null);
  const triggers = useRef<Partial<Record<RobotPart, HTMLButtonElement | null>>>({});

  const states: Record<RobotPart, PartState> = {
    ears: useSpeechRecognition(revision),
    terms: useTermCorrection(revision),
    brain: useSummaryModel(revision),
    mouth: useSpeech(revision),
    eyes: useSpeakers(revision),
    hands: useRecapWriter(),
  };
  const active = open ?? hovered;

  useLayoutEffect(() => {
    const board = boardRef.current;
    const robot = robotRef.current;
    if (!board || !robot) return;
    const measure = () => {
      const area = board.getBoundingClientRect();
      const isWide = area.width >= WIDE;
      setWide(isWide);
      if (!isWide) {
        setLines([]);
        return;
      }
      const figure = robot.getBoundingClientRect();
      setLines(ORDER.flatMap((part): Line[] => {
        const box = triggers.current[part]?.getBoundingClientRect();
        if (!box) return [];
        const anchor = ROBOT_ANCHORS[part];
        const x = figure.left - area.left + (anchor.x / ROBOT_VIEW.width) * figure.width;
        const y = figure.top - area.top + (anchor.y / ROBOT_VIEW.height) * figure.height;
        if (part === 'brain') {
          const note = document.getElementById('assistant-brain-note')?.getBoundingClientRect() ?? box;
          return [{ part, x, y, path: `M${x} ${note.bottom - area.top + 4}V${y}` }];
        }
        const fromLeft = box.left - area.left < x;
        const startX = (fromLeft ? box.right : box.left) - area.left;
        const startY = box.top - area.top + box.height / 2;
        const bend = fromLeft ? figure.left - area.left - 14 : figure.right - area.left + 14;
        return [{ part, x, y, path: `M${startX} ${startY}H${bend}V${y}H${x}` }];
      }));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(board);
    observer.observe(robot);
    Object.values(triggers.current).forEach((trigger) => { if (trigger) observer.observe(trigger); });
    return () => observer.disconnect();
  }, [wide]);

  const closeDetails = () => {
    setDetails(null);
    setRevision((current) => current + 1);
  };

  return (
    <section aria-label={t('AI models')} className="rounded-lg border border-slate-200 bg-white p-4 sm:p-6">
      <h3 className="text-lg font-semibold text-slate-900">{t('AI models')}</h3>
      <p className="mt-1 text-sm text-slate-600">{t('Everything the assistant hears, thinks and speaks with.')}</p>

      <div
        ref={boardRef}
        className="relative mt-5 grid items-center gap-x-10 gap-y-6"
        style={{
          gridTemplateAreas: wide ? WIDE_AREAS : NARROW_AREAS,
          gridTemplateColumns: wide ? 'minmax(0,1fr) minmax(300px,380px) minmax(0,1fr)' : 'repeat(2,minmax(0,1fr))',
        }}
      >
        <div ref={robotRef} className={cn('mx-auto w-full', !wide && 'max-w-[260px]')} style={{ gridArea: 'robot' }}>
          <Robot active={active} onActivate={setHovered} onPick={(part) => { if (!states[part].disabled) setOpen(part); }} className="block w-full" />
        </div>

        <svg className="pointer-events-none absolute inset-0 z-10 h-full w-full" aria-hidden="true">
          {lines.map(({ part, path, x, y }) => (
            <g key={part} style={{ opacity: active && active !== part ? 0.25 : 1, transition: 'opacity .25s' }}>
              <path d={path} fill="none" stroke={PARTS[part].color} strokeWidth={active === part ? 3 : 2} strokeLinejoin="round" />
              <circle cx={x} cy={y} r={active === part ? 7 : 5.5} fill={PARTS[part].color} stroke="#fff" strokeWidth="2.5" />
            </g>
          ))}
        </svg>

        {ORDER.map((part) => (
          <PartCard
            key={part}
            part={part}
            state={states[part]}
            active={active === part}
            open={open === part}
            wide={wide}
            triggerRef={(element) => { triggers.current[part] = element; }}
            onOpenChange={(next) => setOpen(next ? part : null)}
            onHover={(over) => setHovered(over ? part : null)}
            onDetails={() => setDetails(PARTS[part].details ?? null)}
          />
        ))}
      </div>

      <p className="mt-5 text-xs text-slate-500">{t('Silero VAD finds speech and RUAccent places stress marks. They work on their own.')}</p>

      <Dialog open={details !== null} onOpenChange={(next) => { if (!next) closeDetails(); }}>
        <DialogContent className="max-h-[85vh] max-w-3xl overflow-y-auto">
          <DialogHeader>
            <DialogTitle>{details && t(DETAILS_TITLES[details])}</DialogTitle>
            <DialogDescription>{t('Download, delete and set up models.')}</DialogDescription>
          </DialogHeader>
          <div className="min-w-0">
            {details === 'ears' && <TranscriptSettings transcriptModelConfig={transcriptModelConfig} setTranscriptModelConfig={setTranscriptModelConfig} />}
            {details === 'brain' && <SummaryModelSettings />}
            {details === 'mouth' && <SummarySpeechSettings />}
            {details === 'eyes' && <DiarizationSettings />}
          </div>
        </DialogContent>
      </Dialog>
    </section>
  );
}

interface PartCardProps {
  part: RobotPart;
  state: PartState;
  active: boolean;
  open: boolean;
  wide: boolean;
  triggerRef: (element: HTMLButtonElement | null) => void;
  onOpenChange: (open: boolean) => void;
  onHover: (over: boolean) => void;
  onDetails: () => void;
}

function PartCard({ part, state, active, open, wide, triggerRef, onOpenChange, onHover, onDetails }: PartCardProps) {
  const { t } = useI18n();
  const { title, icon: Icon, color, area } = PARTS[part];
  const id = `assistant-${part}`;
  const busy = state.progress !== null;

  return (
    <div
      className={cn('relative z-20 w-full', wide && part === 'brain' && 'mx-auto max-w-[340px]')}
      style={{ gridArea: area }}
      onMouseEnter={() => onHover(true)}
      onMouseLeave={() => onHover(false)}
      onFocus={() => onHover(true)}
      onBlur={() => onHover(false)}
    >
      <div className="mb-1.5 flex items-center gap-2">
        <Icon className="h-5 w-5 shrink-0" style={{ color }} />
        <label id={`${id}-label`} htmlFor={id} className="min-w-0 flex-1 text-sm font-semibold text-slate-900">{t(title)}</label>
        <Button type="button" variant="ghost" size="icon" className="h-7 w-7 shrink-0 text-slate-500" title={t('Set up')} aria-label={`${t(title)}: ${t('Set up')}`} onClick={onDetails}>
          <Settings2 className="h-4 w-4" />
        </Button>
      </div>
      <Select value={state.value} open={open} onOpenChange={onOpenChange} onValueChange={state.choose} disabled={state.disabled || busy || !state.options.length}>
        <SelectTrigger
          id={id}
          ref={triggerRef}
          aria-describedby={`${id}-note`}
          className="h-10 bg-white transition-shadow"
          style={active ? { borderColor: color, boxShadow: `0 0 0 3px ${color}2e` } : undefined}
        >
          <SelectValue placeholder={t('Choose a model')} />
        </SelectTrigger>
        <SelectContent>
          {state.options.map((option) => (
            <SelectItem key={option.value} value={option.value} disabled={option.disabled}>
              {option.label}
              {option.hint && <span className="ml-2 text-xs text-slate-500">{option.hint}</span>}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      <div id={`${id}-note`} className="mt-1.5 min-h-4 text-xs text-slate-500">
        {busy ? (
          <span role="status" className="flex items-center gap-2">
            {t('Downloading...')}
            {typeof state.progress === 'number' && <><Progress value={state.progress} className="h-1.5 flex-1" aria-label={t('Downloading...')} /><span className="tabular-nums">{state.progress}%</span></>}
          </span>
        ) : state.note}
      </div>
    </div>
  );
}
