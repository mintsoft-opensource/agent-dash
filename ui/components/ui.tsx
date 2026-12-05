import type { ReactNode } from 'react';
import { Chevron } from './icons';

export type Tone = 'ok' | 'warn' | 'crit';

export function cx(...parts: (string | false | null | undefined)[]): string {
  return parts.filter(Boolean).join(' ');
}

export const TONE_TEXT: Record<Tone, string> = { ok: '', warn: 'text-amber', crit: 'text-red' };
const TONE_BAR: Record<Tone, string> = {
  ok: 'from-phosphor-dim to-phosphor',
  warn: 'from-amber/45 to-amber',
  crit: 'from-red/45 to-red',
};

type ButtonVariant = 'plain' | 'on' | 'warn' | 'crit' | 'quiet';
const BUTTON_VARIANT: Record<ButtonVariant, string> = {
  plain: 'border-line-strong text-fg',
  quiet: 'border-line text-fg',
  on: 'border-phosphor bg-phosphor/10 text-phosphor',
  warn: 'border-amber text-amber',
  crit: 'border-red text-red',
};

export function button(variant: ButtonVariant = 'plain'): string {
  return cx(
    'cursor-pointer rounded-[5px] border px-3 py-[5px] font-display text-[11px] tracking-[0.15em] transition-colors',
    'enabled:hover:border-phosphor enabled:hover:text-phosphor disabled:cursor-default disabled:opacity-35',
    BUTTON_VARIANT[variant],
  );
}

export const linkButton = 'cursor-pointer font-mono text-phosphor underline decoration-dotted';
export const fieldInput =
  'rounded-md border border-line bg-field px-2.5 py-1.5 outline-none select-text placeholder:text-muted focus:border-phosphor focus:ring-1 focus:ring-phosphor/20';
export const caption = 'text-[9px] tracking-[0.3em] text-muted';

export function Bar({ value, tone = 'ok', className }: { value: number; tone?: Tone; className?: string }) {
  return (
    <span className={cx('relative block h-1.5 overflow-hidden bg-phosphor/8', className)}>
      <i
        className={cx('absolute inset-y-0 left-0 bg-linear-to-r transition-[width] duration-600', TONE_BAR[tone])}
        style={{ width: `${Math.max(0, Math.min(100, value))}%` }}
      />
    </span>
  );
}

export function Panel({ title, meta, className, children }: { title?: ReactNode; meta?: ReactNode; className?: string; children: ReactNode }) {
  return (
    <section className={cx('relative min-w-0 rounded-lg border border-line bg-panel px-4 pt-3 pb-3.5', className)}>
      {title && (
        <h2 className="mb-2.5 flex min-w-0 items-baseline justify-between gap-3 font-display text-[11px] font-semibold tracking-[0.3em] text-muted">
          <span className="min-w-0 truncate">{title}</span>
          {meta && <em className="max-w-[60%] shrink-0 truncate font-mono text-[10px] not-italic tracking-[0.06em] text-phosphor-dim">{meta}</em>}
        </h2>
      )}
      {children}
    </section>
  );
}

/** A read-only label/value tag. Deliberately flat and borderless so it does not read as a button. */
export function Pill({ label, title, className, children }: { label?: string; title?: string; className?: string; children: ReactNode }) {
  return (
    <span className={cx('inline-flex max-w-full items-baseline gap-1.5 rounded-[3px] bg-fg/7 px-1.5 py-[2px] text-[10.5px] leading-tight', className)} title={title}>
      {label && <span className="text-[8.5px] tracking-[0.22em] text-muted">{label}</span>}
      <span className="truncate">{children}</span>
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
  return <p className={cx(caption, 'mt-2.5 mb-0.5 first:mt-0')}>{children}</p>;
}

export function Stats({ items, column = false }: { items: [string, ReactNode, string?][]; column?: boolean }) {
  return (
    <dl className={cx('flex gap-x-[22px] gap-y-1.5', column ? 'mt-3 flex-col' : 'flex-wrap')}>
      {items.map(([label, value, className]) => (
        <div key={label}>
          <dt className={caption}>{label}</dt>
          <dd className={cx('text-[13px] tabular-nums', className)}>{value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** `large` is for a dialog with its own navigation; it grows to 900px and never past the window. */
export function Dialog({ title, wide = false, large = false, onClose, children }: { title: string; wide?: boolean; large?: boolean; onClose: () => void; children: ReactNode }) {
  return (
    <div className="fixed inset-0 z-60 grid place-items-center bg-black/55 p-4 backdrop-blur-[2px]" onClick={onClose}>
      <div
        className={cx('grid w-full min-w-0 gap-2.5 rounded-[10px] border border-line-strong bg-surface px-5 py-[18px] shadow-2xl shadow-phosphor/10', large ? 'max-w-[900px]' : wide ? 'max-w-[560px]' : 'max-w-[440px]')}
        role="dialog"
        aria-modal="true"
        onClick={(event) => event.stopPropagation()}
      >
        <h3 className="font-display text-[13px] tracking-[0.3em] text-phosphor">{title}</h3>
        {children}
      </div>
    </div>
  );
}

/** A key cap for shortcut hints. */
export function Kbd({ children }: { children: ReactNode }) {
  return <kbd className="inline-block min-w-[1.6em] rounded-[3px] border border-line-strong bg-field px-[5px] py-[1.5px] text-center font-mono text-[9.5px] leading-none text-fg">{children}</kbd>;
}

/** A thin neutral share bar; data bars stay off the blue that marks selection. */
export function Meter({ value, className, fill = 'bg-fg/50' }: { value: number; className?: string; fill?: string }) {
  return (
    <span className={cx('relative block h-[4px] overflow-hidden rounded-[2px] bg-fg/8', className)}>
      <i className={cx('absolute inset-y-0 left-0', fill)} style={{ width: `${Math.max(0, Math.min(100, value))}%` }} />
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

/** A titled block inside a panel. */
export function Section({ title, meta, className, collapsed = false, onToggle, children }: SectionProps) {
  return (
    <section className={cx('min-w-0 rounded-md border border-line bg-field/50 px-3 pt-2', collapsed ? 'pb-2' : 'pb-2.5', className)}>
      <h3 className={cx('flex items-baseline justify-between gap-2', !collapsed && 'mb-1.5')}>
        {onToggle ? (
          <button className={cx(caption, 'cursor-pointer hover:text-fg')} onClick={onToggle} aria-expanded={!collapsed}>
            <Chevron open={!collapsed} className="mr-1.5" />
            {title}
          </button>
        ) : (
          <span className={caption}>{title}</span>
        )}
        {meta && <span className="min-w-0 truncate text-[10px] text-muted tabular-nums">{meta}</span>}
      </h3>
      {!collapsed && children}
    </section>
  );
}
