import { describe, expect, it } from 'vitest';
import { budgetTitle, notifyPrefs } from './notify';
import { DEFAULT_SETTINGS, MAX_MONEY, agentBudgets, money, sanitize } from './settings';
import { readStored, type KeyValueStore } from './storage';
import type { Session } from './types';
import { compareVersions, parseVersion, readRelease } from './update';

const usage = () => ({ input: 0, output: 0, cacheRead: 0, cacheWrite5m: 0, cacheWrite1h: 0 });
const session = (id: string, patch: Partial<Session> = {}): Session => ({
  agent: 'claude', key: `claude:${id}`, pid: 100, sessionId: id, name: id, title: null, cwd: `/home/u/${id}`, branch: null, status: 'idle', statusInferred: false, statusSince: null,
  startedAt: 0, version: '2.1.0', kind: 'interactive', entrypoint: 'cli', model: 'claude-opus-5-5', usage: usage(), cost: null,
  costPartial: false, contextTokens: null, contextWindow: 200_000, lastActivity: null, prompts: 0, tools: 0, toolErrors: 0, errorStreak: 0, subagents: 0, subagentUsage: usage(), subagentCost: null, subagentCostPartial: false,
  permissionMode: null, effort: null, awaySummary: null, lastPrompt: null, transcript: true, resumeCommand: `claude --resume ${id}`, attention: null, quietSince: null, runningTool: null, ...patch,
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
    const kept = sanitize({ density: 'compact', fontScale: 1.25, accent: 'cyan', reduceMotion: true, minBusySec: 120, errorStreak: 5, costThreshold: '12.5', quietHours: true, quietFrom: '23:30', quietTo: '06:15', chime: true, budgetDaily: 50, budgetMonthly: 900.004, budgetWarnPercent: 90 });
    expect(kept).toEqual({ ...DEFAULT_SETTINGS, density: 'compact', fontScale: 1.25, accent: 'cyan', reduceMotion: true, minBusySec: 120, errorStreak: 5, costThreshold: 12.5, quietHours: true, quietFrom: '23:30', quietTo: '06:15', chime: true, budgetDaily: 50, budgetMonthly: 900, budgetWarnPercent: 90 });
    const replaced = sanitize({ density: 'tiny', fontScale: 3, accent: 'amber', minBusySec: 7, errorStreak: 1, costThreshold: 0, quietFrom: '24:00', quietTo: '8:00', budgetDaily: -5, budgetWarnPercent: 10, language: 'xx' });
    expect(replaced).toEqual(DEFAULT_SETTINGS);
  });

});

describe('notification settings for Rust', () => {
  it('keeps the budgets of single agents that have an amount', () => {
    expect(agentBudgets({ codex: { daily: '5', monthly: 100.004 }, qwen: { daily: 0, monthly: 0 }, 'Bad Id': { daily: 1 }, gemini: 'x' })).toEqual({ codex: { daily: 5, monthly: 100 } });
    expect(agentBudgets(null)).toEqual({});
    expect(agentBudgets([1])).toEqual({});
    expect(agentBudgets({ codex: { daily: -1, monthly: 3 } })).toEqual({ codex: { daily: 0, monthly: 3 } });
    expect(sanitize({ agentBudgets: { codex: { monthly: 20 } } }).agentBudgets).toEqual({ codex: { daily: 0, monthly: 20 } });
  });

  it('hands over exactly what Rust decides with', () => {
    const prefs = notifyPrefs({ ...DEFAULT_SETTINGS, notifyErrors: true, agentBudgets: { codex: { daily: 1, monthly: 0 } } });
    expect(Object.keys(prefs).sort()).toEqual(
      ['agentBudgets', 'budgetDaily', 'budgetMonthly', 'budgetWarnPercent', 'costThreshold', 'errorStreak', 'minBusySec', 'notifyBudget', 'notifyCost', 'notifyErrors', 'notifyFinished', 'notifyLimit', 'notifyQuiet', 'notifyWaiting', 'quietFrom', 'quietHours', 'quietMinutes', 'quietTo'],
    );
    expect(prefs.notifyErrors).toBe(true);
    expect(prefs.agentBudgets).toEqual({ codex: { daily: 1, monthly: 0 } });
  });

  it('writes the budget tooltip from what Rust measured', () => {
    const line = { agent: null, period: 'today' as const, key: '2026-12-24', spent: 8, limit: 10, ratio: 0.8, level: 'warn' as const, text: "Today's est. $8.00 of $10.00 budget (80%)" };
    expect(budgetTitle(null)).toBeUndefined();
    expect(budgetTitle({ lines: [], level: null, limits: [] })).toBeUndefined();
    expect(budgetTitle({ lines: [line, { ...line, agent: 'codex', text: 'Codex CLI: x' }], level: 'warn', limits: [] })).toBe("Today's est. $8.00 of $10.00 budget (80%) · Codex CLI: x. Estimate at API prices.");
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
