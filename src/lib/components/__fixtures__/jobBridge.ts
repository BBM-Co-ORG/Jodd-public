// Test-only stand-in for the background AI jobs backend (spec 2026-12-14 §6),
// so a dialog test can keep mocking the command it always mocked.
//
// The dialogs no longer call `extract_note`, `ingest_sources`, … themselves:
// they call `start_ai_job`, and the runner calls the same command body. This
// bridge does what the runner does, against the test's own `invoke` mock:
//   - `start_ai_job` is recorded, then the input's command is called with the
//     arguments the dialog used to send (camelCase, plus a `requestId` and,
//     for ingest and Studio, an `onProgress` Channel built from the test's
//     own Channel class), so assertions on those calls keep working;
//   - its result or error settles the job as `jobs::runner::settle_error`
//     does, and the store hears it through `applyJobEvent`;
//   - `list_ai_jobs`, `stop_ai_job` (which cancels the run as the backend
//     does), `retry_ai_job`, `remove_ai_job` and `get_ai_job_form` answer
//     from the bridge's rows.
// The bridge camelCases the input's keys for the old command, so it would
// hide a wire mismatch: `__fixtures__/jobInputs.json` pins the real one.
//
// Wire it in the test's module mock:
//   vi.mock('@tauri-apps/api/core', () => ({
//     invoke: (cmd: string, args?: unknown) => bridgeJobs(invoke, cmd, args), …
import { Channel } from '@tauri-apps/api/core';
import { applyJobEvent, type AiJob, type AiJobKind, type AiJobProgress, type AiJobState } from '../../stores/aiJobs';
import { isConsentRefusal } from '../../aiConsent';

type Inner = (cmd: string, args?: unknown) => unknown;

const COMMAND: Record<AiJobKind, string> = {
  extract: 'extract_note',
  workflow: 'run_llm_workflow',
  append_extract: 'append_extract_note',
  append_workflow: 'append_llm_workflow_note',
  ingest: 'ingest_sources',
  studio: 'generate_studio_note',
};
const LOW_CONFIDENCE = 'LOW_CONFIDENCE_PREVIEW:';
const SETTINGS_CHANGED = 'Stopped because AI or account settings changed';

const rows = new Map<string, AiJob>();
const forms = new Map<string, string>();
const inputs = new Map<string, { kind: AiJobKind } & Record<string, unknown>>();
const stopRequested = new Set<string>();
let seq = 0;

/** The jobs the bridge has started, in order. */
export function bridgedJobs(): AiJob[] {
  return [...rows.values()];
}

export function resetJobBridge(): void {
  seq = 0;
  rows.clear();
  forms.clear();
  inputs.clear();
  stopRequested.clear();
}

function emit(row: AiJob): void {
  applyJobEvent({ id: row.id, accountId: row.account_id, state: row.state, progress: row.progress, removed: false });
}

function settle(id: string, state: AiJobState, over: Partial<AiJob> = {}): void {
  const row = rows.get(id);
  if (!row || (row.state !== 'running' && row.state !== 'queued')) return;
  Object.assign(row, { state, progress: null, finished_at: Date.now() }, over);
  emit(row);
}

const camel = (k: string) => k.replace(/_([a-z])/g, (_, c: string) => c.toUpperCase());

function start(inner: Inner, args: { input: { kind: AiJobKind } & Record<string, unknown>; formJson: string; label: string; suggestLinks: boolean }): Promise<string> {
  void inner('start_ai_job', args);
  const { kind, ...rest } = args.input;
  const id = `job-${++seq}`;
  const row: AiJob = {
    id,
    request_id: `req-${id}`,
    account_id: String(rest.account_id),
    kind,
    state: 'running',
    label: args.label,
    result_uuid: null,
    result_label: null,
    result_json: null,
    message: null,
    created_at: Date.now(),
    finished_at: null,
    has_user_text: false,
    suggest_links: args.suggestLinks,
    progress: null,
  };
  rows.set(id, row);
  forms.set(id, args.formJson);
  inputs.set(id, args.input);
  emit(row);
  launch(inner, row);
  return Promise.resolve(id);
}

// Run the job's command once, as the runner does, and settle it.
function launch(inner: Inner, row: AiJob): void {
  const id = row.id;
  const { kind, ...rest } = inputs.get(id)!;
  const call: Record<string, unknown> = {};
  // `without_ai` lives in the job, not in the old command's arguments.
  for (const [k, v] of Object.entries(rest)) if (v !== undefined && k !== 'without_ai') call[camel(k)] = v;
  call.requestId = row.request_id;
  if (kind === 'ingest' || kind === 'studio') {
    const channel = new Channel<unknown>();
    channel.onmessage = (p: unknown) => {
      if (row.state !== 'running') return;
      row.progress = { kind, progress: p } as AiJobProgress;
      emit(row);
    };
    call.onProgress = channel;
  }
  Promise.resolve()
    .then(() => inner(COMMAND[kind], call))
    .then(
      (res) => {
        if (kind === 'append_extract' || kind === 'append_workflow') {
          settle(id, 'done', { result_uuid: String(res), result_label: 'Notes' });
          return;
        }
        const made = res as { uuid: string; label: string; copies?: { url?: string; updated_label?: string | null }[] };
        const copies = (made.copies ?? []).filter((c) => c.updated_label).map((c) => ({ uuid: c.url ?? '', label: c.updated_label }));
        // As `ingest_to_note` records it: the folders (R17), the notices
        // (R25) and, for "Save the text without AI", that no AI wrote it (R26).
        const withoutAi = rest.without_ai === true;
        const result = { copies, notices: made.copies ?? [], ...(withoutAi ? { savedWithoutAi: true } : {}) };
        settle(id, 'done', { result_uuid: made.uuid, result_label: made.label, result_json: kind === 'ingest' ? JSON.stringify(result) : null });
      },
      (e) => {
        const msg = String(e);
        if (msg === 'cancelled' || msg.endsWith(': cancelled')) {
          if (stopRequested.has(id)) settle(id, 'stopped', { message: 'Stopped' });
          else settle(id, 'failed', { message: SETTINGS_CHANGED });
        } else if (msg.includes(LOW_CONFIDENCE)) {
          settle(id, 'needs_user', { message: 'Check this before saving', result_json: msg.slice(msg.indexOf(LOW_CONFIDENCE) + LOW_CONFIDENCE.length) });
        } else if (isConsentRefusal(msg)) {
          settle(id, 'needs_user', { message: msg });
        } else {
          settle(id, 'failed', { message: msg });
        }
      },
    );
}

export function bridgeJobs(inner: Inner, cmd: string, args?: unknown): unknown {
  const a = (args ?? {}) as Record<string, unknown>;
  switch (cmd) {
    case 'start_ai_job':
      return start(inner, a as Parameters<typeof start>[1]);
    case 'list_ai_jobs':
      return Promise.resolve([...rows.values()].map((r) => ({ ...r })));
    case 'get_ai_job_form':
      return Promise.resolve(forms.get(String(a.id)) ?? null);
    case 'retry_ai_job': {
      void inner('retry_ai_job', args);
      const row = rows.get(String(a.id));
      if (!row || row.state === 'running' || row.state === 'queued') return Promise.reject('This job is still running.');
      stopRequested.delete(row.id);
      Object.assign(row, { state: 'running', request_id: `req-${row.id}-${++seq}`, message: null, result_json: null, finished_at: null });
      emit(row);
      launch(inner, row);
      return Promise.resolve();
    }
    case 'remove_ai_job': {
      void inner('remove_ai_job', args);
      const row = rows.get(String(a.id));
      if (row && (row.state === 'running' || row.state === 'queued')) return Promise.reject('This job is still running.');
      if (row) {
        rows.delete(row.id);
        applyJobEvent({ id: row.id, accountId: row.account_id, state: row.state, progress: null, removed: true });
      }
      return Promise.resolve();
    }
    case 'stop_ai_job': {
      void inner('stop_ai_job', args);
      const row = rows.get(String(a.id));
      if (row && row.state === 'running') {
        stopRequested.add(row.id);
        return Promise.resolve(inner('cancel_extraction', { requestId: row.request_id })).then(() => undefined);
      }
      return Promise.resolve();
    }
    case 'confirm_extract_preview': {
      const out = inner(cmd, args);
      const jobId = a.jobId as string | undefined;
      const row = jobId ? rows.get(jobId) : undefined;
      return Promise.resolve(out).then((saved) => {
        if (row && row.state === 'needs_user') {
          const made = saved as { uuid: string; label: string };
          Object.assign(row, { state: 'done', result_uuid: made.uuid, result_label: made.label, result_json: null });
          emit(row);
        }
        return saved;
      });
    }
    default:
      return inner(cmd, args);
  }
}
