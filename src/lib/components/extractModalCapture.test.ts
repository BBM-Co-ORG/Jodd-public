// @vitest-environment jsdom
//
// Share to Jodd → "Summarize with AI" (spec 2026-10-06-share-to-jodd §3.5).
// The capture sheet hands the shared content to this modal through
// `extractPrefill`; the modal consumes it once, and retires the capture only
// when a note made in THAT opening exists.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import './__fixtures__/dialogStub';
import { mount, unmount, flushSync, tick } from 'svelte';
import { get } from 'svelte/store';
import { currentAccount, selectedFolder, notes, selectedNote, folderSuggestions } from '../stores/notes';
import { extractPrefill, pendingCaptures, type PendingCapture } from '../capture';
import { ANALYZE_DEBOUNCE_MS } from '../ingestSources';

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/core', () => ({
  // Make note / Studio run as AI jobs: the bridge plays the runner.
  invoke: (cmd: string, args?: unknown) => bridgeJobs(invoke, cmd, args),
  Channel: class {
    onmessage: (m: unknown) => void = () => {};
  },
}));

import { bridgeJobs, bridgedJobs, resetJobBridge } from './__fixtures__/jobBridge';
import { resetAiJobsForTest } from '../stores/aiJobs';
import LessonExtractModal from './LessonExtractModal.svelte';

const ACCT = 'gmail:a@b.com';
const LINK = 'https://a.example/post';

async function settle() {
  for (let i = 0; i < 12; i++) {
    await tick();
    await Promise.resolve();
  }
  flushSync();
}

describe('LessonExtractModal — a capture handed over by the share sheet', () => {
  let host: HTMLElement;
  let app: Record<string, unknown>;

  beforeEach(() => {

    resetJobBridge();

    resetAiJobsForTest();
    vi.useFakeTimers();
    invoke.mockReset();
    invoke.mockImplementation((cmd: string) => {
      switch (cmd) {
        case 'analyze_ingest_sources':
          return Promise.resolve({
            sources: [{ url: LINK, kind: 'web', supported: true, reason: null, duplicate_owner: null }],
            mostly_urls: true,
            context_text: '',
            context_chars: 0,
          });
        case 'ingest_sources':
          return Promise.resolve({ uuid: 'NEW', label: 'Notes/Inbox' });
        default:
          return Promise.resolve([]);
      }
    });
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    currentAccount.set(ACCT);
    selectedFolder.set('Notes');
    notes.set([]);
    selectedNote.set(null);
    folderSuggestions.set({});
    host = document.createElement('div');
    document.body.appendChild(host);
  });

  afterEach(() => {
    unmount(app);
    host.remove();
    vi.useRealTimers();
    vi.restoreAllMocks();
    extractPrefill.set(null);
  });

  async function open() {
    app = mount(LessonExtractModal, { target: host, props: { open: true } }) as Record<string, unknown>;
    await settle();
    await vi.advanceTimersByTimeAsync(ANALYZE_DEBOUNCE_MS);
    await settle();
  }

  it('fills the source and title once, and clears the hand-off', async () => {
    extractPrefill.set({ kind: 'capture', captureId: 'c1', text: LINK, title: 'A post' });
    await open();
    expect(host.querySelector('textarea')!.value).toBe(LINK);
    expect([...host.querySelectorAll('input')].some((i) => i.value === 'A post')).toBe(true);
    expect(get(extractPrefill)).toBeNull();
    // The link was analysed like a paste: it is offered for ingest.
    expect(host.querySelector('.ingest-sources')).not.toBeNull();
  });

  it('opens on the AI mode chosen in the sheet', async () => {
    extractPrefill.set({ kind: 'capture', captureId: 'c1', text: 'plain text, no link', title: '', workflow: 'summarize' });
    await open();
    const active = host.querySelector('[aria-labelledby="make-heading"] button.active');
    expect(active?.querySelector('.make-option-label')?.textContent?.trim()).toBe('Summarize');
  });

  it('retires the capture once the note it became exists — from the sheet at once, then in Rust', async () => {
    const c1 = { id: 'c1' } as PendingCapture;
    pendingCaptures.set([c1, { id: 'c2' } as PendingCapture]);
    extractPrefill.set({ kind: 'capture', captureId: 'c1', text: LINK, title: '' });
    await open();
    host.querySelector<HTMLButtonElement>('button.primary')!.click();
    await settle();
    expect(invoke).toHaveBeenCalledWith('complete_capture', { captureId: 'c1' });
    expect(get(pendingCaptures).map((c) => c.id)).not.toContain('c1');
  });

  // Spec 2026-12-14 §5.1: the shared item counts as handled once the job
  // holds it on disk — not when the note exists — so closing the running
  // dialog does not bring the share sheet back.
  it('a_shared_item_is_retired_when_the_job_is_recorded', async () => {
    const base = invoke.getMockImplementation()!;
    invoke.mockImplementation((cmd: string, args: unknown) => (cmd === 'ingest_sources' ? new Promise(() => {}) : base(cmd, args)));
    pendingCaptures.set([{ id: 'c1' } as PendingCapture, { id: 'c2' } as PendingCapture]);
    extractPrefill.set({ kind: 'capture', captureId: 'c1', text: LINK, title: '' });
    await open();
    host.querySelector<HTMLButtonElement>('button.primary')!.click();
    await settle();
    const order = invoke.mock.calls.map(([c]) => c);
    expect(order.indexOf('start_ai_job')).toBeGreaterThanOrEqual(0);
    expect(order.indexOf('complete_capture')).toBeGreaterThan(order.indexOf('start_ai_job'));
    expect(invoke).toHaveBeenCalledWith('complete_capture', { captureId: 'c1' });
    expect(get(pendingCaptures).map((c) => c.id)).not.toContain('c1');
    expect(bridgedJobs().at(-1)!.state).toBe('running');
    // The run is still going; closing lets it, and the capture stays handled.
    host.querySelector('dialog')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    await settle();
    expect(host.querySelector('textarea')).toBeNull();
    expect(get(pendingCaptures).map((c) => c.id)).not.toContain('c1');
    expect(invoke.mock.calls.filter(([c]) => c === 'complete_capture')).toHaveLength(1);
  });

  it('an opening that did not come from a capture never retires one', async () => {
    await open();
    const textarea = host.querySelector('textarea')!;
    textarea.value = LINK;
    textarea.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    await vi.advanceTimersByTimeAsync(ANALYZE_DEBOUNCE_MS);
    await settle();
    host.querySelector<HTMLButtonElement>('button.primary')!.click();
    await settle();
    expect(invoke.mock.calls.some(([c]) => c === 'ingest_sources')).toBe(true);
    expect(invoke.mock.calls.some(([c]) => c === 'complete_capture')).toBe(false);
  });
});
