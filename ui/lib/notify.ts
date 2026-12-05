import { duration, shortPath, usd } from './format';
import { statusTone, type Tone } from './sessions';
import type { Session } from './types';

/** A turn must have worked at least this long before its end is worth a notification. */
export const MIN_BUSY_MS = 30_000;

export type NoticeKind = 'waiting' | 'finished' | 'errors' | 'cost' | 'budget';

export interface Notice {
  kind: NoticeKind;
  /** The session the notice is about; empty for a budget notice. */
  sessionId: string;
  title: string;
  body: string;
}

export interface Watch {
  tone: Tone;
  /** When the current turn started working; kept while it waits for input and cleared only when it goes idle. */
  busySince: number | null;
  errorStreak: number;
  cost: number;
}

export type Watches = Map<string, Watch>;

export interface WatchOptions {
  minBusyMs: number;
  /** Failed tool results in a row that are worth a notice. */
  errorStreak: number;
  /** Estimated US dollars per session that are worth a notice; 0 turns it off. */
  costThreshold: number;
}

export const DEFAULT_WATCH: WatchOptions = { minBusyMs: MIN_BUSY_MS, errorStreak: 3, costThreshold: 0 };

function describe(session: Session): string {
  return session.title ?? shortPath(session.cwd);
}

/**
 * Compares one snapshot with what was seen before. The first snapshot (`watches === null`) only records state,
 * so sessions that were already waiting when the app started stay quiet.
 */
export function watchSessions(watches: Watches | null, sessions: Session[], at: number, options: Partial<WatchOptions> = {}): { watches: Watches; notices: Notice[] } {
  const { minBusyMs, errorStreak, costThreshold } = { ...DEFAULT_WATCH, ...options };
  const next: Watches = new Map();
  const notices: Notice[] = [];
  for (const session of sessions) {
    const tone = statusTone(session.status);
    const before = watches?.get(session.sessionId);
    const cost = session.cost ?? 0;
    let busySince = before?.busySince ?? null;
    if (tone === 'busy') busySince ??= before ? at : Math.min(at, session.statusSince ?? at);
    else if (tone === 'idle') busySince = null;
    if (watches) {
      const push = (kind: NoticeKind, title: string, body: string) => notices.push({ kind, sessionId: session.sessionId, title, body });
      if (tone === 'waiting' && before?.tone !== 'waiting') push('waiting', `${session.name} needs your input`, describe(session));
      else if (tone === 'idle' && before?.tone === 'busy' && before.busySince !== null && at - before.busySince >= minBusyMs) {
        push('finished', `${session.name} finished`, `${describe(session)} · worked ${duration((at - before.busySince) / 1000)}`);
      }
      if (session.errorStreak >= errorStreak && (before?.errorStreak ?? 0) < errorStreak) {
        push('errors', `${session.name}: ${session.errorStreak} tool calls failed in a row`, describe(session));
      }
      if (costThreshold > 0 && before && before.cost < costThreshold && cost >= costThreshold) {
        push('cost', `${session.name} passed est. ${usd(costThreshold)}`, `${describe(session)} · est. ${usd(cost, session.costPartial)} at API list prices`);
      }
    }
    next.set(session.sessionId, { tone, busySince, errorStreak: session.errorStreak, cost });
  }
  return { watches: next, notices };
}

export interface NoticeToggles {
  notifyWaiting: boolean;
  notifyFinished: boolean;
  notifyErrors?: boolean;
  notifyCost?: boolean;
  notifyBudget?: boolean;
}

export function enabledNotices(notices: Notice[], settings: NoticeToggles): Notice[] {
  const on: Record<NoticeKind, boolean> = {
    waiting: settings.notifyWaiting,
    finished: settings.notifyFinished,
    errors: settings.notifyErrors ?? false,
    cost: settings.notifyCost ?? false,
    budget: settings.notifyBudget ?? false,
  };
  return notices.filter((notice) => on[notice.kind]);
}

/** Minutes since midnight of an "HH:MM" time, or null when it is not one. */
export function minutesOf(time: string): number | null {
  const match = /^([01]\d|2[0-3]):([0-5]\d)$/.exec(time);
  return match ? Number(match[1]) * 60 + Number(match[2]) : null;
}

/** Whether a time of day (minutes since local midnight) falls in the quiet hours, which may run past midnight. */
export function inQuietHours(minutes: number, from: string, to: string): boolean {
  const start = minutesOf(from);
  const end = minutesOf(to);
  if (start === null || end === null || start === end) return false;
  return start < end ? minutes >= start && minutes < end : minutes >= start || minutes < end;
}

/** Why notifications are held back right now, or null when they go out. */
export function mutedReason(settings: { quietHours: boolean; quietFrom: string; quietTo: string }, now: Date, pausedUntil: number): 'paused' | 'quiet' | null {
  if (pausedUntil > now.getTime()) return 'paused';
  if (settings.quietHours && inQuietHours(now.getHours() * 60 + now.getMinutes(), settings.quietFrom, settings.quietTo)) return 'quiet';
  return null;
}
