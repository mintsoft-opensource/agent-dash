import { duration, shortPath } from './format';
import { statusTone, type Tone } from './sessions';
import type { Session } from './types';

/** A turn must have worked at least this long before its end is worth a notification. */
export const MIN_BUSY_MS = 30_000;

export type NoticeKind = 'waiting' | 'finished';

export interface Notice {
  kind: NoticeKind;
  sessionId: string;
  title: string;
  body: string;
}

export interface Watch {
  tone: Tone;
  /** When the current turn started working; kept while it waits for input and cleared only when it goes idle. */
  busySince: number | null;
}

export type Watches = Map<string, Watch>;

function describe(session: Session): string {
  return session.title ?? shortPath(session.cwd);
}

/**
 * Compares one snapshot with what was seen before. The first snapshot (`watches === null`) only records state,
 * so sessions that were already waiting when the app started stay quiet.
 */
export function watchSessions(watches: Watches | null, sessions: Session[], at: number, minBusyMs = MIN_BUSY_MS): { watches: Watches; notices: Notice[] } {
  const next: Watches = new Map();
  const notices: Notice[] = [];
  for (const session of sessions) {
    const tone = statusTone(session.status);
    const before = watches?.get(session.sessionId);
    let busySince = before?.busySince ?? null;
    if (tone === 'busy') busySince ??= before ? at : Math.min(at, session.statusSince ?? at);
    else if (tone === 'idle') busySince = null;
    if (watches) {
      if (tone === 'waiting' && before?.tone !== 'waiting') {
        notices.push({ kind: 'waiting', sessionId: session.sessionId, title: `${session.name} needs your input`, body: describe(session) });
      } else if (tone === 'idle' && before?.tone === 'busy' && before.busySince !== null && at - before.busySince >= minBusyMs) {
        notices.push({
          kind: 'finished',
          sessionId: session.sessionId,
          title: `${session.name} finished`,
          body: `${describe(session)} · worked ${duration((at - before.busySince) / 1000)}`,
        });
      }
    }
    next.set(session.sessionId, { tone, busySince });
  }
  return { watches: next, notices };
}

export function enabledNotices(notices: Notice[], settings: { notifyWaiting: boolean; notifyFinished: boolean }): Notice[] {
  return notices.filter((notice) => (notice.kind === 'waiting' ? settings.notifyWaiting : settings.notifyFinished));
}
