<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { bytesToBase64 } from '../extract/helpers';

  let {
    busy,
    onExtracted,
  }: {
    busy: boolean;
    onExtracted: (text: string, suggestedTitle: string) => void;
  } = $props();

  let pdfInputEl = $state<HTMLInputElement | undefined>();
  let pdfBusy = $state(false);
  let pdfError = $state('');

  async function onPdfPicked(e: Event): Promise<void> {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    pdfBusy = true;
    pdfError = '';
    try {
      const bytes = new Uint8Array(await file.arrayBuffer());
      const text = await invoke<string>('extract_pdf_text', { bytesB64: bytesToBase64(bytes) });
      onExtracted(text, file.name.replace(/\.pdf$/i, ''));
    } catch (err) {
      pdfError = err instanceof Error ? err.message : String(err);
    } finally {
      pdfBusy = false;
    }
  }
</script>

<button type="button" class="link-button" onclick={() => pdfInputEl?.click()} disabled={busy || pdfBusy}>
  {pdfBusy ? 'Reading PDF…' : 'Import PDF…'}
</button>
<input
  bind:this={pdfInputEl}
  type="file"
  accept="application/pdf,.pdf"
  class="visually-hidden"
  aria-hidden="true"
  tabindex="-1"
  onchange={onPdfPicked}
/>
{#if pdfError}<p class="pdf-error" role="alert">{pdfError}</p>{/if}

<style>
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    padding: 0;
    margin: -1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
    border: 0;
  }
  .link-button {
    background: none;
    border: none;
    padding: 0;
    margin: 0 0 var(--space-2);
    color: var(--accent-action);
    font: inherit;
    font-size: var(--size-sm);
    text-decoration: underline;
    cursor: pointer;
  }
  .link-button:disabled { color: var(--text-muted); cursor: default; }
  .pdf-error { flex-basis: 100%; margin: 0 0 var(--space-2); font-size: var(--size-sm); color: var(--danger); }
</style>
