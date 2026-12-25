// @vitest-environment jsdom
import './__fixtures__/dialogStub';
import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { mount, unmount, flushSync, tick } from 'svelte';
import { get } from 'svelte/store';

const invokeMock = vi.hoisted(() => vi.fn());

vi.mock('@tauri-apps/api/core', () => ({
  invoke: invokeMock,
}));

import CommandPalette from './CommandPalette.svelte';
import { commandPaletteOpen, settingsRoute } from '../stores/ui';
import { accounts, currentAccount } from '../stores/notes';
import { viewsByAccount } from '../views/viewsStore';
import { clearRecentNotes, recordRecentNote } from '../palette/recentNotes';
import type { Account } from '../types';

let host: HTMLDivElement;
let component: ReturnType<typeof mount> | null = null;

beforeEach(() => {
  HTMLElement.prototype.scrollIntoView = vi.fn();

  invokeMock.mockReset();
  invokeMock.mockImplementation(async (cmd: string) => {
    if (cmd === 'list_folders') return ['Notes', 'Notes/Work'];
    if (cmd === 'search_palette') {
      return [
        {
          account_id: 'gmail:a@example.com',
          uuid: 'u-hit',
          title: 'Quarterly Roadmap',
          label: 'Notes/Work',
          snippet: 'Key milestones for Q4',
          modified_ms: 1000,
          pinned: false,
        },
      ];
    }
    return [];
  });

  accounts.set([
    { id: 'gmail:a@example.com', email: 'a@example.com', backend_kind: 'gmail', status: 'active' } as Account,
  ]);
  currentAccount.set('gmail:a@example.com');
  viewsByAccount.set({});
  clearRecentNotes();
  recordRecentNote({ account_id: 'gmail:a@example.com', uuid: 'u-recent', title: 'Recent Doc', label: 'Notes' });
  commandPaletteOpen.set(false);
  settingsRoute.set(null);

  host = document.createElement('div');
  document.body.appendChild(host);
});

afterEach(() => {
  commandPaletteOpen.set(false);
  if (component) {
    unmount(component);
    component = null;
  }
  host.remove();
});

describe('CommandPalette', () => {
  it('renders combobox + listbox inside Modal[data-size="palette"] and runs active item on Enter', async () => {
    const onOpenNote = vi.fn();
    component = mount(CommandPalette, {
      target: host,
      props: { onOpenNote, onToggleSidebar: vi.fn() },
    });

    commandPaletteOpen.set(true);
    flushSync();
    await tick();

    const dialog = host.querySelector('dialog');
    expect(dialog?.getAttribute('data-size')).toBe('palette');

    const input = host.querySelector<HTMLInputElement>('input[role="combobox"]')!;
    expect(input).toBeTruthy();
    expect(input.getAttribute('aria-controls')).toBe('palette-results');
    expect(input.getAttribute('aria-activedescendant')).toBe('palette-opt-0');

    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    flushSync();
    expect(onOpenNote).toHaveBeenCalledWith('gmail:a@example.com', 'u-recent');
    expect(get(commandPaletteOpen)).toBe(false);
  });

  it('searches via search_palette IPC and opens clicked note hit', async () => {
    vi.useFakeTimers();
    try {
      const onOpenNote = vi.fn();
      component = mount(CommandPalette, {
        target: host,
        props: { onOpenNote, onToggleSidebar: vi.fn() },
      });

      commandPaletteOpen.set(true);
      flushSync();
      await tick();

      const input = host.querySelector<HTMLInputElement>('input[role="combobox"]')!;
      input.value = 'Roadmap';
      input.dispatchEvent(new Event('input', { bubbles: true }));
      flushSync();
      await vi.advanceTimersByTimeAsync(100);
      await tick();
      flushSync();

      expect(invokeMock).toHaveBeenCalledWith('search_palette', { query: 'Roadmap', limit: 25 });
      const row = [...host.querySelectorAll<HTMLButtonElement>('[role="option"]')].find((b) =>
        b.textContent?.includes('Quarterly Roadmap'),
      )!;
      expect(row).toBeTruthy();
      row.click();
      flushSync();
      expect(onOpenNote).toHaveBeenCalledWith('gmail:a@example.com', 'u-hit');
      expect(get(commandPaletteOpen)).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it('intercepts Mod+P inside palette to close without triggering browser print', async () => {
    component = mount(CommandPalette, {
      target: host,
      props: { onOpenNote: vi.fn(), onToggleSidebar: vi.fn() },
    });

    commandPaletteOpen.set(true);
    flushSync();
    await tick();

    const input = host.querySelector<HTMLInputElement>('input[role="combobox"]')!;
    const ev = new KeyboardEvent('keydown', {
      key: 'p',
      code: 'KeyP',
      metaKey: true,
      cancelable: true,
      bubbles: true,
    });
    input.dispatchEvent(ev);
    flushSync();

    expect(ev.defaultPrevented).toBe(true);
    expect(get(commandPaletteOpen)).toBe(false);
  });

  it('supports ArrowDown / ArrowUp wrapping and End / Home navigation', async () => {
    component = mount(CommandPalette, {
      target: host,
      props: { onOpenNote: vi.fn(), onToggleSidebar: vi.fn() },
    });

    commandPaletteOpen.set(true);
    flushSync();
    await tick();

    const input = host.querySelector<HTMLInputElement>('input[role="combobox"]')!;
    const options = host.querySelectorAll('[role="option"]');
    expect(options.length).toBeGreaterThan(2);

    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true, cancelable: true }));
    flushSync();
    expect(input.getAttribute('aria-activedescendant')).toBe(`palette-opt-${options.length - 1}`);

    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true, cancelable: true }));
    flushSync();
    expect(input.getAttribute('aria-activedescendant')).toBe('palette-opt-0');

    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', bubbles: true, cancelable: true }));
    flushSync();
    expect(input.getAttribute('aria-activedescendant')).toBe(`palette-opt-${options.length - 1}`);

    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Home', bubbles: true, cancelable: true }));
    flushSync();
    expect(input.getAttribute('aria-activedescendant')).toBe('palette-opt-0');
  });
});
