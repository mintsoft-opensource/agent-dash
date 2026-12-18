import { tokens, usd } from '@/lib/format';
import type { Summary } from '@/lib/sessions';
import type { SystemSample } from '@/lib/system';
import { cacheTokens, freshTokens, type UsageOverview } from '@/lib/usage';
import { SystemStrip } from './SystemStrip';
import { Icon } from './icons';
import { LAMP } from './status';
import { Skeleton, caption, cx } from './ui';

function headline(summary: Summary): { text: string; tone: 'waiting' | 'busy' | 'idle' | 'none' } {
  if (summary.total === 0) return { text: 'No sessions', tone: 'none' };
  if (summary.waiting) return { text: `${summary.waiting} need${summary.waiting === 1 ? 's' : ''} input${summary.busy ? ` · ${summary.busy} working` : ''}`, tone: 'waiting' };
  if (summary.busy) return { text: `${summary.busy} working${summary.idle ? ` · ${summary.idle} idle` : ''}`, tone: 'busy' };
  return { text: `${summary.idle || summary.total} idle`, tone: 'idle' };
}

const HEAD_TONE = {
  waiting: [LAMP.waiting, 'text-amber'],
  busy: [LAMP.busy, 'text-work'],
  idle: [LAMP.idle, 'text-fg'],
  none: [LAMP.other, 'text-muted'],
} as const;
const ESTIMATE = 'Estimate at API prices; subscription plans are billed differently';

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
const CARD = 'panel flex min-w-0 flex-col justify-center px-3.5 py-2';

interface Stat {
  label: string;
  /** `null` while the usage index has not answered yet. */
  value: string | null;
  /** A quieter word next to the value, such as "est." for a cost. */
  note?: string;
  title: string;
  tint?: string;
}

export function StatusStrip({ summary, overview, system, budgetTone = 'ok', budgetTitle, muted = null }: Props) {
  const head = headline(summary);
  const today = overview?.today ?? null;
  const block = overview?.block ?? null;
  const stats: Stat[] = [
    { label: 'Today', value: today ? usd(today.cost, today.costPartial) : null, note: 'est.', title: budgetTitle ?? `Every session today, running or ended. ${ESTIMATE}`, tint: BUDGET_TEXT[budgetTone] },
    { label: 'Fresh', value: today ? tokens(freshTokens(today.usage)) : null, title: 'Input and output tokens today' },
    { label: 'Cache', value: today ? tokens(cacheTokens(today.usage)) : null, title: 'Cache read and cache write tokens today' },
    { label: 'Burn', value: block?.burnPerHour != null ? `${usd(block.burnPerHour)}/h` : '—', note: block?.burnPerHour != null ? 'est.' : undefined, title: block ? `Estimated cost per hour in the current 5-hour block (est. ${usd(block.cost, block.costPartial)} so far)` : 'No activity in the current 5-hour block' },
    { label: 'Running', value: tokens(summary.tokens), note: `est. ${usd(summary.cost, summary.costPartial)}`, title: `Tokens and estimated cost of the ${summary.total} running session${summary.total === 1 ? '' : 's'} since they started` },
  ];
  return (
    <div className="flex flex-wrap items-stretch gap-2">
      <div className={cx(CARD, 'gap-0.5')}>
        <div className="flex items-center gap-2.5">
          <span className={cx('size-2.5 shrink-0 rounded-full', HEAD_TONE[head.tone][0])} />
          <b className={cx('text-base font-semibold whitespace-nowrap', HEAD_TONE[head.tone][1])}>{head.text}</b>
        </div>
        {muted && <span className="flex items-center gap-1.5 text-2xs whitespace-nowrap text-muted" title="Notifications are paused. Resume them from the tray menu, the settings or the command palette."><Icon name="bell-off" size={12} />Notifications paused</span>}
      </div>
      {stats.map((stat) => (
        <div key={stat.label} className={cx(CARD, 'flex-[1_0_auto] whitespace-nowrap')} title={stat.title}>
          <span className={caption}>{stat.label}</span>
          <span className={cx('num flex items-baseline gap-1.5 text-base', stat.tint)}>
            {stat.value === null ? <Skeleton className="my-[5px] h-3 w-14" /> : <span>{stat.value}</span>}
            {stat.note && stat.value !== null && <span className="text-2xs text-muted">{stat.note}</span>}
          </span>
        </div>
      ))}
      {/* Takes the rest of the row when it has room, else a row of its own, so the sparklines always have space. */}
      {system && <div className={cx(CARD, 'flex-[6_1_440px]')}><SystemStrip history={system} /></div>}
    </div>
  );
}
