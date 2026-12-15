import { describe, expect, it } from 'vitest';
import { priceCell } from './format';
import { EMPTY_DRAFT, customCount, draftOf, parseDraft, parsePrice } from './prices';
import type { PriceRow } from './types';

const row: PriceRow = { model: 'm', input: 2, output: 10.5, cacheRead: 0.005, cacheWrite5m: 2.5, cacheWrite1h: null, longAbove: null, custom: false, builtIn: true };

describe('prices', () => {
  it('reads typed prices', () => {
    expect(parsePrice(' 2.50 ')).toBe(2.5);
    expect(parsePrice('.5')).toBe(0.5);
    expect(parsePrice('0')).toBe(0);
    expect(parsePrice('  ')).toBeNull();
    for (const text of ['-1', '1,5', '1e3', 'abc', '10001', 'Infinity', '.', '0.0000001']) expect(parsePrice(text), text).toBeUndefined();
  });

  it('turns a row into a draft and back without changing it', () => {
    const { input, output, cacheRead, cacheWrite5m, cacheWrite1h } = row;
    expect(parseDraft(draftOf(row)).price).toEqual({ input, output, cacheRead, cacheWrite5m, cacheWrite1h });
  });

  it('shows no float noise of a multiplied price', () => {
    expect(draftOf({ ...row, cacheWrite5m: 0.1 * 1.25, cacheRead: 0.1 + 0.2 })).toMatchObject({ cacheWrite5m: '0.125', cacheRead: '0.3' });
  });

  it('says which field is wrong', () => {
    expect(parseDraft(EMPTY_DRAFT).error).toMatch(/^In needs a price/);
    expect(parseDraft({ ...draftOf(row), cacheWrite1h: 'x' }).error).toMatch(/^Write 1h must be a number/);
    expect(parseDraft({ ...draftOf(row), cacheWrite5m: '' }).price?.cacheWrite5m).toBeNull();
  });

  it('counts edited lines', () => {
    expect(customCount([row, { ...row, custom: true }])).toBe(1);
  });

  it('keeps small prices readable in a cell', () => {
    expect(priceCell(0.005)).toBe('0.005');
    expect(priceCell(0.125)).toBe('0.125');
    expect(priceCell(parsePrice('0.000004')!)).toBe('0.000004');
    expect(priceCell(0.1 * 1.25)).toBe('0.125');
    expect(priceCell(1234)).toBe('1234.00');
  });
});
