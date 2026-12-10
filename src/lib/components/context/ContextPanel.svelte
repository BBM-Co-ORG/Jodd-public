<script lang="ts">
  // Context tab inside RightContextPane (spec 2026-11-30 §5.3):
  // Outline (H1–H3) + Connections (outgoing / backlinks + Open graph…) + Sources.
  import { invoke } from '@tauri-apps/api/core';
  import Icon from '../Icon.svelte';
  import SourceList from '../SourceList.svelte';
  import OutlinePanel from './OutlinePanel.svelte';
  import { noteContext } from '../../stores/noteContext';
  import { selectedNote } from '../../stores/notes';
  import { noteKey } from '../../noteIdentity';
  import { extractOutline } from '../../editor/outline';
  import type { Note } from '../../types';

  interface Props {
    onpick?: () => void;
  }

  let { onpick }: Props = $props();

  const ctx = $derived($noteContext);
  const hasOutline = $derived.by(() => {
    void ctx.revision;
    void ctx.noteKey;
    return extractOutline(ctx.editorBodyEl).length > 0;
  });
  const hasConnections = $derived(ctx.outgoing.length > 0 || ctx.backlinks.length > 0);
  const hasSources = $derived(ctx.citations.length > 0 || ctx.citationsLoading || ctx.citationsFailed);
  let related = $state<Note[]>([]);
  let relSeq = 0;

  $effect(() => {
    const note = $selectedNote;
    const rev = ctx.revision;
    void rev;
    const token = ++relSeq;
    if (!note?.account_id || !note.uuid) {
      related = [];
      return;
    }
    void invoke<Note[]>('related_notes', {
      accountId: note.account_id,
      uuid: note.uuid,
      limit: 5,
    })
      .then((rows) => {
        if (token === relSeq) related = Array.isArray(rows) ? rows : [];
      })
      .catch(() => {
        if (token === relSeq) related = [];
      });
  });

  function openLink(n: Note): void {
    ctx.onOpenConnection?.(n);
    onpick?.();
  }

  function openGraph(): void {
    ctx.onOpenGraph?.();
    onpick?.();
  }
</script>

<div class="context-panel">
  {#if !$selectedNote}
    <p class="empty-note">Select a note to inspect its outline, links, and sources.</p>
  {:else}
    <OutlinePanel {onpick} />

    <section class="panel-section" aria-label="Connections">
      <div class="section-row">
        <h4 class="section-heading">Connections</h4>
        {#if ctx.onOpenGraph}
          <button type="button" class="graph-btn" onclick={openGraph}>
            <Icon name="graph" size={13} />
            <span>Open graph…</span>
          </button>
        {/if}
      </div>

      {#if ctx.outgoing.length > 0}
        <div class="conn-group">
          <span class="conn-label">→ Links to</span>
          <div class="conn-chips">
            {#each ctx.outgoing as n (noteKey(n))}
              <button
                type="button"
                class="conn-chip"
                title={n.title || 'Untitled'}
                onclick={() => openLink(n)}
              >{n.title || 'Untitled'}</button>
            {/each}
          </div>
        </div>
      {/if}

      {#if ctx.backlinks.length > 0}
        <div class="conn-group">
          <span class="conn-label">← Linked from</span>
          <div class="conn-chips">
            {#each ctx.backlinks as n (noteKey(n))}
              <button
                type="button"
                class="conn-chip"
                title={n.title || 'Untitled'}
                onclick={() => openLink(n)}
              >{n.title || 'Untitled'}</button>
            {/each}
          </div>
        </div>
      {/if}

      {#if !hasConnections}
        <p class="muted-line">No links or backlinks yet.</p>
      {/if}
    </section>

    {#if hasSources}
      <section class="panel-section" aria-label="Sources">
        <h4 class="section-heading">Sources</h4>
        {#key ctx.noteKey}
          <SourceList
            urls={ctx.citations}
            loading={ctx.citationsLoading}
            failed={ctx.citationsFailed}
            showHeading={false}
            onretry={() => ctx.onRetrySources?.()}
          />
        {/key}
      </section>
    {/if}

    {#if related.length > 0}
      <section class="panel-section" aria-label="Related notes">
        <h4 class="section-heading">Related</h4>
        <div class="conn-chips">
          {#each related as n (noteKey(n))}
            <button
              type="button"
              class="conn-chip"
              title={n.title || 'Untitled'}
              onclick={() => openLink(n)}
            >{n.title || 'Untitled'}</button>
          {/each}
        </div>
      </section>
    {/if}

    {#if !hasOutline && !hasConnections && !hasSources && related.length === 0}
      <p class="muted-line">Add headings or [[links]] to build context for this note.</p>
    {/if}
  {/if}
</div>

<style>
  .context-panel {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    padding: var(--space-3);
  }

  .panel-section {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .section-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
  }

  .section-heading {
    margin: 0;
    font-size: var(--size-xs);
    font-weight: var(--weight-semibold);
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  .graph-btn {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    min-height: var(--hit-target-desktop);
    padding: 0 var(--space-1-5);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-panel);
    color: var(--text-secondary);
    font: inherit;
    font-size: var(--size-xs);
    cursor: pointer;
    transition: background var(--dur-fast) var(--ease-out), color var(--dur-fast) var(--ease-out);
  }

  .graph-btn:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .conn-group {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }

  .conn-label {
    font-size: var(--size-xs);
    color: var(--text-muted);
  }

  .conn-chips {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
  }

  .conn-chip {
    max-width: 100%;
    min-height: var(--hit-target-desktop);
    padding: var(--space-1) var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-panel);
    color: var(--accent-action);
    font: inherit;
    font-size: var(--size-sm);
    line-height: var(--leading);
    text-align: left;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    cursor: pointer;
  }

  .conn-chip:hover {
    background: var(--surface-hover);
  }

  .empty-note,
  .muted-line {
    margin: 0;
    font-size: var(--size-sm);
    line-height: var(--leading);
    color: var(--text-muted);
  }
</style>
