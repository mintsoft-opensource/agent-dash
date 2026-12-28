import { describe, expect, it } from 'vitest';
import { diffSessions } from './events';
import { worstLimit, type LimitLine } from './notify';
import { arrange, headline, needsYou, nextNeedingYou, pickSession, quietText, sessionLabel, sessionLamp, summarize } from './sessions';
import { sanitize } from './settings';
import { dayTime } from './format';
import type { Session } from './types';

const usage = () => ({ input: 0, output: 0, cacheRead: 0, cacheWrite5m: 0, cacheWrite1h: 0 });
const session = (id: string, patch: Partial<Session> = {}): Session => ({
  agent: 'claude', key: `claude:${id}`, pid: 100, sessionId: id, name: id, title: null, cwd: `/home/u/${id}`, branch: null, status: 'idle', statusInferred: false, statusSince: null,
  startedAt: 0, version: null, kind: null, entrypoint: null, model: null, usage: usage(), cost: null,
  costPartial: false, contextTokens: null, contextWindow: 200_000, lastActivity: null, prompts: 0, tools: 0, toolErrors: 0, errorStreak: 0, subagents: 0, subagentUsage: usage(), subagentCost: null, subagentCostPartial: false,
  permissionMode: null, effort: null, awaySummary: null, lastPrompt: null, transcript: true, resumeCommand: null, attention: null, quietSince: null, runningTool: null, ...patch,
});
const waiting = (id: string, patch: Partial<Session> = {}) => session(id, { status: 'waiting', attention: 'input', ...patch });
const quiet = (id: string, patch: Partial<Session> = {}) => session(id, { status: 'busy', attention: 'quiet', quietSince: 1000, statusInferred: true, ...patch });
const busy = (id: string, patch: Partial<Session> = {}) => session(id, { status: 'busy', ...patch });

describe('sessions that need you', () => {
  it('are the waiting and the quiet ones', () => {
    expect([waiting('a'), quiet('b'), busy('c'), session('d')].map(needsYou)).toEqual([true, true, false, false]);
  });

  it('come first by status, input before quiet', () => {
    const list = [session('idle'), busy('busy'), quiet('quiet'), waiting('wait')];
    expect(arrange(list, '', 'status', false).map((item) => item.name)).toEqual(['wait', 'quiet', 'busy', 'idle']);
    expect(arrange(list, '', 'status', false, true).map((item) => item.name)).toEqual(['wait', 'quiet']);
    expect(arrange(list, 'qui', 'status', false, true).map((item) => item.name)).toEqual(['quiet']);
  });

  it('are picked first, a waiting one before a quiet one', () => {
    expect(pickSession([busy('a', { lastActivity: 9 }), quiet('b'), waiting('c')])).toBe('claude:c');
    expect(pickSession([busy('a', { lastActivity: 9 }), quiet('b')])).toBe('claude:b');
  });

  it('are stepped through in display order and around the end', () => {
    const list = [waiting('a'), busy('b'), quiet('c')];
    expect(nextNeedingYou(list, 'claude:a')).toBe('claude:c');
    expect(nextNeedingYou(list, 'claude:b')).toBe('claude:c');
    expect(nextNeedingYou(list, 'claude:c')).toBe('claude:a');
    expect(nextNeedingYou(list, null)).toBe('claude:a');
    expect(nextNeedingYou(list, 'claude:gone')).toBe('claude:a');
    expect(nextNeedingYou([busy('b')], 'claude:b')).toBeNull();
    expect(nextNeedingYou([waiting('a')], 'claude:a')).toBe('claude:a');
  });

  it('are counted apart from the working ones', () => {
    const summary = summarize([waiting('a'), quiet('b'), busy('c'), busy('d'), session('e')]);
    expect([summary.waiting, summary.quiet, summary.busy, summary.idle]).toEqual([1, 1, 2, 1]);
    expect(headline(summary)).toEqual({ text: '1 needs input · 1 quiet · 2 working', tone: 'waiting' });
    expect(headline(summarize([quiet('b')]))).toEqual({ text: '1 quiet', tone: 'waiting' });
    expect(headline(summarize([busy('b'), session('c')]))).toEqual({ text: '1 working · 1 idle', tone: 'busy' });
    expect(headline(summarize([]))).toEqual({ text: 'No sessions', tone: 'none' });
  });
});

describe('a quiet session', () => {
  it('has a hollow amber lamp and says since when', () => {
    expect(sessionLamp(quiet('a', { statusInferred: false }))).toEqual({ tone: 'waiting', hollow: true });
    expect(sessionLamp(busy('a'))).toEqual({ tone: 'busy', hollow: false });
    expect(sessionLabel(quiet('a'))).toEqual({ text: 'quiet', since: 1000 });
    expect(sessionLabel(waiting('a', { statusSince: 5 }))).toEqual({ text: 'needs input', since: 5 });
  });

  it('is explained by what its CLI records', () => {
    const at = 1000 + 6 * 60_000;
    expect(quietText(quiet('a', { runningTool: 'Bash' }), at)).toBe('No activity for 6m 0s. Bash has no result yet: it may be waiting for your approval in the terminal.');
    expect(quietText(quiet('a'), at)).toBe('No activity for 6m 0s. It may be waiting for you in the terminal.');
    expect(quietText(quiet('a', { statusInferred: false, runningTool: 'Bash' }), at)).toBe('No activity for 6m 0s while Bash is running.');
    expect(quietText(quiet('a', { statusInferred: false }), at)).toBe('No activity for 6m 0s.');
    expect(quietText(busy('a'), at)).toBeNull();
  });

  it('is logged when it goes quiet', () => {
    expect(diffSessions([busy('a')], [quiet('a')], 7)).toEqual([{ at: 7, id: 'claude:a', level: 'warn', message: 'a went quiet while working' }]);
    expect(diffSessions([quiet('a')], [quiet('a')], 7)).toEqual([]);
  });
});

describe('plan limits', () => {
  const line = (patch: Partial<LimitLine>): LimitLine => ({
    agent: 'codex', id: 'codex', slot: 'primary', window: 'weekly', windowMinutes: 10_080, usedPercent: 10, resetsAt: null, reportedAt: 0, level: 'ok', label: 'Codex CLI weekly limit', text: '', ...patch,
  });
  it('shows the one closest to its end', () => {
    expect(worstLimit([line({}), line({ usedPercent: 60, window: '5-hour' }), line({ usedPercent: null })])?.window).toBe('5-hour');
    expect(worstLimit([line({ usedPercent: 98 }), line({ usedPercent: 20, level: 'crit', window: '5-hour' })])?.window).toBe('5-hour');
    expect(worstLimit([line({ usedPercent: null })])).toBeNull();
    expect(worstLimit([])).toBeNull();
  });

  it('names the day and time it starts over', () => {
    expect(dayTime(new Date(2026, 11, 29, 9, 5).getTime())).toBe('Tue 09:05');
  });
});

it('keeps the settings of quiet sessions and limits', () => {
  expect(sanitize({})).toMatchObject({ notifyQuiet: true, notifyLimit: true, quietMinutes: 5 });
  expect(sanitize({ quietMinutes: 10, notifyQuiet: false })).toMatchObject({ quietMinutes: 10, notifyQuiet: false });
  expect(sanitize({ quietMinutes: 7 }).quietMinutes).toBe(5);
});
