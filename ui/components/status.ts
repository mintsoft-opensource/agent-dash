import type { Tone } from '@/lib/sessions';

/** Blue stays for selection and the live lamp, amber for sessions that need input; working has its own tone. */
export const LAMP: Record<Tone, string> = {
  waiting: 'bg-amber shadow-[0_0_10px_var(--color-amber)] animate-blink-fast',
  busy: 'bg-work shadow-[0_0_8px_var(--color-work)] animate-blink',
  idle: 'bg-ice/80',
  other: 'bg-muted/60',
};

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
