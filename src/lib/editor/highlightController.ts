// Unified CSS.highlights budget and viewport-sliced repaint orchestrator.
// Extracted from NoteEditor.svelte.
//
// Preserves GOTCHA #34 and the highlight priority contract:
//   PROP_HL_PRIORITY = 0 (propertyPaint.ts)
//   LINK_HL_PRIORITY = 1 (links/paint.ts)
//   FIND_HL_PRIORITY = 2, FIND_HL_CURRENT_PRIORITY = 3 (findReplace.ts)
// and keeps every `-gone` transition inside each painter untouched.
import { FindPainter } from './findReplace';
import { visibleSlice } from './visibleRanges';
import { SLOW_FRAME_MS, createFrameGuard } from './frameGuard';
import { createLinkPainter } from '../links/paint';
import { createPropertyPainter, type PropertyPaintItem } from './propertyPaint';

export interface HighlightHost {
  getEditorEl: () => HTMLElement | undefined;
  onPausedChange: (paused: boolean) => void;
}

export interface HighlightController {
  setFindRanges: (bodyRanges: Range[], currentRange: Range | undefined) => void;
  setLinkRanges: (ranges: Range[]) => void;
  setPropItems: (items: PropertyPaintItem[]) => void;
  getVisiblePropItems: () => PropertyPaintItem[];
  paintVisibleFind: () => void;
  paintVisibleLinks: () => void;
  paintVisibleProps: () => void;
  scheduleVisibleRepaint: () => void;
  resetBudget: () => void;
  dispose: () => void;
}

const rangeBox = (r: Range) => r.getBoundingClientRect();
const itemBox = (i: PropertyPaintItem) => i.range.getBoundingClientRect();

export function createHighlightController(host: HighlightHost): HighlightController {
  const findPainter = new FindPainter();
  const linkPainter = createLinkPainter();
  const propPainter = createPropertyPainter();

  let findBodyRanges: Range[] = [];
  let findCurrentRange: Range | undefined;
  let linkRanges: Range[] = [];
  let propItems: PropertyPaintItem[] = [];
  let visiblePropItems: PropertyPaintItem[] = [];
  let propPainted = false;
  let paused = false;
  let visibleRepaintFrame = 0;

  const setPaused = (next: boolean) => {
    if (paused !== next) {
      paused = next;
      host.onPausedChange(next);
    }
  };

  // WebKit re-validates every range in CSS.highlights on every rendering
  // update — on screen or not, changed or not. Find, links, and properties
  // paint only the ranges on screen (visibleRanges.ts), and repaint as the
  // body scrolls. If a frame after a paint is still slow, the guard takes
  // every highlight down for this note (frameGuard.ts).
  const guard = createFrameGuard(SLOW_FRAME_MS, (ms) => {
    setPaused(true);
    findPainter.clear();
    linkPainter.clear();
    propPainter.clear();
    propPainted = false;
    visiblePropItems = [];
    console.warn(`[jodd] highlights paused for this note: a frame took ${Math.round(ms)} ms after painting them`);
  });

  function onScreen(ranges: Range[]): Range[] {
    const editorEl = host.getEditorEl();
    if (!editorEl || !ranges.length) return [];
    return visibleSlice(ranges, rangeBox, editorEl.getBoundingClientRect());
  }

  function paintVisibleFind() {
    if (paused) return;
    findPainter.paint(onScreen(findBodyRanges), findCurrentRange);
    guard.watch();
  }

  function paintVisibleLinks() {
    if (paused) return;
    linkPainter.paint(onScreen(linkRanges));
    guard.watch();
  }

  function paintVisibleProps() {
    // A note with nothing recognized, painted nothing last time: no work at all.
    if (paused) {
      visiblePropItems = [];
      return;
    }
    if (!propItems.length && !propPainted) {
      visiblePropItems = [];
      return;
    }
    const editorEl = host.getEditorEl();
    const shown =
      editorEl && propItems.length
        ? visibleSlice(propItems, itemBox, editorEl.getBoundingClientRect())
        : [];
    visiblePropItems = shown;
    propPainter.paint(shown);
    propPainted = shown.length > 0;
    guard.watch();
  }

  /** At most one repaint per frame while the body scrolls. */
  function scheduleVisibleRepaint() {
    if (visibleRepaintFrame || paused) return;
    visibleRepaintFrame = requestAnimationFrame(() => {
      visibleRepaintFrame = 0;
      if (findBodyRanges.length || findCurrentRange) paintVisibleFind();
      if (linkRanges.length) paintVisibleLinks();
      if (propItems.length) paintVisibleProps();
    });
  }

  /** A different note starts with highlights on (called on every note switch). */
  function resetBudget() {
    setPaused(false);
    guard.reset();
  }

  return {
    setFindRanges(bodyRanges, currentRange) {
      findBodyRanges = bodyRanges;
      findCurrentRange = currentRange;
      paintVisibleFind();
    },
    setLinkRanges(ranges) {
      linkRanges = ranges;
      paintVisibleLinks();
    },
    setPropItems(items) {
      propItems = items;
      paintVisibleProps();
    },
    getVisiblePropItems: () => visiblePropItems,
    paintVisibleFind,
    paintVisibleLinks,
    paintVisibleProps,
    scheduleVisibleRepaint,
    resetBudget,
    dispose() {
      cancelAnimationFrame(visibleRepaintFrame);
      visibleRepaintFrame = 0;
      findPainter.dispose();
      linkPainter.dispose();
      propPainter.dispose();
      guard.reset();
    },
  };
}
