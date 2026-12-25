<script lang="ts">
  import { onDestroy, untrack } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import type { Note } from '../types';

  let {
    label,
    pickedPrefix,
    accountId,
    busy,
    selected = $bindable<Note | null>(null),
    placeholder = 'Search notes by title or content...',
    onSelect,
  }: {
    label: string;
    pickedPrefix: string;
    accountId: string | null;
    busy: boolean;
    selected?: Note | null;
    placeholder?: string;
    onSelect?: (note: Note | null) => void;
  } = $props();

  let query = $state('');
  let results = $state<Note[]>([]);
  let searchTimer: ReturnType<typeof setTimeout> | undefined;
  let searchSeq = 0;
  let lastAccount = untrack(() => accountId);

  $effect(() => {
    const acct = accountId;
    if (acct !== lastAccount) {
      lastAccount = acct;
      untrack(() => {
        clearTimeout(searchTimer);
        searchSeq++;
        query = '';
        results = [];
        if (selected !== null) {
          selected = null;
          onSelect?.(null);
        }
      });
    }
  });

  onDestroy(() => {
    clearTimeout(searchTimer);
    searchSeq++;
  });

  // Debounced, sequence-guarded search — mirrors NoteList.svelte's
  // scheduleSearch (same 150ms delay, same stale-response guard).
  function scheduleSearch(nextQuery: string) {
    clearTimeout(searchTimer);
    const q = nextQuery.trim();
    if (!q || !accountId) {
      results = [];
      return;
    }
    const acct = accountId;
    searchTimer = setTimeout(async () => {
      const seq = ++searchSeq;
      try {
        const res = await invoke<Note[]>('search_notes', {
          accountId: acct,
          label: null,
          query: q,
        });
        if (seq === searchSeq) results = res;
      } catch (e) {
        console.warn('note search failed', e);
      }
    }, 150);
  }

  function handleInput() {
    if (selected !== null) {
      selected = null;
      onSelect?.(null);
    }
    scheduleSearch(query);
  }

  function pick(note: Note) {
    selected = note;
    results = [];
    query = note.title;
    onSelect?.(note);
  }
</script>

<label>
  {label}
  <input
    type="text"
    bind:value={query}
    oninput={handleInput}
    disabled={busy}
    {placeholder}
  />
</label>
{#if selected}
  <p class="target-picked">{pickedPrefix} <strong>{selected.title}</strong> ({selected.label})</p>
{:else if results.length > 0}
  <ul class="target-results">
    {#each results as r (r.uuid)}
      <li>
        <button type="button" onclick={() => pick(r)}>
          {r.title} <span class="target-folder">{r.label}</span>
        </button>
      </li>
    {/each}
  </ul>
{/if}

<style>
  label { display: block; margin: var(--space-3) 0; font-size: var(--size); color: var(--text-secondary); }
  input {
    width: 100%;
    padding: var(--space-2);
    font: inherit;
    box-sizing: border-box;
    margin-top: var(--space-1);
    background: var(--surface-panel);
    color: var(--text);
  }
  .target-picked {
    font-size: var(--size);
    color: var(--text);
    line-height: var(--leading);
    margin: var(--space-2) 0;
  }
  .target-results {
    list-style: none;
    margin: var(--space-1) 0 var(--space-3);
    padding: 0;
    max-height: 160px;
    overflow-y: auto;
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
  }
  .target-results li button {
    display: block;
    width: 100%;
    text-align: left;
    padding: var(--space-1-5) var(--space-2);
    background: none;
    border: none;
    cursor: pointer;
    font-size: var(--size-sm);
    line-height: var(--leading);
  }
  .target-results li button:hover {
    background: var(--surface-hover);
  }
  .target-folder {
    color: var(--text-muted);
    font-size: var(--size-xs);
    line-height: var(--leading);
  }
</style>
