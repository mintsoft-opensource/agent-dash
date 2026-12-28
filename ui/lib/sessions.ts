import { agentLabel } from './agents';
import { since, tokens, totalTokens } from './format';
import type { ProviderInfo, Session } from './types';

export type Tone = 'waiting' | 'busy' | 'idle' | 'other';
export type SortKey = 'name' | 'status' | 'started' | 'activity' | 'context' | 'tokens' | 'cost';

export interface Summary {
  total: number;
  waiting: number;
  /** Working, but without a sign of life for a while; not counted in `busy`. */
  quiet: number;
  busy: number;
  idle: number;
  tokens: number;
  cost: number | null;
  costPartial: boolean;
}

export type Level = 'ok' | 'warn' | 'crit';

export interface ContextGauge {
  tokens: number;
  window: number;
  percent: number;
  level: Level;
}

export const CONTEXT_WARN = 70;
export const CONTEXT_CRIT = 90;

/** How full the context window is, from the usage of the latest reply. `null` until a reply was read. */
export function contextGauge(session: Pick<Session, 'contextTokens' | 'contextWindow'>): ContextGauge | null {
  if (session.contextTokens === null || !(session.contextWindow > 0)) return null;
  const percent = Math.max(0, Math.min(100, (session.contextTokens / session.contextWindow) * 100));
  return { tokens: session.contextTokens, window: session.contextWindow, percent, level: percent >= CONTEXT_CRIT ? 'crit' : percent >= CONTEXT_WARN ? 'warn' : 'ok' };
}

export function contextTitle(gauge: ContextGauge): string {
  return `Context window estimate: ${tokens(gauge.tokens)} of ${tokens(gauge.window)} tokens (${Math.round(gauge.percent)}%)`;
}

export const ERROR_STREAK = 3;

/** A warning once the latest three or more tool results in a row came back as errors. */
export function errorWarning(session: Pick<Session, 'errorStreak'>): string | null {
  return session.errorStreak >= ERROR_STREAK ? `The last ${session.errorStreak} tool results failed` : null;
}

/**
 * The session to show when none is selected: the first one that needs input, else one that went quiet, else the one
 * that was active last.
 * `sessions` is in display order.
 */
export function pickSession(sessions: Pick<Session, 'key' | 'status' | 'attention' | 'lastActivity' | 'statusSince' | 'startedAt'>[]): string | null {
  const waiting = sessions.find((session) => session.status === 'waiting') ?? sessions.find(needsYou);
  if (waiting) return waiting.key;
  let best: (typeof sessions)[number] | null = null;
  const seen = (session: (typeof sessions)[number]) => session.lastActivity ?? session.statusSince ?? session.startedAt ?? 0;
  for (const session of sessions) if (!best || seen(session) > seen(best)) best = session;
  return best?.key ?? null;
}

/** The status of an ended session read from its file. */
export const ENDED = 'ended';

export function statusTone(status: string): Tone {
  if (status === 'waiting') return 'waiting';
  if (status === 'busy') return 'busy';
  if (status === 'idle') return 'idle';
  return 'other';
}

export function statusLabel(status: string): string {
  if (status === 'waiting') return 'needs input';
  if (status === 'busy') return 'working';
  if (status === 'idle') return 'idle';
  return status;
}

/** The session waits for input, or went quiet while working. */
export function needsYou(session: Pick<Session, 'status' | 'attention'>): boolean {
  return session.status === 'waiting' || session.attention !== null;
}

function isQuiet(session: Pick<Session, 'attention'>): boolean {
  return session.attention === 'quiet';
}

/** How a session's lamp is drawn: amber when it needs the user, hollow when that (or its status) is an estimate. */
export function sessionLamp(session: Pick<Session, 'status' | 'statusInferred' | 'attention'>): { tone: Tone; hollow: boolean } {
  return isQuiet(session) ? { tone: 'waiting', hollow: true } : { tone: statusTone(session.status), hollow: session.statusInferred };
}

/** The word for what a session is doing, and since when. */
export function sessionLabel(session: Pick<Session, 'status' | 'statusSince' | 'attention' | 'quietSince'>): { text: string; since: number | null } {
  return isQuiet(session) ? { text: 'quiet', since: session.quietSince } : { text: statusLabel(session.status), since: session.statusSince };
}

/** What a quiet session may be waiting for; null for any other. A CLI that records when it waits is not waiting. */
export function quietText(session: Pick<Session, 'statusInferred' | 'attention' | 'quietSince' | 'runningTool'>, now: number): string | null {
  if (!isQuiet(session)) return null;
  const silence = `No activity for ${since(session.quietSince, now)}`;
  if (!session.statusInferred) return session.runningTool ? `${silence} while ${session.runningTool} is running.` : `${silence}.`;
  return session.runningTool ? `${silence}. ${session.runningTool} has no result yet: it may be waiting for your approval in the terminal.` : `${silence}. It may be waiting for you in the terminal.`;
}

/** The next session that needs the user after the selected one, in display order and around the end. */
export function nextNeedingYou(sessions: Pick<Session, 'key' | 'status' | 'attention'>[], selected: string | null): string | null {
  const at = sessions.findIndex((session) => session.key === selected);
  return [...sessions.slice(at + 1), ...sessions.slice(0, at + 1)].find(needsYou)?.key ?? null;
}

/** "2 need input · 1 quiet · 3 working", and the tone of the worst of it. */
export function headline(summary: Summary): { text: string; tone: 'waiting' | 'busy' | 'idle' | 'none' } {
  if (summary.total === 0) return { text: 'No sessions', tone: 'none' };
  const working = summary.busy ? [`${summary.busy} working`] : [];
  if (summary.waiting || summary.quiet) {
    const asks = [summary.waiting ? `${summary.waiting} need${summary.waiting === 1 ? 's' : ''} input` : '', summary.quiet ? `${summary.quiet} quiet` : ''].filter(Boolean);
    return { text: [...asks, ...working].join(' · '), tone: 'waiting' };
  }
  if (summary.busy) return { text: [...working, ...(summary.idle ? [`${summary.idle} idle`] : [])].join(' · '), tone: 'busy' };
  return { text: `${summary.idle || summary.total} idle`, tone: 'idle' };
}

export function summarize(sessions: Session[]): Summary {
  let cost: number | null = null;
  let costPartial = false;
  for (const session of sessions) {
    if (session.cost !== null) cost = (cost ?? 0) + session.cost;
    costPartial ||= session.costPartial || (session.cost === null && totalTokens(session.usage) > 0);
  }
  return {
    total: sessions.length,
    waiting: sessions.filter((session) => statusTone(session.status) === 'waiting').length,
    quiet: sessions.filter(isQuiet).length,
    busy: sessions.filter((session) => statusTone(session.status) === 'busy' && !isQuiet(session)).length,
    idle: sessions.filter((session) => statusTone(session.status) === 'idle').length,
    tokens: sessions.reduce((sum, session) => sum + totalTokens(session.usage), 0),
    cost,
    costPartial,
  };
}

export function matches(session: Session, filter: string): boolean {
  const needle = filter.trim().toLowerCase();
  if (!needle) return true;
  return [session.name, session.title, session.cwd, session.branch, session.model, session.sessionId, session.pid === null ? null : String(session.pid), agentLabel(session.agent)]
    .some((value) => value?.toLowerCase().includes(needle));
}

const STATUS_ORDER: Record<Tone, number> = { waiting: 0, busy: 2, idle: 3, other: 4 };

function statusRank(session: Session): number {
  return isQuiet(session) ? 1 : STATUS_ORDER[statusTone(session.status)];
}

function compare(a: Session, b: Session, key: SortKey): number {
  switch (key) {
    case 'name':
      return a.name.localeCompare(b.name);
    case 'status':
      return statusRank(a) - statusRank(b) || (a.startedAt ?? 0) - (b.startedAt ?? 0);
    case 'started':
      return (a.startedAt ?? 0) - (b.startedAt ?? 0);
    case 'activity':
      return (b.lastActivity ?? 0) - (a.lastActivity ?? 0);
    case 'context':
      return (contextGauge(b)?.percent ?? -1) - (contextGauge(a)?.percent ?? -1);
    case 'tokens':
      return totalTokens(b.usage) - totalTokens(a.usage);
    case 'cost':
      return (b.cost ?? -1) - (a.cost ?? -1);
  }
}

/** The sessions in display order; `needing` keeps only those that need the user. */
export function arrange(sessions: Session[], filter: string, key: SortKey, reverse: boolean, needing = false): Session[] {
  const sorted = sessions.filter((session) => matches(session, filter) && (!needing || needsYou(session))).sort((a, b) => compare(a, b, key) || a.key.localeCompare(b.key));
  return reverse ? sorted.reverse() : sorted;
}

/** A filter chip above the session list; `id` null is "All". */
export interface AgentChip {
  id: string | null;
  count: number;
}

/**
 * "All", then one chip per provider that is found and switched on, in the providers' order, with its running
 * sessions as Rust counted them. Empty when fewer than two such providers exist, so there is nothing to choose.
 */
export function agentChips(providers: Pick<ProviderInfo, 'id' | 'found' | 'enabled' | 'sessions'>[], total: number): AgentChip[] {
  const shown = providers.filter((provider) => provider.found && provider.enabled);
  if (shown.length < 2) return [];
  return [{ id: null, count: total }, ...shown.map((provider) => ({ id: provider.id, count: provider.sessions }))];
}

/** The chosen agent while it still has a chip; otherwise null, which is "All". */
export function activeAgent(chosen: string | null, chips: AgentChip[]): string | null {
  return chosen !== null && chips.some((chip) => chip.id === chosen) ? chosen : null;
}

/** Sessions of one agent; every session for null. */
export function byAgent<T extends Pick<Session, 'agent'>>(sessions: T[], agent: string | null): T[] {
  return agent === null ? sessions : sessions.filter((session) => session.agent === agent);
}
