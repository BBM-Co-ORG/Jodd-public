// @vitest-environment jsdom
//
// The Extract modal on Modal (Task 2.6): what closing does. A run is a
// background AI job (spec 2026-12-14 §5.1): closing it — Esc, the close
// button, the backdrop, Android Back, "Keep going in background" — closes at
// once and the job keeps going; Stop is the only thing that stops it. Action
// items, which ends in a preview, keeps the old rule: a close cancels it and
// keeps the modal. The person's own unsaved input makes closing ask; a
// finished run closes INTO its destination with Modal.closeInto, so Android
// Back from the note lands beneath the modal instead of re-opening it.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import './__fixtures__/dialogStub';
import { mount, unmount, flushSync, tick } from 'svelte';
import { get, type Writable } from 'svelte/store';

vi.mock('../stores/platform', async () => {
  const { writable } = await import('svelte/store');
  return { isAndroid: writable(false) };
});
vi.mock('../stores/viewport', async () => {
  const { writable } = await import('svelte/store');
  return { androidLayoutMode: writable('phone') };
});

const invoke = vi.fn();
vi.mock('../extract/postSuggestions', () => ({
  runPostExtractSuggestions: vi.fn(async () => {}),
  runPostAppendLinks: vi.fn(async () => {}),
}));
vi.mock('@tauri-apps/api/core', () => ({
  // Make note / Studio run as AI jobs: the bridge plays the runner.
  invoke: (cmd: string, args?: unknown) => bridgeJobs(invoke, cmd, args),
  Channel: class { onmessage: (m: unknown) => void = () => {}; },
}));

import { bridgeJobs, bridgedJobs, resetJobBridge } from './__fixtures__/jobBridge';
import { resetAiJobsForTest, applyJobEvent, aiJobs, type ExtractJobForm } from '../stores/aiJobs';
import ExtractHost from './__fixtures__/ExtractHost.svelte';
import { extractModalOpen } from '../stores/ui';
import { toast } from '../stores/toast';
import { runPostExtractSuggestions } from '../extract/postSuggestions';
import { AI_CONSENT_NEEDED } from '../aiConsent';
import LessonExtractModal from './LessonExtractModal.svelte';
import { currentAccount, selectedFolder, selectedSmartFolder, selectedTags, notes, selectedNote, folderSuggestions } from '../stores/notes';
import { extractPrefill } from '../capture';
import { isAndroid as isAndroidReadonly } from '../stores/platform';
import {
  handlePopState,
  initPhoneNavHistory,
  depthFromHistoryState,
  overlayFromHistoryState,
  navigateToPane,
  backLabel,
} from '../stores/phoneNav';
import type { Note } from '../types';

const isAndroid = isAndroidReadonly as unknown as Writable<boolean>;

const ACCT = 'gmail:a@b.com';
const CREATED: Note = {
  uuid: 'new-uuid', id: '', account_id: ACCT, title: 'Extracted', body_html: '<p>x</p>',
  date: '2026-09-15T00:00:00Z', label: 'Notes/Inbox',
} as Note;

async function settle() {
  for (let i = 0; i < 12; i++) {
    await tick();
    await Promise.resolve();
  }
  flushSync();
}

function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}

const esc = () => new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });

describe('LessonExtractModal on Modal', () => {
  let host: HTMLElement;
  let app: Record<string, unknown> | null;
  let run: ReturnType<typeof deferred<unknown>>;

  beforeEach(() => {
    resetJobBridge();
    resetAiJobsForTest();
    run = deferred();
    invoke.mockReset();
    invoke.mockImplementation((cmd: string) => {
      switch (cmd) {
        case 'check_duplicate_citations': return Promise.resolve([]);
        case 'analyze_ingest_sources': return Promise.resolve({ sources: [], mostly_urls: false, context_text: '', context_chars: 0 });
        case 'extract_note': return run.promise;
        case 'cancel_extraction': return Promise.resolve(true);
        case 'list_cached_notes_in_folder': return Promise.resolve([CREATED]);
        case 'list_note_tags': return Promise.resolve([]);
        case 'get_ai_limits': return { automatic_enrichment: false };
        default: return Promise.resolve([]);
      }
    });
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    isAndroid.set(false);
    currentAccount.set(ACCT);
    selectedFolder.set('Notes');
    selectedSmartFolder.set(null);
    selectedTags.set(new Set());
    notes.set([]);
    selectedNote.set(null);
    folderSuggestions.set({});
    extractPrefill.set(null);
    toast.set(null);
    vi.mocked(runPostExtractSuggestions).mockClear();
    host = document.createElement('div');
    document.body.appendChild(host);
    app = null;
  });

  afterEach(() => {
    if (app) unmount(app);
    host.remove();
    vi.restoreAllMocks();
  });

  async function open() {
    app = mount(LessonExtractModal, { target: host, props: { open: true } }) as Record<string, unknown>;
    await settle();
  }
  const dialogs = () => [...host.querySelectorAll('dialog')];
  const modal = () => dialogs()[0];
  const guard = () => dialogs().find((d) => d.textContent?.includes('Discard unsaved changes?'));
  const button = (label: string, root: ParentNode = host) =>
    [...root.querySelectorAll('button')].find((b) => b.textContent?.trim() === label) as HTMLButtonElement | undefined;
  async function typeSource(text: string) {
    const textarea = host.querySelector('textarea')!;
    textarea.value = text;
    textarea.dispatchEvent(new Event('input', { bubbles: true }));
    await settle();
  }

  // Final review 2026-10-20: at md (480px) the five-option workflow toggle
  // wrapped its labels; main's Extract card was 600px. lg is 640px.
  it('is a large card, wide enough for the workflow toggle on one row', async () => {
    await open();
    expect(modal().dataset.size).toBe('lg');
  });

  it('with nothing typed, Esc closes at once', async () => {
    await open();
    modal().dispatchEvent(esc());
    await settle();
    expect(guard()).toBeUndefined();
    expect(host.querySelector('textarea')).toBeNull();
  });

  it('typed source makes closing ask; Keep editing keeps it, Discard closes', async () => {
    await open();
    await typeSource('my notes');
    modal().dispatchEvent(esc());
    await settle();
    expect(guard()).toBeTruthy();
    button('Keep editing', guard())!.click();
    await settle();
    expect(host.querySelector('textarea')!.value).toBe('my notes');
    modal().dispatchEvent(esc());
    await settle();
    button('Discard', guard())!.click();
    await settle();
    expect(host.querySelector('textarea')).toBeNull();
  });

  it('a typed title alone makes closing ask', async () => {
    await open();
    const title = host.querySelector<HTMLInputElement>('input[placeholder="Made from the result"]')!;
    title.value = 'Mine';
    title.dispatchEvent(new Event('input', { bubbles: true }));
    await settle();
    modal().dispatchEvent(esc());
    await settle();
    expect(guard()).toBeTruthy();
  });

  it('what a capture handed over is not unsaved input: closing does not ask', async () => {
    extractPrefill.set({ kind: 'capture', captureId: 'c1', text: 'shared text', title: 'Shared', workflow: 'summarize' });
    await open();
    expect(host.querySelector('textarea')!.value).toBe('shared text');
    modal().dispatchEvent(esc());
    await settle();
    expect(guard()).toBeUndefined();
    expect(host.querySelector('textarea')).toBeNull();
  });

  const STILL_WORKING = 'Still working. Find it under AI jobs.';
  const cancelled = () => invoke.mock.calls.filter(([c]) => c === 'cancel_extraction' || c === 'stop_ai_job');

  async function startRun() {
    await typeSource('my notes');
    button('Make note')!.click();
    await settle();
    expect(invoke.mock.calls.some(([c]) => c === 'extract_note')).toBe(true);
  }

  // Owner decision 2026-12-15: ai_jobs.label outlives the job's input, so it
  // never holds pasted text, whatever the language or length.
  for (const text of ['my private plan', 'บันทึกส่วนตัวของฉันเกี่ยวกับแผนลับ', `${'long line '.repeat(20)}tail`]) {
    it(`a pasted-text job's label never holds the text (${text.slice(0, 10)})`, async () => {
      await open();
      await typeSource(text);
      button('Make note')!.click();
      await settle();
      const started = invoke.mock.calls.find(([c]) => c === 'start_ai_job')!;
      const label = (started[1] as { label: string }).label;
      expect(label).toBe('Pasted text');
      expect(label).not.toContain(text.slice(0, 8));
    });
  }

  // Updated for background jobs (spec 2026-12-14 §5.1): this used to cancel
  // the run and keep the modal.
  it('Esc while a run is in flight closes at once; the run keeps going', async () => {
    await open();
    await startRun();
    modal().dispatchEvent(esc());
    await settle();
    expect(cancelled()).toEqual([]);
    expect(guard()).toBeUndefined();
    expect(host.querySelector('textarea')).toBeNull();
    expect(get(toast)?.text).toBe(STILL_WORKING);
    expect(bridgedJobs().at(-1)!.state).toBe('running');
  });

  const closers: [string, () => void][] = [
    ['Esc', () => modal().dispatchEvent(esc())],
    ['the close button', () => modal().querySelector<HTMLButtonElement>('button[aria-label="Close"]')!.click()],
    ['the backdrop', () => modal().click()],
  ];
  for (const [name, close] of closers) {
    it(`closing_a_running_extract_never_cancels_or_asks: ${name}`, async () => {
      await open();
      await startRun();
      close();
      await settle();
      expect(guard()).toBeUndefined();
      expect(host.querySelector('textarea')).toBeNull();
      expect(cancelled()).toEqual([]);
      expect(get(toast)?.text).toBe(STILL_WORKING);
    });
  }

  it('unmount_during_a_run_does_not_stop_it: onDestroy', async () => {
    await open();
    await startRun();
    unmount(app!);
    app = null;
    await settle();
    expect(cancelled()).toEqual([]);
    expect(bridgedJobs().at(-1)!.state).toBe('running');
  });

  it('unmount_during_a_run_does_not_stop_it: the open effect', async () => {
    extractModalOpen.set(true);
    app = mount(ExtractHost, { target: host }) as Record<string, unknown>;
    await settle();
    await startRun();
    extractModalOpen.set(false);
    await settle();
    expect(host.querySelector('textarea')).toBeNull();
    expect(cancelled()).toEqual([]);
    expect(bridgedJobs().at(-1)!.state).toBe('running');
  });

  it('stop_is_the_only_way_to_stop: Stop stops the job', async () => {
    await open();
    await startRun();
    const job = bridgedJobs().at(-1)!;
    button('Stop')!.click();
    await settle();
    expect(invoke).toHaveBeenCalledWith('stop_ai_job', { id: job.id });
    // The backend cancels the run; the stopped job writes nothing and says nothing.
    run.reject('cancelled');
    await settle();
    expect(bridgedJobs().at(-1)!.state).toBe('stopped');
    expect(modal().open).toBe(true);
    expect(host.querySelector('textarea')!.value).toBe('my notes');
    expect(host.querySelector('.error')).toBeNull();
    expect(button('Make note')).toBeTruthy();
  });

  it('the_footer_offers_keep_going: it closes as the close button does', async () => {
    await open();
    expect(button('Keep going in background')).toBeUndefined();
    await startRun();
    expect(button('Stop')).toBeTruthy();
    button('Keep going in background')!.click();
    await settle();
    expect(host.querySelector('textarea')).toBeNull();
    expect(guard()).toBeUndefined();
    expect(cancelled()).toEqual([]);
    expect(get(toast)?.text).toBe(STILL_WORKING);
  });

  it('staying_open_opens_the_note_as_today, once, and the store does not toast', async () => {
    await open();
    await startRun();
    const job = bridgedJobs().at(-1)!;
    run.resolve({ uuid: CREATED.uuid, label: 'Notes/Inbox', copies: [] });
    await settle();
    await settle();
    expect(host.querySelector('textarea')).toBeNull();
    expect(get(selectedNote)?.uuid).toBe(CREATED.uuid);
    expect(get(selectedFolder)).toBe('Notes/Inbox');
    // showCreatedNote painted once (the store painted nothing)…
    expect(invoke.mock.calls.filter(([c]) => c === 'list_note_tags')).toHaveLength(1);
    // …the suggestions ran once, in the run's own request…
    expect(runPostExtractSuggestions).toHaveBeenCalledTimes(1);
    expect(runPostExtractSuggestions).toHaveBeenCalledWith(ACCT, expect.objectContaining({ uuid: CREATED.uuid }), job.request_id, expect.anything());
    // …and no "Note ready" toast.
    expect(get(toast)).toBeNull();
  });

  it('a job that finishes after the close is announced once, by the store, without moving the user', async () => {
    await open();
    await startRun();
    modal().dispatchEvent(esc());
    await settle();
    expect(get(toast)?.text).toBe(STILL_WORKING);
    run.resolve({ uuid: CREATED.uuid, label: 'Notes/Inbox', copies: [] });
    await settle();
    await settle();
    expect(get(toast)?.text).toBe('Note ready: Extracted');
    expect(invoke.mock.calls.filter(([c]) => c === 'list_note_tags')).toHaveLength(1);
    expect(get(selectedNote)).toBeNull();
    expect(get(selectedFolder)).toBe('Notes');
    expect(runPostExtractSuggestions).not.toHaveBeenCalled();
  });

  // Spec §5.4: needs_user results go through the existing UI.
  it('a low-confidence job shows the preview, and Keep finishes that job', async () => {
    const preview = {
      mode: 'new', account_id: ACCT, target_uuid: null, destination_label: 'Notes/Inbox', title: 'Unsure',
      tags: [], lessons_markdown: '- a', meta_lessons_markdown: null, confidence: 'low', source_text: 'my notes', title_override: null,
    };
    const base = invoke.getMockImplementation()!;
    // As the backend now does: the confirm finishes the job in SQLite and
    // sends `ai-jobs-changed` (gotcha #6).
    invoke.mockImplementation((cmd: string, args: unknown) => {
      if (cmd !== 'confirm_extract_preview') return base(cmd, args);
      const j = bridgedJobs().at(-1)!;
      Object.assign(j, { state: 'done', finished_at: Date.now(), result_uuid: CREATED.uuid, result_label: 'Notes/Inbox' });
      applyJobEvent({ id: j.id, accountId: j.account_id, state: 'done', progress: null, removed: false });
      return Promise.resolve({ uuid: CREATED.uuid, label: 'Notes/Inbox', copies: [] });
    });
    await open();
    await startRun();
    const job = bridgedJobs().at(-1)!;
    run.reject(`LOW_CONFIDENCE_PREVIEW:${JSON.stringify(preview)}`);
    await settle();
    expect(job.state).toBe('needs_user');
    expect(host.textContent).toContain('Unsure');
    expect(button('Keep going in background')).toBeUndefined();
    button('Keep')!.click();
    await settle();
    await settle();
    expect(invoke).toHaveBeenCalledWith('confirm_extract_preview', expect.objectContaining({ preview, jobId: job.id }));
    expect(get(selectedNote)?.uuid).toBe(CREATED.uuid);
    // The badge clears, and the store does not toast the note the dialog showed.
    expect(get(aiJobs).get(job.id)?.state).toBe('done');
    expect(get(toast)?.text ?? '').not.toContain('Note ready');
  });

  // Ruling R27: Discard is the person's answer to the job that asked.
  it('discarding a low-confidence preview removes its job', async () => {
    const preview = {
      mode: 'new', account_id: ACCT, target_uuid: null, destination_label: 'Notes/Inbox', title: 'Unsure',
      tags: [], lessons_markdown: '- a', meta_lessons_markdown: null, confidence: 'low', source_text: 'my notes', title_override: null,
    };
    await open();
    await startRun();
    const job = bridgedJobs().at(-1)!;
    run.reject(`LOW_CONFIDENCE_PREVIEW:${JSON.stringify(preview)}`);
    await settle();
    button('Discard')!.click();
    await settle();
    expect(invoke).toHaveBeenCalledWith('remove_ai_job', { id: job.id });
    expect(bridgedJobs()).toEqual([]);
    expect(host.textContent).not.toContain('Unsure');
  });

  // Ruling R27: a run again from the dialog replaces the failed or stopped
  // job it showed, which would otherwise keep asking in the jobs list.
  for (const [how, end] of [
    ['failed', (r: typeof run) => r.reject('The provider refused the request.')],
    ['stopped', (r: typeof run) => { button('Stop')!.click(); r.reject('cancelled'); }],
  ] as const) {
    it(`running again removes the ${how} job the dialog showed`, async () => {
      await open();
      await startRun();
      const first = bridgedJobs().at(-1)!;
      end(run);
      await settle();
      expect(first.state).toBe(how);
      run = deferred();
      button('Make note')!.click();
      await settle();
      expect(invoke).toHaveBeenCalledWith('remove_ai_job', { id: first.id });
      expect(bridgedJobs().map((j) => j.id)).toEqual([expect.not.stringMatching(new RegExp(`^${first.id}$`))]);
    });
  }

  // Ruling R30: Open on a needs-you job refills the dialog with the job's
  // own end shown, and a re-submit retires that job's row.
  it('a re-submit after Open from the jobs list removes the needs-you job', async () => {
    const form: ExtractJobForm = {
      sourceText: 'my notes', title: '', workflow: 'extract', destination: { accountId: ACCT },
      selectedUrls: [], linkTicked: false, sourceMode: 'paste',
    };
    const stale = {
      id: 'stale', request_id: 'r', account_id: ACCT, kind: 'extract', state: 'needs_user', label: 'my notes',
      result_uuid: null, result_label: null, result_json: null, message: AI_CONSENT_NEEDED, created_at: 1,
      finished_at: 2, has_user_text: true, suggest_links: false, progress: null,
    } as const;
    extractPrefill.set({ kind: 'job', form, job: { ...stale } });
    await open();
    await settle();
    expect(host.querySelector('textarea')!.value).toBe('my notes');
    button('Make note')!.click();
    await settle();
    expect(invoke).toHaveBeenCalledWith('remove_ai_job', { id: 'stale' });
  });

  // A shown job never outlives what the dialog shows (fix round 2): a run
  // on another account must not remove the first account's failed job.
  it('a failed job on one account is not removed by a run on another', async () => {
    await open();
    await startRun();
    const failed = bridgedJobs().at(-1)!;
    run.reject('The provider refused the request.');
    await settle();
    expect(failed.state).toBe('failed');
    currentAccount.set('gmail:b@b.com');
    await settle();
    expect(host.querySelector('.error')).toBeNull();
    run = deferred();
    host.querySelector<HTMLButtonElement>('button.primary')!.click();
    await settle();
    expect(bridgedJobs().at(-1)!.account_id).toBe('gmail:b@b.com');
    expect(invoke.mock.calls.some(([c]) => c === 'remove_ai_job')).toBe(false);
    expect(bridgedJobs().map((j) => j.id)).toContain(failed.id);
  });

  // Allow answers the refusal on screen: Action items' own, not a job's.
  it('Allow after an Action items refusal never retries the job shown before it', async () => {
    const refusal = `provider not configured: ${AI_CONSENT_NEEDED}`;
    const base = invoke.getMockImplementation()!;
    invoke.mockImplementation((cmd: string, args: unknown) => {
      if (cmd === 'preview_action_items') return Promise.reject(refusal);
      if (cmd === 'allow_ai_for_account') return Promise.resolve();
      return base(cmd, args);
    });
    await open();
    await startRun();
    run.reject(refusal); // the job's refusal, the same words
    await settle();
    expect(bridgedJobs().at(-1)!.state).toBe('needs_user');
    [...host.querySelectorAll('.make-option-label')].find((e) => e.textContent?.trim() === 'Action items')!.closest('button')!.click();
    await settle();
    button('Preview action items')!.click();
    await settle();
    expect(host.querySelector('.error')?.textContent).toContain(AI_CONSENT_NEEDED);
    [...host.querySelectorAll('button')].find((b) => /Allow AI/.test(b.textContent ?? ''))!.click();
    await settle();
    expect(invoke.mock.calls.some(([c]) => c === 'allow_ai_for_account')).toBe(true);
    expect(invoke.mock.calls.some(([c]) => c === 'retry_ai_job')).toBe(false);
  });

  it('a job the dialog never showed is never removed by a run', async () => {
    await open();
    await startRun();
    run.resolve({ uuid: CREATED.uuid, label: 'Notes/Inbox', copies: [] });
    await settle();
    await settle();
    expect(invoke.mock.calls.some(([c]) => c === 'remove_ai_job')).toBe(false);
  });

  // A refill whose append target is gone says so; it never turns into a new
  // note on its own.
  it('a refill whose note to add to is gone asks for another', async () => {
    await open();
    const refill = (app as { refillExtract: (f: ExtractJobForm) => Promise<void> }).refillExtract;
    await refill({
      sourceText: 'my notes', title: '', workflow: 'extract',
      destination: { accountId: ACCT, targetUuid: 'gone-uuid' },
      selectedUrls: [], linkTicked: false, sourceMode: 'paste',
    });
    await settle();
    expect(host.querySelector('.error')?.textContent).toContain('The note this was adding to is gone');
    host.querySelector<HTMLButtonElement>('button.primary')!.click();
    await settle();
    expect(invoke.mock.calls.some(([c]) => c === 'start_ai_job')).toBe(false);
  });

  it('a consent refusal from the job offers Allow, as the command error did', async () => {
    await open();
    await startRun();
    run.reject(`provider not configured: ${AI_CONSENT_NEEDED}`);
    await settle();
    expect(host.querySelector('.error')?.textContent).toContain(AI_CONSENT_NEEDED);
    expect([...host.querySelectorAll('button')].some((b) => /Allow AI/.test(b.textContent ?? ''))).toBe(true);
  });

  it('a failed job says what did not happen, with the diagnosis', async () => {
    await open();
    await startRun();
    run.reject('The provider refused the request.');
    await settle();
    expect(host.querySelector('.error')?.textContent).toBe("Couldn't make the note. The provider refused the request.");
    expect(host.querySelector('textarea')!.value).toBe('my notes');
  });

  it('action_items_keeps_todays_close_behaviour: a close cancels the preview and keeps the modal', async () => {
    const preview = deferred<unknown>();
    const base = invoke.getMockImplementation()!;
    invoke.mockImplementation((cmd: string, args: unknown) => (cmd === 'preview_action_items' ? preview.promise : base(cmd, args)));
    await open();
    await typeSource('meeting notes');
    [...host.querySelectorAll('.make-option-label')].find((e) => e.textContent?.trim() === 'Action items')!.closest('button')!.click();
    await settle();
    button('Preview action items')!.click();
    await settle();
    const requestId = (invoke.mock.calls.find(([c]) => c === 'preview_action_items')![1] as { requestId: string }).requestId;
    expect(button('Keep going in background')).toBeUndefined();
    modal().dispatchEvent(esc());
    await settle();
    expect(invoke).toHaveBeenCalledWith('cancel_extraction', { requestId });
    expect(modal().open).toBe(true);
    expect(get(toast)).toBeNull();
    expect(invoke.mock.calls.some(([c]) => c === 'start_ai_job')).toBe(false);
    preview.reject('cancelled');
    await settle();
    expect(host.querySelector('textarea')!.value).toBe('meeting notes');
  });

  it('the primary is the one button whose label follows the state; Stop shows only during a run', async () => {
    await open();
    const primary = () => host.querySelector<HTMLButtonElement>('dialog button.primary')!;
    expect(host.querySelectorAll('dialog button.primary')).toHaveLength(1);
    expect(primary().textContent?.trim()).toBe('Make note');
    expect(primary().disabled).toBe(true);
    expect(button('Cancel')).toBeUndefined();
    expect(button('Stop')).toBeUndefined();
    await typeSource('my notes');
    button('Existing note…')!.click();
    await settle();
    expect(primary().textContent?.trim()).toBe('Append');
    button('New note')!.click();
    await settle();
    primary().click();
    await settle();
    expect(primary().textContent?.trim()).toBe('Working…');
    expect(primary().getAttribute('aria-busy')).toBe('true');
    button('Stop')!.click();
    await settle();
    expect(invoke.mock.calls.some(([c]) => c === 'stop_ai_job')).toBe(true);
  });

  describe('Android: a finished run closes into its destination', () => {
    beforeEach(() => {
      isAndroid.set(true);
      window.addEventListener('popstate', handlePopState);
      history.replaceState(null, '', location.href); // a fresh page: no stack for init to unwind
      initPhoneNavHistory();
    });
    afterEach(async () => {
      if (app) { unmount(app); app = null; }
      flushSync();
      await vi.waitFor(() => expect(overlayFromHistoryState(history.state)).toBeNull());
      window.removeEventListener('popstate', handlePopState);
    });

    async function finishRun() {
      await typeSource('my notes');
      button('Make note')!.click();
      await settle();
      run.resolve({ uuid: CREATED.uuid, label: 'Notes/Inbox' });
      await settle();
    }

    it('closing_a_running_extract_never_cancels_or_asks: Android Back (routeOverlayPops)', async () => {
      selectedFolder.set('Notes');
      await open();
      await vi.waitFor(() => expect(overlayFromHistoryState(history.state)).toBeTruthy());
      await typeSource('my notes');
      button('Make note')!.click();
      await settle();
      history.back();
      await vi.waitFor(() => expect(host.querySelector('textarea')).toBeNull());
      await settle();
      expect(guard()).toBeUndefined();
      expect(invoke.mock.calls.filter(([c]) => c === 'cancel_extraction' || c === 'stop_ai_job')).toEqual([]);
      expect(get(toast)?.text).toBe('Still working. Find it under AI jobs.');
    });

    it('opened over a note, filed in another folder: the overlay entry becomes that list, depth unchanged', async () => {
      navigateToPane('note');
      selectedFolder.set('Notes');
      await open();
      await vi.waitFor(() => expect(overlayFromHistoryState(history.state)).toBeTruthy());
      const depth = depthFromHistoryState(history.state);
      const length = history.length;
      await finishRun();
      expect(host.querySelector('textarea')).toBeNull();
      expect(overlayFromHistoryState(history.state)).toBeNull();
      expect(history.state).toMatchObject({ pane: 'list', depth });
      expect(history.length).toBe(length);
      expect(get(selectedNote)?.uuid).toBe(CREATED.uuid);
      // That list is titled by the folder the run filed into (Task 4.2), so
      // the note opened above it names it in its Back.
      navigateToPane('note');
      expect(get(backLabel)).toBe('Inbox');
    });

    it('filed in the folder already shown: the overlay entry becomes the note, depth unchanged', async () => {
      selectedFolder.set('Notes/Inbox');
      await open();
      await vi.waitFor(() => expect(overlayFromHistoryState(history.state)).toBeTruthy());
      const depth = depthFromHistoryState(history.state);
      const length = history.length;
      await finishRun();
      expect(overlayFromHistoryState(history.state)).toBeNull();
      expect(history.state).toMatchObject({ pane: 'note', depth });
      expect(history.length).toBe(length);
      expect(get(selectedNote)?.uuid).toBe(CREATED.uuid);
    });

    it('opened over the list, filed in another folder: one Back to the list beneath, no dead entry', async () => {
      selectedFolder.set('Notes');
      await open();
      await vi.waitFor(() => expect(overlayFromHistoryState(history.state)).toBeTruthy());
      const depth = depthFromHistoryState(history.state);
      await finishRun();
      await vi.waitFor(() => expect(overlayFromHistoryState(history.state)).toBeNull());
      expect(history.state).toMatchObject({ pane: 'list', depth: depth - 1 });
      expect(get(selectedNote)?.uuid).toBe(CREATED.uuid);
    });
  });
});
