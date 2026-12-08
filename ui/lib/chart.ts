export interface Point {
  x: number;
  y: number;
}

const coordinate = (value: number) => value.toFixed(2);

/**
 * An SVG path through `points` (sorted by x) that is smooth and never leaves the range of two neighbouring points:
 * monotone cubic interpolation, so a flat stretch stays flat and a spike does not swing below the baseline.
 */
export function smoothPath(points: Point[]): string {
  if (points.length === 0) return '';
  const start = `M${coordinate(points[0].x)},${coordinate(points[0].y)}`;
  if (points.length === 1) return start;
  if (points.length === 2) return `${start} L${coordinate(points[1].x)},${coordinate(points[1].y)}`;
  const last = points.length - 1;
  const slopes = points.slice(0, last).map((point, index) => {
    const dx = points[index + 1].x - point.x;
    return dx === 0 ? 0 : (points[index + 1].y - point.y) / dx;
  });
  // The tangent at a point is the harmonic mean of the slopes on both sides, and flat where they change sign.
  const tangents = points.map((_, index) => {
    if (index === 0) return slopes[0];
    if (index === last) return slopes[last - 1];
    const before = slopes[index - 1];
    const after = slopes[index];
    return before * after <= 0 ? 0 : (2 * before * after) / (before + after);
  });
  let path = start;
  for (let index = 0; index < last; index += 1) {
    const from = points[index];
    const to = points[index + 1];
    const third = (to.x - from.x) / 3;
    path += ` C${coordinate(from.x + third)},${coordinate(from.y + tangents[index] * third)} ${coordinate(to.x - third)},${coordinate(to.y - tangents[index + 1] * third)} ${coordinate(to.x)},${coordinate(to.y)}`;
  }
  return path;
}

/** The area between the smooth line through `points` and the horizontal line at `baseline`, as a closed path. */
export function areaPath(points: Point[], baseline: number): string {
  if (points.length < 2) return '';
  return `${smoothPath(points)} L${coordinate(points[points.length - 1].x)},${coordinate(baseline)} L${coordinate(points[0].x)},${coordinate(baseline)} Z`;
}
