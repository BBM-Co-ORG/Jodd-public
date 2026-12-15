import { beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';

const invoke = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
let handler: ((e: { payload: unknown }) => void) | null = null;
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async (_n: string, h: (e: { payload: unknown }) => void) => {
    handler = h;
    return () => {
      handler = null;
    };
  }),
}));
const paintCreatedNote = vi.fn();
const openFinishedNote = vi.fn();
vi.mock('../openCreatedNote', () => ({
  paintCreatedNote: (...a: unknown[]) => paintCreatedNote(...a),
  openFinishedNote: (...a: unknown[]) => openFinishedNote(...a),
}));
const refreshSelection = vi.fn();
vi.mock('../selectionRefresh', () => ({ refreshSelection: (...a: unknown[]) => refreshSelection(...a) }));
const runPostExtractSuggestions = vi.fn();
const runPostAppendLinks = vi.fn();
vi.mock('../extract/postSuggestions', () => ({
  runPostExtractSuggestions: (...a: unknown[]) => runPostExtractSuggestions(...a),
  runPostAppendLinks: (...a: unknown[]) => runPostAppendLinks(...a),
}));

import {
  aiJobs,
  aiJobsBadge,
  applyJobEvent,
  claimJob,
  loadAiJobs,
  noticesOf,
  releaseJob,
  removeAiJob,
  resetAiJobsForTest,
  startAiJob,
  startAiJobsListener,
  waitForJob,
  type AiJob,
  type AiJobEvent,
} from './aiJobs';
import { selectedFolder, selectedNote } from './notes';
import { toast } from './toast';
import type { Note } from '../types';

const ACCT = 'gmail:a@example.com';
const job = (id: string, over: Partial<AiJob> = {}): AiJob => ({
  id,
  request_id: `req-${id}`,
  account_id: ACCT,
  kind: 'extract',
  state: 'queued',
  label: 'My source',
  result_uuid: null,
  result_label: null,
  result_json: null,
  message: null,
  created_at: 1,
  finished_at: null,
  has_user_text: false,
  suggest_links: false,
  progress: null,
  ...over,
});
const event = (id: string, state: AiJobEvent['state'], over: Partial<AiJobEvent> = {}): AiJobEvent => ({ id, accountId: ACCT, state, progress: null, removed: false, ...over });
const note = (uuid: string, title: string) => ({ uuid, account_id: ACCT, id: '', title, body_html: '', label: 'Notes/Inbox' }) as unknown as Note;
const flush = async () => {
  for (let i = 0; i < 30; i++) await Promise.resolve();
};
function deferred<T>() {
  let resolve!: (v: T) => void;
  const p = new Promise<T>((r) => (resolve = r));
  return { p, resolve };
}

let listed: AiJob[];

beforeEach(() => {
  invoke.mockReset();
  paintCreatedNote.mockReset();
  openFinishedNote.mockReset();
  refreshSelection.mockReset();
  runPostExtractSuggestions.mockReset();
  runPostAppendLinks.mockReset();
  resetAiJobsForTest();
  toast.set(null);
  selectedNote.set(null);
  selectedFolder.set('Notes');
  handler = null;
  listed = [];
  invoke.mockImplementation(async (cmd: string) => (cmd === 'list_ai_jobs' ? listed : undefined));
});

describe('the jobs store', () => {
  it('an_event_before_the_first_list_is_merged_not_duplicated', async () => {
    // The first list is in flight; an event for a job it will return lands
    // before it resolves, and the list's snapshot predates the event.
    const first = deferred<AiJob[]>();
    invoke.mockImplementationOnce(() => first.p).mockImplementation(async () => [job('j1', { state: 'running' })]);
    await startAiJobsListener();
    handler!({ payload: event('j1', 'running') });
    first.resolve([job('j1', { state: 'queued' })]);
    await flush();
    const rows = [...get(aiJobs).values()];
    expect(rows.map((r) => r.id)).toEqual(['j1']);
    expect(rows[0].state).toBe('running');
    expect(rows[0].label).toBe('My source');
  });

  it('an event for a job the store does not know reads the list again', async () => {
    await startAiJobsListener();
    await flush();
    listed = [job('j2', { state: 'running' })];
    handler!({ payload: event('j2', 'running') });
    await flush();
    expect(get(aiJobs).get('j2')?.label).toBe('My source');
  });

  it('a removed event deletes the row', async () => {
    listed = [job('j1', { state: 'failed' })];
    await loadAiJobs();
    applyJobEvent(event('j1', 'failed', { removed: true }));
    expect(get(aiJobs).has('j1')).toBe(false);
  });

  it('counts running and attention for the badge', async () => {
    listed = [job('a', { state: 'running' }), job('b', { state: 'queued' }), job('c', { state: 'failed' }), job('d', { state: 'needs_user' }), job('e', { state: 'done' }), job('f', { state: 'stopped' })];
    await loadAiJobs();
    expect(get(aiJobsBadge)).toEqual({ running: 2, attention: 2 });
  });

  it('starts a job with the form as JSON', async () => {
    invoke.mockResolvedValueOnce('new-id');
    const form = { accountId: ACCT, label: 'Notes', output: 'briefing', focus: '', uuids: [] } as const;
    const id = await startAiJob({ kind: 'extract', account_id: ACCT }, { ...form, uuids: ['u1'] }, 'label', { suggestLinks: true });
    expect(id).toBe('new-id');
    expect(invoke).toHaveBeenCalledWith('start_ai_job', { input: { kind: 'extract', account_id: ACCT }, formJson: '{"accountId":"gmail:a@example.com","label":"Notes","output":"briefing","focus":"","uuids":["u1"]}', label: 'label', suggestLinks: true });
  });

  it('removing drops the row at once and puts it back when refused', async () => {
    listed = [job('j1', { state: 'running' })];
    await loadAiJobs();
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === 'remove_ai_job') throw 'This job is running. Stop it before removing it.';
      return listed;
    });
    const p = removeAiJob('j1');
    expect(get(aiJobs).has('j1')).toBe(false);
    await expect(p).rejects.toBeTruthy();
    await flush();
    expect(get(aiJobs).has('j1')).toBe(true);
  });

  it('waitForJob resolves at the first ended state, as the list reads it', async () => {
    listed = [job('j1', { state: 'running' })];
    await loadAiJobs();
    const w = waitForJob('j1');
    listed = [job('j1', { state: 'failed', message: 'provider said no' })];
    applyJobEvent(event('j1', 'failed'));
    const row = await w;
    expect(row.state).toBe('failed');
    expect(row.message).toBe('provider said no');
  });
});

describe('an end that lands while a list is in flight', () => {
  it('A: the waiter gets the needs_user row with its message, not the stale snapshot', async () => {
    const d1 = deferred<AiJob[]>();
    invoke
      .mockImplementationOnce(() => d1.p)
      .mockImplementation(async () => [job('j1', { state: 'needs_user', message: 'consent', result_json: null })]);
    const w = waitForJob('j1');
    applyJobEvent(event('j1', 'queued'));
    applyJobEvent(event('j1', 'needs_user'));
    d1.resolve([job('j1', { state: 'queued' })]);
    const row = await w;
    expect(row.state).toBe('needs_user');
    expect(row.message).toBe('consent');
  });

  it('B: a done event in flight, on a snapshot that predates it, is painted and toasted exactly once', async () => {
    invoke.mockImplementation(async () => [job('j1', { state: 'running' }), job('j2', { state: 'running' })]);
    await loadAiJobs();
    const d1 = deferred<AiJob[]>();
    invoke.mockReset();
    invoke
      .mockImplementationOnce(() => d1.p)
      .mockImplementation(async () => [job('j1', { state: 'done', result_uuid: 'n1', result_label: 'Notes' }), job('j2', { state: 'failed' })]);
    paintCreatedNote.mockResolvedValue(note('n1', 'Tea'));
    applyJobEvent(event('j2', 'failed')); // starts a list
    applyJobEvent(event('j1', 'done')); // arrives while it is in flight
    d1.resolve([job('j1', { state: 'running' }), job('j2', { state: 'failed' })]);
    await flush();
    expect(paintCreatedNote).toHaveBeenCalledTimes(1);
    expect(get(toast)?.text).toBe('Note ready: Tea');
  });

  it('waitForJob does not resolve from the overlaid state of a job whose end no list has shown', async () => {
    listed = [job('j1', { state: 'running' })];
    await loadAiJobs();
    const d1 = deferred<AiJob[]>();
    invoke.mockReset();
    invoke.mockImplementationOnce(() => d1.p).mockImplementation(async () => [job('j1', { state: 'failed', message: 'real' })]);
    const inFlight = loadAiJobs();
    applyJobEvent(event('j1', 'failed'));
    const w = waitForJob('j1');
    d1.resolve([job('j1', { state: 'running' })]);
    await inFlight;
    expect((await w).message).toBe('real');
  });

  it('a failed list read leaves the waiter pending and does not throw', async () => {
    listed = [job('j1', { state: 'running' })];
    await loadAiJobs();
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    invoke.mockReset();
    // The waiter's own read (R24) and the event's both fail.
    invoke.mockRejectedValueOnce('offline').mockRejectedValueOnce('offline').mockImplementation(async () => [job('j1', { state: 'failed', message: 'later' })]);
    const w = waitForJob('j1');
    applyJobEvent(event('j1', 'failed'));
    await flush();
    expect(warn).toHaveBeenCalled();
    let settled = false;
    void w.then(() => (settled = true));
    await flush();
    expect(settled).toBe(false);
    applyJobEvent(event('j1', 'failed')); // the next nudge re-lists
    expect((await w).message).toBe('later');
    warn.mockRestore();
  });
});

describe('a finished job', () => {
  async function finish(over: Partial<AiJob> = {}) {
    listed = [job('j1', { state: 'running', ...over })];
    await loadAiJobs();
    listed = [job('j1', { state: 'done', result_uuid: 'n1', result_label: 'Notes/Inbox', ...over })];
    applyJobEvent(event('j1', 'done'));
    await flush();
  }

  it('done_while_unclaimed_toasts_note_ready_with_open', async () => {
    paintCreatedNote.mockResolvedValue(note('n1', 'Lesson on tea'));
    await finish();
    const t = get(toast)!;
    expect(t.text).toBe('Note ready: Lesson on tea');
    expect(t.action?.label).toBe('Open');
    openFinishedNote.mockResolvedValue(note('n1', 'Lesson on tea'));
    t.action!.run();
    await flush();
    expect(openFinishedNote).toHaveBeenCalledWith(ACCT, { uuid: 'n1', label: 'Notes/Inbox', copies: [] });
    // Unticked (R22, spec §6.7): only inside the job's own run, so only while
    // enrichment is on and its reservation is still open.
    expect(runPostExtractSuggestions).toHaveBeenCalledWith(ACCT, expect.objectContaining({ uuid: 'n1' }), 'req-j1', expect.objectContaining({ linkTicked: false, ownRequest: false }));
  });

  it('a done job tells the system only while Jodd is not in front, and never with its title', async () => {
    const doc = { visibilityState: 'visible' };
    vi.stubGlobal('document', doc);
    try {
      paintCreatedNote.mockResolvedValue(note('n1', 'Lesson on tea'));
      await finish();
      expect(invoke).not.toHaveBeenCalledWith('ai_jobs_notify_ready');
      resetAiJobsForTest();
      doc.visibilityState = 'hidden';
      await finish();
      expect(invoke).toHaveBeenCalledWith('ai_jobs_notify_ready');
      expect(invoke.mock.calls.filter((c) => c[0] === 'ai_jobs_notify_ready')).toHaveLength(1);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('a done job the dialog holds still tells the system when Jodd is not in front', async () => {
    vi.stubGlobal('document', { visibilityState: 'hidden' });
    try {
      claimJob('j1');
      await finish();
      expect(invoke).toHaveBeenCalledWith('ai_jobs_notify_ready');
      releaseJob('j1', { shown: true });
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('falls back to the job label when the cache did not list the note', async () => {
    paintCreatedNote.mockResolvedValue(undefined);
    await finish();
    expect(get(toast)!.text).toBe('Note ready: My source');
  });

  it('done_while_claimed_does_not_toast', async () => {
    claimJob('j1');
    await finish();
    expect(get(toast)).toBeNull();
    expect(paintCreatedNote).not.toHaveBeenCalled();
    releaseJob('j1');
  });

  it('done_repaints_the_jobs_account_not_the_current_one', async () => {
    paintCreatedNote.mockResolvedValue(note('n1', 'T'));
    const folder = get(selectedFolder);
    const sel = note('other', 'Open note');
    selectedNote.set(sel);
    await finish({ account_id: 'microsoft:b@example.com' });
    expect(paintCreatedNote).toHaveBeenCalledWith('microsoft:b@example.com', { uuid: 'n1', label: 'Notes/Inbox', copies: [] });
    expect(get(selectedFolder)).toBe(folder);
    expect(get(selectedNote)).toBe(sel);
    expect(openFinishedNote).not.toHaveBeenCalled();
  });

  it('an_append_into_the_open_note_refreshes_the_selection', async () => {
    selectedNote.set(note('n1', 'Old'));
    const reread = note('n1', 'Old, with more');
    paintCreatedNote.mockResolvedValue(reread);
    await finish({ kind: 'append_extract' });
    expect(refreshSelection).toHaveBeenCalledWith(reread);
  });

  it('an append into a note that is not open leaves the selection alone', async () => {
    selectedNote.set(note('other', 'Other'));
    paintCreatedNote.mockResolvedValue(note('n1', 'T'));
    await finish({ kind: 'append_extract' });
    expect(refreshSelection).not.toHaveBeenCalled();
  });

  it('Open passes the jobs own link tick, and runs nothing when no note opened', async () => {
    paintCreatedNote.mockResolvedValue(note('n1', 'T'));
    await finish({ suggest_links: true });
    openFinishedNote.mockResolvedValue(note('n1', 'T'));
    get(toast)!.action!.run();
    await flush();
    // Ticked: a request of its own (R22, spec §6.7).
    expect(runPostExtractSuggestions).toHaveBeenCalledWith(ACCT, expect.anything(), null, expect.objectContaining({ linkTicked: true, ownRequest: true }));

    runPostExtractSuggestions.mockReset();
    toast.set(null);
    resetAiJobsForTest();
    await finish();
    openFinishedNote.mockResolvedValue(undefined);
    get(toast)!.action!.run();
    await flush();
    expect(openFinishedNote).toHaveBeenCalled();
    expect(runPostExtractSuggestions).not.toHaveBeenCalled();
  });

  it('Open uses the note\'s current uuid, not the one the toast was made with (gotcha #16)', async () => {
    paintCreatedNote.mockResolvedValue(note('n1', 'T'));
    await finish();
    // The backend gave the note its real identity after the toast was made.
    listed = [job('j1', { state: 'done', result_uuid: '<real@exchange>', result_label: 'Notes/Inbox' })];
    openFinishedNote.mockResolvedValue(note('<real@exchange>', 'T'));
    get(toast)!.action!.run();
    await flush();
    expect(openFinishedNote).toHaveBeenCalledWith(ACCT, expect.objectContaining({ uuid: '<real@exchange>' }));
  });

  it('an ingest\'s saved source copies are repainted with the note', async () => {
    paintCreatedNote.mockResolvedValue(note('n1', 'T'));
    await finish({ kind: 'ingest', result_json: JSON.stringify({ copies: [{ uuid: 's1', label: 'Notes/__Sources__' }] }) });
    expect(paintCreatedNote).toHaveBeenCalledWith(ACCT, { uuid: 'n1', label: 'Notes/Inbox', copies: [{ updated_label: 'Notes/__Sources__' }] });
  });

  it('a note saved without AI runs no suggestions on Open (R23)', async () => {
    paintCreatedNote.mockResolvedValue(note('n1', 'T'));
    await finish({ suggest_links: true, result_json: '{"savedWithoutAi":true}' });
    openFinishedNote.mockResolvedValue(note('n1', 'T'));
    get(toast)!.action!.run();
    await flush();
    expect(openFinishedNote).toHaveBeenCalled();
    expect(runPostExtractSuggestions).not.toHaveBeenCalled();
    expect(runPostAppendLinks).not.toHaveBeenCalled();
  });

  it('a done row the first list returns is not announced', async () => {
    listed = [job('old', { state: 'done', result_uuid: 'n1', result_label: 'Notes' })];
    await loadAiJobs();
    await flush();
    expect(get(toast)).toBeNull();
    expect(paintCreatedNote).not.toHaveBeenCalled();
  });
});

describe('waiting and claiming', () => {
  it('waitForJob reads the list itself, so an earlier failed read cannot leave it hanging (R24)', async () => {
    listed = [job('j1', { state: 'running' })];
    await loadAiJobs();
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    invoke.mockReset();
    invoke.mockRejectedValueOnce('offline').mockImplementation(async () => [job('j1', { state: 'failed', message: 'later' })]);
    applyJobEvent(event('j1', 'failed')); // its read fails
    await flush();
    expect(warn).toHaveBeenCalled();
    // No further event: the waiter's own read settles it.
    expect((await waitForJob('j1')).message).toBe('later');
    warn.mockRestore();
  });

  it('a waiter that joins a read in flight that then fails still gets a read of its own', async () => {
    listed = [job('j1', { state: 'running' })];
    await loadAiJobs();
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const d = deferred<AiJob[]>();
    invoke.mockReset();
    invoke.mockImplementationOnce(() => d.p.then(() => Promise.reject('offline'))).mockImplementation(async () => [job('j1', { state: 'done', result_uuid: 'n1', result_label: 'Notes' })]);
    applyJobEvent(event('j1', 'done')); // starts a read
    const w = waitForJob('j1'); // joins it
    d.resolve([]);
    expect((await w).state).toBe('done');
    warn.mockRestore();
  });

  it('a job that finished while claimed is announced once when the dialog lets go of it', async () => {
    paintCreatedNote.mockResolvedValue(note('n1', 'Tea'));
    claimJob('j1');
    listed = [job('j1', { state: 'running' })];
    await loadAiJobs();
    listed = [job('j1', { state: 'done', result_uuid: 'n1', result_label: 'Notes' })];
    applyJobEvent(event('j1', 'done'));
    await flush();
    expect(get(toast)).toBeNull();
    expect(releaseJob('j1')).toBe(true);
    await flush();
    expect(get(toast)?.text).toBe('Note ready: Tea');
    expect(paintCreatedNote).toHaveBeenCalledTimes(1);
    expect(releaseJob('j1')).toBe(false);
    await flush();
    expect(paintCreatedNote).toHaveBeenCalledTimes(1);
  });

  it('a job the dialog showed itself is never announced', async () => {
    claimJob('j1');
    listed = [job('j1', { state: 'running' })];
    await loadAiJobs();
    listed = [job('j1', { state: 'done', result_uuid: 'n1', result_label: 'Notes' })];
    applyJobEvent(event('j1', 'done'));
    await flush();
    expect(releaseJob('j1', { shown: true })).toBe(false);
    await flush();
    expect(get(toast)).toBeNull();
    expect(paintCreatedNote).not.toHaveBeenCalled();
  });

  it('releasing a job that is still running announces nothing now and its end later', async () => {
    paintCreatedNote.mockResolvedValue(note('n1', 'Tea'));
    claimJob('j1');
    listed = [job('j1', { state: 'running' })];
    await loadAiJobs();
    expect(releaseJob('j1')).toBe(false);
    listed = [job('j1', { state: 'done', result_uuid: 'n1', result_label: 'Notes' })];
    applyJobEvent(event('j1', 'done'));
    await flush();
    expect(get(toast)?.text).toBe('Note ready: Tea');
  });
});

// Ruling R25: an ingest job records the per-link notices its command returned.
describe('noticesOf', () => {
  const notice = { url: 'https://example.com/a', outcome: 'unchanged', saved_on: '2026-11-19', updated_label: null };
  it('reads an ingest job\'s notices', () => {
    const row = job('j1', { kind: 'ingest', result_json: JSON.stringify({ copies: [], notices: [notice] }) });
    expect(noticesOf(row)).toEqual([notice]);
  });
  it('is empty for another kind, an older row, or a broken one', () => {
    expect(noticesOf(job('j1', { kind: 'extract', result_json: JSON.stringify({ notices: [notice] }) }))).toEqual([]);
    expect(noticesOf(job('j1', { kind: 'ingest', result_json: JSON.stringify({ copies: [] }) }))).toEqual([]);
    expect(noticesOf(job('j1', { kind: 'ingest', result_json: '{' }))).toEqual([]);
    expect(noticesOf(job('j1', { kind: 'ingest', result_json: JSON.stringify({ notices: [{ url: 1 }] }) }))).toEqual([]);
  });
});
