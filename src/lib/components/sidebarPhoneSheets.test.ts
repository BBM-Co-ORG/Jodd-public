// @vitest-environment jsdom
//
// Task 2.7, Sidebar half: on an Android phone the folder and tag long-press
// menus open as bottom sheets (Modal phone="sheet") with the same items in
// the same order; desktop and tablet keep the anchored .folder-menu. The
// "For ⌄" account picker (spec 2026-11-12 §3) follows the same rule.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import './__fixtures__/dialogStub';
import { mount, unmount, flushSync } from 'svelte';

vi.mock('../stores/platform', async () => {
  const { writable } = await import('svelte/store');
  return { isAndroid: writable(false), supportsIcloud: writable(true), isMacos: writable(false) };
});
vi.mock('../stores/viewport', async () => {
  const { writable } = await import('svelte/store');
  return { androidLayoutMode: writable('phone') };
});

const invoke = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn() }));
vi.mock('@tauri-apps/api/app', () => ({ getVersion: () => Promise.resolve('0.0.0-test') }));
vi.mock('@tauri-apps/api/event', () => ({
  listen: () => Promise.resolve(() => {}),
  emit: () => Promise.resolve(),
}));

import Sidebar from './Sidebar.svelte';
import PhoneTagsPane from './PhoneTagsPane.svelte';
import { phonePaneAccount } from '../stores/phonePanes';
import { scopeChoice } from '../stores/sidebarScope';
import type { Writable } from 'svelte/store';
import { isAndroid as isAndroidReadonly } from '../stores/platform';
import { androidLayoutMode as layoutReadonly } from '../stores/viewport';
import { backLabel, handlePopState, initPhoneNavHistory, navigateToPane, overlayFromHistoryState, paneFromHistoryState } from '../stores/phoneNav';
import { get } from 'svelte/store';
import { studioRequest } from '../studio';
import {
  accounts, notes, noteIndex, currentAccount, selectedFolder, selectedTags,
  selectedSmartFolder, hydratedFolders, setAccountNoteTags, error,
} from '../stores/notes';
import { pinnedFolders } from '../stores/folderPins';

const isAndroid = isAndroidReadonly as unknown as Writable<boolean>;
const layout = layoutReadonly as unknown as Writable<string>;

const ACCOUNT = {
  id: 'gmail:a@b.com', email: 'a@b.com', added_at: '2026-09-15T00:00:00Z',
  backend_kind: 'gmail', status: 'active',
};

// SQLite's folder pins, as `set_folder_pin` / `list_pinned_folders` see them.
let pinnedInDb: string[] = [];
let failPinWrites = false;

function routeCommand(cmd: string, args?: Record<string, unknown>): unknown {
  switch (cmd) {
    case 'list_pinned_folders':
      return [...pinnedInDb];
    case 'set_folder_pin': {
      if (failPinWrites) throw new Error('disk full');
      const path = args!.path as string;
      pinnedInDb = pinnedInDb.filter((p) => p !== path);
      if (args!.pinned) pinnedInDb.push(path);
      return null;
    }
    case 'list_folders':
      return ['Notes', 'Notes/Work', 'Notes/Home'];
    case 'list_folder_kinds':
      return [];
    case 'backend_capabilities':
      return { has_trash: true, writes: { notes: true, relocate: true, folders: true, sidecars: true } };
    case 'count_pending_pushes':
      return { notes: 0, deletes: 0, pins: 0, folders: 0 };
    default:
      return [];
  }
}

const commandCalls = () => invoke.mock.calls.filter((c) => c[0] !== 'platform_name');

let host: HTMLElement;
let component: ReturnType<typeof mount> | undefined;

const sheet = () => document.querySelector<HTMLDialogElement>('dialog[data-presentation="sheet"]');
const labelOf = (b: Element) => b.querySelector('.label')?.textContent?.trim();
const buttonByLabel = (root: ParentNode, label: string) =>
  Array.from(root.querySelectorAll<HTMLButtonElement>('button')).find((b) => labelOf(b) === label);
const click = (b: HTMLElement | undefined | null) => { expect(b).toBeTruthy(); b!.click(); flushSync(); };

async function mountSidebar() {
  component = mount(Sidebar, { target: host, props: { width: 200 } });
  flushSync();
  await vi.waitFor(() => expect(host.querySelector('.folder-item .folder-name[title="Work"]')).not.toBeNull());
}

function contextMenuOn(el: Element) {
  el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 10, clientY: 10 }));
  flushSync();
}
const workRow = () => host.querySelector('.folder-item .folder-name[title="Work"]')!.closest('.folder-item')!;

beforeEach(() => {
  // Views start closed (lib/sidebarFolds.ts); these tests tap its rows.
  localStorage.setItem('jodd.sidebar.viewsOpen', 'true');
  localStorage.removeItem('jodd.sidebar.pinnedCollapsed');
  invoke.mockReset();
  invoke.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
    try {
      return Promise.resolve(routeCommand(cmd, args));
    } catch (e) {
      return Promise.reject(e);
    }
  });
  pinnedInDb = [];
  failPinWrites = false;
  pinnedFolders.set({});
  error.set(null);
  notes.set([]);
  accounts.set([ACCOUNT as never]);
  currentAccount.set(ACCOUNT.id);
  selectedFolder.set('Notes');
  selectedTags.set(new Set());
  selectedSmartFolder.set(null);
  noteIndex.set(new Map());
  hydratedFolders.set(new Map());
  setAccountNoteTags(ACCOUNT.id, [{ uuid: 'u1', tag: 'groceries' }]);
  isAndroid.set(false);
  layout.set('phone');
  window.addEventListener('popstate', handlePopState);
  host = document.createElement('div');
  document.body.appendChild(host);
});

afterEach(async () => {
  if (component) unmount(component);
  component = undefined;
  host?.remove();
  // Unmounting a sheet pops its history entry asynchronously: let that land
  // before the next test starts, or its popstate leaks into it.
  await vi.waitFor(() => expect(overlayFromHistoryState(history.state)).toBeNull());
  window.removeEventListener('popstate', handlePopState);
});

describe('folder pins (spec 2026-12-10-folder-pins-design)', () => {
  // `.pinned-folder` is each pinned row, desktop and phone alike.
  const pinnedGroup = () => host.querySelector('.pinned-folder');
  const pinnedNames = () =>
    Array.from(host.querySelectorAll('.pinned-folder .folder-name')).map((n) => n.textContent!.trim());

  it('Pin folder puts it at the top at once, and Unpin takes it away', async () => {
    await mountSidebar();
    expect(pinnedGroup()).toBeNull();
    contextMenuOn(workRow());
    click(buttonByLabel(host, 'Pin folder'));
    // Local-first: the group is there before the backend has answered.
    expect(pinnedNames()).toEqual(['Work']);
    expect(invoke).toHaveBeenCalledWith('set_folder_pin', { accountId: ACCOUNT.id, path: 'Notes/Work', pinned: true });
    // Still in its place in the tree, too.
    expect(workRow()).toBeTruthy();

    // The pinned row opens the folder.
    click(host.querySelector<HTMLElement>('.pinned-folder'));
    expect(get(selectedFolder)).toBe('Notes/Work');

    contextMenuOn(workRow());
    click(buttonByLabel(host, 'Unpin folder'));
    expect(pinnedGroup()).toBeNull();
    expect(invoke).toHaveBeenCalledWith('set_folder_pin', { accountId: ACCOUNT.id, path: 'Notes/Work', pinned: false });
  });

  it('a pin the backend refuses is taken back and said', async () => {
    await mountSidebar();
    failPinWrites = true;
    contextMenuOn(workRow());
    click(buttonByLabel(host, 'Pin folder'));
    expect(pinnedNames()).toEqual(['Work']);
    await vi.waitFor(() => expect(pinnedGroup()).toBeNull());
    expect(get(error)).toMatch(/pin the folder/);
  });

  it('a pin already in SQLite (another device) shows on load, on the phone too', async () => {
    pinnedInDb = ['Notes/Home'];
    await mountSidebar();
    await vi.waitFor(() => expect(pinnedNames()).toEqual(['Home']));
    unmount(component!);
    component = undefined;
    host.replaceChildren();

    isAndroid.set(true);
    await mountSidebar();
    await vi.waitFor(() => expect(pinnedNames()).toEqual(['Home']));
  });

  const PINNED_NOTE = {
    id: 'm1', uuid: 'n-pinned', title: 'Shopping list', body_html: '', date: '2026-12-01T00:00:00Z',
    label: 'Notes/Home', account_id: ACCOUNT.id, pinned: true,
  };
  const pinnedNoteNames = () =>
    Array.from(host.querySelectorAll('.pinned-note .folder-name')).map((n) => n.textContent!.trim());

  it('a pinned note sits in Pinned too, and opens through the open-note route, desktop and phone', async () => {
    notes.set([PINNED_NOTE, { ...PINNED_NOTE, uuid: 'n-plain', title: 'Plain', pinned: false }] as never);
    for (const android of [false, true]) {
      isAndroid.set(android);
      await mountSidebar();
      await vi.waitFor(() => expect(pinnedNoteNames()).toEqual(['Shopping list']));
      const opened = vi.fn();
      const onOpen = (e: Event) => opened((e as CustomEvent).detail);
      window.addEventListener('jodd:open-note', onOpen);
      click(host.querySelector<HTMLElement>('.pinned-note'));
      window.removeEventListener('jodd:open-note', onOpen);
      expect(opened).toHaveBeenCalledWith({ accountId: ACCOUNT.id, uuid: 'n-pinned' });
      unmount(component!);
      component = undefined;
      host.replaceChildren();
    }
  });

  it('Pinned folds, says how many it hides, and stays folded after a remount', async () => {
    pinnedInDb = ['Notes/Home'];
    notes.set([PINNED_NOTE] as never);
    await mountSidebar();
    await vi.waitFor(() => expect(pinnedNames()).toEqual(['Home']));
    const toggle = () => host.querySelector<HTMLButtonElement>('.pinned-toggle')!;
    expect(toggle().getAttribute('aria-expanded')).toBe('true');
    click(toggle());
    expect(pinnedNames()).toEqual([]);
    expect(pinnedNoteNames()).toEqual([]);
    expect(toggle().querySelector('.pinned-total')?.textContent).toBe('2');
    // The tree still has the folder; only the shortcut is folded away.
    expect(host.querySelector('.folder-item .folder-name[title="Home"]')).not.toBeNull();

    unmount(component!);
    component = undefined;
    host.replaceChildren();
    await mountSidebar();
    expect(host.querySelector('.pinned-toggle')!.getAttribute('aria-expanded')).toBe('false');
    click(host.querySelector<HTMLButtonElement>('.pinned-toggle'));
    await vi.waitFor(() => expect(pinnedNames()).toEqual(['Home']));
  });

  it('a Folders label marks where the tree starts again, only when something is pinned', async () => {
    await mountSidebar();
    expect(host.querySelector('.folders-header')).toBeNull();
    notes.set([PINNED_NOTE] as never);
    flushSync();
    await vi.waitFor(() => expect(host.querySelector('.folders-header')).not.toBeNull());
  });

  it('the Notes root has no Pin item', async () => {
    await mountSidebar();
    const root = Array.from(host.querySelectorAll('.folder-item')).find(
      (r) => r.querySelector('.folder-name')?.textContent?.trim() === 'Notes',
    );
    contextMenuOn(root!);
    expect(buttonByLabel(host, 'Pin folder')).toBeUndefined();
  });
});

describe('folder menu', () => {
  it('"Generate with Studio…" asks for the Studio dialog on that folder, desktop and phone', async () => {
    await mountSidebar();
    contextMenuOn(workRow());
    click(buttonByLabel(host, 'Generate with Studio…'));
    expect(get(studioRequest)).toEqual({ accountId: ACCOUNT.id, label: 'Notes/Work' });
    expect(host.querySelector('.folder-menu')).toBeNull();
    studioRequest.set(null);
    unmount(component!);
    component = undefined;
    host.replaceChildren();

    isAndroid.set(true);
    await mountSidebar();
    contextMenuOn(workRow());
    await vi.waitFor(() => expect(sheet()).not.toBeNull());
    click(buttonByLabel(sheet()!, 'Generate with Studio…'));
    expect(get(studioRequest)).toEqual({ accountId: ACCOUNT.id, label: 'Notes/Work' });
    studioRequest.set(null);
  });

  it('desktop still renders the anchored menu', async () => {
    await mountSidebar();
    contextMenuOn(workRow());
    expect(host.querySelector('.folder-menu')).not.toBeNull();
    expect(document.querySelector('dialog[data-presentation]')).toBeNull();
  });

  it('phone long-press opens a sheet with the same item labels as desktop', async () => {
    await mountSidebar();
    contextMenuOn(workRow());
    const desktop = Array.from(host.querySelectorAll('.folder-menu .item .label'))
      .filter((l) => !l.closest('.submenu'))
      .map((l) => l.textContent!.trim());
    expect(desktop).toEqual(['Ask Jodd about this folder', 'New note here', 'Generate with Studio…', 'Publish as Claude Code skill…', 'Pin folder', 'New sub-folder', 'Rename', 'Delete', 'Move to']);
    unmount(component!);
    component = undefined;
    host.replaceChildren();

    isAndroid.set(true);
    await mountSidebar();
    contextMenuOn(workRow());
    await vi.waitFor(() => expect(sheet()).not.toBeNull());
    expect(host.querySelector('.folder-menu')).toBeNull();
    // Same items; only Delete moves, to the end (ruling R17).
    const phone = Array.from(sheet()!.querySelectorAll('.sheet-menu .item .label')).map((l) => l.textContent!.trim());
    expect(phone).toEqual(['Ask Jodd about this folder', 'New note here', 'Generate with Studio…', 'Pin folder', 'New sub-folder', 'Rename', 'Move to', 'Delete']);
    // The one desktop-only item: Claude Code does not run on Android
    // (spec 2026-11-05 §7).
    const desktopOnly = ['Publish as Claude Code skill…'];
    expect([...phone].sort()).toEqual(desktop.filter((l) => !desktopOnly.includes(l)).sort());
    const rows = Array.from(sheet()!.querySelectorAll('.sheet-menu > .item'));
    expect(rows[rows.length - 1].classList.contains('danger')).toBe(true);
    expect(sheet()!.querySelector('h2')!.textContent).toBe('Work');
    expect(buttonByLabel(sheet()!, 'Delete')!.classList.contains('danger')).toBe(true);
  });

  it('the layout leaving phone while the sheet is open closes the menu', async () => {
    isAndroid.set(true);
    await mountSidebar();
    contextMenuOn(workRow());
    await vi.waitFor(() => expect(sheet()).not.toBeNull());
    layout.set('tablet');
    await vi.waitFor(() => expect(sheet()).toBeNull());
    expect(host.querySelector('.folder-menu')).toBeNull();
  });

  it('Move to is a second level in the same sheet; picking a target moves and closes', async () => {
    isAndroid.set(true);
    await mountSidebar();
    contextMenuOn(workRow());
    await vi.waitFor(() => expect(sheet()).not.toBeNull());

    click(buttonByLabel(sheet()!, 'Move to'));
    expect(document.querySelectorAll('dialog').length).toBe(1);
    expect(buttonByLabel(sheet()!, 'Back')).toBeTruthy();
    expect(buttonByLabel(sheet()!, 'Rename')).toBeUndefined();
    click(buttonByLabel(sheet()!, 'Back'));
    expect(buttonByLabel(sheet()!, 'Rename')).toBeTruthy();

    click(buttonByLabel(sheet()!, 'Move to'));
    click(buttonByLabel(sheet()!, 'Home'));
    await vi.waitFor(() => expect(sheet()).toBeNull());
    await vi.waitFor(() => expect(commandCalls().some((c) => /move_folder/.test(String(c[0])))).toBe(true));
  });

  it('Rename closes the sheet, then asks for the name', async () => {
    isAndroid.set(true);
    await mountSidebar();
    contextMenuOn(workRow());
    await vi.waitFor(() => expect(sheet()).not.toBeNull());
    click(buttonByLabel(sheet()!, 'Rename'));
    await vi.waitFor(() => expect(document.querySelector('dialog[data-presentation="alert"]')).not.toBeNull());
    expect(sheet()).toBeNull();
  });

  it('New note here closes the sheet into the list pane, then opens the note pane', async () => {
    isAndroid.set(true);
    history.replaceState(null, '', location.href); // a fresh page: no stack for init to unwind
    initPhoneNavHistory();
    history.replaceState({ pane: 'folders', depth: 0 }, '', location.href);
    await mountSidebar();
    contextMenuOn(workRow());
    await vi.waitFor(() => expect(overlayFromHistoryState(history.state)).not.toBeNull());

    click(buttonByLabel(sheet()!, 'New note here'));

    await vi.waitFor(() => expect(sheet()).toBeNull());
    expect(overlayFromHistoryState(history.state)).toBeNull();
    expect(paneFromHistoryState(history.state)).toBe('list');
    expect(history.state.depth).toBe(1);
    // The list it closed into is titled by the folder (Task 4.2): the note
    // opened above it names it in its Back.
    navigateToPane('note');
    expect(get(backLabel)).toBe('Work');
  });

  it('a pointerdown on a sheet row does not close it before the tap lands', async () => {
    isAndroid.set(true);
    await mountSidebar();
    contextMenuOn(workRow());
    await vi.waitFor(() => expect(sheet()).not.toBeNull());
    buttonByLabel(sheet()!, 'Rename')!.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    flushSync();
    expect(sheet()).not.toBeNull();
  });
});

describe('tag menu', () => {
  async function openTagMenu() {
    await mountSidebar();
    if (!host.querySelector('.tag-pill')) host.querySelector<HTMLElement>('.tags-toggle')!.click();
    flushSync();
    const pill = host.querySelector('.tag-pill');
    expect(pill, `tag pill not found: ${host.textContent}`).toBeTruthy();
    contextMenuOn(pill!);
  }

  it('desktop still renders the anchored menu', async () => {
    await openTagMenu();
    expect(host.querySelector('.folder-menu')).not.toBeNull();
    expect(document.querySelector('dialog[data-presentation]')).toBeNull();
  });

  // Task 4.3: on the phone the tags are the Tags pane's (PhoneTagsPane), not
  // the Sidebar's, and so is their long-press sheet.
  async function openPhoneTagMenu() {
    isAndroid.set(true);
    phonePaneAccount.set(ACCOUNT.id);
    component = mount(PhoneTagsPane, { target: host });
    flushSync();
    const row = host.querySelector('.tag-row[data-tag="groceries"]');
    expect(row, `tag row not found: ${host.textContent}`).toBeTruthy();
    contextMenuOn(row!);
  }

  it('a tablet tag menu does not survive rotating to the phone, nor come back after', async () => {
    isAndroid.set(true);
    layout.set('tablet');
    await openTagMenu();
    expect(host.querySelector('.folder-menu')).not.toBeNull();
    layout.set('phone');
    flushSync();
    expect(host.querySelector('.folder-menu')).toBeNull();
    expect(sheet()).toBeNull();
    layout.set('tablet');
    flushSync();
    await vi.waitFor(() => expect(host.querySelector('.folder-item .folder-name[title="Work"]')).not.toBeNull());
    expect(host.querySelector('.folder-menu')).toBeNull();
  });

  it('the phone Sidebar has no tag pills: the Tags pane holds them', async () => {
    isAndroid.set(true);
    await mountSidebar();
    expect(host.querySelector('.tag-pill')).toBeNull();
    expect(host.querySelector('.tags-header')).toBeNull();
    expect(host.querySelector('[data-row="tags"]')).not.toBeNull();
  });

  it('the layout leaving phone while the sheet is open closes the menu', async () => {
    await openPhoneTagMenu();
    await vi.waitFor(() => expect(sheet()).not.toBeNull());
    layout.set('tablet');
    await vi.waitFor(() => expect(sheet()).toBeNull());
    expect(host.querySelector('.folder-menu')).toBeNull();
    layout.set('phone');
    flushSync();
    expect(sheet()).toBeNull();
  });

  it('phone opens a sheet titled #tag with Rename tag and Delete tag (danger last)', async () => {
    await openPhoneTagMenu();
    await vi.waitFor(() => expect(sheet()).not.toBeNull());
    expect(sheet()!.querySelector('h2')!.textContent).toBe('#groceries');
    const labels = Array.from(sheet()!.querySelectorAll('.sheet-menu .item .label')).map((l) => l.textContent!.trim());
    expect(labels).toEqual(['Rename tag', 'Delete tag']);
    expect(buttonByLabel(sheet()!, 'Delete tag')!.classList.contains('danger')).toBe(true);
  });
});

describe('sheet rows', () => {
  // Every sheet menu's rows come from one shared stylesheet (fix round 1 of
  // Task 4.3), loaded once by main.ts; the Sidebar keeps only its own row kinds.
  it('are touch-sized, from tokens only, in the shared sheet stylesheet', async () => {
    const { readFileSync } = await import('node:fs');
    const css = readFileSync('src/styles/sheet-menu.css', 'utf8');
    expect(css).toMatch(/\.sheet-menu \.item \{[^}]*min-height: var\(--touch-target\)/);
    expect(css).not.toMatch(/(padding|margin|gap)[\w-]*:[^;]*\d+px/);
    expect(readFileSync('src/main.ts', 'utf8')).toMatch(/import '\.\/styles\/sheet-menu\.css'/);
    const src = readFileSync('src/lib/components/sidebar/SidebarMenus.svelte', 'utf8');
    const start = src.indexOf('Phone bottom sheets');
    expect(start).toBeGreaterThan(0);
    const block = src.slice(start, src.indexOf('</style>'));
    expect(block).not.toMatch(/\.sheet-menu \.item \{/);
    expect(block).not.toMatch(/(padding|margin|gap)[\w-]*:[^;]*\d+px/);
  });
});

// ─── The "For ⌄" account picker (spec 2026-11-12 §3) ────────────────────────
// One component on both layouts: an anchored menu on desktop and tablet, a
// bottom sheet on the phone, with the same rows in the same order.
describe('account picker', () => {
  const OTHER = {
    id: 'icloud:c@d.com', email: 'c@d.com', added_at: '2026-09-15T00:00:00Z',
    backend_kind: 'icloud', status: 'active',
  };
  afterEach(() => {
    scopeChoice.set(null);
    localStorage.removeItem('jodd.sidebar.scopeAccount');
  });

  it('phone: a sheet titled for what it changes, a check on the account shown, its state on each row', async () => {
    isAndroid.set(true);
    accounts.set([ACCOUNT as never, { ...OTHER, blocked_reason: 'Signed out. Sign in again.' } as never]);
    await mountSidebar();
    click(host.querySelector<HTMLButtonElement>('.scope-button'));
    await vi.waitFor(() => expect(sheet()).not.toBeNull());
    expect(sheet()!.querySelector('h2')!.textContent).toBe('Show views and tags for');
    const rows = Array.from(sheet()!.querySelectorAll<HTMLButtonElement>('.scope-menu .item'));
    // All accounts first (spec 2026-11-13 §3.1), then each account.
    expect(rows.map((r) => r.dataset.accountId)).toEqual(['*all', ACCOUNT.id, OTHER.id]);
    expect(rows[0].textContent!.trim()).toBe('All accounts');
    expect(rows[0].getAttribute('aria-current')).toBeNull();
    expect(rows[1].getAttribute('aria-current')).toBe('true');
    expect(rows[2].getAttribute('aria-current')).toBeNull();
    expect(rows[2].querySelector('.scope-mark[data-mark="alert"]')!.getAttribute('aria-label')).toMatch(/^Sync blocked/);
    // The sheet rows are the shared touch-sized rows (sheet-menu.css).
    expect(sheet()!.querySelector('.sheet-menu')).not.toBeNull();
    click(rows[2]);
    await vi.waitFor(() => expect(sheet()).toBeNull());
    expect(host.querySelector('.scope-button')!.getAttribute('data-scope-account')).toBe(OTHER.id);
    // The list and the current account stay where they were.
    expect(get(currentAccount)).toBe(ACCOUNT.id);
    expect(get(selectedFolder)).toBe('Notes');
  });

  it('desktop: the same rows as an anchored menu, not a sheet', async () => {
    isAndroid.set(false);
    accounts.set([ACCOUNT as never, OTHER as never]);
    await mountSidebar();
    click(host.querySelector<HTMLButtonElement>('.scope-button'));
    expect(sheet()).toBeNull();
    const rows = Array.from(document.querySelectorAll<HTMLButtonElement>('.popover .scope-menu .item'));
    expect(rows.map((r) => r.dataset.accountId)).toEqual(['*all', ACCOUNT.id, OTHER.id]);
    expect(host.querySelector('.scope-button')!.getAttribute('aria-expanded')).toBe('true');
  });

  it('All accounts: the button names it, with no mark; the list and account stay', async () => {
    isAndroid.set(false);
    accounts.set([ACCOUNT as never, { ...OTHER, blocked_reason: 'Signed out. x' } as never]);
    await mountSidebar();
    click(host.querySelector<HTMLButtonElement>('.scope-button'));
    click(document.querySelector<HTMLButtonElement>('.popover .scope-menu .item[data-account-id="*all"]'));
    const btn = host.querySelector<HTMLButtonElement>('.scope-button')!;
    expect(btn.getAttribute('data-scope-account')).toBe('*all');
    expect(btn.querySelector('.scope-name')!.textContent).toBe('All accounts');
    expect(btn.querySelector('.scope-backend')).toBeNull();
    expect(btn.querySelector('.scope-mark')).toBeNull();
    expect(localStorage.getItem('jodd.sidebar.scopeAccount')).toBe('*all');
    expect(get(currentAccount)).toBe(ACCOUNT.id);
    expect(get(selectedFolder)).toBe('Notes');
  });

  it('touch size on the phone, desktop hit area elsewhere, tokens only', async () => {
    const { readFileSync } = await import('node:fs');
    const src = readFileSync('src/lib/components/sidebar/ScopePicker.svelte', 'utf8');
    const css = src.slice(src.indexOf('<style>'));
    expect(css).toMatch(/\.scope-button \{[^}]*min-height: var\(--hit-target-desktop\)/);
    expect(css).toMatch(/\.touch \.scope-button \{[^}]*min-height: var\(--touch-target\)/);
    expect(css).not.toMatch(/(padding|margin|gap)[\w-]*:[^;]*\d+px/);
  });
});
