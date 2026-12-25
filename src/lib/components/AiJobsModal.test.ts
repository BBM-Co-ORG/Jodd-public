// @vitest-environment jsdom
//
// The AI jobs page (spec 2026-12-14 §5.2, §5.4): one row per job, the text
// and buttons its state calls for, and the ✦ badge that says something is
// running or waiting.
import './__fixtures__/dialogStub';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { mount, unmount, flushSync, tick } from 'svelte';
import { readFileSync } from 'node:fs';
import { get } from 'svelte/store';

const invoke = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));
const openFinishedNote = vi.fn();
vi.mock('../openCreatedNote', () => ({
  paintCreatedNote: vi.fn(async () => undefined),
  openFinishedNote: (...a: unknown[]) => openFinishedNote(...a),
  showAccountAt: vi.fn(),
}));
vi.mock('../extract/postSuggestions', () => ({
  runPostExtractSuggestions: vi.fn(),
  runPostAppendLinks: vi.fn(),
}));

import AiJobsModal from './AiJobsModal.svelte';
import AiJobsBadge from './AiJobsBadge.svelte';
import { aiJobsOpen, loadAiJobs, resetAiJobsForTest, type AiJob } from '../stores/aiJobs';
import { extractPrefill } from '../capture';
import { studioRequest } from '../studio';
import { extractModalOpen } from '../stores/ui';
import { toast } from '../stores/toast';

const ACCT = 'gmail:a@example.com';
const job = (id: string, over: Partial<AiJob> = {}): AiJob => ({
  id,
  request_id: `req-${id}`,
  account_id: ACCT,
  kind: 'extract',
  state: 'queued',
  label: `Job ${id}`,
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

let listed: AiJob[] = [];
let forms: Record<string, unknown> = {};
let host: ReturnType<typeof mount> | null = null;
const flush = async () => {
  for (let i = 0; i < 12; i++) await tick();
  flushSync();
};

async function open(rows: AiJob[]): Promise<HTMLElement> {
  listed = rows;
  const target = document.createElement('div');
  document.body.appendChild(target);
  host = mount(AiJobsModal, { target, props: { onClose: () => aiJobsOpen.set(false) } });
  await flush();
  return target;
}
const rowOf = (t: HTMLElement, id: string) => t.querySelector<HTMLElement>(`[data-job="${id}"]`)!;
const buttons = (row: HTMLElement) => [...row.querySelectorAll('button')].map((b) => b.textContent!.trim());
const press = async (row: HTMLElement, text: string) => {
  [...row.querySelectorAll('button')].find((b) => b.textContent!.trim() === text)!.click();
  await flush();
};

beforeEach(() => {
  if (host) unmount(host);
  host = null;
  document.body.innerHTML = '';
  resetAiJobsForTest();
  invoke.mockReset();
  openFinishedNote.mockReset();
  openFinishedNote.mockResolvedValue({ uuid: 'n1' });
  extractPrefill.set(null);
  studioRequest.set(null);
  extractModalOpen.set(false);
  aiJobsOpen.set(true);
  forms = {};
  invoke.mockImplementation(async (cmd: string, args?: { id?: string }) => {
    if (cmd === 'list_ai_jobs') return listed.map((j) => ({ ...j }));
    if (cmd === 'get_ai_job_form') return forms[String(args?.id)] ?? null;
    return undefined;
  });
});

describe('AiJobsModal rows', () => {
  it('is a page titled AI jobs, and an empty list says so', async () => {
    const t = await open([]);
    expect(t.querySelector('h2')!.textContent).toBe('AI jobs');
    expect(t.textContent).toContain('No AI jobs');
  });

  it('running: the label and its progress, with Stop', async () => {
    const t = await open([
      job('a', { state: 'running', kind: 'ingest', label: '3 links', progress: { kind: 'ingest', progress: { stage: 'summarizing', index: 2, total: 3 } } }),
    ]);
    const row = rowOf(t, 'a');
    expect(row.textContent).toContain('3 links');
    expect(row.textContent).toContain('Summarizing 2 of 3');
    expect(buttons(row)).toEqual(['Stop']);
  });

  it('running with no progress yet still has Stop', async () => {
    const t = await open([job('a', { state: 'running' })]);
    expect(buttons(rowOf(t, 'a'))).toEqual(['Stop']);
  });

  it('queued: Waiting, with Remove', async () => {
    const t = await open([job('a', { state: 'queued' })]);
    expect(rowOf(t, 'a').textContent).toContain('Waiting');
    expect(buttons(rowOf(t, 'a'))).toEqual(['Remove']);
  });

  it('done: a relative time, with Open', async () => {
    const t = await open([job('a', { state: 'done', result_uuid: 'n1', result_label: 'Notes/Inbox', finished_at: Date.now() - 2 * 60_000 })]);
    expect(rowOf(t, 'a').textContent).toContain('2 minutes ago');
    expect(buttons(rowOf(t, 'a'))).toEqual(['Open']);
  });

  it('failed: the diagnosis is shown verbatim, even when it reads like an offline error', async () => {
    const t = await open([
      job('a', { state: 'failed', message: 'request timed out' }),
      job('b', { state: 'failed', message: 'quota exceeded for this key' }),
    ]);
    expect(rowOf(t, 'a').textContent).toContain("Couldn't make the note.");
    expect(rowOf(t, 'a').textContent).toContain('request timed out');
    expect(rowOf(t, 'b').textContent).toContain('quota exceeded for this key');
    expect(rowOf(t, 'a').textContent).not.toContain('Jodd can');
  });

  it('settings changed: its own bare line, Try again and Remove only', async () => {
    const t = await open([job('a', { state: 'failed', message: 'Stopped because AI or account settings changed', has_user_text: true })]);
    const row = rowOf(t, 'a');
    expect(row.querySelector('.job-line')!.textContent).toBe('Stopped because AI or account settings changed');
    expect(row.textContent).not.toContain("Couldn't");
    expect(buttons(row)).toEqual(['Try again', 'Remove']);
  });

  it('needs_user: Open and Remove, plus Try again unless it holds a preview', async () => {
    const t = await open([
      job('a', { state: 'needs_user', message: 'x' }),
      job('b', { state: 'needs_user', message: 'Check this before saving', result_json: '{}' }),
    ]);
    expect(buttons(rowOf(t, 'a'))).toEqual(['Open', 'Try again', 'Remove']);
    expect(buttons(rowOf(t, 'b'))).toEqual(['Open', 'Remove']);
  });

  it('needs_user: the message the job holds, or the low-confidence line, with Open', async () => {
    const t = await open([
      job('a', { state: 'needs_user', message: 'Open this page again to read it' }),
      job('b', { state: 'needs_user', message: 'Check this before saving', result_json: '{"title":"T"}' }),
    ]);
    expect(rowOf(t, 'a').textContent).toContain('Open this page again to read it');
    expect(rowOf(t, 'b').textContent).toContain('Check this before saving');
    expect(buttons(rowOf(t, 'a'))).toContain('Open');
    expect(buttons(rowOf(t, 'b'))).toContain('Open');
  });

  it('stopped: Stopped, with Try again and Remove', async () => {
    const t = await open([job('a', { state: 'stopped' })]);
    expect(rowOf(t, 'a').textContent).toContain('Stopped');
    expect(buttons(rowOf(t, 'a'))).toEqual(['Try again', 'Remove']);
  });

  it('failed: plain copy then the diagnosis; Save the text without AI only when the job holds the text', async () => {
    const t = await open([
      job('a', { state: 'failed', message: 'The provider returned an empty answer.', has_user_text: true }),
      job('b', { state: 'failed', message: 'The provider returned an empty answer.', has_user_text: false }),
    ]);
    expect(rowOf(t, 'a').textContent).toContain("Couldn't make the note. The provider returned an empty answer.");
    expect(buttons(rowOf(t, 'a'))).toEqual(['Try again', 'Save the text without AI', 'Remove']);
    expect(buttons(rowOf(t, 'b'))).toEqual(['Try again', 'Remove']);
  });

  it('interrupted: Jodd closed before this finished, with Try again and Remove', async () => {
    const t = await open([job('a', { state: 'interrupted' })]);
    expect(rowOf(t, 'a').textContent).toContain('Jodd closed before this finished');
    expect(buttons(rowOf(t, 'a'))).toEqual(['Try again', 'Remove']);
  });

  it('loads the list when it opens', async () => {
    await open([job('a')]);
    expect(invoke).toHaveBeenCalledWith('list_ai_jobs');
  });
});

describe('AiJobsModal actions', () => {
  it('Stop, Try again call the store commands', async () => {
    const t = await open([job('a', { state: 'running' }), job('b', { state: 'stopped' })]);
    await press(rowOf(t, 'a'), 'Stop');
    expect(invoke).toHaveBeenCalledWith('stop_ai_job', { id: 'a' });
    await press(rowOf(t, 'b'), 'Try again');
    expect(invoke).toHaveBeenCalledWith('retry_ai_job', { id: 'b' });
  });

  it('remove_asks_first_when_the_input_is_the_users_text', async () => {
    const t = await open([job('a', { state: 'failed', has_user_text: true })]);
    await press(rowOf(t, 'a'), 'Remove');
    expect(document.body.textContent).toContain('Remove this job and the text it holds?');
    expect(invoke).not.toHaveBeenCalledWith('remove_ai_job', expect.anything());
    const confirm = [...document.querySelectorAll('button')].find((b) => b.textContent!.trim() === 'Remove' && b.closest('dialog') !== t.querySelector('dialog'))!;
    confirm.click();
    await flush();
    expect(invoke).toHaveBeenCalledWith('remove_ai_job', { id: 'a' });
  });

  it('removes at once when the input is not the user’s text', async () => {
    const t = await open([job('a', { state: 'queued', has_user_text: false })]);
    await press(rowOf(t, 'a'), 'Remove');
    expect(document.body.textContent).not.toContain('Remove this job and the text it holds?');
    expect(invoke).toHaveBeenCalledWith('remove_ai_job', { id: 'a' });
    expect(t.querySelector('[data-job="a"]')).toBeNull();
  });

  it('Open on a done job opens its note and closes the page', async () => {
    const t = await open([job('a', { state: 'done', result_uuid: 'n1', result_label: 'Notes/Inbox', finished_at: Date.now() })]);
    await press(rowOf(t, 'a'), 'Open');
    expect(openFinishedNote).toHaveBeenCalledWith(ACCT, { uuid: 'n1', label: 'Notes/Inbox', copies: [] });
    expect(get(aiJobsOpen)).toBe(false);
  });

  it('open_on_needs_user_refills_the_dialog', async () => {
    const form = { sourceText: 'hello', title: '', workflow: 'extract', destination: { accountId: ACCT }, selectedUrls: [], linkTicked: false, sourceMode: 'paste' };
    forms['a'] = JSON.stringify(form);
    const t = await open([job('a', { state: 'needs_user', message: 'AI is not allowed for this account' })]);
    await press(rowOf(t, 'a'), 'Open');
    expect(invoke).toHaveBeenCalledWith('get_ai_job_form', { id: 'a' });
    expect(get(extractPrefill)).toMatchObject({ kind: 'job', form });
    expect(get(extractModalOpen)).toBe(true);
    expect(get(aiJobsOpen)).toBe(false);
  });

  it('Open on a needs_user Studio job opens Studio on its folder', async () => {
    forms['s'] = JSON.stringify({ accountId: ACCT, label: 'Notes/EV', output: 'briefing', focus: '', uuids: [] });
    const t = await open([job('s', { state: 'needs_user', kind: 'studio', message: 'AI is not allowed for this account' })]);
    await press(rowOf(t, 's'), 'Open');
    expect(get(studioRequest)).toMatchObject({ accountId: ACCT, label: 'Notes/EV', job: { id: 's', form: { output: 'briefing' } } });
    expect(get(extractModalOpen)).toBe(false);
  });

  it('a low-confidence preview goes to the dialog with its job', async () => {
    const form = { sourceText: 'hello', title: '', workflow: 'extract', destination: { accountId: ACCT }, selectedUrls: [], linkTicked: false, sourceMode: 'paste' };
    forms['a'] = JSON.stringify(form);
    const t = await open([job('a', { state: 'needs_user', message: 'Check this before saving', result_json: '{"title":"T"}' })]);
    await press(rowOf(t, 'a'), 'Open');
    expect(get(extractPrefill)).toMatchObject({ kind: 'job', form, job: { id: 'a', result_json: '{"title":"T"}' } });
  });

  it('tells the person when the form is gone or the text could not be saved', async () => {
    const t = await open([job('a', { state: 'needs_user', message: 'x' }), job('b', { state: 'failed', message: 'y', has_user_text: true })]);
    await press(rowOf(t, 'a'), 'Open');
    expect(get(toast)?.text).toContain('form for this job is gone');
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === 'list_ai_jobs') return listed.map((j) => ({ ...j }));
      if (cmd === 'save_ai_job_text') throw new Error('boom');
      return undefined;
    });
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    await press(rowOf(t, 'b'), 'Save the text without AI');
    expect(get(toast)?.text).toContain("Couldn't save the text");
    expect(openFinishedNote).not.toHaveBeenCalled();
  });

  it('Save the text without AI claims the job, opens the saved note and runs no suggestions', async () => {
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === 'list_ai_jobs') return listed.map((j) => ({ ...j }));
      if (cmd === 'save_ai_job_text') return { uuid: 'n9', label: 'Notes/Inbox', copies: [] };
      return undefined;
    });
    const t = await open([job('a', { state: 'failed', message: 'x', has_user_text: true })]);
    await press(rowOf(t, 'a'), 'Save the text without AI');
    expect(invoke).toHaveBeenCalledWith('save_ai_job_text', { id: 'a' });
    expect(openFinishedNote).toHaveBeenCalledWith(ACCT, { uuid: 'n9', label: 'Notes/Inbox', copies: [] });
    expect(get(aiJobsOpen)).toBe(false);
  });
});

describe('the ✦ badge', () => {
  it('the_badge_shows_while_running_or_needing_attention', async () => {
    const target = document.createElement('div');
    document.body.appendChild(target);
    const b = mount(AiJobsBadge, { target, props: { id: 'ai-badge-x' } });
    flushSync();
    expect(target.querySelector('.ai-badge')).toBeNull(); // nothing to show

    listed = [job('a', { state: 'running' }), job('b', { state: 'failed' })];
    await loadAiJobs();
    flushSync();
    const badge = target.querySelector<HTMLElement>('.ai-badge')!;
    expect(badge.textContent!.trim()).toBe('2');
    expect(badge.getAttribute('aria-label')).toBe('2 AI jobs: 1 running, 1 needs you');

    listed = [job('a', { state: 'failed' }), job('b', { state: 'interrupted' })];
    await loadAiJobs();
    flushSync();
    expect(target.querySelector('.ai-badge')!.getAttribute('aria-label')).toBe('2 AI jobs need you');

    listed = [job('a', { state: 'done', result_uuid: 'n1', result_label: 'x' })];
    await loadAiJobs();
    flushSync();
    expect(target.querySelector('.ai-badge')).toBeNull();
    unmount(b);
  });

  it('both ✦ buttons carry it, described by it, and AI menu has the row', () => {
    const sidebar = readFileSync('src/lib/components/Sidebar.svelte', 'utf8');
    const phone = readFileSync('src/lib/components/sidebar/PhoneFolders.svelte', 'utf8');
    for (const src of [sidebar, phone]) {
      expect(src).toContain('<AiJobsBadge');
      expect(src).toMatch(/aria-label="AI actions"[\s\S]{0,200}aria-describedby=/);
    }
    const menu = readFileSync('src/lib/components/AiMenu.svelte', 'utf8');
    expect(menu).toContain('AI jobs…');
    expect(menu).toContain('aiJobsOpen.set(true)');
    expect(readFileSync('src/App.svelte', 'utf8')).toContain('<AiJobsHost');
  });
});
