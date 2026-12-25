// @vitest-environment jsdom
//
// The account picker in the Make a note dialog — the one both "Make a note
// with AI…" and "What's on my TV…" open. The Share to Jodd sheet had one
// (#444); these two only ever saved to the account that happened to be open,
// so a phone had to close the dialog and switch accounts first (2026-12-09,
// S23 FE). Picking an account switches the app to it: everything the dialog
// does runs in the current account.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import './__fixtures__/dialogStub';
import { mount, unmount, flushSync, tick } from 'svelte';
import { get } from 'svelte/store';

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/core', () => ({
  // Make note / Studio run as AI jobs: the bridge plays the runner.
  invoke: (cmd: string, args?: unknown) => bridgeJobs(invoke, cmd, args),
  Channel: class { onmessage: (m: unknown) => void = () => {}; },
}));

import { bridgeJobs, resetJobBridge } from './__fixtures__/jobBridge';
import { resetAiJobsForTest } from '../stores/aiJobs';
import ExtractHost from './__fixtures__/ExtractHost.svelte';
import { accounts, currentAccount, capabilitiesByAccount, selectedFolder } from '../stores/notes';
import { extractModalOpen } from '../stores/ui';
import { extractPrefill } from '../capture';
import { tvs } from '../tvs';
import { ANALYZE_DEBOUNCE_MS } from '../ingestSources';

const GMAIL = 'gmail:a@x';
const SSH = 'ssh:k1';
const MS = 'microsoft:b@x';
const READ_ONLY = { has_trash: false, writes: { notes: false, relocate: false, folders: false, sidecars: false } };

async function settle() {
  for (let i = 0; i < 12; i++) {
    await tick();
    await Promise.resolve();
  }
  flushSync();
}
const afterDebounce = () => new Promise((r) => setTimeout(r, ANALYZE_DEBOUNCE_MS + 20));

describe('Make a note dialog: account picker', () => {
  let host: HTMLElement;
  let app: Record<string, unknown> | null;

  beforeEach(() => {

    resetJobBridge();

    resetAiJobsForTest();
    invoke.mockReset();
    invoke.mockImplementation((cmd: string) => {
      switch (cmd) {
        case 'analyze_ingest_sources':
          return Promise.resolve({ sources: [], mostly_urls: false, context_text: '', context_chars: 0 });
        case 'tv_now_playing':
          return new Promise(() => {}); // still asking: the picker must not wait on the TV
        case 'check_duplicate_citations':
          return Promise.resolve([]);
        case 'extract_note':
          return Promise.resolve({ uuid: 'u1', label: 'Notes/Inbox' });
        case 'get_ai_limits':
          return Promise.resolve({ automatic_enrichment: false });
        default:
          return Promise.resolve([]);
      }
    });
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    accounts.set([
      { id: GMAIL, email: 'a@x', added_at: '', backend_kind: 'gmail' },
      { id: SSH, email: 'me@host:Jodd-Notes', added_at: '', backend_kind: 'ssh' },
      { id: MS, email: 'b@x', added_at: '', backend_kind: 'microsoft' },
    ]);
    capabilitiesByAccount.set({ [MS]: READ_ONLY } as never);
    currentAccount.set(GMAIL);
    selectedFolder.set('Notes');
    extractPrefill.set(null);
    extractModalOpen.set(false);
    tvs.set([]);
    host = document.createElement('div');
    document.body.appendChild(host);
    app = null;
  });

  afterEach(() => {
    if (app) unmount(app);
    host.remove();
    extractModalOpen.set(false);
    extractPrefill.set(null);
    vi.restoreAllMocks();
  });

  async function open(prefill: Parameters<typeof extractPrefill.set>[0] = null) {
    extractPrefill.set(prefill);
    extractModalOpen.set(true);
    app = mount(ExtractHost, { target: host }) as Record<string, unknown>;
    await settle();
  }
  const select = () => host.querySelector('.account-picker select') as HTMLSelectElement | null;
  const options = () => [...(select()?.querySelectorAll('option') ?? [])].map((o) => o.textContent?.trim());
  async function pick(id: string) {
    const s = select()!;
    s.value = id;
    s.dispatchEvent(new Event('change', { bubbles: true }));
    await settle();
  }
  const destination = () => host.querySelector('.destination-line')?.textContent;

  it('offers every account that can take a note, named with its place, starting at the open one', async () => {
    await open();
    expect(options()).toEqual(['a@x · Gmail', 'me@host:Jodd-Notes · SSH']);
    expect(select()!.value).toBe(GMAIL);
  });

  it('picking an account switches to it, and the destination line follows', async () => {
    await open();
    await pick(SSH);
    expect(get(currentAccount)).toBe(SSH);
    expect(destination()).toContain('in me@host:Jodd-Notes · SSH.');
  });

  it('the note is made in the picked account', async () => {
    await open();
    await pick(SSH);
    const textarea = host.querySelector('textarea')!;
    textarea.value = 'some source text';
    textarea.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    [...host.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Make note')!.click();
    await settle();
    const call = invoke.mock.calls.find((c) => c[0] === 'extract_note');
    expect((call?.[1] as { accountId: string }).accountId).toBe(SSH);
  });

  it('re-reads the source for the picked account (existing citations are per account)', async () => {
    await open();
    const textarea = host.querySelector('textarea')!;
    textarea.value = 'https://youtu.be/abc';
    textarea.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    await afterDebounce();
    await pick(SSH);
    await afterDebounce();
    const analyzed = invoke.mock.calls
      .filter((c) => c[0] === 'analyze_ingest_sources')
      .map((c) => (c[1] as { accountId: string }).accountId);
    expect(analyzed.at(-1)).toBe(SSH);
  });

  it("is there when What's on my TV opens the dialog, while the TV is still asked", async () => {
    await open({ kind: 'tv' });
    expect(invoke.mock.calls.some((c) => c[0] === 'tv_now_playing')).toBe(true);
    expect(options()).toEqual(['a@x · Gmail', 'me@host:Jodd-Notes · SSH']);
    await pick(SSH);
    expect(get(currentAccount)).toBe(SSH);
  });

  it('is not shown when only one account can take the note', async () => {
    capabilitiesByAccount.set({ [MS]: READ_ONLY, [SSH]: READ_ONLY } as never);
    await open();
    expect(select()).toBeNull();
  });

  it('never shows a read-only open account as chosen', async () => {
    currentAccount.set(MS);
    await open();
    expect(select()!.value).toBe('');
    expect(options()[0]).toBe('Choose an account');
    await pick(GMAIL);
    expect(get(currentAccount)).toBe(GMAIL);
    expect(options()).toEqual(['a@x · Gmail', 'me@host:Jodd-Notes · SSH']);
  });
});
