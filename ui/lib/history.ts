import { totalTokens } from './format';
import type { Session } from './types';

export const TREND_LENGTH = 60;

export interface Trend {
  last: number;
  deltas: number[];
}

export type Trends = Map<string, Trend>;

export function trackSessions(trends: Trends, sessions: Session[], limit = TREND_LENGTH): Trends {
  const next: Trends = new Map();
  for (const session of sessions) {
    const total = totalTokens(session.usage);
    const previous = trends.get(session.sessionId);
    const delta = previous ? Math.max(0, total - previous.last) : 0;
    next.set(session.sessionId, { last: total, deltas: previous ? [...previous.deltas, delta].slice(-limit) : [] });
  }
  return next;
}
