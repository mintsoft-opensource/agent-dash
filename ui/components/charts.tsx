'use client';

import { useId, useState, type PointerEvent, type ReactNode } from 'react';
import { areaPath, smoothPath, type Point } from '@/lib/chart';
import { cx } from './ui';

/**
 * Hand-rolled charts. A series takes its colour from a text colour class (`text-data`), plots stretch to the width
 * of their container, and every chart has a hover tooltip and an `aria-label`. Lines are smooth and 1.5px, areas fade
 * to nothing at the baseline, bars have rounded tops, the grid is a few hairlines.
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

/** The card that follows the pointer over a chart. */
export function ChartTip({ x, children }: { x: number; children: ReactNode }) {
  return (
    <div
      className="pop num pointer-events-none absolute top-0 z-5 max-w-[280px] rounded-md px-2.5 py-1.5 text-2xs leading-[17px] whitespace-nowrap text-fg [&_b]:font-medium"
      style={x > 0.55 ? { right: `${(1 - x) * 100 + 2}%` } : { left: `${x * 100 + 2}%` }}
      role="status"
    >
      {children}
    </div>
  );
}

export function Axis({ labels, className }: { labels: ReactNode[]; className?: string }) {
  return (
    <div className={cx('num mt-1.5 flex justify-between gap-2 text-2xs text-muted', className)} aria-hidden>
      {labels.map((label, index) => <span key={index}>{label}</span>)}
    </div>
  );
}

const PEAK = 'num pointer-events-none absolute top-1 left-0 z-1 text-2xs leading-none text-muted';

/** An id that is safe inside `url(#…)` whatever characters React puts into its ids. */
function useSafeId(): string {
  return useId().replace(/[^a-zA-Z0-9_-]/g, '');
}

/** Hairlines at the top, the quarters and the baseline of a plot. */
function Grid() {
  return (
    <div className="pointer-events-none absolute inset-0" aria-hidden>
      {[0, 25, 50, 75].map((top) => <i key={top} className="absolute inset-x-0 border-t border-line" style={{ top: `${top}%` }} />)}
      <i className="absolute inset-x-0 bottom-0 border-t border-line-strong" />
    </div>
  );
}

/** More columns than this and a bar chart draws its bars edge to edge. */
const DENSE_COLUMNS = 64;

export interface Stack {
  values: number[];
  /** Background class of this part, such as `bg-data`. */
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
  // Many columns leave no room for gaps and rounded tops: the bars touch and read as one silhouette.
  const dense = count > DENSE_COLUMNS;
  return (
    <div className={className}>
      <div className={cx('relative', onPick && 'cursor-pointer')} style={{ height }} {...bind} onClick={() => hover && onPick?.(hover.index)}>
        <Grid />
        {peak && top > 0 && <span className={PEAK}>{peak(top)}</span>}
        <div className="absolute inset-0 grid" style={{ gridTemplateColumns: `repeat(${Math.max(1, count)}, minmax(0, 1fr))` }} role="img" aria-label={ariaLabel}>
          {totals.map((total, index) => {
            const share = top > 0 ? Math.min(1, total / top) : 0;
            return (
              <div key={index} className={cx('flex min-w-0 items-end justify-center transition-colors duration-150', hover?.index === index && 'bg-fg/6')}>
                {total > 0 && (
                  <div className={cx('flex min-w-px flex-col-reverse overflow-hidden', dense ? 'w-full' : 'w-[72%] max-w-9 rounded-t-[4px]')} style={{ height: `max(2px, ${share * 100}%)` }}>
                    {stacks.map((stack, part) => ((stack.values[index] ?? 0) > 0 ? <i key={part} className={cx('block min-h-0', stack.className)} style={{ flex: `${stack.values[index]} 1 0` }} /> : null))}
                  </div>
                )}
              </div>
            );
          })}
        </div>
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
  const id = useSafeId();
  const length = Math.max(0, ...lines.map((line) => line.values.length));
  const columns = Math.max(2, capacity ?? length);
  const offset = columns - length;
  const { hover, bind } = useColumnHover(columns);
  const top = max ?? Math.max(0, ...lines.flatMap((line) => line.values));
  const y = (value: number) => (top > 0 ? 100 - (Math.max(0, Math.min(top, value)) / top) * 100 : 100);
  const x = (index: number) => ((offset + index) / (columns - 1)) * 100;
  const at = hover ? hover.index - offset : -1;
  const inside = at >= 0 && at < length;
  return (
    <div className={className}>
      <div className="relative" style={{ height }} {...bind}>
        <Grid />
        {peak && top > 0 && <span className={PEAK}>{peak(top)}</span>}
        <svg className="absolute inset-0 block size-full overflow-visible" viewBox="0 0 100 100" preserveAspectRatio="none" role="img" aria-label={ariaLabel}>
          {lines.map((line, index) => {
            if (line.values.length < 2) return null;
            const points: Point[] = line.values.map((value, point) => ({ x: x(point), y: y(value) }));
            const gradient = `${id}-area-${index}`;
            return (
              <g key={index} className={line.className}>
                {line.area && (
                  <>
                    <defs>
                      <linearGradient id={gradient} x1="0" y1="0" x2="0" y2="1">
                        <stop offset="0" stopColor="currentColor" stopOpacity="0.3" />
                        <stop offset="1" stopColor="currentColor" stopOpacity="0" />
                      </linearGradient>
                    </defs>
                    <path fill={`url(#${gradient})`} d={areaPath(points, 100)} />
                  </>
                )}
                <path className="fill-none stroke-current" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" vectorEffect="non-scaling-stroke" d={smoothPath(points)} />
              </g>
            );
          })}
          {marks?.map((mark) => mark >= 0 && mark < length && <line key={mark} x1={x(mark)} x2={x(mark)} y1="0" y2="100" className="stroke-pink/80" strokeWidth="1" strokeDasharray="3 3" vectorEffect="non-scaling-stroke" />)}
          {hover && inside && <line x1={x(at)} x2={x(at)} y1="0" y2="100" className="stroke-fg/35" strokeWidth="1" vectorEffect="non-scaling-stroke" />}
        </svg>
        {/* The points under the crosshair, drawn in HTML so they stay round whatever the plot's proportions. */}
        {hover && inside && lines.map((line, index) => (line.values[at] === undefined ? null : (
          <i key={index} className={cx('pointer-events-none absolute size-[7px] -translate-1/2 rounded-full border-[1.5px] border-panel bg-current', line.className)} style={{ left: `${x(at)}%`, top: `${y(line.values[at])}%` }} />
        )))}
        {tip && hover && inside && <ChartTip x={hover.x}>{tip(at)}</ChartTip>}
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
      <div className="grid gap-[3px]" style={{ gridTemplateColumns: `28px repeat(${columns}, minmax(0, 1fr))` }}>
        {rows.map((row, rowIndex) => [
          <span key={`label-${rowIndex}`} className="text-2xs leading-[14px] text-muted">{rowLabels[rowIndex]}</span>,
          ...row.map((value, column) => (
            <i
              key={`${rowIndex}-${column}`}
              className={cx('block h-[14px] rounded-[3px]', value > 0 ? 'bg-data' : 'bg-fg/5', hover?.row === rowIndex && hover.column === column && 'outline outline-1 outline-offset-1 outline-fg/70')}
              style={value > 0 ? { opacity: 0.2 + 0.8 * (value / peak) } : undefined}
              onPointerEnter={() => setHover({ row: rowIndex, column })}
            />
          )),
        ])}
        <span />
        {columnLabels.map((label, column) => <span key={`column-${column}`} className="num overflow-visible text-2xs whitespace-nowrap text-muted" aria-hidden>{label}</span>)}
      </div>
      {hover && <ChartTip x={(hover.column + 0.5) / Math.max(1, columns)}>{tip(hover.row, hover.column, rows[hover.row][hover.column])}</ChartTip>}
    </div>
  );
}

/** A small inline trend without axes: the last `capacity` values, right-aligned. */
export function Spark({ values, capacity, max, height = 18, className, ariaLabel }: { values: number[]; capacity?: number; max?: number; height?: number; className?: string; ariaLabel?: string }) {
  const id = useSafeId();
  const columns = Math.max(2, capacity ?? values.length);
  const offset = columns - values.length;
  const top = max ?? Math.max(1e-9, ...values);
  const points: Point[] = values.map((value, index) => ({ x: ((offset + index) / (columns - 1)) * 100, y: 100 - (Math.max(0, Math.min(top, value)) / top) * 100 }));
  return (
    <svg className={cx('block w-full overflow-visible', className)} style={{ height }} viewBox="0 0 100 100" preserveAspectRatio="none" role={ariaLabel ? 'img' : undefined} aria-label={ariaLabel} aria-hidden={ariaLabel ? undefined : true}>
      {values.length >= 2 && (
        <>
          <defs>
            <linearGradient id={id} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0" stopColor="currentColor" stopOpacity="0.28" />
              <stop offset="1" stopColor="currentColor" stopOpacity="0" />
            </linearGradient>
          </defs>
          <path fill={`url(#${id})`} d={areaPath(points, 100)} />
          <path className="fill-none stroke-current" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" vectorEffect="non-scaling-stroke" d={smoothPath(points)} />
        </>
      )}
    </svg>
  );
}
