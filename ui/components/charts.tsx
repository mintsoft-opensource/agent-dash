'use client';

import { useState, type PointerEvent, type ReactNode } from 'react';
import { cx } from './ui';

/**
 * Hand-rolled SVG charts in the phosphor style. A series takes its color from a text color class (`text-phosphor`),
 * plots stretch to the width of their container, and every chart has a hover tooltip and an `aria-label`.
 */

export interface Hover {
  index: number;
  /** Pointer position across the plot, 0 to 1. */
  x: number;
}

/** Which of `count` evenly spread columns the pointer is over. */
export function useColumnHover(count: number) {
  const [hover, setHover] = useState<Hover | null>(null);
  const bind = {
    onPointerMove: (event: PointerEvent<HTMLElement>) => {
      const box = event.currentTarget.getBoundingClientRect();
      if (count === 0 || box.width === 0) return setHover(null);
      const x = Math.max(0, Math.min(1, (event.clientX - box.left) / box.width));
      setHover({ index: Math.min(count - 1, Math.floor(x * count)), x });
    },
    onPointerLeave: () => setHover(null),
  };
  return { hover, bind };
}

export function ChartTip({ x, children }: { x: number; children: ReactNode }) {
  return (
    <div
      className="pointer-events-none absolute top-0 z-5 max-w-[260px] rounded-[5px] border border-line-strong bg-surface px-2 py-1 text-[10.5px] leading-snug whitespace-nowrap text-fg shadow-lg tabular-nums"
      style={x > 0.55 ? { right: `${(1 - x) * 100 + 2}%` } : { left: `${x * 100 + 2}%` }}
      role="status"
    >
      {children}
    </div>
  );
}

export function Axis({ labels, className }: { labels: ReactNode[]; className?: string }) {
  return (
    <div className={cx('mt-1 flex justify-between gap-2 text-[9.5px] text-muted tabular-nums', className)} aria-hidden>
      {labels.map((label, index) => <span key={index}>{label}</span>)}
    </div>
  );
}

export interface Stack {
  values: number[];
  /** Fill class of this part, such as `fill-phosphor`. */
  className: string;
}

interface BarChartProps {
  /** One or more parts per column, drawn bottom first. */
  stacks: Stack[];
  tip: (index: number) => ReactNode;
  ariaLabel: string;
  height?: number;
  /** Fixed top of the scale; the tallest column otherwise. */
  max?: number;
  /** Label of the top of the scale. */
  peak?: (max: number) => ReactNode;
  axis?: ReactNode[];
  className?: string;
  onPick?: (index: number) => void;
}

export function BarChart({ stacks, tip, ariaLabel, height = 120, max, peak, axis, className, onPick }: BarChartProps) {
  const count = stacks[0]?.values.length ?? 0;
  const { hover, bind } = useColumnHover(count);
  const totals = Array.from({ length: count }, (_, index) => stacks.reduce((sum, stack) => sum + (stack.values[index] ?? 0), 0));
  const top = max ?? Math.max(0, ...totals);
  const scale = top > 0 ? 100 / top : 0;
  return (
    <div className={className}>
      <div className="relative" style={{ height }} {...bind} onClick={() => hover && onPick?.(hover.index)}>
        {peak && top > 0 && <span className="absolute top-0 left-0 text-[9.5px] text-muted tabular-nums">{peak(top)}</span>}
        <svg className="block size-full overflow-visible" viewBox={`0 0 ${Math.max(1, count)} 100`} preserveAspectRatio="none" role="img" aria-label={ariaLabel}>
          <line x1="0" x2={count} y1="0" y2="0" className="stroke-line" strokeWidth="1" strokeDasharray="2 3" vectorEffect="non-scaling-stroke" />
          {hover && <rect x={hover.index} y="0" width="1" height="100" className="fill-fg/7" />}
          {totals.map((_, index) => {
            let base = 100;
            return stacks.map((stack, part) => {
              const size = Math.min(100, (stack.values[index] ?? 0) * scale);
              base -= size;
              return size > 0 ? <rect key={`${index}-${part}`} x={index + 0.14} y={Math.max(0, base)} width={0.72} height={size} className={stack.className} /> : null;
            });
          })}
          <line x1="0" x2={count} y1="100" y2="100" className="stroke-line-strong" strokeWidth="1" vectorEffect="non-scaling-stroke" />
        </svg>
        {hover && <ChartTip x={hover.x}>{tip(hover.index)}</ChartTip>}
      </div>
      {axis && <Axis labels={axis} />}
    </div>
  );
}

export interface Line {
  values: number[];
  /** Text color class; the line and its area take the color from it. */
  className: string;
  /** Fill the area under the line. */
  area?: boolean;
}

interface LineChartProps {
  lines: Line[];
  tip?: (index: number) => ReactNode;
  ariaLabel: string;
  height?: number;
  max?: number;
  /** Number of columns the plot is laid out for; shorter histories are drawn at the right edge. */
  capacity?: number;
  peak?: (max: number) => ReactNode;
  axis?: ReactNode[];
  className?: string;
  /** Columns to mark with a dashed vertical line, such as the compactions on a context chart. */
  marks?: number[];
}

export function LineChart({ lines, tip, ariaLabel, height = 96, max, capacity, peak, axis, className, marks }: LineChartProps) {
  const length = Math.max(0, ...lines.map((line) => line.values.length));
  const columns = Math.max(2, capacity ?? length);
  const offset = columns - length;
  const { hover, bind } = useColumnHover(columns);
  const top = max ?? Math.max(0, ...lines.flatMap((line) => line.values));
  const y = (value: number) => (top > 0 ? 100 - (Math.max(0, Math.min(top, value)) / top) * 100 : 100);
  const x = (index: number) => ((offset + index) / (columns - 1)) * 100;
  const at = hover ? hover.index - offset : -1;
  return (
    <div className={className}>
      <div className="relative" style={{ height }} {...bind}>
        {peak && top > 0 && <span className="absolute top-0 left-0 text-[9.5px] text-muted tabular-nums">{peak(top)}</span>}
        <svg className="block size-full overflow-visible" viewBox="0 0 100 100" preserveAspectRatio="none" role="img" aria-label={ariaLabel}>
          <line x1="0" x2="100" y1="0" y2="0" className="stroke-line" strokeWidth="1" strokeDasharray="2 3" vectorEffect="non-scaling-stroke" />
          <line x1="0" x2="100" y1="50" y2="50" className="stroke-line" strokeWidth="1" strokeDasharray="2 3" vectorEffect="non-scaling-stroke" />
          {lines.map((line, index) => {
            if (line.values.length < 2) return null;
            const points = line.values.map((value, point) => `${x(point).toFixed(2)},${y(value).toFixed(2)}`);
            return (
              <g key={index} className={line.className}>
                {line.area && <path className="fill-current opacity-15" d={`M${x(0).toFixed(2)},100 L${points.join(' L')} L100,100 Z`} />}
                <polyline className="fill-none stroke-current" strokeWidth="1.4" strokeLinejoin="round" vectorEffect="non-scaling-stroke" points={points.join(' ')} />
              </g>
            );
          })}
          {marks?.map((mark) => mark >= 0 && mark < length && <line key={mark} x1={x(mark)} x2={x(mark)} y1="0" y2="100" className="stroke-pink/80" strokeWidth="1" strokeDasharray="3 3" vectorEffect="non-scaling-stroke" />)}
          {hover && at >= 0 && at < length && <line x1={x(at)} x2={x(at)} y1="0" y2="100" className="stroke-fg/40" strokeWidth="1" vectorEffect="non-scaling-stroke" />}
          <line x1="0" x2="100" y1="100" y2="100" className="stroke-line-strong" strokeWidth="1" vectorEffect="non-scaling-stroke" />
        </svg>
        {tip && hover && at >= 0 && at < length && <ChartTip x={hover.x}>{tip(at)}</ChartTip>}
      </div>
      {axis && <Axis labels={axis} />}
    </div>
  );
}

interface HeatmapProps {
  /** `rows[row][column]`; every row has the same length. */
  rows: number[][];
  rowLabels: string[];
  /** A label per column; empty strings leave a column unlabelled. */
  columnLabels: string[];
  tip: (row: number, column: number, value: number) => string;
  ariaLabel: string;
  className?: string;
}

export function Heatmap({ rows, rowLabels, columnLabels, tip, ariaLabel, className }: HeatmapProps) {
  const [hover, setHover] = useState<{ row: number; column: number } | null>(null);
  const columns = rows[0]?.length ?? 0;
  const peak = Math.max(0, ...rows.flat());
  return (
    <div className={cx('relative', className)} role="img" aria-label={ariaLabel} onPointerLeave={() => setHover(null)}>
      <div className="grid gap-[2px]" style={{ gridTemplateColumns: `4ch repeat(${columns}, minmax(0, 1fr))` }}>
        {rows.map((row, rowIndex) => [
          <span key={`label-${rowIndex}`} className="text-[9.5px] leading-[14px] text-muted">{rowLabels[rowIndex]}</span>,
          ...row.map((value, column) => (
            <i
              key={`${rowIndex}-${column}`}
              className={cx('block h-[14px] rounded-[2px]', value > 0 ? 'bg-phosphor' : 'bg-fg/5', hover?.row === rowIndex && hover.column === column && 'outline outline-1 outline-fg/70')}
              style={value > 0 ? { opacity: 0.18 + 0.82 * (value / peak) } : undefined}
              onPointerEnter={() => setHover({ row: rowIndex, column })}
            />
          )),
        ])}
        <span />
        {columnLabels.map((label, column) => <span key={`column-${column}`} className="overflow-visible text-[9px] whitespace-nowrap text-muted tabular-nums" aria-hidden>{label}</span>)}
      </div>
      {hover && <ChartTip x={(hover.column + 0.5) / Math.max(1, columns)}>{tip(hover.row, hover.column, rows[hover.row][hover.column])}</ChartTip>}
    </div>
  );
}

/** A small inline trend without axes: the last `capacity` values, right-aligned. */
export function Spark({ values, capacity, max, height = 18, className, ariaLabel }: { values: number[]; capacity?: number; max?: number; height?: number; className?: string; ariaLabel?: string }) {
  const columns = Math.max(2, capacity ?? values.length);
  const offset = columns - values.length;
  const top = max ?? Math.max(1e-9, ...values);
  const points = values.map((value, index) => `${(((offset + index) / (columns - 1)) * 100).toFixed(2)},${(100 - (Math.max(0, Math.min(top, value)) / top) * 100).toFixed(2)}`);
  return (
    <svg className={cx('block w-full overflow-visible', className)} style={{ height }} viewBox="0 0 100 100" preserveAspectRatio="none" role={ariaLabel ? 'img' : undefined} aria-label={ariaLabel} aria-hidden={ariaLabel ? undefined : true}>
      {values.length >= 2 && (
        <>
          <path className="fill-current opacity-15" d={`M${points[0].split(',')[0]},100 L${points.join(' L')} L100,100 Z`} />
          <polyline className="fill-none stroke-current" strokeWidth="1.3" strokeLinejoin="round" vectorEffect="non-scaling-stroke" points={points.join(' ')} />
        </>
      )}
    </svg>
  );
}
