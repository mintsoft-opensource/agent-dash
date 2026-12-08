import type { Tone } from '@/lib/sessions';

/**
 * Blue stays for selection and the live lamp, amber for sessions that need input; working has its own tone.
 * Only the two lamps that mean "something is happening" carry a halo.
 */
export const LAMP: Record<Tone, string> = {
  waiting: 'bg-amber shadow-[0_0_0_3px_color-mix(in_srgb,var(--amber)_22%,transparent)] animate-blink-fast',
  busy: 'bg-work shadow-[0_0_0_3px_color-mix(in_srgb,var(--work)_18%,transparent)] animate-blink',
  idle: 'bg-ice/80',
  other: 'bg-muted/60',
};

/** The same lamps drawn hollow, for a status the monitor estimated from the session file. */
const HOLLOW: Record<Tone, string> = {
  waiting: 'border-[1.5px] border-amber animate-blink-fast',
  busy: 'border-[1.5px] border-work animate-blink',
  idle: 'border-[1.5px] border-ice/80',
  other: 'border-[1.5px] border-muted/60',
};

export const INFERRED_TITLE = 'Status estimated from the session file';

/** The lamp classes of a session's status: filled when the tool reported it, hollow when it was estimated. */
export function lamp(tone: Tone, inferred: boolean): string {
  return inferred ? HOLLOW[tone] : LAMP[tone];
}

export const STATUS_TEXT: Record<Tone, string> = {
  waiting: 'text-amber',
  busy: 'text-work',
  idle: 'text-ice',
  other: 'text-muted',
};

export const STATUS_FILL: Record<Tone, string> = {
  waiting: 'fill-amber',
  busy: 'fill-work',
  idle: 'fill-ice/45',
  other: 'fill-muted/40',
};
