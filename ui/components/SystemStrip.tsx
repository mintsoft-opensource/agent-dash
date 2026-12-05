'use client';

import type { ReactNode } from 'react';
import { bytesPair, cpuSeries, LOAD_TEXT, loadLevel, memorySeries, peak, percent, rate, rxSeries, txSeries, type SystemSample } from '@/lib/system';
import { Spark } from './charts';
import { caption, cx } from './ui';

const GLOW = '[&_polyline]:drop-shadow-[0_0_3px_currentColor]';
const STRIP_SAMPLES = 60;

function Item({ label, spark, children, className }: { label: string; spark: ReactNode; children: ReactNode; className?: string }) {
  return (
    <div className={cx('flex min-w-0 items-center gap-2', className)}>
      <span className={caption}>{label}</span>
      <span className={cx('w-14 shrink-0 @max-[480px]:hidden', GLOW)}>{spark}</span>
      <span className="truncate text-[11.5px] tabular-nums">{children}</span>
    </div>
  );
}

/** Compact machine load for a header strip. Place it as a flex item; it is its own size container. */
export function SystemStrip({ history }: { history: SystemSample[] }) {
  const last = history[history.length - 1];
  if (!last || history.length < 2) {
    return (
      <div className="flex h-[30px] min-w-0 flex-1 items-center gap-2" role="status">
        <span className={caption}>SYSTEM</span>
        <span className="text-[11px] text-muted">collecting…</span>
      </div>
    );
  }
  const recent = history.slice(-STRIP_SAMPLES);
  const memory = percent(last.memoryUsed, last.memoryTotal);
  const rx = rxSeries(recent);
  const tx = txSeries(recent);
  const netTop = Math.max(1024, peak(rx), peak(tx));
  return (
    <div className="@container h-[30px] min-w-0 flex-1">
      <div className="flex h-full min-w-0 items-center gap-x-5">
        <Item label="CPU" spark={<Spark values={cpuSeries(recent)} capacity={STRIP_SAMPLES} max={100} className="text-phosphor" ariaLabel={`CPU ${Math.round(last.cpu)}%`} />}>
          <span className={LOAD_TEXT[loadLevel(last.cpu)]}>{Math.round(last.cpu)}%</span>
        </Item>
        <Item
          label="MEM"
          className="@max-[300px]:hidden"
          spark={<Spark values={memorySeries(recent)} capacity={STRIP_SAMPLES} max={100} className="text-ice" ariaLabel={`Memory ${Math.round(memory)}% used`} />}
        >
          <span className={LOAD_TEXT[loadLevel(memory)]}>{Math.round(memory)}%</span>
          <span className="ml-1.5 text-muted @max-[560px]:hidden">{bytesPair(last.memoryUsed, last.memoryTotal)}</span>
        </Item>
        <Item
          label="NET"
          className="@max-[700px]:hidden"
          spark={
            <span className="relative block">
              <Spark values={rx} capacity={STRIP_SAMPLES} max={netTop} className="text-work" ariaLabel={`Network down ${rate(last.netRxPerSec)}`} />
              <Spark values={tx} capacity={STRIP_SAMPLES} max={netTop} className="absolute inset-0 text-pink" ariaLabel={`Network up ${rate(last.netTxPerSec)}`} />
            </span>
          }
        >
          <span className="text-work">↓</span>{rate(last.netRxPerSec)} <span className="text-pink">↑</span>{rate(last.netTxPerSec)}
        </Item>
      </div>
    </div>
  );
}
