'use client';

import type { ReactNode } from 'react';
import { bytesPair, cpuSeries, LOAD_TEXT, loadLevel, memorySeries, peak, percent, rate, rxSeries, txSeries, type SystemSample } from '@/lib/system';
import { Spark } from './charts';
import { caption, cx } from './ui';

const STRIP_SAMPLES = 60;

/** One reading: the label above, the figure and its trend below, like the stat cards next to it. */
function Item({ label, spark, children, className }: { label: string; spark: ReactNode; children: ReactNode; className?: string }) {
  return (
    <div className={cx('grid min-w-0', className)}>
      <span className={caption}>{label}</span>
      <div className="flex min-w-0 items-center gap-3">
        <span className="num shrink-0 text-base whitespace-nowrap">{children}</span>
        <span className="max-w-[120px] min-w-0 flex-1 @max-[420px]:hidden">{spark}</span>
      </div>
    </div>
  );
}

/** Compact machine load for the summary strip. Place it as a flex item; it is its own size container. */
export function SystemStrip({ history }: { history: SystemSample[] }) {
  const last = history[history.length - 1];
  if (!last || history.length < 2) {
    return (
      <div className="grid min-w-0 flex-1" role="status">
        <span className={caption}>System</span>
        <span className="text-base text-muted">Collecting…</span>
      </div>
    );
  }
  const recent = history.slice(-STRIP_SAMPLES);
  const memory = percent(last.memoryUsed, last.memoryTotal);
  const rx = rxSeries(recent);
  const tx = txSeries(recent);
  const netTop = Math.max(1024, peak(rx), peak(tx));
  return (
    <div className="@container min-w-0 flex-1">
      <div className="grid min-w-0 grid-cols-[1fr_1.3fr_1.6fr] items-center gap-x-6 @max-[620px]:grid-cols-2 @max-[300px]:grid-cols-1">
        <Item label="CPU" spark={<Spark values={cpuSeries(recent)} capacity={STRIP_SAMPLES} max={100} className="text-data" ariaLabel={`CPU ${Math.round(last.cpu)}%`} />}>
          <span className={LOAD_TEXT[loadLevel(last.cpu)]}>{Math.round(last.cpu)}%</span>
        </Item>
        <Item
          label="Mem"
          className="@max-[300px]:hidden"
          spark={<Spark values={memorySeries(recent)} capacity={STRIP_SAMPLES} max={100} className="text-ice" ariaLabel={`Memory ${Math.round(memory)}% used`} />}
        >
          <span className={LOAD_TEXT[loadLevel(memory)]}>{Math.round(memory)}%</span>
          <span className="ml-2 text-xs text-muted @max-[760px]:hidden">{bytesPair(last.memoryUsed, last.memoryTotal)}</span>
        </Item>
        <Item
          label="Net"
          className="@max-[620px]:hidden"
          spark={
            <span className="relative block">
              <Spark values={rx} capacity={STRIP_SAMPLES} max={netTop} className="text-work" ariaLabel={`Network down ${rate(last.netRxPerSec)}`} />
              <Spark values={tx} capacity={STRIP_SAMPLES} max={netTop} className="absolute inset-0 text-pink" ariaLabel={`Network up ${rate(last.netTxPerSec)}`} />
            </span>
          }
        >
          <span className="text-sm"><span className="text-work">↓</span>{rate(last.netRxPerSec)} <span className="text-pink">↑</span>{rate(last.netTxPerSec)}</span>
        </Item>
      </div>
    </div>
  );
}
