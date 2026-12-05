import { duration } from './format';
import type { TimelineEvent } from './types';

export type Chip = 'you' | 'ai' | 'tool' | 'err';
export const CHIPS: Chip[] = ['you', 'ai', 'tool', 'err'];

export interface Turn {
  /** 0 holds what came before the first prompt that is still in the timeline. */
  index: number;
  prompt: TimelineEvent | null;
  /** Replies, tool calls and compactions; the prompt and the end marker are kept out. */
  events: TimelineEvent[];
  tools: number;
  errors: number;
  startedAt: number | null;
  /** From Claude Code's own `turn_duration` when it wrote one, else first to last event (a turn in progress). */
  durationMs: number | null;
}

export function groupTurns(events: TimelineEvent[]): Turn[] {
  const turns: Turn[] = [];
  let current: Turn | null = null;
  let last: number | null = null;
  let recorded = false;
  const close = () => {
    if (current && !recorded && current.startedAt !== null && last !== null && last > current.startedAt) current.durationMs = last - current.startedAt;
  };
  for (const event of events) {
    if (!current || current.index !== event.turn) {
      close();
      current = { index: event.turn, prompt: null, events: [], tools: 0, errors: 0, startedAt: null, durationMs: null };
      turns.push(current);
      last = null;
      recorded = false;
    }
    if (event.at !== null) {
      current.startedAt ??= event.at;
      last = event.at;
    }
    if (event.kind === 'done') {
      if (event.durationMs !== null) {
        current.durationMs = event.durationMs;
        recorded = true;
      }
      continue;
    }
    if (event.kind === 'prompt' && !current.prompt) {
      current.prompt = event;
      continue;
    }
    if (event.kind === 'tool') current.tools += 1;
    if (event.error) current.errors += 1;
    current.events.push(event);
  }
  close();
  return turns;
}

const count = (value: number, noun: string) => `${value} ${noun}${value === 1 ? '' : 's'}`;

/** "12 tools · 2 errors · 3m 10s" */
export function turnSummary(turn: Pick<Turn, 'tools' | 'errors' | 'durationMs'>): string {
  const parts = [turn.tools ? count(turn.tools, 'tool') : 'no tools'];
  if (turn.errors) parts.push(count(turn.errors, 'error'));
  if (turn.durationMs !== null) parts.push(duration(turn.durationMs / 1000));
  return parts.join(' · ');
}

/** No chip selected shows everything; otherwise an event shows if any selected chip covers it. */
export function matchesChips(event: Pick<TimelineEvent, 'kind' | 'error'>, chips: ReadonlySet<Chip>): boolean {
  if (chips.size === 0) return true;
  return (chips.has('you') && event.kind === 'prompt') || (chips.has('ai') && event.kind === 'reply') || (chips.has('tool') && event.kind === 'tool') || (chips.has('err') && event.error);
}

/**
 * Splits a long text so the end stays readable when the middle is cut: `[head, tail]`, where the tail is the last one
 * or two path segments. CSS truncates the head; a short text or one without a path comes back whole.
 */
export function splitMiddle(text: string, maxTail = 36, minLength = 48): [string, string] {
  if (text.length < minLength) return [text, ''];
  let cut = -1;
  let segments = 0;
  for (let index = text.length - 2; index > 0 && segments < 2; index -= 1) {
    if (text[index] !== '/' && text[index] !== '\\') continue;
    if (text.length - index > maxTail) break;
    cut = index;
    segments += 1;
  }
  return cut < 0 ? [text, ''] : [text.slice(0, cut), text.slice(cut)];
}
