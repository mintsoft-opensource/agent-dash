import { describe, expect, it } from 'vitest';
import type { Usage } from './types';
import {
  addDays, allowedGroups, changeText, blockState, buildQuery, bytesLabel, bytesOf, cacheHitRatio, cacheTokens, folderName, formatMetric, freshTokens, heatmapPeak, hourLabels, splitProject,
  localDay, parseDay, passFinished, pollDelay, presetRange, progressFraction, progressLabel, rangeDays, rankGroups, seriesAxis, seriesPeak, seriesStacks, shares,
  activeFilters, shortId, toggleFilter, topSessions, validateRange, type Block, type Period, type SessionUse, type UsageProgress,
} from './usage';

const use = (patch: Partial<Usage> = {}): Usage => ({ input: 0, output: 0, cacheRead: 0, cacheWrite5m: 0, cacheWrite1h: 0, ...patch });
const period = (label: string, cost: number | null, usage: Partial<Usage> = {}, costPartial = false): Period => ({
  label, start: label, end: label, usage: use(usage), cost, costPartial, messages: 1,
});
const progress = (patch: Partial<UsageProgress> = {}): UsageProgress => ({
  running: false, filesDone: 0, filesTotal: 0, bytesDone: 0, bytesTotal: 0, indexedFiles: 0, cacheBytes: 0, updatedAt: null, error: null, ...patch,
});
const sessionUse = (sessionId: string, cost: number | null, output = 0): SessionUse => ({
  agent: 'claude', sessionId, resumeCommand: null, project: `/p/${sessionId}`, usage: use({ output }), cost, costPartial: false, messages: 1, firstAt: 0, lastAt: 0,
});

describe('change from the range before', () => {
  it('reads as a signed percentage', () => {
    expect(changeText(null)).toBe('—');
    expect(changeText(Number.NaN)).toBe('—');
    expect(changeText(0.004)).toBe('0%');
    expect(changeText(0.123)).toBe('+12%');
    expect(changeText(-0.05)).toBe('−5%');
    expect(changeText(2.5)).toBe('+250%');
    expect(changeText(-1)).toBe('−100%');
  });
});

describe('usage filters', () => {
  it('sets, replaces and drops a filter, and lists them in table order', () => {
    const one = toggleFilter({}, 'project', 'D:\\a');
    expect(one).toEqual({ project: 'D:\\a' });
    expect(toggleFilter(one, 'project', 'D:\\b')).toEqual({ project: 'D:\\b' });
    expect(toggleFilter(one, 'project', 'D:\\a')).toEqual({});
    const both = toggleFilter(one, 'agent', 'codex');
    expect(one).toEqual({ project: 'D:\\a' });
    expect(activeFilters({ ...both, model: 'gpt-6' })).toEqual([
      { kind: 'agent', name: 'codex' },
      { kind: 'project', name: 'D:\\a' },
      { kind: 'model', name: 'gpt-6' },
    ]);
    expect(activeFilters({ model: '' })).toEqual([]);
  });
});

describe('usage ranges', () => {
  // Local dates: built with the local-time constructor, so no UTC drift in any timezone.
  const today = new Date(2026, 11, 5, 0, 30);

  it('formats and parses local days', () => {
    expect(localDay(today)).toBe('2026-12-05');
    expect(localDay(new Date(2026, 11, 5, 23, 59))).toBe('2026-12-05');
    expect(parseDay('2026-02-30')).toBeNull();
    expect(parseDay('2026-2-3')).toBeNull();
    expect(parseDay('2026-03-01')?.getDate()).toBe(1);
    expect(addDays('2026-03-01', -1)).toBe('2026-02-28');
    expect(addDays('2026-12-31', 1)).toBe('2027-01-01');
  });

  it('turns presets into inclusive ranges ending today', () => {
    expect(presetRange('today', today)).toEqual({ from: '2026-12-05', to: '2026-12-05' });
    expect(presetRange('7d', today)).toEqual({ from: '2026-11-29', to: '2026-12-05' });
    expect(presetRange('30d', today)).toEqual({ from: '2026-11-06', to: '2026-12-05' });
    expect(rangeDays('2026-11-29', '2026-12-05')).toBe(7);
    expect(rangeDays('2026-03-01', '2026-03-31')).toBe(31);
    expect(rangeDays('2026-12-05', '2026-12-01')).toBe(0);
  });

  it('validates custom ranges', () => {
    expect(validateRange('2026-11-01', '2026-12-05', today)).toBeNull();
    expect(validateRange('2026-12-05', '2026-12-05', today)).toBeNull();
    expect(validateRange('2026-12-04', '2026-12-01', today)).toBe('Start date is after end date');
    expect(validateRange('2026-12-01', '2026-12-06', today)).toBe('End date is in the future');
    expect(validateRange('', '2026-12-01', today)).toBe('Pick both dates');
  });

  it('offers week and month grouping only for long ranges', () => {
    expect(allowedGroups('2026-12-05', '2026-12-05')).toEqual(['day']);
    expect(allowedGroups('2026-11-29', '2026-12-05')).toEqual(['day']);
    expect(allowedGroups('2026-11-06', '2026-12-05')).toEqual(['day', 'week']);
    expect(allowedGroups('2026-09-01', '2026-12-05')).toEqual(['day', 'week', 'month']);
    expect(buildQuery('2026-11-29', '2026-12-05', 'month')).toEqual({ from: '2026-11-29', to: '2026-12-05', group: 'day' });
    expect(buildQuery('2026-11-06', '2026-12-05', 'week').group).toBe('week');
  });
});

describe('usage numbers', () => {
  it('splits fresh and cache tokens and the cache hit ratio', () => {
    const usage = use({ input: 100, output: 50, cacheRead: 700, cacheWrite5m: 150, cacheWrite1h: 50 });
    expect(freshTokens(usage)).toBe(150);
    expect(cacheTokens(usage)).toBe(900);
    expect(cacheHitRatio(usage)).toBeCloseTo(0.7);
    expect(cacheHitRatio(use({ output: 10 }))).toBeNull();
  });

  it('computes share percentages', () => {
    expect(shares([1, 3])).toEqual([25, 75]);
    expect(shares([0, 0])).toEqual([0, 0]);
    expect(shares([])).toEqual([]);
  });

  it('ranks groups by the metric with shares', () => {
    const groups = [
      { name: 'a', usage: use({ input: 10 }), cost: 1 },
      { name: 'b', usage: use({ input: 30, cacheRead: 100 }), cost: 3 },
      { name: 'c', usage: use({ input: 5 }), cost: null },
    ];
    expect(rankGroups(groups, 'cost').map(({ item, share }) => [item.name, share])).toEqual([['b', 75], ['a', 25], ['c', 0]]);
    expect(rankGroups(groups, 'all')[0].item.name).toBe('b');
    expect(rankGroups(groups, 'fresh').map(({ item }) => item.name)).toEqual(['b', 'a', 'c']);
  });

  it('orders top sessions by cost, unpriced last', () => {
    const list = [sessionUse('x', null, 999), sessionUse('y', 2), sessionUse('z', 5), sessionUse('w', 2, 10)];
    expect(topSessions(list, 3).map((item) => item.sessionId)).toEqual(['z', 'w', 'y']);
    expect(folderName('C:\\work\\agent-dash')).toBe('agent-dash');
    expect(folderName('/home/u/app/')).toBe('app');
    expect(splitProject('C:\\work\\agent-dash')).toEqual(['agent-dash', 'C:\\work']);
    expect(splitProject('/home/u/app/')).toEqual(['app', '/home/u']);
    expect(splitProject('~/notes')).toEqual(['notes', '~']);
    expect(splitProject('scratch')).toEqual(['scratch', '']);
    expect(splitProject('/')).toEqual(['/', '']);
    expect(shortId('0123456789abcdef')).toBe('01234567');
  });
});

describe('usage chart', () => {
  const series = [period('12-01', 1.5, { input: 10, output: 5, cacheRead: 100 }), period('12-02', null), period('12-03', 4.25, { input: 2, cacheWrite1h: 8 }, true)];

  it('builds stacks per metric', () => {
    expect(seriesStacks(series, 'cost')).toEqual([{ part: 'cost', values: [1.5, 0, 4.25] }]);
    expect(seriesStacks(series, 'fresh')).toEqual([{ part: 'fresh', values: [15, 0, 2] }]);
    expect(seriesStacks(series, 'all')).toEqual([
      { part: 'fresh', values: [15, 0, 2] },
      { part: 'cache', values: [100, 0, 8] },
    ]);
  });

  it('names the peak and the axis', () => {
    expect(seriesPeak(series, 'cost')).toBe('Peak 12-03: ≥$4.25');
    expect(seriesPeak(series, 'all')).toBe('Peak 12-01: 115');
    expect(seriesPeak([period('x', null)], 'cost')).toBe('No usage in this range');
    expect(seriesAxis(series)).toEqual(['12-01', '12-02', '12-03']);
    expect(seriesAxis([...series, period('12-04', 0), period('12-05', 0)])).toEqual(['12-01', '12-03', '12-05']);
    expect(seriesAxis([])).toEqual([]);
    expect(formatMetric(1500, 'fresh')).toBe('1.5K');
    expect(formatMetric(2, 'cost', true)).toBe('≥$2.00');
  });
});

describe('usage block', () => {
  const start = new Date(2026, 11, 5, 14, 0).getTime();
  const block: Block = { start, end: start + 5 * 3_600_000, lastAt: start, usage: use(), cost: 1, costPartial: false, burnPerHour: 0.5, projected: 2.5 };

  it('reports elapsed fraction and labels', () => {
    const state = blockState(block, start + 2 * 3_600_000 + 30 * 60_000);
    expect(state.active).toBe(true);
    expect(state.fraction).toBeCloseTo(0.5);
    expect(state.range).toBe('14:00–19:00');
    expect(state.elapsed).toBe('2h 30m');
    expect(state.left).toBe('2h 30m');
  });

  it('is inactive without a block or after it ends', () => {
    expect(blockState(null, start).active).toBe(false);
    expect(blockState(block, block.end).active).toBe(false);
    expect(blockState(block, start - 1000).fraction).toBe(0);
  });
});

describe('usage progress', () => {
  it('formats bytes and progress', () => {
    expect(bytesLabel(512)).toBe('512 B');
    expect(bytesLabel(340_000_000)).toBe('340 MB');
    expect(bytesLabel(4_812_000_000)).toBe('4.8 GB');
    expect(bytesOf(1_200_000_000, 4_800_000_000)).toBe('1.2 / 4.8 GB');
    expect(bytesOf(20_000_000, 600_000_000)).toBe('20 / 600 MB');
    const running = progress({ running: true, filesDone: 123, filesTotal: 365, bytesDone: 1_200_000_000, bytesTotal: 4_800_000_000 });
    expect(progressLabel(running)).toBe('INDEXING 123 / 365 files · 1.2 / 4.8 GB');
    expect(progressFraction(running)).toBeCloseTo(0.25);
    expect(progressFraction(progress({ filesDone: 1, filesTotal: 4 }))).toBe(0.25);
    expect(progressFraction(progress())).toBe(0);
  });

  it('polls fast while indexing and notices finished passes', () => {
    expect(pollDelay(progress({ running: true }))).toBe(1000);
    expect(pollDelay(progress())).toBe(15_000);
    expect(pollDelay(null)).toBe(15_000);
    expect(passFinished(null, progress())).toBe(false);
    expect(passFinished(progress({ running: true }), progress({ updatedAt: 5 }))).toBe(true);
    expect(passFinished(progress({ updatedAt: 5 }), progress({ updatedAt: 9 }))).toBe(true);
    expect(passFinished(progress({ updatedAt: 5 }), progress({ updatedAt: 5 }))).toBe(false);
    expect(passFinished(progress({ running: true }), progress({ running: true, updatedAt: 9 }))).toBe(false);
  });
});

describe('usage heatmap', () => {
  it('labels hours and the peak cell', () => {
    const labels = hourLabels();
    expect(labels).toHaveLength(24);
    expect(labels.filter(Boolean)).toEqual(['00', '03', '06', '09', '12', '15', '18', '21']);
    const rows = Array.from({ length: 7 }, () => Array<number>(24).fill(0));
    expect(heatmapPeak(rows, 'cost')).toBe('No activity in this range');
    rows[2][14] = 3.2;
    rows[0][1] = 1;
    expect(heatmapPeak(rows, 'cost')).toBe('Busiest hour Wed 14:00 · est. $3.20');
    expect(heatmapPeak(rows.map((row) => row.map((value) => value * 1000)), 'all')).toBe('Busiest hour Wed 14:00 · 3.2K tokens');
  });
});
