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

const BRACKETED_SPEAKER = /^\[([^\]\n]+)\][ \t]+(.*)$/u;
const NAMED_SPEAKER = /^(\p{L}[\p{L}\p{M}\d.'’-]*(?:[ \t]+[\p{L}\p{M}\d.'’-]+){0,3}):[ \t]+(.*)$/u;

/** Keep consecutive speaker lines together, including across blank lines. */
export function parseRecapBlocks(text: string): RecapBlock[] {
  const blocks: RecapBlock[] = [];
  const voices = new Map<string, number>();
  let paragraph: Pick<RecapTextSpan, 'start' | 'end'> | null = null;

  const finishParagraph = () => {
    if (!paragraph) return;
    const { start, end } = paragraph;
    blocks.push({ kind: 'paragraph', start, end, text: text.slice(start, end) });
    paragraph = null;
  };

  for (const line of text.matchAll(/([^\r\n]*)(?:\r\n|\r|\n|$)/g)) {
    const start = line.index;
    const end = start + line[1].length;
    const trimmed = line[1].trimStart();
    if (!trimmed) {
      finishParagraph();
      continue;
    }

    const match = BRACKETED_SPEAKER.exec(trimmed) ?? NAMED_SPEAKER.exec(trimmed);
    if (!match || !match[1].trim()) {
      if (paragraph) paragraph.end = end;
      else paragraph = { start, end };
      continue;
    }

    finishParagraph();
    const speaker = match[1].trim().replace(/\s+/g, ' ');
    const key = speaker.normalize('NFKC').toLowerCase();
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
