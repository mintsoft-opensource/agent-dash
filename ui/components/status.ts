import type { Tone } from '@/lib/sessions';

export const LAMP: Record<Tone, string> = {
  waiting: 'bg-amber shadow-[0_0_10px_var(--color-amber)] animate-blink-fast',
  busy: 'bg-phosphor shadow-[0_0_8px_var(--color-phosphor)] animate-blink',
  idle: 'bg-ice shadow-[0_0_6px_var(--color-ice)]',
  other: 'bg-muted/60',
};

export const STATUS_TEXT: Record<Tone, string> = {
  waiting: 'text-amber',
  busy: 'text-phosphor',
  idle: 'text-ice',
  other: 'text-muted',
};
