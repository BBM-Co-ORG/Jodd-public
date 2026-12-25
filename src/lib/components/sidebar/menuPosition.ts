// Viewport-fit geometry for the Sidebar's anchored context menus and hover
// submenus, keeping them inside the window bounds without clipping.

export interface RectSize {
  width: number;
  height: number;
}

/**
 * Clamp an anchored menu's `(x, y)` coordinates so a box of `rect` size stays
 * inside the viewport with a `margin`px inset.
 */
export function fitMenuToViewport(
  rect: RectSize,
  x: number,
  y: number,
  viewportWidth: number = window.innerWidth,
  viewportHeight: number = window.innerHeight,
  margin: number = 8,
): { x: number; y: number } {
  return {
    x: x + rect.width > viewportWidth ? Math.max(margin, viewportWidth - rect.width - margin) : x,
    y: y + rect.height > viewportHeight ? Math.max(margin, viewportHeight - rect.height - margin) : y,
  };
}

// Submenu viewport-fit for the "Move to" hover flyout — identical to
// NoteContextMenu's fitSubmenu, kept in lockstep so the two Move-to
// affordances behave the same, not just look the same.
export function fitSubmenu(e: MouseEvent): void {
  fitSubmenuAt(e.currentTarget as HTMLElement);
}

export function fitSubmenuAt(anchor: HTMLElement): void {
  const sub = anchor.querySelector(':scope > .submenu') as HTMLElement | null;
  if (!sub) return;
  const prevDisplay = sub.style.display;
  sub.style.display = 'block';
  sub.style.visibility = 'hidden';
  const rect = sub.getBoundingClientRect();
  sub.style.display = prevDisplay;
  sub.style.visibility = '';
  if (rect.right > window.innerWidth - 8) {
    sub.classList.add('flip-left');
  } else {
    sub.classList.remove('flip-left');
  }
  const overflow = rect.bottom - (window.innerHeight - 8);
  if (overflow > 0) {
    const newTop = Math.max(-(rect.height - 40), -overflow);
    sub.style.top = `${newTop}px`;
  } else {
    sub.style.top = '';
  }
}
