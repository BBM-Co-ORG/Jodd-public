// Heading outline extraction for the Right Context Pane (spec 2026-11-30 §5.3).
// Extracts H1/H2/H3 headings in document order from the live `.editor-body` DOM.

export interface OutlineHeading {
  level: 1 | 2 | 3;
  text: string;
  index: number;
}

const HEADING_SELECTOR = 'h1, h2, h3';

/**
 * Extract non-empty H1/H2/H3 headings from `root` in document order.
 * Returns `[]` when `root` is null or has no headings.
 */
export function extractOutline(root: ParentNode | null | undefined): OutlineHeading[] {
  if (!root) return [];
  const nodes = root.querySelectorAll(HEADING_SELECTOR);
  const out: OutlineHeading[] = [];
  nodes.forEach((el, index) => {
    const text = (el.textContent ?? '').replace(/\s+/g, ' ').trim();
    if (!text) return;
    const tag = el.tagName.toUpperCase();
    const level: 1 | 2 | 3 = tag === 'H1' ? 1 : tag === 'H2' ? 2 : 3;
    out.push({ level, text, index });
  });
  return out;
}

/**
 * Scroll the heading at `index` inside `root` smoothly into view and move
 * focus back to `root` if it is editable.
 */
export function scrollToOutlineHeading(root: HTMLElement | null | undefined, index: number): boolean {
  if (!root) return false;
  const nodes = root.querySelectorAll<HTMLElement>(HEADING_SELECTOR);
  const target = nodes[index];
  if (!target) return false;
  target.scrollIntoView?.({ behavior: 'smooth', block: 'start' });
  if (root.isContentEditable) {
    try {
      const sel = window.getSelection();
      const range = document.createRange();
      range.setStart(target, 0);
      range.collapse(true);
      sel?.removeAllRanges();
      sel?.addRange(range);
      root.focus({ preventScroll: true });
    } catch {
      root.focus?.({ preventScroll: true });
    }
  }
  return true;
}
