import { totalTokens } from './format';
import type { Session } from './types';

export type Tone = 'waiting' | 'busy' | 'idle' | 'other';
export type SortKey = 'name' | 'status' | 'started' | 'activity' | 'tokens' | 'cost';

export interface Summary {
  total: number;
  waiting: number;
  busy: number;
  idle: number;
  tokens: number;
  cost: number | null;
  costPartial: boolean;
}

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
  return [session.name, session.title, session.cwd, session.branch, session.model, session.sessionId, String(session.pid)]
    .some((value) => value?.toLowerCase().includes(needle));
}

const STATUS_ORDER: Record<Tone, number> = { waiting: 0, busy: 1, idle: 2, other: 3 };

function compare(a: Session, b: Session, key: SortKey): number {
  switch (key) {
    case 'name':
      return a.name.localeCompare(b.name);
    case 'status':
      return STATUS_ORDER[statusTone(a.status)] - STATUS_ORDER[statusTone(b.status)];
    case 'started':
      return (a.startedAt ?? 0) - (b.startedAt ?? 0);
    case 'activity':
      return (b.lastActivity ?? 0) - (a.lastActivity ?? 0);
    case 'tokens':
      return totalTokens(b.usage) - totalTokens(a.usage);
    case 'cost':
      return (b.cost ?? -1) - (a.cost ?? -1);
  }
}

export function arrange(sessions: Session[], filter: string, key: SortKey, reverse: boolean): Session[] {
  const sorted = sessions.filter((session) => matches(session, filter)).sort((a, b) => compare(a, b, key) || a.pid - b.pid);
  return reverse ? sorted.reverse() : sorted;
}
