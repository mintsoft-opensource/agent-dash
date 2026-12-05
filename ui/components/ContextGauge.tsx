import { contextGauge, contextTitle, type Level } from '@/lib/sessions';
import type { Session } from '@/lib/types';
import { cx } from './ui';

const FILL: Record<Level, string> = { ok: 'bg-fg/55', warn: 'bg-amber', crit: 'bg-red' };
const TEXT: Record<Level, string> = { ok: 'text-muted', warn: 'text-amber', crit: 'text-red' };

/** Context window fill. The number is an estimate from the latest reply's usage, so the tooltip says so. */
export function ContextGauge({ session, bare = false, className }: { session: Pick<Session, 'contextTokens' | 'contextWindow'>; bare?: boolean; className?: string }) {
  const gauge = contextGauge(session);
  if (!gauge) return <span className={cx('block text-muted', className)} title="Context window estimate: no reply read yet">—</span>;
  return (
    <span className={cx('flex items-center gap-1.5', className)} title={contextTitle(gauge)}>
      <span className="relative block h-[5px] min-w-0 flex-1 overflow-hidden rounded-[2px] bg-fg/10">
        <i className={cx('absolute inset-y-0 left-0 transition-[width] duration-500', FILL[gauge.level])} style={{ width: `${gauge.percent}%` }} />
      </span>
      {!bare && <span className={cx('w-[4ch] shrink-0 text-right tabular-nums', TEXT[gauge.level])}>{Math.round(gauge.percent)}%</span>}
    </span>
  );
}
