// @vitest-environment jsdom
//
// Account identity changed from a bare email to `{backend}:{email}` (see
// docs/superpowers/sdd/2026-08-19-account-identity), which makes it possible
// to hold two accounts with the SAME email on different backends
// (gmail:a@b.com and microsoft:a@b.com). The address alone can no longer
// tell them apart in the UI, so the backend must be named beside the
// address unconditionally — not only once a collision is detected.
import { get } from 'svelte/store';
import './__fixtures__/dialogStub';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { mount, unmount, flushSync, tick } from 'svelte';
import { readFileSync } from 'node:fs';
import {
  accounts,
  notes,
  noteIndex,
  currentAccount,
  selectedFolder,
  selectedTags,
  selectedSmartFolder,
  hydratedFolders,
  noteTagsByAccount,
  setAccountNoteTags,
  tagsByAccount,
  tagScope,
} from '../stores/notes';
import { chooseScopeAccount, chooseAllAccounts, scopeChoice } from '../stores/sidebarScope';
import { setWorkspaceModule } from '../stores/workspaceModules';

const invoke = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn() }));
vi.mock('@tauri-apps/api/app', () => ({ getVersion: () => Promise.resolve('0.0.0-test') }));
vi.mock('@tauri-apps/api/event', () => ({
  listen: () => Promise.resolve(() => {}),
  emit: () => Promise.resolve(),
}));

import Sidebar from './Sidebar.svelte';
import AccountAddHost from './AccountAddHost.svelte';
import { SMART_FOLDER_NAMES } from '../viewName';
import { startAddAccount } from '../controllers/accountActions';
import { addAccountRequest } from '../stores/ui';

// Same email, two different backends — exactly the state this project makes
// reachable now that Account.id is qualified by backend.
const GMAIL_ACCOUNT = {
  id: 'gmail:a@b.com',
  email: 'a@b.com',
  added_at: '2026-08-12T11:58:15Z',
  backend_kind: 'gmail',
  status: 'active',
};
const MICROSOFT_ACCOUNT = {
  id: 'microsoft:a@b.com',
  email: 'a@b.com',
  added_at: '2026-08-12T11:58:15Z',
  backend_kind: 'microsoft',
  status: 'active',
};
// Managed SSH: ssh_key set (Jodd holds the private key), distinct from
// Advanced SSH's ssh_target-only accounts (the user's own ssh-agent/config).
const SSH_MANAGED_ACCOUNT = {
  id: 'ssh:jodd-zf',
  email: 'jodd-zf',
  added_at: '2026-09-27T00:00:00Z',
  backend_kind: 'ssh',
  status: 'active',
  ssh_target: 'jodd@jodd-zf',
  ssh_key: 'abc',
};

function routeCommand(cmd: string): unknown {
  switch (cmd) {
    case 'list_folders':
      return ['Notes'];
    case 'list_folder_kinds':
      return [['Notes', 'user']];
    case 'count_pending_pushes':
      return { notes: 0, deletes: 0, pins: 0, folders: 0 };
    case 'remove_account':
      return 'removed';
    default:
      return [];
  }
}

let host: HTMLElement;
// eslint-disable-next-line @typescript-eslint/no-explicit-any
let component: any;

async function settle() {
  for (let i = 0; i < 5; i++) {
    await tick();
    await Promise.resolve();
  }
  flushSync();
}

beforeEach(async () => {
  // Views start closed (Sidebar's VIEWS_OPEN_KEY); these tests click its rows.
  localStorage.setItem('jodd.sidebar.viewsOpen', 'true');
  invoke.mockReset();
  invoke.mockImplementation((cmd: string) => Promise.resolve(routeCommand(cmd)));
  notes.set([]);
  accounts.set([GMAIL_ACCOUNT, MICROSOFT_ACCOUNT]);
  currentAccount.set(GMAIL_ACCOUNT.id);
  selectedFolder.set('Notes');
  selectedTags.set(new Set());
  selectedSmartFolder.set(null);
  noteIndex.set(new Map());
  hydratedFolders.set(new Map());

  host = document.createElement('div');
  document.body.appendChild(host);
  component = mount(Sidebar, { target: host, props: { width: 200 } });
  flushSync();
  await settle();
});

afterEach(() => {
  if (component) unmount(component);
  host?.remove();
});

// Each assertion is scoped to its OWN account row. Asserting that /Gmail/ and
// /Outlook/ appear somewhere in the sidebar's text proves only that both words
// were rendered — it passes just as happily when the two labels are on the
// wrong rows, which for two accounts sharing an address is the exact failure
// the label exists to prevent.
function backendTagFor(accountId: string): string {
  const row = host.querySelector(`[data-account-id="${accountId}"]`);
  if (!row) throw new Error(`no sidebar row for account ${accountId}`);
  const tag = row.querySelector('.account-backend-tag');
  if (!tag) throw new Error(`account ${accountId} renders no backend label`);
  return tag.textContent?.trim() ?? '';
}

describe('Sidebar account backend labeling', () => {
  it('names the backend beside the address so two same-email accounts are distinguishable', () => {
    expect(backendTagFor(GMAIL_ACCOUNT.id)).toBe('Gmail');
    expect(backendTagFor(MICROSOFT_ACCOUNT.id)).toBe('Outlook');
  });
});

// Managed SSH's removal offers to revoke Jodd's key from the server
// (best-effort, on by default); every other backend, including Advanced SSH,
// gets no such offer since there is nothing there for Jodd to revoke.
describe('Sidebar account removal — Managed SSH revoke checkbox', () => {
  function openAccountPanel() {
    (host.querySelector('.account-chip') as HTMLButtonElement).click();
  }
  function removeButtonFor(email: string): HTMLButtonElement {
    const row = Array.from(host.querySelectorAll('.account-row')).find((r) =>
      r.textContent?.includes(email)
    );
    if (!row) throw new Error(`no account row for ${email}`);
    const button = row.querySelector('.account-row-remove');
    if (!button) throw new Error(`no remove button for ${email}`);
    return button as HTMLButtonElement;
  }
  function promptButtons(): HTMLButtonElement[] {
    return Array.from(host.querySelectorAll('.confirm-btn')) as HTMLButtonElement[];
  }

  beforeEach(async () => {
    accounts.set([GMAIL_ACCOUNT, SSH_MANAGED_ACCOUNT]);
    await settle();
  });

  it('offers to revoke the key when removing a Managed SSH account, and passes the choice through', async () => {
    openAccountPanel();
    await settle();
    removeButtonFor(SSH_MANAGED_ACCOUNT.email).click();
    await settle();

    const checkbox = host.querySelector('.confirm-checkbox input[type="checkbox"]') as HTMLInputElement;
    expect(checkbox, 'a Managed SSH removal must offer the revoke checkbox').toBeTruthy();
    expect(checkbox.checked, 'the checkbox defaults on, per spec').toBe(true);

    const buttons = promptButtons();
    buttons[buttons.length - 1].click(); // Confirm (the last confirm-btn)
    await settle();

    expect(invoke).toHaveBeenCalledWith('remove_account', expect.objectContaining({
      accountId: SSH_MANAGED_ACCOUNT.id,
      revokeKey: true,
    }));
  });

  // "Shows no checkbox, and sends revokeKey: null, when removing a non-Managed
  // account" moved to controllers/accountActions.test.ts: the action decides
  // both (a null checkboxLabel, revokeKey null). The two cases left here are
  // what only the mounted dialog shows — the checkbox, its default, its reset,
  // and its state reaching remove_account.

  it('resets the revoke checkbox to checked before each new removal attempt, not inheriting a stale uncheck', async () => {
    openAccountPanel();
    await settle();
    removeButtonFor(SSH_MANAGED_ACCOUNT.email).click();
    await settle();

    let checkbox = host.querySelector('.confirm-checkbox input[type="checkbox"]') as HTMLInputElement;
    checkbox.click(); // uncheck it
    await settle();
    expect(checkbox.checked).toBe(false);

    // Cancel this attempt (first confirm-btn). removeAccount returns before
    // touching accountPanelOpen when cancelled, so the panel is still open —
    // do not toggle it again here.
    promptButtons()[0].click();
    await settle();

    // Remove the same account again — must default back to checked.
    removeButtonFor(SSH_MANAGED_ACCOUNT.email).click();
    await settle();
    checkbox = host.querySelector('.confirm-checkbox input[type="checkbox"]') as HTMLInputElement;
    expect(checkbox.checked).toBe(true);
  });
});

// Settings › Accounts and the Sidebar's own panel both start Local Folder and
// SSH through `startAddAccount`, which publishes on `addAccountRequest`;
// AccountAddHost (always mounted by App.svelte) is the one that answers.
describe('Sidebar add-account requests reach the add host', () => {
  it('opens the easy SSH setup for an ssh request, and the advanced dialog for ssh_advanced', async () => {
    const addHost = mount(AccountAddHost, { target: host });
    flushSync();
    try {
      startAddAccount('ssh');
      await settle();
      expect(host.querySelector('[data-testid="easy-ssh-host"]')).toBeTruthy();

      startAddAccount('ssh_advanced');
      await settle();
      expect(host.textContent).toContain('Add SSH server');
    } finally {
      unmount(addHost);
    }
  });

  it("the panel's SSH buttons ask for the easy and advanced setup, and close the panel", async () => {
    const action = (label: string) => [...host.querySelectorAll<HTMLButtonElement>('.account-panel-action')]
      .find((b) => b.querySelector('.label')?.textContent?.trim() === label)!;
    host.querySelector<HTMLButtonElement>('.account-chip')!.click();
    flushSync();
    action('Add SSH Server').click();
    flushSync();
    expect(get(addAccountRequest)?.kind).toBe('ssh');
    expect(host.querySelector('.account-panel-action')).toBeNull();

    host.querySelector<HTMLButtonElement>('.account-chip')!.click();
    flushSync();
    action('Add SSH Server (advanced)').click();
    flushSync();
    expect(get(addAccountRequest)?.kind).toBe('ssh_advanced');
    addAccountRequest.set(null);
  });

  it('does not answer a request itself: with no add host mounted, the request waits', async () => {
    startAddAccount('ssh');
    await settle();
    expect(host.querySelector('[data-testid="easy-ssh-host"]')).toBeNull();
    expect(get(addAccountRequest)?.kind).toBe('ssh');
    addAccountRequest.set(null);
  });
});

// The Views rows, the list header and the empty pane all name a Smart Folder.
// They used to spell the names separately, so a rename could change one and
// not the others; the rows now read SMART_FOLDER_NAMES like viewName does.
describe('Sidebar Smart Folder rows', () => {
  function rowNames(kind: string): string[] {
    return Array.from(host.querySelectorAll(`[data-smart-folder="${kind}"] .folder-name`))
      .map((el) => el.textContent?.trim() ?? '');
  }

  it('names every Smart Folder row from SMART_FOLDER_NAMES', () => {
    for (const [kind, name] of Object.entries(SMART_FOLDER_NAMES)) {
      // One row: the Views are the workspace's, shown once for the current
      // account (spec 2026-11-10 §1), not once per account.
      expect(rowNames(kind), `row for ${kind}`).toEqual([name]);
    }
  });

  // selectSmartFolder leaves selectedFolder's value in place underneath, so a
  // folder row that checks only selectedFolder stays lit beside the Smart
  // Folder row — two rows highlighted for one view.
  it('highlights only the Smart Folder row, not the folder left underneath it', async () => {
    const activeNames = () => Array.from(host.querySelectorAll('.folder-item.active .folder-name'))
      .map((el) => el.textContent?.trim());
    expect(activeNames(), 'precondition: the Notes folder row is lit').toEqual(['Notes']);

    const stale = host.querySelector<HTMLElement>('[data-smart-folder="stale"]');
    stale!.click();
    await settle();

    expect(activeNames()).toEqual([SMART_FOLDER_NAMES.stale]);
  });

  // PR #140 review: picking another account from the panel left the Smart
  // Folder selected, so it kept showing the old account's view with no folder
  // row lit in the new one.
  it('picking another account from the panel leaves the Smart Folder', async () => {
    host.querySelector<HTMLElement>('[data-smart-folder="stale"]')!.click();
    await settle();
    expect(get(selectedSmartFolder)).not.toBeNull();

    (host.querySelector('.account-chip') as HTMLButtonElement).click();
    await settle();
    // Both accounts share an address; the one that is not current is Outlook.
    const pick = host.querySelector<HTMLButtonElement>('.account-row:not(.active) .account-row-pick')!;
    pick.click();
    await settle();

    expect(get(currentAccount)).toBe(MICROSOFT_ACCOUNT.id);
    expect(get(selectedSmartFolder)).toBeNull();
  });

  // Tags are per account (selectTag starts a fresh selection on a switch); a
  // filter carried over named tags the new account may not have, and NoteList
  // shows it ahead of the Notes folder the pick opened.
  it('picking another account from the panel leaves a tag filter', async () => {
    selectedTags.set(new Set(['trading']));
    await settle();

    (host.querySelector('.account-chip') as HTMLButtonElement).click();
    await settle();
    host.querySelector<HTMLButtonElement>('.account-row:not(.active) .account-row-pick')!.click();
    await settle();

    expect(get(currentAccount)).toBe(MICROSOFT_ACCOUNT.id);
    expect(get(selectedTags).size).toBe(0);
    expect(get(selectedFolder)).toBe('Notes');
  });

  // The folder rows are not the only ones that must stand down: All and
  // Recently Deleted are set through selectedFolder too, so each needs the
  // same guard or it stays lit beside the Smart Folder.
  it.each([
    // The account's own row opens All now (spec 2026-11-10 §2). Both
    // accounts share an address but not a backend, and the backend tag sits
    // beside the name, so the name stays short.
    ['__ALL__', 'a'],
    ['__TRASH__', 'Recently Deleted'],
  ])('a Smart Folder over %s highlights only the Smart Folder row', async (path, rowName) => {
    selectedFolder.set(path);
    await settle();
    expect(activeNames(), `precondition: ${rowName} is lit`).toEqual([rowName]);

    host.querySelector<HTMLElement>('[data-smart-folder="stale"]')!.click();
    await settle();

    expect(activeNames()).toEqual([SMART_FOLDER_NAMES.stale]);
  });
});

function activeNames(): (string | undefined)[] {
  return Array.from(host.querySelectorAll('.folder-item.active .folder-name, .folder-item.active .account-name'))
    .map((el) => el.textContent?.trim());
}

// The gmail account's `Notes` folder row, by name — `.folder-name` alone also
// matches the All row and the Smart Folder rows.
function notesRow(): HTMLElement {
  const row = Array.from(host.querySelectorAll<HTMLElement>(`[data-account-id="${GMAIL_ACCOUNT.id}"] .folder-item`))
    .find((el) => el.querySelector('.folder-name')?.textContent?.trim() === 'Notes');
  if (!row) throw new Error('no Notes folder row');
  return row;
}

function menuItem(label: string): HTMLButtonElement {
  const item = Array.from(host.querySelectorAll<HTMLButtonElement>('.folder-menu button'))
    .find((b) => b.textContent?.includes(label));
  if (!item) throw new Error(`no "${label}" in the folder menu`);
  return item;
}

// A path that sets selectedFolder while a Smart Folder is selected must leave
// the Smart Folder in the same step: NoteList shows the Smart Folder FIRST, so
// otherwise the list stays on it and — since PR #140 — no folder row lights
// up either. Nothing on screen says where the new note or folder went.
describe('Sidebar folder actions leave a Smart Folder', () => {
  beforeEach(async () => {
    host.querySelector<HTMLElement>('[data-smart-folder="unreviewed"]')!.click();
    await settle();
    expect(get(selectedSmartFolder), 'precondition').toEqual({ account: GMAIL_ACCOUNT.id, kind: 'unreviewed' });
  });

  it('"New note here" opens the folder it files the note in', async () => {
    notesRow().dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    flushSync();
    menuItem('New note here').click();
    flushSync();

    expect(get(selectedSmartFolder)).toBeNull();
    expect(get(selectedFolder)).toBe('Notes');
    expect(activeNames()).toEqual(['Notes']);
  });

  async function newSubFolder(name: string) {
    notesRow().dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    flushSync();
    menuItem('New sub-folder').click();
    flushSync();
    const input = host.querySelector<HTMLInputElement>('.prompt-input')!;
    input.value = name;
    input.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    Array.from(host.querySelectorAll<HTMLButtonElement>('.prompt-btn'))
      .find((b) => b.textContent?.trim() === 'OK')!
      .click();
  }

  it('"New sub-folder" opens the new folder before create_folder answers', async () => {
    let answer!: (v: unknown) => void;
    invoke.mockImplementation((cmd: string) => cmd === 'create_folder'
      ? new Promise((res) => { answer = res; })
      : Promise.resolve(routeCommand(cmd)));

    await newSubFolder('Ideas');
    await settle();

    // Optimistic: the IPC is still out.
    expect(get(selectedSmartFolder)).toBeNull();
    expect(get(selectedFolder)).toBe('Notes/Ideas');

    answer({ id: 'Label_1', name: 'Notes/Ideas' });
    await settle();
    expect(get(selectedSmartFolder)).toBeNull();
  });

  it('a refused "New sub-folder" puts the Smart Folder back', async () => {
    vi.stubGlobal('alert', vi.fn());
    invoke.mockImplementation((cmd: string) => cmd === 'create_folder'
      ? Promise.reject('duplicate name')
      : Promise.resolve(routeCommand(cmd)));

    await newSubFolder('Ideas');
    await settle();

    expect(get(selectedSmartFolder)).toEqual({ account: GMAIL_ACCOUNT.id, kind: 'unreviewed' });
    expect(get(selectedFolder)).toBe('Notes');
    vi.unstubAllGlobals();
  });
});

// A tag filter shadows the folder the same way, one step down: NoteList shows
// it ahead of selectedFolder, so these actions stayed on the tag view.
describe('Sidebar folder actions leave a tag filter', () => {
  beforeEach(async () => {
    selectedTags.set(new Set(['trading']));
    await settle();
  });

  it('"New note here" opens the folder it files the note in', async () => {
    notesRow().dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    flushSync();
    menuItem('New note here').click();
    flushSync();

    expect(get(selectedTags).size).toBe(0);
    expect(get(selectedFolder)).toBe('Notes');
  });

  it('a refused "New sub-folder" puts the tag filter back', async () => {
    vi.stubGlobal('alert', vi.fn());
    let refuse!: (e: unknown) => void;
    invoke.mockImplementation((cmd: string) => cmd === 'create_folder'
      ? new Promise((_, rej) => { refuse = rej; })
      : Promise.resolve(routeCommand(cmd)));

    notesRow().dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    flushSync();
    menuItem('New sub-folder').click();
    flushSync();
    const input = host.querySelector<HTMLInputElement>('.prompt-input')!;
    input.value = 'Ideas';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    Array.from(host.querySelectorAll<HTMLButtonElement>('.prompt-btn'))
      .find((b) => b.textContent?.trim() === 'OK')!
      .click();
    await settle();

    // Optimistic: the new folder is open while the IPC is out.
    expect(get(selectedTags).size).toBe(0);
    expect(get(selectedFolder)).toBe('Notes/Ideas');

    refuse('duplicate name');
    await settle();

    expect([...get(selectedTags)]).toEqual(['trading']);
    expect(get(selectedFolder)).toBe('Notes');
    vi.unstubAllGlobals();
  });
});

// Galaxy Tab S7 live pass of v0.35.2 (2026-10-21), landscape: the column's
// "JODD + ‹" header sat higher than the "☰ <view>" top bar beside it, and ☰
// and ‹ both toggled the same column. Under the tablet bar the header takes
// the bar's padding and height, and the persistent column drops its ‹.
describe('Sidebar under the tablet top bar', () => {
  async function remount(tabletFrame: 'column' | 'drawer' | null) {
    unmount(component);
    component = mount(Sidebar, { target: host, props: { width: 260, tabletFrame } });
    flushSync();
    await settle();
  }
  const collapseBtn = () => host.querySelector('.sidebar-header button[aria-label="Collapse sidebar"]');
  const header = () => host.querySelector('.sidebar-header')!;

  it('desktop: its own header, with ‹', () => {
    expect(collapseBtn()).not.toBeNull();
    expect(header().classList.contains('tablet-bar')).toBe(false);
  });

  it('wide tablet column: aligned with the bar, no ‹ (☰ is the one toggle)', async () => {
    await remount('column');
    expect(collapseBtn()).toBeNull();
    expect(header().classList.contains('tablet-bar')).toBe(true);
    expect(host.querySelector('.sidebar-header button[aria-label^="New folder"]')).not.toBeNull();
  });

  it('portrait drawer: aligned, and keeps ‹ — ☰ is under the scrim there', async () => {
    await remount('drawer');
    expect(collapseBtn()).not.toBeNull();
    expect(header().classList.contains('tablet-bar')).toBe(true);
  });

  it('the aligned header takes the bar\'s padding and height, declaration for declaration', () => {
    const decls = (file: string, selector: string) => {
      const src = readFileSync(file, 'utf8');
      const css = src.slice(src.indexOf('<style>'));
      const i = css.indexOf(`${selector} {`);
      expect(i, `${selector} in ${file}`).toBeGreaterThanOrEqual(0);
      const body = css.slice(i, css.indexOf('}', i)).replace(/\/\*[\s\S]*?\*\//g, '');
      const pick = (prop: string) => body.match(new RegExp(`(?:^|[;{\\s])${prop}:\\s*([^;]+);`))?.[1].trim();
      return { padding: pick('padding'), minHeight: pick('min-height'), boxSizing: pick('box-sizing') };
    };
    const bar = decls('src/lib/components/TabletChrome.svelte', '.tablet-pane-header');
    const side = decls('src/lib/components/Sidebar.svelte', '.sidebar-header.tablet-bar');
    expect(bar.padding).toBeTruthy();
    expect(side).toEqual(bar);
  });
});

// ─── Spec 2026-11-12: one navigation, two sizes ─────────────────────────────
// Views = the four computed lists; Recently Deleted is each account's own
// last row; the "For ⌄" picker names the account Views and Tags show and
// changes only that; a long tag cloud gets a filter and a height of its own.
describe('Sidebar workspace: Views, Tags, the "For" picker and Recently Deleted', () => {
  const TAGS = Array.from({ length: 24 }, (_, i) => ({ uuid: `u${i}`, tag: `topic-${i}` }));

  async function remount(opts: { gmailTags?: { uuid: string; tag: string }[]; msTags?: { uuid: string; tag: string }[] } = {}) {
    if (component) unmount(component);
    host.innerHTML = '';
    invoke.mockImplementation((cmd: string, args?: { accountId?: string }) => {
      if (cmd === 'backend_capabilities') {
        const ms = args?.accountId === MICROSOFT_ACCOUNT.id;
        return Promise.resolve({
          has_trash: !ms,
          writes: { notes: true, relocate: !ms, folders: !ms, sidecars: true },
        });
      }
      if (cmd === 'list_note_tags') {
        return Promise.resolve(args?.accountId === MICROSOFT_ACCOUNT.id ? (opts.msTags ?? []) : (opts.gmailTags ?? []));
      }
      return Promise.resolve(routeCommand(cmd));
    });
    setAccountNoteTags(GMAIL_ACCOUNT.id, opts.gmailTags ?? []);
    setAccountNoteTags(MICROSOFT_ACCOUNT.id, opts.msTags ?? []);
    component = mount(Sidebar, { target: host, props: { width: 200 } });
    flushSync();
    await settle();
  }

  afterEach(() => {
    scopeChoice.set(null);
    localStorage.removeItem('jodd.sidebar.scopeAccount');
    localStorage.removeItem('jodd.sidebar.tagsOpen');
    noteTagsByAccount.set(new Map());
  });

  it('Views holds the four views, then saved views and New view; Recently Deleted is the last row of each account with a trash', async () => {
    await remount();
    const views = host.querySelector('.workspace-views')!;
    expect(Array.from(views.querySelectorAll('.folder-name')).map((n) => n.textContent)).toEqual(
      // No saved views in this account; New view closes the fold (spec 2026-11-19 §8.5).
      ['Not linked', 'Untouched', 'Made with AI', 'Unreviewed', 'New view'],
    );
    expect(views.querySelector('[data-view="trash"]')).toBeNull();
    const gmail = host.querySelector(`.account-section[data-account-id="${GMAIL_ACCOUNT.id}"]`)!;
    const rows = Array.from(gmail.querySelectorAll<HTMLElement>('.folder-item'));
    expect(rows.at(-1)!.dataset.view).toBe('trash');
    // Microsoft has no trash at all: no row, rather than a row that vanishes.
    await vi.waitFor(() =>
      expect(host.querySelector(`.account-section[data-account-id="${MICROSOFT_ACCOUNT.id}"] [data-view="trash"]`)).toBeNull(),
    );
    // A navigation row in ink: it deletes nothing.
    expect(readFileSync('src/lib/components/Sidebar.svelte', 'utf8')).toMatch(/<Icon name="trash" inherit \/>/);
  });

  it('Recently Deleted opens that account\'s trash and lights only its own row', async () => {
    await remount();
    const trash = host.querySelector<HTMLElement>(`.account-section[data-account-id="${GMAIL_ACCOUNT.id}"] [data-view="trash"]`)!;
    trash.click();
    await settle();
    expect(get(selectedFolder)).toBe('__TRASH__');
    expect(get(currentAccount)).toBe(GMAIL_ACCOUNT.id);
    expect(trash.getAttribute('aria-current')).toBe('true');
    expect(host.querySelectorAll('.folder-item.active').length).toBe(1);
  });

  it('the "For" picker shows with two accounts and changes what Views and Tags show, not the list', async () => {
    await remount({ gmailTags: [{ uuid: 'g1', tag: 'gmail-only' }], msTags: [{ uuid: 'm1', tag: 'outlook-only' }] });
    localStorage.setItem('jodd.sidebar.tagsOpen', 'true');
    await remount({ gmailTags: [{ uuid: 'g1', tag: 'gmail-only' }], msTags: [{ uuid: 'm1', tag: 'outlook-only' }] });
    const picker = host.querySelector<HTMLButtonElement>('.scope-button')!;
    expect(picker.dataset.scopeAccount).toBe(GMAIL_ACCOUNT.id);
    expect(host.querySelector('.tag-pill .pill-name')!.textContent).toBe('gmail-only');
    picker.click();
    flushSync();
    const item = document.querySelector<HTMLButtonElement>(`.scope-menu [data-account-id="${MICROSOFT_ACCOUNT.id}"]`)!;
    expect(item.getAttribute('role')).toBe('menuitem');
    item.click();
    await settle();
    expect(host.querySelector('.scope-button')!.getAttribute('data-scope-account')).toBe(MICROSOFT_ACCOUNT.id);
    expect(host.querySelector('.tag-pill .pill-name')!.textContent).toBe('outlook-only');
    // The list stays where it was.
    expect(get(currentAccount)).toBe(GMAIL_ACCOUNT.id);
    expect(get(selectedFolder)).toBe('Notes');
    // Remembered; and opening a folder elsewhere does not move it.
    expect(localStorage.getItem('jodd.sidebar.scopeAccount')).toBe(MICROSOFT_ACCOUNT.id);
    currentAccount.set(GMAIL_ACCOUNT.id);
    flushSync();
    expect(host.querySelector('.scope-button')!.getAttribute('data-scope-account')).toBe(MICROSOFT_ACCOUNT.id);
    // A picked tag of the scoped account opens it: the pick makes it current.
    host.querySelector<HTMLButtonElement>('.tag-pill')!.click();
    await settle();
    expect(get(currentAccount)).toBe(MICROSOFT_ACCOUNT.id);
    expect([...get(selectedTags)]).toEqual(['outlook-only']);
  });

  it('a same-named tag reads as picked only in the account whose list it filters', async () => {
    localStorage.setItem('jodd.sidebar.tagsOpen', 'true');
    await remount({ gmailTags: [{ uuid: 'g1', tag: 'shared' }], msTags: [{ uuid: 'm1', tag: 'shared' }] });
    host.querySelector<HTMLButtonElement>('.tag-pill')!.click();
    await settle();
    expect(host.querySelector('.tag-pill')!.getAttribute('aria-pressed')).toBe('true');
    chooseScopeAccount(MICROSOFT_ACCOUNT.id);
    await settle();
    expect(host.querySelector('.tag-pill')!.getAttribute('aria-pressed')).toBe('false');
    expect(host.querySelector('.tag-clear')).toBeNull();
  });

  it('one account: no picker', async () => {
    accounts.set([GMAIL_ACCOUNT]);
    await remount();
    expect(host.querySelector('.scope-button')).toBeNull();
  });

  it('Tags is one fold for the column, kept across a change of account', async () => {
    await remount({ gmailTags: [{ uuid: 'g1', tag: 'a' }], msTags: [{ uuid: 'm1', tag: 'b' }] });
    const toggle = () => host.querySelector<HTMLButtonElement>('.tags-toggle')!;
    expect(toggle().getAttribute('aria-expanded')).toBe('false');
    toggle().click();
    flushSync();
    expect(localStorage.getItem('jodd.sidebar.tagsOpen')).toBe('true');
    chooseScopeAccount(MICROSOFT_ACCOUNT.id);
    await settle();
    expect(toggle().getAttribute('aria-expanded')).toBe('true');
  });

  it('a long cloud gets a filter field and a capped, scrolling height', async () => {
    localStorage.setItem('jodd.sidebar.tagsOpen', 'true');
    await remount({ gmailTags: [...TAGS, { uuid: 'ux', tag: 'ดนตรี' }] });
    const chips = host.querySelector('.tag-chips')!;
    expect(chips.classList.contains('capped')).toBe(true);
    const input = host.querySelector<HTMLInputElement>('.tag-filter-input')!;
    expect(input.placeholder).toBe('Filter 25 tags');
    const set = (v: string) => { input.value = v; input.dispatchEvent(new Event('input', { bubbles: true })); flushSync(); };
    set('Topic-1');
    expect(Array.from(host.querySelectorAll('.tag-pill .pill-name')).map((n) => n.textContent))
      .toEqual(['topic-1', 'topic-10', 'topic-11', 'topic-12', 'topic-13', 'topic-14', 'topic-15', 'topic-16', 'topic-17', 'topic-18', 'topic-19']);
    set('นต');
    expect(Array.from(host.querySelectorAll('.tag-pill .pill-name')).map((n) => n.textContent)).toEqual(['ดนตรี']);
    set('zzz');
    expect(host.querySelector('.tag-none')!.textContent).toBe('No tag contains “zzz”.');
    // The cap is in the stylesheet: a height of its own, scrolling. The cloud
    // is its own component since 2026-11-16.
    expect(readFileSync('src/lib/components/sidebar/TagCloud.svelte', 'utf8'))
      .toMatch(/\.tag-chips\.capped \{[^}]*max-height:[^}]*overflow-y: auto/);
  });

  it('a short cloud has neither', async () => {
    localStorage.setItem('jodd.sidebar.tagsOpen', 'true');
    await remount({ gmailTags: [{ uuid: 'g1', tag: 'one' }] });
    expect(host.querySelector('.tag-filter-input')).toBeNull();
    expect(host.querySelector('.tag-chips')!.classList.contains('capped')).toBe(false);
  });

  it('fold toggles and header buttons meet the 28px desktop hit area', () => {
    const css = readFileSync('src/lib/components/Sidebar.svelte', 'utf8');
    const cloud = readFileSync('src/lib/components/sidebar/TagCloud.svelte', 'utf8');
    expect(css).toMatch(/\.views-toggle \{[^}]*min-height: var\(--hit-target-desktop\)/);
    expect(cloud).toMatch(/\.tags-toggle \{[^}]*min-height: var\(--hit-target-desktop\)/);
    expect(css).toMatch(/\.new-folder-btn \{[^}]*width: var\(--hit-target-desktop\);\s*height: var\(--hit-target-desktop\)/);
  });
});

// 2026-11-13: the cloud lists the tags on the most notes first, so the ones in
// use lead a long cloud. The store stays A–Z: the editor's # picker reads it.
describe('Sidebar Tags order', () => {
  afterEach(() => {
    localStorage.removeItem('jodd.sidebar.tagsOpen');
    noteTagsByAccount.set(new Map());
  });

  it('most-used first, ties A–Z; the store keeps A–Z', async () => {
    localStorage.setItem('jodd.sidebar.tagsOpen', 'true');
    accounts.set([GMAIL_ACCOUNT]);
    const rows = [
      { uuid: 'u1', tag: 'ai' },
      { uuid: 'u1', tag: 'work' }, { uuid: 'u2', tag: 'work' }, { uuid: 'u3', tag: 'work' },
      { uuid: 'u2', tag: 'music' }, { uuid: 'u3', tag: 'music' },
      { uuid: 'u4', tag: 'idea' }, { uuid: 'u5', tag: 'idea' },
    ];
    invoke.mockImplementation((cmd: string) =>
      Promise.resolve(cmd === 'list_note_tags' ? rows : routeCommand(cmd)));
    setAccountNoteTags(GMAIL_ACCOUNT.id, rows);
    if (component) unmount(component);
    host.innerHTML = '';
    component = mount(Sidebar, { target: host, props: { width: 200 } });
    flushSync();
    await settle();
    expect(Array.from(host.querySelectorAll('.tag-pill .pill-name')).map((n) => n.textContent))
      .toEqual(['work', 'idea', 'music', 'ai']);
    expect(get(tagsByAccount).get(GMAIL_ACCOUNT.id)!.map((t) => t.tag)).toEqual(['ai', 'idea', 'music', 'work']);
  });
});

// Spec 2026-11-13: "All accounts" in the For picker. Views read every active
// account; Tags are their union (one tag per name, counts summed); a tag pick
// opens the cross-account filter; rename and delete stay per account.
describe('Sidebar: All accounts', () => {
  async function mountAll(gmailTags: { uuid: string; tag: string }[], msTags: { uuid: string; tag: string }[]) {
    if (component) unmount(component);
    host.innerHTML = '';
    accounts.set([GMAIL_ACCOUNT, MICROSOFT_ACCOUNT]);
    currentAccount.set(GMAIL_ACCOUNT.id);
    invoke.mockImplementation((cmd: string, args?: { accountId?: string }) => {
      if (cmd === 'list_note_tags') return Promise.resolve(args?.accountId === MICROSOFT_ACCOUNT.id ? msTags : gmailTags);
      return Promise.resolve(routeCommand(cmd));
    });
    setAccountNoteTags(GMAIL_ACCOUNT.id, gmailTags);
    setAccountNoteTags(MICROSOFT_ACCOUNT.id, msTags);
    chooseAllAccounts();
    localStorage.setItem('jodd.sidebar.tagsOpen', 'true');
    component = mount(Sidebar, { target: host, props: { width: 200 } });
    flushSync();
    await settle();
  }

  afterEach(() => {
    scopeChoice.set(null);
    localStorage.removeItem('jodd.sidebar.scopeAccount');
    localStorage.removeItem('jodd.sidebar.tagsOpen');
    noteTagsByAccount.set(new Map());
    tagScope.set('account');
    selectedSmartFolder.set(null);
  });

  it('Views pick a Smart Folder over every account, and light its row', async () => {
    await mountAll([], []);
    expect(host.querySelector('.workspace-views')!.getAttribute('data-scope-account')).toBe('*all');
    host.querySelector<HTMLElement>('[data-smart-folder="stale"]')!.click();
    await settle();
    expect(get(selectedSmartFolder)).toEqual({ account: null, kind: 'stale' });
    expect(get(currentAccount)).toBe(GMAIL_ACCOUNT.id);
    expect(host.querySelector('[data-smart-folder="stale"]')!.getAttribute('aria-current')).toBe('true');
  });

  it('the tag cloud is the union: one tag per name, counts summed, most used first', async () => {
    await mountAll(
      [{ uuid: 'g1', tag: 'music' }, { uuid: 'g2', tag: 'gmail-only' }],
      [{ uuid: 'm1', tag: 'music' }, { uuid: 'm2', tag: 'music' }],
    );
    const pills = Array.from(host.querySelectorAll('.tag-pill')).map((p) => [
      p.querySelector('.pill-name')!.textContent, p.querySelector('.pill-count')!.textContent,
    ]);
    expect(pills).toEqual([['music', '3'], ['gmail-only', '1']]);
    expect(host.querySelector('.tags-num')!.textContent).toBe('2');
  });

  it('a tag pick opens the cross-account filter and leaves the account', async () => {
    await mountAll([{ uuid: 'g1', tag: 'music' }], [{ uuid: 'm1', tag: 'music' }]);
    host.querySelector<HTMLButtonElement>('.tag-pill')!.click();
    await settle();
    expect(get(tagScope)).toBe('all');
    expect([...get(selectedTags)]).toEqual(['music']);
    expect(get(currentAccount)).toBe(GMAIL_ACCOUNT.id);
    expect(host.querySelector('.tag-pill')!.getAttribute('aria-pressed')).toBe('true');
    expect(host.querySelector('.tag-clear')).not.toBeNull();
  });

  it('the tag menu explains instead of offering rename and delete', async () => {
    await mountAll([{ uuid: 'g1', tag: 'music' }], []);
    host.querySelector('.tag-pill')!.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    flushSync();
    const menu = host.querySelector('.folder-menu')!;
    expect(menu.textContent).toContain('Pick an account in For to rename or delete this tag.');
    expect(menu.textContent).not.toContain('Rename tag');
    expect(menu.textContent).not.toContain('Delete tag');
  });

  it('keeps the tag cloud visible when viewsProperties module is disabled', async () => {
    await mountAll([{ uuid: 'g1', tag: 'music' }], []);
    setWorkspaceModule('viewsProperties', false);
    flushSync();
    try {
      expect(host.querySelector('.workspace-views')).toBeNull();
      expect(host.querySelector('.tag-pill .pill-name')!.textContent).toBe('music');
    } finally {
      setWorkspaceModule('viewsProperties', true);
    }
  });

  it('falls back to one account when fewer than two are active', async () => {
    chooseAllAccounts();
    accounts.set([GMAIL_ACCOUNT]);
    if (component) unmount(component);
    host.innerHTML = '';
    component = mount(Sidebar, { target: host, props: { width: 200 } });
    flushSync();
    await settle();
    expect(host.querySelector('.scope-button')).toBeNull();
    expect(host.querySelector('.workspace-views')!.getAttribute('data-scope-account')).toBe(GMAIL_ACCOUNT.id);
  });
});
