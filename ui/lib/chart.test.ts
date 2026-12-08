import { describe, expect, it } from 'vitest';
import { areaPath, smoothPath, type Point } from './chart';
import { placeTip } from './tooltip';

/** Every number of a path, in order. */
const numbers = (path: string) => (path.match(/-?\d+(\.\d+)?/g) ?? []).map(Number);

describe('smoothPath', () => {
  it('draws nothing, a point or a straight line for fewer than three points', () => {
    expect(smoothPath([])).toBe('');
    expect(smoothPath([{ x: 0, y: 5 }])).toBe('M0.00,5.00');
    expect(smoothPath([{ x: 0, y: 5 }, { x: 10, y: 1 }])).toBe('M0.00,5.00 L10.00,1.00');
  });

  it('passes through every point', () => {
    const points: Point[] = [{ x: 0, y: 80 }, { x: 10, y: 20 }, { x: 20, y: 60 }, { x: 30, y: 60 }];
    const path = smoothPath(points);
    expect(path.startsWith('M0.00,80.00 C')).toBe(true);
    for (const point of points.slice(1)) expect(path).toContain(` ${point.x.toFixed(2)},${point.y.toFixed(2)}`);
  });

  it('never leaves the range of the two points a segment joins', () => {
    const points: Point[] = [0, 100, 100, 3, 97, 0, 0, 50].map((y, x) => ({ x: x * 10, y }));
    const values = numbers(smoothPath(points)).slice(2);
    points.slice(0, -1).forEach((from, index) => {
      const to = points[index + 1];
      const [, firstY, , secondY] = values.slice(index * 6, index * 6 + 4);
      const low = Math.min(from.y, to.y);
      const high = Math.max(from.y, to.y);
      for (const y of [firstY, secondY]) {
        expect(y).toBeGreaterThanOrEqual(low - 0.01);
        expect(y).toBeLessThanOrEqual(high + 0.01);
      }
    });
  });

  it('keeps a flat stretch flat', () => {
    const path = smoothPath([{ x: 0, y: 40 }, { x: 10, y: 40 }, { x: 20, y: 40 }]);
    expect(numbers(path).filter((_, index) => index % 2 === 1).every((y) => y === 40)).toBe(true);
  });
});

describe('areaPath', () => {
  it('closes the line down to the baseline', () => {
    const path = areaPath([{ x: 0, y: 50 }, { x: 100, y: 10 }], 100);
    expect(path).toBe('M0.00,50.00 L100.00,10.00 L100.00,100.00 L0.00,100.00 Z');
    expect(areaPath([{ x: 0, y: 50 }], 100)).toBe('');
  });
});

describe('placeTip', () => {
  const view = { width: 800, height: 600 };
  const tip = { width: 120, height: 30 };

  it('centres the tooltip below its anchor', () => {
    expect(placeTip({ left: 300, right: 340, top: 100, bottom: 120 }, tip, view)).toEqual({ left: 260, top: 128 });
  });

  it('goes above when there is no room below', () => {
    expect(placeTip({ left: 300, right: 340, top: 560, bottom: 590 }, tip, view)).toEqual({ left: 260, top: 522 });
  });

  it('stays inside the window at the left and right edges', () => {
    expect(placeTip({ left: 0, right: 20, top: 100, bottom: 120 }, tip, view).left).toBe(8);
    expect(placeTip({ left: 780, right: 800, top: 100, bottom: 120 }, tip, view).left).toBe(800 - 120 - 8);
  });

  it('stays inside a window too short for either side', () => {
    const place = placeTip({ left: 10, right: 30, top: 5, bottom: 35 }, { width: 120, height: 30 }, { width: 400, height: 60 });
    expect(place.top).toBe(22);
  });
});
