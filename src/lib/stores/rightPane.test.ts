// @vitest-environment jsdom
import { describe, it, expect, beforeEach } from 'vitest';
import { get } from 'svelte/store';
import {
  RIGHT_PANE_DEFAULT_WIDTH,
  RIGHT_PANE_MAX_WIDTH,
  RIGHT_PANE_MIN_WIDTH,
  clampRightPaneWidth,
  openRightPaneAsk,
  resolveDesktopRightPaneLayout,
  rightPaneAskFocusNonce,
  rightPaneOpen,
  rightPaneTab,
  rightPaneWidth,
  setRightPaneOpen,
  setRightPaneTab,
  setRightPaneWidth,
  toggleRightPane,
} from './rightPane';

beforeEach(() => {
  localStorage.clear();
  setRightPaneOpen(false);
  setRightPaneTab('context');
  setRightPaneWidth(RIGHT_PANE_DEFAULT_WIDTH);
});

describe('rightPane store', () => {
  it('clamps width to [240, 420] and persists open/tab/width', () => {
    expect(clampRightPaneWidth(100)).toBe(RIGHT_PANE_MIN_WIDTH);
    expect(clampRightPaneWidth(999)).toBe(RIGHT_PANE_MAX_WIDTH);
    setRightPaneWidth(360);
    expect(get(rightPaneWidth)).toBe(360);

    toggleRightPane();
    expect(get(rightPaneOpen)).toBe(true);
    setRightPaneTab('ask');
    expect(get(rightPaneTab)).toBe('ask');
  });

  it('openRightPaneAsk opens the pane to Ask and bumps focus nonce', () => {
    const before = get(rightPaneAskFocusNonce);
    openRightPaneAsk();
    expect(get(rightPaneOpen)).toBe(true);
    expect(get(rightPaneTab)).toBe('ask');
    expect(get(rightPaneAskFocusNonce)).toBeGreaterThan(before);
  });

  it('resolveDesktopRightPaneLayout protects the 420px editor floor', () => {
    expect(
      resolveDesktopRightPaneLayout({ viewportWidth: 1280, leftWidth: 440, desiredRightWidth: 280 }),
    ).toEqual({ mode: 'docked', width: 280 });

    // 1120 - 440 = 680 left for editor+right → clamps right down to 260 so editor stays 420.
    expect(
      resolveDesktopRightPaneLayout({ viewportWidth: 1120, leftWidth: 440, desiredRightWidth: 340 }),
    ).toEqual({ mode: 'docked', width: 260 });

    // 1024 - 440 = 584 → even 240 would leave editor 344 < 420, so fall back to drawer.
    expect(
      resolveDesktopRightPaneLayout({ viewportWidth: 1024, leftWidth: 440, desiredRightWidth: 280 }),
    ).toEqual({ mode: 'drawer', width: 280 });

    // Below 1024 always uses drawer.
    expect(
      resolveDesktopRightPaneLayout({ viewportWidth: 960, leftWidth: 240, desiredRightWidth: 280 }),
    ).toEqual({ mode: 'drawer', width: 280 });
  });
});
