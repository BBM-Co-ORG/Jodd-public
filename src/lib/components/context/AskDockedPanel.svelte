<script lang="ts">
  // Docked Ask tab inside RightContextPane (spec 2026-11-30 §5.3):
  // defaults to `This note` scope, shares the Rust Ask pipeline + privacy
  // masking + clickable `.cite-chip` navigation, and hands off to AskJoddModal
  // via Expand.
  import { onDestroy, tick, untrack } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { get } from 'svelte/store';
  import AiReceipts from '../AiReceipts.svelte';
  import {
    accounts,
    accountDisplayById,
    currentAccount,
    selectedFolder,
    selectedNote,
  } from '../../stores/notes';
  import {
    openAskConversation,
    openAskWith,
    settingsRoute,
  } from '../../stores/ui';
  import { rightPaneAskFocusNonce } from '../../stores/rightPane';
  import { renderAnswer, type CitedNote } from '../askCitations';
  import { askScope, isRealFolderSelection, noteScope, type AskScope } from '../askScope';
  import { revealLatestQuestion } from '../askScroll';
  import { statsLine } from '../askHistory';
  import { allowAiForAccount, allowAiLabel, isConsentRefusal } from '../../aiConsent';
  import { noteKey } from '../../noteIdentity';

  interface Props {
    active: boolean;
    onexpand?: () => void;
  }

  let { active, onexpand }: Props = $props();

  type DockScopeKind = 'note' | 'folder' | 'all';
  type Turn = { role: 'user' | 'assistant'; content: string; html?: string; stats?: string; error?: boolean; cancelled?: boolean };
  type AskAnswer = {
    markdown: string;
    cited: CitedNote[];
    notes_in_scope: number;
    notes_considered: number;
    notes_used: number;
    trimmed: boolean;
    dropped_citations: number;
    conversation_id: string | null;
  };
  type Session = { session_id: string; destination: string; scope: string };

  let scopeKind = $state<DockScopeKind>('note');
  let turns = $state<Turn[]>([]);
  let input = $state('');
  let busy = $state(false);
  let requestId = $state('');
  let receiptRequestId = $state('');
  let session = $state<Session | null>(null);
  let conversationId = $state<string | null>(null);
  let policyError = $state('');
  let providerMissing = $state(false);
  let consentAccount = $state('');
  let allowError = $state('');
  let policyRevision = $state(0);
  let generation = 0;
  let turnsEl = $state<HTMLElement | undefined>();
  let inputEl = $state<HTMLTextAreaElement | undefined>();

  const consentName = $derived(accountDisplayById($accounts, consentAccount));
  const folderAvailable = $derived(isRealFolderSelection($selectedFolder));
  const noteAvailable = $derived(!!$selectedNote);

  // Fall back cleanly if the chosen scope becomes unavailable.
  $effect(() => {
    if (scopeKind === 'note' && !noteAvailable) {
      scopeKind = folderAvailable ? 'folder' : 'all';
    } else if (scopeKind === 'folder' && !folderAvailable) {
      scopeKind = noteAvailable ? 'note' : 'all';
    }
  });

  const activeScope = $derived.by((): AskScope | null => {
    if (scopeKind === 'note') {
      const n = $selectedNote;
      const acct = n?.account_id ?? $currentAccount;
      if (!n || !acct) return null;
      return noteScope({ account_id: acct, uuid: n.uuid, title: n.title });
    }
    return askScope(scopeKind, $currentAccount, $selectedFolder);
  });

  const scopeKey = $derived(
    activeScope ? JSON.stringify(activeScope) : 'none',
  );
  const noteIdKey = $derived($selectedNote ? noteKey($selectedNote) : '');

  function endCurrentSession(): void {
    generation++;
    const prev = session;
    session = null;
    if (requestId) void invoke('cancel_ask', { requestId }).catch(() => {});
    if (prev) void invoke('end_ask', { sessionId: prev.session_id }).catch(() => {});
    busy = false;
    requestId = '';
    receiptRequestId = '';
  }

  async function prepare(scope: AskScope): Promise<void> {
    const myGen = generation;
    policyError = '';
    providerMissing = false;
    consentAccount = '';
    allowError = '';
    try {
      const res = await invoke<Session>('begin_ask', { scope });
      if (myGen !== generation || !active) {
        void invoke('end_ask', { sessionId: res.session_id }).catch(() => {});
        return;
      }
      session = res;
    } catch (e) {
      if (myGen !== generation) return;
      const msg = String(e);
      policyError = msg;
      providerMissing = msg.toLowerCase().includes('provider') || msg.toLowerCase().includes('configure');
      consentAccount = isConsentRefusal(msg) && 'account_id' in scope ? scope.account_id : '';
    }
  }

  // Re-open session when tab becomes active or scope/note changes.
  $effect(() => {
    void active;
    void scopeKey;
    void noteIdKey;
    void policyRevision;
    untrack(() => {
      endCurrentSession();
      turns = [];
      conversationId = null;
      if (active && activeScope) {
        void prepare(activeScope);
      }
    });
  });

  // Focus prompt when Mod+Shift+J explicitly summons the docked Ask tab.
  $effect(() => {
    const nonce = $rightPaneAskFocusNonce;
    if (!nonce || !active) return;
    queueMicrotask(() => inputEl?.focus());
  });

  onDestroy(() => {
    endCurrentSession();
  });

  function newRequestId(): string {
    return typeof crypto !== 'undefined' && crypto.randomUUID
      ? crypto.randomUUID()
      : `${Date.now()}-${Math.random()}`;
  }

  async function send(): Promise<void> {
    const q = input.trim();
    if (!q || busy || !session) return;
    const ownGen = generation;
    const ownReq = newRequestId();
    const sessionId = session.session_id;
    const live = () => ownGen === generation && requestId === ownReq;

    input = '';
    turns = [...turns, { role: 'user', content: q }];
    busy = true;
    requestId = ownReq;
    receiptRequestId = ownReq;

    await tick();
    if (live() && turnsEl) revealLatestQuestion(turnsEl);

    try {
      const a = await invoke<AskAnswer>('ask_jodd', {
        sessionId,
        question: q,
        requestId: ownReq,
      });
      if (!live()) return;
      turns = [
        ...turns,
        {
          role: 'assistant',
          content: a.markdown,
          html: renderAnswer(a.markdown, a.cited),
          stats: statsLine(a),
        },
      ];
      if (a.conversation_id) conversationId = a.conversation_id;
      await tick();
      if (live() && turnsEl) revealLatestQuestion(turnsEl);
    } catch (e) {
      if (!live()) return;
      turns = [...turns, { role: 'assistant', content: String(e), error: true }];
      await tick();
      if (live() && turnsEl) revealLatestQuestion(turnsEl);
    } finally {
      if (live()) {
        busy = false;
        requestId = '';
      }
    }
  }

  function cancel(): void {
    if (!requestId) return;
    void invoke('cancel_ask', { requestId }).catch(() => {});
    const last = turns.at(-1);
    if (last?.role === 'user') last.cancelled = true;
    turns = [...turns];
    busy = false;
    requestId = '';
  }

  async function grantConsent(): Promise<void> {
    if (!consentAccount) return;
    allowError = '';
    try {
      await allowAiForAccount(consentAccount);
      policyRevision++;
    } catch (e) {
      allowError = e instanceof Error ? e.message : String(e);
    }
  }

  function onCiteClick(e: MouseEvent): void {
    const btn = (e.target as HTMLElement | null)?.closest<HTMLElement>('.cite-chip');
    if (!btn) return;
    const accountId = btn.dataset.account;
    const uuid = btn.dataset.uuid;
    if (!accountId || !uuid) return;
    window.dispatchEvent(new CustomEvent('jodd:open-note', { detail: { accountId, uuid } }));
  }

  export function expandToModal(): void {
    if (conversationId) {
      openAskConversation(conversationId);
    } else if (activeScope) {
      openAskWith(activeScope);
    } else {
      const acct = get(currentAccount);
      if (acct) openAskWith({ kind: 'account', account_id: acct });
    }
    onexpand?.();
  }
</script>

<div class="ask-docked">
  <div class="scope-pills" role="group" aria-label="Ask scope">
    <button
      type="button"
      class="scope-pill"
      class:active={scopeKind === 'note'}
      disabled={!noteAvailable || busy}
      onclick={() => (scopeKind = 'note')}
    >This note</button>
    <button
      type="button"
      class="scope-pill"
      class:active={scopeKind === 'folder'}
      disabled={!folderAvailable || busy}
      onclick={() => (scopeKind = 'folder')}
    >This folder</button>
    <button
      type="button"
      class="scope-pill"
      class:active={scopeKind === 'all'}
      disabled={busy}
      onclick={() => (scopeKind = 'all')}
    >All notes</button>
  </div>

  {#if policyError}
    <div class="policy-box" role="alert">
      <p class="policy-text">{policyError}</p>
      {#if consentAccount}
        <button type="button" class="link-btn" onclick={grantConsent}>
          {allowAiLabel(consentName || consentAccount)}
        </button>
        {#if allowError}<p class="policy-err">{allowError}</p>{/if}
      {:else if providerMissing}
        <button type="button" class="link-btn" onclick={() => settingsRoute.set('ai')}>
          Open AI settings
        </button>
      {/if}
    </div>
  {:else if session}
    <p class="privacy-line">Privacy mask active · {session.destination}</p>
  {/if}

  <!-- svelte-ignore a11y_click_events_have_key_events a11y_no_static_element_interactions -->
  <div class="turns" bind:this={turnsEl} onclick={onCiteClick}>
    {#if turns.length === 0}
      <p class="empty-ask">Ask a question about {scopeKind === 'note' ? 'this note' : scopeKind === 'folder' ? 'this folder' : 'your notes'}.</p>
    {:else}
      {#each turns as t, i (i)}
        <div class="turn" class:user={t.role === 'user'} class:error={t.error}>
          {#if t.role === 'user'}
            <p class="user-text">{t.content}</p>
            {#if t.cancelled}<span class="turn-meta">Cancelled</span>{/if}
          {:else if t.html}
            <!-- eslint-disable-next-line svelte/no-at-html-tags -->
            <div class="answer-html">{@html t.html}</div>
            {#if t.stats}<span class="turn-meta">{t.stats}</span>{/if}
          {:else}
            <p class="user-text">{t.content}</p>
          {/if}
        </div>
      {/each}
    {/if}
    {#if receiptRequestId}
      <AiReceipts requestId={receiptRequestId} />
    {/if}
  </div>

  <div class="composer">
    <textarea
      bind:this={inputEl}
      bind:value={input}
      rows="3"
      placeholder={session ? 'Ask about this context…' : 'Preparing Ask…'}
      aria-label="Ask Jodd prompt"
      disabled={!session || busy}
      onkeydown={(e) => {
        if (e.key === 'Enter' && (e.metaKey || e.ctrlKey || !e.shiftKey)) {
          e.preventDefault();
          void send();
        }
      }}
    ></textarea>
    <div class="composer-actions">
      {#if busy}
        <button type="button" class="action-btn secondary" onclick={cancel}>Stop</button>
      {:else}
        <button
          type="button"
          class="action-btn primary"
          disabled={!session || !input.trim()}
          onclick={() => void send()}
        >Ask</button>
      {/if}
    </div>
  </div>
</div>

<style>
  .ask-docked {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
    padding: var(--space-3);
    gap: var(--space-2);
  }

  .scope-pills {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
  }

  .scope-pill {
    min-height: var(--hit-target-desktop);
    padding: 0 var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-panel);
    color: var(--text-secondary);
    font: inherit;
    font-size: var(--size-xs);
    cursor: pointer;
  }

  .scope-pill.active {
    background: var(--text);
    border-color: var(--text);
    color: var(--text-inverse);
  }

  .scope-pill:disabled {
    color: var(--text-disabled);
    cursor: not-allowed;
  }

  .privacy-line {
    margin: 0;
    font-size: var(--size-xs);
    color: var(--text-muted);
  }

  .policy-box {
    padding: var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-panel);
    font-size: var(--size-sm);
    line-height: var(--leading);
  }

  .policy-text,
  .policy-err {
    margin: 0 0 var(--space-1);
    color: var(--text);
  }

  .policy-err {
    color: var(--danger);
  }

  .link-btn {
    background: none;
    border: none;
    padding: 0;
    color: var(--accent-action);
    font: inherit;
    font-size: var(--size-sm);
    text-decoration: underline;
    cursor: pointer;
  }

  .turns {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .empty-ask {
    margin: 0;
    font-size: var(--size-sm);
    line-height: var(--leading);
    color: var(--text-muted);
  }

  .turn {
    padding: var(--space-2);
    border-radius: var(--radius-sm);
    background: var(--surface-panel);
    font-size: var(--size-sm);
    line-height: var(--leading);
    color: var(--text);
  }

  .turn.user {
    background: var(--surface-active);
    font-weight: var(--weight-semibold);
  }

  .turn.error {
    color: var(--danger);
  }

  .user-text {
    margin: 0;
    white-space: pre-wrap;
  }

  .turn-meta {
    display: block;
    margin-top: var(--space-1);
    font-size: var(--size-xs);
    color: var(--text-muted);
  }

  .answer-html :global(p) {
    margin: 0 0 var(--space-2);
  }

  .answer-html :global(p:last-child) {
    margin-bottom: 0;
  }

  .answer-html :global(.cite-chip) {
    display: inline-block;
    padding: 0 var(--space-1);
    border-radius: var(--radius-sm);
    border: 1px solid var(--border);
    background: var(--surface-list);
    color: var(--accent-action);
    font: inherit;
    font-size: var(--size-xs);
    cursor: pointer;
  }

  .composer {
    display: flex;
    flex-direction: column;
    gap: var(--space-1-5);
    flex-shrink: 0;
  }

  .composer textarea {
    width: 100%;
    box-sizing: border-box;
    padding: var(--space-1-5) var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-panel);
    color: var(--text);
    font: inherit;
    font-size: var(--size-sm);
    line-height: var(--leading);
    resize: vertical;
  }

  .composer-actions {
    display: flex;
    justify-content: flex-end;
  }

  .action-btn {
    min-height: var(--hit-target-desktop);
    padding: 0 var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    font: inherit;
    font-size: var(--size-sm);
    font-weight: var(--weight-semibold);
    cursor: pointer;
  }

  .action-btn.primary {
    background: var(--accent-action);
    border-color: var(--accent-action);
    color: var(--text-inverse);
  }

  .action-btn.primary:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }

  .action-btn.secondary {
    background: var(--surface-panel);
    color: var(--text);
  }
</style>
