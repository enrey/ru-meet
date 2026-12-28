import { describe, expect, test } from 'bun:test';
import { packLane, positionOf, stripMarks, tellingLines, timeAt, timelineSpan, timelineTicks } from '@/lib/search-timeline';

const at = (text: string) => new Date(text).getTime();

describe('search timeline', () => {
  test('a single meeting sits in the middle of a week', () => {
    const time = at('2026-12-10T12:00');
    expect(positionOf(time, timelineSpan([time]))).toBeCloseTo(0.5);
  });

  test('a position turns back into its time and stays inside the span', () => {
    const span = timelineSpan([at('2026-09-01T00:00'), at('2026-12-20T00:00')]);
    const time = at('2026-10-15T09:00');
    expect(Math.abs(timeAt(positionOf(time, span), span) - time)).toBeLessThan(1000);
    expect(timeAt(-1, span)).toBe(span.from);
    expect(timeAt(2, span)).toBe(span.to);
  });

  test('months cover the span without gaps and name the year once it changes', () => {
    const autumn = timelineTicks({ from: at('2026-09-21T10:00'), to: at('2026-12-25T10:00') }, 'ru-RU');
    expect(autumn.map((tick) => tick.label)).toEqual(['сентябрь', 'октябрь', 'ноябрь', 'декабрь']);
    autumn.slice(1).forEach((tick, index) => expect(tick.time).toBe(autumn[index].end + 1));
    const years = timelineTicks({ from: at('2024-11-05T10:00'), to: at('2026-12-25T10:00') }, 'ru-RU');
    expect(years.length).toBeLessThanOrEqual(9);
    expect(years.filter((tick) => /\d{4}/.test(tick.label)).length).toBe(3);
  });

  test('a short span is marked in days', () => {
    const days = timelineTicks({ from: at('2026-12-01T10:00'), to: at('2026-12-07T10:00') }, 'ru-RU');
    expect(days).toHaveLength(7);
  });

  test('meetings of one day do not cover each other', () => {
    const bubbles = [20, 14, 10, 4, 4, 4].map((radius, index) => ({ id: String(index), x: 100, radius }));
    const { offsets, above, below } = packLane(bubbles);
    expect(offsets.get('0')).toBe(0);
    for (const a of bubbles) {
      expect(a.radius - offsets.get(a.id)!).toBeLessThanOrEqual(above);
      expect(a.radius + offsets.get(a.id)!).toBeLessThanOrEqual(below);
      for (const b of bubbles) {
        if (a !== b) expect(Math.abs(offsets.get(a.id)! - offsets.get(b.id)!)).toBeGreaterThanOrEqual(a.radius + b.radius);
      }
    }
  });

  test('neighbouring lines share a mark and untimed lines have none', () => {
    const marks = stripMarks([{ start: 10 }, { start: 11 }, { start: 3000 }, { start: null }], 3600);
    expect(marks.map((mark) => mark.count)).toEqual([2, 1]);
    expect(marks[0].line.start).toBe(10);
  });

  test('the fullest lines are shown in the order they were said', () => {
    const lines = ['Да.', 'Бюджет сократили до трёхсот тысяч.', 'Ну да.', 'Пересчитаю смету к пятнице.'].map((text) => ({ text }));
    expect(tellingLines(lines, 2)).toEqual([lines[1], lines[3]]);
  });
});
