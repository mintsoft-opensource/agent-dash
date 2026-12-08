export interface Box {
  width: number;
  height: number;
}

export interface Anchor {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface TipPlace {
  left: number;
  top: number;
}

/** Space between a tooltip and what it describes, and between a tooltip and the edge of the window. */
const GAP = 8;
const MARGIN = 8;

/**
 * Where a tooltip of size `tip` goes for `anchor` in a window of size `view`: centred below the anchor, above it when
 * there is no room below, and never past an edge of the window.
 */
export function placeTip(anchor: Anchor, tip: Box, view: Box): TipPlace {
  const centre = (anchor.left + anchor.right) / 2;
  const left = Math.max(MARGIN, Math.min(view.width - tip.width - MARGIN, centre - tip.width / 2));
  const below = anchor.bottom + GAP;
  const above = anchor.top - GAP - tip.height;
  const fitsBelow = below + tip.height + MARGIN <= view.height;
  const top = fitsBelow || above < MARGIN ? Math.min(below, Math.max(MARGIN, view.height - tip.height - MARGIN)) : above;
  return { left: Math.round(left), top: Math.round(top) };
}
