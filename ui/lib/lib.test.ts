import { describe, expect, it } from 'vitest';
import { modeLabel, recap, subagentName, subagentTotals } from './detail';
import { diffSessions } from './events';
import { counts, filterExtensions, scopeLabel, uninstallHint } from './extensions';
import { clockTime, duration, resumeCommand, shortModel, shortPath, since, tokens, totalTokens, usd } from './format';
import { trackSessions } from './history';
import { shortcutKey } from './keys';
import { enabledNotices, watchSessions } from './notify';
import { arrange, contextGauge, contextTitle, errorWarning, matches, statusLabel, statusTone, summarize } from './sessions';
import { DEFAULT_SETTINGS, sanitize } from './settings';
import { groupTurns, matchesChips, splitMiddle, turnSummary, type Chip } from './timeline';
import type { Extension, Session, Subagent, TimelineEvent } from './types';

const usage = (output = 0) => ({ input: 0, output, cacheRead: 0, cacheWrite5m: 0, cacheWrite1h: 0 });

const session = (id: string, patch: Partial<Session> = {}): Session => ({
  pid: 100, sessionId: id, name: id, title: null, cwd: `/home/u/${id}`, branch: null, status: 'idle', statusSince: null,
  startedAt: 0, version: '2.1.0', kind: 'interactive', entrypoint: 'cli', model: 'claude-opus-5-5', usage: usage(), cost: null,
  costPartial: false, contextTokens: null, contextWindow: 200_000, lastActivity: null, prompts: 0, tools: 0, toolErrors: 0, errorStreak: 0, subagents: 0, subagentUsage: usage(), subagentCost: null, subagentCostPartial: false,
  permissionMode: null, effort: null, awaySummary: null, lastPrompt: null, transcript: true, ...patch,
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

  it('gauges the context window with amber from 70% and red from 90%', () => {
    expect(contextGauge(session('a'))).toBeNull();
    expect(contextGauge(session('a', { contextTokens: 50_000 }))).toEqual({ tokens: 50_000, window: 200_000, percent: 25, level: 'ok' });
    expect(contextGauge(session('a', { contextTokens: 140_000 }))?.level).toBe('warn');
    expect(contextGauge(session('a', { contextTokens: 139_999 }))?.level).toBe('ok');
    expect(contextGauge(session('a', { contextTokens: 180_000 }))?.level).toBe('crit');
    expect(contextGauge(session('a', { contextTokens: 950_000, contextWindow: 1_000_000 }))?.percent).toBe(95);
    expect(contextGauge(session('a', { contextTokens: 400_000 }))?.percent).toBe(100);
    expect(contextTitle(contextGauge(session('a', { contextTokens: 158_000 }))!)).toBe('Context window estimate: 158K of 200K tokens (79%)');
    const byContext = arrange([session('low', { contextTokens: 10 }), session('none'), session('high', { contextTokens: 150_000 })], '', 'context', false);
    expect(byContext.map((s) => s.name)).toEqual(['high', 'low', 'none']);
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

describe('session detail', () => {
  const sub = (id: string, patch: Partial<Subagent> = {}): Subagent => ({
    id, agentType: null, description: null, model: null, usage: usage(), cost: null, costPartial: false, state: 'finished', lastActivity: null, ...patch,
  });

  it('prefers the away summary over the last prompt', () => {
    expect(recap(session('a'))).toBeNull();
    expect(recap(session('a', { lastPrompt: 'fix it' }))).toEqual({ label: 'LAST PROMPT', text: 'fix it' });
    expect(recap(session('a', { lastPrompt: 'fix it', awaySummary: 'You were fixing the login bug.' }))).toEqual({ label: 'RECAP', text: 'You were fixing the login bug.' });
  });

  it('labels permission modes, known or not', () => {
    expect(modeLabel('bypassPermissions')).toBe('bypass permissions');
    expect(modeLabel('acceptEdits')).toBe('accept edits');
    expect(modeLabel('default')).toBe('default');
    expect(modeLabel('some_future-mode')).toBe('some future mode');
    expect(modeLabel(null)).toBeNull();
    expect(modeLabel(' ')).toBeNull();
  });

  it('names a subagent by its type, or by its id without meta.json', () => {
    expect(subagentName(sub('agent-a1', { agentType: 'Explore' }))).toBe('Explore');
    expect(subagentName(sub('agent-a1'))).toBe('agent-a1');
    expect(subagentName(sub('agent-a1', { agentType: ' ' }))).toBe('agent-a1');
  });

  it('adds subagent rows up to the session total', () => {
    const rows = [
      sub('a', { usage: { input: 1, output: 20, cacheRead: 300, cacheWrite5m: 4, cacheWrite1h: 5 }, cost: 0.5, state: 'running' }),
      sub('b', { usage: usage(7), cost: 0.25 }),
      sub('c', { usage: usage(3), cost: null }),
    ];
    const totals = subagentTotals(rows);
    expect(totals.usage).toEqual({ input: 1, output: 30, cacheRead: 300, cacheWrite5m: 4, cacheWrite1h: 5 });
    expect(totals).toMatchObject({ tokens: 340, cost: 0.75, costPartial: true, running: 1 });
    expect(subagentTotals([])).toMatchObject({ tokens: 0, cost: null, costPartial: false, running: 0 });
  });
});

describe('timeline', () => {
  const event = (kind: TimelineEvent['kind'], turn: number, at: number | null, patch: Partial<TimelineEvent> = {}): TimelineEvent => ({
    at, kind, text: kind, turn, error: false, durationMs: null, ...patch,
  });
  const events = [
    event('tool', 0, 500),
    event('prompt', 1, 1_000, { text: 'build it' }),
    event('tool', 1, 2_000),
    event('tool', 1, 3_000, { error: true }),
    event('reply', 1, 4_000),
    event('done', 1, 191_000, { durationMs: 190_000 }),
    event('prompt', 2, 200_000, { text: 'again' }),
    event('tool', 2, 212_000),
  ];

  it('groups events into turns with tool, error and duration totals', () => {
    const turns = groupTurns(events);
    expect(turns.map((turn) => [turn.index, turn.prompt?.text ?? null, turn.events.length, turn.tools, turn.errors, turn.durationMs])).toEqual([
      [0, null, 1, 1, 0, null],
      [1, 'build it', 3, 2, 1, 190_000],
      [2, 'again', 1, 1, 0, 12_000],
    ]);
    expect(turns[1].startedAt).toBe(1_000);
    expect(groupTurns([])).toEqual([]);
  });

  it('summarizes a turn in one line', () => {
    expect(turnSummary({ tools: 12, errors: 2, durationMs: 190_000 })).toBe('12 tools · 2 errors · 3m 10s');
    expect(turnSummary({ tools: 1, errors: 1, durationMs: null })).toBe('1 tool · 1 error');
    expect(turnSummary({ tools: 0, errors: 0, durationMs: 4_000 })).toBe('no tools · 4s');
  });

  it('filters by chips, where none selected shows everything', () => {
    const chips = (...list: Chip[]) => new Set(list);
    expect(events.filter((item) => matchesChips(item, chips())).length).toBe(events.length);
    expect(events.filter((item) => matchesChips(item, chips('you'))).map((item) => item.text)).toEqual(['build it', 'again']);
    expect(events.filter((item) => matchesChips(item, chips('err'))).length).toBe(1);
    expect(events.filter((item) => matchesChips(item, chips('ai', 'err'))).map((item) => item.kind)).toEqual(['tool', 'reply']);
    expect(events.filter((item) => matchesChips(item, chips('tool'))).length).toBe(4);
  });

  it('keeps the end of a long path when the middle is cut', () => {
    expect(splitMiddle('Read · C:\\Users\\me\\AppData\\Local\\Temp\\claude\\scratchpad\\agent-gui.png')).toEqual(['Read · C:\\Users\\me\\AppData\\Local\\Temp\\claude', '\\scratchpad\\agent-gui.png']);
    expect(splitMiddle('Read · /home/me/projects/agent-gui/crates/core/src/a-long-file-name-for-a-module.rs')).toEqual(['Read · /home/me/projects/agent-gui/crates/core/src', '/a-long-file-name-for-a-module.rs']);
    expect(splitMiddle('Bash · short one')).toEqual(['Bash · short one', '']);
    expect(splitMiddle('Bash · a long description without any path separator in the text at all')).toEqual(['Bash · a long description without any path separator in the text at all', '']);
    const [head, tail] = splitMiddle('Edit · /a/b/' + 'x'.repeat(80));
    expect([head, tail]).toEqual(['Edit · /a/b/' + 'x'.repeat(80), '']);
  });

  it('warns after three failed tool results in a row', () => {
    expect(errorWarning(session('a', { errorStreak: 2 }))).toBeNull();
    expect(errorWarning(session('a', { errorStreak: 3 }))).toBe('The last 3 tool results failed');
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

describe('notifications', () => {
  const at = 1_000_000;

  it('stays quiet on the first snapshot', () => {
    const first = watchSessions(null, [session('a', { status: 'waiting' }), session('b', { status: 'busy', statusSince: at - 90_000 })], at);
    expect(first.notices).toEqual([]);
    expect(first.watches.get('b')).toEqual({ tone: 'busy', busySince: at - 90_000 });
  });

  it('notifies once when a session starts waiting', () => {
    const first = watchSessions(null, [session('a', { status: 'busy', title: 'Fix login' })], at);
    const second = watchSessions(first.watches, [session('a', { status: 'waiting', title: 'Fix login' })], at + 2000);
    expect(second.notices).toEqual([{ kind: 'waiting', sessionId: 'a', title: 'a needs your input', body: 'Fix login' }]);
    const third = watchSessions(second.watches, [session('a', { status: 'waiting', title: 'Fix login' })], at + 4000);
    expect(third.notices).toEqual([]);
  });

  it('notifies a finished turn only after 30 seconds of work', () => {
    const start = watchSessions(null, [session('long'), session('short')], at);
    const working = watchSessions(start.watches, [session('long', { status: 'busy' }), session('short', { status: 'busy' })], at + 1000);
    const paused = watchSessions(working.watches, [session('long', { status: 'waiting' }), session('short', { status: 'idle' })], at + 11_000);
    expect(paused.notices.map((notice) => notice.kind)).toEqual(['waiting']);
    const resumed = watchSessions(paused.watches, [session('long', { status: 'busy' }), session('short')], at + 20_000);
    const done = watchSessions(resumed.watches, [session('long', { status: 'idle' }), session('short')], at + 66_000);
    expect(done.notices).toEqual([{ kind: 'finished', sessionId: 'long', title: 'long finished', body: '~/long · worked 1m 5s' }]);
    expect(done.watches.get('long')).toEqual({ tone: 'idle', busySince: null });
  });

  it('treats a session that appears later like any other transition', () => {
    const first = watchSessions(null, [], at);
    const second = watchSessions(first.watches, [session('new', { status: 'waiting' })], at + 2000);
    expect(second.notices.map((notice) => notice.sessionId)).toEqual(['new']);
  });

  it('honours the per-kind toggles', () => {
    const notices = [
      { kind: 'waiting' as const, sessionId: 'a', title: '', body: '' },
      { kind: 'finished' as const, sessionId: 'b', title: '', body: '' },
    ];
    expect(enabledNotices(notices, { notifyWaiting: true, notifyFinished: false }).map((notice) => notice.sessionId)).toEqual(['a']);
    expect(enabledNotices(notices, { notifyWaiting: false, notifyFinished: true }).map((notice) => notice.sessionId)).toEqual(['b']);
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
    expect(sanitize({ notifyWaiting: false, notifyFinished: 'yes' })).toEqual({ ...DEFAULT_SETTINGS, notifyWaiting: false });
  });

  it('reads physical keys', () => {
    expect(shortcutKey({ key: 'ㅊ', code: 'KeyC' })).toBe('c');
    expect(shortcutKey({ key: '/', code: 'Slash' })).toBe('/');
    expect(shortcutKey({ key: '1', code: 'Digit1' })).toBe('1');
  });
});
