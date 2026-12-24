'use client';

import { useCallback, useEffect, useId, useRef, useState, type FormEvent } from 'react';
import { invoke } from '@tauri-apps/api/core';
import type { RecapSourceDto } from '@/bindings/RecapSourceDto';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { AlertCircle, AlignLeft, AudioLines, FileText, FileVideo, Files, Link2, Loader2, Plus, Upload, X } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, DialogTrigger } from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { Textarea } from '@/components/ui/textarea';
import { getIntlLocale, useI18n } from '@/lib/i18n';

export const SOURCE_TYPES = {
  document: { label: 'File', tab: 'From files', icon: Files },
  videoLink: { label: 'Link', tab: 'From links', icon: Link2 },
  text: { label: 'Text', tab: 'Text', icon: AlignLeft },
  transcript: { label: 'Transcript', tab: 'Transcript', icon: FileText },
  mediaFile: { label: 'Media file', tab: 'Media file', icon: FileVideo },
};

type SourceKind = keyof typeof SOURCE_TYPES;
type SourceInput =
  | { kind: 'documents'; documents: { name: string; text: string; mediaPath?: string }[] }
  | { kind: 'text'; text: string }
  | { kind: 'transcript'; meetingId: string }
  | { kind: 'mediaFile'; path: string }
  | { kind: 'videoLinks'; urls: string[] };

/** A file added to the "From files" tab, read to text by the backend. */
type DocumentItem = { key: string; name: string } & (
  | { state: 'reading' }
  /** Audio and video carry their path: a task transcribes them once added. */
  | { state: 'ready'; text: string; mediaPath?: string }
  | { state: 'error'; error: string }
);

interface RecapDocument {
  name: string;
  text: string;
  mediaPath?: string;
}

/** Each link once, one per line or separated by spaces. */
const linksOf = (value: string) => [...new Set(value.split(/\s+/).map((link) => link.trim()).filter(Boolean))];
const fileName = (path: string) => path.split(/[\\/]/).at(-1) ?? path;
const fileStem = (name: string) => name.includes('.') ? name.slice(0, name.lastIndexOf('.')) : name;
const extensionOf = (name: string) => name.includes('.') ? name.split('.').at(-1)!.toLowerCase() : '';

/** A recap source; `mediaPath` is audio or video still to be transcribed by a
 * task (its text is empty until then), `error` why that failed. */
export type RecapSource = RecapSourceDto;

interface RecapTranscript {
  id: string;
  title: string;
  createdAt: string;
}

export function CreateRecapDialog({ onCreated }: { onCreated: (id: string) => void }) {
  return <RecapSourceDialog onSubmit={async (title, source) => {
    onCreated(await invoke<string>('create_recap', { title, source }));
  }} />;
}

export function AddRecapSourceDialog({ recapId, disabled, onAdded }: {
  recapId: string;
  disabled: boolean;
  onAdded: (sources: RecapSource[]) => void;
}) {
  return <RecapSourceDialog adding disabled={disabled} onSubmit={async (_title, source) => {
    onAdded(await invoke<RecapSource[]>('add_recap_source', { id: recapId, source }));
  }} />;
}

function RecapSourceDialog({ adding = false, disabled, onSubmit }: {
  adding?: boolean;
  disabled?: boolean;
  onSubmit: (title: string, source: SourceInput) => Promise<void>;
}) {
  const { t, locale } = useI18n();
  const fieldsId = useId();
  const [open, setOpen] = useState(false);
  const [mode, setMode] = useState<SourceKind>('document');
  const [documents, setDocuments] = useState<DocumentItem[]>([]);
  const [dragging, setDragging] = useState(false);
  const [title, setTitle] = useState('');
  const [text, setText] = useState('');
  const [mediaPath, setMediaPath] = useState<string | null>(null);
  const [videoLinks, setVideoLinks] = useState('');
  const [meetingId, setMeetingId] = useState('');
  const [transcripts, setTranscripts] = useState<RecapTranscript[] | null>(null);
  const [transcriptsError, setTranscriptsError] = useState(false);
  const [transcriptAttempt, setTranscriptAttempt] = useState(0);
  const [picking, setPicking] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** Audio and video the backend transcribes instead of reading. */
  const [mediaExtensions, setMediaExtensions] = useState<string[]>([]);
  const mediaName = mediaPath?.split(/[\\/]/).at(-1);
  const busy = picking || submitting;
  const dateFormat = new Intl.DateTimeFormat(getIntlLocale(locale), { dateStyle: 'medium' });
  const numberFormat = new Intl.NumberFormat(getIntlLocale(locale));
  const readyDocuments = documents.flatMap((item) => item.state === 'ready' ? [{ name: item.name, text: item.text, mediaPath: item.mediaPath }] : []);
  const links = linksOf(videoLinks);
  const readingDocuments = documents.some((item) => item.state === 'reading');
  const source: SourceInput | null = {
    document: readyDocuments.length && !readingDocuments ? { kind: 'documents' as const, documents: readyDocuments } : null,
    text: text.trim() ? { kind: 'text' as const, text } : null,
    transcript: transcripts?.some((transcript) => transcript.id === meetingId) ? { kind: 'transcript' as const, meetingId } : null,
    mediaFile: mediaPath ? { kind: 'mediaFile' as const, path: mediaPath } : null,
    videoLink: links.length ? { kind: 'videoLinks' as const, urls: links } : null,
  }[mode];

  useEffect(() => {
    if (!open || mediaExtensions.length) return;
    void invoke<string[]>('recap_media_extensions').then(setMediaExtensions, (reason) => {
      console.warn('Could not load the media extensions:', reason);
    });
  }, [open, mediaExtensions.length]);

  useEffect(() => {
    if (!open || mode !== 'transcript') return;
    let current = true;
    void invoke<RecapTranscript[]>('list_recap_transcripts').then(
      (items) => {
        if (current) {
          setTranscripts(items);
          setTranscriptsError(false);
        }
      },
      (error) => {
        if (current) {
          console.error('Could not load recap transcripts:', error);
          setTranscripts(null);
          setTranscriptsError(true);
        }
      },
    );
    return () => { current = false; };
  }, [open, mode, transcriptAttempt]);

  /** Adds files once each, reads them in the background and shows each one's result. */
  const documentKeys = useRef(new Set<string>());
  documentKeys.current = new Set(documents.map((item) => item.key));
  const addDocuments = useCallback((files: { key: string; name: string; read: () => Promise<RecapDocument> }[]) => {
    setMode('document');
    setError(null);
    const fresh = files.filter((file, index) => !documentKeys.current.has(file.key)
      && files.findIndex((other) => other.key === file.key) === index);
    if (!fresh.length) return;
    setTitle((current) => current.trim() ? current : fileStem(fresh[0].name));
    for (const { key } of fresh) documentKeys.current.add(key);
    setDocuments((current) => [...current, ...fresh.map(({ key, name }) => ({ key, name, state: 'reading' as const }))]);
    for (const file of fresh) {
      const settle = (next: DocumentItem) => setDocuments((items) => items.map((item) => item.key === file.key ? next : item));
      void file.read().then(
        (document) => settle({ key: file.key, name: file.name, state: 'ready', text: document.text, mediaPath: document.mediaPath }),
        (reason) => settle({ key: file.key, name: file.name, state: 'error', error: String(reason) }),
      );
    }
  }, []);

  const isMediaName = useCallback((name: string) => mediaExtensions.includes(extensionOf(name)), [mediaExtensions]);

  const addPaths = useCallback((paths: string[]) => addDocuments(paths.map((path) => ({
    key: path,
    name: fileName(path),
    read: isMediaName(path)
      ? async () => ({ name: fileName(path), text: '', mediaPath: path })
      : () => invoke<RecapDocument>('read_recap_document', { path }),
  }))), [addDocuments, isMediaName]);

  const addPastedFiles = useCallback((files: File[]) => addDocuments(files.map((file) => ({
    key: `paste:${file.name}:${file.size}:${file.lastModified}`,
    name: file.name,
    read: async () => {
      const bytes = new Uint8Array(await file.arrayBuffer());
      const headers = { headers: { 'x-file-name': encodeURIComponent(file.name) } };
      if (isMediaName(file.name)) {
        const mediaPath = await invoke<string>('stash_recap_media', bytes, headers);
        return { name: file.name, text: '', mediaPath };
      }
      return invoke<RecapDocument>('read_recap_document_bytes', bytes, headers);
    },
  }))), [addDocuments, isMediaName]);

  const busyRef = useRef(busy);
  busyRef.current = busy;

  useEffect(() => {
    if (!open) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void getCurrentWebview().onDragDropEvent((event) => {
      const { payload } = event;
      if (payload.type === 'enter' || payload.type === 'over') {
        setDragging(!busyRef.current);
      } else if (payload.type === 'leave') {
        setDragging(false);
      } else if (payload.type === 'drop') {
        setDragging(false);
        if (!busyRef.current && payload.paths.length) addPaths(payload.paths);
      }
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    }, (reason) => console.error('Could not listen for dropped files:', reason));

    const onPaste = (event: ClipboardEvent) => {
      const files = Array.from(event.clipboardData?.files ?? []);
      if (!files.length || busyRef.current) return;
      event.preventDefault();
      addPastedFiles(files);
    };
    document.addEventListener('paste', onPaste);
    return () => {
      disposed = true;
      unlisten?.();
      document.removeEventListener('paste', onPaste);
      setDragging(false);
    };
  }, [open, addPaths, addPastedFiles]);

  async function pickDocuments() {
    if (busy) return;
    setPicking(true);
    setError(null);
    try {
      const paths = await invoke<string[]>('pick_recap_documents');
      if (paths.length) addPaths(paths);
    } catch (reason) {
      setError(String(reason));
    } finally {
      setPicking(false);
    }
  }

  function changeOpen(next: boolean) {
    if (busy) return;
    setOpen(next);
    if (next) {
      setError(null);
      setTranscripts(null);
      setTranscriptsError(false);
    }
  }

  async function pickMedia() {
    if (busy) return;
    setPicking(true);
    setError(null);
    try {
      const path = await invoke<string | null>('pick_recap_media');
      if (path) {
        setMediaPath(path);
        setTitle((current) => current.trim() ? current : fileStem(fileName(path)));
      }
    } catch (reason) {
      setError(String(reason));
    } finally {
      setPicking(false);
    }
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy || !source) return;
    setSubmitting(true);
    setError(null);
    try {
      await onSubmit(title, source);
      setOpen(false);
      setMode('document');
      setDocuments([]);
      setTitle('');
      setText('');
      setMediaPath(null);
      setVideoLinks('');
      setMeetingId('');
    } catch (reason) {
      setError(String(reason));
    } finally {
      setSubmitting(false);
    }
  }

  const action = adding ? 'Add source' : 'Create';
  const progress = mode === 'document' && readyDocuments.length > 1 ? (adding ? 'Adding files…' : 'Creating…')
    : adding ? 'Adding…' : 'Creating…';
  const field = (name: string) => fieldsId + '-' + name;

  return (
    <Dialog open={open} onOpenChange={changeOpen}>
      <DialogTrigger asChild>
        <Button type="button" variant={adding ? 'outline' : 'blue'} disabled={disabled}>
          <Plus aria-hidden />
          {t(action)}
        </Button>
      </DialogTrigger>
      <DialogContent className="max-h-[90vh] w-[calc(100%_-_2rem)] max-w-2xl overflow-y-auto rounded-2xl border-slate-200 p-5 sm:p-6">
        {dragging && (
          <div aria-hidden className="pointer-events-none absolute inset-2 z-20 flex flex-col items-center justify-center gap-2 rounded-xl border-2 border-dashed border-indigo-400 bg-indigo-50/90 text-indigo-800 backdrop-blur-sm">
            <Upload className="h-8 w-8" />
            <p className="text-sm font-semibold">{t('Drop files to add them')}</p>
          </div>
        )}
        <DialogHeader>
          <div className="mb-2 grid h-10 w-10 place-items-center rounded-xl bg-indigo-50 text-indigo-700">
            <AudioLines aria-hidden className="h-5 w-5" />
          </div>
          <DialogTitle className="text-xl">{t(adding ? 'Add source' : 'New recap')}</DialogTitle>
          <DialogDescription>{t('Add source material for your recap.')}</DialogDescription>
        </DialogHeader>

        <form onSubmit={(event) => void submit(event)} className="space-y-4">
          {!adding && (
            <div className="space-y-1.5">
              <label htmlFor={field('title')} className="block text-sm font-medium">{t('Recap title (optional)')}</label>
              <Input id={field('title')} value={title} onChange={(event) => setTitle(event.target.value)} disabled={busy} placeholder={t(mode === 'document' ? 'Name of the first file' : 'First two words of the source')} />
            </div>
          )}

          <Tabs value={mode} onValueChange={(value) => { setMode(value as SourceKind); setError(null); }} className="space-y-3">
            <TabsList aria-label={t('Source type')} className="grid h-auto w-full grid-cols-2 sm:grid-cols-5">
              {Object.entries(SOURCE_TYPES).map(([kind, { tab, icon: Icon }]) => (
                <TabsTrigger key={kind} value={kind} disabled={busy} className="gap-1.5 py-2 data-[state=active]:text-indigo-700">
                  <Icon aria-hidden className="h-4 w-4 shrink-0" />
                  {t(tab)}
                </TabsTrigger>
              ))}
            </TabsList>

            <TabsContent value="document" className="space-y-3">
              <div className={`flex flex-col items-center gap-2 rounded-xl border-2 border-dashed px-4 py-6 text-center transition-colors ${
                dragging ? 'border-indigo-400 bg-indigo-50' : 'border-slate-300 bg-slate-50'
              }`}>
                <div className="grid h-10 w-10 place-items-center rounded-full bg-white text-indigo-600 shadow-sm">
                  <Upload aria-hidden className="h-5 w-5" />
                </div>
                <p className="text-sm font-medium text-slate-800">{t('Drag files here or paste them with Ctrl+V')}</p>
                <p className="max-w-md text-xs leading-5 text-slate-500">{t('Markdown, TXT, PDF, DOCX, XLSX, PPTX, HTML, CSV, XML, ZIP and other text files.')}</p>
                {mediaExtensions.length > 0 && (
                  <p className="max-w-md text-xs leading-5 text-slate-500">
                    {t('Audio and video ({formats}) are transcribed locally.', { formats: mediaExtensions.map((value) => value.toUpperCase()).join(', ') })}
                  </p>
                )}
                <Button type="button" variant="outline" disabled={busy} onClick={() => void pickDocuments()} className="mt-1">
                  <Files aria-hidden />
                  {t(documents.length ? 'Add more files' : 'Choose files')}
                </Button>
              </div>
              {documents.length > 0 && (
                <ul className="max-h-56 divide-y divide-slate-100 overflow-y-auto rounded-xl border border-slate-200 bg-white">
                  {documents.map((item) => (
                    <li key={item.key} className="flex items-center gap-3 px-3 py-2">
                      {item.state === 'reading' ? (
                        <Loader2 aria-hidden className="h-4 w-4 shrink-0 text-slate-400 motion-safe:animate-spin" />
                      ) : item.state === 'error' ? (
                        <AlertCircle aria-hidden className="h-4 w-4 shrink-0 text-red-600" />
                      ) : isMediaName(item.name) ? (
                        <FileVideo aria-hidden className="h-4 w-4 shrink-0 text-indigo-600" />
                      ) : (
                        <FileText aria-hidden className="h-4 w-4 shrink-0 text-indigo-600" />
                      )}
                      <div className="min-w-0 flex-1">
                        <p className="truncate text-sm font-medium text-slate-900" title={item.key.startsWith('paste:') ? item.name : item.key}>{item.name}</p>
                        <p className={`truncate text-xs ${item.state === 'error' ? 'text-red-700' : 'text-slate-500'}`}>
                          {item.state === 'reading' ? t(isMediaName(item.name) ? 'Saving…' : 'Reading…')
                            : item.state === 'error' ? t(item.error)
                            : item.mediaPath ? t('Transcribed in the background after adding')
                            : t('{count} characters', { count: numberFormat.format(item.text.length) })}
                        </p>
                      </div>
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => setDocuments((items) => items.filter((other) => other.key !== item.key))}
                        aria-label={t('Remove {name}', { name: item.name })}
                        title={t('Remove')}
                        className="grid h-8 w-8 shrink-0 place-items-center rounded-md text-slate-400 transition-colors hover:bg-slate-100 hover:text-slate-700 disabled:opacity-40"
                      >
                        <X aria-hidden className="h-4 w-4" />
                      </button>
                    </li>
                  ))}
                </ul>
              )}
            </TabsContent>

            <TabsContent value="text" className="space-y-2">
              <label htmlFor={field('text')} className="block text-sm font-medium">{t('Source text')}</label>
              <Textarea id={field('text')} value={text} onChange={(event) => setText(event.target.value)} disabled={busy} rows={6} className="min-h-36 resize-y" />
              <p className="text-xs leading-5 text-slate-600">{t('Blank lines separate paragraphs. Use Name: or [Name] for dialogue.')}</p>
              <Button
                type="button"
                variant="link"
                size="sm"
                disabled={busy}
                className="h-auto p-0 text-indigo-700"
                onClick={() => setText((current) => [current, t('Recap dialogue example')].filter(Boolean).join('\n\n'))}
              >
                {t('Insert a dialogue example')}
              </Button>
            </TabsContent>

            <TabsContent value="transcript" className="space-y-2">
              {transcriptsError ? (
                <div className="flex flex-wrap items-center gap-2">
                  <p role="alert" className="text-sm text-red-700">{t('Could not load transcripts')}</p>
                  <Button type="button" variant="outline" size="sm" onClick={() => { setTranscriptsError(false); setTranscriptAttempt((value) => value + 1); }}>{t('Retry')}</Button>
                </div>
              ) : !transcripts ? (
                <p role="status" className="flex items-center gap-2 text-sm text-slate-600">
                  <Loader2 aria-hidden className="h-4 w-4 motion-safe:animate-spin" />
                  {t('Loading...')}
                </p>
              ) : transcripts.length === 0 ? (
                <p className="text-sm text-slate-600">{t('No saved transcripts')}</p>
              ) : (
                <>
                  <label htmlFor={field('transcript')} className="block text-sm font-medium">{t('Choose a transcript')}</label>
                  <select
                    id={field('transcript')}
                    value={meetingId}
                    onChange={(event) => setMeetingId(event.target.value)}
                    disabled={busy}
                    className="h-10 w-full rounded-md border border-input bg-background px-3 text-sm shadow-xs outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50"
                  >
                    <option value="">{t('Choose a transcript')}</option>
                    {transcripts.map((transcript) => (
                      <option key={transcript.id} value={transcript.id}>
                        {transcript.title} · {dateFormat.format(new Date(transcript.createdAt))}
                      </option>
                    ))}
                  </select>
                </>
              )}
            </TabsContent>

            <TabsContent value="mediaFile">
              <div className="space-y-3 rounded-xl border border-dashed border-slate-300 bg-slate-50 p-4">
                {mediaName && <p className="break-words text-sm font-medium">{mediaName}</p>}
                <p className="text-sm text-slate-600">{t('Use any audio or video format supported by Import. Speech is transcribed locally.')}</p>
                <Button type="button" variant="outline" disabled={busy} onClick={() => void pickMedia()}>
                  <FileVideo aria-hidden />
                  {t(mediaPath ? 'Choose another file' : 'Choose a file')}
                </Button>
              </div>
            </TabsContent>

            <TabsContent value="videoLink" className="space-y-2">
              <label htmlFor={field('url')} className="block text-sm font-medium">{t('Links, one per line')}</label>
              <Textarea
                id={field('url')}
                value={videoLinks}
                onChange={(event) => setVideoLinks(event.target.value)}
                disabled={busy}
                rows={4}
                spellCheck={false}
                className="min-h-24 resize-y font-mono text-xs"
                placeholder={['https://my.mts-link.ru/…/record-new/…', 'https://example.com/video.mp4'].join('\n')}
                aria-describedby={field('url-help')}
              />
              <p id={field('url-help')} className="text-sm text-slate-600">
                {t('MTS Link recordings and direct links to audio or video. Each link becomes a source: it is downloaded and transcribed locally in the background.')}
              </p>
              {links.length > 1 && <p className="text-xs text-slate-500">{t('{count} links', { count: links.length })}</p>}
            </TabsContent>
          </Tabs>

          {submitting && <p role="status" className="text-sm text-slate-600">{t(progress)}</p>}
          {error && (
            <div role="alert" className="space-y-1 rounded-lg border border-red-200 bg-red-50 p-3 text-sm text-red-800">
              <p>{t(adding ? 'Could not add source' : 'Could not create recap')}</p>
              <p className="break-words text-xs">{t(error)}</p>
            </div>
          )}

          <DialogFooter>
            <Button type="button" variant="outline" disabled={busy} onClick={() => changeOpen(false)}>{t('Cancel')}</Button>
            <Button type="submit" variant="blue" disabled={busy || !source}>
              {submitting ? <Loader2 aria-hidden className="motion-safe:animate-spin" /> : <Plus aria-hidden />}
              {t(action)}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
