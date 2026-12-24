/** Where Tab or Shift+Tab goes inside a trapped region: the index to focus, or null to let the browser move focus on its own. */
export function nextFocusIndex(count: number, current: number, shift: boolean): number | null {
  if (count <= 0) return null;
  if (current < 0) return shift ? count - 1 : 0;
  if (shift) return current === 0 ? count - 1 : null;
  return current === count - 1 ? 0 : null;
}
