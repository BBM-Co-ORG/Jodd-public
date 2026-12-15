<script lang="ts">
  // Research Studio's dialog (spec 2026-10-23 §3): pick an output, optionally
  // a focus, and which of the folder's notes go in; see the estimate; run it
  // with progress and Stop. The note saves directly and opens — no preview.
  // The run is a background AI job (spec 2026-12-14 §5.1): closing the dialog
  // lets it keep going, and Stop is the only thing that stops it.
  // Below the folder's notes, notes from other folders (spec 2026-10-25 §3)
  // can be ticked in as extra sources; they are never ticked by default.
  // Open while `studioRequest` is set (the folder menu sets it).
  import { onDestroy, untrack } from 'svelte';
  import { get } from 'svelte/store';
  import { invoke } from '@tauri-apps/api/core';
  import Modal from './Modal.svelte';
  import FolderScopeSelect from './FolderScopeSelect.svelte';
  import { selectedFolder } from '../stores/notes';
  import type { Pane } from '../stores/phoneNav';
  import { viewName } from '../viewName';
  import { displayTitle } from '../textDisplay';
  import { stripWorkflowMarkers } from './sidebar/folderTree';
  import { isConsentRefusal, offerAiConsent } from '../aiConsent';
  import { refreshUnreviewed } from '../unreviewed';
  import { openCreatedNote } from '../openCreatedNote';
  import { showToast } from '../stores/toast';
  import { runWentToBackground } from '../jobs/batteryOffer';
  import { failureText } from '../errorText';
  import {
    aiJobs,
    startAiJob,
    claimJob,
    releaseJob,
    waitForJob,
    stopAiJob,
    retryAiJob,
    removeAiJob,
    SETTINGS_CHANGED,
    type AiJob,
    type StudioJobForm,
  } from '../stores/aiJobs';
  import {
    OUTPUTS,
    OUTPUT_GROUPS,
    PLAN_DEBOUNCE_MS,
    studioRequest,
    progressLine,
    estimateLine,
    relatedReasons,
    type RelatedNote,
    type StudioRelated,
    type StudioOutput,
    type StudioPlan,
    type StudioProgress,
    type PlanNote,
  } from '../studio';

  type Request = { accountId: string; label: string };

  let output = $state<StudioOutput>('briefing');
  let focus = $state('');
  // null until the person changes a tick: the backend then applies its
  // default (everything but earlier Studio notes). Once set: the ticked folder
  // notes in plan order, then the ticked suggestions in the order shown.
  let selected = $state<string[] | null>(null);
  let plan = $state<StudioPlan | null>(null);
  let planError = $state('');
  // Recording the job; its run is `jobId`.
  let working = $state(false);
  // The background AI job this dialog follows (claimed in the store); ''
  // when none.
  let jobId = $state('');
  const busy = $derived(working || jobId !== '');
  let errorMsg = $state('');
  let progressLog = $state<string[]>([]);
  let disposed = false;
  // Bumped whenever the dialog lets go of a run, so an await that resumes
  // after a close or a new request leaves the dialog alone.
  let followSeq = 0;
  const STILL_WORKING = 'Still working. Find it under AI jobs.';

  // Say where a run the dialog let go of went. When the dialog closed
  // (`offer`), the first time, on Android, Jodd also asks for notifications
  // and may offer the battery page (spec 2026-12-14 §7.2) — never at launch,
  // never over a dialog still open.
  function stillWorkingNotice(offer = true) {
    showToast(STILL_WORKING, 4000);
    if (offer) void runWentToBackground();
  }

  // A followed job's progress arrives through the jobs store. A
  // subscription, not an $effect: it sees every update, where an effect
  // would see only the last of several that land in one turn.
  const stopProgress = aiJobs.subscribe((jobs) => {
    const p = jobId ? jobs.get(jobId)?.progress : null;
    if (p?.kind !== 'studio') return;
    const line = progressLine(p.progress as unknown as StudioProgress);
    if (progressLog.at(-1) !== line) progressLog = [...progressLog, line];
  });

  // The dialog stops following its job, which keeps going: say where to
  // find it, unless it already finished — the store announces that itself.
  // `offer`: the dialog is closing (a new request keeps it open).
  function releaseRun(offer = true) {
    followSeq++;
    const id = jobId;
    jobId = '';
    if (!id) return;
    if (!releaseJob(id) && stillWorking(id)) stillWorkingNotice(offer);
  }

  // A job let go of is still working only while queued or running. One the
  // store has not listed yet was only just recorded.
  function stillWorking(id: string): boolean {
    const row = get(aiJobs).get(id);
    return !row || row.state === 'queued' || row.state === 'running';
  }

  // The failed or stopped job whose message the dialog shows: a new run
  // from the dialog replaces it in the jobs list (ruling R27).
  let shownId = '';

  // The request this opening belongs to. Every await checks it is still the
  // one, so a late answer for a closed or reopened dialog is dropped.
  let openedFor: Request | null = null;
  let planSeq = 0;
  let planTimer: ReturnType<typeof setTimeout> | undefined;
  let lastPlanKey = '';

  // Suggestions from other folders: asked once the first plan has answered
  // (so the folder list is never slowed), then again when Focus changes.
  let related = $state<StudioRelated | null>(null);
  // Ticked suggestions a newer answer no longer lists: still shown, so a
  // choice is never lost silently.
  let keptRelated = $state<RelatedNote[]>([]);
  let relatedPending = $state(false);
  let relatedStarted = false;
  let relatedSeq = 0;
  let relatedTimer: ReturnType<typeof setTimeout> | undefined;
  let lastRelatedKey = '';

  function resetForm() {
    clearTimeout(planTimer);
    planSeq++;
    output = 'briefing';
    focus = '';
    selected = null;
    plan = null;
    planError = '';
    errorMsg = '';
    progressLog = [];
    lastPlanKey = '';
    clearTimeout(relatedTimer);
    relatedSeq++;
    related = null;
    keptRelated = [];
    relatedPending = false;
    relatedStarted = false;
    lastRelatedKey = '';
  }

  function planKey(req: Request): string {
    return JSON.stringify([req.accountId, req.label, output, focus, selected]);
  }

  async function loadPlan(req: Request) {
    const seq = ++planSeq;
    lastPlanKey = planKey(req);
    const args = { accountId: req.accountId, label: req.label, output, focus, selected: selected ? [...selected] : null };
    try {
      const res = await invoke<StudioPlan>('studio_plan', args);
      if (disposed || seq !== planSeq || openedFor !== req) return;
      plan = res;
      planError = '';
      if (!relatedStarted) {
        relatedStarted = true;
        void loadRelated(req);
      }
    } catch (e) {
      if (disposed || seq !== planSeq || openedFor !== req) return;
      planError = String(e);
    }
  }

  function relatedKey(req: Request): string {
    return JSON.stringify([req.accountId, req.label, focus]);
  }

  async function loadRelated(req: Request) {
    const seq = ++relatedSeq;
    lastRelatedKey = relatedKey(req);
    relatedPending = true;
    try {
      const res = await invoke<StudioRelated>('studio_related', { accountId: req.accountId, label: req.label, focus });
      if (disposed || seq !== relatedSeq || openedFor !== req) return;
      // Rows and kept rows change together, in this one turn (gotcha #28).
      const listed = new Set(res.notes.map((n) => n.uuid));
      keptRelated = relatedRows.filter((n) => ticked.has(n.uuid) && !listed.has(n.uuid));
      related = res;
      relatedPending = false;
    } catch (e) {
      if (disposed || seq !== relatedSeq || openedFor !== req) return;
      // Suggestions are optional: without them the dialog works as stage 1.
      console.warn('studio_related failed', e);
      relatedPending = false;
    }
  }

  // The folder picker at the top (FolderScopeSelect): another folder is a
  // new request — its notes, plan and suggestions — but what the person
  // already chose (output, Focus) carries over. Opened from the AI ✦ with no
  // folder open, the request's label is '' until one is picked (2026-12-09).
  let carryForm: { output: StudioOutput; focus: string } | null = null;
  function changeFolder(path: string) {
    const req = openedFor;
    if (!req || !path || path === req.label) return;
    carryForm = { output, focus };
    studioRequest.set({ accountId: req.accountId, label: path });
  }

  // A new request opens the dialog fresh and plans at once; null closes it.
  $effect(() => {
    const req = $studioRequest;
    untrack(() => {
      if (req === openedFor) return;
      // A new request (or a close) never stops a run: it keeps going. Only
      // a close (null) may bring up the battery offer.
      releaseRun(req === null);
      openedFor = req;
      shownId = '';
      const kept = carryForm;
      carryForm = null;
      resetForm();
      if (kept) ({ output, focus } = kept);
      // Open on a job that needs the person: its own form, and the job's end
      // shown as a run here would; a re-run retires its row (`shownId`).
      if (req?.job) {
        ({ output, focus } = req.job.form);
        selected = [...req.job.form.uuids];
        shownId = req.job.id;
        errorMsg = req.job.message;
      }
      lastPlanKey = req ? planKey(req) : '';
      if (req?.label) void loadPlan(req);
    });
  });

  // A change to the output, Focus or ticks re-plans, debounced; the latest
  // call wins through planSeq.
  $effect(() => {
    void [output, focus, selected];
    untrack(() => {
      const req = openedFor;
      if (!req || !req.label || planKey(req) === lastPlanKey) return;
      clearTimeout(planTimer);
      planTimer = setTimeout(() => {
        if (openedFor === req) void loadPlan(req);
      }, PLAN_DEBOUNCE_MS);
    });
  });

  // A Focus change re-asks for suggestions, debounced like the plan. Ticks
  // and the output do not: they change nothing the finder reads.
  $effect(() => {
    void focus;
    untrack(() => {
      const req = openedFor;
      if (!req || !relatedStarted) return;
      // Back to what was last asked for: a timer armed by the edit in between
      // would only ask again for the same answer.
      clearTimeout(relatedTimer);
      if (relatedKey(req) === lastRelatedKey) return;
      relatedTimer = setTimeout(() => {
        if (openedFor === req) void loadRelated(req);
      }, PLAN_DEBOUNCE_MS);
    });
  });

  onDestroy(() => {
    disposed = true;
    clearTimeout(planTimer);
    clearTimeout(relatedTimer);
    releaseRun(); // a job outlives its dialog: never stopped here
    stopProgress();
  });

  const ticked = $derived(new Set(selected ?? plan?.selected ?? []));
  const tickedNotes = $derived((plan?.notes ?? []).filter((n) => ticked.has(n.uuid)));
  const allTicked = $derived(!!plan && plan.notes.length > 0 && tickedNotes.length === plan.notes.length);
  const relatedRows = $derived([...(related?.notes ?? []), ...keptRelated]);
  const tickedRelated = $derived(relatedRows.filter((n) => ticked.has(n.uuid)));

  // Grouped by subfolder, in the plan's order; the folder itself first when it has notes.
  const groups = $derived.by(() => {
    const req = $studioRequest;
    const out: { label: string; heading: string; notes: PlanNote[] }[] = [];
    for (const n of plan?.notes ?? []) {
      let g = out.find((x) => x.label === n.label);
      if (!g) {
        g = { label: n.label, heading: groupHeading(req, n.label), notes: [] };
        out.push(g);
      }
      g.notes.push(n);
    }
    const own = out.findIndex((g) => g.label === req?.label);
    if (own > 0) out.unshift(...out.splice(own, 1));
    return out;
  });

  function groupHeading(req: Request | null, label: string): string {
    if (!req || label === req.label || !label.startsWith(`${req.label}/`)) return viewName(null, label, '');
    return label.slice(req.label.length + 1).split('/').map(stripWorkflowMarkers).join(' / ');
  }

  // Folder notes in the plan's order, then suggestions in the order shown,
  // so what is sent reads like the list. The first tick turns the backend's
  // default (`selected === null`) into the list it stood for.
  function ordered(on: Set<string>): string[] {
    return [...(plan?.notes ?? []), ...relatedRows].map((n) => n.uuid).filter((u) => on.has(u));
  }

  function toggle(uuid: string, on: boolean) {
    const next = new Set(ticked);
    if (on) next.add(uuid);
    else next.delete(uuid);
    selected = ordered(next);
  }

  // Folder notes only: a suggestion is ticked one at a time, never in bulk.
  function toggleAll() {
    const keep = tickedRelated.map((n) => n.uuid);
    selected = allTicked ? keep : [...(plan?.notes ?? []).map((n) => n.uuid), ...keep];
  }

  const estimateText = $derived(planError || (plan ? estimateLine(plan) : ''));
  const canGenerate = $derived(
    !busy && !!plan && !planError && plan.notes.length > 0 && !plan.estimate.refusal && tickedNotes.length > 0,
  );

  async function generate() {
    const req = openedFor;
    if (!req || !canGenerate) return;
    await run(req, ordered(ticked));
  }

  // What the AI jobs list shows for this run: "Briefing: Research".
  function jobLabel(req: Request): string {
    const what = OUTPUTS.find((o) => o.value === output)?.label ?? 'Studio';
    return `${what}: ${viewName(null, req.label, '')}`;
  }

  async function run(req: Request, uuids: string[]) {
    working = true;
    errorMsg = '';
    progressLog = [];
    const seq = followSeq;
    const form: StudioJobForm = { accountId: req.accountId, label: req.label, output, focus, uuids };
    let id: string;
    try {
      id = await startAiJob(
        { kind: 'studio', account_id: req.accountId, label: req.label, output, focus, uuids },
        form,
        jobLabel(req),
      );
    } catch (e) {
      working = false;
      if (!disposed && seq === followSeq) errorMsg = failureText('start the AI', e);
      return;
    }
    claimJob(id);
    working = false;
    if (shownId) void removeAiJob(shownId).catch((e) => console.warn('remove_ai_job failed', e));
    shownId = '';
    if (seq !== followSeq || disposed) {
      // Closed (or moved to a new request) while the job was being
      // recorded: it runs on its own.
      if (!releaseJob(id) && stillWorking(id)) stillWorkingNotice(disposed || get(studioRequest) === null);
      return;
    }
    jobId = id;
    await follow(req, id, seq, false);
  }

  async function follow(req: Request, id: string, seq: number, retried: boolean) {
    let row: AiJob | null;
    try {
      row = await waitForJob(id);
    } catch {
      row = null; // removed from the jobs list meanwhile
    }
    if (disposed || seq !== followSeq || openedFor !== req) return;
    if (row?.state === 'done' && row.result_uuid) {
      // Shown here: the store must not announce it too.
      followSeq++;
      jobId = '';
      releaseJob(id, { shown: true });
      progressLog = [];
      void refreshUnreviewed([req.accountId]); // R15: an AI write makes a note unreviewed with no remote-changed behind it.
      const created = { uuid: row.result_uuid, label: row.result_label ?? req.label };
      closeIntoResult(created.label);
      // A Studio note gets no post-extract suggestions (spec §3): filing would
      // move it out of the research folder, autolink would add unchecked links.
      await openCreatedNote(req.accountId, created);
      return;
    }
    const msg = row?.message ?? '';
    if (row?.state === 'needs_user' && !retried && isConsentRefusal(msg)) {
      // The prompt was shown and answered; then the same job runs again: on
      // Allow it goes through, otherwise it is refused again and that shows.
      if (await offerAiConsent(msg, req.accountId)) {
        if (disposed || seq !== followSeq || openedFor !== req) return;
        try {
          await retryAiJob(id);
        } catch (e) {
          console.warn('retry_ai_job failed', e);
        }
        if (disposed || seq !== followSeq || openedFor !== req) return;
        await follow(req, id, seq, true);
        return;
      }
    }
    jobId = '';
    releaseJob(id, { shown: true });
    progressLog = [];
    if (row) shownId = row.id;
    // Stopped wrote nothing and needs no message.
    if (!row || row.state === 'stopped') return;
    // The job's message is the bare diagnosis (ruling R11): said as what did
    // not happen. A refusal or the settings stop is already a plain sentence.
    errorMsg = !msg || isConsentRefusal(msg) || msg === SETTINGS_CHANGED ? msg || "Couldn't make the note." : failureText('make the note', msg);
  }

  // Stop: the only thing that stops the run. The job's own settle brings
  // the dialog back to idle.
  function stopRun() {
    if (jobId) void stopAiJob(jobId).catch((e) => console.warn('stop_ai_job failed', e));
  }

  // Every close path asks this first. A job closes at once and keeps going
  // (`onModalClose` lets go of it); only while the job is being recorded
  // does the dialog stay.
  function beforeClose(): boolean {
    return jobId !== '' || !working;
  }

  let modal: { closeInto(pane: Pane, title?: string): boolean; requestClose(): Promise<boolean> } | undefined = $state();

  function onModalClose() {
    releaseRun();
    studioRequest.set(null);
  }

  // Closes INTO the new note's destination (as Extract does): the list of
  // the folder it was filed in, or the note itself when that folder is shown.
  function closeIntoResult(label: string) {
    const pane: Pane = get(selectedFolder) === label ? 'note' : 'list';
    if (!modal?.closeInto(pane, pane === 'list' ? viewName(null, label, '') : undefined)) studioRequest.set(null);
  }
</script>

{#if $studioRequest}
  <Modal
    bind:this={modal}
    title={$studioRequest.label ? `Studio — ${viewName(null, $studioRequest.label, '')}` : 'Studio'}
    size="lg"
    onbeforeclose={beforeClose}
    onclose={onModalClose}
    primary={{ label: busy ? 'Generating…' : 'Generate', onclick: () => void generate(), disabled: !canGenerate, busy }}
    footer={busy ? cancelRun : undefined}
  >
    <div class="studio-folder">
      <FolderScopeSelect
        accountId={$studioRequest.accountId}
        value={$studioRequest.label}
        label="Notes from"
        disabled={busy}
        onchange={changeFolder}
      />
    </div>

    <fieldset class="studio-outputs" disabled={busy}>
      <legend>Output</legend>
      {#each OUTPUT_GROUPS as grp (grp.value)}
        <div class="studio-output-group" role="group" aria-labelledby="studio-group-{grp.value}">
          <div class="studio-output-group-label" id="studio-group-{grp.value}">{grp.label}</div>
          {#each OUTPUTS.filter((o) => o.group === grp.value) as opt (opt.value)}
            <label class="studio-output">
              <input type="radio" name="studio-output" value={opt.value} bind:group={output} />
              <span class="studio-output-text">
                <span class="studio-output-label">{opt.label}</span>
                <span class="studio-output-desc">{opt.description}</span>
              </span>
            </label>
          {/each}
        </div>
      {/each}
    </fieldset>

    <label class="studio-focus-label">
      Focus
      <input class="studio-focus" type="text" maxlength="200" bind:value={focus} disabled={busy} placeholder="Optional — what to focus on" />
    </label>

    {#if plan && plan.notes.length > 0}
      <section class="studio-notes" aria-label="Notes">
        <div class="studio-notes-head">
          <span class="studio-count">{tickedNotes.length} of {plan.notes.length} notes</span>
          <button type="button" class="studio-toggle-all" disabled={busy} onclick={toggleAll}>
            {allTicked ? 'Select none' : 'Select all'}
          </button>
        </div>
        <div class="studio-note-list">
          {#each groups as g (g.label)}
            <h3 class="studio-group">{g.heading}</h3>
            <ul>
              {#each g.notes as n (n.uuid)}
                <li>
                  <label class="studio-note">
                    <input
                      type="checkbox"
                      value={n.uuid}
                      checked={ticked.has(n.uuid)}
                      disabled={busy}
                      onchange={(e) => toggle(n.uuid, (e.currentTarget as HTMLInputElement).checked)}
                    />
                    <span class="studio-note-title">{displayTitle(n.title) || 'Untitled'}</span>
                    {#if n.is_studio}<span class="studio-chip">Studio</span>{/if}
                  </label>
                </li>
              {/each}
            </ul>
          {/each}
        </div>
        {#if plan.not_shown > 0}
          <p class="studio-not-shown">{plan.not_shown} older notes not shown.</p>
        {/if}
      </section>
    {/if}

    {#if relatedRows.length > 0 || relatedPending}
      <section class="studio-notes" aria-label="From other folders">
        <h3 class="studio-group">From other folders{relatedRows.length > 0 ? ` (${relatedRows.length})` : ''}</h3>
        {#if relatedRows.length > 0}
          <div class="studio-note-list">
            <ul>
              {#each relatedRows as n (n.uuid)}
                <li>
                  <label class="studio-note">
                    <input
                      type="checkbox"
                      value={n.uuid}
                      checked={ticked.has(n.uuid)}
                      disabled={busy}
                      onchange={(e) => toggle(n.uuid, (e.currentTarget as HTMLInputElement).checked)}
                    />
                    <span class="studio-related-text">
                      <span class="studio-note-title">{displayTitle(n.title) || 'Untitled'}</span>
                      <span class="studio-related-why">
                        <span class="studio-related-folder">{viewName(null, n.label, '')}</span>
                        {#each relatedReasons(n) as why (why)}<span class="studio-chip">{why}</span>{/each}
                      </span>
                    </span>
                  </label>
                </li>
              {/each}
            </ul>
          </div>
        {:else}
          <p class="studio-not-shown">Looking for related notes…</p>
        {/if}
        {#if related?.capped}
          <p class="studio-not-shown">Showing the 20 closest.</p>
        {/if}
      </section>
    {/if}

    {#if estimateText}
      <p class="studio-estimate" class:refused={!!planError || !!plan?.estimate.refusal || plan?.notes.length === 0}>{estimateText}</p>
    {/if}

    {#if progressLog.length > 0}
      <ol class="ingest-progress" aria-live="polite">
        {#each progressLog as line, i (i)}
          <li>{line}</li>
        {/each}
      </ol>
    {/if}

    {#if errorMsg}
      <div class="error">{errorMsg}</div>
    {/if}
  </Modal>
{/if}

<!-- While a run is in flight: Stop (stop_ai_job) stops it and nothing is
     written. Idle, the Modal's own close control closes. -->
{#snippet cancelRun()}
  <button type="button" class="cancel-run" onclick={stopRun}>Stop</button>
  {#if jobId}
    <!-- Spec 2026-12-14 §5.1: the same close as the header's close button — the job keeps going. -->
    <button type="button" class="cancel-run keep-going" onclick={() => void modal?.requestClose()}>Keep going in background</button>
  {/if}
{/snippet}

<style>
  .studio-folder { margin: 0 0 12px; }
  .studio-outputs { border: none; margin: 0 0 12px; padding: 0; min-width: 0; }
  .studio-outputs legend { padding: 0; margin-bottom: 6px; font-size: var(--size); color: var(--text-secondary); }
  .studio-output-group + .studio-output-group { margin-top: 10px; }
  .studio-output-group-label { font-size: var(--size-sm); color: var(--text-muted); text-transform: uppercase; letter-spacing: 0.04em; margin-bottom: 2px; }
  .studio-output { display: flex; align-items: flex-start; gap: 8px; margin: 6px 0; cursor: pointer; }
  .studio-output input, .studio-note input { flex: none; margin: 3px 0 0; padding: 0; }
  .studio-output-text { display: flex; flex-direction: column; min-width: 0; }
  .studio-output-label { font-size: var(--size); color: var(--text); font-weight: var(--weight-semibold); }
  .studio-output-desc { font-size: var(--size-sm); color: var(--text-muted); overflow-wrap: anywhere; }
  .studio-focus-label { display: block; margin: 12px 0; font-size: var(--size); color: var(--text-secondary); }
  .studio-focus {
    display: block; width: 100%; padding: 8px; font: inherit; box-sizing: border-box; margin-top: 4px;
    /* Stated, never inherited: an unset background is the UA's white in dark mode too. */
    background: var(--surface-panel);
    color: var(--text);
  }
  .studio-notes { margin: 12px 0; min-width: 0; }
  .studio-notes-head { display: flex; align-items: baseline; justify-content: space-between; gap: 8px; flex-wrap: wrap; margin-bottom: 6px; }
  .studio-count { font-size: var(--size); color: var(--text-secondary); }
  .studio-toggle-all {
    background: none; border: none; padding: 0; color: var(--accent-action); cursor: pointer;
    font: inherit; font-size: var(--size-sm);
  }
  .studio-note-list {
    max-height: 40vh; overflow-y: auto; overflow-x: hidden;
    border: 1px solid var(--border); border-radius: var(--radius-sm); padding: 6px 8px;
  }
  .studio-group { margin: 8px 0 2px; font-size: var(--size-sm); font-weight: var(--weight-semibold); color: var(--text-muted); overflow-wrap: anywhere; }
  .studio-group:first-child { margin-top: 0; }
  .studio-note-list ul { list-style: none; margin: 0; padding: 0; }
  .studio-note { display: flex; align-items: flex-start; gap: 8px; margin: 4px 0; font-size: var(--size-sm); color: var(--text); cursor: pointer; min-width: 0; }
  .studio-note-title { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .studio-chip {
    flex: none; font-size: var(--size-xs); color: var(--text-muted);
    border: 1px solid var(--border); border-radius: var(--radius-sm); padding: 0 6px;
  }
  .studio-related-text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .studio-related-why { display: flex; flex-wrap: wrap; align-items: baseline; gap: 4px 6px; min-width: 0; }
  .studio-related-folder { font-size: var(--size-xs); color: var(--text-muted); overflow-wrap: anywhere; }
  .studio-related-why .studio-chip { overflow-wrap: anywhere; }
  .studio-not-shown { margin: 6px 0 0; font-size: var(--size-sm); color: var(--text-muted); }
  .studio-estimate { margin: 12px 0; font-size: var(--size); color: var(--text-secondary); }
  .studio-estimate.refused { color: var(--danger); }
  .error {
    color: var(--danger); padding: 8px; background: var(--danger-wash); border-radius: var(--radius-sm);
    margin: 12px 0; white-space: pre-wrap;
  }
  .cancel-run {
    font: inherit; font-size: var(--size-sm); color: var(--text); cursor: pointer;
    padding: var(--space-1) var(--space-3); border-radius: var(--radius);
    border: 1px solid var(--border); background: var(--surface-panel);
  }
  .cancel-run:hover { background: var(--surface-hover); }
  .ingest-progress { margin: 8px 0 0; padding-left: 20px; font-size: var(--size-sm); color: var(--text-secondary); }
</style>
