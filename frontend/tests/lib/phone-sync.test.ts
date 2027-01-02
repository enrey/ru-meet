import { expect, test } from 'bun:test';
import { nextPhoneSends, TEXT_SETTLES, TRY_AGAIN, type PhoneQueue } from '../../src/lib/phone-sync';

const voiceover = (text: string, sent: boolean, outdated = false) => ({ recapId: 'r', id: 'v', title: 'Т', text, sent, outdated });
const sends = (queue: PhoneQueue, item: ReturnType<typeof voiceover>, now: number) => nextPhoneSends([item], queue, now).length;

test('a new voiceover is sent at once, and a failed one is tried again later', () => {
  const queue: PhoneQueue = new Map();
  expect(sends(queue, voiceover('а', false), 0)).toBe(1);
  queue.set('v', { text: 'а', seenAt: 0, queuedAt: 0 });
  expect(sends(queue, voiceover('а', false), TEXT_SETTLES)).toBe(0);
  expect(sends(queue, voiceover('а', false), TRY_AGAIN)).toBe(1);
});

test('an edited voiceover waits until its text settles', () => {
  const queue: PhoneQueue = new Map();
  expect(sends(queue, voiceover('а', true), 0)).toBe(0);
  expect(sends(queue, voiceover('б', true, true), 0)).toBe(0);
  expect(sends(queue, voiceover('в', true, true), TEXT_SETTLES)).toBe(0);
  expect(sends(queue, voiceover('в', true, true), TEXT_SETTLES * 2)).toBe(1);
});
