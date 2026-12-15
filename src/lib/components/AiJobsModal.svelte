<script lang="ts">
  // The AI jobs page (spec 2026-12-14 §5.2, §5.4): every job the queue holds,
  // the line its state calls for, and the buttons that state allows. The
  // list is the jobs store (`list_ai_jobs`, kept current by the
  // `ai-jobs-changed` event); this page reads it when it opens and renders it.
  import { invoke } from '@tauri-apps/api/core';
  import { onMount } from 'svelte';
  import Modal from './Modal.svelte';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import {
    aiJobs, SETTINGS_CHANGED, loadAiJobs, stopAiJob, retryAiJob, removeAiJob, openFinished, claimJob, releaseJob,
    type AiJob, type JobForm, type ExtractJobForm, type StudioJobForm,
  } from '../stores/aiJobs';
  import { extractPrefill } from '../capture';
  import { studioRequest, progressLine as studioProgressLine, type StudioProgress } from '../studio';
  import { progressLine as ingestProgressLine } from '../ingestSources';
  import { openFinishedNote } from '../openCreatedNote';
  import { extractModalOpen } from '../stores/ui';
  import { plural } from '../errorText';
  import { showToast } from '../stores/toast';
  import type { ExtractedNote } from '../types';

  let { onClose }: { onClose: () => void } = $props();

  onMount(() => {
    loadAiJobs().catch((e) => console.warn('ai jobs: list failed', e));
  });

  // Messages Jodd wrote itself (jobs/mod.rs, jobs/runner.rs): already plain
  // sentences, so they stand alone. Anything else on a failed job is the
  // provider's own diagnosis, shown as it came (ruling R29).
  const OWN_MESSAGES = new Set([
    SETTINGS_CHANGED,
    'Finished without a note',
    "Couldn't read what this job was asked to do. Start it again from its dialog.",
    "Couldn't record how this job ended. Try again.",
    'Something went wrong inside Jodd while making this note. Try again.',
  ]);
  const authored = (j: AiJob) => !!j.message && OWN_MESSAGES.has(j.message);

  const ACTIVE = new Set(['running', 'queued']);
  // Running and waiting first, then newest first.
  const rows = $derived(
    [...$aiJobs.values()].sort((a, b) => {
      const act = Number(ACTIVE.has(b.state)) - Number(ACTIVE.has(a.state));
      return act !== 0 ? act : b.created_at - a.created_at;
    }),
  );

  /** "just now", "2 minutes ago", "3 hours ago", "2 days ago". */
  function ago(ms: number | null): string {
    if (ms == null) return '';
    const mins = Math.floor(Math.max(0, Date.now() - ms) / 60_000);
    if (mins < 1) return 'just now';
    if (mins < 60) return `${plural(mins, 'minute')} ago`;
    if (mins < 60 * 24) return `${plural(Math.floor(mins / 60), 'hour')} ago`;
    return `${plural(Math.floor(mins / (60 * 24)), 'day')} ago`;
  }

  // What each state says (spec §5.4). A failed job's message is the
  // provider's diagnosis alone (ruling R11); the plain sentence is said here.
  function line(j: AiJob): string {
    switch (j.state) {
      case 'running': {
        const p = j.progress;
        if (!p) return 'Working';
        return p.kind === 'studio'
          ? studioProgressLine(p.progress as unknown as StudioProgress)
          : ingestProgressLine(p.progress as unknown as Parameters<typeof ingestProgressLine>[0]);
      }
      case 'queued': return 'Waiting';
      case 'done': return ago(j.finished_at);
      case 'needs_user': return j.message || 'Needs you';
      case 'stopped': return j.message === SETTINGS_CHANGED ? SETTINGS_CHANGED : 'Stopped';
      case 'interrupted': return 'Jodd closed before this finished';
      case 'failed': return !j.message ? "Couldn't make the note." : authored(j) ? j.message : "Couldn't make the note.";
    }
  }

  /** The provider's diagnosis, verbatim, under the plain line. */
  const detail = (j: AiJob) => (j.state === 'failed' && j.message && !authored(j) ? j.message : '');

  const warn = (what: string) => (e: unknown) => console.warn(`ai jobs: ${what} failed`, e);

  // ── Remove ──────────────────────────────────────────────────────────
  // Asks first only when the job holds text the person pasted or shared.
  let confirmRemove = $state<string | null>(null);
  function remove(j: AiJob) {
    if (j.has_user_text) confirmRemove = j.id;
    else void removeAiJob(j.id).catch(warn('remove'));
  }

  // ── Open ────────────────────────────────────────────────────────────
  async function open(j: AiJob) {
    if (j.state === 'done') {
      onClose();
      await openFinished(j.id);
      return;
    }
    let form: JobForm | null = null;
    try {
      const raw = await invoke<string | null>('get_ai_job_form', { id: j.id });
      form = raw ? (JSON.parse(raw) as JobForm) : null;
    } catch (e) {
      console.warn('ai jobs: reading the form failed', e);
    }
    if (!form) {
      showToast('The form for this job is gone. Try again or remove it.', 4000);
      return;
    }
    onClose();
    // The dialog is refilled and shows the job's own end (a low-confidence
    // preview's card, an AI refusal's Allow); a re-submit there retires this row.
    if (j.kind === 'studio') {
      const f = form as StudioJobForm;
      studioRequest.set({ accountId: f.accountId, label: f.label, job: { id: j.id, form: f, message: j.message ?? '' } });
      return;
    }
    extractPrefill.set({ kind: 'job', form: form as ExtractJobForm, job: j });
    extractModalOpen.set(true);
  }

  // ── Save the text without AI ────────────────────────────────────────
  // The job is claimed around the save so the store does not also toast; the
  // saved note opens directly, and no suggestions run (it made no AI call).
  async function saveText(j: AiJob) {
    claimJob(j.id);
    let saved: ExtractedNote | null = null;
    try {
      saved = await invoke<ExtractedNote>('save_ai_job_text', { id: j.id });
    } catch (e) {
      console.warn('ai jobs: saving the text failed', e);
      showToast("Couldn't save the text. Try again.", 4000);
    } finally {
      releaseJob(j.id, { shown: true });
    }
    if (!saved) return;
    onClose();
    await openFinishedNote(j.account_id, { uuid: saved.uuid, label: saved.label, copies: saved.copies });
  }
</script>

<Modal title="AI jobs" size="lg" phone="page" onclose={onClose}>
  {#if rows.length === 0}
    <p class="empty">No AI jobs. A note you make with AI keeps going here when you close its dialog.</p>
  {:else}
    <ul class="jobs">
      {#each rows as j (j.id)}
        <li class="job" data-job={j.id} data-state={j.state}>
          <div class="job-text">
            <span class="job-label" title={j.label}>{j.label}</span>
            <span class="job-line" class:attention={j.state === 'failed' || j.state === 'interrupted' || j.state === 'needs_user'}>{line(j)}</span>
            {#if detail(j)}<span class="job-detail">{detail(j)}</span>{/if}
          </div>
          <div class="job-actions">
            {#if j.state === 'running'}
              <button type="button" class="btn" onclick={() => void stopAiJob(j.id).catch(warn('stop'))}>Stop</button>
            {:else if j.state === 'done'}
              <button type="button" class="btn" onclick={() => void open(j)}>Open</button>
            {:else if j.state === 'needs_user'}
              <button type="button" class="btn" onclick={() => void open(j)}>Open</button>
              <!-- A low-confidence preview exits through Open (its card) or Remove. -->
              {#if !j.result_json}
                <button type="button" class="btn" onclick={() => void retryAiJob(j.id).catch(warn('retry'))}>Try again</button>
              {/if}
              <button type="button" class="btn" onclick={() => remove(j)}>Remove</button>
            {:else if j.state === 'stopped' || j.state === 'interrupted'}
              <button type="button" class="btn" onclick={() => void retryAiJob(j.id).catch(warn('retry'))}>Try again</button>
              <button type="button" class="btn" onclick={() => remove(j)}>Remove</button>
            {:else if j.state === 'failed'}
              <button type="button" class="btn" onclick={() => void retryAiJob(j.id).catch(warn('retry'))}>Try again</button>
              {#if j.has_user_text && j.message !== SETTINGS_CHANGED}
                <button type="button" class="btn" onclick={() => void saveText(j)}>Save the text without AI</button>
              {/if}
              <button type="button" class="btn" onclick={() => remove(j)}>Remove</button>
            {:else}
              <button type="button" class="btn" onclick={() => remove(j)}>Remove</button>
            {/if}
          </div>
        </li>
      {/each}
    </ul>
  {/if}
</Modal>

{#if confirmRemove}
  <ConfirmDialog
    title="Remove this job?"
    message="Remove this job and the text it holds?"
    confirmLabel="Remove"
    destructive={true}
    onConfirm={() => {
      const id = confirmRemove!;
      confirmRemove = null;
      void removeAiJob(id).catch(warn('remove'));
    }}
    onCancel={() => (confirmRemove = null)}
  />
{/if}

<style>
  .empty { color: var(--text-muted); font-size: var(--size); margin: 0; }
  .jobs { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; }
  .job {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) 0;
    border-top: 1px solid var(--border-subtle);
  }
  .job:first-child { border-top: none; }
  .job-text { display: flex; flex-direction: column; gap: 2px; flex: 1 1 auto; min-width: 0; }
  .job-label {
    color: var(--text);
    font-weight: var(--weight-semibold);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .job-line { color: var(--text-secondary); white-space: pre-line; font-size: var(--size-sm); line-height: var(--leading); }
  .job-detail { color: var(--text-muted); font-size: var(--size-xs); line-height: var(--leading); overflow-wrap: anywhere; }
  .job-line.attention { color: var(--text); }
  .job-actions { display: flex; flex-wrap: wrap; justify-content: flex-end; gap: var(--space-2); flex: 0 0 auto; }
  .btn {
    font-family: inherit;
    font-size: var(--size-sm);
    padding: var(--space-1) var(--space-3);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius);
    background: var(--surface-panel);
    color: var(--text);
    cursor: pointer;
  }
  .btn:hover { background: var(--surface-hover); }
  @media (max-width: 520px) {
    .job { flex-direction: column; align-items: stretch; }
    .job-actions { justify-content: flex-start; }
  }
</style>
