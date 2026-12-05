'use client';

import { useRef, useState } from 'react';
import { Pencil } from 'lucide-react';

export function EditablePageTitle({ title, renameLabel, onRename, level = 'page' }: {
  title: string;
  renameLabel: string;
  onRename: (title: string) => Promise<void>;
  /** A page's own title, or a section's within it. */
  level?: 'page' | 'section';
}) {
  const Heading = level === 'page' ? 'h1' : 'h2';
  const size = level === 'page' ? 'text-lg' : 'text-base';
  const [draft, setDraft] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const committing = useRef(false);

  async function commit() {
    if (committing.current || draft === null) return;
    const next = draft.trim();
    if (!next || next === title) {
      setDraft(null);
      return;
    }
    committing.current = true;
    setSaving(true);
    try {
      await onRename(next);
      setDraft(null);
    } catch {
      // The caller reported the error. Keep the entered title for another try.
    } finally {
      committing.current = false;
      setSaving(false);
    }
  }

  return draft === null ? (
    <button
      type="button"
      onClick={() => setDraft(title)}
      title={renameLabel}
      className="group flex min-w-0 items-center gap-2 rounded-md px-1.5 py-0.5 text-left transition-colors hover:bg-slate-50"
    >
      <Heading className={`truncate ${size} font-semibold tracking-tight text-slate-900`} title={title}>{title}</Heading>
      <Pencil aria-hidden className="h-3.5 w-3.5 shrink-0 text-slate-400 opacity-0 transition-opacity group-hover:opacity-100 group-focus-visible:opacity-100" />
    </button>
  ) : (
    <input
      autoFocus
      value={draft}
      disabled={saving}
      aria-label={renameLabel}
      onChange={(event) => setDraft(event.target.value)}
      onFocus={(event) => event.currentTarget.select()}
      onBlur={() => void commit()}
      onKeyDown={(event) => {
        if (event.key === 'Enter') {
          event.preventDefault();
          void commit();
        } else if (event.key === 'Escape') {
          event.preventDefault();
          setDraft(null);
        }
      }}
      className={`min-w-0 flex-1 rounded-md border border-indigo-300 bg-white px-1.5 py-0.5 ${size} font-semibold text-slate-900 outline-none ring-2 ring-indigo-100`}
    />
  );
}
