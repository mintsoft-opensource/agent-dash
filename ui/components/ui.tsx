import { useEffect, useRef, useState } from 'react';
import type { KeyboardEvent, MouseEvent, PointerEvent, ReactNode } from 'react';
import { nextFocusIndex } from '../lib/focus';
import { Chevron } from './icons';

export type Tone = 'ok' | 'warn' | 'crit';

export function cx(...parts: (string | false | null | undefined)[]): string {
  return parts.filter(Boolean).join(' ');
}

export const TONE_TEXT: Record<Tone, string> = { ok: '', warn: 'text-amber', crit: 'text-red' };
const TONE_FILL: Record<Tone, string> = { ok: 'bg-data', warn: 'bg-amber', crit: 'bg-red' };

/** How fast a control answers the pointer; `data-motion='reduce'` switches every transition off. */
const EASE = 'transition-[color,background-color,border-color,box-shadow,opacity,transform] duration-150 ease-out';

type ButtonVariant = 'primary' | 'secondary' | 'ghost' | 'danger' | 'warn';
type ButtonSize = 'md' | 'sm';
const BUTTON_VARIANT: Record<ButtonVariant, string> = {
  // The accent is a tint, not a block of blue: saturated blue stays with what is selected or live.
  primary: 'bg-phosphor/14 text-phosphor inset-ring inset-ring-phosphor/35 enabled:hover:bg-phosphor/22 enabled:active:bg-phosphor/28',
  secondary: 'bg-fg/6 text-fg inset-ring inset-ring-line enabled:hover:bg-fg/10 enabled:active:bg-fg/14',
  ghost: 'text-soft enabled:hover:bg-fg/7 enabled:hover:text-fg enabled:active:bg-fg/11',
  danger: 'bg-red/12 text-red inset-ring inset-ring-red/30 enabled:hover:bg-red/20 enabled:active:bg-red/26',
  warn: 'bg-amber/12 text-amber inset-ring inset-ring-amber/30 enabled:hover:bg-amber/20 enabled:active:bg-amber/26',
};
const BUTTON_SIZE: Record<ButtonSize, string> = { md: 'h-7 px-2.5 text-xs', sm: 'h-6 px-2 text-2xs' };

export function button(variant: ButtonVariant = 'secondary', size: ButtonSize = 'md'): string {
  return cx(
    'inline-flex shrink-0 cursor-pointer items-center justify-center gap-1.5 rounded-sm font-medium whitespace-nowrap select-none',
    'enabled:active:translate-y-px disabled:cursor-default disabled:opacity-40',
    EASE,
    BUTTON_SIZE[size],
    BUTTON_VARIANT[variant],
  );
}

/** A square button that holds one icon. */
export const iconButton = cx('grid size-7 shrink-0 cursor-pointer place-items-center rounded-sm text-soft hover:bg-fg/7 hover:text-fg active:bg-fg/11', EASE);

export const linkButton = 'cursor-pointer text-phosphor underline decoration-phosphor/40 underline-offset-2 hover:decoration-phosphor';
export const fieldInput = cx(
  'h-7 rounded-sm border border-line-strong bg-field px-2.5 text-xs outline-none select-text placeholder:text-muted',
  'hover:border-fg/25 focus:border-phosphor/70 focus:ring-2 focus:ring-phosphor/20',
  EASE,
);
/** The small-caps label in front of or above a value. */
export const caption = 'micro';

export function Bar({ value, tone = 'ok', className }: { value: number; tone?: Tone; className?: string }) {
  return (
    <span className={cx('relative block h-1.5 overflow-hidden rounded-pill bg-fg/8', className)}>
      <i className={cx('absolute inset-y-0 left-0 rounded-pill transition-[width] duration-500', TONE_FILL[tone])} style={{ width: `${Math.max(0, Math.min(100, value))}%` }} />
    </span>
  );
}

/** The title row of a panel: the title in the sans, what it counts in the mono. */
export const panelTitle = 'text-sm font-semibold text-fg';
export const panelMeta = 'num text-2xs text-muted';

export function Panel({ title, meta, className, children }: { title?: ReactNode; meta?: ReactNode; className?: string; children: ReactNode }) {
  return (
    <section className={cx('panel relative min-w-0 px-4 pt-3 pb-4', className)}>
      {title && (
        <h2 className="panel-title mb-3 flex min-w-0 items-baseline justify-between gap-3">
          <span className={cx(panelTitle, 'min-w-0 truncate')}>{title}</span>
          {meta && <span className={cx(panelMeta, 'max-w-[60%] shrink-0 truncate')}>{meta}</span>}
        </h2>
      )}
      {children}
    </section>
  );
}

/** A read-only label/value tag. Deliberately flat and borderless so it does not read as a button. */
export function Pill({ label, title, className, children }: { label?: string; title?: string; className?: string; children: ReactNode }) {
  return (
    <span className={cx('inline-flex max-w-full items-baseline gap-1.5 rounded-sm bg-fg/6 px-2 py-0.5 text-2xs', className)} title={title}>
      {label && <span className="text-muted">{label}</span>}
      <span className="truncate font-mono">{children}</span>
    </span>
  );
}

export function FocusPanel({ title, meta, chart, children }: { title: ReactNode; meta?: ReactNode; chart: ReactNode; children: ReactNode }) {
  return (
    <Panel title={title} meta={meta} className="flex min-h-0 flex-col">
      <div className="grid min-h-0 flex-1 grid-rows-[minmax(140px,1fr)_auto] gap-4">
        <div className="flex min-h-0 min-w-0 flex-col gap-2">{chart}</div>
        <div className="max-h-[300px] min-h-0 overflow-x-hidden overflow-y-auto [scrollbar-width:thin]">{children}</div>
      </div>
    </Panel>
  );
}

export function SideTitle({ children }: { children: ReactNode }) {
  return <p className={cx(caption, 'mt-3 mb-1 first:mt-0')}>{children}</p>;
}

export function Stats({ items, column = false }: { items: [string, ReactNode, string?, string?][]; column?: boolean }) {
  return (
    <dl className={cx('flex gap-x-6 gap-y-2', column ? 'mt-3 flex-col' : 'flex-wrap')}>
      {items.map(([label, value, className, labelClass]) => (
        <div key={label}>
          <dt className={cx(caption, labelClass)}>{label}</dt>
          <dd className={cx('num text-sm', className)}>{value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** Where the focus was when a dialog opened (read before a field with autoFocus takes it), given back when it closes. */
export function useReturnFocus() {
  const [before] = useState(() => (typeof document !== 'undefined' && document.activeElement instanceof HTMLElement ? document.activeElement : null));
  useEffect(() => () => before?.focus(), [before]);
}

/** Closes on a click that began and ended on the backdrop: selecting text and letting go outside the box is no such click. */
export function useBackdrop(onClose: () => void) {
  const pressed = useRef(false);
  return {
    onPointerDown: (event: PointerEvent) => {
      pressed.current = event.target === event.currentTarget;
    },
    onClick: (event: MouseEvent) => {
      if (pressed.current && event.target === event.currentTarget) onClose();
    },
  };
}

const FOCUSABLE = 'a[href],button:not([disabled]),input:not([disabled]),select:not([disabled]),textarea:not([disabled]),[tabindex]';

/** What Tab reaches inside `root`, in order: not the roving items of a group (tabindex -1), nor hidden ones. */
function tabbable(root: HTMLElement): HTMLElement[] {
  return Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE)).filter((item) => item.tabIndex >= 0 && item.getClientRects().length > 0);
}

/**
 * Focus moves into the dialog on open, Tab stays inside it, and focus returns to where it was on close.
 * `large` is for a dialog with its own navigation; it grows to 900px and never past the window.
 */
export function Dialog({ title, wide = false, large = false, onClose, children }: { title: string; wide?: boolean; large?: boolean; onClose: () => void; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const backdrop = useBackdrop(onClose);
  useReturnFocus();
  useEffect(() => {
    // A field with autoFocus inside already has the focus; keep it there.
    if (box.current && !box.current.contains(document.activeElement)) (tabbable(box.current)[0] ?? box.current).focus();
  }, []);
  const trap = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== 'Tab' || !box.current) return;
    const items = tabbable(box.current);
    const next = nextFocusIndex(items.length, items.indexOf(document.activeElement as HTMLElement), event.shiftKey);
    if (items.length === 0) event.preventDefault();
    else if (next !== null) {
      event.preventDefault();
      items[next].focus();
    }
  };
  return (
    <div className="fixed inset-0 z-60 grid place-items-center bg-black/50 p-4 backdrop-blur-[3px]" {...backdrop}>
      <div
        ref={box}
        className={cx('pop grid w-full min-w-0 animate-rise gap-3 rounded-lg px-5 pt-4 pb-5 outline-none', large ? 'max-w-[900px]' : wide ? 'max-w-[560px]' : 'max-w-[440px]')}
        role="dialog"
        aria-modal="true"
        aria-label={title}
        tabIndex={-1}
        onKeyDown={trap}
      >
        <h3 className="text-base font-semibold text-fg">{title}</h3>
        {children}
      </div>
    </div>
  );
}

/** A key cap for shortcut hints. */
export function Kbd({ children }: { children: ReactNode }) {
  return <kbd className="inline-block min-w-[1.7em] rounded-xs border border-line-strong bg-fg/5 px-1 py-[2px] text-center font-mono text-2xs leading-none text-soft">{children}</kbd>;
}

/** A thin neutral share bar; data bars stay off the blue that marks selection. */
export function Meter({ value, className, fill = 'bg-fg/45' }: { value: number; className?: string; fill?: string }) {
  return (
    <span className={cx('relative block h-1 overflow-hidden rounded-pill bg-fg/8', className)}>
      <i className={cx('absolute inset-y-0 left-0 rounded-pill', fill)} style={{ width: `${Math.max(0, Math.min(100, value))}%` }} />
    </span>
  );
}

interface SectionProps {
  title: string;
  meta?: ReactNode;
  className?: string;
  /** With `onToggle`, the heading folds the section away. */
  collapsed?: boolean;
  onToggle?: () => void;
  children: ReactNode;
}

/** A titled block inside a panel: one level up in tone, no outline. */
export function Section({ title, meta, className, collapsed = false, onToggle, children }: SectionProps) {
  return (
    <section className={cx('card min-w-0 px-3.5 pt-2.5', collapsed ? 'pb-2.5' : 'pb-3', className)}>
      <h3 className={cx('flex items-baseline justify-between gap-2', !collapsed && 'mb-2')}>
        {onToggle ? (
          <button className={cx('cursor-pointer text-xs font-semibold text-soft hover:text-fg', EASE)} onClick={onToggle} aria-expanded={!collapsed}>
            <Chevron open={!collapsed} className="mr-1.5" />
            {title}
          </button>
        ) : (
          <span className="text-xs font-semibold text-soft">{title}</span>
        )}
        {meta && <span className={cx(panelMeta, 'min-w-0 truncate')}>{meta}</span>}
      </h3>
      {!collapsed && children}
    </section>
  );
}

/** The track a row of segments sits in, and one segment of it. Navigation uses these with `aria-current`. */
export const segmentTrack = 'segment-track inline-flex max-w-full min-w-0 gap-0.5 rounded-track bg-fg/6 p-0.5';

export function segment(on: boolean, size: ButtonSize = 'md', accent = false): string {
  return cx(
    'inline-flex min-w-0 cursor-pointer items-center justify-center gap-1.5 rounded-sm font-medium whitespace-nowrap select-none disabled:cursor-default',
    EASE,
    size === 'sm' ? 'h-5 px-2 text-2xs' : 'h-6 px-2.5 text-xs',
    on
      ? cx('segment-on bg-raised inset-ring inset-ring-line shadow-[inset_0_1px_0_var(--edge),0_1px_2px_rgb(var(--shade)/calc(0.35*var(--shade-alpha)))]', accent ? 'text-phosphor' : 'text-fg')
      : 'text-soft enabled:hover:bg-fg/6 enabled:hover:text-fg',
  );
}

export interface Segment<T> {
  value: T;
  label: ReactNode;
  /** Tooltip and, when the label is not text, the accessible name. */
  title?: string;
  /** What screen readers call the segment when its label is an icon or is cut short. */
  ariaLabel?: string;
}

interface SegmentedProps<T> {
  /** What the control chooses, for screen readers. */
  label: string;
  items: Segment<T>[];
  value: T;
  onChange: (value: T) => void;
  size?: ButtonSize;
  /** Segments share the width instead of hugging their labels. */
  stretch?: boolean;
  /** Segments that do not fit go on a second row instead of being cut. */
  wrap?: boolean;
  disabled?: boolean;
  className?: string;
}

/** One of several, as a row of segments in a shared track. Arrow keys move the choice. */
export function Segmented<T extends string | number | boolean | null>({ label, items, value, onChange, size = 'md', stretch = false, wrap = false, disabled = false, className }: SegmentedProps<T>) {
  const onKey = (event: KeyboardEvent<HTMLDivElement>) => {
    const step = event.key === 'ArrowRight' || event.key === 'ArrowDown' ? 1 : event.key === 'ArrowLeft' || event.key === 'ArrowUp' ? -1 : 0;
    if (step === 0 || items.length === 0) return;
    event.preventDefault();
    const at = items.findIndex((item) => item.value === value);
    const next = items[(Math.max(0, at) + step + items.length) % items.length];
    onChange(next.value);
    const buttons = event.currentTarget.querySelectorAll<HTMLButtonElement>('[role="radio"]');
    buttons[items.indexOf(next)]?.focus();
  };
  return (
    <div role="radiogroup" aria-label={label} aria-disabled={disabled || undefined} className={cx(segmentTrack, stretch && 'flex w-full', wrap && 'flex-wrap', disabled && 'opacity-40', className)} onKeyDown={onKey}>
      {items.map((item) => {
        const on = item.value === value;
        return (
          <button
            key={String(item.value)}
            type="button"
            role="radio"
            aria-checked={on}
            aria-label={item.ariaLabel}
            tabIndex={on ? 0 : -1}
            disabled={disabled}
            title={item.title}
            className={cx(segment(on, size), stretch && 'flex-1')}
            onClick={() => onChange(item.value)}
          >
            {item.label}
          </button>
        );
      })}
    </div>
  );
}

/** An on/off switch. */
export function Switch({ on, label, disabled = false, onChange }: { on: boolean; label: string; disabled?: boolean; onChange: (on: boolean) => void }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={on}
      aria-label={label}
      disabled={disabled}
      className={cx('relative inline-flex h-5 w-9 shrink-0 cursor-pointer items-center rounded-pill inset-ring disabled:cursor-default disabled:opacity-40', EASE, on ? 'bg-phosphor/85 inset-ring-phosphor' : 'bg-fg/12 inset-ring-line-strong enabled:hover:bg-fg/18')}
      onClick={() => onChange(!on)}
    >
      <i className={cx('block size-4 rounded-pill shadow-[0_1px_2px_rgb(0_0_0/0.4)] transition-transform duration-150 ease-out', on ? 'translate-x-[18px] bg-bg' : 'translate-x-0.5 bg-soft')} />
    </button>
  );
}

/** Data tables: labels in the sans; right-aligned cells hold figures and are set in the mono. */
export const dataTable = 'w-full table-fixed border-collapse text-xs tabular-nums [&_td.text-right]:font-num';
export const dataCell = 'truncate px-1.5 leading-[26px]';
/** A column header: the one place besides `caption` that uses the small-caps label. */
export const dataHead = 'border-b border-line text-left text-2xs font-medium tracking-(--caps-tracking) text-muted [text-transform:var(--caps)]';
export const dataRow = 'border-b border-line';

/** A placeholder bar for a value that is still loading. */
export function Skeleton({ className }: { className?: string }) {
  return <span className={cx('skeleton', className ?? 'h-3 w-16')} aria-hidden />;
}

/** Placeholder rows for a list or table that is still loading; `label` is what screen readers hear. */
export function SkeletonRows({ rows = 4, label, className }: { rows?: number; label: string; className?: string }) {
  return (
    <div className={cx('grid gap-2.5 py-1', className)} role="status" aria-label={label}>
      {Array.from({ length: rows }, (_, index) => (
        <Skeleton key={index} className={cx('h-3', index % 3 === 0 ? 'w-[72%]' : index % 3 === 1 ? 'w-[90%]' : 'w-[56%]')} />
      ))}
    </div>
  );
}
