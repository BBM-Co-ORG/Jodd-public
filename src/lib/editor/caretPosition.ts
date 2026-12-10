// Shared caret-anchored popover positioning helpers extracted from NoteEditor.svelte.
import { get } from 'svelte/store';
import { caretPanelPosition, VIEWPORT_MARGIN } from './anchorPosition';
import { keyboardInset } from '../stores/viewport';

export type CaretListPosition = {
  left: number;
  top?: number;
  bottom?: number;
  maxHeight?: number;
};

export interface CaretLayoutContext {
  phoneLayout: boolean;
  formatBarShown: boolean;
  formatBarHeight: number;
}

// Max dimensions matching LinkPicker, HashtagPicker, and PropertyPicker CSS.
export const LINK_PICKER_MAX_HEIGHT = 240;
export const LINK_PICKER_MAX_WIDTH = 340;
export const HASHTAG_PICKER_MAX_HEIGHT = 240;
export const HASHTAG_PICKER_MAX_WIDTH = 340;
export const PROPERTY_PICKER_MAX_HEIGHT = 280;
export const PROPERTY_PICKER_MAX_WIDTH = 340;

/**
 * Where a caret list goes — `[[` picker, `#` picker, property picker, and link chip.
 * Desktop and tablet: below the caret. Phone: kept clear of the format bar and
 * soft keyboard, flipping above the caret when it would not fit below.
 */
export function caretListPosition(
  rect: DOMRect,
  width: number,
  maxHeight: number,
  layout: CaretLayoutContext,
): CaretListPosition {
  if (!layout.phoneLayout) return { left: rect.left || 80, top: (rect.bottom || 120) + 2 };
  const bottomInset = (layout.formatBarShown ? layout.formatBarHeight : 0) + get(keyboardInset);
  return caretPanelPosition(
    { left: rect.left, top: rect.top, bottom: rect.bottom },
    { width, maxHeight },
    { width: window.innerWidth, height: window.innerHeight },
    bottomInset,
  );
}

export function caretListInlineStyle(
  rect: DOMRect,
  width: number,
  maxHeight: number,
  layout: CaretLayoutContext,
): string {
  const p = caretListPosition(rect, width, maxHeight, layout);
  if (p.maxHeight === undefined) return `left:${p.left}px; top:${p.top}px`;
  const vertical = p.top !== undefined ? `top:${p.top}px` : `bottom:${p.bottom}px`;
  return `left:${p.left}px; ${vertical}; max-height:${p.maxHeight}px; max-width:calc(100vw - ${2 * VIEWPORT_MARGIN}px)`;
}

/**
 * The part of the body the user can see: the editor's box, less what the
 * phone's format bar and keyboard cover (the same inset caretListPosition uses).
 */
export function editorVisibleBox(
  editorEl: HTMLElement | undefined,
  layout: CaretLayoutContext,
): { top: number; bottom: number; left: number; right: number } | null {
  if (!editorEl) return null;
  const box = editorEl.getBoundingClientRect();
  const covered = layout.phoneLayout
    ? (layout.formatBarShown ? layout.formatBarHeight : 0) + get(keyboardInset)
    : 0;
  const bottom = covered > 0 ? Math.min(box.bottom, window.innerHeight - covered) : box.bottom;
  return { top: box.top, bottom, left: box.left, right: box.right };
}
