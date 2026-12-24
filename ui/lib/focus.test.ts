import { describe, expect, it } from 'vitest';
import { nextFocusIndex } from './focus';

describe('nextFocusIndex', () => {
  it('has nothing to move to without focusable elements', () => {
    expect(nextFocusIndex(0, -1, false)).toBeNull();
  });

  it('wraps from the last element to the first and back', () => {
    expect(nextFocusIndex(3, 2, false)).toBe(0);
    expect(nextFocusIndex(3, 0, true)).toBe(2);
  });

  it('leaves movement inside the list to the browser', () => {
    expect(nextFocusIndex(3, 1, false)).toBeNull();
    expect(nextFocusIndex(3, 1, true)).toBeNull();
  });

  it('pulls focus in when it is outside the list', () => {
    expect(nextFocusIndex(3, -1, false)).toBe(0);
    expect(nextFocusIndex(3, -1, true)).toBe(2);
  });
});
