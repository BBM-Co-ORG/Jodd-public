// @vitest-environment jsdom
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { mount, unmount, flushSync, tick } from 'svelte';
import { readable } from 'svelte/store';

const invoke = vi.fn(async (cmd: string, args?: unknown): Promise<unknown> => {
  if (cmd === 'get_note_attachments') {
    return [
      {
        content_id: 'cid-pdf',
        mime_type: 'application/pdf',
        filename: 'report.pdf',
        data_uri: '',
        size: 2048,
      },
    ];
  }
  if (cmd === 'add_note_attachment') {
    const a = args as { filename: string; mimeType: string };
    return {
      content_id: 'cid-new',
      mime_type: a.mimeType,
      filename: a.filename,
      data_uri: '',
      size: 5,
    };
  }
  if (cmd === 'note_connections') return { outgoing: [], backlinks: [] };
  if (cmd === 'note_citations') return [];
  if (cmd === 'note_persistence') {
    return { account_id: 'local:a', uuid: 'n1', local_version: 1, sync_state: 'clean', push_blocked_reason: null };
  }
  return null;
});

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, args?: unknown) => invoke(cmd, args),
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {}, emit: async () => {} }));
vi.mock('../stores/platform', () => ({
  isAndroid: readable(false),
  isMacos: readable(true),
  supportsIcloud: readable(true),
}));

import NoteEditor from './NoteEditor.svelte';
import * as stores from '../stores/notes';

let host: HTMLElement;
let comp: ReturnType<typeof mount> | undefined;

async function settle(rounds = 6) {
  for (let i = 0; i < rounds; i++) {
    await tick();
    await new Promise((r) => setTimeout(r, 0));
  }
  flushSync();
}

beforeEach(() => {
  localStorage.clear();
  invoke.mockClear();
  Object.defineProperty(HTMLElement.prototype, 'innerText', {
    configurable: true,
    get() { return this.textContent ?? ''; },
  });
  host = document.createElement('div');
  document.body.appendChild(host);
  stores.accounts.set([{ id: 'local:a', email: 'a', added_at: '', backend_kind: 'local_fs' }] as never);
  stores.capabilitiesByAccount.set({
    'local:a': { has_trash: true, writes: { notes: true, relocate: true, folders: true, sidecars: true, attachments: true } },
    'ms:b': { has_trash: false, writes: { notes: true, relocate: true, folders: false, sidecars: true, attachments: false } },
  } as never);
  stores.currentAccount.set('local:a');
  stores.selectedNote.set({
    account_id: 'local:a',
    uuid: 'n1',
    title: 'Doc',
    label: 'Notes',
    body_html: '<html><body><div><object type="application/x-apple-msg-attachment" data="cid:cid-pdf"></object></div></body></html>',
  } as never);
});

afterEach(() => {
  if (comp) unmount(comp);
  comp = undefined;
  host.remove();
});

describe('NoteEditor attachments (Phase 5b)', () => {
  it('renders non-image attachment chips and disables Attach on unsupported accounts', async () => {
    comp = mount(NoteEditor, { target: host });
    await settle();

    const chip = host.querySelector('.jodd-att-chip[data-jodd-cid="cid-pdf"]');
    expect(chip).not.toBeNull();
    expect(chip!.textContent).toContain('report.pdf');
    expect(chip!.textContent).toContain('2 KB');

    const btn = host.querySelector<HTMLButtonElement>('[data-fmt="attach"]')!;
    expect(btn.getAttribute('aria-disabled')).toBeNull();

    stores.selectedNote.set({
      account_id: 'ms:b',
      uuid: 'n2',
      title: 'MS',
      label: 'Notes',
      body_html: '<html><body><div>hi</div></body></html>',
    } as never);
    await settle();
    expect(host.querySelector<HTMLButtonElement>('[data-fmt="attach"]')!.getAttribute('aria-disabled')).toBe('true');
  });
});
