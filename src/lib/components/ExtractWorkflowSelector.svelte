<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { ModalWorkflow } from '../types';
  import { WORKFLOW_OPTIONS, ACTION_ITEMS_LINKS_REASON } from '../ingestSources';
  import { KEYWORDS_HINT } from '../editor/bodyTags';

  let {
    effectiveWorkflow,
    ingesting,
    busy,
    keywordsHint,
    effectiveClean,
    sourceIncomplete = $bindable(false),
    onSelect,
    onCleanChange,
    children,
  }: {
    effectiveWorkflow: ModalWorkflow;
    ingesting: boolean;
    busy: boolean;
    keywordsHint: boolean;
    effectiveClean: boolean;
    sourceIncomplete: boolean;
    onSelect: (next: ModalWorkflow) => void;
    onCleanChange: (clean: boolean) => void;
    children?: Snippet;
  } = $props();
</script>

<div class="field-heading" id="make-heading">What to make</div>
<!-- Every option says what it makes, visible before choosing (spec
     2026-10-28, addendum 2026-11-18). A disabled option says why on its
     own line instead. -->
<div class="make-options" role="radiogroup" aria-labelledby="make-heading">
  {#each WORKFLOW_OPTIONS as opt (opt.value)}
    {@const linksOnly = ingesting && opt.value === 'action_items'}
    <button
      type="button"
      role="radio"
      aria-checked={effectiveWorkflow === opt.value}
      class="make-option"
      class:active={effectiveWorkflow === opt.value}
      onclick={() => onSelect(opt.value)}
      disabled={busy || linksOnly}
    >
      <span class="make-option-label">{opt.label}</span>
      <span class="make-option-desc">{linksOnly ? ACTION_ITEMS_LINKS_REASON : opt.description}</span>
    </button>
  {/each}
</div>
{#if keywordsHint}
  <p class="ingest-note">{KEYWORDS_HINT}</p>
{/if}

{@render children?.()}

{#if effectiveWorkflow === 'transcript'}
  <label class="incomplete-source" title={ingesting ? '' : 'Pasted text is always cleaned — a raw copy would just duplicate it.'}>
    <input
      type="checkbox"
      class="clean-transcript"
      checked={effectiveClean}
      disabled={busy || !ingesting}
      onchange={(e) => onCleanChange(e.currentTarget.checked)}
    />Clean (rewrite with AI, keep everything)
  </label>
{/if}
{#if effectiveWorkflow === 'action_items'}
  <label class="incomplete-source"><input type="checkbox" bind:checked={sourceIncomplete} disabled={busy} />Source is incomplete — show unresolved information only</label>
{/if}

<style>
  /* Spec 2026-10-28 §7: a heading over each choice, one line under it. */
  .field-heading { margin: 0 0 var(--space-1-5); font-size: var(--size); color: var(--text-secondary); }
  /* What to make: one row per option, its label over what it makes. Two
     columns where the dialog is wide, one on a phone. */
  .make-options {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(14rem, 1fr));
    gap: var(--space-1-5);
    margin: 0 0 var(--space-3);
  }
  .make-option {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--space-0-5);
    padding: var(--space-1-5) var(--space-2);
    text-align: left;
    font: inherit;
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-panel);
    cursor: pointer;
  }
  .make-option.active {
    border-color: var(--accent-action);
    background: var(--accent-wash);
  }
  .make-option:disabled { cursor: default; opacity: 0.6; }
  .make-option-label { font-size: var(--size-sm); font-weight: var(--weight-semibold); }
  .make-option-desc { font-size: var(--size-sm); color: var(--text-muted); line-height: var(--leading); }
  .ingest-note { margin: 0 0 var(--space-1-5); color: var(--text-muted); font-size: var(--size-sm); }
  .incomplete-source {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin: var(--space-3) 0;
    font-size: var(--size);
    color: var(--text-secondary);
  }
  .incomplete-source input[type='checkbox'] { width: auto; flex: none; }
</style>
