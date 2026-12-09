// @vitest-environment jsdom
//
// The phone list screen's ✦ (S23 FE, 2026-12-10). Tapping a folder lands on
// its list, and the folder's AI actions — Ask Jodd about this folder and
// Generate with Studio — were only on the Folders screen. The list header now
// has a ✦ that opens them for the folder the list shows (FolderAiSheet), and
// only when it shows a real folder.
import { describe, it, expect, vi, afterEach } from 'vitest';
import './__fixtures__/dialogStub';
import { mount, unmount, tick, flushSync } from 'svelte';
import { get, writable } from 'svelte/store';
import type { Note } from '../types';

vi.mock('../stores/platform', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../stores/platform')>()),
  isAndroid: writable(true),
}));
vi.mock('../stores/viewport', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../stores/viewport')>()),
  androidLayoutMode: writable('phone'),
}));

const A = { id: 'gmail:a@example.com', email: 'a@example.com', backend_kind: 'gmail', status: 'active', added_at: '' };
const NOTE = {
  uuid: 'n1', id: 'id-n1', account_id: A.id, title: 'N1', label: 'Notes/Work', date: '2026-12-01T00:00:00Z',
  body_html: '<html><head></head><body><div>N1</div></body></html>',
  x_mail_created_date: null, local_version: 1,
} as Note;

const invoke = vi.fn(async (cmd: string): Promise<unknown> => {
  switch (cmd) {
    case 'is_authenticated': return true;
    case 'platform_name': return 'android';
    case 'list_accounts': return [A];
    case 'list_folders': return ['Notes', 'Notes/Work'];
    case 'list_folder_kinds': return [];
    case 'backend_capabilities':
      return { has_trash: true, writes: { notes: true, relocate: true, folders: true, sidecars: true } };
    case 'count_pending_pushes': return { notes: 0, deletes: 0, pins: 0, folders: 0 };
    case 'note_connections': return { outgoing: [], backlinks: [] };
    case 'list_cached_notes':
    case 'list_notes':
    case 'list_notes_in_folder':
      return [NOTE];
    default: return [];
  }
});
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string) => invoke(cmd),
  Channel: class { onmessage: unknown = null; },
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {}, emit: async () => {} }));
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({ onFocusChanged: async () => () => {}, setTitle: async () => {}, label: 'main' }),
}));
vi.mock('@tauri-apps/api/app', () => ({ getVersion: async () => '0.0.0' }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn() }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

import App from '../../App.svelte';
import FolderAiSheet from './FolderAiSheet.svelte';
import {
  selectedNote, notes, selectedTags, currentAccount, accounts, selectedFolder, capabilitiesByAccount,
} from '../stores/notes';
import { navigateToPane } from '../stores/phoneNav';
import { askModalOpen, pendingAskScope } from '../stores/ui';
import { studioRequest } from '../studio';
import { hiddenFromAi } from '../stores/aiScope';
import { workspaceModules } from '../stores/workspaceModules';

async function settle(rounds = 20) {
  for (let i = 0; i < rounds; i++) {
    await tick();
    await new Promise((r) => setTimeout(r, 0));
  }
  flushSync();
}

const aiButton = (root: ParentNode) => root.querySelector<HTMLButtonElement>('button[aria-label="AI for this folder"]');
const row = (label: string) =>
  [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.textContent?.includes(label)) ?? null;

describe('App on the phone: a folder list offers the folder’s AI actions', () => {
  let app: Record<string, unknown> | null = null;
  let host: HTMLElement | null = null;
  afterEach(() => {
    if (app) unmount(app);
    app = null;
    host?.remove();
    selectedNote.set(null);
    selectedTags.set(new Set());
    selectedFolder.set('Notes');
    notes.set([]);
    accounts.set([]);
    currentAccount.set(null);
    askModalOpen.set(false);
    pendingAskScope.set(null);
    studioRequest.set(null);
    hiddenFromAi.set({});
    document.querySelectorAll('dialog').forEach((d) => d.remove());
  });

  async function openFolderList(folder: string) {
    history.replaceState(null, '', location.href);
    host = document.createElement('div');
    document.body.appendChild(host);
    app = mount(App, { target: host }) as Record<string, unknown>;
    await vi.waitFor(() => expect(get(currentAccount)).toBe(A.id));
    selectedFolder.set(folder);
    navigateToPane('list', 'Work');
    await settle();
  }

  it('the ✦ opens Ask Jodd on this folder', async () => {
    await openFolderList('Notes/Work');
    const btn = aiButton(host!);
    expect(btn, 'no ✦ on the folder list').not.toBeNull();
    btn!.click();
    await settle();
    expect(row('Generate with Studio'), 'Studio row').not.toBeNull();
    expect(row('Publish as Claude Code skill'), 'Claude Code does not run on Android').toBeNull();
    row('Ask Jodd about this folder')!.click();
    await settle();
    expect(get(askModalOpen)).toBe(true);
    // AskJoddModal takes the pending scope as it opens (and clears the store):
    // its locked scope line is where the folder shows.
    await vi.waitFor(() => expect(document.querySelector('.scope-locked')?.textContent).toContain('Notes/Work'));
  });

  it('no ✦ when the list shows a tag, not a folder', async () => {
    await openFolderList('Notes/Work');
    expect(aiButton(host!)).not.toBeNull();
    selectedTags.set(new Set(['study']));
    await settle();
    expect(aiButton(host!), 'a tag view has no folder to ask about').toBeNull();
  });

  it('no ✦ with the AI module off', async () => {
    await openFolderList('Notes/Work');
    expect(aiButton(host!)).not.toBeNull();
    workspaceModules.update((m) => ({ ...m, aiAgents: false }));
    await settle();
    expect(aiButton(host!)).toBeNull();
    workspaceModules.update((m) => ({ ...m, aiAgents: true }));
  });

  it('no ✦ on the All list', async () => {
    await openFolderList('__ALL__');
    expect(aiButton(host!)).toBeNull();
  });
});

describe('FolderAiSheet', () => {
  let sheet: Record<string, unknown> | null = null;
  afterEach(() => {
    if (sheet) unmount(sheet);
    sheet = null;
    document.body.innerHTML = '';
    studioRequest.set(null);
    hiddenFromAi.set({});
    capabilitiesByAccount.set({});
  });

  function open(path: string) {
    const target = document.createElement('div');
    document.body.appendChild(target);
    sheet = mount(FolderAiSheet, { target, props: { accountId: A.id, path, onclose: () => {} } }) as Record<string, unknown>;
    flushSync();
  }

  it('Studio opens on this folder', async () => {
    capabilitiesByAccount.set({ [A.id]: { has_trash: true, writes: { notes: true, relocate: true, folders: true, sidecars: true } } } as never);
    open('Notes/Work');
    row('Generate with Studio')!.click();
    await tick();
    expect(get(studioRequest)).toEqual({ accountId: A.id, label: 'Notes/Work' });
  });

  it('a folder hidden from AI: both rows disabled, and says why', () => {
    capabilitiesByAccount.set({ [A.id]: { has_trash: true, writes: { notes: true, relocate: true, folders: true, sidecars: true } } } as never);
    hiddenFromAi.set({ [A.id]: ['Notes/Work'] });
    open('Notes/Work');
    expect(row('Ask Jodd about this folder')!.disabled).toBe(true);
    expect(row('Generate with Studio')!.disabled).toBe(true);
    expect(document.querySelector('.menu-reason')?.textContent).toBeTruthy();
  });

  it('an account that cannot take notes has no Studio row (Studio writes one)', () => {
    capabilitiesByAccount.set({ [A.id]: { has_trash: false, writes: { notes: false, relocate: false, folders: false, sidecars: false } } } as never);
    open('Notes/Work');
    expect(row('Ask Jodd about this folder')!.disabled).toBe(false);
    expect(row('Generate with Studio')).toBeNull();
  });
});
