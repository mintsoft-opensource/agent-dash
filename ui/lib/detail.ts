import { totalTokens } from './format';
import { ENDED, statusTone } from './sessions';
import type { Session, SessionStats, Subagent, TurnNow, Usage } from './types';

export interface Recap {
  label: 'Recap' | 'Last prompt';
  text: string;
}

/** One line that says what the session is about: Claude Code's own recap if it wrote one, else the last prompt. */
export function recap(session: Pick<Session, 'awaySummary' | 'lastPrompt'>): Recap | null {
  if (session.awaySummary) return { label: 'Recap', text: session.awaySummary };
  if (session.lastPrompt) return { label: 'Last prompt', text: session.lastPrompt };
  return null;
}

/** `bypassPermissions` → `bypass permissions`. Unknown modes are shown the same way instead of being hidden. */
export function modeLabel(mode: string | null): string | null {
  const text = mode?.trim();
  if (!text) return null;
  return text.replace(/([a-z0-9])([A-Z])/g, '$1 $2').replace(/[_-]+/g, ' ').toLowerCase();
}

/** The agent type, or the transcript's id when Claude Code left no `meta.json`. */
export function subagentName(subagent: Pick<Subagent, 'id' | 'agentType'>): string {
  return subagent.agentType?.trim() || subagent.id;
}

export interface SubagentTotals {
  usage: Usage;
  tokens: number;
  cost: number | null;
  costPartial: boolean;
  running: number;
}

export function subagentTotals(subagents: Subagent[]): SubagentTotals {
  const usage: Usage = { input: 0, output: 0, cacheRead: 0, cacheWrite5m: 0, cacheWrite1h: 0 };
  let cost: number | null = null;
  let costPartial = false;
  for (const subagent of subagents) {
    usage.input += subagent.usage.input;
    usage.output += subagent.usage.output;
    usage.cacheRead += subagent.usage.cacheRead;
    usage.cacheWrite5m += subagent.usage.cacheWrite5m;
    usage.cacheWrite1h += subagent.usage.cacheWrite1h;
    if (subagent.cost !== null) cost = (cost ?? 0) + subagent.cost;
    costPartial ||= subagent.costPartial || (subagent.cost === null && totalTokens(subagent.usage) > 0);
  }
  return { usage, tokens: totalTokens(usage), cost, costPartial, running: subagents.filter((subagent) => subagent.state === 'running').length };
}

export interface TokenRow {
  key: 'input' | 'output' | 'cacheRead' | 'cacheWrite';
  label: string;
  tokens: number;
  /** Estimated cost of this kind of token. */
  cost: number;
  /** Percent of all tokens, and of the estimated cost. */
  share: number;
  costShare: number;
}

export function percentOf(value: number, total: number): number {
  return total > 0 ? Math.max(0, Math.min(100, (value / total) * 100)) : 0;
}

/** Input, output, cache read and cache write (both lifetimes together), each with its tokens and estimated cost. */
export function tokenRows(stats: Pick<SessionStats, 'usage' | 'cost'>): TokenRow[] {
  const { usage, cost } = stats;
  const rows: [TokenRow['key'], string, number, number][] = [
    ['input', 'Input', usage.input, cost.input],
    ['output', 'Output', usage.output, cost.output],
    ['cacheRead', 'Cache read', usage.cacheRead, cost.cacheRead],
    ['cacheWrite', 'Cache write', usage.cacheWrite5m + usage.cacheWrite1h, cost.cacheWrite],
  ];
  const tokens = rows.reduce((sum, row) => sum + row[2], 0);
  const total = rows.reduce((sum, row) => sum + row[3], 0);
  return rows.map(([key, label, count, price]) => ({ key, label, tokens: count, cost: price, share: percentOf(count, tokens), costShare: percentOf(price, total) }));
}

/** Share of the prompt tokens that were served from the cache; `null` before any prompt token was counted. */
export function cacheHitRatio(usage: Usage): number | null {
  const prompt = usage.input + usage.cacheRead + usage.cacheWrite5m + usage.cacheWrite1h;
  return prompt > 0 ? usage.cacheRead / prompt : null;
}

export interface TokenKind {
  key: 'input' | 'output' | 'cacheRead' | 'cacheWrite5m' | 'cacheWrite1h';
  label: string;
  tokens: number;
  /** Percent of all tokens. */
  share: number;
}

/** The five kinds of tokens a reply reports, cache writes split by lifetime. */
export function tokenKinds(usage: Usage): TokenKind[] {
  const kinds: [TokenKind['key'], string][] = [
    ['input', 'Input'],
    ['output', 'Output'],
    ['cacheRead', 'Cache read'],
    ['cacheWrite5m', 'Cache write 5m'],
    ['cacheWrite1h', 'Cache write 1h'],
  ];
  const total = kinds.reduce((sum, [key]) => sum + usage[key], 0);
  return kinds.map(([key, label]) => ({ key, label, tokens: usage[key], share: percentOf(usage[key], total) }));
}

export type TurnState = 'none' | 'running' | 'finished' | 'stopped';

export interface TurnView {
  state: TurnState;
  /** How long the turn has run, or took; null when the transcript does not say. */
  elapsedMs: number | null;
  /** Tools the turn is waiting for; empty unless it is running. */
  running: string[];
}

/**
 * What the latest turn is doing. A turn with a recorded duration has finished. One without is running while the
 * session works or waits, and stopped (interrupted, or ended without a duration record) once the session is idle or over.
 */
export function turnView(status: string, turn: Pick<TurnNow, 'number' | 'startedAt' | 'durationMs' | 'running'>, now: number): TurnView {
  if (turn.number === 0 && turn.startedAt === null) return { state: 'none', elapsedMs: null, running: [] };
  if (turn.durationMs !== null) return { state: 'finished', elapsedMs: turn.durationMs, running: [] };
  if (statusTone(status) === 'idle' || status === ENDED) return { state: 'stopped', elapsedMs: null, running: [] };
  return { state: 'running', elapsedMs: turn.startedAt === null ? null : Math.max(0, now - turn.startedAt), running: turn.running };
}

/** `Bash, Agent ×2`: each name once, in the order it first appears. */
export function countNames(names: string[]): string {
  const counts = new Map<string, number>();
  for (const name of names) counts.set(name, (counts.get(name) ?? 0) + 1);
  return [...counts].map(([name, count]) => (count > 1 ? `${name} ×${count}` : name)).join(', ');
}

/** The session's estimated cost today as a percentage of everything estimated for today; null when that total is unknown. */
export function shareOfToday(sessionToday: number, todayTotal: number | null | undefined): number | null {
  return todayTotal && todayTotal > 0 ? percentOf(sessionToday, todayTotal) : null;
}

export function cumulative(values: number[]): number[] {
  let sum = 0;
  return values.map((value) => (sum += value));
}
