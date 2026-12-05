import { tokens, usd } from '@/lib/format';
import type { Summary } from '@/lib/sessions';
import type { SystemSample } from '@/lib/system';
import { cacheTokens, freshTokens, type UsageOverview } from '@/lib/usage';
import { SystemStrip } from './SystemStrip';
import { Icon } from './icons';
import { caption, cx } from './ui';

function headline(summary: Summary): { text: string; tone: 'waiting' | 'busy' | 'idle' | 'none' } {
  if (summary.total === 0) return { text: 'NO SESSIONS', tone: 'none' };
  if (summary.waiting) return { text: `${summary.waiting} NEED${summary.waiting === 1 ? 'S' : ''} INPUT${summary.busy ? ` · ${summary.busy} WORKING` : ''}`, tone: 'waiting' };
  if (summary.busy) return { text: `${summary.busy} WORKING${summary.idle ? ` · ${summary.idle} IDLE` : ''}`, tone: 'busy' };
  return { text: `${summary.idle || summary.total} IDLE`, tone: 'idle' };
}

const HEAD_TONE = {
  waiting: ['animate-blink-fast bg-amber shadow-[0_0_10px_var(--color-amber)]', 'text-amber'],
  busy: ['animate-blink bg-work shadow-[0_0_10px_var(--color-work)]', 'text-work'],
  idle: ['bg-ice', 'text-ice'],
  none: ['bg-muted', 'text-muted'],
} as const;
const ESTIMATE = 'Estimate at Anthropic API list prices; subscription plans are billed differently';

interface Props {
  summary: Summary;
  /** Today's totals and the current 5-hour block from the usage index; `null` until it answered. */
  overview: UsageOverview | null;
  /** System samples for the CPU, memory and network strip; `null` hides it. */
  system: SystemSample[] | null;
  /** Tint for today's cost when a daily budget is set. */
  budgetTone?: 'ok' | 'warn' | 'crit';
  budgetTitle?: string;
  /** Set while notifications are held back, so the strip says so. */
  muted?: 'paused' | null;
}

const BUDGET_TEXT = { ok: '', warn: 'text-amber', crit: 'text-red' } as const;

export function StatusStrip({ summary, overview, system, budgetTone = 'ok', budgetTitle, muted = null }: Props) {
  const head = headline(summary);
  const today = overview?.today ?? null;
  const block = overview?.block ?? null;
  const stats: [string, string, string, string?][] = [
    ['TODAY', today ? `est. ${usd(today.cost, today.costPartial)}` : '…', budgetTitle ?? `Every session today, running or ended. ${ESTIMATE}`, BUDGET_TEXT[budgetTone]],
    ['FRESH', today ? tokens(freshTokens(today.usage)) : '…', 'Input and output tokens today'],
    ['CACHE', today ? tokens(cacheTokens(today.usage)) : '…', 'Cache read and cache write tokens today'],
    ['BURN', block?.burnPerHour != null ? `${usd(block.burnPerHour)}/h` : '—', block ? `Estimated cost per hour in the current 5-hour block (est. ${usd(block.cost, block.costPartial)} so far)` : 'No activity in the current 5-hour block'],
    ['RUNNING', `${tokens(summary.tokens)} · est. ${usd(summary.cost, summary.costPartial)}`, `Tokens and estimated cost of the ${summary.total} running session${summary.total === 1 ? '' : 's'} since they started`],
  ];
  return (
    <div className="@container flex flex-wrap items-center gap-x-6 gap-y-2 rounded-lg border border-line bg-panel px-4 py-2">
      <div className="flex items-center gap-3">
        <span className={cx('size-3 rounded-full', HEAD_TONE[head.tone][0])} />
        <b className={cx('font-display text-[15px] tracking-[0.2em] whitespace-nowrap', HEAD_TONE[head.tone][1])}>{head.text}</b>
      </div>
      {stats.map(([label, value, title, tint]) => (
        <div key={label} className="flex items-baseline gap-2 whitespace-nowrap" title={title}>
          <span className={caption}>{label}</span>
          <span className={cx('text-[12.5px] tabular-nums', tint)}>{value}</span>
        </div>
      ))}
      {muted && <span className="flex items-center gap-1.5 rounded-[3px] bg-fg/7 px-1.5 py-[2px] text-[9.5px] tracking-[0.18em] whitespace-nowrap text-muted" title="Notifications are paused. Resume them from the tray menu, the settings or the command palette."><Icon name="bell-off" size={12} />NOTIFICATIONS PAUSED</span>}
      {/* Takes the rest of the row when 720px are free, else a row of its own, so the sparklines always have room. */}
      {system && <div className="flex min-w-0 flex-[1_1_720px]"><SystemStrip history={system} /></div>}
    </div>
  );
}
