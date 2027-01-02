import { agentShort } from '@/lib/agents';
import { tokens, usd } from '@/lib/format';
import { worstLimit, type LimitLine } from '@/lib/notify';
import { headline, type Summary } from '@/lib/sessions';
import type { SystemSample } from '@/lib/system';
import { cacheTokens, freshTokens, type UsageOverview } from '@/lib/usage';
import { SystemStrip } from './SystemStrip';
import { Icon } from './icons';
import { LAMP } from './status';
import { Skeleton, caption, cx } from './ui';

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
  /** The usage index did not answer: the numbers of today are unknown, not on their way. */
  failed?: string | null;
  /** A narrow window: what needs an answer and what it costs, in one row, so the detail keeps its height. */
  narrow?: boolean;
  /** The plan limits the CLIs last reported. */
  limits?: LimitLine[];
  /** The list shows only the sessions that need the user. */
  needing?: boolean;
  onNeeding?: () => void;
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

export function StatusStrip({ summary, overview, system, budgetTone = 'ok', budgetTitle, muted = null, failed = null, narrow = false, limits = [], needing = false, onNeeding }: Props) {
  const head = headline(summary);
  const today = overview?.today ?? null;
  const burn = overview?.burnPerHour ?? null;
  const limit = worstLimit(limits);
  const asks = summary.waiting + summary.quiet > 0;
  const unknown = failed ? '—' : null;
  const all: Stat[] = [
    { label: 'Today', value: today ? usd(today.cost, today.costPartial) : unknown, note: today ? 'est.' : undefined, title: !today && failed ? `The usage index did not answer: ${failed}` : `${budgetTitle ? `${budgetTitle}\n` : ''}Every session today, running or ended, from the usage index (read about once a minute). ${ESTIMATE}`, tint: BUDGET_TEXT[budgetTone] },
    { label: 'Fresh', value: today ? tokens(freshTokens(today.usage)) : unknown, title: 'Input and output tokens today' },
    { label: 'Cache', value: today ? tokens(cacheTokens(today.usage)) : unknown, title: 'Cache read and cache write tokens today' },
    { label: 'Burn', value: burn !== null ? `${usd(burn)}/h` : '—', note: burn !== null ? 'est.' : undefined, title: burn !== null ? `Estimated cost per hour, summed over each CLI's current 5-hour block. ${ESTIMATE}` : 'No CLI has an active 5-hour block' },
    ...(limit ? [{ label: 'Limit', value: `${Math.round(limit.usedPercent ?? 0)}%`, note: `${agentShort(limit.agent)} ${limit.window}`, title: `${limits.map((line) => line.text).join('\n')}\nAs last reported by the CLI; it changes only when the CLI answers.`, tint: BUDGET_TEXT[limit.level] }] : []),
    { label: 'Running', value: usd(summary.cost, summary.costPartial), note: `est. · ${tokens(summary.tokens)}`, title: `Estimated cost and tokens of the ${summary.total} running session${summary.total === 1 ? '' : 's'} since they started` },
  ];
  const stats = narrow ? all.filter((stat) => stat.label === 'Today' || stat.label === 'Burn') : all;
  return (
    <div className={cx('flex shrink-0 items-stretch gap-2', !narrow && 'flex-wrap')}>
      <div className={cx(CARD, 'gap-0.5')}>
        <button
          type="button"
          className={cx('-mx-1.5 flex items-center gap-2.5 rounded-sm px-1.5 transition-colors duration-150', asks && 'cursor-pointer hover:bg-fg/6', needing && 'bg-phosphor/10 inset-ring inset-ring-phosphor/30')}
          disabled={!asks}
          aria-pressed={needing}
          onClick={onNeeding}
          title={asks ? (needing ? 'Show every session again' : 'Show only the sessions that need you (n jumps to the next one)') : undefined}
        >
          <span className={cx('size-2.5 shrink-0 rounded-full', HEAD_TONE[head.tone][0])} />
          <b className={cx('text-base font-semibold whitespace-nowrap', HEAD_TONE[head.tone][1])}>{head.text}</b>
        </button>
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
      {system && !narrow && <div className={cx(CARD, 'flex-[6_1_440px]')}><SystemStrip history={system} /></div>}
    </div>
  );
}
