import { TAPE_WINDOW_MS, tapeSegments, tapeSummary, type Span } from '@/lib/tape';
import { STATUS_FILL } from './status';
import { cx } from './ui';

/** The last hour of a session as colored segments: working, idle, needs input. Blank where the app had not seen it yet. */
export function TurnTape({ spans, now, height = 4, className }: { spans: Span[]; now: number; height?: number; className?: string }) {
  const summary = tapeSummary(spans, now, TAPE_WINDOW_MS);
  return (
    <svg className={cx('block w-full overflow-hidden rounded-full', className)} style={{ height }} viewBox="0 0 100 1" preserveAspectRatio="none" role="img" aria-label={summary}>
      <title>{summary}</title>
      <rect width="100" height="1" className="fill-fg/8" />
      {tapeSegments(spans, now, TAPE_WINDOW_MS).map((segment, index) => (
        <rect key={index} x={segment.start * 100} width={Math.max(0.4, (segment.end - segment.start) * 100)} height="1" className={STATUS_FILL[segment.tone]} />
      ))}
    </svg>
  );
}
