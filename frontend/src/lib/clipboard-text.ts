import type { Transcript } from '@/types';
import { getIntlLocale, translate } from '@/lib/i18n';
import { isDefaultSpeakerLabel, speakerDisplayName } from '@/lib/speaker-label';

export function formatRecordingTime(seconds: number): string {
  const total = Math.max(0, Math.floor(seconds));
  const pad = (value: number) => value.toString().padStart(2, '0');
  const hours = Math.floor(total / 3600);
  const rest = `${pad(Math.floor((total % 3600) / 60))}:${pad(total % 60)}`;
  return hours > 0 ? `${hours}:${rest}` : rest;
}

export function formatMeetingDate(createdAt: string): string {
  const date = new Date(createdAt);
  if (Number.isNaN(date.getTime())) return '';
  return date.toLocaleString(getIntlLocale(), {
    year: 'numeric',
    month: 'long',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  });
}

function documentHeader(title: string, createdAt: string, participants: string[]): string {
  const facts: string[] = [];
  const date = formatMeetingDate(createdAt);
  if (date) facts.push(`${translate('Date')}: ${date}`);
  if (participants.length > 0) facts.push(`${translate('Participants')}: ${participants.join(', ')}`);
  return [`# ${title}`, ...(facts.length > 0 ? [facts.join('  \n')] : [])].join('\n\n');
}

export function namedSpeakers(speakers: string[]): string[] {
  const unique = Array.from(new Set(speakers.map((speaker) => speaker.trim()).filter(Boolean)));
  return unique.some((speaker) => !isDefaultSpeakerLabel(speaker))
    ? unique.map((speaker) => speakerDisplayName(speaker))
    : [];
}

export function namedParticipants(transcripts: Pick<Transcript, 'speaker'>[]): string[] {
  return namedSpeakers(transcripts.map((line) => line.speaker ?? ''));
}

export function transcriptClipboardText(title: string, createdAt: string, transcripts: Transcript[]): string {
  const turns: { speaker: string; time: string; text: string[] }[] = [];
  for (const line of transcripts) {
    const text = line.text.trim();
    if (!text) continue;
    const speaker = line.speaker?.trim() ?? '';
    const last = turns[turns.length - 1];
    if (last && speaker && last.speaker === speaker) {
      last.text.push(text);
      continue;
    }
    const time = line.audio_start_time != null
      ? formatRecordingTime(line.audio_start_time)
      : line.timestamp.replace(/^\[|\]$/g, '');
    turns.push({ speaker, time, text: [text] });
  }
  const body = turns.map(({ speaker, time, text }) =>
    `[${time}] ${speaker ? `${speakerDisplayName(speaker)}: ` : ''}${text.join(' ')}`);
  return [documentHeader(title, createdAt, namedParticipants(transcripts)), ...body].join('\n\n');
}

export function summaryClipboardText(title: string, createdAt: string, participants: string[], markdown: string): string {
  return `${documentHeader(title, createdAt, participants)}\n\n${markdown.trim()}`;
}
