<script lang="ts">
  // Live heading hierarchy (H1/H2/H3) for the active note (spec 2026-11-30 §5.3).
  import { noteContext } from '../../stores/noteContext';
  import { extractOutline, scrollToOutlineHeading } from '../../editor/outline';

  interface Props {
    onpick?: () => void;
  }

  let { onpick }: Props = $props();

  const headings = $derived.by(() => {
    void $noteContext.revision;
    void $noteContext.noteKey;
    return extractOutline($noteContext.editorBodyEl);
  });

  function jump(index: number): void {
    scrollToOutlineHeading($noteContext.editorBodyEl, index);
    onpick?.();
  }
</script>

{#if headings.length > 0}
  <section class="panel-section" aria-label="Outline">
    <h4 class="section-heading">Outline</h4>
    <ul class="outline-list">
      {#each headings as h (h.index)}
        <li class="outline-item" data-level={h.level}>
          <button
            type="button"
            class="outline-btn"
            title={h.text}
            onclick={() => jump(h.index)}
          >
            <span class="outline-text">{h.text}</span>
          </button>
        </li>
      {/each}
    </ul>
  </section>
{/if}

<style>
  .panel-section {
    display: flex;
    flex-direction: column;
    gap: var(--space-1-5);
  }

  .section-heading {
    margin: 0;
    font-size: var(--size-xs);
    font-weight: var(--weight-semibold);
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  .outline-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-0-5);
  }

  .outline-item[data-level='2'] {
    padding-left: var(--space-3);
  }

  .outline-item[data-level='3'] {
    padding-left: var(--space-6);
  }

  .outline-btn {
    display: flex;
    align-items: center;
    width: 100%;
    min-height: var(--hit-target-desktop);
    padding: var(--space-1) var(--space-2);
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--text-secondary);
    font: inherit;
    font-size: var(--size-sm);
    line-height: var(--leading);
    text-align: left;
    cursor: pointer;
    transition: background var(--dur-fast) var(--ease-out), color var(--dur-fast) var(--ease-out);
  }

  .outline-item[data-level='1'] .outline-btn {
    color: var(--text);
    font-weight: var(--weight-semibold);
  }

  .outline-btn:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .outline-text {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
