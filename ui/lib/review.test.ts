import { afterEach, describe, expect, it, vi } from 'vitest';
import { turnView } from './detail';
import { clockTime, relativeTo } from './format';
import { modKey } from './keys';
import { isStale } from './link';
import { DEFAULT_LAYOUT } from './layout';

afterEach(() => vi.useRealTimers());

describe('an ended session', () => {
  const turn = { number: 2, startedAt: 1000, durationMs: null, running: ['Bash'] };
  it('has no running turn', () => {
    expect(turnView('ended', turn, 9000)).toEqual({ state: 'stopped', elapsedMs: null, running: [] });
    expect(turnView('busy', turn, 9000).state).toBe('running');
    expect(turnView('ended', { ...turn, durationMs: 5 }, 9000).state).toBe('finished');
  });
});

describe('clockTime', () => {
  it('takes the date from the same clock as the time', () => {
    vi.useFakeTimers({ now: new Date(2026, 11, 28, 12) });
    // Just after and just before local midnight: one of the two is another day in UTC, whatever the zone but UTC itself.
    expect(clockTime(new Date(2026, 11, 20, 0, 30).getTime())).toBe('2026-12-20 00:30');
    expect(clockTime(new Date(2026, 11, 20, 23, 30).getTime())).toBe('2026-12-20 23:30');
  });
});

describe('relativeTo', () => {
  it('drops the folder of the session and nothing else', () => {
    expect(relativeTo('/work/app/src/a.ts', '/work/app')).toBe('src/a.ts');
    expect(relativeTo('/work/app/src/a.ts', '/work/app/')).toBe('src/a.ts');
    expect(relativeTo('C:\\work\\app\\a.ts', 'C:\\work\\app')).toBe('a.ts');
    expect(relativeTo('/work/apple/a.ts', '/work/app')).toBe('/work/apple/a.ts');
    expect(relativeTo('/etc/hosts', '')).toBe('/etc/hosts');
    expect(relativeTo('Read · /work/app/a.ts', '/work/app')).toBe('Read · a.ts');
  });
});

describe('isStale', () => {
  it('allows a few slow refreshes before it says so', () => {
    expect(isStale(1000, 6000, 2000)).toBe(false);
    expect(isStale(1000, 30_000, 2000)).toBe(true);
    expect(isStale(1000, 100_000, 60_000)).toBe(false);
  });
});

it('puts the sessions that need input first by default', () => {
  expect(DEFAULT_LAYOUT.sort).toBe('status');
});

it('names the modifier key of the computer', () => {
  expect(modKey('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)')).toBe('⌘');
  expect(modKey('Mozilla/5.0 (Windows NT 10.0; Win64; x64)')).toBe('Ctrl');
});
