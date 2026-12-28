import { expect, test } from 'bun:test';
import { formatRecordingTime, summaryClipboardText, transcriptClipboardText } from '../../src/lib/clipboard-text';
import type { Transcript } from '../../src/types';

const line = (speaker: string | undefined, audio_start_time: number | undefined, text: string) =>
  ({ id: text, speaker, audio_start_time, text, timestamp: '[09:15:00]' }) as unknown as Transcript;

test('recording time shows hours only when there are any', () => {
  expect(formatRecordingTime(760.9)).toBe('12:40');
  expect(formatRecordingTime(4360)).toBe('1:12:40');
});

test('a copied transcript names speakers and joins their consecutive phrases', () => {
  const text = transcriptClipboardText('Планёрка', '2026-12-24T10:00:00', [
    line('Мария', 0, 'Привет.'),
    line('Мария', 4, 'Начнём.'),
    line('Speaker 2', 9, 'Да.'),
    line(undefined, undefined, 'Без имени'),
    line(undefined, 20, 'И ещё'),
  ]);
  expect(text.startsWith('# Планёрка\n\nДата: 24 декабря 2026')).toBe(true);
  expect(text).toContain('Участники: Мария, Спикер 2');
  expect(text).toContain('[00:00] Мария: Привет. Начнём.\n\n[00:09] Спикер 2: Да.\n\n[09:15:00] Без имени\n\n[00:20] И ещё');
});

test('a copied summary lists participants only when someone has a name', () => {
  expect(summaryClipboardText('Планёрка', 'invalid', [], '**Суть**\n')).toBe('# Планёрка\n\n**Суть**');
  expect(transcriptClipboardText('П', '2026-12-24T10:00:00', [line('Speaker 1', 0, 'А')])).not.toContain('Участники');
});
