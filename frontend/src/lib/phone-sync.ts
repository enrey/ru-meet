import { type PhoneVoiceoverDto } from '@/bindings/PhoneVoiceoverDto';

export const TEXT_SETTLES = 60_000;
export const TRY_AGAIN = 60 * 60_000;

export type PhoneQueue = Map<string, { text: string; seenAt: number; queuedAt: number | null }>;

export function nextPhoneSends(voiceovers: PhoneVoiceoverDto[], queue: PhoneQueue, now: number): PhoneVoiceoverDto[] {
  return voiceovers.filter((voiceover) => {
    if (voiceover.sent && !voiceover.outdated) return false;
    const known = queue.get(voiceover.id);
    if (!known || known.text !== voiceover.text) {
      queue.set(voiceover.id, { text: voiceover.text, seenAt: now, queuedAt: null });
      return !known && !voiceover.sent;
    }
    return known.queuedAt === null ? now - known.seenAt >= TEXT_SETTLES : now - known.queuedAt >= TRY_AGAIN;
  });
}
