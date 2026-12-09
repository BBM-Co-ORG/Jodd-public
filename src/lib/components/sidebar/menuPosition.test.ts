// @vitest-environment jsdom
import { describe, it, expect, beforeEach } from 'vitest';
import { fitMenuToViewport, fitSubmenu, fitSubmenuAt } from './menuPosition';

describe('fitMenuToViewport', () => {
  it('leaves coordinates untouched when the menu fits inside the viewport', () => {
    expect(fitMenuToViewport({ width: 180, height: 200 }, 100, 120, 1024, 768)).toEqual({
      x: 100,
      y: 120,
    });
  });

  it('snaps x and y back inside the viewport with an 8px margin when overflowing', () => {
    expect(fitMenuToViewport({ width: 200, height: 300 }, 900, 600, 1024, 768)).toEqual({
      x: 816,
      y: 460,
    });
  });

  it('clamps to the margin when the menu is larger than the viewport', () => {
    expect(fitMenuToViewport({ width: 500, height: 600 }, 100, 100, 320, 400)).toEqual({
      x: 8,
      y: 8,
    });
  });
});

describe('fitSubmenu / fitSubmenuAt', () => {
  beforeEach(() => {
    Object.defineProperty(window, 'innerWidth', { value: 800, configurable: true });
    Object.defineProperty(window, 'innerHeight', { value: 600, configurable: true });
  });

  function makeAnchor(rect: Partial<DOMRect>) {
    const anchor = document.createElement('div');
    anchor.className = 'submenu-anchor';
    const sub = document.createElement('div');
    sub.className = 'submenu';
    sub.getBoundingClientRect = () =>
      ({
        left: 0,
        top: 0,
        right: 300,
        bottom: 200,
        width: 180,
        height: 200,
        x: 0,
        y: 0,
        toJSON: () => ({}),
        ...rect,
      }) as DOMRect;
    anchor.appendChild(sub);
    return { anchor, sub };
  }

  it('flips left when right edge exceeds innerWidth - 8 and removes flip-left when it fits', () => {
    const { anchor, sub } = makeAnchor({ right: 795, bottom: 200, height: 200 });
    fitSubmenuAt(anchor);
    expect(sub.classList.contains('flip-left')).toBe(true);
    expect(sub.style.top).toBe('');
    expect(sub.style.visibility).toBe('');

    sub.getBoundingClientRect = () =>
      ({ left: 0, top: 0, right: 500, bottom: 200, width: 180, height: 200, x: 0, y: 0, toJSON: () => ({}) }) as DOMRect;
    fitSubmenuAt(anchor);
    expect(sub.classList.contains('flip-left')).toBe(false);
  });

  it('shifts submenu upward on bottom overflow, clamped to -(height - 40)', () => {
    const { anchor, sub } = makeAnchor({ right: 300, bottom: 650, height: 200 });
    fitSubmenuAt(anchor);
    // overflow = 650 - 592 = 58 -> -58 (within -160 floor)
    expect(sub.style.top).toBe('-58px');

    sub.getBoundingClientRect = () =>
      ({ left: 0, top: 0, right: 300, bottom: 900, width: 180, height: 100, x: 0, y: 0, toJSON: () => ({}) }) as DOMRect;
    fitSubmenuAt(anchor);
    // overflow = 900 - 592 = 308 -> clamped to -(100 - 40) = -60
    expect(sub.style.top).toBe('-60px');
  });

  it('restores previous inline display and works via MouseEvent currentTarget', () => {
    const { anchor, sub } = makeAnchor({ right: 820, bottom: 200, height: 150 });
    sub.style.display = 'none';
    fitSubmenu({ currentTarget: anchor } as unknown as MouseEvent);
    expect(sub.style.display).toBe('none');
    expect(sub.classList.contains('flip-left')).toBe(true);
  });

  it('is a no-op when no direct .submenu child exists', () => {
    const anchor = document.createElement('div');
    expect(() => fitSubmenuAt(anchor)).not.toThrow();
  });
});
