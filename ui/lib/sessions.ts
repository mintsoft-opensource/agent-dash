import { agentLabel } from './agents';
import { tokens, totalTokens } from './format';
import type { ProviderInfo, Session } from './types';

export type Tone = 'waiting' | 'busy' | 'idle' | 'other';
export type SortKey = 'name' | 'status' | 'started' | 'activity' | 'context' | 'tokens' | 'cost';

export interface Summary {
  total: number;
  waiting: number;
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
 * The session to show when none is selected: the first one that needs input, else the one that was active last.
 * `sessions` is in display order.
 */
export function pickSession(sessions: Pick<Session, 'key' | 'status' | 'lastActivity' | 'statusSince' | 'startedAt'>[]): string | null {
  const waiting = sessions.find((session) => session.status === 'waiting');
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
    busy: sessions.filter((session) => statusTone(session.status) === 'busy').length,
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

const STATUS_ORDER: Record<Tone, number> = { waiting: 0, busy: 1, idle: 2, other: 3 };

function compare(a: Session, b: Session, key: SortKey): number {
  switch (key) {
    case 'name':
      return a.name.localeCompare(b.name);
    case 'status':
      return STATUS_ORDER[statusTone(a.status)] - STATUS_ORDER[statusTone(b.status)] || (a.startedAt ?? 0) - (b.startedAt ?? 0);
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

export function arrange(sessions: Session[], filter: string, key: SortKey, reverse: boolean): Session[] {
  const sorted = sessions.filter((session) => matches(session, filter)).sort((a, b) => compare(a, b, key) || a.key.localeCompare(b.key));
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
