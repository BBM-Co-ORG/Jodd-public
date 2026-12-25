// @vitest-environment jsdom
//
// The Make note dialog's `start_ai_job` input, kind by kind, against the
// shared fixture `__fixtures__/jobInputs.json`, which the Rust test
// `jobs::wire_tests::the_dialogs_job_inputs_deserialize` reads too. The job
// bridge camelCases keys for the old commands, so the other dialog tests
// would pass with a key the backend never reads: this pins the real wire.
// (Studio's entry is checked in StudioModal.test.ts.)
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import './__fixtures__/dialogStub';
import { mount, unmount, flushSync, tick } from 'svelte';
import { currentAccount, selectedFolder, notes, selectedNote, folderSuggestions } from '../stores/notes';
import type { IngestAnalysis, Note } from '../types';
import { ANALYZE_DEBOUNCE_MS, AI_FAILED_LEAD } from '../ingestSources';
import wire from './__fixtures__/jobInputs.json';

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, args?: unknown) => bridgeJobs(invoke, cmd, args),
  Channel: class {
    onmessage: (m: unknown) => void = () => {};
  },
}));

import { bridgeJobs, resetJobBridge } from './__fixtures__/jobBridge';
import { resetAiJobsForTest, type ExtractJobForm } from '../stores/aiJobs';
import LessonExtractModal from './LessonExtractModal.svelte';

const ACCT = 'gmail:a@b.com';
const URL = 'https://youtu.be/jXtnhyro-QE';
const TARGET = { uuid: 'target-uuid', id: 'm1', account_id: ACCT, title: 'Target', body_html: '<div>Target</div>', date: '2026-12-01T00:00:00Z', label: 'Notes' } as Note;

async function settle() {
  for (let i = 0; i < 12; i++) {
    await tick();
    await Promise.resolve();
  }
  flushSync();
}

describe('the Make note dialog sends the JobInput the backend reads', () => {
  let host: HTMLElement;
  let app: Record<string, unknown>;
  let analysis: IngestAnalysis;

  beforeEach(async () => {
    vi.useFakeTimers();
    resetJobBridge();
    resetAiJobsForTest();
    analysis = { sources: [], mostly_urls: false, context_text: '', context_chars: 0, stt_host: null, stt_insecure: false };
    invoke.mockReset();
    invoke.mockImplementation((cmd: string) => {
      switch (cmd) {
        case 'analyze_ingest_sources': return Promise.resolve(analysis);
        case 'check_duplicate_citations': return Promise.resolve([]);
        case 'get_link_settings': return Promise.resolve({ auto_follow: [], auto_follow_max: 3, auto_follow_min_score: 40 });
        case 'pasted_link_candidates': return Promise.resolve({ url: '', title: null, candidates: [], not_shown: 0, skipped: [] });
        default: return new Promise(() => {}); // the runs never finish here
      }
    });
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    currentAccount.set(ACCT);
    selectedFolder.set('Notes');
    notes.set([TARGET]);
    selectedNote.set(null);
    folderSuggestions.set({});
    host = document.createElement('div');
    document.body.appendChild(host);
    app = mount(LessonExtractModal, { target: host, props: { open: true } }) as Record<string, unknown>;
    await settle();
  });

  afterEach(() => {
    unmount(app);
    host.remove();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  async function sent(form: Partial<ExtractJobForm>) {
    const refill = (app as { refillExtract: (f: ExtractJobForm) => Promise<void> }).refillExtract;
    await refill({
      sourceText: 'my notes', title: '', workflow: 'extract', destination: { accountId: ACCT },
      selectedUrls: [], linkTicked: false, sourceMode: 'paste', ...form,
    });
    await vi.advanceTimersByTimeAsync(ANALYZE_DEBOUNCE_MS);
    await settle();
    host.querySelector<HTMLButtonElement>('button.primary')!.click();
    await settle();
    const call = invoke.mock.calls.find(([c]) => c === 'start_ai_job');
    expect(call, 'start_ai_job').toBeDefined();
    return (call![1] as { input: unknown }).input;
  }

  it('extract', async () => {
    expect(await sent({ title: 'My title' })).toEqual(wire.extract);
  });

  it('workflow', async () => {
    expect(await sent({ workflow: 'summarize' })).toEqual(wire.workflow);
  });

  it('append_extract', async () => {
    expect(await sent({ destination: { accountId: ACCT, targetUuid: TARGET.uuid } })).toEqual(wire.append_extract);
  });

  it('append_workflow', async () => {
    expect(await sent({ workflow: 'summarize', destination: { accountId: ACCT, targetUuid: TARGET.uuid } })).toEqual(wire.append_workflow);
  });

  it('ingest', async () => {
    analysis = {
      sources: [{ url: URL, kind: 'youtube', supported: true, reason: null, duplicate_owner: null, may_transcribe: false, comments_closed: false }],
      mostly_urls: true, context_text: 'my reason', context_chars: 9, stt_host: null, stt_insecure: false,
    };
    expect(await sent({ sourceText: URL, selectedUrls: [URL] })).toEqual(wire.ingest);
  });

  it('ingest, saved without AI', async () => {
    analysis = {
      sources: [{ url: URL, kind: 'youtube', supported: true, reason: null, duplicate_owner: null, may_transcribe: false, comments_closed: false }],
      mostly_urls: true, context_text: 'my reason', context_chars: 9, stt_host: null, stt_insecure: false,
    };
    const base = invoke.getMockImplementation()!;
    let ingests = 0;
    invoke.mockImplementation((cmd: string, args: unknown) =>
      cmd === 'ingest_sources' && ingests++ === 0 ? Promise.reject(`${AI_FAILED_LEAD}\nAI error: x`) : base(cmd, args));
    await sent({ sourceText: URL, selectedUrls: [URL] });
    await settle();
    [...host.querySelectorAll('button')].find((b) => b.textContent === 'Save the text without AI')!.click();
    await settle();
    const starts = invoke.mock.calls.filter(([c]) => c === 'start_ai_job');
    expect((starts.at(-1)![1] as { input: unknown }).input).toEqual(wire.ingest_without_ai);
  });
});
