// Painting and hit-testing for links drawn over a note without touching its
// markup: the CSS Custom Highlight API paints, client rects decide what a click
// landed on. Same shape as Find's `paintFindHighlights` in NoteEditor.svelte,
// and for the same reason (CLAUDE.md gotcha #34): WebKit does not repaint a
// range that leaves EVERY highlight, so ranges that stop being links spend one
// paint in the transparent `jodd-link-gone` highlight before they disappear.
// Never "simplify" that to `CSS.highlights.delete`.

import type { LinkSpan } from './scan';
import { afterNextPaint } from '../editor/visibleRanges';

export const LINK_HL = 'jodd-link';
export const LINK_HL_GONE = 'jodd-link-gone';
/**
 * Above properties (editor/propertyPaint.ts, 0) and under Find's
 * (editor/findReplace.ts: find and find-gone 2, find-current 3), so a link in
 * a property value shows as a link and a match inside a link still shows.
 * Between the two link highlights the priority is equal on purpose: a range in
 * both paints as whichever was registered later, and `paint` registers GONE
 * before LINK, so a range that is still a link stays a link.
 */
export const LINK_HL_PRIORITY = 1;

const canHighlight = () =>
  typeof CSS !== 'undefined' && 'highlights' in CSS && typeof Highlight !== 'undefined';

export interface LinkPainter {
  /** Paint these ranges as links; whatever was painted before moves into `LINK_HL_GONE`. */
  paint(ranges: Range[]): void;
  /** Un-paint everything — through `LINK_HL_GONE`, never `delete`. */
  clear(): void;
  /**
   * The editor unmounted: an emptying still waiting for its frame must not
   * run, or it lands in whatever registry is current two frames on.
   */
  dispose(): void;
}

/**
 * `afterPaint` runs a callback once the browser has painted
 * (editor/visibleRanges.ts `afterNextPaint`); injected for tests. Gone holds
 * the old ranges for that one paint and is then emptied: WebKit re-validates
 * every range in every highlight on every rendering update, so a gone set
 * kept until the next scan doubled the per-frame cost of a note's links.
 */
export function createLinkPainter(afterPaint: (cb: () => void) => void = afterNextPaint): LinkPainter {
  let painted: Range[] = [];
  let generation = 0;
  const highlight = (ranges: Range[]) => {
    const h = new Highlight(...ranges);
    h.priority = LINK_HL_PRIORITY;
    return h;
  };
  const paint = (ranges: Range[]) => {
    if (!canHighlight()) return;
    CSS.highlights.set(LINK_HL_GONE, highlight(painted));
    CSS.highlights.set(LINK_HL, highlight(ranges));
    painted = ranges.slice(); // the caller may reuse its array
    const mine = ++generation;
    afterPaint(() => {
      if (mine === generation && canHighlight()) CSS.highlights.set(LINK_HL_GONE, highlight([]));
    });
  };
  return {
    paint,
    clear: () => paint([]),
    dispose: () => {
      generation++;
    },
  };
}

/**
 * The span under the point `(x, y)` (client coordinates), or null. A span is hit
 * only when one of its Range's client rects contains the point: a range's
 * bounding box would claim the empty space to the right of a link that ends a
 * line, and a click there is the caret's, not the link's.
 */
export function hitTest(
  x: number,
  y: number,
  spans: LinkSpan[],
  toRange: (s: LinkSpan) => Range | null,
): LinkSpan | null {
  for (const s of spans) {
    const range = toRange(s);
    if (!range) continue;
    for (const r of Array.from(range.getClientRects())) {
      if (x >= r.left && x < r.right && y >= r.top && y < r.bottom) return s;
    }
  }
  return null;
}
