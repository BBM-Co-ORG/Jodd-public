<script lang="ts">
  // The ✦ button's badge: how many AI jobs are running or waiting on the
  // person (spec 2026-12-14 §5.2). Nothing renders when there is nothing.
  // The button keeps its own name ("AI actions"); this is its description,
  // so a screen reader says what the count means.
  import { aiJobsBadge, badgeLabel } from '../stores/aiJobs';

  let { id, floating = false }: { id: string; floating?: boolean } = $props();
  const total = $derived($aiJobsBadge.running + $aiJobsBadge.attention);
</script>

{#if total > 0}
  <span {id} class="ai-badge" class:floating role="img" aria-label={badgeLabel($aiJobsBadge)}>{total}</span>
{/if}

<style>
  /* Opaque, like .folder-count: the button's own hover wash must not
     composite under it (The Overlaid Contrast Rule). */
  .ai-badge {
    font-size: var(--size-xs);
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
    line-height: var(--leading-tight);
    color: var(--text);
    background: var(--surface-badge);
    padding: 0 var(--space-1-5);
    border-radius: var(--radius-sm);
  }
  .ai-badge.floating {
    position: absolute;
    top: 2px;
    right: 2px;
    pointer-events: none;
  }
</style>
