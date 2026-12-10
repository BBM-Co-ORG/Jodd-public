// @vitest-environment jsdom
//
// Desktop (and tablet) note list: the same folder AI actions as the phone's
// list ✦ (FolderAiMenu), in a popover from a ✦ beside ⟳ in the list header.
// Desktop adds Publish as Claude Code skill, as the folder's right-click
// menu does there.
import { describe, it, expect, vi, afterEach } from 'vitest';
import './__fixtures__/dialogStub';
import { mount, unmount, tick, flushSync } from 'svelte';
import { get } from 'svelte/store';
import type { Note } from '../types';


const A = { id: 'gmail:a@example.com', email: 'a@example.com', backend_kind: 'gmail', status: 'active', added_at: '' };
const NOTE = {
  uuid: 'n1', id: 'id-n1', account_id: A.id, title: 'N1', label: 'Notes/Work', date: '2026-12-01T00:00:00Z',
  body_html: '<html><head></head><body><div>N1</div></body></html>',
  x_mail_created_date: null, local_version: 1,
} as Note;

const invoke = vi.fn(async (cmd: string): Promise<unknown> => {
  switch (cmd) {
    case 'is_authenticated': return true;
    case 'platform_name': return 'macos';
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
import { notes, selectedTags, currentAccount, accounts, selectedFolder, selectedNote } from '../stores/notes';
import { askModalOpen, pendingAskScope } from '../stores/ui';
import { skillRequest } from '../agentSkills';
import { hiddenFromAi } from '../stores/aiScope';
import { workspaceModules } from '../stores/workspaceModules';

async function settle(rounds = 20) {
  for (let i = 0; i < rounds; i++) {
    await tick();
    await new Promise((r) => setTimeout(r, 0));
  }
  flushSync();
}

const aiButton = () => document.querySelector<HTMLButtonElement>('.note-list button[aria-label="AI for this folder"]');
const row = (label: string) =>
  [...document.querySelectorAll<HTMLButtonElement>('.folder-ai-menu [role="menuitem"]')].find((b) => b.textContent?.includes(label)) ?? null;

describe('App on desktop: the note list header offers the folder’s AI actions', () => {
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
    skillRequest.set(null);
    hiddenFromAi.set({});
    workspaceModules.update((m) => ({ ...m, aiAgents: true }));
    document.querySelectorAll('dialog').forEach((d) => d.remove());
  });

  async function openFolder(folder: string) {
    host = document.createElement('div');
    document.body.appendChild(host);
    app = mount(App, { target: host }) as Record<string, unknown>;
    await vi.waitFor(() => expect(get(currentAccount)).toBe(A.id));
    selectedFolder.set(folder);
    await settle();
  }

  it('✦ opens a popover whose Ask Jodd opens on this folder', async () => {
    await openFolder('Notes/Work');
    expect(aiButton(), 'no ✦ in the list header').not.toBeNull();
    aiButton()!.click();
    await settle();
    expect(row('Generate with Studio'), 'Studio row').not.toBeNull();
    row('Ask Jodd about this folder')!.click();
    await settle();
    expect(get(askModalOpen)).toBe(true);
    await vi.waitFor(() => expect(document.querySelector('.scope-locked')?.textContent).toContain('Notes/Work'));
  });

  it('desktop offers Publish as Claude Code skill for this folder', async () => {
    await openFolder('Notes/Work');
    aiButton()!.click();
    await settle();
    row('Publish as Claude Code skill')!.click();
    await settle();
    expect(get(skillRequest)).toEqual({ accountId: A.id, folder: 'Notes/Work' });
  });

  it('no skill row for the root Notes folder, as the right-click menu', async () => {
    await openFolder('Notes');
    aiButton()!.click();
    await settle();
    expect(row('Ask Jodd about this folder')).not.toBeNull();
    expect(row('Publish as Claude Code skill')).toBeNull();
  });

  it('no ✦ on a tag view, on All, or with the AI module off', async () => {
    await openFolder('Notes/Work');
    selectedTags.set(new Set(['study']));
    await settle();
    expect(aiButton(), 'tag view').toBeNull();
    selectedTags.set(new Set());
    selectedFolder.set('__ALL__');
    await settle();
    expect(aiButton(), 'All').toBeNull();
    selectedFolder.set('Notes/Work');
    await settle();
    expect(aiButton()).not.toBeNull();
    workspaceModules.update((m) => ({ ...m, aiAgents: false }));
    await settle();
    expect(aiButton(), 'AI module off').toBeNull();
  });

  it('a folder hidden from AI: every row disabled, and says why', async () => {
    await openFolder('Notes/Work');
    // After mount: App reloads the hidden list as it starts.
    hiddenFromAi.set({ [A.id]: ['Notes/Work'] });
    await settle();
    aiButton()!.click();
    await settle();
    for (const l of ['Ask Jodd about this folder', 'Generate with Studio', 'Publish as Claude Code skill']) {
      expect(row(l)!.disabled, l).toBe(true);
    }
    expect(document.querySelector('.folder-ai-menu .menu-reason')?.textContent).toBeTruthy();
  });
});
