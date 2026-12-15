<script lang="ts">
  import type { LowConfidencePreview } from '../extract/helpers';

  let {
    preview,
    busy,
    onConfirm,
    onDiscard,
  }: {
    preview: LowConfidencePreview;
    busy: boolean;
    onConfirm: () => void;
    onDiscard: () => void;
  } = $props();
</script>

<div class="low-conf-preview" data-testid="low-confidence-preview">
  <p class="low-conf-banner">Low confidence — review before saving:</p>
  <p class="low-conf-title"><strong>{preview.title}</strong></p>
  {#if preview.tags.length > 0}
    <p class="low-conf-tags">{preview.tags.map((t) => `#${t}`).join(' ')}</p>
  {/if}
  <pre class="low-conf-body">{preview.lessons_markdown}</pre>
  <div class="low-conf-actions">
    <button type="button" disabled={busy} onclick={onConfirm}>Keep</button>
    <button type="button" disabled={busy} onclick={onDiscard}>Discard</button>
  </div>
</div>

<style>
  .low-conf-preview {
    margin: var(--space-2) 0;
    padding: var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-panel);
  }
  .low-conf-banner { margin: 0 0 var(--space-1); font-size: var(--size-sm); color: var(--text-secondary); }
  .low-conf-title { margin: 0 0 var(--space-1); font-size: var(--size); color: var(--text); }
  .low-conf-tags { margin: 0 0 var(--space-1); font-size: var(--size-sm); color: var(--text-muted); }
  .low-conf-body {
    margin: 0 0 var(--space-2);
    max-height: 12rem;
    overflow: auto;
    white-space: pre-wrap;
    font-family: inherit;
    font-size: var(--size-sm);
    color: var(--text);
  }
  .low-conf-actions { display: flex; gap: var(--space-1-5); }
</style>
