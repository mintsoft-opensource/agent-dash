import { duration } from './format';
import { statusLabel, statusTone, type Tone } from './sessions';
import type { Session } from './types';

/** The "turn tape": what a session was doing over the last hour, kept from the statuses the UI saw. */
export const TAPE_WINDOW_MS = 60 * 60_000;

export interface Span {
  from: number;
  tone: Tone;
}

export type Tapes = Map<string, Span[]>;

/** Adds a span whenever a session's status changed, and forgets spans that ended before the window and sessions that are gone. */
export function trackTapes(tapes: Tapes, sessions: Pick<Session, 'sessionId' | 'status' | 'statusSince'>[], at: number, windowMs = TAPE_WINDOW_MS): Tapes {
  const next: Tapes = new Map();
  const edge = at - windowMs;
  for (const session of sessions) {
    const tone = statusTone(session.status);
    let spans = tapes.get(session.sessionId) ?? [];
    const last = spans[spans.length - 1];
    if (!last || last.tone !== tone) {
      const since = session.statusSince;
      spans = [...spans, { from: since !== null && since <= at && (!last || since > last.from) ? since : at, tone }];
    }
    let first = 0;
    while (first < spans.length - 1 && spans[first + 1].from <= edge) first += 1;
    next.set(session.sessionId, first > 0 ? spans.slice(first) : spans);
  }
  return next;
}

export interface Segment {
  /** Position in the window, 0 (an hour ago) to 1 (now). */
  start: number;
  end: number;
  tone: Tone;
}

export function tapeSegments(spans: Span[], at: number, windowMs = TAPE_WINDOW_MS): Segment[] {
  const edge = at - windowMs;
  const segments: Segment[] = [];
  spans.forEach((span, index) => {
    const start = Math.max(span.from, edge);
    const end = Math.min(at, spans[index + 1]?.from ?? at);
    if (end > start) segments.push({ start: (start - edge) / windowMs, end: (end - edge) / windowMs, tone: span.tone });
  });
  return segments;
}

const STATUS_OF: Record<Tone, string> = { waiting: 'waiting', busy: 'busy', idle: 'idle', other: 'other' };

/** "Last 60 min: working 24m 0s · idle 30m 0s", longest first; the part before the session was first seen is left out. */
export function tapeSummary(spans: Span[], at: number, windowMs = TAPE_WINDOW_MS): string {
  const totals = new Map<Tone, number>();
  spans.forEach((span, index) => {
    const length = Math.min(at, spans[index + 1]?.from ?? at) - Math.max(span.from, at - windowMs);
    if (length > 0) totals.set(span.tone, (totals.get(span.tone) ?? 0) + length);
  });
  const parts = [...totals].sort((a, b) => b[1] - a[1]).map(([tone, ms]) => `${tone === 'other' ? 'other' : statusLabel(STATUS_OF[tone])} ${duration(ms / 1000)}`);
  return `Last ${Math.round(windowMs / 60_000)} min: ${parts.length ? parts.join(' · ') : 'no status seen yet'}`;
}
