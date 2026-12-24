import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { FileText, Folder, FolderInput, FolderOpen, NotebookText, Pencil, Plus, Trash2, Volume2, type LucideIcon } from 'lucide-react';
import { toast } from 'sonner';
import type { RecapFolderDto } from '@/bindings/RecapFolderDto';
import type { RecapLibraryDto } from '@/bindings/RecapLibraryDto';
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog';
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { useI18n } from '@/lib/i18n';

const button =
  'inline-flex items-center justify-center gap-1 rounded-lg border border-slate-200 bg-white px-2 py-1.5 text-xs font-semibold hover:border-slate-600 disabled:opacity-50';
const primary =
  'inline-flex items-center justify-center gap-1 rounded-lg border border-slate-900 bg-indigo-600 px-3 py-1.5 text-xs font-semibold text-on-accent disabled:opacity-50';
const heading = 'font-mono text-[11px] font-bold uppercase tracking-wider text-slate-600';
const input = 'mt-1 w-full rounded-lg border border-slate-300 bg-white p-2 text-sm';

export type RecapStatus = 'voiced' | 'text' | 'draft';

/** What the rail needs of a recap. */
export interface FiledRecap {
  id: string;
  title: string;
  status: RecapStatus;
}

const STATUS_VIEWS: { id: RecapStatus; name: string; icon: LucideIcon }[] = [
  { id: 'voiced', name: 'Voiced', icon: Volume2 },
  { id: 'text', name: 'Text ready', icon: FileText },
  { id: 'draft', name: 'Drafts', icon: Pencil },
];

const emptyLibrary: RecapLibraryDto = { folders: [], assignments: [] };

/**
 * The recaps rail: an overview by status and the user's folders, with moving
 * recaps between folders by drag and drop or from a row menu. `onSelect` runs
 * when a view is chosen; `away` is set while a recap's page is open, so no
 * view shows as the current one.
 */
export function useRecapFolders(recaps: FiledRecap[], onSelect: () => void, away: boolean) {
  const { t } = useI18n();
  const [library, setLibrary] = useState(emptyLibrary);
  const [loaded, setLoaded] = useState(false);
  const [view, setView] = useState('all');
  const [draft, setDraft] = useState<RecapFolderDto & { pendingMove?: string }>();
  const [deleting, setDeleting] = useState(false);
  const [saving, setSaving] = useState(false);
  const [drop, setDrop] = useState<string>();
  const [drag, setDrag] = useState<{ x: number; y: number; title: string }>();
  const { folders } = library;

  const reload = useCallback(async () => {
    try {
      setLibrary(await invoke<RecapLibraryDto>('recap_folders_get'));
      setLoaded(true);
    } catch (error) {
      console.error(error);
      toast.error(t('Could not load folders'));
    }
  }, [t]);

  useEffect(() => {
    void reload();
  }, [reload]);

  const folderOf = useMemo(() => {
    const known = new Set(folders.map((folder) => folder.id));
    const map = new Map<string, string>();
    for (const { recapId, folderId } of library.assignments) {
      if (known.has(folderId)) map.set(recapId, folderId);
    }
    return map;
  }, [library.assignments, folders]);

  const overview = [
    { id: 'all', name: t('All recaps'), icon: NotebookText, count: recaps.length },
    { id: 'none', name: t('Unfiled'), icon: FolderOpen, count: recaps.filter((recap) => !folderOf.has(recap.id)).length },
    ...STATUS_VIEWS.map(({ id, name, icon }) => ({
      id,
      name: t(name),
      icon,
      count: recaps.filter((recap) => recap.status === id).length,
    })),
  ];
  const selected = [...overview, ...folders].find((item) => item.id === view) ?? overview[0];

  const inView = useCallback((recap: FiledRecap) => {
    switch (view) {
      case 'all':
        return true;
      case 'none':
        return !folderOf.has(recap.id);
      case 'voiced':
      case 'text':
      case 'draft':
        return recap.status === view;
      default:
        return folderOf.get(recap.id) === view;
    }
  }, [folderOf, view]);

  async function run(action: () => Promise<void>) {
    setSaving(true);
    try {
      await action();
      await reload();
      return true;
    } catch (error) {
      console.error(error);
      toast.error(t('Could not save folders'), { description: t(String(error)) });
      return false;
    } finally {
      setSaving(false);
    }
  }

  const move = (recapId: string, target: string) => run(() =>
    invoke('recap_folders_move', { recapId, folderId: target === 'none' ? null : target }));

  function edit(folder?: RecapFolderDto, recapId?: string) {
    setDeleting(false);
    setDraft({ ...(folder ?? { id: crypto.randomUUID(), name: '' }), pendingMove: recapId });
  }
  const existing = folders.some((folder) => folder.id === draft?.id);
  const duplicate = draft
    && folders.some((folder) => folder.id !== draft.id && folder.name.toLowerCase() === draft.name.trim().toLowerCase());

  async function submit() {
    if (!draft || duplicate || !draft.name.trim()) return;
    const { pendingMove, ...folder } = draft;
    const ok = await run(async () => {
      if (deleting) {
        await invoke('recap_folder_delete', { id: folder.id });
        if (view === folder.id) setView('all');
        return;
      }
      await invoke('recap_folder_save', { folder });
      if (pendingMove) await invoke('recap_folders_move', { recapId: pendingMove, folderId: folder.id });
    });
    if (ok) setDraft(undefined);
  }

  const disabled = !loaded || saving;

  function moveMenu(recapId: string) {
    const current = folderOf.get(recapId) ?? 'none';
    return (
      <DropdownMenu>
        <DropdownMenuTrigger
          disabled={disabled}
          onClick={(event) => event.stopPropagation()}
          title={t('Move to folder')}
          aria-label={t('Move to folder')}
          className="grid h-8 w-8 place-items-center rounded-md border border-slate-200 bg-white text-slate-500 opacity-0 shadow-sm transition-[opacity,color,border-color] hover:border-indigo-200 hover:text-indigo-600 focus-visible:opacity-100 group-hover:opacity-100 group-focus-within:opacity-100 data-[state=open]:opacity-100"
        >
          <FolderInput className="h-3.5 w-3.5" />
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="max-h-80 max-w-72 overflow-y-auto" onClick={(event) => event.stopPropagation()}>
          <DropdownMenuItem onSelect={() => edit(undefined, recapId)}>
            <Plus size={16} />
            {t('New folder')}
          </DropdownMenuItem>
          {[{ id: 'none', name: t('Unfiled') }, ...folders].map((folder) => (
            <DropdownMenuItem key={folder.id} disabled={current === folder.id} onSelect={() => void move(recapId, folder.id)}>
              {folder.id === 'none' ? <FolderOpen size={16} /> : <Folder size={16} />}
              <span className="truncate">{folder.name}</span>
            </DropdownMenuItem>
          ))}
        </DropdownMenuContent>
      </DropdownMenu>
    );
  }

  const origin = useRef<{ x: number; y: number; dragging: boolean } | null>(null);
  /** Pointer capture, not HTML drag and drop: it works inside WebView2 while Tauri takes native file drops. */
  function rowDrag(recap: FiledRecap) {
    function targetAt(event: React.PointerEvent) {
      return document.elementFromPoint(event.clientX, event.clientY)
        ?.closest<HTMLElement>('[data-recap-folder]')?.dataset.recapFolder;
    }
    return {
      onPointerDown(event: React.PointerEvent<HTMLDivElement>) {
        if (!event.isPrimary || event.button !== 0) return;
        origin.current = null;
        if (disabled || !(event.target instanceof Element) || !event.currentTarget.contains(event.target)
          || event.target.closest('button, a, input, [role="menuitem"]')) return;
        origin.current = { x: event.clientX, y: event.clientY, dragging: false };
        event.currentTarget.setPointerCapture(event.pointerId);
      },
      onPointerMove(event: React.PointerEvent<HTMLDivElement>) {
        const start = origin.current;
        if (!start || !event.currentTarget.hasPointerCapture(event.pointerId)) return;
        if (!start.dragging && Math.hypot(event.clientX - start.x, event.clientY - start.y) < 5) return;
        start.dragging = true;
        setDrop(targetAt(event));
        setDrag({ x: event.clientX, y: event.clientY, title: recap.title });
      },
      onPointerUp(event: React.PointerEvent<HTMLDivElement>) {
        if (!origin.current?.dragging || !event.currentTarget.hasPointerCapture(event.pointerId)) return;
        const target = targetAt(event);
        if (target) void move(recap.id, target);
      },
      onLostPointerCapture() {
        setDrop(undefined);
        setDrag(undefined);
      },
      /** A captured pointer still clicks the row after a drop, even outside a folder. */
      onClickCapture(event: React.MouseEvent<HTMLDivElement>) {
        if (event.detail && origin.current?.dragging) {
          event.preventDefault();
          event.stopPropagation();
          origin.current = null;
        }
      },
    };
  }

  function item(id: string, name: string, count: number, Icon: LucideIcon, folder?: RecapFolderDto): ReactNode {
    const current = view === id && !away;
    const active = current || drop === id;
    return (
      <div
        key={id}
        data-recap-folder={folder || id === 'none' ? id : undefined}
        className={`group flex items-center rounded-lg border px-2 ${
          active ? 'border-slate-900 bg-indigo-50' : 'border-transparent bg-slate-50 hover:border-slate-300'
        } ${drop === id ? 'ring-2 ring-indigo-500' : ''}`}
      >
        <button className="flex min-w-0 flex-1 items-center gap-2 py-2.5 text-[13px] font-semibold" aria-pressed={current} onClick={() => { setView(id); onSelect(); }}>
          <Icon size={16} className="shrink-0" />
          <span className="truncate" title={name}>{name}</span>
          <span className="ml-auto font-mono text-xs text-slate-500">{count}</span>
        </button>
        {folder && (
          <button className="ml-1 p-1 text-slate-500 hover:text-slate-900" title={t('Edit folder')} onClick={() => edit(folder)}>
            <Pencil size={13} />
          </button>
        )}
      </div>
    );
  }

  const rail = (
    <aside className="flex h-full w-[22%] min-w-[205px] max-w-[300px] shrink-0 flex-col gap-5 overflow-y-auto border-r border-slate-200 bg-white p-3 text-slate-900 xl:p-4">
      <section className="space-y-1">
        <h2 className={heading}>{t('Overview')}</h2>
        {overview.map((entry) => item(entry.id, entry.name, entry.count, entry.icon))}
      </section>
      <section className="space-y-1">
        <div className="flex items-center justify-between pb-1">
          <h2 className={heading}>{t('Folders')}</h2>
          <button disabled={disabled} onClick={() => edit()} className={button}>
            <Plus size={14} />
            {t('Folder')}
          </button>
        </div>
        {folders.map((folder) => item(
          folder.id,
          folder.name,
          recaps.filter((recap) => folderOf.get(recap.id) === folder.id).length,
          Folder,
          folder,
        ))}
        {loaded && !folders.length && (
          <p className="rounded-lg border border-dashed border-slate-300 p-3 text-xs leading-5 text-slate-600">
            {t('Create folders and drag recaps into them.')}
          </p>
        )}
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
        <DialogContent aria-describedby={undefined}>
          <DialogTitle>{deleting ? t('Delete folder?') : existing ? t('Edit folder') : t('New folder')}</DialogTitle>
          {draft && (
            <form
              className="grid gap-4 text-sm"
              onSubmit={(event) => {
                event.preventDefault();
                void submit();
              }}
            >
              {deleting ? (
                <p>{t('Recaps in “{name}” will become unfiled.', { name: draft.name })}</p>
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
                      onChange={(event) => setDraft({ ...draft, name: event.target.value })}
                    />
                  </label>
                  {duplicate && <p className="text-red-600">{t('Folder already exists')}</p>}
                </>
              )}
              <div className="flex justify-end gap-2">
                {existing && !deleting && (
                  <button
                    type="button"
                    className={button + ' mr-auto text-red-600'}
                    onClick={() => {
                      setDraft(folders.find((folder) => folder.id === draft.id));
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
    </aside>
  );

  /** The name of the folder the recap is in, if any. */
  const folderName = (recapId: string) => folders.find((folder) => folder.id === folderOf.get(recapId))?.name;

  return { rail, selected, inView, rowDrag, moveMenu, folderName };
}
