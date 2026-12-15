import type { CustomPrice, PriceRow } from './types';

/** The highest price Rust accepts, in dollars per million tokens. */
export const MAX_PRICE = 10_000;

export type PriceField = keyof CustomPrice;
/** The five prices as typed. An empty cache write means the vendor does not bill it. */
export type PriceDraft = Record<PriceField, string>;

export const PRICE_FIELDS: readonly [PriceField, string][] = [
  ['input', 'In'],
  ['output', 'Out'],
  ['cacheRead', 'Cache read'],
  ['cacheWrite5m', 'Write 5m'],
  ['cacheWrite1h', 'Write 1h'],
];

export const EMPTY_DRAFT: PriceDraft = { input: '', output: '', cacheRead: '', cacheWrite5m: '', cacheWrite1h: '' };

export function draftOf(row: CustomPrice): PriceDraft {
  const text = (value: number | null) => (value === null ? '' : String(Number(value.toFixed(6))));
  return { input: text(row.input), output: text(row.output), cacheRead: text(row.cacheRead), cacheWrite5m: text(row.cacheWrite5m), cacheWrite1h: text(row.cacheWrite1h) };
}

/** A typed price, to the 6 decimals a price cell can show: null when the field is empty, undefined when it is not a price. */
export function parsePrice(text: string): number | null | undefined {
  const trimmed = text.trim();
  if (!trimmed) return null;
  if (!/^(\d+\.?\d{0,6}|\.\d{1,6})$/.test(trimmed)) return undefined;
  const value = Number(trimmed);
  return value <= MAX_PRICE ? value : undefined;
}

/** The prices of a draft, or what is wrong with it. Rust checks them again. */
export function parseDraft(draft: PriceDraft): { price: CustomPrice; error: null } | { price: null; error: string } {
  const values = {} as Record<PriceField, number | null>;
  for (const [field, label] of PRICE_FIELDS) {
    const value = parsePrice(draft[field]);
    if (value === undefined) return { price: null, error: `${label} must be a number from 0 to ${MAX_PRICE.toLocaleString('en-US')}, like 2.50, with at most 6 decimals.` };
    if (value === null && (field === 'input' || field === 'output' || field === 'cacheRead')) return { price: null, error: `${label} needs a price; enter 0 if it is free.` };
    values[field] = value;
  }
  return { price: values as CustomPrice, error: null };
}

export function customCount(rows: PriceRow[]): number {
  return rows.filter((row) => row.custom).length;
}
