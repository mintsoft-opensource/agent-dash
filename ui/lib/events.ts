import { statusTone } from './sessions';
import type { Session } from './types';

export const MAX_EVENTS = 300;

export interface SessionEvent {
  at: number;
  /** The session key. */
  id: string;
  level: 'ok' | 'warn' | 'info';
  message: string;
}

export function diffSessions(previous: Session[] | null, next: Session[], at: number): SessionEvent[] {
  if (!previous) return [];
  const before = new Map(previous.map((session) => [session.key, session]));
  const after = new Map(next.map((session) => [session.key, session]));
  const events: SessionEvent[] = [];
  for (const session of next) {
    const old = before.get(session.key);
    if (!old) {
      events.push({ at, id: session.key, level: 'info', message: `${session.name} started${session.pid === null ? '' : ` (pid ${session.pid})`}` });
      continue;
    }
    const was = statusTone(old.status);
    const now = statusTone(session.status);
    if (old.attention !== 'quiet' && session.attention === 'quiet') events.push({ at, id: session.key, level: 'warn', message: `${session.name} went quiet while working` });
    if (was !== 'waiting' && now === 'waiting') events.push({ at, id: session.key, level: 'warn', message: `${session.name} needs your input` });
    else if (was === 'busy' && now === 'idle') events.push({ at, id: session.key, level: 'ok', message: `${session.name} finished a turn` });
    else if (was === 'idle' && now === 'busy') events.push({ at, id: session.key, level: 'info', message: `${session.name} is working` });
  }
  for (const session of previous) {
    if (!after.has(session.key)) events.push({ at, id: session.key, level: 'info', message: `${session.name} exited` });
  }
  return events;
}
