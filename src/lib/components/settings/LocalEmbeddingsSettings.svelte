<script lang="ts">
  // Settings › AI › Local Embeddings (Phase 5a): opt-in local `/v1/embeddings`
  // index for Hybrid Search (FTS5 + cosine similarity). Text fields follow the
  // Settings SectionForm contract; the toggle applies at once.
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import type { SectionForm } from '../../settings/sectionForm';

  interface EmbeddingStatus {
    enabled: boolean;
    endpoint: string;
    model: string;
    indexed_notes: number;
    total_notes: number;
  }

  let enabled = $state(false);
  let savedEndpoint = $state('http://127.0.0.1:11434/v1/embeddings');
  let savedModel = $state('bge-m3');
  let endpointDraft = $state('http://127.0.0.1:11434/v1/embeddings');
  let modelDraft = $state('bge-m3');
  let indexedNotes = $state(0);
  let totalNotes = $state(0);
  let busy = $state(false);
  let msg = $state('');

  function applyStatus(s: EmbeddingStatus): void {
    enabled = s.enabled;
    savedEndpoint = s.endpoint;
    savedModel = s.model;
    endpointDraft = s.endpoint;
    modelDraft = s.model;
    indexedNotes = s.indexed_notes;
    totalNotes = s.total_notes;
  }

  onMount(async () => {
    try {
      const s = await invoke<EmbeddingStatus>('get_embedding_status');
      applyStatus(s);
    } catch {
      /* initial defaults stay */
    }
  });

  async function toggleEnabled(next: boolean): Promise<void> {
    msg = '';
    try {
      const s = await invoke<EmbeddingStatus>('save_embedding_settings', {
        config: {
          enabled: next,
          endpoint: endpointDraft.trim() || savedEndpoint,
          model: modelDraft.trim() || savedModel,
        },
      });
      applyStatus(s);
    } catch (e) {
      msg = e instanceof Error ? e.message : String(e);
    }
  }

  async function indexNow(): Promise<void> {
    if (busy) return;
    busy = true;
    msg = '';
    try {
      const s = await invoke<EmbeddingStatus>('index_note_embeddings_now');
      applyStatus(s);
    } catch (e) {
      msg = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }

  export function isDirty(): boolean {
    return endpointDraft.trim() !== savedEndpoint || modelDraft.trim() !== savedModel;
  }

  export async function save(): Promise<void> {
    const s = await invoke<EmbeddingStatus>('save_embedding_settings', {
      config: {
        enabled,
        endpoint: endpointDraft.trim(),
        model: modelDraft.trim(),
      },
    });
    applyStatus(s);
  }

  const _sectionForm: SectionForm = { isDirty, save };
  void _sectionForm;
</script>

<div class="embed-settings">
  <p class="help">Optional local embedding server for semantic search and Ask recall.</p>
  <label class="check">
    <input
      type="checkbox"
      data-embed-toggle
      checked={enabled}
      onchange={(e) => void toggleEnabled(e.currentTarget.checked)}
    />
    <span>Enable local embeddings</span>
  </label>
  <label class="field">
    <span class="label">Endpoint</span>
    <input
      type="text"
      bind:value={endpointDraft}
      placeholder="http://127.0.0.1:11434/v1/embeddings"
      spellcheck="false"
      data-embed-endpoint
    />
  </label>
  <label class="field">
    <span class="label">Model</span>
    <input
      type="text"
      bind:value={modelDraft}
      placeholder="bge-m3"
      spellcheck="false"
      data-embed-model
    />
  </label>
  <div class="status-row">
    <span class="status" data-embed-status>{indexedNotes} / {totalNotes} notes indexed</span>
    <button type="button" class="link-btn" disabled={!enabled || busy} onclick={indexNow}>
      {busy ? 'Indexing…' : 'Index now'}
    </button>
  </div>
  {#if msg}<p class="help err" role="alert" data-embed-error>{msg}</p>{/if}
</div>

<style>
  .embed-settings { display: flex; flex-direction: column; gap: var(--space-2); }
  .help { font-size: var(--size-sm); color: var(--text-muted); margin: 0; line-height: var(--leading); }
  .help.err { color: var(--danger); }
  .check { display: flex; align-items: center; gap: var(--space-2); font-size: var(--size); }
  .check input { background: var(--surface-panel); }
  .field { display: flex; flex-direction: column; gap: var(--space-1); }
  .label { font-size: var(--size-sm); color: var(--text-secondary); }
  input[type='text'] {
    width: 100%;
    box-sizing: border-box;
    padding: var(--space-1-5) var(--space-2);
    font: inherit;
    color: var(--text);
    background: var(--surface-panel);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
  }
  .status-row { display: flex; align-items: center; gap: var(--space-3); font-size: var(--size-sm); }
  .status { color: var(--text-muted); }
  .link-btn {
    background: none; border: none; color: var(--accent-action); cursor: pointer;
    padding: 0; font: inherit; font-size: var(--size-sm); text-decoration: underline;
  }
  .link-btn:disabled { color: var(--text-disabled); cursor: not-allowed; text-decoration: none; }
</style>
