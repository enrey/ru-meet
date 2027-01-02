'use client';

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useRouter } from 'next/navigation';
import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { FileText, Loader2, NotebookText, Pause, Pencil, Play, Search, Volume2, X, type LucideIcon } from 'lucide-react';
import { Dialog, DialogContent, DialogFooter, DialogTitle } from '@/components/ui/dialog';
import { PhoneToggle } from '@/components/Phone/PhoneSync';
import { VisuallyHidden } from '@/components/ui/visually-hidden';
import { formatPlaybackTime, useMeetingPlayer } from '@/contexts/MeetingPlaybackContext';
import { groupByDate } from '@/lib/date-groups';
import { getIntlLocale, useI18n, type TranslateFn } from '@/lib/i18n';
import { CreateRecapDialog, SOURCE_TYPES } from './create-recap-dialog';
import { recapStatus, useRecapsLibrary, type RecapListItem } from './recaps-library';
import type { RecapStatus } from './useRecapFolders';

type SourceKind = keyof typeof SOURCE_TYPES;

type SourceFilter = 'all' | SourceKind;

const STATUS: Record<RecapStatus, { label: string; icon: LucideIcon; badge: string; row: string }> = {
  voiced: { label: 'Voiced', icon: Volume2, badge: 'bg-emerald-50 text-emerald-700 ring-emerald-200', row: 'bg-indigo-50 text-indigo-600' },
  text: { label: 'Text ready', icon: FileText, badge: 'bg-indigo-50 text-indigo-700 ring-indigo-200', row: 'bg-sky-50 text-sky-600' },
  draft: { label: 'Draft', icon: Pencil, badge: 'bg-slate-100 text-slate-600 ring-slate-200', row: 'bg-slate-100 text-slate-500' },
};

const SOURCE_KINDS = Object.keys(SOURCE_TYPES) as SourceKind[];
const isSourceKind = (kind: string): kind is SourceKind => kind in SOURCE_TYPES;

const ROW_GRID = 'grid grid-cols-[minmax(0,1fr)_176px_108px] lg:grid-cols-[minmax(0,1fr)_120px_176px_108px] xl:grid-cols-[minmax(0,1fr)_110px_120px_176px_108px] 2xl:grid-cols-[minmax(0,1fr)_110px_80px_110px_120px_176px_108px] items-center gap-3 px-4 xl:gap-4 xl:px-5';

const recapHref = (id: string) => `/lecture-recaps/detail?id=${encodeURIComponent(id)}`;

/** Each source kind once, with how many sources of it the recap has. */
function SourcesCell({ recap, t }: { recap: RecapListItem; t: TranslateFn }) {
  const counts = new Map<SourceKind, number>();
  for (const kind of recap.sources) {
    if (isSourceKind(kind)) counts.set(kind, (counts.get(kind) ?? 0) + 1);
  }
  if (!counts.size) return <span className="text-sm text-slate-400">—</span>;
  return (
    <div className="flex flex-wrap items-center gap-2">
      {SOURCE_KINDS.filter((kind) => counts.has(kind)).map((kind) => {
        const { icon: Icon, label } = SOURCE_TYPES[kind];
        const count = counts.get(kind) ?? 0;
        const title = count > 1 ? `${t(label)}: ${count}` : t(label);
        return (
          <span key={kind} title={title} aria-label={title} className="inline-flex items-center gap-1 text-xs tabular-nums text-slate-600">
            <Icon aria-hidden className="h-4 w-4 text-slate-500" />
            {count > 1 && count}
          </span>
        );
      })}
    </div>
  );
}

function SegmentedFilter<T extends string>({
  options,
  value,
  onChange,
  label,
}: {
  options: { value: T; label: string; icon?: LucideIcon }[];
  value: T;
  onChange: (value: T) => void;
  label: string;
}) {
  return (
    <div className="flex gap-1 rounded-lg bg-slate-200/70 p-1" role="tablist" aria-label={label}>
      {options.map(({ value: option, label: text, icon: Icon }) => (
        <button
          key={option}
          type="button"
          role="tab"
          aria-selected={value === option}
          onClick={() => onChange(option)}
          title={text}
          className={`inline-flex items-center gap-1.5 rounded-md px-3 py-1 text-sm font-semibold transition-colors ${
            value === option ? 'bg-white text-slate-900 shadow-sm' : 'text-slate-600 hover:text-slate-900'
          }`}
        >
          {Icon && <Icon aria-hidden className="h-3.5 w-3.5" />}
          {text}
        </button>
      ))}
    </div>
  );
}

export default function LectureRecapsPage() {
  const { t } = useI18n();
  const router = useRouter();
  const player = useMeetingPlayer();
  const { recaps, error, reload, setRecaps, selected, inView, rowDrag, moveMenu, folderName } = useRecapsLibrary();
  const [query, setQuery] = useState('');
  const [sourceFilter, setSourceFilter] = useState<SourceFilter>('all');
  const [renaming, setRenaming] = useState<{ id: string; title: string } | null>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        searchInputRef.current?.focus();
        searchInputRef.current?.select();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  const visible = useMemo(() => {
    const needle = query.trim().toLowerCase();
    return (recaps ?? []).filter((recap) => {
      if (!inView({ id: recap.id, title: recap.title, status: recapStatus(recap) })) return false;
      if (sourceFilter !== 'all' && !recap.sources.includes(sourceFilter)) return false;
      return !needle || recap.title.toLowerCase().includes(needle);
    });
  }, [recaps, query, sourceFilter, inView]);

  const groups = useMemo(() => groupByDate(visible, t), [visible, t]);
  const timeFormat = useMemo(() => new Intl.DateTimeFormat(getIntlLocale(), { hour: '2-digit', minute: '2-digit' }), []);
  const dateFormat = useMemo(() => new Intl.DateTimeFormat(getIntlLocale(), { day: 'numeric', month: 'short', weekday: 'short' }), []);

  const sourceOptions = useMemo(() => [
    { value: 'all' as SourceFilter, label: t('All sources') },
    ...SOURCE_KINDS.map((kind) => ({ value: kind as SourceFilter, label: t(SOURCE_TYPES[kind].label), icon: SOURCE_TYPES[kind].icon })),
  ], [t]);

  const openRecap = useCallback((id: string) => router.push(recapHref(id)), [router]);

  const handleRenameConfirm = async () => {
    if (!renaming) return;
    const title = renaming.title.trim();
    if (!title) {
      toast.error(t('Enter a recap title'));
      return;
    }
    try {
      await invoke('rename_recap', { id: renaming.id, title });
      setRecaps((current) => current?.map((recap) => (recap.id === renaming.id ? { ...recap, title } : recap)) ?? current);
      player?.setTitle(renaming.id, title, 'summary');
      toast.success(t('Recap title updated'));
      setRenaming(null);
    } catch (reason) {
      toast.error(t('Could not rename recap'), { description: t(String(reason)) });
    }
  };

  const total = recaps?.length ?? 0;

  return (
    <div className="flex h-full min-w-0 flex-col p-4 xl:p-6">
      <header className="flex flex-wrap items-center gap-3">
        <h1 className="max-w-full truncate text-xl font-bold uppercase tracking-tight text-slate-900">{selected.name}</h1>
        <span className="rounded-md border border-slate-200 bg-white px-2 py-0.5 text-sm font-semibold tabular-nums text-slate-600">{visible.length}</span>
        <div className="ml-auto flex items-center gap-2">
          <CreateRecapDialog onCreated={(id) => {
            reload();
            openRecap(id);
          }} />
        </div>
      </header>

      <div className="mt-5 flex flex-wrap items-center gap-3">
        <div className="flex h-10 min-w-44 max-w-md flex-1 items-center gap-2 rounded-lg border border-slate-200 bg-white px-3 shadow-sm focus-within:border-indigo-300 focus-within:ring-2 focus-within:ring-indigo-100">
          <Search className="h-4 w-4 text-slate-400" />
          <input
            ref={searchInputRef}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => event.key === 'Escape' && setQuery('')}
            placeholder={t('Search recap titles')}
            className="min-w-0 flex-1 bg-transparent text-sm outline-none placeholder:text-slate-400"
          />
          {query ? (
            <button type="button" onClick={() => setQuery('')} aria-label={t('Clear')} className="text-slate-400 hover:text-slate-600">
              <X className="h-4 w-4" />
            </button>
          ) : (
            <kbd className="rounded border border-slate-200 bg-slate-50 px-1.5 py-0.5 text-[11px] text-slate-500">Ctrl K</kbd>
          )}
        </div>
        <SegmentedFilter label={t('Sources')} value={sourceFilter} onChange={setSourceFilter} options={sourceOptions} />
      </div>

      {error && (
        <div role="alert" className="mt-4 flex flex-wrap items-center justify-between gap-3 rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-sm text-red-800">
          <p>{t('Could not load recaps')}</p>
          <button
            type="button"
            onClick={reload}
            className="rounded-lg border border-red-200 bg-white px-3 py-1.5 text-sm font-semibold text-red-700 shadow-sm hover:bg-red-50"
          >
            {t('Retry')}
          </button>
        </div>
      )}

      <div className="mt-4 flex min-h-0 flex-1 flex-col overflow-hidden rounded-xl border border-slate-200 bg-white shadow-sm">
        <div className={`${ROW_GRID} h-10 shrink-0 border-b border-slate-200 bg-slate-100/80 text-[11px] font-bold uppercase tracking-wider text-slate-500`}>
          <div>{t('Title and folder')}</div>
          <div className="hidden xl:block">{t('Date')}</div>
          <div className="hidden 2xl:block">{t('Duration')}</div>
          <div className="hidden 2xl:block">{t('Sources')}</div>
          <div className="hidden lg:block">{t('Status')}</div>
          <div>{t('Phone')}</div>
          <div />
        </div>

        <div className="custom-scrollbar min-h-0 flex-1 overflow-y-auto">
          {recaps === null && !error ? (
            <p role="status" className="flex h-full items-center justify-center gap-2 p-10 text-sm text-slate-500">
              <Loader2 aria-hidden className="h-4 w-4 motion-safe:animate-spin" />
              {t('Loading...')}
            </p>
          ) : groups.length === 0 ? (
            <div className="flex h-full flex-col items-center justify-center gap-2 p-10 text-center">
              <div className="mb-1 grid h-14 w-14 place-items-center rounded-2xl bg-slate-100 text-slate-400">
                <NotebookText className="h-7 w-7" />
              </div>
              <p className="font-semibold text-slate-700">{total === 0 ? t('No recaps yet') : t('Nothing found')}</p>
              <p className="text-sm text-slate-500">
                {total === 0 ? t('Create a recap from text, transcripts, or media.') : t('Try a different query or filter.')}
              </p>
            </div>
          ) : (
            groups.map((group) => (
              <section key={group.label}>
                <h2 className="sticky top-0 z-[1] flex items-center gap-2 border-b border-slate-100 bg-slate-50/95 px-5 py-2 text-xs font-semibold text-slate-600 backdrop-blur">
                  {group.label}
                  <span className="rounded-full bg-slate-200/70 px-1.5 text-[11px] font-medium tabular-nums text-slate-500">
                    {group.items.length}
                  </span>
                </h2>
                {group.items.map((recap) => {
                  const { id, title, audio } = recap;
                  const folder = folderName(id);
                  const created = new Date(recap.createdAt);
                  const status = STATUS[recapStatus(recap)];
                  const StatusIcon = status.icon;
                  const source = audio ? `${convertFileSrc(audio.path)}?v=${audio.duration}` : null;
                  const active = player?.session?.meetingId === id
                    && player.session.track === 'summary'
                    && player.session.source === source;
                  const playing = Boolean(active && player?.isPlaying);
                  const PlayIcon = playing ? Pause : Play;
                  const togglePlayback = () => {
                    if (!player || !source || !audio) return;
                    if (active) {
                      player.toggle();
                    } else {
                      player.open({ meetingId: id, title, track: 'summary', source, fallbackDuration: audio.duration });
                      player.play();
                    }
                  };
                  return (
                    <div
                      key={id}
                      {...rowDrag({ id, title, status: recapStatus(recap) })}
                      role="button"
                      tabIndex={0}
                      onClick={() => openRecap(id)}
                      onKeyDown={(event) => {
                        if (event.target !== event.currentTarget) return;
                        if (event.key === 'Enter' || event.key === ' ') {
                          event.preventDefault();
                          openRecap(id);
                        }
                      }}
                      className={`${ROW_GRID} group relative min-h-[60px] cursor-pointer py-2 border-b border-slate-100 outline-none transition-colors duration-150 last:border-b-0 hover:bg-slate-50 focus-visible:bg-indigo-50/60 focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-indigo-200 ${
                        active ? 'bg-indigo-50/60 before:absolute before:inset-y-2 before:left-0 before:w-1 before:rounded-r before:bg-indigo-500' : ''
                      }`}
                    >
                      <div className="flex min-w-0 items-center gap-3">
                        <div className={`grid h-9 w-9 shrink-0 place-items-center rounded-lg ${status.row}`}>
                          <NotebookText className="h-4 w-4" />
                        </div>
                        <div className="min-w-0">
                          <div className="truncate text-sm font-semibold text-slate-900" title={title}>{title}</div>
                          <span
                            className={`mt-1 inline-block max-w-full truncate rounded px-1.5 py-0.5 text-[11px] font-medium ${folder ? 'bg-indigo-50 text-indigo-900' : 'bg-slate-100 text-slate-600'}`}
                            title={folder}
                          >
                            {folder ?? t('Unfiled')}
                          </span>
                        </div>
                      </div>
                      <div className="hidden text-sm tabular-nums text-slate-800 xl:block">
                        {timeFormat.format(created)}
                        <div className="text-xs text-slate-500">{dateFormat.format(created)}</div>
                      </div>
                      <div className="hidden text-sm tabular-nums text-slate-700 2xl:block">
                        {audio ? formatPlaybackTime(audio.duration) : <span className="text-slate-400">—</span>}
                      </div>
                      <div className="hidden min-w-0 2xl:block">
                        <SourcesCell recap={recap} t={t} />
                      </div>
                      <div className="hidden lg:block">
                        <span className={`inline-flex items-center gap-1.5 rounded-md px-2 py-0.5 text-xs font-medium ring-1 ring-inset ${status.badge}`}>
                          <StatusIcon aria-hidden className="h-3 w-3" />
                          {t(status.label)}
                        </span>
                      </div>
                      <div className="min-w-0">
                        <PhoneToggle recapId={id} title={title} />
                      </div>
                      <div className="flex items-center justify-end gap-1">
                        {moveMenu(id)}
                        <button
                          type="button"
                          aria-label={t('Rename')}
                          title={t('Rename')}
                          onClick={(event) => {
                            event.stopPropagation();
                            setRenaming({ id, title });
                          }}
                          className="grid h-8 w-8 place-items-center rounded-md border border-slate-200 bg-white text-slate-500 opacity-0 shadow-sm transition-[opacity,color,border-color] hover:border-indigo-200 hover:text-indigo-600 focus-visible:opacity-100 group-hover:opacity-100 group-focus-within:opacity-100"
                        >
                          <Pencil className="h-3.5 w-3.5" />
                        </button>
                        {audio ? (
                          <button
                            type="button"
                            title={t(playing ? 'Pause' : 'Play')}
                            aria-label={t(playing ? 'Pause {title}' : 'Play {title}', { title })}
                            aria-pressed={playing}
                            onMouseDown={(event) => event.preventDefault()}
                            onClick={(event) => {
                              event.stopPropagation();
                              togglePlayback();
                            }}
                            className={`grid h-8 w-8 shrink-0 place-items-center rounded-full transition-colors ${
                              playing ? 'bg-indigo-600 text-on-accent hover:bg-indigo-700' : 'bg-indigo-50 text-indigo-700 hover:bg-indigo-100'
                            }`}
                          >
                            <PlayIcon aria-hidden className="h-3.5 w-3.5" />
                          </button>
                        ) : (
                          <span className="h-8 w-8 shrink-0" aria-hidden />
                        )}
                      </div>
                    </div>
                  );
                })}
              </section>
            ))
          )}
        </div>
      </div>

      <Dialog open={renaming !== null} onOpenChange={(open) => !open && setRenaming(null)}>
        <DialogContent className="sm:max-w-[425px]">
          <VisuallyHidden>
            <DialogTitle>{t('Rename recap')}</DialogTitle>
          </VisuallyHidden>
          <div className="py-4">
            <h3 className="mb-4 text-lg font-semibold">{t('Rename recap')}</h3>
            <input
              type="text"
              aria-label={t('Title')}
              value={renaming?.title ?? ''}
              onChange={(event) => setRenaming((current) => current && { ...current, title: event.target.value })}
              onKeyDown={(event) => event.key === 'Enter' && void handleRenameConfirm()}
              className="w-full rounded-md border border-slate-300 px-3 py-2 focus:border-transparent focus:outline-none focus:ring-2 focus:ring-indigo-500"
              placeholder={t('Enter a recap title')}
              autoFocus
            />
          </div>
          <DialogFooter>
            <button
              type="button"
              onClick={() => setRenaming(null)}
              className="rounded-md bg-slate-100 px-4 py-2 text-sm font-medium text-slate-700 transition-colors hover:bg-slate-200"
            >
              {t('Cancel')}
            </button>
            <button
              type="button"
              onClick={() => void handleRenameConfirm()}
              className="rounded-md bg-indigo-600 px-4 py-2 text-sm font-medium text-on-accent transition-colors hover:bg-indigo-700"
            >
              {t('Save')}
            </button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
