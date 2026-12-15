'use client';

import { useEffect, useRef, useState, type ReactNode } from 'react';
import { NO_CACHE_WRITE, priceCell, priceModel, shortModel } from '@/lib/format';
import { EMPTY_DRAFT, PRICE_FIELDS, customCount, draftOf, parseDraft, type PriceDraft } from '@/lib/prices';
import type { CustomPrice, PriceRow } from '@/lib/types';
import { button, caption, cx, fieldInput } from './ui';

interface Props {
  rows: PriceRow[];
  /** Models with recorded tokens but no price. */
  unpriced: string[];
  /** Sets one line, or takes the user's price back (null). Resolves to false when it failed. */
  onSet: (model: string, price: CustomPrice | null) => Promise<boolean>;
  onReset: () => Promise<boolean>;
}

/** Which line is open: a price list line by its id, or the form for a new model. */
type Open = { line: string } | 'new' | null;

const GRID = 'grid grid-cols-[minmax(0,1fr)_repeat(5,auto)_52px] items-center gap-x-3 gap-y-1';

export function PriceTable({ rows, unpriced, onSet, onReset }: Props) {
  const [open, setOpen] = useState<Open>(null);
  const [draft, setDraft] = useState<PriceDraft>(EMPTY_DRAFT);
  const [model, setModel] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const edited = customCount(rows);

  const opener = useRef<Element | null>(null);
  const addButton = useRef<HTMLButtonElement>(null);
  const firstPrice = useRef<HTMLInputElement>(null);

  const wasOpen = useRef(false);

  // The keyboard goes back to the line's Edit button, or to "Add a model": a model picked from the list leaves that
  // list once it has a price, and so does the line of a model that was removed.
  useEffect(() => {
    const closed = wasOpen.current && open === null;
    wasOpen.current = open !== null;
    if (!closed) return;
    const target = opener.current?.isConnected ? (opener.current as HTMLElement) : addButton.current;
    target?.focus();
  }, [open]);

  const show = (next: Open, prices: PriceDraft, id = '') => {
    if (next) opener.current = next === 'new' ? null : document.activeElement;
    setOpen(next);
    setDraft(prices);
    setModel(id);
    setError(null);
  };
  const close = () => show(null, EMPTY_DRAFT);

  /** A model picked from the list: prices already typed into the open form stay. */
  const pick = (id: string) => {
    if (open !== 'new') return show('new', EMPTY_DRAFT, id);
    setModel(id);
    setError(null);
    firstPrice.current?.focus();
  };

  const run = async (job: () => Promise<boolean>) => {
    setBusy(true);
    const ok = await job();
    setBusy(false);
    if (ok) close();
  };

  const save = (id: string) => {
    const parsed = parseDraft(draft);
    if (!id.trim()) setError('Enter the model id as the agent CLI reports it.');
    else if (parsed.price) void run(() => onSet(id, parsed.price));
    else setError(parsed.error);
  };

  const form = (id: string, name: string, head: ReactNode, extra?: ReactNode) => (
    <form
      className="card col-span-full my-1 grid min-w-0 gap-2.5 px-3 py-2.5 font-sans"
      aria-label={name}
      onSubmit={(event) => {
        event.preventDefault();
        save(id);
      }}
      onKeyDown={(event) => {
        // Escape leaves the form, not the whole settings dialog.
        if (event.key !== 'Escape') return;
        event.stopPropagation();
        event.nativeEvent.stopImmediatePropagation();
        close();
      }}
    >
      {head}
      <div className="flex min-w-0 flex-wrap gap-2">
        {PRICE_FIELDS.map(([field, label], index) => (
          <label key={field} className="grid gap-1">
            <span className={caption}>{label}</span>
            <input
              className={cx(fieldInput, 'num w-[76px]')}
              inputMode="decimal"
              ref={index === 0 ? firstPrice : undefined}
              autoFocus={index === 0 && (open !== 'new' || model !== '')}
              spellCheck={false}
              placeholder={field.startsWith('cacheWrite') ? '—' : undefined}
              title={field.startsWith('cacheWrite') ? 'Leave empty if the vendor does not bill cache writes' : undefined}
              value={draft[field]}
              onChange={(event) => setDraft({ ...draft, [field]: event.target.value })}
            />
          </label>
        ))}
      </div>
      {error && <p className="text-xs text-red" role="alert">{error}</p>}
      <div className="flex flex-wrap gap-1.5">
        <button type="submit" className={button('primary', 'sm')} disabled={busy}>Save</button>
        <button type="button" className={button('ghost', 'sm')} onClick={close}>Cancel</button>
        {extra}
      </div>
    </form>
  );

  return (
    <div className="grid w-full min-w-0 gap-3">
      <div className={cx(GRID, 'num text-2xs select-text')}>
        {['Model', ...PRICE_FIELDS.map(([, label]) => label), ''].map((head, column) => (
          <span key={head} className={cx(caption, column > 0 && 'text-right')}>{head}</span>
        ))}
        {rows.map((row) => {
          const name = priceModel(row);
          const isOpen = open !== null && open !== 'new' && open.line === row.model;
          const about = row.longAbove === null ? row.model : `${row.model}: prices for requests over ${row.longAbove.toLocaleString('en-US')} input tokens`;
          return (
            <div key={row.model} className="contents">
              <span className="flex min-w-0 items-baseline gap-1.5" title={about}>
                <span className="truncate">{shortModel(row.model)}</span>
                {row.custom && <span className="shrink-0 rounded-sm bg-fg/8 px-1 font-sans text-soft" title={row.builtIn ? 'You changed this price' : 'You added this model'}>{row.builtIn ? 'edited' : 'added'}</span>}
              </span>
              {PRICE_FIELDS.map(([field]) => (
                <span key={field} className={cx('text-right', row[field] === null && 'text-muted')} title={row[field] === null ? NO_CACHE_WRITE : undefined}>{priceCell(row[field])}</span>
              ))}
              <button type="button" className={cx(button('ghost', 'sm'), 'justify-self-end font-sans')} aria-label={`Edit the price of ${name}`} aria-expanded={isOpen} onClick={() => (isOpen ? close() : show({ line: row.model }, draftOf(row)))}>Edit</button>
              {isOpen && form(row.model, `Price of ${name}`, row.longAbove === null ? null : <p className="text-xs text-soft">{name} tokens per request</p>, row.custom && (
                <button type="button" className={button('secondary', 'sm')} disabled={busy} onClick={() => void run(() => onSet(row.model, null))}>{row.builtIn ? 'Use the list price' : 'Remove'}</button>
              ))}
            </div>
          );
        })}
      </div>
      {open === 'new' ? (
        form(model, 'Price of another model', (
          <label className="grid min-w-0 gap-1">
            <span className={caption}>Model</span>
            <input className={cx(fieldInput, 'w-full max-w-[320px] font-mono')} autoFocus={!model} spellCheck={false} maxLength={100} placeholder="model id" value={model} onChange={(event) => setModel(event.target.value)} />
          </label>
        ))
      ) : (
        <div className="flex min-w-0 flex-wrap items-center gap-1.5">
          <button ref={addButton} type="button" className={button('secondary')} onClick={() => show('new', EMPTY_DRAFT)}>Add a model</button>
          {edited > 0 && <button type="button" className={button('ghost')} disabled={busy} onClick={() => void run(onReset)}>Use list prices for all ({edited} changed)</button>}
        </div>
      )}
      {unpriced.length > 0 && (
        <div className="flex min-w-0 flex-wrap items-center gap-1.5 text-xs text-muted">
          <span>Used without a price:</span>
          {unpriced.map((id) => (
            <button key={id} type="button" className={cx(button('secondary', 'sm'), 'max-w-full shrink! font-mono')} title={`Add a price for ${id}`} onClick={() => pick(id)}><span className="truncate">{id}</span></button>
          ))}
        </div>
      )}
    </div>
  );
}
