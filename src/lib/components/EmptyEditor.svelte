<script lang="ts">
  // Empty-editor pane: shown when no note is selected.
  // Split out of NoteEditor.svelte.

  interface Props {
    el?: HTMLDivElement;
    kind: 'select' | 'search' | 'view' | 'folder';
    searchQuery: string;
    viewHeadline: string;
    listTitle: string;
    canWrite: boolean;
    backendLabel: string;
    isMacos: boolean;
    modKey: string;
    contextName: string;
    onClearSearch: () => void;
    onNewNote: () => void;
  }

  let {
    el = $bindable(),
    kind,
    searchQuery,
    viewHeadline,
    listTitle,
    canWrite,
    backendLabel,
    isMacos,
    modKey,
    contextName,
    onClearSearch,
    onNewNote,
  }: Props = $props();
</script>

<div class="empty-editor" bind:this={el} tabindex="-1" role="region" aria-label="Editor context">
  {#if kind === 'search'}
    <p class="empty-headline">No notes match "{searchQuery.trim()}"</p>
    <button type="button" class="empty-action" onclick={onClearSearch}>Clear search</button>
  {:else if kind === 'view'}
    <!-- A Smart Folder or tag filter: a new note cannot be filed into it
         (NoteList's own empty state offers none there either). A Smart
         Folder says its own sentence (SMART_FOLDER_EMPTY). -->
    <p class="empty-headline">{viewHeadline}</p>
  {:else if kind === 'folder'}
    <p class="empty-headline">No notes in {listTitle}</p>
    {#if canWrite}
      {#if backendLabel}
        <p class="empty-line">Notes you add here sync to {backendLabel}.</p>
      {/if}
      <button
        type="button"
        class="empty-action primary"
        aria-keyshortcuts={isMacos ? 'Meta+N' : 'Control+N'}
        onclick={onNewNote}
      >New note <kbd>{modKey}+N</kbd></button>
    {:else}
      <p class="empty-line">{backendLabel ? `This ${backendLabel} account` : 'This account'} is read-only in Jodd.</p>
    {/if}
  {:else}
    <p>Select a note</p>
    <p class="empty-context">{contextName}</p>
  {/if}
</div>

<style>
  .empty-context { overflow-wrap:anywhere; min-width:0; }

  .empty-headline {
    margin: 0;
    color: var(--text);
    font-size: var(--size-lg);
    font-weight: var(--weight-semibold);
    overflow-wrap: anywhere;
  }
  .empty-line { margin: 0; overflow-wrap: anywhere; }
  .empty-action {
    margin-top: var(--space-2);
    padding: var(--space-1-5) var(--space-3);
    min-height: var(--hit-target-desktop);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface-panel);
    color: var(--text);
    font: inherit;
    cursor: pointer;
  }
  .empty-action:hover { background: var(--surface-hover); }
  .empty-action.primary {
    background: var(--accent-action);
    border-color: var(--accent-action);
    color: var(--text-inverse);
  }
  .empty-action.primary:hover { background: var(--accent-hover); }
  .empty-action kbd {
    margin-left: var(--space-2);
    font: inherit;
    font-size: var(--size-sm);
    opacity: 0.85;
  }
  .empty-editor {
    flex: 1;
    flex-direction: column;
    gap: 8px;
    padding: 16px;
    text-align: center;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-muted);
    font-size: var(--size-md);
    background: var(--surface-editor);
  }
</style>
