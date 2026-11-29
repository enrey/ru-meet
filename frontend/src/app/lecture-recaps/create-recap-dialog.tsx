'use client';

import { useEffect, useId, useState, type FormEvent } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { AlignLeft, AudioLines, FileText, FileVideo, Link2, Loader2, Plus } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, DialogTrigger } from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { Textarea } from '@/components/ui/textarea';
import { getIntlLocale, useI18n } from '@/lib/i18n';

export const SOURCE_TYPES = {
  text: { label: 'Text', icon: AlignLeft },
  transcript: { label: 'Transcript', icon: FileText },
  mediaFile: { label: 'Media file', icon: FileVideo },
  videoLink: { label: 'Video link', icon: Link2 },
};

type SourceKind = keyof typeof SOURCE_TYPES;
type SourceInput =
  | { kind: 'text'; text: string }
  | { kind: 'transcript'; meetingId: string }
  | { kind: 'mediaFile'; path: string }
  | { kind: 'videoLink'; url: string };

export interface RecapSource {
  id: string;
  kind: SourceKind;
  text: string;
  title?: string;
}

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
  const [mode, setMode] = useState<SourceKind>('text');
  const [title, setTitle] = useState('');
  const [text, setText] = useState('');
  const [mediaPath, setMediaPath] = useState<string | null>(null);
  const [videoLink, setVideoLink] = useState('');
  const [meetingId, setMeetingId] = useState('');
  const [transcripts, setTranscripts] = useState<RecapTranscript[] | null>(null);
  const [transcriptsError, setTranscriptsError] = useState(false);
  const [transcriptAttempt, setTranscriptAttempt] = useState(0);
  const [picking, setPicking] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const mediaName = mediaPath?.split(/[\\/]/).at(-1);
  const busy = picking || submitting;
  const dateFormat = new Intl.DateTimeFormat(getIntlLocale(locale), { dateStyle: 'medium' });
  const source: SourceInput | null = {
    text: text.trim() ? { kind: 'text' as const, text } : null,
    transcript: transcripts?.some((transcript) => transcript.id === meetingId) ? { kind: 'transcript' as const, meetingId } : null,
    mediaFile: mediaPath ? { kind: 'mediaFile' as const, path: mediaPath } : null,
    videoLink: videoLink.trim() ? { kind: 'videoLink' as const, url: videoLink.trim() } : null,
  }[mode];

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
      if (path) setMediaPath(path);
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
      setMode('text');
      setTitle('');
      setText('');
      setMediaPath(null);
      setVideoLink('');
      setMeetingId('');
    } catch (reason) {
      setError(String(reason));
    } finally {
      setSubmitting(false);
    }
  }

  const action = adding ? 'Add source' : 'Create';
  const progress = mode === 'mediaFile' ? 'Transcribing media…'
    : mode === 'videoLink' ? 'Downloading and transcribing video…'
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
      <DialogContent className="max-h-[90vh] w-[calc(100%_-_2rem)] max-w-xl overflow-y-auto rounded-2xl border-slate-200 p-5 sm:p-6">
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
              <Input id={field('title')} value={title} onChange={(event) => setTitle(event.target.value)} disabled={busy} placeholder={t('First two words of the source')} />
            </div>
          )}

          <Tabs value={mode} onValueChange={(value) => { setMode(value as SourceKind); setError(null); }} className="space-y-3">
            <TabsList aria-label={t('Source type')} className="grid h-auto w-full grid-cols-2 sm:grid-cols-4">
              {Object.entries(SOURCE_TYPES).map(([kind, { label, icon: Icon }]) => (
                <TabsTrigger key={kind} value={kind} disabled={busy} className="gap-1.5 py-2 data-[state=active]:text-indigo-700">
                  <Icon aria-hidden className="h-4 w-4 shrink-0" />
                  {t(label)}
                </TabsTrigger>
              ))}
            </TabsList>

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
              <label htmlFor={field('url')} className="block text-sm font-medium">{t('Video link')}</label>
              <Input id={field('url')} type="url" value={videoLink} onChange={(event) => setVideoLink(event.target.value)} disabled={busy} placeholder="https://example.com/video.mp4" aria-describedby={field('url-help')} />
              <p id={field('url-help')} className="text-sm text-slate-600">{t('Use a direct link to a video file. Speech is transcribed locally.')}</p>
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
