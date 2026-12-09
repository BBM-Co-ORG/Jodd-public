// Collapsible Right Context Pane state (spec 2026-11-30 §5.1–5.3):
//   - open state: `jodd.rightPane.open` (closed by default)
//   - active tab: `jodd.rightPane.tab` ('context' | 'ask', default 'context')
//   - width: `jodd.rightPane.width` (default 280px, clamped [240, 420])
import { writable } from 'svelte/store';
import { ANDROID_TABLET_WIDE_BREAKPOINT } from './viewport';

export type RightPaneTab = 'context' | 'ask';

export const RIGHT_PANE_OPEN_KEY = 'jodd.rightPane.open';
export const RIGHT_PANE_TAB_KEY = 'jodd.rightPane.tab';
export const RIGHT_PANE_WIDTH_KEY = 'jodd.rightPane.width';

export const RIGHT_PANE_DEFAULT_WIDTH = 280;
export const RIGHT_PANE_MIN_WIDTH = 240;
export const RIGHT_PANE_MAX_WIDTH = 420;
export const RIGHT_PANE_TABLET_WIDTH = 260;
export const EDITOR_MIN_WIDTH = 420;

export function clampRightPaneWidth(width: number): number {
  if (!Number.isFinite(width)) return RIGHT_PANE_DEFAULT_WIDTH;
  return Math.max(RIGHT_PANE_MIN_WIDTH, Math.min(RIGHT_PANE_MAX_WIDTH, Math.round(width)));
}

function readOpen(): boolean {
  try {
    return localStorage.getItem(RIGHT_PANE_OPEN_KEY) === 'true';
  } catch {
    return false;
  }
}

function readTab(): RightPaneTab {
  try {
    return localStorage.getItem(RIGHT_PANE_TAB_KEY) === 'ask' ? 'ask' : 'context';
  } catch {
    return 'context';
  }
}

function readWidth(): number {
  try {
    const raw = localStorage.getItem(RIGHT_PANE_WIDTH_KEY);
    if (!raw) return RIGHT_PANE_DEFAULT_WIDTH;
    return clampRightPaneWidth(Number(raw));
  } catch {
    return RIGHT_PANE_DEFAULT_WIDTH;
  }
}

function writeStorage(key: string, value: string): void {
  try {
    localStorage.setItem(key, value);
  } catch {
    /* blocked storage */
  }
}

export const rightPaneOpen = writable<boolean>(readOpen());
export const rightPaneTab = writable<RightPaneTab>(readTab());
export const rightPaneWidth = writable<number>(readWidth());
/** Bumped when `Mod+Shift+J` opens the docked Ask tab so it focuses the prompt. */
export const rightPaneAskFocusNonce = writable<number>(0);

export function setRightPaneOpen(open: boolean): void {
  rightPaneOpen.set(open);
  writeStorage(RIGHT_PANE_OPEN_KEY, String(open));
}

export function toggleRightPane(): void {
  rightPaneOpen.update((prev) => {
    const next = !prev;
    writeStorage(RIGHT_PANE_OPEN_KEY, String(next));
    return next;
  });
}

export function setRightPaneTab(tab: RightPaneTab): void {
  rightPaneTab.set(tab);
  writeStorage(RIGHT_PANE_TAB_KEY, tab);
}

export function setRightPaneWidth(width: number): void {
  const clamped = clampRightPaneWidth(width);
  rightPaneWidth.set(clamped);
  writeStorage(RIGHT_PANE_WIDTH_KEY, String(clamped));
}

/** Open the Right Context Pane directly on the `Ask` tab and focus its input. */
export function openRightPaneAsk(): void {
  setRightPaneTab('ask');
  setRightPaneOpen(true);
  rightPaneAskFocusNonce.update((n) => n + 1);
}

/**
 * Compute how the Right Context Pane fits on desktop (`>= 1024px` wide).
 * Clamps `rightWidth` down to `240px` first if `editor < 420px`; if editor
 * would still be `< 420px`, returns `mode: 'drawer'` instead of squeezing.
 */
export function resolveDesktopRightPaneLayout(params: {
  viewportWidth: number;
  leftWidth: number;
  desiredRightWidth: number;
}): { mode: 'docked' | 'drawer'; width: number } {
  if (params.viewportWidth < ANDROID_TABLET_WIDE_BREAKPOINT) {
    return { mode: 'drawer', width: RIGHT_PANE_DEFAULT_WIDTH };
  }
  const desired = clampRightPaneWidth(params.desiredRightWidth);
  const available = params.viewportWidth - params.leftWidth;
  if (available - desired >= EDITOR_MIN_WIDTH) {
    return { mode: 'docked', width: desired };
  }
  if (available - RIGHT_PANE_MIN_WIDTH >= EDITOR_MIN_WIDTH) {
    return { mode: 'docked', width: Math.max(RIGHT_PANE_MIN_WIDTH, available - EDITOR_MIN_WIDTH) };
  }
  return { mode: 'drawer', width: RIGHT_PANE_DEFAULT_WIDTH };
}
