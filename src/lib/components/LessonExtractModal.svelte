<script lang="ts">
  import { onDestroy, onMount, tick, untrack } from 'svelte';
  import { listen } from '@tauri-apps/api/event';
  import ActionItemsReview from './ActionItemsReview.svelte';
  import type { ActionItemsPreview } from '../meetingActions';
  import AiReceipts from './AiReceipts.svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { get } from 'svelte/store';
  import {
    currentAccount,
    capabilitiesByAccount,
    notes,
    selectedNote,
    selectedFolder,
    navigateToFolder,
    accounts,
    accountDisplayById,
    canWrite,
    setAccountNoteTags,
    indexUpsertOnSave,
    searchQuery,
    activeAccounts,
    accountWithBackend,
  } from '../stores/notes';
  import type {
    Note,
    IngestAnalysis,
    IngestProgress,
    IngestMode,
    ExtractedNote,
    ModalWorkflow,
    FollowedLink,
  } from '../types';
  import LinkSuggestionsModal from './LinkSuggestionsModal.svelte';
  import Modal from './Modal.svelte';
  import ExtractInputRouter from './ExtractInputRouter.svelte';
  import LowConfidencePreviewCard from './LowConfidencePreview.svelte';
  import PdfImportControl from './PdfImportControl.svelte';
  import ExtractWorkflowSelector from './ExtractWorkflowSelector.svelte';
  import NoteSearchPicker from './NoteSearchPicker.svelte';
  import IngestSourcesSection from './IngestSourcesSection.svelte';
  import type { Pane } from '../stores/phoneNav';
  import { viewName } from '../viewName';
  import { keywordsHintShown, tagModelOf } from '../editor/bodyTags';
  import { extractPrefill, drainCaptures, pendingCaptures, writableAccounts } from '../capture';
  import { settingsRoute } from '../stores/ui';
  import { refreshUnreviewed } from '../unreviewed';
  import { openCreatedNote, showAccountAt } from '../openCreatedNote';
  import { runPostExtractSuggestions, runPostAppendLinks } from '../extract/postSuggestions';
  import { hiddenFromAi, aiHiddenFor, aiSourceFor, AI_HIDDEN_HINT } from '../stores/aiScope';
  import { isConsentRefusal, allowAiForAccount, allowAiLabel } from '../aiConsent';
  import {
    ANALYZE_DEBOUNCE_MS,
    offersOwnTranscription,
    initialSelection,
    progressLine,
    backendWorkflow,
    ingestModeFor,
    aiFailed,
    WITHOUT_AI,
    followedToSend,
    pastedToSend,
    needsJavascript,
    renderedToSend,
    copyNoticeLines,
  } from '../ingestSources';
  import { showToast, showToastLines } from '../stores/toast';
  import {
    aiJobs,
    startAiJob,
    claimJob,
    releaseJob,
    waitForJob,
    stopAiJob,
    retryAiJob,
    removeAiJob,
    copiesOf,
    noticesOf,
    SETTINGS_CHANGED,
    type AiJob,
    type JobInput,
    type ExtractJobForm,
    type JobForm,
  } from '../stores/aiJobs';
  import { failureText, plural } from '../errorText';
  import { extractJobLabel } from '../extract/jobLabel';
  import { isAndroid } from '../stores/platform';
  import { runWentToBackground } from '../jobs/batteryOffer';
  import { androidLayoutMode } from '../stores/viewport';
  import { tvs, defaultTv, loadTvs, tvErrorLine, type TvOutcome, type TvCandidate } from '../tvs';
  import {
    parseLowConfidencePreview,
    isCancelledError,
    buildLinkDetails,
    appendDetailsToText,
    newRequestId,
    type SecondaryLlmPolicy,
    type LowConfidencePreview,
    type Destination,
    type SourceMode,
    type RenderState,
  } from '../extract/helpers';

  // Bindable so the parent can both open and observe close.
  let { open = $bindable(false) }: { open: boolean } = $props();

  let sourceText = $state('');
  // The source and title a capture handed over (see `dirty`); empty otherwise.
  let pristine = $state({ text: '', title: '' });
  let sourceIncomplete = $state(false);
  let titleOverride = $state('');
  // A step this dialog itself awaits: the duplicate check, recording a job,
  // the Action items preview, a save. A job's run is `jobId`.
  let working = $state(false);
  // The background AI job this dialog follows (claimed in the store); ''
  // when none. Set once the job is recorded, cleared when its outcome is
  // shown or the dialog lets go of it (`releaseRun`).
  let jobId = $state('');
  const busy = $derived(working || jobId !== '');
  // The job a low-confidence preview belongs to: confirming it finishes
  // that job (`confirm_extract_preview`'s jobId).
  let previewJobId = '';
  let errorMsg = $state('');
  // The account a consent refusal in `errorMsg` belongs to. Set together
  // with errorMsg in the same turn (gotcha #28), never read from
  // $currentAccount at click time (pre-flight W3).
  let consentAccount = $state('');
  // request_id for the in-flight Action items preview — the one run here
  // that is not a job — so Stop and a close can cancel it. Empty otherwise.
  let requestId = $state('');
  let receiptRequestId = $state('');

  let actionPreview = $state<ActionItemsPreview | null>(null);
  let previewAccount = '';
  let previewGeneration = 0;
  let disposed = false;
  let pickerAccount = get(currentAccount);

  function discardPreview() {
    previewGeneration++;
    if (actionPreview) void invoke('discard_action_items', { aiResultId: actionPreview.ai_result_id }).catch(() => {});
    actionPreview = null;
  }

  $effect(() => {
    const acct = $currentAccount;
    if (acct !== pickerAccount) {
      pickerAccount = acct;
      untrack(() => {
        targetNote = null;
        sourceNote = null;
        if (sourceMode === 'existing') sourceText = '';
        // A refusal belongs to the account it was for — and so does the job
        // end it showed: a run on this account must never remove it (R27).
        errorMsg = '';
        consentAccount = '';
        shown = null;
      });
    }
    if (previewAccount && acct !== previewAccount) {
      untrack(() => { discardPreview(); void cancelInFlight(); });
    }
  });
  // Closed: a job keeps going (spec §5.1) — the dialog only lets go of it.
  $effect(() => { if (!open) untrack(() => { discardPreview(); void cancelInFlight(); cancelTv(); releaseRun(); }); });

  // Share to Jodd ("Summarize with AI" in CaptureSheet): the capture this
  // OPENING of the modal came from. Reset on every fresh open — never on
  // close, because every success path closes the modal before it reaches
  // showCreatedNote — so a later, unrelated extract can't retire a capture
  // the person put off.
  let fromCapture: string | null = null;
  let wasOpen = false;
  $effect(() => {
    const isOpen = open;
    const prefill = $extractPrefill;
    untrack(() => {
      if (isOpen && !wasOpen) fromCapture = null;
      wasOpen = isOpen;
      if (isOpen && prefill) {
        extractPrefill.set(null);
        resetForm();
        if (prefill.kind === 'tv') {
          fromCapture = null;
          void askTv();
          return;
        }
        if (prefill.kind === 'job') {
          // Open on a job that needs the person (spec §5.4): its own form.
          fromCapture = null;
          const { form, job } = prefill;
          void refillExtract(form).then(() => {
            if (disposed) return;
            // After the refill's own reset: show the job's end as a run here
            // would (a preview's card, the AI refusal with Allow, the reader
            // offer) and hold it as `shown`, so a re-submit retires its row.
            const acct = form.destination.accountId;
            const ingestJob = form.selectedUrls.length > 0 && !form.destination.targetUuid;
            showUnfinished(job, acct, (next) => (ingestJob ? settleIngest(next, acct, undefined) : settleExtract(next, acct, targetNote)));
          });
          return;
        }
        fromCapture = prefill.captureId;
        sourceText = prefill.text;
        titleOverride = prefill.title;
        // What the sheet handed over is not the person's unsaved input: the
        // capture stays queued, so closing loses nothing (see `dirty`).
        pristine = { text: prefill.text, title: prefill.title };
        if (prefill.workflow) workflow = prefill.workflow;
      }
    });
  });

  // "What's on my TV" (spec 2026-11-02 §5.4). `tvRequest` is the one request
  // whose answer may still touch this form: every await below is followed by
  // a check that it is still the current one (the stale-answer rule). It is ''
  // when nothing is in flight — after an answer, a Cancel, a close or a reset.
  let tvRequest = '';
  // What the "Asking …" line names; '' hides the line. Reactive for the markup.
  let tvAsking = $state('');
  // Set only by a `choose` answer; cleared with the form.
  let tvCandidates = $state<TvCandidate[]>([]);

  // Cancel the in-flight TV request, if any, and forget it so its answer —
  // including the backend's `cancelled` — is dropped as stale. Optimistic:
  // the UI does not wait for the backend.
  function cancelTv() {
    const id = tvRequest;
    tvRequest = '';
    tvAsking = '';
    if (id) void invoke('cancel_extraction', { requestId: id }).catch(() => {});
  }

  // The answer fills Source like a pasted link: `sourceText` drives
  // scheduleAnalyze, which ticks the link. What the person typed while waiting
  // is kept, and still counts as theirs (`dirty`); an untouched dialog the TV
  // filled is pristine, so closing it loses nothing.
  function fillSourceFromTv(url: string, watched: string | null) {
    // A run is under way: what it reads is fixed. A late TV answer must not
    // change the text a running Extract was started with, or what the person
    // sees afterwards (R24).
    if (busy) return;
    const fill = watched ? `${url}\n${watched}` : url;
    if (sourceMode !== 'paste') return; // they chose an existing note meanwhile
    if (sourceText.trim() === '') {
      sourceText = fill;
      pristine = { ...pristine, text: fill };
    } else {
      sourceText = `${sourceText.replace(/\s+$/, '')}\n${fill}`;
    }
  }

  async function askTv() {
    const id = newRequestId();
    tvRequest = id;
    tvAsking = defaultTv(get(tvs))?.label ?? 'your TV';
    try {
      const out = await invoke<TvOutcome>('tv_now_playing', { requestId: id, tvId: null });
      if (tvRequest !== id || disposed) return;
      tvRequest = '';
      tvAsking = '';
      if (out.kind === 'found') fillSourceFromTv(out.url, out.watched_label);
      else tvCandidates = out.candidates;
    } catch (e) {
      if (tvRequest !== id || disposed) return;
      tvRequest = '';
      tvAsking = '';
      errorMsg = tvErrorLine(e);
      // The command marks a TV it found unlinked; show that in the list.
      if ((e as { code?: string } | null)?.code === 'needs_repair') void loadTvs();
    }
  }

  function pickTvCandidate(c: TvCandidate) {
    tvCandidates = [];
    fillSourceFromTv(c.url, c.watched_label);
  }

  // `id`: the capture a run started from, read when it started — a job is
  // recorded after an await, and the dialog may have closed meanwhile.
  function retireCapture(id: string | null = fromCapture) {
    if (id === fromCapture) fromCapture = null;
    if (!id) return;
    // Optimistic and synchronous: the item is handled once a job holds it or
    // a note exists, and the dialog may already be closed, which un-hides the
    // capture sheet — without this the sheet would flash the capture again,
    // with Save still live.
    pendingCaptures.update((list) => list.filter((c) => c.id !== id));
    void invoke('complete_capture', { captureId: id }).then(() => drainCaptures()).catch(() => {});
  }

  onMount(() => {
    let stop: (() => void) | undefined;
    void listen('ai-policy-changed', () => {
      discardPreview();
      void cancelInFlight();
    }).then(fn => { if (disposed) fn(); else stop = fn; }).catch(() => {});
    return () => stop?.();
  });
  onDestroy(() => {
    disposed = true;
    clearTimeout(analyzeTimer);
    discardPreview();
    void cancelInFlight();
    cancelTv();
    releaseRun(); // a job outlives its dialog: never stopped here
  });

  // A refusal is for the account the call ran for. The modal stays open across
  // sidebar switches, so a late refusal may arrive after the user moved on:
  // the text is still shown, but Allow is offered only while that account is
  // still current, or it would grant an account the user did not refuse.
  function offerConsentFor(acct: string | null): string {
    return acct && get(currentAccount) === acct ? acct : '';
  }

  async function applyActions() {
    if (!actionPreview || busy) return;
    const acct = previewAccount;
    const id = actionPreview.ai_result_id;
    working = true;
    errorMsg = '';
    try {
      const created = await invoke<ExtractedNote>('apply_action_items', { accountId: acct, aiResultId: id });
      void refreshUnreviewed([acct]); // R15: an AI write makes a note unreviewed with no remote-changed behind it.
      actionPreview = null;
      if (!disposed && get(currentAccount) === acct) {
        closeIntoResult(created.label);
        resetForm();
        await showCreatedNote(acct, created, receiptRequestId);
      }
    } catch (e) {
      discardPreview();
      errorMsg = String(e);
      consentAccount = offerConsentFor(acct);
    } finally { working = false; }
  }

  // roadmap #2 / spec 2026-09-27: which LLM workflow to run. 'extract' is
  // the default and the only historical behavior (extract_note /
  // append_extract_note, unchanged); any other value branches extract() to
  // run_llm_workflow / append_llm_workflow_note instead. Destination, source
  // mode, the duplicate-citation check and every post-save step behave
  // identically regardless of this value.
  let workflow = $state<ModalWorkflow>('extract');
  // Transcript's Clean option. Only a link can be ingested raw; pasted text
  // is always cleaned (spec D5) — see `effectiveClean`.
  let cleanTranscript = $state(true);

  // One name for this dialog everywhere (spec 2026-10-28 §3): its title is
  // fixed, and the selected option (Key points, Summarize, …) is what the
  // selector shows. The option list, with each option's one-line
  // description, lives in ingestSources.ts: Share to Jodd's capture sheet
  // offers the same modes and must not drift from it.
  const DIALOG_TITLE = 'Make a note with AI';

  function setWorkflow(next: ModalWorkflow) {
    discardPreview();
    workflow = next;
  }

  // Populated by check_duplicate_citations when the pasted source's URL(s)
  // already exist as a citation elsewhere in this account. Non-empty → the
  // modal shows a soft warning with a "Continue anyway" resubmit instead of
  // calling the LLM. Never a hard block (see design spec decision 2).
  let duplicateWarnings = $state<
    { url: string; existing_note_uuid: string; existing_note_title: string }[]
  >([]);

  // Populated after a successful extract/append by suggest_wiki_links.
  // Non-empty proposedAppends opens LinkSuggestionsModal for confirmation —
  // auto_links have ALREADY been inserted into the note by this point
  // (design spec decision 5: automatic, no confirmation needed for the
  // note's own outgoing links).
  let linkSuggestionsOpen = $state(false);
  let proposedAppends = $state<{ uuid: string; title: string; addition_text: string }[]>([]);

  // Both post-Extract LLM calls, strictly in order: nothing records whether
  // two agent-CLI subprocesses may run at once (gotcha #7). Counts as part of
  // the Extract the user triggered (spec Decision 8) — roadmap #0b's
  // per-account gate on untriggered calls must cover both.
  let secondaryLlmPolicy = $state<SecondaryLlmPolicy>('ask');
  let linkAfterExtract = $state(false);
  // A refilled form brought its own tick: the account's default must not
  // overwrite it when its settings answer after the refill.
  let linkRefilled = false;

  $effect(() => {
    const acct = $currentAccount;
    if (!open || !acct) return;
    let cancelled = false;
    invoke<{ secondary_llm_calls?: SecondaryLlmPolicy | null }>('get_llm_settings', { accountId: acct })
      .then((cfg) => {
        if (cancelled) return;
        const policy: SecondaryLlmPolicy = cfg?.secondary_llm_calls ?? 'ask';
        secondaryLlmPolicy = policy;
        if (!linkRefilled) linkAfterExtract = policy === 'auto';
      })
      .catch(() => {
        if (cancelled) return;
        secondaryLlmPolicy = 'ask';
        if (!linkRefilled) linkAfterExtract = false;
      });
    return () => {
      cancelled = true;
    };
  });

  // The post-extract calls themselves live in extract/postSuggestions.ts.
  const suggestionOpts = () => ({
    linkTicked: linkAfterExtract,
    onProposedAppends: (p: { uuid: string; title: string; addition_text: string }[]) => {
      proposedAppends = p;
      linkSuggestionsOpen = true;
    },
  });

  // Roadmap #0b: low-confidence preview confirmation & router search handoff.
  let lowConfidencePreview = $state<LowConfidencePreview | null>(null);

  function searchNotesFromRouter() {
    const q = sourceText.trim();
    if (q) searchQuery.set(q);
    open = false;
  }

  async function confirmLowConfidence() {
    const preview = lowConfidencePreview;
    if (!preview || busy) return;
    working = true;
    errorMsg = '';
    const reqId = newRequestId();
    // The job that stopped at this preview: saving it finishes that job.
    const job = previewJobId;
    // The dialog shows this note itself: the store must not toast it too.
    if (job) claimJob(job);
    try {
      const saved = await invoke<ExtractedNote>('confirm_extract_preview', {
        preview,
        requestId: reqId,
        jobId: job || null,
      });
      lowConfidencePreview = null;
      previewJobId = '';
      void refreshUnreviewed([preview.account_id]);
      closeIntoResult(saved.label);
      sourceText = '';
      titleOverride = '';
      await showCreatedNote(preview.account_id, saved, reqId);
    } catch (e) {
      errorMsg = String(e);
    } finally {
      // Shown by the dialog (or the save failed and nothing is to announce).
      if (job) releaseJob(job, { shown: true });
      working = false;
    }
  }

  // Discarding the preview is the person's answer to its job (R27): the job
  // leaves the list rather than keep asking for them.
  function discardLowConfidence() {
    const job = previewJobId;
    lowConfidencePreview = null;
    previewJobId = '';
    if (job) void removeAiJob(job).catch((e) => console.warn('remove_ai_job failed', e));
  }

  // Destination: 'new' creates a fresh note in Notes/Inbox (or the root);
  // 'existing' appends into a note the user picks below.
  let destination = $state<Destination>('new');
  let targetNote = $state<Note | null>(null);

  // Source: 'paste' is today's behavior (paste raw text). 'existing' feeds
  // an already-saved note's body through the same pipeline as pasted text —
  // the source note itself is never modified (design spec #2a).
  let sourceMode = $state<SourceMode>('paste');
  let sourceNote = $state<Note | null>(null);
  const sourceHidden = $derived(
    sourceMode === 'existing' && !!sourceNote &&
      aiHiddenFor($hiddenFromAi, sourceNote.account_id || get(currentAccount), sourceNote.label),
  );

  // ── URL ingest (spec 2026-09-15-url-ingest-design.md) ──────────────────
  let analysis = $state<IngestAnalysis | null>(null);
  let selectedUrls = $state<string[]>([]);
  let progressLog = $state<string[]>([]);
  // A followed job's progress (counts and a host, never content) arrives
  // through the jobs store, one line per new stage. A subscription, not an
  // $effect: it sees every update, where an effect would see only the last
  // of several that land in one turn.
  const stopProgress = aiJobs.subscribe((jobs) => {
    const row = jobId ? jobs.get(jobId) : undefined;
    // The receipts are the followed run's own, from its row's request id
    // (a retry takes a new one): never a previous run's.
    if (row && receiptRequestId !== row.request_id) receiptRequestId = row.request_id;
    const p = row?.progress;
    if (p?.kind !== 'ingest') return;
    const line = progressLine(p.progress as unknown as IngestProgress);
    if (progressLog.at(-1) !== line) progressLog = [...progressLog, line];
  });
  onDestroy(stopProgress);
  let analyzeTimer: ReturnType<typeof setTimeout> | undefined;
  let analyzeSeq = 0;

  let followed = $state<FollowedLink[]>([]);
  const followedSend = $derived(destination === 'new' ? followedToSend(followed, selectedUrls) : []);

  let pasted = $state<Record<string, string>>({});
  const pastedSend = $derived(destination === 'new' ? pastedToSend(pasted, selectedUrls) : []);

  let needsReader = $state<string[]>([]);
  let rendered = $state<Record<string, RenderState>>({});
  const renderedSend = $derived(destination === 'new' ? renderedToSend(rendered) : []);

  let ingestSection = $state<{
    clearFollowed(): void;
    clearRendered(): void;
    onAnalysisReady(res: IngestAnalysis, nextSelectedUrls: string[]): void;
  } | undefined>();

  function clearIngestState() {
    const sec = untrack(() => ingestSection);
    sec?.clearFollowed();
    sec?.clearRendered();
    followed = [];
    rendered = {};
    needsReader = [];
  }

  // Ingest always creates a new note: in append mode the section is shown disabled.
  const ingesting = $derived(destination === 'new' && selectedUrls.length > 0);
  // Gotcha #28: derived, not patched in an $effect — the selection, the
  // title, the active button and what gets submitted change in one turn.
  // Removing the links restores the user's Action items choice.
  const effectiveWorkflow = $derived<ModalWorkflow>(ingesting && workflow === 'action_items' ? 'extract' : workflow);
  const effectiveClean = $derived(!ingesting || cleanTranscript);
  // "Transcribe the audio myself" (D2): ticked AND still offered. Derived so a
  // box that has gone away cannot leave a stale `true` to be submitted.
  const offerOwnTranscription = $derived(ingesting && offersOwnTranscription(analysis, selectedUrls));
  let transcribeMyself = $state(false);
  const transcribeAudio = $derived(offerOwnTranscription && transcribeMyself);
  // Spec 2026-10-11: on iCloud the LLM's suggested tags are saved as a plain
  // Keywords line (llm::markdown::tags_line). Reads $currentAccount because
  // that is what extract() and ingest() write to; tagModelOf so it is right
  // before capabilities load; derived in the same turn as the workflow it
  // depends on (gotcha #28).
  const keywordsHint = $derived(
    keywordsHintShown(
      tagModelOf($currentAccount ? $capabilitiesByAccount[$currentAccount] : undefined, $currentAccount),
      effectiveWorkflow,
      effectiveClean,
    ),
  );

  // The dialog's first line says where the result goes (spec 2026-10-28
  // §7), so it never has to be asked. The backend's own answer —
  // `filing::default_destination`, read from SQLite through
  // `list_capture_folders` (Share to Jodd names its default the same way):
  // the Inbox, or the root when the account cannot create folders and has
  // none, or when the Inbox is going or blocked. Until it answers, the
  // capability decides, as default_destination does with no Inbox row yet.
  let defaultDestination = $state<{ account: string; path: string } | null>(null);
  $effect(() => {
    const acct = $currentAccount;
    if (!open || !acct) return;
    let live = true;
    invoke<{ default?: unknown }>('list_capture_folders', { accountId: acct })
      .then((r) => {
        if (live && typeof r?.default === 'string') defaultDestination = { account: acct, path: r.default };
      })
      .catch(() => {});
    return () => { live = false; };
  });
  // The accounts this dialog can make a note in — Share to Jodd's list
  // (capture.ts writableAccounts). Picking one switches the app to it: every
  // step here runs in the current account (the $effect on $currentAccount
  // above resets what belonged to the old one), as the share sheet's AI path
  // already does. Before this, the only way to file a note from Make a note
  // with AI or What's on my TV into another account was to close the dialog
  // and switch in the sidebar (2026-12-09, S23 FE).
  const accountTargets = $derived(writableAccounts($activeAccounts, $capabilitiesByAccount));
  const accountIsTarget = $derived(accountTargets.some((a) => a.id === $currentAccount));
  function pickAccount(id: string) {
    if (id && id !== get(currentAccount)) currentAccount.set(id);
  }

  const destinationLine = $derived.by(() => {
    if (destination === 'existing') {
      return targetNote ? `Adds to “${targetNote.title}”.` : 'Adds to the note you pick below.';
    }
    const acct = $currentAccount;
    const path = defaultDestination && defaultDestination.account === acct
      ? defaultDestination.path
      : canWrite(acct ? $capabilitiesByAccount[acct] : undefined, 'folders') ? 'Notes/Inbox' : 'Notes';
    // With a choice of accounts, name each with its place, as the picker
    // under this line does (an SSH account can look like an address).
    const a = accountTargets.length > 1 ? $accounts.find((x) => x.id === acct) : undefined;
    return `Saves to ${viewName(null, path, '')} in ${a ? accountWithBackend(a) : accountDisplayById($accounts, acct)}.`;
  });

  function excludeUuids(): string[] {
    return [sourceNote?.uuid, targetNote?.uuid].filter((u): u is string => !!u);
  }

  // The stale analysis and its selection are cleared in the SAME turn as the
  // text change, and the fresh pair is assigned together (gotcha #28) —
  // never a selection that belongs to text no longer in the box.
  function scheduleAnalyze(text: string, isHtml: boolean) {
    clearTimeout(analyzeTimer);
    const seq = ++analyzeSeq;
    analysis = null;
    linkTitle = null;
    selectedUrls = [];
    transcribeMyself = false;
    clearIngestState();
    const acct = get(currentAccount);
    if (!acct || !text.trim()) return;
    analyzeTimer = setTimeout(async () => {
      try {
        const res = await invoke<IngestAnalysis>('analyze_ingest_sources', {
          accountId: acct,
          text,
          isHtml,
          excludeUuids: excludeUuids(),
        });
        if (seq !== analyzeSeq) return;
        analysis = res;
        selectedUrls = keepSelection?.seq === seq ? keepSelection.urls : initialSelection(res);
        keepSelection = null;
        // Save link's title: the video's own, read while the person decides.
        void peekLinkTitle(res, seq);
        ingestSection?.onAnalysisReady(res, selectedUrls);
      } catch (e) {
        // Advisory, like check_duplicate_citations: Extract still works.
        console.warn('analyze_ingest_sources failed — no link sources offered', e);
      }
    }, ANALYZE_DEBOUNCE_MS);
  }

  $effect(() => {
    // Also per account: analyze_ingest_sources looks for notes that already
    // cite a link IN that account, so the account picker re-runs it.
    void $currentAccount;
    scheduleAnalyze(sourceText, sourceMode === 'existing');
  });

  // ── Save link / Save without AI ──────────────────────────────────────────
  // The Source box saved as it is: a link (from What's on my TV, a paste)
  // becomes a bookmark with any lines under it. No AI, no network on Save —
  // the video title is peeked beforehand (`peekLinkTitle`, Share to Jodd's
  // D9 call), and the backend escapes and links the text (`save_text_note`).
  // `linkTitle` belongs to one analysis: a newer one makes it stale.
  // The same peek also gives the video's details (channel, length, date,
  // how the description opens — `capture::link_details`), which Save link
  // adds under the link. Shown before saving, so nothing lands unseen.
  let linkTitle = $state<{ seq: number; title: string; details: string[] } | null>(null);
  async function peekLinkTitle(res: IngestAnalysis, seq: number) {
    const first = res.sources.find((s) => s.supported)?.url ?? res.sources[0]?.url;
    if (!first) return;
    try {
      const meta = await invoke<{ title?: string | null; details?: string[] } | null>('peek_link_metadata', { url: first });
      if (seq === analyzeSeq && (meta?.title || meta?.details?.length)) {
        linkTitle = { seq, title: meta.title ?? '', details: meta.details ?? [] };
      }
    } catch {
      // Advisory: without it the note is titled from the text, as Share's Save is.
    }
  }
  const peekedTitle = $derived(linkTitle?.title ?? '');
  const linkDetails = $derived(buildLinkDetails(linkTitle?.details, sourceText));
  const savedText = $derived(appendDetailsToText(sourceText, linkDetails));
  const hasLink = $derived(!!analysis?.sources.length || /https?:\/\/\S/i.test(sourceText));
  const canSaveAsIs = $derived(
    !actionPreview && sourceMode === 'paste' && !!sourceText.trim() && (destination === 'new' || !!targetNote),
  );
  // Where Save link sits: beside the primary button. On a phone page the
  // primary is in the header, so Save link goes there too — in the footer it
  // was at the very bottom of a long page, far from Make note (Modal's own
  // phone gate: `$isAndroid && $androidLayoutMode === 'phone'`).
  const phonePage = $derived($isAndroid && $androidLayoutMode === 'phone');
  const saveAsIsLabel = $derived(
    destination === 'existing' ? (hasLink ? 'Add link' : 'Add without AI') : hasLink ? 'Save link' : 'Save without AI',
  );

  async function saveAsIs() {
    const acct = get(currentAccount);
    if (!acct || busy || !canSaveAsIs) return;
    cancelTv(); // R24: pressing Save settles the source, as Make note does
    const target = destination === 'existing' ? targetNote : null;
    working = true;
    errorMsg = '';
    try {
      const created = target
        ? await invoke<ExtractedNote>('append_text_note', { accountId: acct, text: savedText, targetUuid: target.uuid })
        : await invoke<ExtractedNote>('save_text_note', {
            accountId: acct,
            text: savedText,
            title: titleOverride.trim() || peekedTitle || null,
          });
      if (disposed) return;
      retireCapture();
      closeIntoResult(created.label);
      resetForm();
      if (get(currentAccount) === acct) await openCreatedNote(acct, created);
    } catch (e) {
      // The text stays in the box for a retry.
      errorMsg = String(e);
    } finally {
      working = false;
    }
  }

  function setDestination(next: Destination) {
    destination = next;
    if (next === 'new') {
      targetNote = null;
    }
  }

  function setSourceMode(next: SourceMode) {
    sourceMode = next;
    if (next === 'paste') {
      sourceNote = null;
      sourceText = '';
    }
  }

  // Resets every piece of form state, including the append-picker fields.
  // The modal component instance persists across open/close cycles, so
  // without this a user who switches to "Existing note…", picks a
  // target, then cancels would re-open the modal still in append mode with
  // the stale picked target shown.
  function resetForm() {
    discardPreview();
    cancelTv();
    tvCandidates = [];
    pristine = { text: '', title: '' };
    sourceText = '';
    sourceIncomplete = false;
    titleOverride = '';
    errorMsg = '';
    consentAccount = '';
    lowConfidencePreview = null;
    previewJobId = '';
    shown = null;
    duplicateWarnings = [];
    workflow = 'extract';
    cleanTranscript = true;
    destination = 'new';
    targetNote = null;
    sourceMode = 'paste';
    sourceNote = null;
    analysis = null;
    selectedUrls = [];
    transcribeMyself = false;
    clearIngestState();
    pasted = {};
    progressLog = [];
    linkRefilled = false;
    keepSelection = null;
  }

  // The link ticks a refilled form brought, kept by the analysis its source
  // text starts (`scheduleAnalyze` would otherwise tick its own picks).
  let keepSelection: { seq: number; urls: string[] } | null = null;

  async function findNote(acct: string, uuid: string | undefined): Promise<Note | null> {
    if (!uuid) return null;
    const cached = get(notes).find((n) => n.account_id === acct && n.uuid === uuid);
    if (cached) return cached;
    const rows = await invoke<Note[]>('list_cached_notes', { accountId: acct }).catch(() => [] as Note[]);
    return rows.find((n) => n.account_id === acct && n.uuid === uuid) ?? null;
  }

  // Refill the dialog from a job's stored form (`get_ai_job_form`), for Open
  // on a job that needs the person (spec §5.4). The whole form is restored
  // in one turn AFTER the analyze effect has run for the new text: that
  // effect clears `selectedUrls` (gotcha #28's same-turn rule), so the
  // chosen links are assigned after it, and the analysis it started keeps
  // them.
  export async function refillExtract(form: JobForm): Promise<void> {
    if (!('sourceText' in form)) return;
    const acct = form.destination.accountId;
    // Another account's job: account and selection change in one step (R21).
    if (acct && acct !== get(currentAccount)) showAccountAt(acct, null, null);
    // The account effect clears what belonged to the old account first.
    await tick();
    const [target, source] = await Promise.all([findNote(acct, form.destination.targetUuid), findNote(acct, form.sourceNoteUuid)]);
    resetForm();
    sourceMode = form.sourceMode === 'existing' && source ? 'existing' : 'paste';
    sourceNote = sourceMode === 'existing' ? source : null;
    sourceText = form.sourceText;
    titleOverride = form.title;
    workflow = form.workflow;
    // An append whose note is gone stays an append, and says so: becoming a
    // new note on its own would put the text somewhere the person never chose.
    destination = form.destination.targetUuid ? 'existing' : 'new';
    targetNote = target;
    if (form.destination.targetUuid && !target) errorMsg = 'The note this was adding to is gone. Pick another note, or switch to "New note".';
    linkAfterExtract = form.linkTicked;
    linkRefilled = true;
    // The analyze effect runs for the new text and clears the selection.
    await tick();
    selectedUrls = [...form.selectedUrls];
    keepSelection = { seq: analyzeSeq, urls: [...form.selectedUrls] };
  }

  // Settings closed with the modal still open: speech-to-text may now be set up
  // (or changed), so re-read the analysis. Only `stt_host` / `stt_insecure` are taken from it —
  // the text is unchanged, and re-running scheduleAnalyze would clear the
  // person's selection. Dropped if the text changed (a newer analysis owns it).
  let settingsWasOpen = false;
  $effect(() => {
    const settings = $settingsRoute !== null;
    untrack(() => {
      if (settingsWasOpen && !settings && open && analysis) void refreshSttHost();
      settingsWasOpen = settings;
    });
  });
  async function refreshSttHost() {
    const acct = get(currentAccount);
    const seq = analyzeSeq;
    if (!acct) return;
    try {
      const res = await invoke<IngestAnalysis>('analyze_ingest_sources', {
        accountId: acct,
        text: sourceText,
        isHtml: sourceMode === 'existing',
        excludeUuids: excludeUuids(),
      });
      if (seq === analyzeSeq && analysis) analysis = { ...analysis, stt_host: res.stt_host, stt_insecure: res.stt_insecure };
    } catch (e) {
      console.warn('analyze_ingest_sources failed — keeping the previous speech-to-text line', e);
    }
  }

  // After a new note exists (Extract or Ingest): navigate to where the
  // backend filed it, paint it from cache, refresh tags, select it
  // (openCreatedNote), and run the post-Extract suggestions (extract filing
  // spec Decision 8). A null `rootRequestId` means the person chose to save
  // without AI: no suggestions, ticked or not.
  async function showCreatedNote(acct: string, created: Parameters<typeof openCreatedNote>[1], rootRequestId: string | null) {
    retireCapture();
    const found = await openCreatedNote(acct, created);
    if (found && rootRequestId) {
      // Not awaited: the modal is closed and the note is saved — nobody
      // waits on either call (spec data flow).
      void runPostExtractSuggestions(acct, created, rootRequestId, suggestionOpts());
    }
  }

  // ── Runs as background AI jobs (spec 2026-12-14 §5.1) ───────────────────
  // Make note, Append and the link ingest are jobs: the queue runs the same
  // command body, and the job holds the input on disk. The dialog FOLLOWS
  // its job while open — `claimJob` keeps the store quiet, the dialog shows
  // the outcome as it always did — and closing lets go of it (`releaseRun`):
  // the run keeps going and the store announces it. Stop (`stop_ai_job`) is
  // the only thing that stops one. Action items is not a job: it ends in a
  // preview that must be reviewed, so it keeps today's close-cancels rule.

  // Bumped whenever the dialog lets go of a run, so an await that resumes
  // after a close (or a newer run) leaves the form alone.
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

  // The job whose unfinished end the dialog shows (failed, stopped, needs
  // you), and how to show its next end. A re-run from the dialog removes it,
  // and Allow retries it (ruling R27): the person has handled it here. It
  // stands only while the dialog still shows that end: the account it was
  // for is current and the message is the one it set (`shownFor`). Anything
  // that replaces the message (Action items' own error, a refill, a check)
  // ends it; so does an account switch, which clears it outright.
  type ShownJob = { id: string; accountId: string; message: string; settle: (row: AiJob | null) => Promise<void> };
  let shown: ShownJob | null = null;

  // The shown job, if the dialog still shows its end for `acct`.
  function shownFor(acct: string): ShownJob | null {
    if (!shown || shown.accountId !== acct || get(currentAccount) !== acct || shown.message !== errorMsg) return null;
    return shown;
  }

  // A job the dialog lets go of is still working only while queued or
  // running. One the store has not listed yet was only just recorded.
  function stillWorking(id: string): boolean {
    const row = get(aiJobs).get(id);
    return !row || row.state === 'queued' || row.state === 'running';
  }

  // The dialog stops following its job. A job still running keeps going:
  // say where to find it — unless it already finished while the dialog
  // held it, which the store then announces itself (`releaseJob`).
  function releaseRun() {
    followSeq++;
    const id = jobId;
    jobId = '';
    if (!id) return;
    if (!releaseJob(id) && stillWorking(id)) stillWorkingNotice();
  }

  // What the job list shows for this run.
  function jobLabel(): string {
    return extractJobLabel({
      ingesting,
      linkCount: selectedUrls.length,
      titleOverride,
      sourceNoteTitle: sourceMode === 'existing' ? sourceNote?.title ?? '' : null,
    });
  }

  function jobForm(acct: string): ExtractJobForm {
    return {
      sourceText,
      title: titleOverride,
      workflow,
      destination: destination === 'existing' && targetNote ? { accountId: acct, targetUuid: targetNote.uuid } : { accountId: acct },
      selectedUrls: [...selectedUrls],
      linkTicked: linkAfterExtract,
      sourceMode,
      ...(sourceMode === 'existing' && sourceNote ? { sourceNoteUuid: sourceNote.uuid } : {}),
    };
  }

  // Record the job, hand it the shared item (spec §5.1: the capture is
  // handled once the job holds it, so the share sheet does not come back),
  // follow it, and wait for its first ended or needs-you state. Null when
  // the dialog let go meanwhile: the store has the job then. A job the
  // dialog showed unfinished leaves the list: this run replaces it (R27).
  // `replacing`: the job end the dialog showed when the person pressed run
  // (`shownFor`, read before the press cleared the message).
  async function runAsJob(input: JobInput, form: ExtractJobForm, label: string, replacing: ShownJob | null, suggestLinks = form.linkTicked): Promise<AiJob | null> {
    const seq = followSeq;
    const capture = fromCapture;
    receiptRequestId = ''; // this run's own receipts, once its row arrives
    const id = await startAiJob(input, form, label, { suggestLinks });
    claimJob(id);
    retireCapture(capture);
    const replaced = replacing && replacing === shown && replacing.accountId === input.account_id ? replacing : null;
    shown = null;
    if (replaced) void removeAiJob(replaced.id).catch((e) => console.warn('remove_ai_job failed', e));
    if (seq !== followSeq || disposed) {
      // Closed while the job was being recorded: it runs on its own.
      working = false;
      if (!releaseJob(id) && stillWorking(id)) stillWorkingNotice();
      return null;
    }
    return follow(id, seq);
  }

  // Follow a recorded job until its first ended or needs-you state.
  async function follow(id: string, seq: number): Promise<AiJob | null> {
    jobId = id;
    working = false;
    let row: AiJob | null;
    try {
      row = await waitForJob(id);
    } catch {
      row = null; // removed from the jobs list meanwhile
    }
    if (seq !== followSeq || disposed) return null;
    if (row) receiptRequestId = row.request_id;
    return row;
  }

  // The dialog has shown this job's note itself: the store must not.
  function finishFollowing(id: string) {
    followSeq++;
    jobId = '';
    releaseJob(id, { shown: true });
  }

  // A job that ended without a note, shown where the command's error was.
  // Its message is the bare diagnosis (ruling R11), said as what did not
  // happen; the ingest's own sentences, a consent refusal and the
  // settings-changed stop are already plain and stay as they are, since the
  // offers under the error (Save without AI, Allow, the reader) read them.
  // `settle` shows the job's next end, should Allow retry it.
  function showUnfinished(row: AiJob | null, acct: string, settle: (row: AiJob | null) => Promise<void>) {
    const id = jobId;
    jobId = '';
    if (id) releaseJob(id, { shown: true });
    shown = null;
    if (!row || row.state === 'stopped') {
      errorMsg = '';
      if (row) shown = { id: row.id, accountId: acct, message: '', settle };
      return;
    }
    if (row.state === 'needs_user' && row.result_json) {
      try {
        lowConfidencePreview = JSON.parse(row.result_json) as LowConfidencePreview;
        previewJobId = row.id; // Keep or Discard answers this one
        errorMsg = '';
        return;
      } catch {
        // Not a preview after all: show the message.
      }
    }
    const msg = row.message ?? '';
    const plain = !msg || aiFailed(msg) || isConsentRefusal(msg) || needsJavascript(msg).length > 0 || msg === SETTINGS_CHANGED;
    errorMsg = plain ? msg || "Couldn't make the note." : failureText('make the note', msg);
    shown = { id: row.id, accountId: acct, message: errorMsg, settle };
    consentAccount = offerConsentFor(acct);
    // §7.3: pages that need JavaScript are offered the private reader.
    const needs = needsJavascript(msg);
    if (needs.length > 0) needsReader = [...needsReader, ...needs.filter((u) => !needsReader.includes(u))];
  }

  // Allow answered a job's consent refusal: try that same job again (R27,
  // as Studio does), instead of leaving it asking and starting another.
  async function retryShown(job: ShownJob) {
    shown = null;
    const seq = followSeq;
    working = true;
    errorMsg = '';
    receiptRequestId = '';
    claimJob(job.id);
    try {
      await retryAiJob(job.id);
    } catch (e) {
      releaseJob(job.id, { shown: true });
      working = false;
      if (seq === followSeq && !disposed) errorMsg = failureText('try again', e);
      return;
    }
    if (seq !== followSeq || disposed) {
      working = false;
      if (!releaseJob(job.id) && stillWorking(job.id)) stillWorkingNotice();
      return;
    }
    const row = await follow(job.id, seq);
    if (row) await job.settle(row);
  }

  async function extract(skipDuplicateCheck = false) {
    const acct = get(currentAccount);
    if (!acct) {
      errorMsg = 'No account selected.';
      return;
    }
    if (!sourceText.trim()) {
      errorMsg = 'Paste some source text first.';
      return;
    }
    // Pressing Make note settles the source: a TV answer still on its way is
    // forgotten (the stale guard drops it) and cancelled on the backend (R24).
    cancelTv();
    const replacing = shownFor(acct);
    working = true;
    errorMsg = '';
    duplicateWarnings = [];
    const generation = ++previewGeneration;
    if (effectiveWorkflow === 'action_items') previewAccount = acct;
    if (destination === 'existing' && !targetNote) {
      errorMsg = 'Pick a note to append to, or switch to "New note".';
      working = false;
      return;
    }
    if (sourceMode === 'existing' && !sourceNote) {
      errorMsg = 'Pick a source note, or switch to "Paste text".';
      working = false;
      return;
    }
    const seq = followSeq;

    if (!skipDuplicateCheck) {
      try {
        const excludeUuid = destination === 'existing' ? (targetNote?.uuid ?? null) : null;
        const warnings = await invoke<
          { url: string; existing_note_uuid: string; existing_note_title: string }[]
        >('check_duplicate_citations', { accountId: acct, sourceText, excludeUuid });
        if (seq !== followSeq) {
          working = false; // closed meanwhile: nothing was started
          return;
        }
        if (warnings.length > 0) {
          duplicateWarnings = warnings;
          working = false;
          return;
        }
      } catch (e) {
        // Dedup check is advisory — a transient failure must not block
        // extraction. Log and proceed as if no duplicates were found.
        console.warn('check_duplicate_citations failed — proceeding without dedup check', e);
        if (seq !== followSeq) {
          working = false;
          return;
        }
      }
    }

    if (effectiveWorkflow === 'action_items') {
      shown = null; // not a job: its outcome replaces what the dialog showed
      requestId = newRequestId();
      receiptRequestId = requestId;
      try {
        if (disposed || generation !== previewGeneration || get(currentAccount) !== acct) return;
        const result = await invoke<ActionItemsPreview>('preview_action_items', {
          accountId: acct, sourceText, sourceIncomplete, sourceUuid: sourceMode === 'existing' ? sourceNote?.uuid : null,
          targetUuid: destination === 'existing' ? targetNote?.uuid : null,
          titleOverride: titleOverride.trim() || null, requestId,
        });
        if (disposed || generation !== previewGeneration || get(currentAccount) !== acct) {
          void invoke('discard_action_items', { aiResultId: result.ai_result_id }).catch(() => {});
          return;
        }
        actionPreview = result;
      } catch (e) {
        const msg = String(e);
        // Cancel landed before any DB write — source still in the textarea.
        errorMsg = isCancelledError(msg) ? '' : msg;
        if (errorMsg) consentAccount = offerConsentFor(acct);
      } finally {
        working = false;
        requestId = '';
      }
      return;
    }

    const source = aiSourceFor(sourceMode, sourceNote);
    const form = jobForm(acct);
    const label = jobLabel();
    const workflowArg = effectiveWorkflow === 'extract' ? null : backendWorkflow(effectiveWorkflow as Exclude<ModalWorkflow, 'extract'>);
    // The JobInput carries the fields the commands took (`*Args`, snake_case).
    const target = destination === 'existing' ? targetNote : null;
    const input: JobInput = target
      ? workflowArg
        ? { kind: 'append_workflow', account_id: acct, workflow: workflowArg, target_uuid: target.uuid, source_text: sourceText, source }
        : { kind: 'append_extract', account_id: acct, target_uuid: target.uuid, source_text: sourceText, source }
      : workflowArg
        ? { kind: 'workflow', account_id: acct, workflow: workflowArg, source_text: sourceText, source, title_override: titleOverride.trim() || null }
        : { kind: 'extract', account_id: acct, source_text: sourceText, source, title_override: titleOverride.trim() || null };
    let row: AiJob | null;
    try {
      row = await runAsJob(input, form, label, replacing);
    } catch (e) {
      // The job was never recorded: the input is still in the form.
      working = false;
      if (seq === followSeq && !disposed) errorMsg = failureText('start the AI', e);
      return;
    }
    await settleExtract(row, acct, target);
  }

  // A Make note / Append job's end, as the command's answer was shown.
  async function settleExtract(row: AiJob | null, acct: string, target: Note | null) {
    if (!row) return;
    if (row.state !== 'done' || !row.result_uuid) {
      showUnfinished(row, acct, (next) => settleExtract(next, acct, target));
      return;
    }
    finishFollowing(row.id);
    void refreshUnreviewed([acct]); // R15: an AI write makes a note unreviewed with no remote-changed behind it.

    if (target) {
      // The target's own folder, captured before the form resets: the
      // note's body in the `notes` store won't reflect the append until the
      // re-read below.
      const targetLabel = target.label;
      const targetUuid = row.result_uuid;
      closeIntoResult(targetLabel);
      sourceText = '';
      titleOverride = '';
      targetNote = null;
      destination = 'new';
      // Navigate to wherever the target note lives (its own folder, not
      // necessarily wherever a new-note extract would land) and refresh
      // tags, mirroring the new-note path below.
      navigateToFolder(targetLabel);
      // The selectedFolder.set() inside navigateToFolder() is a no-op when
      // targetLabel already equals the current folder (Svelte's
      // safe_not_equal skips subscribers on an unchanged value) — the very
      // likely case when appending into a note in the folder the user is
      // already viewing.
      // Don't rely on the folder-watcher side effect alone: explicitly
      // re-fetch and merge this folder's rows so the `find()` below sees
      // the freshly-appended body_html instead of a stale snapshot.
      try {
        const cached = await invoke<Note[]>('list_cached_notes_in_folder', {
          accountId: acct,
          path: targetLabel,
        });
        notes.update((ns) => {
          const others = ns.filter(
            (n) => !(n.account_id === acct && n.label === targetLabel),
          );
          return [...others, ...cached];
        });
      } catch (e) {
        console.warn('post-append cache paint failed', e);
      }
      try {
        const rows = await invoke<{ uuid: string; tag: string }[]>(
          'list_note_tags',
          { accountId: acct },
        );
        setAccountNoteTags(acct, rows);
      } catch (e) {
        console.warn('post-append tag refresh failed', e);
      }
      const found = get(notes).find((n: Note) => n.account_id === acct && n.uuid === targetUuid);
      if (found) {
        selectedNote.set(found);
        indexUpsertOnSave(acct, null, found.id, found.label);
        // Not awaited, as in showCreatedNote: the dialog is closed, and
        // waiting would keep its next opening busy for the whole AI call.
        void runPostAppendLinks(acct, { uuid: targetUuid }, row.request_id, suggestionOpts());
      }
      return;
    }

    // Close + reset before navigation so the modal doesn't flash
    // while we repaint.
    closeIntoResult(row.result_label ?? '');
    sourceText = '';
    titleOverride = '';
    await showCreatedNote(acct, { uuid: row.result_uuid, label: row.result_label ?? '', copies: [] }, row.request_id);
  }

  function continueAnyway() {
    duplicateWarnings = [];
    extract(true);
  }

  // Privacy PR3: answering the refusal is the consent. Optimistic, with
  // rollback only while the user is still on that account and nothing newer
  // has been shown.
  async function allowAi() {
    const acct = consentAccount;
    if (!acct) return;
    const previous = errorMsg;
    // The job that asked, if the refusal came from one: Allow tries it again.
    const job = isConsentRefusal(previous) ? shownFor(acct) : null;
    errorMsg = '';
    consentAccount = '';
    try {
      await allowAiForAccount(acct);
    } catch (e) {
      if (!errorMsg && get(currentAccount) === acct) {
        errorMsg = `${previous}\nCould not allow AI for this account: ${e}`;
        consentAccount = acct;
      }
      return;
    }
    if (job && shown === job && get(currentAccount) === acct && !busy && !disposed) await retryShown(job);
  }

  // `mode` is set only by "Save the text without AI" (WITHOUT_AI); otherwise the
  // chosen workflow decides.
  async function ingest(mode?: IngestMode) {
    const acct = get(currentAccount);
    if (!acct || selectedUrls.length === 0) return;
    cancelTv(); // R24: see extract()
    const replacing = shownFor(acct);
    working = true;
    errorMsg = '';
    progressLog = [];
    const seq = followSeq;
    const input: JobInput = {
      kind: 'ingest',
      account_id: acct,
      urls: [...selectedUrls],
      context_text: analysis?.context_text ?? '',
      title_override: titleOverride.trim() || null,
      mode: mode ?? ingestModeFor(effectiveWorkflow, effectiveClean),
      source: aiSourceFor(sourceMode, sourceNote),
      // Sent only when ticked: absent means "use the platform's own transcript".
      ...(transcribeAudio ? { transcribe_audio: true } : {}),
      // Spec 2026-10-28 §5: links ticked under a source.
      ...(followedSend.length > 0 ? { followed: followedSend.map(({ url, from_url }) => ({ url, from_url })) } : {}),
      // D8: what the user pasted from comments Jodd cannot read.
      ...(pastedSend.length > 0 ? { pasted: pastedSend } : {}),
      // §7.3: pages the user opened in the private reader.
      ...(renderedSend.length > 0 ? { rendered: renderedSend } : {}),
      // R28: only the button says "without AI"; the mode alone cannot.
      ...(mode ? { without_ai: true } : {}),
    };
    let row: AiJob | null;
    try {
      // Saved without AI, it asks for no suggestions either (R26): they call
      // the AI, ticked or not.
      row = await runAsJob(input, jobForm(acct), jobLabel(), replacing, mode ? false : linkAfterExtract);
    } catch (e) {
      working = false;
      if (seq === followSeq && !disposed) errorMsg = failureText('start the AI', e);
      return;
    }
    await settleIngest(row, acct, mode);
  }

  // A link ingest job's end, as the command's answer was shown.
  async function settleIngest(row: AiJob | null, acct: string, mode: IngestMode | undefined) {
    if (!row) return;
    progressLog = [];
    if (row.state !== 'done' || !row.result_uuid) {
      showUnfinished(row, acct, (next) => settleIngest(next, acct, mode));
      return;
    }
    finishFollowing(row.id);
    void refreshUnreviewed([acct]); // R15: an AI write makes a note unreviewed with no remote-changed behind it.
    const label = row.result_label ?? '';
    closeIntoResult(label);
    resetForm();
    // Spec 2026-11-19 §5.2: say which saved copies were reused, checked or
    // fetched again — the notices the job recorded with its note (R25). A
    // row from before they were recorded has only the folders to repaint.
    const notices = noticesOf(row);
    showToastLines(copyNoticeLines(notices));
    const copies = notices.length > 0 ? notices : copiesOf(row);
    await showCreatedNote(acct, { uuid: row.result_uuid, label, copies }, mode ? null : row.request_id);
  }

  // Stop: the only thing that stops a job (spec §5.1). Optimistic, like
  // every Stop: the job's own settle brings the dialog back to idle.
  function stopRun() {
    if (jobId) void stopAiJob(jobId).catch((e) => console.warn('stop_ai_job failed', e));
    else void cancelInFlight();
  }

  // Cancel the in-flight Action items preview, if any — the one run here
  // that is not a job. Best-effort: a stale request_id (already finished)
  // just returns Ok(false) on the backend.
  async function cancelInFlight() {
    if (effectiveWorkflow === 'action_items') previewGeneration++;
    if (!working || !requestId) return;
    try {
      await invoke('cancel_extraction', { requestId });
    } catch (e) {
      console.warn('cancel_extraction invoke failed', e);
    }
  }

  // Every Modal close path (Esc, backdrop, ✕/‹, Android Back) asks this
  // first. A job closes at once and keeps going (`onModalClose` lets go of
  // it). Any other step in flight (the Action items preview, a save) is
  // cancelled and keeps the modal, as before.
  function beforeClose(): boolean {
    if (jobId || !busy) return true;
    void cancelInFlight();
    return false;
  }

  // The person's own unsaved input: typed or picked source text, a typed
  // title, or a generated meeting-actions preview. What a capture handed over
  // is not (`pristine`). Closing with any of it asks first.
  // While a job runs it holds the text (spec §5.1): closing loses nothing.
  const dirty = $derived(
    !jobId &&
    ((sourceText.trim() !== '' && sourceText !== pristine.text) ||
      (titleOverride.trim() !== '' && titleOverride !== pristine.title) ||
      !!actionPreview),
  );

  let modal: { closeInto(pane: Pane, title?: string): boolean; requestClose(): Promise<boolean> } | undefined = $state();
  // Set only while closeInto runs, so onModalClose knows the success path
  // resets what it owns (it keeps the workflow, as before).
  let closingInto = false;

  function onModalClose() {
    open = false;
    releaseRun();
    if (!closingInto) resetForm();
  }

  // A finished run shows its note: the modal closes INTO that destination
  // (Modal.closeInto — never a plain close followed by navigation). Filed in
  // another folder, the run lands on that folder's list first (App's folder
  // watcher would push it anyway) and App's selection watcher opens the note
  // over it; in the folder already shown, it opens the note directly.
  function closeIntoResult(label: string) {
    const pane: Pane = get(selectedFolder) === label ? 'note' : 'list';
    closingInto = true;
    try {
      // Landing on the list: name it (the folder the run filed into) for the
      // Back label of the note App then opens over it.
      if (!modal?.closeInto(pane, pane === 'list' ? viewName(null, label, '') : undefined)) open = false;
    } finally {
      closingInto = false;
    }
  }

  const primaryLabel = $derived(
    busy
      ? 'Working…'
      : ingesting
        ? `Make note from ${selectedUrls.length + followedSend.length} ${selectedUrls.length + followedSend.length === 1 ? 'link' : 'links'}`
        : effectiveWorkflow === 'action_items'
          ? 'Preview action items'
          : destination === 'existing'
            ? 'Append'
            : 'Make note',
  );
</script>

{#if open}
  <Modal
    bind:this={modal}
    title={DIALOG_TITLE}
    size="lg"
    {dirty}
    onbeforeclose={beforeClose}
    onclose={onModalClose}
    primary={actionPreview
      ? undefined
      : {
          label: primaryLabel,
          onclick: () => (ingesting ? ingest() : extract()),
          disabled: !sourceText.trim() || (destination === 'existing' && !targetNote) || (sourceMode === 'existing' && !sourceNote) || sourceHidden,
          busy,
        }}
    footer={busy ? cancelRun : canSaveAsIs && !phonePage ? saveAsIsButton : undefined}
    headerActions={!busy && canSaveAsIs && phonePage ? saveAsIsButton : undefined}
  >
    {#if actionPreview}
      <ActionItemsReview preview={actionPreview} {busy} onapply={applyActions} ondiscard={discardPreview} />
    {:else}
    <!-- Spec 2026-10-28 §7: what a person decides, in the order they decide
         it — where it goes (said, not asked), what to make, from what, then
         the options for that. "Add to" comes last and only when it is a
         real choice. -->
    <p class="hint destination-line">{destinationLine}</p>
    <!-- The account is part of "where it goes", as on the Share to Jodd
         sheet; only when there is a choice to make. -->
    {#if accountTargets.length > 1}
      <label class="account-picker">
        Account
        <select
          value={accountIsTarget ? $currentAccount : ''}
          onchange={(e) => pickAccount(e.currentTarget.value)}
          disabled={busy}
        >
          {#if !accountIsTarget}<option value="" disabled>Choose an account</option>{/if}
          {#each accountTargets as a (a.id)}
            <option value={a.id}>{accountWithBackend(a)}</option>
          {/each}
        </select>
      </label>
    {/if}

    <ExtractWorkflowSelector
      {effectiveWorkflow}
      {ingesting}
      {busy}
      {keywordsHint}
      {effectiveClean}
      bind:sourceIncomplete
      onSelect={setWorkflow}
      onCleanChange={(v) => (cleanTranscript = v)}
    >
      {#if sourceMode === 'paste'}
        {#if tvAsking}
          <p class="tv-asking" role="status">
            <span>Asking {tvAsking}…</span>
            <button type="button" class="link-button" onclick={cancelTv}>Cancel</button>
          </p>
        {/if}
        {#if tvCandidates.length > 0}
          <ul class="tv-picker" aria-label="Which TV?">
            {#each tvCandidates as c (c.tv_id)}
              <li>
                <button type="button" onclick={() => pickTvCandidate(c)}>
                  {c.label}{#if c.watched_label} · {c.watched_label}{/if}
                </button>
              </li>
            {/each}
          </ul>
        {/if}
        <label>
          Source
          <textarea
            bind:value={sourceText}
            rows="12"
            disabled={busy}
            placeholder="Paste text or links…"
          ></textarea>
        </label>
        <div class="source-actions">
          <button type="button" class="link-button" onclick={() => setSourceMode('existing')} disabled={busy}>Use an existing note instead</button>
          <PdfImportControl
            {busy}
            onExtracted={(text, suggestedTitle) => {
              sourceText = text;
              if (!titleOverride.trim()) titleOverride = suggestedTitle;
            }}
          />
        </div>
        <ExtractInputRouter
          {open}
          {sourceMode}
          accountId={$currentAccount}
          {sourceText}
          {busy}
          onSearchNotes={searchNotesFromRouter}
          onSaveAsIs={() => void saveAsIs()}
        />
      {:else}
        <NoteSearchPicker
          label="Source note"
          pickedPrefix="Source:"
          accountId={$currentAccount}
          {busy}
          bind:selected={sourceNote}
          onSelect={(note) => {
            if (note) sourceText = note.body_html;
          }}
        />
        {#if sourceHidden}<p class="error">{AI_HIDDEN_HINT}</p>{/if}
        <button type="button" class="link-button" onclick={() => setSourceMode('paste')} disabled={busy}>Paste text instead</button>
      {/if}

      <IngestSourcesSection
        bind:this={ingestSection}
        {open}
        {analysis}
        {destination}
        {sourceMode}
        {sourceNote}
        {busy}
        {ingesting}
        {offerOwnTranscription}
        {progressLog}
        bind:selectedUrls
        bind:followed
        bind:pasted
        bind:rendered
        bind:needsReader
        bind:transcribeMyself
        getAnalyzeSeq={() => analyzeSeq}
        {excludeUuids}
        onClearError={() => { errorMsg = ''; }}
        onError={(msg, acct) => {
          errorMsg = msg;
          consentAccount = offerConsentFor(acct);
        }}
      />
    </ExtractWorkflowSelector>

    {#if canSaveAsIs && linkDetails.length}
      <section class="link-details" aria-label="Video details">
        <h3>{saveAsIsLabel} also keeps</h3>
        <ul>
          {#each linkDetails as line (line)}<li>{line}</li>{/each}
        </ul>
      </section>
    {/if}

    {#if destination === 'new'}
      <label>
        Title (optional)
        <input
          type="text"
          bind:value={titleOverride}
          disabled={busy}
          placeholder="Made from the result"
        />
      </label>
    {/if}

    <!-- Shown even while ticked links will run: AI reading a link always
         makes a new note, but "Add link" adds the source as it is to a note
         the person picks — a running watch list from What's on my TV. -->
    <div class="add-to">
      <span class="field-heading" id="add-to-heading">Add to</span>
      <div class="destination-toggle" role="radiogroup" aria-labelledby="add-to-heading">
        <button
          type="button"
          class:active={destination === 'new'}
          disabled={busy}
          onclick={() => setDestination('new')}
        >New note</button>
        <button
          type="button"
          class:active={destination === 'existing'}
          disabled={busy}
          onclick={() => setDestination('existing')}
        >Existing note…</button>
      </div>
    </div>
    {#if destination === 'existing'}
      <NoteSearchPicker
        label="Target note"
        pickedPrefix="Appending to:"
        accountId={$currentAccount}
        {busy}
        bind:selected={targetNote}
      />
    {/if}

    {#if secondaryLlmPolicy !== 'off'}
      <label class="incomplete-source link-after-extract">
        <input type="checkbox" bind:checked={linkAfterExtract} disabled={busy} />
        Link into wiki after extract (uses one additional LLM call)
      </label>
    {/if}

    {#if lowConfidencePreview}
      <LowConfidencePreviewCard
        preview={lowConfidencePreview}
        {busy}
        onConfirm={() => void confirmLowConfidence()}
        onDiscard={discardLowConfidence}
      />
    {/if}

    {#if duplicateWarnings.length > 0}
      <div class="dup-warning">
        {#each duplicateWarnings as w (w.url)}
          <p>
            Already used <strong>{w.url}</strong> in
            <em>{w.existing_note_title}</em>.
          </p>
        {/each}
        <button type="button" onclick={continueAnyway}>Continue anyway</button>
      </div>
    {/if}

    {/if}
    {#if errorMsg}
      <div class="error">{errorMsg}</div>
    {/if}
    {#if !busy && selectedUrls.length > 0 && aiFailed(errorMsg)}
      <div class="ai-failed">
        <p>Nothing is wrong with the link. Save what Jodd read from it, without AI?</p>
        <button type="button" onclick={() => void ingest(WITHOUT_AI)}>Save the text without AI</button>
      </div>
    {/if}
    {#if consentAccount && isConsentRefusal(errorMsg)}
      <button type="button" onclick={allowAi}>{allowAiLabel(accountDisplayById($accounts, consentAccount))}</button>
    {/if}

    <AiReceipts requestId={receiptRequestId} />
  </Modal>
{/if}

<!-- While a run is in flight: Stop stops it (a job through stop_ai_job, the
     Action items preview through cancel_extraction); the source stays for a
     retry. Idle, the Modal header close button is the close control. -->
{#snippet saveAsIsButton()}
  <button type="button" class="cancel-run save-as-is" class:in-head={phonePage} title="No AI — the text and links as they are" onclick={() => void saveAsIs()}>{saveAsIsLabel}</button>
{/snippet}

{#snippet cancelRun()}
  <button type="button" class="cancel-run" onclick={stopRun}>Stop</button>
  {#if jobId}
    <!-- Spec 2026-12-14 §5.1: the same close as the header's close button — the job keeps going. -->
    <button type="button" class="cancel-run keep-going" onclick={() => void modal?.requestClose()}>Keep going in background</button>
  {/if}
{/snippet}

{#if linkSuggestionsOpen}
  <LinkSuggestionsModal
    accountId={$currentAccount ?? ''}
    {proposedAppends}
    onClose={() => { linkSuggestionsOpen = false; proposedAppends = []; }}
  />
{/if}

<style>
  .incomplete-source { display: flex; align-items: center; gap: var(--space-2); }
  .incomplete-source input[type='checkbox'] { width: auto; flex: none; }
  .hint { color: var(--text-muted); font-size: var(--size); margin: 0 0 16px; }
  /* Spec 2026-10-28 §7: a heading over each choice, one line under it. */
  .field-heading { margin: 0 0 var(--space-1-5); font-size: var(--size); color: var(--text-secondary); }
  /* Under the destination line it belongs to; the hint's own 16px gap is
     taken back so the two read as one. */
  .account-picker { margin: -8px 0 16px; }
  .account-picker select {
    display: block;
    width: 100%;
    margin-top: var(--space-1-5);
    font-size: var(--size);
    line-height: var(--leading);
    padding: 5px 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface-editor);
    color: var(--text);
  }
  .add-to { margin: var(--space-3) 0 0; }
  .link-button {
    background: none;
    border: none;
    padding: 0;
    margin: 0 0 var(--space-2);
    color: var(--accent-action);
    font: inherit;
    font-size: var(--size-sm);
    text-decoration: underline;
    cursor: pointer;
  }
  .link-button:disabled { color: var(--text-muted); cursor: default; }
  label { display: block; margin: 12px 0; font-size: var(--size); color: var(--text-secondary); }
  .destination-toggle {
    display: flex;
    gap: 8px;
    margin: 12px 0;
  }
  .destination-toggle button {
    flex: 1;
    padding: 8px;
    font-size: var(--size-sm);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-panel);
    cursor: pointer;
  }
  .destination-toggle button.active {
    border-color: var(--accent-action);
    background: var(--accent-wash);
    font-weight: var(--weight-semibold);
  }
  /* "What's on my TV": the asking line and the which-TV picker. */
  .tv-asking {
    display: flex;
    align-items: baseline;
    gap: var(--space-3);
    margin: 0 0 var(--space-2);
    color: var(--text-muted);
    font-size: var(--size-sm);
  }
  .tv-asking .link-button { margin: 0; }
  .tv-picker {
    list-style: none;
    margin: 0 0 var(--space-2);
    padding: 0;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
  }
  .tv-picker li button {
    display: block;
    width: 100%;
    text-align: left;
    padding: 8px;
    background: none;
    border: none;
    color: var(--text);
    cursor: pointer;
    font-size: var(--size-sm);
    line-height: var(--leading);
  }
  .tv-picker li button:hover { background: var(--surface-hover); }
  textarea, input {
    width: 100%; padding: 8px; font: inherit; box-sizing: border-box;
    margin-top: 4px;
    /* Stated, never inherited: the UA stylesheet beats inheritance for form
       controls, so an unset background is the UA's white regardless of theme —
       measured 1.25:1 against --text in dark mode. */
    background: var(--surface-panel);
    color: var(--text);
  }
  textarea { font-family: var(--font-mono); font-size: var(--size-sm); }
  .error {
    color: var(--danger); padding: 8px; background: var(--danger-wash); border-radius: var(--radius-sm);
    margin: 12px 0; white-space: pre-wrap;
  }
  .ai-failed { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; margin: -4px 0 12px; }
  .ai-failed p { margin: 0; flex: 1 1 16rem; }
  .dup-warning {
    color: var(--accent-action); padding: 8px; background: var(--warn-wash); border-radius: var(--radius-sm);
    margin: 12px 0;
  }
  .dup-warning p { margin: 0 0 6px; }
  .dup-warning button {
    background: var(--surface-panel); border: 1px solid var(--accent); border-radius: var(--radius-sm);
    padding: 4px 10px; cursor: pointer;
  }
  .cancel-run {
    font: inherit; font-size: var(--size-sm); color: var(--text); cursor: pointer;
    padding: var(--space-1) var(--space-3); border-radius: var(--radius);
    border: 1px solid var(--border); background: var(--surface-panel);
  }
  .cancel-run:hover { background: var(--surface-hover); }
  /* In a phone page's header, beside Make note: touch-sized, one line. */
  .save-as-is.in-head { min-height: var(--touch-target); white-space: nowrap; }
  .link-details { margin: 12px 0; font-size: var(--size-sm); color: var(--text-muted); }
  .link-details h3 { margin: 0 0 4px; font-size: var(--size-sm); font-weight: var(--weight-semibold); }
  .link-details ul { margin: 0; padding-left: 1.2em; }
  .link-details li { white-space: pre-line; overflow-wrap: anywhere; }
  .source-actions { display: flex; flex-wrap: wrap; gap: var(--space-3); margin-bottom: var(--space-2); }
</style>
