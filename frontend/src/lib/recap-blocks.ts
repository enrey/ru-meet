export interface RecapTextSpan {
  start: number;
  end: number;
  text: string;
}

interface DialogueTurn extends RecapTextSpan {
  speaker: string;
  voiceIndex: number;
}

export type RecapBlock =
  | ({ kind: 'paragraph' } & RecapTextSpan)
  | { kind: 'dialogue'; turns: DialogueTurn[] };

export function recapBlockText(block: RecapBlock, textAt: (span: RecapTextSpan) => string = (span) => span.text): string {
  return block.kind === 'paragraph' ? textAt(block) : block.turns.map(textAt).join('\n\n');
}

export function recapBlockShown(block: RecapBlock, textAt: (span: RecapTextSpan) => string = (span) => span.text): string {
  return block.kind === 'paragraph' ? textAt(block) : block.turns.map((turn) => `${turn.speaker}: ${textAt(turn)}`).join('\n');
}

const BRACKETED_SPEAKER = /^\[([^\]\n]+)\][ \t]+(.*)$/u;
/** Every word of a name is capitalized: `Итог прост:` and `И последнее:` are not names. */
const NAMED_SPEAKER = /^(\p{Lu}[\p{L}\p{M}\d.'’-]*(?:[ \t]+\p{Lu}[\p{L}\p{M}\d.'’-]*){0,3}):[ \t]+(.*)$/u;
/** `[pause 500ms]` and `[rate:1.2]` open a line of speech, not a speaker's name. */
const SPEECH_MARKUP = /^\s*(?:pause\s|rate\s*:)/i;

const speakerKey = (speaker: string) => speaker.trim().replace(/\s+/g, ' ').normalize('NFKC').toLowerCase();

/**
 * The speaker each line opens with, or null. A bracketed name always is one;
 * a bare `Name:` only when the name speaks more than once or next to another
 * speaker's line, so a lone `Первое:` in a monologue stays its text.
 */
function lineSpeakers(lines: string[]): (RegExpExecArray | null)[] {
  const candidates = lines.map((line) => {
    const trimmed = line.trimStart();
    if (!trimmed) return null;
    const bracketed = BRACKETED_SPEAKER.exec(trimmed);
    const match = bracketed ?? NAMED_SPEAKER.exec(trimmed);
    if (!match || !match[1].trim() || SPEECH_MARKUP.test(match[1])) return null;
    return { match, sure: Boolean(bracketed) };
  });
  const counts = new Map<string, number>();
  for (const candidate of candidates) {
    if (candidate) counts.set(speakerKey(candidate.match[1]), (counts.get(speakerKey(candidate.match[1])) ?? 0) + 1);
  }
  const speech = candidates.flatMap((candidate, index) => lines[index].trim() ? [index] : []);
  return candidates.map((candidate, index) => {
    if (!candidate) return null;
    if (candidate.sure || (counts.get(speakerKey(candidate.match[1])) ?? 0) > 1) return candidate.match;
    const at = speech.indexOf(index);
    const neighbour = (offset: number) => {
      const other = candidates[speech[at + offset]];
      return Boolean(other && speakerKey(other.match[1]) !== speakerKey(candidate.match[1]));
    };
    return neighbour(-1) || neighbour(1) ? candidate.match : null;
  });
}

/** Keep consecutive speaker lines together, including across blank lines. */
export function parseRecapBlocks(text: string): RecapBlock[] {
  const blocks: RecapBlock[] = [];
  const voices = new Map<string, number>();
  let paragraph: Pick<RecapTextSpan, 'start' | 'end'> | null = null;
  const lines = Array.from(text.matchAll(/([^\r\n]*)(?:\r\n|\r|\n|$)/g));
  const speakers = lineSpeakers(lines.map((line) => line[1]));

  const finishParagraph = () => {
    if (!paragraph) return;
    const { start, end } = paragraph;
    blocks.push({ kind: 'paragraph', start, end, text: text.slice(start, end) });
    paragraph = null;
  };

  for (const [lineIndex, line] of lines.entries()) {
    const start = line.index;
    const end = start + line[1].length;
    const trimmed = line[1].trimStart();
    if (!trimmed) {
      finishParagraph();
      continue;
    }

    const match = speakers[lineIndex];
    if (!match) {
      if (paragraph) paragraph.end = end;
      else paragraph = { start, end };
      continue;
    }

    finishParagraph();
    const speaker = match[1].trim().replace(/\s+/g, ' ');
    const key = speakerKey(speaker);
    const voiceIndex = voices.get(key) ?? voices.size;
    voices.set(key, voiceIndex);

    const turn = { speaker, voiceIndex, start: end - match[2].length, end, text: match[2] };
    const previous = blocks[blocks.length - 1];
    if (previous?.kind === 'dialogue') {
      previous.turns.push(turn);
    } else {
      blocks.push({ kind: 'dialogue', turns: [turn] });
    }
  }

  finishParagraph();
  return blocks;
}

/** Replace the edited spans while keeping the source's separators and speaker markers. */
export function applyRecapEdits(text: string, edits: Iterable<RecapTextSpan>): string {
  const parts: string[] = [];
  let offset = 0;
  for (const edit of Array.from(edits).sort((a, b) => a.start - b.start)) {
    parts.push(text.slice(offset, edit.start), edit.text);
    offset = edit.end;
  }
  parts.push(text.slice(offset));
  return parts.join('');
}
