import type { KeyboardEvent } from 'react';
import { STYLES, STYLE_INFO, type Style } from '@/lib/settings';
import { cx } from './ui';

/** What each sketch is drawn with. Fixed per style: a sketch shows its own style, whichever one is on. */
const SKETCH: Record<Style, { corner: number; inner: number; font: string; frame: string; block: string; chosen: string }> = {
  classic: { corner: 6, inner: 3, font: "'Inter Variable', sans-serif", frame: 'border border-line-strong bg-fg/4', block: 'bg-fg/12', chosen: 'bg-phosphor/20 inset-ring inset-ring-phosphor/50' },
  terminal: { corner: 0, inner: 0, font: "'IBM Plex Mono', monospace", frame: 'border border-fg/45', block: 'border border-fg/30', chosen: 'bg-phosphor' },
  soft: { corner: 10, inner: 5, font: 'ui-sans-serif, system-ui, sans-serif', frame: 'bg-fg/10', block: 'bg-fg/14', chosen: 'bg-phosphor/35' },
};

/** The design styles as small sketches of a list beside a pane. Arrow keys move the choice, as in `Segmented`. */
export function StylePicker({ value, onPick }: { value: Style; onPick: (style: Style) => void }) {
  const onKey = (event: KeyboardEvent<HTMLDivElement>) => {
    const step = event.key === 'ArrowRight' || event.key === 'ArrowDown' ? 1 : event.key === 'ArrowLeft' || event.key === 'ArrowUp' ? -1 : 0;
    if (step === 0) return;
    event.preventDefault();
    const next = (STYLES.indexOf(value) + step + STYLES.length) % STYLES.length;
    onPick(STYLES[next]);
    event.currentTarget.querySelectorAll<HTMLButtonElement>('[role="radio"]')[next]?.focus();
  };
  return (
    <div role="radiogroup" aria-label="Style" className="grid w-full grid-cols-3 gap-2 max-[480px]:grid-cols-1" onKeyDown={onKey}>
      {STYLES.map((style) => {
        const on = style === value;
        const sketch = SKETCH[style];
        const corner = { borderRadius: sketch.corner };
        const inner = { borderRadius: sketch.inner };
        return (
          <button
            key={style}
            type="button"
            role="radio"
            aria-checked={on}
            tabIndex={on ? 0 : -1}
            className={cx('grid min-w-0 cursor-pointer content-start gap-2 rounded-md p-2.5 text-left inset-ring transition-colors duration-150', on ? 'bg-phosphor/10 inset-ring-phosphor/50' : 'inset-ring-line hover:bg-fg/5')}
            onClick={() => onPick(style)}
          >
            <span className="grid h-14 grid-cols-[2fr_3fr] gap-1.5 bg-bg p-1.5" style={corner} aria-hidden>
              <span className={cx('grid content-start gap-1 p-1', sketch.frame)} style={corner}>
                <i className={cx('h-2', sketch.chosen)} style={inner} />
                <i className={cx('h-2', sketch.block)} style={inner} />
                <i className={cx('h-2', sketch.block)} style={inner} />
              </span>
              <span className={cx('grid place-items-center text-lg text-fg', sketch.frame)} style={{ ...corner, fontFamily: sketch.font }}>Ag</span>
            </span>
            <span className="grid min-w-0 gap-0.5">
              <span className={cx('text-xs font-medium', on ? 'text-phosphor' : 'text-fg')}>{STYLE_INFO[style].label}</span>
              <span className="text-2xs text-muted">{STYLE_INFO[style].hint}</span>
            </span>
          </button>
        );
      })}
    </div>
  );
}
