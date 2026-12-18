import { describe, expect, it } from 'vitest';
import { cacheHitRatio, countNames, cumulative, modeLabel, percentOf, recap, shareOfToday, subagentName, subagentTotals, tokenKinds, tokenRows, turnView } from './detail';
import { diffSessions } from './events';
import { counts, filterExtensions, scopeLabel, uninstallHint } from './extensions';
import { clockTime, duration, priceCell, priceModel, resumeTitle, sentence, shortModel, shortPath, since, tokens, totalTokens, usd } from './format';
import { shortcutKey } from './keys';
import { DEFAULT_LAYOUT, LIST_DEFAULT, LIST_MAX, LIST_MIN, clampListWidth, sanitizeLayout, stepDetailTab, toggleCollapsed } from './layout';
import { enabledNotices, watchSessions } from './notify';
import { filterCommands, step } from './palette';
import { activeAgent, agentChips, arrange, byAgent, contextGauge, contextTitle, errorWarning, matches, pickSession, statusLabel, statusTone, summarize } from './sessions';
import { DEFAULT_SETTINGS, SETTINGS_REVISION, migrate, sanitize } from './settings';
import { TAPE_WINDOW_MS, tapeSegments, tapeSummary, trackTapes, type Tapes } from './tape';
import { groupTurns, matchesChips, splitMiddle, turnSummary, type Chip } from './timeline';
import type { Extension, Session, Subagent, TimelineEvent } from './types';

const usage = (output = 0) => ({ input: 0, output, cacheRead: 0, cacheWrite5m: 0, cacheWrite1h: 0 });

const session = (id: string, patch: Partial<Session> = {}): Session => ({
  agent: 'claude', key: `claude:${id}`, pid: 100, sessionId: id, name: id, title: null, cwd: `/home/u/${id}`, branch: null, status: 'idle', statusInferred: false, statusSince: null,
  startedAt: 0, version: '2.1.0', kind: 'interactive', entrypoint: 'cli', model: 'claude-opus-5-5', usage: usage(), cost: null,
  costPartial: false, contextTokens: null, contextWindow: 200_000, lastActivity: null, prompts: 0, tools: 0, toolErrors: 0, errorStreak: 0, subagents: 0, subagentUsage: usage(), subagentCost: null, subagentCostPartial: false,
  permissionMode: null, effort: null, awaySummary: null, lastPrompt: null, transcript: true, resumeCommand: `claude --resume ${id}`, ...patch,
});

const ext = (name: string, patch: Partial<Extension> = {}): Extension => ({
  id: `/c/${name}`, agent: 'claude', usedBy: ['claude'], kind: 'skill', name, description: null, scope: 'user', owner: 'user', path: `/c/${name}`, linkTarget: null, removable: true, ...patch,
});

describe('format', () => {
  it('formats durations, tokens and money', () => {
    expect(duration(42)).toBe('42s');
    expect(duration(3725)).toBe('1h 2m');
    expect(since(1_000, 91_000)).toBe('1m 30s');
    expect(since(null, 91_000)).toBe('—');
    expect(sentence('needs input')).toBe('Needs input');
    expect(sentence('')).toBe('');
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

  it('shortens models and paths', () => {
    expect(shortModel('claude-haiku-4-5-20251001')).toBe('haiku-4-5');
    expect(shortModel(null)).toBe('—');
    expect(shortModel('gpt-6-astra')).toBe('gpt-6-astra');
    expect(shortModel('gpt-6-astra[long]')).toBe('gpt-6-astra · long');
    expect(shortModel('claude-sonnet-5-5-20260101[long]')).toBe('sonnet-5-5 · long');
    expect(shortPath('/Users/me/code/app')).toBe('~/code/app');
    expect(shortPath('/home/me/app')).toBe('~/app');
    expect(shortPath('C:\\Users\\me\\app')).toBe('~\\app');
    expect(shortPath('D:\\work')).toBe('D:\\work');
    expect(clockTime(null)).toBe('—');
  });

  it('labels price lines and missing prices', () => {
    expect(priceModel({ model: 'claude-opus-5-5', longAbove: null })).toBe('opus-5-5');
    expect(priceModel({ model: 'gpt-6-astra[long]', longAbove: 272_000 })).toBe('gpt-6-astra · over 272K input');
    expect(priceCell(null)).toBe('—');
    expect(priceCell(3.75)).toBe('3.75');
    expect(resumeTitle('Claude Code', 'claude --resume abc')).toBe('Copy `claude --resume abc`');
    expect(resumeTitle('Codex CLI', null)).toBe('Codex CLI has no resume command');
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
    expect(recap(session('a', { lastPrompt: 'fix it' }))).toEqual({ label: 'Last prompt', text: 'fix it' });
    expect(recap(session('a', { lastPrompt: 'fix it', awaySummary: 'You were fixing the login bug.' }))).toEqual({ label: 'Recap', text: 'You were fixing the login bug.' });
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
    expect(splitMiddle('Read · C:\\Users\\me\\AppData\\Local\\Temp\\claude\\scratchpad\\agent-dash.png')).toEqual(['Read · C:\\Users\\me\\AppData\\Local\\Temp\\claude', '\\scratchpad\\agent-dash.png']);
    expect(splitMiddle('Read · /home/me/projects/agent-dash/crates/core/src/a-long-file-name-for-a-module.rs')).toEqual(['Read · /home/me/projects/agent-dash/crates/core/src', '/a-long-file-name-for-a-module.rs']);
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

describe('session stats', () => {
  const stats = { usage: { input: 100, output: 300, cacheRead: 9_000, cacheWrite5m: 400, cacheWrite1h: 200 }, cost: { input: 1, output: 3, cacheRead: 2, cacheWrite: 4 } };

  it('splits tokens and estimated cost by kind', () => {
    const rows = tokenRows(stats);
    expect(rows.map((row) => [row.key, row.tokens, row.cost])).toEqual([['input', 100, 1], ['output', 300, 3], ['cacheRead', 9_000, 2], ['cacheWrite', 600, 4]]);
    expect(rows.map((row) => Math.round(row.share))).toEqual([1, 3, 90, 6]);
    expect(rows.map((row) => row.costShare)).toEqual([10, 30, 20, 40]);
    expect(tokenRows({ usage: usage(), cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 } }).every((row) => row.share === 0 && row.costShare === 0)).toBe(true);
  });

  it('measures the cache hit ratio over prompt tokens', () => {
    expect(cacheHitRatio(stats.usage)).toBeCloseTo(9_000 / 9_700);
    expect(cacheHitRatio(usage(500))).toBeNull();
    expect(cumulative([1, 0, 2.5])).toEqual([1, 1, 3.5]);
    expect([percentOf(1, 4), percentOf(9, 4), percentOf(1, 0)]).toEqual([25, 100, 0]);
  });

  it('splits the tokens into the five reported kinds', () => {
    const kinds = tokenKinds(stats.usage);
    expect(kinds.map((kind) => [kind.key, kind.tokens])).toEqual([['input', 100], ['output', 300], ['cacheRead', 9_000], ['cacheWrite5m', 400], ['cacheWrite1h', 200]]);
    expect(kinds.map((kind) => Math.round(kind.share))).toEqual([1, 3, 90, 4, 2]);
    expect(tokenKinds(usage()).every((kind) => kind.share === 0)).toBe(true);
  });

  it('reads what the latest turn is doing', () => {
    const turn = { number: 3, startedAt: 1_000, durationMs: null, running: ['Bash', 'Agent', 'Agent'] };
    expect(turnView('busy', turn, 61_000)).toEqual({ state: 'running', elapsedMs: 60_000, running: ['Bash', 'Agent', 'Agent'] });
    expect(turnView('waiting', { ...turn, startedAt: null }, 61_000)).toEqual({ state: 'running', elapsedMs: null, running: turn.running });
    expect(turnView('busy', { ...turn, durationMs: 42_000 }, 61_000)).toEqual({ state: 'finished', elapsedMs: 42_000, running: [] });
    expect(turnView('idle', turn, 61_000)).toEqual({ state: 'stopped', elapsedMs: null, running: [] });
    expect(turnView('busy', { number: 0, startedAt: null, durationMs: null, running: [] }, 61_000).state).toBe('none');
    expect(countNames(turn.running)).toBe('Bash, Agent ×2');
    expect(countNames([])).toBe('');
  });

  it("gives the session's share of today's estimate", () => {
    expect(shareOfToday(5, 20)).toBe(25);
    expect(shareOfToday(30, 20)).toBe(100);
    expect([shareOfToday(5, 0), shareOfToday(5, null), shareOfToday(5, undefined)]).toEqual([null, null, null]);
  });

  it('filters by agent with one chip per found and enabled provider', () => {
    const provider = (id: string, sessions: number, found = true, enabled = true) => ({ id, found, enabled, sessions, dataDir: null });
    const providers = [provider('claude', 2), provider('codex', 0), provider('qwen', 0, false), provider('gemini', 1, true, false)];
    const chips = agentChips(providers, 2);
    expect(chips).toEqual([{ id: null, count: 2 }, { id: 'claude', count: 2 }, { id: 'codex', count: 0 }]);
    expect(agentChips([provider('claude', 3), provider('codex', 0, false)], 3)).toEqual([]);
    expect(agentChips([], 0)).toEqual([]);
    expect(activeAgent('codex', chips)).toBe('codex');
    expect(activeAgent('gemini', chips)).toBeNull();
    expect(activeAgent('codex', [])).toBeNull();
    expect(activeAgent(null, chips)).toBeNull();
    const list = [session('a'), session('b', { agent: 'codex', key: 'codex:b' })];
    expect(byAgent(list, null)).toBe(list);
    expect(byAgent(list, 'codex').map((item) => item.key)).toEqual(['codex:b']);
    expect(byAgent(list, 'qwen')).toEqual([]);
  });

  it('finds sessions by agent name and sorts without a pid', () => {
    const codex = session('fix', { agent: 'codex', key: 'codex:fix', pid: null });
    expect(matches(codex, 'codex cli')).toBe(true);
    expect(matches(session('fix'), 'codex')).toBe(false);
    expect(matches(codex, '100')).toBe(false);
    expect(arrange([codex, session('fix')], '', 'name', false).map((item) => item.key)).toEqual(['claude:fix', 'codex:fix']);
  });

  it('picks the session to show when none is selected', () => {
    expect(pickSession([])).toBeNull();
    expect(pickSession([session('a', { lastActivity: 50 }), session('b', { lastActivity: 90 }), session('c', { lastActivity: null, statusSince: 70 })])).toBe('claude:b');
    expect(pickSession([session('a', { lastActivity: 900 }), session('b', { status: 'waiting' }), session('c', { status: 'waiting', lastActivity: 999 })])).toBe('claude:b');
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

  it('tells sessions of different tools apart and leaves out a missing pid', () => {
    const codex = session('a', { agent: 'codex', key: 'codex:a', pid: null });
    const events = diffSessions([session('a')], [session('a'), codex], 5);
    expect(events.map((event) => [event.id, event.message])).toEqual([['codex:a', 'a started']]);
  });
});

describe('notifications', () => {
  const at = 1_000_000;

  it('stays quiet on the first snapshot', () => {
    const first = watchSessions(null, [session('a', { status: 'waiting' }), session('b', { status: 'busy', statusSince: at - 90_000 })], at);
    expect(first.notices).toEqual([]);
    expect(first.watches.get('claude:b')).toEqual({ tone: 'busy', busySince: at - 90_000, errorStreak: 0, cost: 0 });
  });

  it('notifies once when a session starts waiting', () => {
    const first = watchSessions(null, [session('a', { status: 'busy', title: 'Fix login' })], at);
    const second = watchSessions(first.watches, [session('a', { status: 'waiting', title: 'Fix login' })], at + 2000);
    expect(second.notices).toEqual([{ kind: 'waiting', key: 'claude:a', title: 'a needs your input', body: 'Fix login' }]);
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
    expect(done.notices).toEqual([{ kind: 'finished', key: 'claude:long', title: 'long finished', body: '~/long · worked 1m 5s' }]);
    expect(done.watches.get('claude:long')).toEqual({ tone: 'idle', busySince: null, errorStreak: 0, cost: 0 });
  });

  it('treats a session that appears later like any other transition', () => {
    const first = watchSessions(null, [], at);
    const second = watchSessions(first.watches, [session('new', { status: 'waiting' })], at + 2000);
    expect(second.notices.map((notice) => notice.key)).toEqual(['claude:new']);
  });

  it('honours the per-kind toggles', () => {
    const notices = [
      { kind: 'waiting' as const, key: 'a', title: '', body: '' },
      { kind: 'finished' as const, key: 'b', title: '', body: '' },
    ];
    expect(enabledNotices(notices, { notifyWaiting: true, notifyFinished: false }).map((notice) => notice.key)).toEqual(['a']);
    expect(enabledNotices(notices, { notifyWaiting: false, notifyFinished: true }).map((notice) => notice.key)).toEqual(['b']);
  });
});

describe('turn tape', () => {
  const at = 10 * TAPE_WINDOW_MS;
  const minute = 60_000;

  it('starts a span when the status changes and uses the time the status began', () => {
    let tapes: Tapes = trackTapes(new Map(), [session('a', { status: 'busy', statusSince: at - 20 * minute })], at);
    expect(tapes.get('claude:a')).toEqual([{ from: at - 20 * minute, tone: 'busy' }]);
    tapes = trackTapes(tapes, [session('a', { status: 'busy', statusSince: at - 20 * minute })], at + minute);
    expect(tapes.get('claude:a')).toHaveLength(1);
    tapes = trackTapes(tapes, [session('a', { status: 'idle', statusSince: at + 90_000 }), session('b', { status: 'waiting', statusSince: null })], at + 2 * minute);
    expect(tapes.get('claude:a')).toEqual([{ from: at - 20 * minute, tone: 'busy' }, { from: at + 90_000, tone: 'idle' }]);
    expect(tapes.get('claude:b')).toEqual([{ from: at + 2 * minute, tone: 'waiting' }]);
    const stale = trackTapes(tapes, [session('a', { status: 'busy', statusSince: at - 5 * minute })], at + 3 * minute);
    expect(stale.get('claude:a')?.[2]).toEqual({ from: at + 3 * minute, tone: 'busy' });
    expect(stale.has('claude:b')).toBe(false);
  });

  it('drops spans that ended before the window', () => {
    let tapes: Tapes = new Map([['claude:a', [{ from: at - 3 * TAPE_WINDOW_MS, tone: 'busy' as const }, { from: at - 2 * TAPE_WINDOW_MS, tone: 'idle' as const }, { from: at - 10 * minute, tone: 'busy' as const }]]]);
    tapes = trackTapes(tapes, [session('a', { status: 'busy' })], at);
    expect(tapes.get('claude:a')).toEqual([{ from: at - 2 * TAPE_WINDOW_MS, tone: 'idle' }, { from: at - 10 * minute, tone: 'busy' }]);
  });

  it('lays the spans out across the last hour', () => {
    const spans = [{ from: at - 2 * TAPE_WINDOW_MS, tone: 'idle' as const }, { from: at - 30 * minute, tone: 'busy' as const }, { from: at - 6 * minute, tone: 'waiting' as const }];
    expect(tapeSegments(spans, at).map((segment) => [+segment.start.toFixed(6), +segment.end.toFixed(6), segment.tone])).toEqual([[0, 0.5, 'idle'], [0.5, 0.9, 'busy'], [0.9, 1, 'waiting']]);
    expect(tapeSegments([{ from: at - 15 * minute, tone: 'busy' }], at)).toEqual([{ start: 0.75, end: 1, tone: 'busy' }]);
    expect(tapeSummary(spans, at)).toBe('Last 60 min: idle 30m 0s · working 24m 0s · needs input 6m 0s');
    expect(tapeSummary([], at)).toBe('Last 60 min: no status seen yet');
  });
});

describe('layout', () => {
  it('keeps valid values and replaces the rest', () => {
    expect(sanitizeLayout(null)).toEqual(DEFAULT_LAYOUT);
    expect(sanitizeLayout({ tab: 'usage', listWidth: 400.4, selected: 'codex:s-1', sort: 'cost', reverse: true, collapsed: ['recent', 'recent', 7], detailTab: 'cost', agentFilter: 'codex', usagePreset: '30d', usageGroup: 'week', usageMetric: 'all' })).toEqual({ tab: 'usage', listWidth: 400, selected: 'codex:s-1', sort: 'cost', reverse: true, collapsed: ['recent'], detailTab: 'cost', agentFilter: 'codex', usagePreset: '30d', usageGroup: 'week', usageMetric: 'all' });
    expect(sanitizeLayout({ tab: 'nope', listWidth: 'wide', selected: 4, sort: 'x', reverse: 'yes', collapsed: 'all', detailTab: 'files', agentFilter: 'Not An Id!', usagePreset: 'custom', usageGroup: 'year', usageMetric: 42 })).toEqual(DEFAULT_LAYOUT);
  });

  it('steps through the detail tabs and wraps around', () => {
    expect(DEFAULT_LAYOUT.detailTab).toBe('activity');
    expect([stepDetailTab('activity', 1), stepDetailTab('system', 1), stepDetailTab('activity', -1), stepDetailTab('cost', -2)]).toEqual(['tokens', 'activity', 'system', 'activity']);
  });

  it('clamps the list width and toggles folded panels', () => {
    expect([clampListWidth(10), clampListWidth(9999), clampListWidth(Number.NaN), clampListWidth(300.6)]).toEqual([LIST_MIN, LIST_MAX, LIST_DEFAULT, 301]);
    expect(toggleCollapsed(['events'], 'recent')).toEqual(['events', 'recent']);
    expect(toggleCollapsed(['events', 'recent'], 'events')).toEqual(['recent']);
  });
});

describe('command palette', () => {
  const commands = [
    { group: 'Session', label: 'agent-dash — Usage tab work', keywords: 'D:\\workspace main' },
    { group: 'Go to', label: 'Usage' },
    { group: 'Action', label: 'Open settings', keywords: 'preferences theme' },
    { group: 'Action', label: 'Copy resume command of agent-dash' },
  ];

  it('matches every word and ranks label matches first', () => {
    expect(filterCommands(commands, '')).toBe(commands);
    expect(filterCommands(commands, 'usage').map((command) => command.label)).toEqual(['Usage', 'agent-dash — Usage tab work']);
    expect(filterCommands(commands, 'THEME').map((command) => command.label)).toEqual(['Open settings']);
    expect(filterCommands(commands, 'agent copy').map((command) => command.label)).toEqual(['Copy resume command of agent-dash']);
    expect(filterCommands(commands, 'action').length).toBe(2);
    expect(filterCommands(commands, 'nothing here')).toEqual([]);
  });

  it('wraps the highlighted row', () => {
    expect([step(0, -1, 3), step(2, 1, 3), step(1, 1, 3), step(0, 1, 0)]).toEqual([2, 0, 2, 0]);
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
    expect(sanitize({ intervalMs: 5000, theme: 'matrix', appearance: 'nope', scanlines: true })).toEqual({ ...DEFAULT_SETTINGS, intervalMs: 5000, theme: 'matrix', scanlines: true });
    expect(sanitize({ notifyWaiting: false, notifyFinished: 'yes' })).toEqual({ ...DEFAULT_SETTINGS, notifyWaiting: false });
    expect(DEFAULT_SETTINGS.scanlines).toBe(false);
  });

  it('moves settings saved before the refined design to scanlines off, once', () => {
    expect(sanitize(migrate({ theme: 'amber', scanlines: true }, 1))).toEqual({ ...DEFAULT_SETTINGS, theme: 'amber' });
    expect(sanitize(migrate({ theme: 'amber', scanlines: true }, SETTINGS_REVISION))).toEqual({ ...DEFAULT_SETTINGS, theme: 'amber', scanlines: true });
    expect(migrate(null, 1)).toBeNull();
  });

  it('reads physical keys', () => {
    expect(shortcutKey({ key: 'ㅊ', code: 'KeyC' })).toBe('c');
    expect(shortcutKey({ key: '/', code: 'Slash' })).toBe('/');
    expect(shortcutKey({ key: '1', code: 'Digit1' })).toBe('1');
    expect([shortcutKey({ key: '[', code: 'BracketLeft' }), shortcutKey({ key: '}', code: 'BracketRight' })]).toEqual(['[', ']']);
  });
});
