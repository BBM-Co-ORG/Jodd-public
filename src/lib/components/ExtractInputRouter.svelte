<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import type { InputAnalysis, SourceMode } from '../extract/helpers';

  let {
    open,
    sourceMode,
    accountId,
    sourceText,
    busy,
    onSearchNotes,
    onSaveAsIs,
  }: {
    open: boolean;
    sourceMode: SourceMode;
    accountId: string | null;
    sourceText: string;
    busy: boolean;
    onSearchNotes: () => void;
    onSaveAsIs: () => void;
  } = $props();

  let inputAnalysis = $state<InputAnalysis | null>(null);
  let lastClassifiedText = '';
  let classifySeq = 0;
  let classifyTimer: ReturnType<typeof setTimeout> | undefined;

  $effect(() => {
    const acct = accountId;
    const text = sourceText;
    if (!open || sourceMode !== 'paste' || !acct) {
      inputAnalysis = null;
      return;
    }
    if (text === lastClassifiedText) return;
    clearTimeout(classifyTimer);
    if (!text.trim()) {
      lastClassifiedText = text;
      inputAnalysis = null;
      return;
    }
    const seq = ++classifySeq;
    classifyTimer = setTimeout(() => {
      invoke<InputAnalysis>('classify_source_input', { accountId: acct, text })
        .then((res) => {
          if (seq !== classifySeq) return;
          lastClassifiedText = text;
          inputAnalysis = res?.kind?.kind ? res : null;
        })
        .catch(() => {
          if (seq !== classifySeq) return;
          inputAnalysis = null;
        });
    }, 300);
    return () => clearTimeout(classifyTimer);
  });
</script>

{#if inputAnalysis?.kind?.kind && inputAnalysis.kind.kind !== 'prose' && inputAnalysis.kind.kind !== 'empty'}
  <div class="router-strip" data-testid="input-router-strip" role="status">
    <p class="router-evidence">{inputAnalysis.evidence}</p>
    <div class="router-chips">
      {#each inputAnalysis.actions as action (action.id)}
        {#if action.id === 'search_notes'}
          <button
            type="button"
            class="router-chip"
            disabled={busy}
            onclick={onSearchNotes}
          >Search your notes</button>
        {:else if action.id === 'save_as_plain_note'}
          <button
            type="button"
            class="router-chip"
            disabled={busy}
            onclick={onSaveAsIs}
          >Save as plain note</button>
        {:else if action.id === 'fetch_then_extract'}
          <button
            type="button"
            class="router-chip"
            disabled={!action.available || busy}
            title={action.unavailable_reason ?? ''}
          >Let AI fetch it</button>
        {/if}
      {/each}
    </div>
  </div>
{/if}

<style>
  .router-strip {
    margin: var(--space-1-5) 0 var(--space-2);
    padding: var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-panel);
  }
  .router-evidence { margin: 0 0 var(--space-1-5); font-size: var(--size-sm); color: var(--text-secondary); }
  .router-chips { display: flex; flex-wrap: wrap; gap: var(--space-1-5); }
  .router-chip {
    padding: var(--space-1) var(--space-2);
    font: inherit;
    font-size: var(--size-sm);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface);
    color: var(--text);
    cursor: pointer;
  }
  .router-chip:disabled { opacity: 0.55; cursor: not-allowed; }
</style>
