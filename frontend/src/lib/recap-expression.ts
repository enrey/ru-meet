/**
 * A recap block's own voicing settings, kept as tags at the start of its text
 * (`frontend/src-tauri/src/audio/tts/expression.rs` reads them):
 * `<|source:id|>` names the recap source the block and those after it were
 * written from, `<|voice:id|>` the voice reading the block instead of the
 * recap's, and Higgs Audio v3's sentence-level tags color every sentence of
 * the block.
 */

export const EMOTIONS = [
  'affection', 'amusement', 'anger', 'arousal', 'awe', 'bitterness', 'confusion',
  'contemplation', 'contentment', 'determination', 'disgust', 'elation', 'enthusiasm',
  'fear', 'helplessness', 'longing', 'pride', 'relief', 'sadness', 'shame', 'surprise',
] as const;
export const SPEEDS = ['speed_very_slow', 'speed_slow', 'speed_fast', 'speed_very_fast'] as const;
export const PITCHES = ['pitch_low', 'pitch_high'] as const;
export const EXPRESSIVENESS = ['expressive_low', 'expressive_high'] as const;
export const STYLES = ['whispering', 'shouting', 'singing'] as const;

export interface BlockVoicing {
  source?: string;
  voice?: string;
  emotion?: string;
  speed?: string;
  pitch?: string;
  expressive?: string;
  style?: string;
}

const TAG = /^\s*<\|\s*([A-Za-z_]+)\s*:\s*([A-Za-z0-9_.@-]+)\s*\|>/;

/** The settings a block's text opens with, and the text after them. */
export function parseBlockVoicing(text: string): { voicing: BlockVoicing; rest: string } {
  const voicing: BlockVoicing = {};
  let rest = text;
  for (let match = TAG.exec(rest); match; match = TAG.exec(rest)) {
    const [whole, rawCategory, value] = match;
    const category = rawCategory.toLowerCase();
    if (category === 'source') voicing.source = value;
    else if (category === 'voice') voicing.voice = value;
    else if (category === 'emotion') voicing.emotion = value;
    else if (category === 'style') voicing.style = value;
    else if (category === 'prosody' && value.startsWith('speed_')) voicing.speed = value;
    else if (category === 'prosody' && value.startsWith('pitch_')) voicing.pitch = value;
    else if (category === 'prosody' && value.startsWith('expressive_')) voicing.expressive = value;
    else break;
    rest = rest.slice(whole.length);
  }
  return { voicing, rest: rest === text ? text : rest.trimStart() };
}

/** The block's text opening with `voicing`. */
export function withBlockVoicing(text: string, voicing: BlockVoicing): string {
  const { rest } = parseBlockVoicing(text);
  const tags = [
    voicing.source && `<|source:${voicing.source}|>`,
    voicing.voice && `<|voice:${voicing.voice}|>`,
    voicing.emotion && `<|emotion:${voicing.emotion}|>`,
    voicing.speed && `<|prosody:${voicing.speed}|>`,
    voicing.pitch && `<|prosody:${voicing.pitch}|>`,
    voicing.expressive && `<|prosody:${voicing.expressive}|>`,
    voicing.style && `<|style:${voicing.style}|>`,
  ].filter(Boolean).join('');
  return tags + rest;
}

/** English labels, translated on the page. */
export const VOICING_LABELS: Record<string, string> = {
  affection: 'Affection',
  amusement: 'Amusement',
  anger: 'Anger',
  arousal: 'Arousal',
  awe: 'Awe',
  bitterness: 'Bitterness',
  confusion: 'Confusion',
  contemplation: 'Contemplation',
  contentment: 'Contentment',
  determination: 'Determination',
  disgust: 'Disgust',
  elation: 'Elation',
  enthusiasm: 'Enthusiasm',
  fear: 'Fear',
  helplessness: 'Helplessness',
  longing: 'Longing',
  pride: 'Pride',
  relief: 'Relief',
  sadness: 'Sadness',
  shame: 'Shame',
  surprise: 'Surprise',
  speed_very_slow: 'Very slow',
  speed_slow: 'Slowly',
  speed_fast: 'Quickly',
  speed_very_fast: 'Very fast',
  pitch_low: 'Lower pitch',
  pitch_high: 'Higher pitch',
  expressive_low: 'Flatter',
  expressive_high: 'More expressive',
  whispering: 'Whisper',
  shouting: 'Shout',
  singing: 'Singing',
};
