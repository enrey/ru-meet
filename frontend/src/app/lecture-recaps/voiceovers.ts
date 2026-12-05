import type { RecapVoiceoverDto } from '@/bindings/RecapVoiceoverDto';
import { SOURCE_TYPES, type RecapSource } from './create-recap-dialog';

/** A text to read aloud, written from one or several of the recap's sources;
 * `sourceIds` may name sources removed since, which are skipped. */
export type RecapVoiceover = RecapVoiceoverDto;

/** What the editor of a voiceover lets its page do before leaving it. */
export interface VoiceoverGuard {
  /** The text has changes not saved. */
  dirty: boolean;
  /** Save the text; whether it is saved now. */
  save: () => Promise<boolean>;
}

/** A source's name in lists and chips: its title, or the first words of its text. */
export function sourceName(source: RecapSource, t: (key: string) => string): string {
  if (source.title) return source.title;
  const words = source.text.split(/\s+/).filter(Boolean);
  if (!words.length) return t(SOURCE_TYPES[source.kind].label);
  const start = words.slice(0, 6).join(' ');
  return words.length > 6 ? `${start}…` : start;
}

/** The sources of `voiceover` that the recap still has, in the recap's order. */
export function voiceoverSources(voiceover: RecapVoiceover, sources: RecapSource[]): RecapSource[] {
  return sources.filter((source) => voiceover.sourceIds.includes(source.id));
}
