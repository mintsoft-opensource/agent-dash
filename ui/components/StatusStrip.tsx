import { tokens, usd } from '@/lib/format';
import type { Summary } from '@/lib/sessions';
import { caption, cx } from './ui';

function headline(summary: Summary): { text: string; tone: 'waiting' | 'busy' | 'idle' | 'none' } {
  if (summary.total === 0) return { text: 'NO SESSIONS', tone: 'none' };
  if (summary.waiting) return { text: `${summary.waiting} NEED${summary.waiting === 1 ? 'S' : ''} INPUT${summary.busy ? ` · ${summary.busy} WORKING` : ''}`, tone: 'waiting' };
  if (summary.busy) return { text: `${summary.busy} WORKING${summary.idle ? ` · ${summary.idle} IDLE` : ''}`, tone: 'busy' };
  return { text: `${summary.idle || summary.total} IDLE`, tone: 'idle' };
}

const HEAD_TONE = {
  waiting: ['animate-blink-fast bg-amber shadow-[0_0_10px_var(--color-amber)]', 'text-amber'],
  busy: ['animate-blink bg-phosphor shadow-[0_0_10px_var(--color-phosphor)]', 'text-phosphor'],
  idle: ['bg-ice', 'text-ice'],
  none: ['bg-muted', 'text-muted'],
} as const;

export function StatusStrip({ summary }: { summary: Summary }) {
  const head = headline(summary);
  const stats: [string, string, string?][] = [
    ['SESSIONS', String(summary.total)],
    ['TOKENS', tokens(summary.tokens)],
    ['EST. COST', usd(summary.cost, summary.costPartial), 'API list prices; subscription plans are billed differently'],
  ];
  return (
    <div className="flex flex-wrap items-center gap-x-7 gap-y-2 rounded-lg border border-line bg-panel px-4 py-2.5">
      <div className="flex items-center gap-3">
        <span className={cx('size-3 rounded-full', HEAD_TONE[head.tone][0])} />
        <b className={cx('font-display text-base tracking-[0.2em]', HEAD_TONE[head.tone][1])}>{head.text}</b>
      </div>
      {stats.map(([label, value, title]) => (
        <div key={label} className="flex items-baseline gap-2" title={title}>
          <span className={caption}>{label}</span>
          <span className="text-[13px] tabular-nums">{value}</span>
        </div>
      ))}
    </div>
  );
}
