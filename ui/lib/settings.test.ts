import { describe, expect, it } from 'vitest';
import { budgetLevel, budgetLines, budgetNotices, budgetText, worstLevel } from './budget';
import { enabledNotices, inQuietHours, minutesOf, mutedReason, watchSessions } from './notify';
import { DEFAULT_SETTINGS, MAX_MONEY, enabledSessions, money, sanitize } from './settings';
import { readStored, type KeyValueStore } from './storage';
import type { Session } from './types';
import { compareVersions, parseVersion, readRelease } from './update';

const usage = () => ({ input: 0, output: 0, cacheRead: 0, cacheWrite5m: 0, cacheWrite1h: 0 });
const session = (id: string, patch: Partial<Session> = {}): Session => ({
  agent: 'claude', pid: 100, sessionId: id, name: id, title: null, cwd: `/home/u/${id}`, branch: null, status: 'idle', statusSince: null,
  startedAt: 0, version: '2.1.0', kind: 'interactive', entrypoint: 'cli', model: 'claude-opus-5-5', usage: usage(), cost: null,
  costPartial: false, contextTokens: null, contextWindow: 200_000, lastActivity: null, prompts: 0, tools: 0, toolErrors: 0, errorStreak: 0, subagents: 0, subagentUsage: usage(), subagentCost: null, subagentCostPartial: false,
  permissionMode: null, effort: null, awaySummary: null, lastPrompt: null, transcript: true, ...patch,
});

/** A `localStorage` stand-in backed by a map. */
function memoryStore(entries: Record<string, string>): KeyValueStore & { keys: () => string[] } {
  const map = new Map(Object.entries(entries));
  return {
    getItem: (key) => map.get(key) ?? null,
    setItem: (key, value) => void map.set(key, value),
    removeItem: (key) => void map.delete(key),
    keys: () => [...map.keys()].sort(),
  };
}

describe('stored values', () => {
  it('moves a value kept under the old agent-gui key to the new key, once', () => {
    const store = memoryStore({ 'agent-gui.settings': '{"theme":"amber"}' });
    expect(readStored(store, 'agent-dash.settings', 'agent-gui.settings')).toBe('{"theme":"amber"}');
    expect(store.keys()).toEqual(['agent-dash.settings']);
    expect(readStored(store, 'agent-dash.settings', 'agent-gui.settings')).toBe('{"theme":"amber"}');
    expect(sanitize(JSON.parse(store.getItem('agent-dash.settings') ?? '{}')).theme).toBe('amber');
  });

  it('prefers the new key and leaves the old one alone when both exist', () => {
    const store = memoryStore({ 'agent-dash.layout': '{"tab":"usage"}', 'agent-gui.layout': '{"tab":"system"}' });
    expect(readStored(store, 'agent-dash.layout', 'agent-gui.layout')).toBe('{"tab":"usage"}');
    expect(store.keys()).toEqual(['agent-dash.layout', 'agent-gui.layout']);
  });

  it('returns nothing when neither key exists, and still returns the old value when it cannot be moved', () => {
    expect(readStored(memoryStore({}), 'agent-dash.layout', 'agent-gui.layout')).toBeNull();
    const full: KeyValueStore = {
      getItem: (key) => (key === 'agent-gui.layout' ? '{"tab":"system"}' : null),
      setItem: () => {
        throw new Error('quota');
      },
      removeItem: () => {},
    };
    expect(readStored(full, 'agent-dash.layout', 'agent-gui.layout')).toBe('{"tab":"system"}');
  });
});

describe('settings', () => {
  it('reads money as a bounded amount in whole cents', () => {
    expect(money(12.345, 0)).toBe(12.35);
    expect(money(' 40 ', 0)).toBe(40);
    expect(money(0, 5)).toBe(0);
    expect(money(MAX_MONEY * 10, 0)).toBe(MAX_MONEY);
    for (const bad of [-1, Number.NaN, Number.POSITIVE_INFINITY, '', 'abc', null, undefined, {}]) expect(money(bad, 7)).toBe(7);
  });

  it('keeps valid new settings and replaces the rest', () => {
    const kept = sanitize({ density: 'compact', fontScale: 1.25, accent: 'cyan', reduceMotion: true, minBusySec: 120, errorStreak: 5, costThreshold: '12.5', quietHours: true, quietFrom: '23:30', quietTo: '06:15', chime: true, budgetDaily: 50, budgetMonthly: 900.004, budgetWarnPercent: 90, disabledSources: ['claude', 'nope', 3] });
    expect(kept).toEqual({ ...DEFAULT_SETTINGS, density: 'compact', fontScale: 1.25, accent: 'cyan', reduceMotion: true, minBusySec: 120, errorStreak: 5, costThreshold: 12.5, quietHours: true, quietFrom: '23:30', quietTo: '06:15', chime: true, budgetDaily: 50, budgetMonthly: 900, budgetWarnPercent: 90, disabledSources: ['claude'] });
    const replaced = sanitize({ density: 'tiny', fontScale: 3, accent: 'amber', minBusySec: 7, errorStreak: 1, costThreshold: 0, quietFrom: '24:00', quietTo: '8:00', budgetDaily: -5, budgetWarnPercent: 10, language: 'xx', disabledSources: 'claude' });
    expect(replaced).toEqual(DEFAULT_SETTINGS);
  });

  it('hides the sessions of a source that is switched off', () => {
    const sessions = [{ agent: 'claude', id: 1 }, { agent: 'codex', id: 2 }];
    expect(enabledSessions(sessions, { disabledSources: [] })).toBe(sessions);
    expect(enabledSessions(sessions, { disabledSources: ['claude'] })).toEqual([{ agent: 'codex', id: 2 }]);
  });
});

describe('notification rules', () => {
  const at = 1_000_000;

  it('notifies once when the error streak reaches the threshold', () => {
    const first = watchSessions(null, [session('a', { errorStreak: 5 }), session('b', { errorStreak: 1 })], at);
    expect(first.notices).toEqual([]);
    const second = watchSessions(first.watches, [session('a', { errorStreak: 6 }), session('b', { errorStreak: 3 })], at + 2000);
    expect(second.notices.map((notice) => [notice.kind, notice.sessionId, notice.title])).toEqual([['errors', 'b', 'b: 3 tool calls failed in a row']]);
    const third = watchSessions(second.watches, [session('a', { errorStreak: 0 }), session('b', { errorStreak: 4 })], at + 4000);
    expect(third.notices).toEqual([]);
    const again = watchSessions(third.watches, [session('a', { errorStreak: 5 }), session('b', { errorStreak: 4 })], at + 6000, { errorStreak: 5 });
    expect(again.notices.map((notice) => notice.sessionId)).toEqual(['a']);
  });

  it('notifies when a session crosses the cost threshold while it is watched', () => {
    const first = watchSessions(null, [session('a', { cost: 4 }), session('rich', { cost: 90 })], at, { costThreshold: 5 });
    const second = watchSessions(first.watches, [session('a', { cost: 5.2 }), session('rich', { cost: 95 }), session('resumed', { cost: 40 })], at + 2000, { costThreshold: 5 });
    expect(second.notices.map((notice) => [notice.kind, notice.sessionId])).toEqual([['cost', 'a']]);
    expect(second.notices[0].title).toBe('a passed est. $5.00');
    expect(watchSessions(second.watches, [session('a', { cost: 9 })], at + 4000, { costThreshold: 5 }).notices).toEqual([]);
    expect(watchSessions(first.watches, [session('a', { cost: 500 })], at + 2000).notices).toEqual([]);
  });

  it('uses the chosen minimum working time for finished turns', () => {
    const start = watchSessions(null, [session('a')], at);
    const working = watchSessions(start.watches, [session('a', { status: 'busy' })], at + 1000);
    const done = [session('a', { status: 'idle' })];
    expect(watchSessions(working.watches, done, at + 13_000, { minBusyMs: 10_000 }).notices.map((notice) => notice.kind)).toEqual(['finished']);
    expect(watchSessions(working.watches, done, at + 13_000, { minBusyMs: 60_000 }).notices).toEqual([]);
  });

  it('switches every kind on and off', () => {
    const notices = (['waiting', 'finished', 'errors', 'cost', 'budget'] as const).map((kind) => ({ kind, sessionId: kind, title: '', body: '' }));
    expect(enabledNotices(notices, { notifyWaiting: true, notifyFinished: true }).map((notice) => notice.kind)).toEqual(['waiting', 'finished']);
    expect(enabledNotices(notices, { notifyWaiting: false, notifyFinished: false, notifyErrors: true, notifyCost: true, notifyBudget: true }).map((notice) => notice.kind)).toEqual(['errors', 'cost', 'budget']);
  });

  it('knows the quiet hours, also past midnight', () => {
    expect(minutesOf('00:00')).toBe(0);
    expect(minutesOf('23:59')).toBe(1439);
    expect(minutesOf('24:00')).toBeNull();
    expect(minutesOf('7:30')).toBeNull();
    const night = (minutes: number) => inQuietHours(minutes, '22:00', '08:00');
    expect([21 * 60 + 59, 22 * 60, 23 * 60 + 59, 0, 7 * 60 + 59, 8 * 60, 12 * 60].map(night)).toEqual([false, true, true, true, true, false, false]);
    const lunch = (minutes: number) => inQuietHours(minutes, '12:00', '13:00');
    expect([11 * 60 + 59, 12 * 60, 12 * 60 + 59, 13 * 60].map(lunch)).toEqual([false, true, true, false]);
    expect(inQuietHours(600, '10:00', '10:00')).toBe(false);
    expect(inQuietHours(600, 'x', '11:00')).toBe(false);
  });

  it('holds notifications back while paused or in quiet hours', () => {
    const quiet = { quietHours: true, quietFrom: '22:00', quietTo: '08:00' };
    const evening = new Date(2026, 11, 5, 23, 15);
    const noon = new Date(2026, 11, 5, 12, 0);
    expect(mutedReason(quiet, evening, 0)).toBe('quiet');
    expect(mutedReason(quiet, noon, 0)).toBeNull();
    expect(mutedReason({ ...quiet, quietHours: false }, evening, 0)).toBeNull();
    expect(mutedReason(quiet, noon, noon.getTime() + 1)).toBe('paused');
    expect(mutedReason(quiet, noon, noon.getTime())).toBeNull();
  });
});

describe('budget', () => {
  const settings = { budgetDaily: 50, budgetMonthly: 400, budgetWarnPercent: 75 };
  const spend = (today: number | null, month: number | null) => ({ today: { cost: today }, calendarMonth: { cost: month } });

  it('warns from the warning share and turns critical at the budget', () => {
    expect([0, 37.49, 37.5, 49.99, 50, 80].map((spent) => budgetLevel(spent, 50, 75))).toEqual(['ok', 'ok', 'warn', 'warn', 'crit', 'crit']);
    expect(budgetLevel(1000, 0, 75)).toBe('ok');
    expect(budgetLevel(1000, Number.NaN, 75)).toBe('ok');
  });

  it('makes one line per budget that is set', () => {
    expect(budgetLines(null, settings, '2026-12-05')).toEqual([]);
    expect(budgetLines(spend(10, 20), { ...settings, budgetDaily: 0, budgetMonthly: 0 }, '2026-12-05')).toEqual([]);
    const lines = budgetLines(spend(40, null), settings, '2026-12-05');
    expect(lines).toEqual([
      { period: 'today', key: '2026-12-05', spent: 40, limit: 50, ratio: 0.8, level: 'warn' },
      { period: 'month', key: '2026-12', spent: 0, limit: 400, ratio: 0, level: 'ok' },
    ]);
    expect(worstLevel(lines)).toBe('warn');
    expect(worstLevel([])).toBe('ok');
    expect(budgetText(lines[0])).toBe("Today's est. $40.00 of $50.00 budget (80%)");
  });

  it('notifies when a level rises, once, and starts over on a new day', () => {
    const look = (seen: Parameters<typeof budgetNotices>[0], today: number, day = '2026-12-05') => budgetNotices(seen, budgetLines(spend(today, 0), settings, day));
    const first = look({}, 60);
    expect(first.notices).toEqual([]);
    expect(first.seen.today).toEqual({ key: '2026-12-05', level: 'crit' });
    const calm = look({}, 10);
    const warned = look(calm.seen, 38);
    expect(warned.notices.map((notice) => [notice.kind, notice.title])).toEqual([['budget', "Today's budget is at 76%"]]);
    expect(look(warned.seen, 45).notices).toEqual([]);
    const used = look(warned.seen, 51);
    expect(used.notices.map((notice) => notice.title)).toEqual(["Today's budget is used up"]);
    expect(look(used.seen, 2, '2026-12-06').notices).toEqual([]);
    expect(look(used.seen, 40, '2026-12-06').notices.map((notice) => notice.title)).toEqual(["Today's budget is at 80%"]);
  });
});

describe('update check', () => {
  it('parses and compares versions', () => {
    expect(parseVersion('v0.1.0')).toEqual([0, 1, 0]);
    expect(parseVersion('1.2')).toEqual([1, 2, 0]);
    expect(parseVersion('2.0.1-beta.3')).toEqual([2, 0, 1]);
    expect(parseVersion('latest')).toBeNull();
    expect(compareVersions('v0.2.0', '0.1.9')).toBeGreaterThan(0);
    expect(compareVersions('0.1.0', 'v0.1.0')).toBe(0);
    expect(compareVersions('0.9.9', '1.0.0')).toBeLessThan(0);
    expect(compareVersions('0.10.0', '0.9.0')).toBeGreaterThan(0);
    expect(compareVersions('nightly', '1.0.0')).toBe(0);
  });

  it('reads what the releases API answered', () => {
    expect(readRelease('0.1.0', 200, { tag_name: 'v0.2.0' })).toMatchObject({ state: 'available', latest: 'v0.2.0' });
    expect(readRelease('0.1.0', 200, { tag_name: 'v0.1.0' })).toMatchObject({ state: 'current', latest: 'v0.1.0' });
    expect(readRelease('0.1.0', 200, { tag_name: 'v0.0.1' }).state).toBe('current');
    expect(readRelease('0.1.0', 404, { message: 'Not Found' }).state).toBe('none');
    expect(readRelease('0.1.0', 403, null).state).toBe('error');
    expect(readRelease('0.1.0', 200, { tag_name: 'nightly' }).state).toBe('error');
    expect(readRelease('0.1.0', 200, null).state).toBe('error');
    expect(readRelease('0.1.0', 500, { tag_name: 'v9.0.0' }).state).toBe('error');
  });
});
