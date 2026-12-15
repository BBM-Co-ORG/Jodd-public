// @vitest-environment jsdom
//
// "Link into wiki after extract" is the user's own request, so it runs whether
// or not automatic enrichment is on. The fake backend below applies the
// admission rule of llm/budget.rs (`Ledger::admit`): a call that names a
// parent is a follow-up nobody asked for, refused while enrichment is off, and
// a follow-up that fails closes the run for the ones after it.
// autolink.rs's `by_default_a_follow_up_is_refused_and_an_explicit_request_is_not`
// pins the same rule on the Rust side.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import './__fixtures__/dialogStub';
import { mount, unmount, flushSync, tick } from 'svelte';
import { currentAccount, selectedFolder, selectedSmartFolder, selectedTags, notes, selectedNote, folderSuggestions } from '../stores/notes';
import { extractModalOpen } from '../stores/ui';
import type { Note } from '../types';

const invoke = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({
  // Make note / Studio run as AI jobs: the bridge plays the runner.
  invoke: (cmd: string, args?: unknown) => bridgeJobs(invoke, cmd, args),
  Channel: class { onmessage: (m: unknown) => void = () => {}; },
}));

import { bridgeJobs, bridgedJobs, resetJobBridge } from './__fixtures__/jobBridge';
import { resetAiJobsForTest } from '../stores/aiJobs';
import { toast } from '../stores/toast';
import { get } from 'svelte/store';
import ExtractHost from './__fixtures__/ExtractHost.svelte';
import { AI_FAILED_LEAD } from '../ingestSources';

const ACCT = 'gmail:a@b.com';
const note = (uuid: string, title: string, label: string): Note => ({
  uuid, id: `id-${uuid}`, account_id: ACCT, title, body_html: '<p>x</p>',
  date: '2026-12-14T00:00:00Z', label,
} as Note);
const CREATED = note('new-uuid', 'Extracted', 'Notes/Inbox');
const TARGET = note('target-uuid', 'Target note', 'Notes/Work');
const LINKS = { ai_result_id: 'r1', auto_links: [{ uuid: 'other', title: 'Other', slug: 'other' }], proposed_appends: [] };

type Args = Record<string, unknown>;

describe('Link into wiki after extract', () => {
  let host: HTMLElement;
  let app: Record<string, unknown>;
  let enrichment: boolean;
  let policy: 'auto' | 'ask' | 'off';
  // What the provider was actually asked: a refused call never gets here.
  let admitted: string[];
  let runClosed: boolean;
  let folderAnswer: Promise<unknown>;
  let linkAnswer: Promise<unknown>;

  function admit(cmd: string, args: Args, answer: Promise<unknown>) {
    if (args.parentRequestId && !enrichment) {
      return Promise.reject('Automatic enrichment is off. The main result remains saved.');
    }
    if (args.parentRequestId && runClosed) return Promise.reject('AI workflow reservation expired.');
    admitted.push(cmd);
    return answer.catch((e) => {
      if (args.parentRequestId) runClosed = true;
      throw e;
    });
  }

  beforeEach(() => {
    vi.useFakeTimers();
    resetJobBridge();
    resetAiJobsForTest();
    toast.set(null);
    enrichment = false;
    policy = 'ask';
    admitted = [];
    runClosed = false;
    folderAnswer = Promise.resolve({ kind: 'none_fits' });
    linkAnswer = Promise.resolve(LINKS);
    invoke.mockReset();
    invoke.mockImplementation((cmd: string, args: Args = {}) => {
      switch (cmd) {
        case 'get_llm_settings': return Promise.resolve({ secondary_llm_calls: policy });
        case 'get_ai_limits': return Promise.resolve({ automatic_enrichment: enrichment });
        case 'analyze_ingest_sources': return Promise.resolve({ sources: [], mostly_urls: false, context_text: '', context_chars: 0 });
        case 'search_notes': return Promise.resolve([TARGET]);
        case 'extract_note': return Promise.resolve({ uuid: CREATED.uuid, label: CREATED.label });
        case 'append_extract_note': return Promise.resolve(TARGET.uuid);
        case 'list_cached_notes_in_folder': return Promise.resolve([CREATED, TARGET].filter((n) => n.label === args.path));
        case 'suggest_note_folder': return admit(cmd, args, folderAnswer);
        case 'suggest_wiki_links': return admit(cmd, args, linkAnswer);
        default: return Promise.resolve([]);
      }
    });
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    currentAccount.set(ACCT);
    selectedFolder.set('Notes');
    selectedSmartFolder.set(null);
    selectedTags.set(new Set());
    notes.set([]);
    selectedNote.set(null);
    folderSuggestions.set({});
    extractModalOpen.set(false);
    host = document.createElement('div');
    document.body.appendChild(host);
    app = mount(ExtractHost, { target: host }) as Record<string, unknown>;
  });

  afterEach(() => {
    unmount(app);
    host.remove();
    extractModalOpen.set(false);
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  async function settle() {
    for (let i = 0; i < 20; i++) {
      await tick();
      await Promise.resolve();
    }
    flushSync();
  }

  async function open() {
    extractModalOpen.set(true);
    await settle();
  }

  const button = (text: string) =>
    Array.from(host.querySelectorAll('button')).find((b) => b.textContent?.trim() === text)!;
  const box = () => host.querySelector<HTMLInputElement>('.link-after-extract input');
  const commands = () => invoke.mock.calls.map((c) => c[0] as string);

  function type(el: HTMLInputElement | HTMLTextAreaElement, value: string) {
    el.value = value;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
  }

  async function pickTarget() {
    button('Existing note…').click();
    flushSync();
    type(host.querySelector<HTMLInputElement>('input[placeholder^="Search notes"]')!, 'Target');
    await vi.advanceTimersByTimeAsync(150);
    await settle();
    Array.from(host.querySelectorAll<HTMLButtonElement>('.target-results button'))
      .find((b) => b.textContent?.includes(TARGET.title))!
      .dispatchEvent(new MouseEvent('click', { bubbles: true }));
    flushSync();
  }

  async function run(path: 'new' | 'append', ticked: boolean) {
    if (path === 'append') await pickTarget();
    if (ticked) box()!.click();
    type(host.querySelector('textarea')!, 'some source text');
    if (box()) expect(box()!.checked).toBe(ticked);
    host.querySelector<HTMLButtonElement>('button.primary')!.click();
    await settle();
    expect(commands()).toContain(path === 'append' ? 'append_extract_note' : 'extract_note');
  }

  // The notes a "Related: [[other]]" line was saved into.
  const linked = () => invoke.mock.calls
    .filter((c) => c[0] === 'save_note' && String(c[1].bodyHtml).includes('[[other]]'))
    .map((c) => c[1].existingUuid);

  describe.each([
    ['new', CREATED.uuid],
    ['append', TARGET.uuid],
  ] as const)('%s note, automatic enrichment off (the default)', (path, uuid) => {
    it('a tick links the saved note', async () => {
      await open();
      await run(path, true);
      expect(linked()).toEqual([uuid]);
    });

    it('a tick asks for links only, never for a folder', async () => {
      await open();
      await run(path, true);
      expect(commands()).not.toContain('suggest_note_folder');
      expect(admitted).toEqual(['suggest_wiki_links']);
    });

    it('without a tick nothing is asked', async () => {
      await open();
      await run(path, false);
      expect(admitted).toEqual([]);
      expect(linked()).toEqual([]);
    });

    it('an account set to Off has no box and asks nothing', async () => {
      policy = 'off';
      await open();
      expect(box()).toBeNull();
      await run(path, false);
      expect(admitted).toEqual([]);
    });
  });

  it('with enrichment on, a ticked link waits for the folder answer and shares the run', async () => {
    enrichment = true;
    let answerFolder!: (v: unknown) => void;
    folderAnswer = new Promise((r) => { answerFolder = r; });
    await open();
    await run('new', true);
    expect(admitted).toEqual(['suggest_note_folder']);
    answerFolder({ kind: 'none_fits' });
    await settle();
    expect(admitted).toEqual(['suggest_note_folder', 'suggest_wiki_links']);
    const root = invoke.mock.calls.find((c) => c[0] === 'extract_note')![1].requestId;
    expect(invoke.mock.calls.find((c) => c[0] === 'suggest_wiki_links')![1].parentRequestId).toBe(root);
  });

  it('with enrichment on, a ticked link is still made when the folder suggestion fails', async () => {
    enrichment = true;
    folderAnswer = Promise.reject('transport error: timeout');
    await open();
    await run('new', true);
    expect(linked()).toEqual([CREATED.uuid]);
  });

  it('an account set to Off asks nothing even with enrichment on', async () => {
    enrichment = true;
    policy = 'off';
    await open();
    await run('new', false);
    expect(admitted).toEqual([]);
  });

  // "Without AI" is the later and more specific answer.
  it.each([false, true])('Save the text without AI asks nothing, even when ticked (enrichment %s)', async (on) => {
    enrichment = on;
    const base = invoke.getMockImplementation()!;
    const url = 'https://youtu.be/mn2HYviRAa0';
    let ingests = 0;
    invoke.mockImplementation((cmd: string, args: Args = {}) => {
      if (cmd === 'analyze_ingest_sources') {
        return Promise.resolve({
          sources: [{ url, kind: 'youtube', supported: true, reason: null, duplicate_owner: null }],
          mostly_urls: true, context_text: '', context_chars: 0,
        });
      }
      if (cmd === 'ingest_sources') {
        return ingests++ === 0
          ? Promise.reject(`${AI_FAILED_LEAD}\nAI error: upstream error: x`)
          : Promise.resolve({ uuid: CREATED.uuid, label: CREATED.label, copies: [] });
      }
      return base(cmd, args);
    });
    await open();
    type(host.querySelector('textarea')!, url);
    await vi.advanceTimersByTimeAsync(1000);
    await settle();
    box()!.click();
    host.querySelector<HTMLButtonElement>('button.primary')!.click();
    await settle();
    button('Save the text without AI').click();
    await settle();
    expect(ingests).toBe(2);
    expect(admitted).toEqual([]);
  });

  // Ruling R26: the dialog closed while the save without AI ran, so the
  // store announces the note — and its Open must not call the AI either.
  it('Save the text without AI, finished after the close: Open asks nothing either', async () => {
    enrichment = true;
    const base = invoke.getMockImplementation()!;
    const url = 'https://youtu.be/mn2HYviRAa0';
    let ingests = 0;
    let finish!: (v: unknown) => void;
    invoke.mockImplementation((cmd: string, args: Args = {}) => {
      if (cmd === 'analyze_ingest_sources') {
        return Promise.resolve({
          sources: [{ url, kind: 'youtube', supported: true, reason: null, duplicate_owner: null }],
          mostly_urls: true, context_text: '', context_chars: 0,
        });
      }
      if (cmd === 'ingest_sources') {
        return ingests++ === 0
          ? Promise.reject(`${AI_FAILED_LEAD}\nAI error: upstream error: x`)
          : new Promise((res) => { finish = res; });
      }
      if (cmd === 'list_cached_notes') return Promise.resolve([CREATED]);
      return base(cmd, args);
    });
    await open();
    type(host.querySelector('textarea')!, url);
    await vi.advanceTimersByTimeAsync(1000);
    await settle();
    box()!.click();
    host.querySelector<HTMLButtonElement>('button.primary')!.click();
    await settle();
    button('Save the text without AI').click();
    await settle();
    const job = bridgedJobs().at(-1)!;
    expect(job.suggest_links).toBe(false);
    const sent = invoke.mock.calls.filter((c) => c[0] === 'start_ai_job').at(-1)![1] as { input: Args };
    expect(sent.input.without_ai).toBe(true); // R28: the button says so, not the mode
    host.querySelector('dialog')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    await settle();
    expect(host.querySelector('textarea')).toBeNull();
    finish({ uuid: CREATED.uuid, label: CREATED.label, copies: [] });
    await settle();
    await settle();
    expect(JSON.parse(job.result_json!).savedWithoutAi).toBe(true);
    const shown = get(toast);
    expect(shown?.text).toBe('Note ready: Extracted');
    shown!.action!.run();
    await settle();
    await settle();
    expect(get(selectedNote)?.uuid).toBe(CREATED.uuid);
    expect(admitted).toEqual([]);
  });

  // Ruling R28: Transcript without Clean sends the same mode as "Save the
  // text without AI" but is a choice like any other: ticked, its Open links.
  it('Transcript without Clean, ticked and finished after the close: Open still links', async () => {
    const base = invoke.getMockImplementation()!;
    const url = 'https://youtu.be/mn2HYviRAa0';
    let finish!: (v: unknown) => void;
    invoke.mockImplementation((cmd: string, args: Args = {}) => {
      if (cmd === 'analyze_ingest_sources') {
        return Promise.resolve({
          sources: [{ url, kind: 'youtube', supported: true, reason: null, duplicate_owner: null }],
          mostly_urls: true, context_text: '', context_chars: 0,
        });
      }
      if (cmd === 'ingest_sources') return new Promise((res) => { finish = res; });
      if (cmd === 'list_cached_notes') return Promise.resolve([CREATED]);
      return base(cmd, args);
    });
    await open();
    type(host.querySelector('textarea')!, url);
    await vi.advanceTimersByTimeAsync(1000);
    await settle();
    [...host.querySelectorAll('.make-option-label')].find((e) => e.textContent?.trim() === 'Transcript')!.closest('button')!.click();
    flushSync();
    host.querySelector<HTMLInputElement>('input.clean-transcript')!.click();
    flushSync();
    box()!.click();
    host.querySelector<HTMLButtonElement>('button.primary')!.click();
    await settle();
    const sent = invoke.mock.calls.find((c) => c[0] === 'start_ai_job')![1] as { input: Args; suggestLinks: boolean };
    expect(sent.input.mode).toEqual({ kind: 'transcript', clean: false });
    expect(sent.input.without_ai).toBeUndefined();
    expect(sent.suggestLinks).toBe(true);
    host.querySelector('dialog')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    await settle();
    finish({ uuid: CREATED.uuid, label: CREATED.label, copies: [] });
    await settle();
    await settle();
    const job = bridgedJobs().at(-1)!;
    expect(JSON.parse(job.result_json!).savedWithoutAi).toBeUndefined();
    get(toast)!.action!.run();
    await settle();
    await settle();
    expect(admitted).toEqual(['suggest_wiki_links']);
  });

  // The append is saved and the dialog closed by then: a slow link call must
  // not leave the next opening busy, with a Stop that stops nothing.
  it('the dialog is usable again while links for an append are still being found', async () => {
    linkAnswer = new Promise(() => {});
    await open();
    await run('append', true);
    expect(admitted).toEqual(['suggest_wiki_links']);
    await open();
    expect(host.querySelector('textarea')!.disabled).toBe(false);
  });
});
