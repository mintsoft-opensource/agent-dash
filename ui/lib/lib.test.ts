import { describe, expect, it } from 'vitest';
import { diffSessions } from './events';
import { counts, filterExtensions, scopeLabel, uninstallHint } from './extensions';
import { clockTime, duration, resumeCommand, shortModel, shortPath, since, tokens, totalTokens, usd } from './format';
import { trackSessions } from './history';
import { shortcutKey } from './keys';
import { arrange, matches, statusLabel, statusTone, summarize } from './sessions';
import { DEFAULT_SETTINGS, sanitize } from './settings';
import type { Extension, Session } from './types';

const usage = (output = 0) => ({ input: 0, output, cacheRead: 0, cacheWrite5m: 0, cacheWrite1h: 0 });

const session = (id: string, patch: Partial<Session> = {}): Session => ({
  pid: 100, sessionId: id, name: id, title: null, cwd: `/home/u/${id}`, branch: null, status: 'idle', statusSince: null,
  startedAt: 0, version: '2.1.0', kind: 'interactive', entrypoint: 'cli', model: 'claude-opus-5-5', usage: usage(), cost: null,
  costPartial: false, lastActivity: null, prompts: 0, tools: 0, subagents: 0, transcript: true, ...patch,
});

const ext = (name: string, patch: Partial<Extension> = {}): Extension => ({
  id: `/c/${name}`, kind: 'skill', name, description: null, scope: 'user', owner: 'user', path: `/c/${name}`, linkTarget: null, removable: true, ...patch,
});

describe('format', () => {
  it('formats durations, tokens and money', () => {
    expect(duration(42)).toBe('42s');
    expect(duration(3725)).toBe('1h 2m');
    expect(since(1_000, 91_000)).toBe('1m 30s');
    expect(since(null, 91_000)).toBe('—');
    expect(tokens(0)).toBe('0');
    expect(tokens(950)).toBe('950');
    expect(tokens(1_500)).toBe('1.5K');
    expect(tokens(250_000)).toBe('250K');
    expect(tokens(3_210_000)).toBe('3.21M');
    expect(usd(null)).toBe('—');
    expect(usd(0.01234)).toBe('$0.012');
    expect(usd(12.345, true)).toBe('≥$12.35');
    expect(totalTokens({ input: 1, output: 2, cacheRead: 3, cacheWrite5m: 4, cacheWrite1h: 5 })).toBe(15);
  });

  it('shortens models, paths and builds the resume command', () => {
    expect(shortModel('claude-haiku-4-5-20251001')).toBe('haiku-4-5');
    expect(shortModel(null)).toBe('—');
    expect(shortPath('/Users/me/code/app')).toBe('~/code/app');
    expect(shortPath('/home/me/app')).toBe('~/app');
    expect(shortPath('C:\\Users\\me\\app')).toBe('~\\app');
    expect(shortPath('D:\\work')).toBe('D:\\work');
    expect(resumeCommand('abc')).toBe('claude --resume abc');
    expect(clockTime(null)).toBe('—');
  });
});

describe('sessions', () => {
  it('classifies status', () => {
    expect(statusTone('busy')).toBe('busy');
    expect(statusTone('idle')).toBe('idle');
    expect(statusTone('waiting')).toBe('waiting');
    expect(statusTone('compacting')).toBe('other');
    expect(statusLabel('waiting')).toBe('needs input');
    expect(statusLabel('busy')).toBe('working');
  });

  it('summarizes counts, tokens and cost', () => {
    const summary = summarize([
      session('a', { status: 'busy', usage: usage(10), cost: 1 }),
      session('b', { usage: usage(5), cost: 0.5, costPartial: true }),
      session('c', { usage: usage(1), cost: null }),
    ]);
    expect(summary).toEqual({ total: 3, waiting: 0, busy: 1, idle: 2, tokens: 16, cost: 1.5, costPartial: true });
    expect(summarize([]).cost).toBeNull();
  });

  it('filters and sorts', () => {
    const list = [session('beta', { startedAt: 2, status: 'busy' }), session('alpha', { startedAt: 3, branch: 'feat/login' }), session('gamma', { startedAt: 1 })];
    expect(matches(list[1], 'LOGIN')).toBe(true);
    expect(matches(list[0], '')).toBe(true);
    expect(arrange(list, '', 'name', false).map((s) => s.name)).toEqual(['alpha', 'beta', 'gamma']);
    expect(arrange(list, '', 'started', true).map((s) => s.name)).toEqual(['alpha', 'beta', 'gamma']);
    expect(arrange(list, '', 'status', false)[0].name).toBe('beta');
    expect(arrange(list, 'gam', 'name', false).map((s) => s.name)).toEqual(['gamma']);
  });
});

describe('events', () => {
  it('reports starts, finished turns and exits', () => {
    const before = [session('a', { status: 'busy' }), session('b'), session('c'), session('e', { status: 'busy' })];
    const after = [session('a', { status: 'idle' }), session('b', { status: 'busy' }), session('d'), session('e', { status: 'waiting' })];
    const events = diffSessions(before, after, 5).map((event) => `${event.level}:${event.message}`);
    expect(events).toEqual(['ok:a finished a turn', 'info:b is working', 'info:d started (pid 100)', 'warn:e needs your input', 'info:c exited']);
    expect(diffSessions(null, after, 5)).toEqual([]);
  });
});

describe('history', () => {
  it('tracks token deltas per session', () => {
    let trends = trackSessions(new Map(), [session('a', { usage: usage(100) })]);
    expect(trends.get('a')?.deltas).toEqual([]);
    trends = trackSessions(trends, [session('a', { usage: usage(160) })]);
    trends = trackSessions(trends, [session('a', { usage: usage(160) }), session('b')]);
    expect(trends.get('a')?.deltas).toEqual([60, 0]);
    expect(trends.has('b')).toBe(true);
    expect(trackSessions(trends, []).size).toBe(0);
  });
});

describe('extensions', () => {
  it('filters by text, kind and scope', () => {
    const items = [ext('pdf', { description: 'PDF forms' }), ext('reviewer', { kind: 'agent', scope: 'project', owner: 'app' }), ext('figma', { scope: 'plugin', owner: 'figma@official', removable: false })];
    expect(filterExtensions(items, 'forms', 'all', 'all').map((item) => item.name)).toEqual(['pdf']);
    expect(filterExtensions(items, '', 'agent', 'all').map((item) => item.name)).toEqual(['reviewer']);
    expect(filterExtensions(items, '', 'all', 'plugin').map((item) => item.name)).toEqual(['figma']);
    expect(filterExtensions(items, 'official', 'all', 'all').map((item) => item.name)).toEqual(['figma']);
    expect(counts(items)).toEqual({ skill: 2, agent: 1 });
  });

  it('labels scopes and plugin hints', () => {
    expect(scopeLabel({ scope: 'user', owner: 'user' })).toBe('user');
    expect(scopeLabel({ scope: 'project', owner: 'app' })).toBe('project · app');
    expect(scopeLabel({ scope: 'plugin', owner: 'figma@official' })).toBe('plugin · figma');
    expect(uninstallHint('figma@official')).toBe('claude plugin uninstall figma@official');
  });
});

describe('settings and keys', () => {
  it('sanitizes stored settings', () => {
    expect(sanitize(null)).toEqual(DEFAULT_SETTINGS);
    expect(sanitize({ intervalMs: 5000, theme: 'matrix', appearance: 'nope', scanlines: false })).toEqual({ ...DEFAULT_SETTINGS, intervalMs: 5000, theme: 'matrix', scanlines: false });
  });

  it('reads physical keys', () => {
    expect(shortcutKey({ key: 'ㅊ', code: 'KeyC' })).toBe('c');
    expect(shortcutKey({ key: '/', code: 'Slash' })).toBe('/');
    expect(shortcutKey({ key: '1', code: 'Digit1' })).toBe('1');
  });
});
