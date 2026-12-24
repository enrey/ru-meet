import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import {
  AudioLines,
  Folder,
  FolderInput,
  FolderOpen,
  Hourglass,
  Loader2,
  Pencil,
  Plus,
  Sparkles,
  Star,
  Trash2,
} from 'lucide-react';
import { toast } from 'sonner';
import type { MeetingListItem } from '@/components/Sidebar/SidebarProvider';
import type { FolderAssignmentDto } from '@/bindings/FolderAssignmentDto';
import type { FolderSuggestionDto } from '@/bindings/FolderSuggestionDto';
import type { RecordingFolderDto } from '@/bindings/RecordingFolderDto';
import type { RecordingLibraryDto } from '@/bindings/RecordingLibraryDto';
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuPortal,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Switch } from '@/components/ui/switch';
import { useI18n } from '@/lib/i18n';
import { deleteMeeting } from '@/services/meetingDeletion';

const button =
  'inline-flex items-center justify-center gap-1 rounded-lg border border-slate-200 bg-white px-2 py-1.5 text-xs font-semibold hover:border-slate-600 disabled:opacity-50';
const primary =
  'inline-flex items-center justify-center gap-1 rounded-lg border border-slate-900 bg-indigo-600 px-3 py-1.5 text-xs font-semibold text-on-accent disabled:opacity-50';
const heading = 'font-mono text-[11px] font-bold uppercase tracking-wider text-slate-600';
const input = 'mt-1 w-full rounded-lg border border-slate-300 bg-white p-2 text-sm';
const TRASH = 'trash';
const CONFIDENT = 0.6;

const emptyLibrary: RecordingLibraryDto = { folders: [], assignments: [], autoClassify: false };

type Draft = RecordingFolderDto & { pendingMove?: string };
type Review = { suggestions: FolderSuggestionDto[]; chosen: Record<string, string | null> };

export function useRecordingFolders(meetings: MeetingListItem[], removeMeetings: (ids: string[]) => void) {
  const { t } = useI18n();
  const [library, setLibrary] = useState(emptyLibrary);
  const [loaded, setLoaded] = useState(false);
  const [view, setView] = useState('all');
  const [draft, setDraft] = useState<Draft>();
  const [deleting, setDeleting] = useState(false);
  const [drop, setDrop] = useState<string>();
  const [drag, setDrag] = useState<{ x: number; y: number; title: string }>();
  const [saving, setSaving] = useState(false);
  const [progress, setProgress] = useState<{ done: number; total: number }>();
  const [review, setReview] = useState<Review>();
  const [clearing, setClearing] = useState<RecordingFolderDto>();
  const { folders, autoClassify } = library;

  const reload = useCallback(async () => {
    try {
      setLibrary(await invoke<RecordingLibraryDto>('recording_folders_get'));
      setLoaded(true);
    } catch (error) {
      console.error(error);
      toast.error(t('Could not load folders'));
    }
  }, [t]);

  useEffect(() => {
    void reload();
    const unlisten = [
      listen('recording-folders-changed', () => void reload()),
      listen<{ done: number; total: number }>('recording-classify-progress', (e) => setProgress(e.payload)),
    ];
    return () => unlisten.forEach((p) => void p.then((f) => f()));
  }, [reload]);

  const byMeeting = useMemo(() => {
    const map = new Map<string, FolderAssignmentDto>();
    for (const a of library.assignments) map.set(a.meetingId, a);
    return map;
  }, [library.assignments]);
  const assignments = useMemo(() => {
    const map: Record<string, string | null> = {};
    for (const a of library.assignments) map[a.meetingId] = a.folderId;
    return map;
  }, [library.assignments]);

  const folderOf = (id: string) => byMeeting.get(id)?.folderId ?? null;
  const waiting = (id: string) => byMeeting.get(id)?.source === 'unclear';
  const isNew = useCallback((id: string) => !!byMeeting.get(id)?.isNew, [byMeeting]);
  const preparing = meetings.filter((m) => waiting(m.id));
  const unfiled = meetings.filter((m) => !folderOf(m.id) && !waiting(m.id));
  const classifiable = unfiled.filter((m) => byMeeting.get(m.id)?.source !== 'manual');

  const overview = [
    { id: 'all', name: t('All recordings'), icon: AudioLines, count: meetings.length },
    { id: 'none', name: t('Unfiled'), icon: FolderOpen, count: unfiled.length },
    ...(preparing.length
      ? [{ id: 'prepare', name: t('Needs preparation'), icon: Hourglass, count: preparing.length }]
      : []),
    { id: 'favorites', name: t('Favorites'), icon: Star, count: meetings.filter((m) => m.isFavorite).length },
  ];
  const selected =
    [...overview, ...folders.map((f) => ({ id: f.id, name: f.name }))].find((f) => f.id === view) ?? overview[0];

  const inView = useCallback(
    (meeting: MeetingListItem) => {
      const entry = byMeeting.get(meeting.id);
      switch (view) {
        case 'all':
          return true;
        case 'favorites':
          return meeting.isFavorite;
        case 'prepare':
          return entry?.source === 'unclear';
        case 'none':
          return !entry?.folderId && entry?.source !== 'unclear';
        default:
          return entry?.folderId === view;
      }
    },
    [byMeeting, view]
  );

  async function run<T>(action: () => Promise<T>, failure: string) {
    setSaving(true);
    try {
      return await action();
    } catch (error) {
      console.error(error);
      toast.error(t(failure), { description: String(error) });
      return undefined;
    } finally {
      setSaving(false);
    }
  }

  async function move(meetingId: string, target: string) {
    await run(async () => {
      await invoke('recording_folders_move', {
        moves: [{ meetingId, folderId: target === 'none' ? null : target }],
        source: 'manual',
      });
      await reload();
    }, 'Could not save folders');
  }

  function edit(folder?: RecordingFolderDto, meetingId?: string) {
    setDeleting(false);
    setDraft({ ...(folder ?? { id: crypto.randomUUID(), name: '', description: '', icon: null }), pendingMove: meetingId });
  }
  const existing = folders.some((f) => f.id === draft?.id);
  const duplicate =
    draft && folders.some((f) => f.id !== draft.id && f.name.toLowerCase() === draft.name.trim().toLowerCase());

  async function submit() {
    if (!draft || duplicate || !draft.name.trim()) return;
    const { pendingMove, ...folder } = draft;
    const ok = await run(async () => {
      if (deleting) {
        await invoke('recording_folder_delete', { id: folder.id });
        if (view === folder.id) setView('all');
      } else {
        await invoke('recording_folder_save', { folder });
        if (pendingMove) {
          await invoke('recording_folders_move', {
            moves: [{ meetingId: pendingMove, folderId: folder.id }],
            source: 'manual',
          });
        }
      }
      await reload();
      return true;
    }, 'Could not save folders');
    if (ok) setDraft(undefined);
  }

  async function classify() {
    if (!classifiable.length) return;
    setProgress({ done: 0, total: classifiable.length });
    const suggestions = await run(
      () =>
        invoke<FolderSuggestionDto[]>('recording_folders_classify', {
          meetingIds: classifiable.map((m) => m.id),
        }),
      'Could not classify recordings'
    );
    setProgress(undefined);
    if (!suggestions) return;
    const chosen: Record<string, string | null> = {};
    for (const s of suggestions) chosen[s.meetingId] = s.folderId && s.confidence >= CONFIDENT ? s.folderId : null;
    setReview({ suggestions, chosen });
  }

  async function applyReview() {
    if (!review) return;
    const moves = Object.entries(review.chosen)
      .filter(([, folderId]) => folderId)
      .map(([meetingId, folderId]) => ({ meetingId, folderId }));
    const written = await run(async () => {
      const count = await invoke<number>('recording_folders_move', { moves, source: 'ai' });
      await reload();
      return count;
    }, 'Could not save folders');
    if (written === undefined) return;
    toast.success(t('Sorted recordings: {count}', { count: written }));
    setReview(undefined);
  }

  async function prepare() {
    let started = 0;
    for (const meeting of preparing) {
      try {
        await invoke('process_meeting', { meetingId: meeting.id });
        started++;
      } catch (error) {
        console.error(error);
      }
    }
    toast.info(t('Preparing recordings: {count}', { count: started }), {
      description: t('They will be classified again when processing ends.'),
    });
  }

  async function clearTrash() {
    if (!clearing) return;
    const ids = meetings.filter((m) => folderOf(m.id) === clearing.id).map((m) => m.id);
    const deleted: string[] = [];
    await run(async () => {
      for (const meetingId of ids) {
        await deleteMeeting(meetingId);
        deleted.push(meetingId);
      }
    }, 'Failed to delete meeting');
    removeMeetings(deleted);
    await reload();
    if (deleted.length) toast.success(t('Deleted recordings: {count}', { count: deleted.length }));
    setClearing(undefined);
  }

  async function createDefaults() {
    await run(async () => {
      await invoke('recording_folders_create_defaults');
      await reload();
    }, 'Could not save folders');
  }

  const disabled = !loaded || saving || !!progress;
  function moveMenu(id: string, nested = false) {
    const menuClass = 'max-h-80 max-w-72 overflow-y-auto';
    const items = (
      <>
        <DropdownMenuItem onSelect={() => edit(undefined, id)}>
          <Plus size={16} />
          {t('New folder')}
        </DropdownMenuItem>
        {[{ id: 'none', name: t('Unfiled'), icon: null as string | null }, ...folders].map((f) => (
          <DropdownMenuItem
            key={f.id}
            disabled={(folderOf(id) ?? 'none') === f.id}
            onSelect={() => void move(id, f.id)}
          >
            {f.icon === TRASH ? <Trash2 size={16} /> : <Folder size={16} />}
            <span className="truncate">{f.name}</span>
          </DropdownMenuItem>
        ))}
      </>
    );
    if (nested) {
      return (
        <DropdownMenuSub>
          <DropdownMenuSubTrigger disabled={disabled}>
            <FolderInput size={16} />
            {t('To folder')}
          </DropdownMenuSubTrigger>
          <DropdownMenuPortal>
            <DropdownMenuSubContent className={menuClass}>{items}</DropdownMenuSubContent>
          </DropdownMenuPortal>
        </DropdownMenuSub>
      );
    }
    return (
      <DropdownMenu>
        <DropdownMenuTrigger disabled={disabled} className={button} title={t('Move to folder')}>
          <FolderInput size={16} />
          <span className="hidden lg:inline">{t('To folder')}</span>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className={menuClass}>
          {items}
        </DropdownMenuContent>
      </DropdownMenu>
    );
  }

  const origin = useRef<{ x: number; y: number; dragging: boolean } | null>(null);
  /** Pointer capture, not HTML drag and drop: it works inside WebView2 while Tauri takes native file drops. */
  function rowDrag(meeting: MeetingListItem) {
    function targetAt(e: React.PointerEvent) {
      return document.elementFromPoint(e.clientX, e.clientY)
        ?.closest<HTMLElement>('[data-folder-target]')?.dataset.folderTarget;
    }
    return {
      onPointerDown(e: React.PointerEvent<HTMLDivElement>) {
        if (!e.isPrimary || e.button !== 0) return;
        origin.current = null;
        if (disabled || !(e.target instanceof Element) || !e.currentTarget.contains(e.target)
          || e.target.closest('button, a, input, [role="menuitem"]')) return;
        origin.current = { x: e.clientX, y: e.clientY, dragging: false };
        e.currentTarget.setPointerCapture(e.pointerId);
      },
      onPointerMove(e: React.PointerEvent<HTMLDivElement>) {
        const start = origin.current;
        if (!start || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
        if (!start.dragging && Math.hypot(e.clientX - start.x, e.clientY - start.y) < 5) return;
        start.dragging = true;
        setDrop(targetAt(e));
        setDrag({ x: e.clientX, y: e.clientY, title: meeting.title });
      },
      onPointerUp(e: React.PointerEvent<HTMLDivElement>) {
        if (!origin.current?.dragging || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
        const target = targetAt(e);
        if (target) void move(meeting.id, target);
      },
      onLostPointerCapture() {
        setDrop(undefined);
        setDrag(undefined);
      },
      /** A captured pointer still clicks the row after a drop, even outside a folder. */
      onClickCapture(e: React.MouseEvent<HTMLDivElement>) {
        if (e.detail && origin.current?.dragging) {
          e.preventDefault();
          e.stopPropagation();
          origin.current = null;
        }
      },
    };
  }

  function item(
    id: string,
    name: string,
    count: number,
    Icon: typeof Folder,
    folder?: RecordingFolderDto,
    fresh = 0
  ) {
    const active = view === id || drop === id;
    const trash = folder?.icon === TRASH;
    return (
      <div
        key={id}
        data-folder-target={folder || id === 'none' ? id : undefined}
        className={`group flex items-center rounded-lg border px-2 ${
          active ? 'border-slate-900 bg-indigo-50' : 'border-transparent bg-slate-50 hover:border-slate-300'
        } ${drop === id ? 'ring-2 ring-indigo-500' : ''}`}
      >
        <button
          className="flex min-w-0 flex-1 items-center gap-2 py-2.5 text-[13px] font-semibold"
          aria-pressed={view === id}
          onClick={() => setView(id)}
        >
          <Icon size={16} className="shrink-0" />
          <span className={`truncate ${fresh ? 'font-bold text-indigo-900' : ''}`} title={name}>
            {name}
          </span>
          <span className="ml-auto flex items-center gap-1.5">
            {fresh > 0 && (
              <span
                className="rounded-full bg-indigo-600 px-1.5 font-mono text-[11px] font-bold text-on-accent"
                title={t('New: {count}', { count: fresh })}
              >
                {fresh}
              </span>
            )}
            <span className="font-mono text-xs text-slate-500">{count}</span>
          </span>
        </button>
        {trash && count > 0 && (
          <button
            className="ml-1 p-1 text-slate-500 hover:text-red-600"
            title={t('Empty trash')}
            disabled={disabled}
            onClick={() => setClearing(folder)}
          >
            <Trash2 size={14} />
          </button>
        )}
        {folder && (
          <button
            className="ml-1 p-1 text-slate-500 hover:text-slate-900"
            title={t('Edit folder')}
            onClick={() => edit(folder)}
          >
            <Pencil size={13} />
          </button>
        )}
      </div>
    );
  }

  const suggestionGroups = useMemo(() => {
    if (!review) return [];
    const titles = new Map(meetings.map((m) => [m.id, m.title]));
    const rows = review.suggestions.map((s) => ({ ...s, title: titles.get(s.meetingId) ?? s.meetingId }));
    return [
      ...folders.map((f) => ({ key: f.id, name: f.name, rows: rows.filter((r) => r.folderId === f.id) })),
      {
        key: 'none',
        name: t('No fitting folder'),
        rows: rows.filter((r) => !r.folderId && !r.needsPreparation),
      },
      { key: 'prepare', name: t('Needs preparation'), rows: rows.filter((r) => r.needsPreparation) },
    ].filter((g) => g.rows.length);
  }, [review, folders, meetings, t]);
  const chosenCount = review ? Object.values(review.chosen).filter(Boolean).length : 0;

  const rail = (
    <aside className="flex w-[24%] min-w-[205px] max-w-[340px] shrink-0 flex-col gap-5 overflow-y-auto border-r border-slate-200 bg-white p-3 text-slate-900 xl:p-4">
      <section className="space-y-1">
        <h2 className={heading}>{t('Overview')}</h2>
        {overview.map((f) => item(f.id, f.name, f.count, f.icon))}
      </section>
      <section className="space-y-1">
        <div className="flex items-center justify-between pb-1">
          <h2 className={heading}>{t('Folders')}</h2>
          <button disabled={disabled} onClick={() => edit()} className={button}>
            <Plus size={14} />
            {t('Folder')}
          </button>
        </div>
        {folders.map((f) => {
          const inside = meetings.filter((m) => folderOf(m.id) === f.id);
          return item(f.id, f.name, inside.length, f.icon === TRASH ? Trash2 : Folder, f, inside.filter((m) => isNew(m.id)).length);
        })}
        {loaded && !folders.length && (
          <div className="rounded-lg border border-dashed border-slate-300 p-3 text-xs leading-5 text-slate-600">
            {t('Create folders and describe what goes in each: AI files recordings by these descriptions.')}
            <button className={button + ' mt-2 w-full'} disabled={disabled} onClick={() => void createDefaults()}>
              <Sparkles size={14} />
              {t('Create suggested folders')}
            </button>
          </div>
        )}
      </section>
      <section className="mt-auto rounded-xl border border-slate-200 bg-slate-50 p-3">
        <label className="flex items-center gap-1.5 text-[13px] font-semibold">
          <Sparkles size={16} />
          {t('Auto-classification')}
          <Switch
            className="ml-auto"
            checked={autoClassify}
            disabled={disabled || !folders.length}
            onCheckedChange={(enabled) =>
              void run(async () => {
                await invoke('recording_folders_set_auto', { enabled });
                await reload();
              }, 'Could not save folders')
            }
          />
        </label>
        <p className="my-3 text-xs leading-5 text-slate-600">
          {t('AI files each new recording after processing, by the folder descriptions.')}
        </p>
        <div className="flex flex-wrap gap-1">
          <button
            className={primary}
            disabled={disabled || !folders.length || !classifiable.length}
            onClick={() => void classify()}
          >
            {progress ? <Loader2 size={14} className="animate-spin" /> : <Sparkles size={14} />}
            {progress
              ? t('Classifying {done} of {total}', { done: progress.done, total: progress.total })
              : t('Classify with AI ({count})', { count: classifiable.length })}
          </button>
          {preparing.length > 0 && (
            <button className={button} disabled={disabled} onClick={() => void prepare()}>
              <Hourglass size={14} />
              {t('Prepare ({count})', { count: preparing.length })}
            </button>
          )}
        </div>
      </section>
      {drag && (
        <span
          className="pointer-events-none fixed z-50 max-w-xs truncate rounded-lg border border-slate-900 bg-indigo-50 p-2 text-xs shadow-lg"
          style={{ left: drag.x + 10, top: drag.y + 10 }}
        >
          {drag.title}
        </span>
      )}
      <Dialog open={!!draft} onOpenChange={(open) => !open && setDraft(undefined)}>
        <DialogContent aria-describedby={undefined} className="max-h-[85vh] overflow-y-auto">
          <DialogTitle>{deleting ? t('Delete folder?') : existing ? t('Edit folder') : t('New folder')}</DialogTitle>
          {draft && (
            <form
              className="grid gap-4 text-sm"
              onSubmit={(e) => {
                e.preventDefault();
                void submit();
              }}
            >
              {deleting ? (
                <p>{t('Recordings in “{name}” will become unfiled.', { name: draft.name })}</p>
              ) : (
                <>
                  <label>
                    {t('Folder name')}
                    <input
                      autoFocus
                      required
                      maxLength={80}
                      className={input}
                      value={draft.name}
                      onChange={(e) => setDraft({ ...draft, name: e.target.value })}
                    />
                  </label>
                  {duplicate && <p className="text-red-600">{t('Folder already exists')}</p>}
                  <label>
                    {t('What goes here')}
                    <textarea
                      rows={4}
                      maxLength={600}
                      className={input}
                      placeholder={t('For example: work calls of exactly two people, one-on-one with a manager')}
                      value={draft.description}
                      onChange={(e) => setDraft({ ...draft, description: e.target.value })}
                    />
                  </label>
                  <p className="-mt-2 text-xs text-slate-600">
                    {t('AI reads this description when it files recordings.')}
                  </p>
                  <label className="flex items-center gap-2">
                    <input
                      type="checkbox"
                      checked={draft.icon === TRASH}
                      onChange={(e) => setDraft({ ...draft, icon: e.target.checked ? TRASH : null })}
                    />
                    <Trash2 size={14} />
                    {t('Folder for junk and test recordings')}
                  </label>
                </>
              )}
              <div className="flex justify-end gap-2">
                {existing && !deleting && (
                  <button
                    type="button"
                    className={button + ' mr-auto text-red-600'}
                    onClick={() => {
                      setDraft(folders.find((f) => f.id === draft.id));
                      setDeleting(true);
                    }}
                  >
                    <Trash2 size={14} />
                    {t('Delete')}
                  </button>
                )}
                <button type="button" className={button} onClick={() => setDraft(undefined)}>
                  {t('Cancel')}
                </button>
                <button
                  type="submit"
                  className={deleting ? 'rounded-lg bg-red-600 px-3 text-white' : primary}
                  disabled={disabled || !!duplicate || !draft.name.trim()}
                >
                  {deleting ? t('Delete') : t('Save')}
                </button>
              </div>
            </form>
          )}
        </DialogContent>
      </Dialog>
      <Dialog open={!!clearing} onOpenChange={(open) => !open && setClearing(undefined)}>
        <DialogContent aria-describedby={undefined}>
          <DialogTitle>{t('Empty “{name}”?', { name: clearing?.name ?? '' })}</DialogTitle>
          <p className="text-sm">
            {t('{count} recordings will be deleted; their folders with audio go to the Recycle Bin.', {
              count: clearing ? meetings.filter((m) => folderOf(m.id) === clearing.id).length : 0,
            })}
          </p>
          <div className="flex justify-end gap-2">
            <button type="button" className={button} onClick={() => setClearing(undefined)}>
              {t('Cancel')}
            </button>
            <button
              type="button"
              className="inline-flex items-center gap-1 rounded-lg bg-red-600 px-3 py-1.5 text-xs font-semibold text-white disabled:opacity-50"
              disabled={saving}
              onClick={() => void clearTrash()}
            >
              {saving ? <Loader2 size={14} className="animate-spin" /> : <Trash2 size={14} />}
              {t('Delete')}
            </button>
          </div>
        </DialogContent>
      </Dialog>
      <Dialog open={!!review} onOpenChange={(open) => !open && setReview(undefined)}>
        <DialogContent aria-describedby={undefined} className="flex max-h-[85vh] max-w-3xl flex-col">
          <DialogTitle>{t('AI classification')}</DialogTitle>
          <p className="text-sm text-slate-600">
            {t('Check where the recordings go. Unchecked ones stay unfiled.')}
          </p>
          <div className="-mx-1 min-h-0 flex-1 space-y-4 overflow-y-auto px-1">
            {review &&
              suggestionGroups.map((group) => (
                <section key={group.key}>
                  <h3 className={heading + ' sticky top-0 bg-white py-1'}>
                    {group.name} · {group.rows.length}
                  </h3>
                  {group.rows.map((row) => {
                    const chosen = review.chosen[row.meetingId] ?? null;
                    return (
                      <div key={row.meetingId} className="flex items-start gap-2 border-b border-slate-100 py-2 text-sm">
                        <input
                          type="checkbox"
                          className="mt-1"
                          checked={!!chosen}
                          disabled={!row.folderId && !chosen}
                          onChange={(e) =>
                            setReview({
                              ...review,
                              chosen: { ...review.chosen, [row.meetingId]: e.target.checked ? row.folderId : null },
                            })
                          }
                        />
                        <div className="min-w-0 flex-1">
                          <div className="truncate font-semibold" title={row.title}>
                            {row.title}
                          </div>
                          <div className="text-xs text-slate-500">
                            {row.reason}
                            {row.folderId && ` · ${Math.round(row.confidence * 100)}%`}
                          </div>
                        </div>
                        <select
                          className="max-w-44 rounded border border-slate-300 bg-white p-1 text-xs"
                          value={chosen ?? ''}
                          onChange={(e) =>
                            setReview({
                              ...review,
                              chosen: { ...review.chosen, [row.meetingId]: e.target.value || null },
                            })
                          }
                        >
                          <option value="">{t('Unfiled')}</option>
                          {folders.map((f) => (
                            <option key={f.id} value={f.id}>
                              {f.name}
                            </option>
                          ))}
                        </select>
                      </div>
                    );
                  })}
                </section>
              ))}
          </div>
          <div className="flex justify-end gap-2 pt-2">
            <button type="button" className={button} onClick={() => setReview(undefined)}>
              {t('Cancel')}
            </button>
            <button
              type="button"
              className={primary}
              disabled={saving || !chosenCount}
              onClick={() => void applyReview()}
            >
              {t('File {count} recordings', { count: chosenCount })}
            </button>
          </div>
        </DialogContent>
      </Dialog>
    </aside>
  );

  return { rail, selected, assignments, folders, inView, isNew, rowDrag, moveMenu };
}
