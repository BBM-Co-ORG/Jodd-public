<script lang="ts">
  import { onDestroy, untrack } from 'svelte';
  import { get } from 'svelte/store';
  import { invoke } from '@tauri-apps/api/core';
  import { currentAccount } from '../stores/notes';
  import { settingsRoute } from '../stores/ui';
  import { aiSourceFor } from '../stores/aiScope';
  import { isAndroid } from '../stores/platform';
  import type {
    Note,
    IngestAnalysis,
    FollowedLink,
    LinkDiscovery,
    LinkPick,
    LinkSettings,
    RenderedSource,
  } from '../types';
  import {
    MAX_URLS_PER_INGEST,
    sourceKindLabel,
    closedName,
    toggleUrl,
    MAX_FOLLOWED_TOTAL,
    CANDIDATES_SHOWN_FIRST,
    initialFollowed,
    isFollowed,
    toggleFollowed,
    followedToSend,
    anyFollowedClip,
    skippedSummary,
    shortUrl,
    PASTE_DEBOUNCE_MS,
    refollowPasted,
    autoFollowed,
    applyPicks,
  } from '../ingestSources';
  import {
    newRequestId,
    type Destination,
    type SourceMode,
    type DiscoveryState,
    type RenderState,
  } from '../extract/helpers';

  let {
    open,
    analysis,
    destination,
    sourceMode,
    sourceNote,
    busy,
    ingesting,
    offerOwnTranscription,
    progressLog,
    selectedUrls = $bindable<string[]>([]),
    followed = $bindable<FollowedLink[]>([]),
    pasted = $bindable<Record<string, string>>({}),
    rendered = $bindable<Record<string, RenderState>>({}),
    needsReader = $bindable<string[]>([]),
    transcribeMyself = $bindable(false),
    getAnalyzeSeq,
    excludeUuids,
    onClearError,
    onError,
  }: {
    open: boolean;
    analysis: IngestAnalysis | null;
    destination: Destination;
    sourceMode: SourceMode;
    sourceNote: Note | null;
    busy: boolean;
    ingesting: boolean;
    offerOwnTranscription: boolean;
    progressLog: string[];
    selectedUrls: string[];
    followed: FollowedLink[];
    pasted: Record<string, string>;
    rendered: Record<string, RenderState>;
    needsReader: string[];
    transcribeMyself: boolean;
    getAnalyzeSeq: () => number;
    excludeUuids: () => string[];
    onClearError: () => void;
    onError: (msg: string, accountId: string) => void;
  } = $props();

  let discoveries = $state<Record<string, DiscoveryState>>({});
  let pastedFinds = $state<Record<string, LinkDiscovery>>({});
  const pasteTimers: Record<string, ReturnType<typeof setTimeout>> = {};
  const pasteSeq: Record<string, number> = {};

  // Spec 2026-10-28 Phase 3. Auto-follow (D2) is per account, read from
  // Settings › Links each time the modal opens (a file, never the keychain).
  let linkSettings = $state<LinkSettings | null>(null);
  const autoFollow = $derived(
    !!$currentAccount &&
      Array.isArray(linkSettings?.auto_follow) &&
      linkSettings.auto_follow.includes($currentAccount),
  );
  $effect(() => {
    if (!open) return;
    let live = true;
    invoke<LinkSettings>('get_link_settings')
      .then((s) => { if (live) linkSettings = s; })
      .catch(() => {});
    return () => { live = false; };
  });

  // What a source's links were, per account and URL, for the modal's life:
  // editing the text re-runs the analysis, and the same page is not read twice.
  const discoveryCache = new Map<string, LinkDiscovery>();
  // "Let AI choose" (§5.4): per source, the run in flight; per link, the AI's reason.
  let picking = $state<Record<string, string>>({});
  let aiWhy = $state<Record<string, string>>({});

  const supportedCount = $derived(analysis ? analysis.sources.filter((s) => s.supported).length : 0);
  const followedSend = $derived(destination === 'new' ? followedToSend(followed, selectedUrls) : []);
  const mayTranscribe = $derived(
    ingesting &&
      ((!!analysis && analysis.sources.some((s) => selectedUrls.includes(s.url) && s.may_transcribe)) ||
        anyFollowedClip(followedSend)),
  );
  const sttHost = $derived(analysis?.stt_host ?? null);
  const sttInsecure = $derived(analysis?.stt_insecure ?? false);

  // Drop every "Find links" result and tick, cancelling any still reading.
  // Runs inside the analysis $effect: the read is untracked, or writing
  // `discoveries` would re-run that effect forever.
  export function clearFollowed() {
    for (const d of untrack(() => Object.values(discoveries))) {
      if (d.status === 'loading') void invoke('cancel_extraction', { requestId: d.requestId }).catch(() => {});
    }
    for (const reqId of untrack(() => Object.values(picking))) {
      void invoke('cancel_extraction', { requestId: reqId }).catch(() => {});
    }
    discoveries = {};
    followed = [];
    pastedFinds = {};
    picking = {};
    aiWhy = {};
  }

  // Drop the private-reader offers and results, cancelling a read in progress.
  // Untracked for the same reason as `clearFollowed`.
  export function clearRendered() {
    for (const r of untrack(() => Object.values(rendered))) {
      if (r.status === 'loading') void invoke('cancel_extraction', { requestId: r.requestId }).catch(() => {});
    }
    rendered = {};
    needsReader = [];
  }

  /** Called by LessonExtractModal once `analyze_ingest_sources` resolves. */
  export function onAnalysisReady(res: IngestAnalysis, nextSelectedUrls: string[]) {
    // D2: with auto-follow on, the selected sources are read for links
    // straight away (from the cache when this text was read before).
    if (autoFollow) {
      for (const u of nextSelectedUrls) void findLinks(u, true, res);
    }
    // Pastes outlive the text change; their links were cleared with it.
    for (const u of Object.keys(pasted)) {
      if (pasted[u].trim() && res.sources.some((s) => s.url === u)) void rankPasted(u, res);
    }
  }

  onDestroy(() => {
    for (const t of Object.values(pasteTimers)) clearTimeout(t);
    clearFollowed();
    clearRendered();
  });

  // "Open in a private reader": a hidden window that keeps nothing renders the
  // page; the next "Make note" reads it from there instead of fetching again.
  async function openInReader(url: string) {
    if (rendered[url]?.status === 'loading') return;
    const seq = getAnalyzeSeq();
    const reqId = newRequestId();
    rendered = { ...rendered, [url]: { status: 'loading', requestId: reqId } };
    const current = () => {
      const r = rendered[url];
      return seq === getAnalyzeSeq() && r?.status === 'loading' && r.requestId === reqId;
    };
    try {
      const r = await invoke<RenderedSource>('render_source_for_ingest', { url, requestId: reqId });
      if (!current()) return;
      rendered = { ...rendered, [url]: { status: 'done', title: r.title, words: r.words } };
    } catch (e) {
      if (!current()) return;
      const msg = String(e);
      if (msg === 'cancelled') {
        const { [url]: _gone, ...rest } = rendered;
        rendered = rest;
      } else {
        rendered = { ...rendered, [url]: { status: 'error', error: msg } };
      }
    }
  }

  function onPaste(url: string, text: string) {
    pasted = { ...pasted, [url]: text };
    clearTimeout(pasteTimers[url]);
    pasteTimers[url] = setTimeout(() => void rankPasted(url), PASTE_DEBOUNCE_MS);
  }

  // The links in a paste box, ranked by the backend (no network); pasted
  // links arrive ticked (D8). The newest call per box wins.
  async function rankPasted(url: string, activeAnalysis: IngestAnalysis | null = analysis) {
    const acct = get(currentAccount);
    if (!acct) return;
    const text = pasted[url] ?? '';
    const seq = (pasteSeq[url] = (pasteSeq[url] ?? 0) + 1);
    const aSeq = getAnalyzeSeq();
    const previous = pastedFinds[url] ?? null;
    if (!text.trim()) {
      followed = refollowPasted(followed, previous, { url, title: null, candidates: [], not_shown: 0, skipped: [] }, url);
      const { [url]: _gone, ...rest } = pastedFinds;
      pastedFinds = rest;
      return;
    }
    const mine = new Set((previous?.candidates ?? []).map((c) => c.url));
    try {
      const data = await invoke<LinkDiscovery>('pasted_link_candidates', {
        accountId: acct,
        fromUrl: url,
        text,
        excludeUrls: [
          ...(activeAnalysis?.sources.map((s) => s.url) ?? []),
          ...followed.filter((f) => !mine.has(f.url)).map((f) => f.url),
        ],
        excludeUuids: excludeUuids(),
      });
      if (seq !== pasteSeq[url] || aSeq !== getAnalyzeSeq()) return;
      followed = refollowPasted(followed, pastedFinds[url] ?? null, data, url);
      pastedFinds = { ...pastedFinds, [url]: data };
    } catch (e) {
      console.warn('pasted_link_candidates failed — the paste is still sent with the ingest', e);
    }
  }

  // "Find links" (D2): read the source for the links inside it. Nothing it
  // finds is fetched until the user ingests; the best arrive ticked, in the
  // same turn as the list that shows them (gotcha #28).
  async function findLinks(url: string, auto = false, activeAnalysis: IngestAnalysis | null = analysis) {
    const acct = get(currentAccount);
    if (!acct) return;
    const tick = (data: LinkDiscovery) =>
      auto && linkSettings && typeof linkSettings.auto_follow_max === 'number'
        ? autoFollowed(followed, data, url, linkSettings.auto_follow_max, linkSettings.auto_follow_min_score)
        : initialFollowed(followed, data, url);
    const cached = discoveryCache.get(`${acct}|${url}`);
    if (cached) {
      discoveries = { ...discoveries, [url]: { status: 'done', data: cached, showAll: false } };
      followed = tick(cached);
      return;
    }
    const seq = getAnalyzeSeq();
    const reqId = newRequestId();
    discoveries = { ...discoveries, [url]: { status: 'loading', requestId: reqId } };
    const current = () => {
      const d = discoveries[url];
      return seq === getAnalyzeSeq() && d?.status === 'loading' && d.requestId === reqId;
    };
    try {
      const data = await invoke<LinkDiscovery>('discover_link_candidates', {
        accountId: acct,
        url,
        excludeUrls: [...(activeAnalysis?.sources.map((s) => s.url) ?? []), ...followed.map((f) => f.url)],
        excludeUuids: excludeUuids(),
        requestId: reqId,
      });
      if (!current()) return;
      discoveryCache.set(`${acct}|${url}`, data);
      discoveries = { ...discoveries, [url]: { status: 'done', data, showAll: false } };
      followed = tick(data);
    } catch (e) {
      if (!current()) return;
      const msg = String(e);
      if (msg === 'cancelled') {
        const { [url]: _gone, ...rest } = discoveries;
        discoveries = rest;
      } else {
        discoveries = { ...discoveries, [url]: { status: 'error', error: msg } };
      }
    }
  }

  // "Let AI choose" (§5.4): the account's AI re-ticks this source's list.
  // Same gates as any AI call (consent, hidden folders, masking); a refusal
  // offers the Allow button like Make note does.
  async function pickWithAi(url: string, data: LinkDiscovery) {
    const acct = get(currentAccount);
    if (!acct || picking[url]) return;
    const seq = getAnalyzeSeq();
    const reqId = newRequestId();
    picking = { ...picking, [url]: reqId };
    onClearError();
    try {
      const picks = await invoke<LinkPick[]>('pick_link_candidates', {
        accountId: acct,
        pageUrl: url,
        pageTitle: data.title,
        contextText: analysis?.context_text ?? '',
        candidates: data.candidates.map((c) => ({ url: c.url, anchor: c.anchor, context: c.context })),
        requestId: reqId,
        source: aiSourceFor(sourceMode, sourceNote),
      });
      if (seq !== getAnalyzeSeq() || picking[url] !== reqId) return;
      followed = applyPicks(followed, data, url, picks);
      aiWhy = { ...aiWhy, ...Object.fromEntries(picks.map((p) => [p.url, p.why])) };
    } catch (e) {
      if (seq !== getAnalyzeSeq() || picking[url] !== reqId) return;
      const msg = String(e);
      if (msg !== 'cancelled') {
        onError(msg, acct);
      }
    } finally {
      if (picking[url] === reqId) {
        const { [url]: _done, ...rest } = picking;
        picking = rest;
      }
    }
  }

  function showAllCandidates(url: string) {
    const d = discoveries[url];
    if (d?.status === 'done') discoveries = { ...discoveries, [url]: { ...d, showAll: true } };
  }

  // The "set it up in Settings" link opens Settings › Speech to text. Settings
  // is a Modal opened later, so it stacks ON TOP of this one (and owns the
  // next Android Back); nothing here is closed or reset — the links the
  // person pasted are what they are about to ingest.
  function openAppSettings() {
    settingsRoute.set('speech');
  }
</script>

<!-- Spec 2026-10-28 §5: the links inside one source, as a pick list.
     Depth 2 is a "Find links" on a ticked candidate; there is no depth 3 (D3). -->
{#snippet candidateList(data: LinkDiscovery, url: string, depth: number, showAll: boolean, onShowAll: () => void, allowAi: boolean)}
  {@const shown = showAll ? data.candidates : data.candidates.slice(0, CANDIDATES_SHOWN_FIRST)}
  <div class="followed-links" aria-label={`Links found in ${shortUrl(url)}`}>
    {#if data.candidates.length === 0}
      <p class="ingest-note">No links worth following.</p>
    {/if}
    <ul class="source-list candidate-list">
      {#each shown as c (c.url)}
        <li>
          <label class="source-row candidate-row">
            <input
              type="checkbox"
              checked={isFollowed(followed, c.url)}
              disabled={busy || (!isFollowed(followed, c.url) && followed.length >= MAX_FOLLOWED_TOTAL)}
              onchange={() => (followed = toggleFollowed(followed, c, url))}
            />
            <span class="source-kind">{sourceKindLabel(c.kind)}</span>
            <span class="candidate-anchor">{c.anchor}</span>
            <span class="source-url">{shortUrl(c.url)}</span>
            {#if c.duplicate_owner}
              <span class="dup-badge">already in “{c.duplicate_owner.title}”</span>
            {/if}
          </label>
          {#if aiWhy[c.url] && isFollowed(followed, c.url)}
            <p class="candidate-why ai-why">AI: {aiWhy[c.url]}</p>
          {:else if c.reasons.length > 0}
            <p class="candidate-why">{c.reasons.join(' · ')}</p>
          {/if}
          {#if depth < 2 && isFollowed(followed, c.url)}
            {@render linkFinder(c.url, depth + 1)}
          {/if}
        </li>
      {/each}
    </ul>
    {#if allowAi && data.candidates.length > 1}
      <button type="button" class="settings-link ai-pick" disabled={busy || !!picking[url]} onclick={() => pickWithAi(url, data)}>
        {picking[url] ? 'AI is choosing…' : 'Let AI choose'}
      </button>
    {/if}
    {#if !showAll && data.candidates.length > CANDIDATES_SHOWN_FIRST}
      <button type="button" class="settings-link" onclick={onShowAll}>
        Show {data.candidates.length - CANDIDATES_SHOWN_FIRST} more
      </button>
    {/if}
    {#if data.not_shown > 0}
      <p class="ingest-note">{data.not_shown} lower-ranked links not listed.</p>
    {/if}
    {#if skippedSummary(data)}
      <p class="ingest-note skipped-line">{skippedSummary(data)}</p>
    {/if}
  </div>
{/snippet}

{#snippet linkFinder(url: string, depth: number)}
  {@const d = discoveries[url]}
  {#if !d}
    <button type="button" class="find-links" disabled={busy} onclick={() => findLinks(url)}>Find links</button>
  {:else if d.status === 'loading'}
    <p class="ingest-note finding">Finding links…</p>
  {:else if d.status === 'error'}
    <p class="ingest-note">
      Could not read its links: {d.error}
      <button type="button" class="settings-link" disabled={busy} onclick={() => findLinks(url)}>Try again</button>
    </p>
  {:else}
    {@render candidateList(d.data, url, depth, d.showAll, () => showAllCandidates(url), true)}
  {/if}
{/snippet}

{#if analysis && supportedCount > 0}
  <section class="ingest-sources" aria-label="Sources from links">
    <h3>Sources from links</h3>
    {#if destination === 'existing'}
      <p class="ingest-note">AI reads links into a new note only. “Add link” adds them to this note as they are.</p>
    {:else if supportedCount > MAX_URLS_PER_INGEST}
      <p class="ingest-note">At most {MAX_URLS_PER_INGEST} links can be used at once.</p>
    {/if}
    <ul class="source-list">
      {#each analysis.sources as s (s.url)}
        <li>
          <label class="source-row">
            <input
              type="checkbox"
              checked={selectedUrls.includes(s.url)}
              disabled={busy || !s.supported || destination === 'existing'}
              onchange={() => {
                const was = selectedUrls.includes(s.url);
                selectedUrls = toggleUrl(selectedUrls, s.url);
                // D2: a source ticked with auto-follow on is read for links too.
                if (!was && autoFollow && selectedUrls.includes(s.url) && !discoveries[s.url]) void findLinks(s.url, true);
              }}
            />
            <span class="source-kind">{sourceKindLabel(s.kind)}</span>
            <span class="source-url">{s.url}</span>
            {#if s.duplicate_owner}
              <span class="dup-badge">already in “{s.duplicate_owner.title}”</span>
            {/if}
            {#if s.reason}
              <span class="source-reason">{s.reason}</span>
            {/if}
          </label>
          {#if s.supported && destination === 'new'}
            {@render linkFinder(s.url, 1)}
          {/if}
          {#if s.supported && s.comments_closed && destination === 'new'}
            <details class="paste-comments" open={!!pasted[s.url]}>
              <summary>Add what's in the comments</summary>
              <p class="ingest-note">
                {closedName(s)} shows comments only to signed-in users, and Jodd never signs in for you. Paste anything
                useful from them — a link or the text.
              </p>
              <textarea
                class="paste-box"
                rows="3"
                value={pasted[s.url] ?? ''}
                oninput={(e) => onPaste(s.url, e.currentTarget.value)}
                disabled={busy}
                placeholder="Paste a comment or a link"
              ></textarea>
              {#if pastedFinds[s.url]}
                {@render candidateList(pastedFinds[s.url], s.url, 1, true, () => {}, false)}
              {/if}
            </details>
          {/if}
        </li>
      {/each}
    </ul>
    {#if needsReader.length > 0 && destination === 'new'}
      <div class="private-reader" data-testid="private-reader">
        <p class="ingest-note">These pages build their text with JavaScript, so Jodd could not read them directly.</p>
        <ul class="reader-list">
          {#each needsReader as url (url)}
            {@const r = rendered[url]}
            <li>
              <span class="source-url">{shortUrl(url)}</span>
              {#if $isAndroid}
                <button type="button" class="find-links" disabled>Open in a private reader</button>
                <span class="ingest-note">desktop only for now</span>
              {:else if !r}
                <button type="button" class="find-links" disabled={busy} onclick={() => openInReader(url)}>Open in a private reader</button>
              {:else if r.status === 'loading'}
                <span class="ingest-note finding">Reading it in a private reader…</span>
              {:else if r.status === 'error'}
                <span class="ingest-note">
                  {r.error}
                  <button type="button" class="settings-link" disabled={busy} onclick={() => openInReader(url)}>Try again</button>
                </span>
              {:else}
                <span class="ingest-note rendered-line">
                  Read{r.title ? ` “${r.title}”` : ''} — {r.words} words. Make the note again to use it.
                </span>
              {/if}
            </li>
          {/each}
        </ul>
        <p class="ingest-note">
          The reader is a hidden window that keeps nothing and cannot reach Jodd. The page loads as in your browser.
        </p>
      </div>
    {/if}
    {#if autoFollow && destination === 'new'}
      <p class="ingest-note auto-follow-line">Following the best links automatically — change it in Settings › Links.</p>
    {/if}
    {#if followed.length >= MAX_FOLLOWED_TOTAL}
      <p class="ingest-note">At most {MAX_FOLLOWED_TOTAL} followed links can be ingested at once.</p>
    {/if}
    {#if mayTranscribe}
      {#if sttHost}
        <p class="ingest-note audio-line" data-testid="audio-destination">Audio from these clips will be sent to {sttHost}{sttInsecure ? ' (not encrypted)' : ''}.</p>
      {:else}
        <p class="ingest-note audio-line" data-testid="audio-unconfigured">
          Spoken content needs speech-to-text — <button type="button" class="settings-link" disabled={busy} onclick={openAppSettings}>set it up in Settings</button>. Captions will be used instead.
        </p>
      {/if}
    {/if}
    {#if offerOwnTranscription}
      <label class="own-transcription">
        <input type="checkbox" bind:checked={transcribeMyself} disabled={busy} />
        Transcribe the audio myself
      </label>
    {/if}
    {#if progressLog.length > 0}
      <ol class="ingest-progress" aria-live="polite">
        {#each progressLog as line, i (i)}
          <li>{line}</li>
        {/each}
      </ol>
    {/if}
  </section>
{/if}

<style>
  .ingest-sources {
    margin: var(--space-3) 0;
    padding: var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
  }
  .ingest-sources h3 { margin: 0 0 var(--space-1-5); font-size: var(--size); }
  .ingest-note { margin: 0 0 var(--space-1-5); color: var(--text-muted); font-size: var(--size-sm); }
  .settings-link {
    background: none;
    border: none;
    padding: 0;
    color: var(--accent-action);
    cursor: pointer;
    font: inherit;
    text-decoration: underline;
  }
  .own-transcription {
    display: flex;
    align-items: center;
    gap: var(--space-1-5);
    margin: 0 0 var(--space-1-5);
    font-size: var(--size-sm);
    color: var(--text-secondary);
  }
  .source-list { list-style: none; margin: 0; padding: 0; }
  .source-row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1-5);
    align-items: baseline;
    margin: var(--space-1) 0;
    font-size: var(--size-sm);
    color: var(--text);
  }
  .source-row input[type='checkbox'] { width: auto; padding: 0; margin: 0; flex: none; align-self: center; }
  .source-kind { color: var(--text-muted); }
  .source-url { overflow-wrap: anywhere; }
  .dup-badge { background: var(--warn-wash); color: var(--accent-action); border-radius: var(--radius-sm); padding: 0 var(--space-1-5); }
  .source-reason { color: var(--text-muted); }
  .find-links {
    margin: 0 0 var(--space-1) var(--space-6);
    padding: var(--space-0-5) var(--space-2);
    font: inherit;
    font-size: var(--size-sm);
    color: var(--text);
    cursor: pointer;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface-panel);
  }
  .find-links:hover:not(:disabled) { background: var(--surface-hover); }
  .find-links:disabled { cursor: default; opacity: 0.6; }
  .followed-links {
    margin: 0 0 var(--space-1-5) var(--space-6);
    padding-left: var(--space-2);
    border-left: 2px solid var(--border, currentColor);
  }
  .candidate-anchor { font-weight: var(--weight-semibold); overflow-wrap: anywhere; }
  .paste-comments { margin: 0 0 var(--space-1-5) var(--space-6); font-size: var(--size-sm); }
  .paste-comments summary { cursor: pointer; color: var(--accent-action); }
  .paste-box {
    width: 100%;
    padding: var(--space-2);
    font: inherit;
    font-family: var(--font-mono);
    font-size: var(--size-sm);
    box-sizing: border-box;
    margin-top: var(--space-1);
    background: var(--surface-panel);
    color: var(--text);
  }
  .ai-pick { display: block; margin: var(--space-0-5) 0 var(--space-1); }
  .candidate-why { margin: 0 0 var(--space-1) var(--space-6); font-size: var(--size-xs, var(--size-sm)); color: var(--text-muted); }
  .private-reader { margin: var(--space-1-5) 0; }
  .reader-list { list-style: none; margin: var(--space-1) 0; padding: 0; }
  .reader-list li { display: flex; flex-wrap: wrap; gap: var(--space-1-5); align-items: baseline; margin-bottom: var(--space-1); }
  .reader-list .find-links { margin: 0; }
  .ingest-progress { margin: var(--space-2) 0 0; padding-left: var(--space-6); font-size: var(--size-sm); color: var(--text-secondary); }
</style>
