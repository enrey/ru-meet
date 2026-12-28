const DAY = 24 * 60 * 60 * 1000;
const EDGE = 0.03;
const DODGE_STEP = 4;
const MAX_DODGE = 120;

export interface TimeSpan {
  from: number;
  to: number;
}

export interface Tick {
  time: number;
  end: number;
  label: string;
}

export interface Bubble {
  id: string;
  x: number;
  radius: number;
}

export function timelineSpan(times: number[]): TimeSpan {
  if (times.length === 0) return { from: 0, to: 7 * DAY };
  const from = times.reduce((least, time) => Math.min(least, time));
  const to = times.reduce((most, time) => Math.max(most, time));
  const missing = Math.max(0, 7 * DAY - (to - from)) / 2;
  return { from: from - missing, to: to + missing };
}

export function positionOf(time: number, span: TimeSpan): number {
  return EDGE + (1 - 2 * EDGE) * (time - span.from) / (span.to - span.from);
}

export function timeAt(position: number, span: TimeSpan): number {
  const time = span.from + (position - EDGE) / (1 - 2 * EDGE) * (span.to - span.from);
  return Math.min(span.to, Math.max(span.from, time));
}

export function timelineTicks(span: TimeSpan, locale: string, most = 8): Tick[] {
  const start = new Date(span.from);
  const days = (span.to - span.from) / DAY;
  const monthly = days > 45;
  const step = monthly ? Math.ceil(days / 30 / most) : Math.max(1, Math.ceil(days / most));
  const at = (index: number) => (monthly
    ? new Date(start.getFullYear(), start.getMonth() + index * step, 1)
    : new Date(start.getFullYear(), start.getMonth(), start.getDate() + index * step)).getTime();
  const severalYears = start.getFullYear() !== new Date(span.to).getFullYear();
  const format = new Intl.DateTimeFormat(locale, monthly ? { month: severalYears ? 'short' : 'long' } : { day: 'numeric', month: 'short' });
  const ticks: Tick[] = [];
  let year = 0;
  for (let index = 0; at(index) <= span.to; index += 1) {
    const time = at(index);
    if (time < span.from && at(index + 1) <= span.from) continue;
    const date = new Date(time);
    const newYear = monthly && severalYears && date.getFullYear() !== year;
    year = date.getFullYear();
    ticks.push({ time: Math.max(time, span.from), end: at(index + 1) - 1, label: newYear ? `${format.format(date)} ${year}` : format.format(date) });
  }
  return ticks;
}

export function bubbleRadius(count: number, most: number, small: number, large: number): number {
  return small + (large - small) * Math.sqrt(count / Math.max(1, most));
}

export function packLane(bubbles: Bubble[]): { offsets: Map<string, number>; above: number; below: number } {
  const placed: (Bubble & { y: number })[] = [];
  const offsets = new Map<string, number>();
  let above = 0;
  let below = 0;
  for (const bubble of [...bubbles].sort((a, b) => b.radius - a.radius || a.x - b.x)) {
    const free = (y: number) => placed.every((other) => (
      Math.hypot(other.x - bubble.x, other.y - y) >= other.radius + bubble.radius + 1
    ));
    let y = 0;
    for (let shift = 0; shift <= MAX_DODGE; shift += DODGE_STEP) {
      const place = [shift, -shift].find(free);
      if (place !== undefined) {
        y = place;
        break;
      }
    }
    placed.push({ ...bubble, y });
    offsets.set(bubble.id, y);
    above = Math.max(above, bubble.radius - y);
    below = Math.max(below, bubble.radius + y);
  }
  return { offsets, above, below };
}

export interface StripMark<T> {
  position: number;
  line: T;
  count: number;
}

export function stripMarks<T extends { start: number | null }>(lines: T[], duration: number, slots = 120): StripMark<T>[] {
  const marks = new Map<number, StripMark<T>>();
  for (const line of lines) {
    if (line.start === null || duration <= 0) continue;
    const position = Math.min(1, Math.max(0, line.start / duration));
    const slot = Math.min(slots - 1, Math.floor(position * slots));
    const mark = marks.get(slot);
    if (mark) mark.count += 1;
    else marks.set(slot, { position, line, count: 1 });
  }
  return [...marks.values()];
}

export function tellingLines<T extends { text: string }>(lines: T[], count: number): T[] {
  if (lines.length <= count) return lines;
  const score = (text: string) => (text.length > 220 ? 100 : text.length);
  const chosen = new Set([...lines].sort((a, b) => score(b.text) - score(a.text)).slice(0, count));
  return lines.filter((line) => chosen.has(line));
}
