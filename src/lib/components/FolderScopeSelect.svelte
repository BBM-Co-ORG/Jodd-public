<script lang="ts">
  // Which folder an AI action reads (Ask Jodd's "A folder and below", Studio):
  // any folder of the account, not only the one the list happens to show.
  // Opened from the phone Folders screen's AI ✦, no folder is open at all
  // (2026-12-09, S23 FE).
  //
  // The list is `list_folders`, the same SQLite read the Sidebar's tree uses —
  // never the remote. A folder hidden from AI is listed but cannot be picked,
  // so the person sees why it is missing rather than wondering.
  import { invoke } from '@tauri-apps/api/core';
  import { hiddenFromAi, aiHiddenFor } from '../stores/aiScope';
  import { stripWorkflowMarkers } from './sidebar/folderTree';

  let {
    accountId,
    value = $bindable(''),
    disabled = false,
    label = 'Folder',
    showLabel = true,
    onchange,
  }: {
    accountId: string | null;
    /** The folder path; '' while none is chosen. */
    value?: string;
    disabled?: boolean;
    label?: string;
    /** false: the select alone (aria-label carries the name), for a row of
     *  controls such as Ask Jodd's scope line. */
    showLabel?: boolean;
    onchange?: (path: string) => void;
  } = $props();

  // Tagged with the account it was read for, so another account's list is
  // never shown while the new one loads.
  let read = $state<{ acct: string; paths: string[] }>({ acct: '', paths: [] });
  $effect(() => {
    const acct = accountId;
    if (!acct) return;
    let live = true;
    invoke<string[]>('list_folders', { accountId: acct })
      .then((paths) => {
        if (live) read = { acct, paths: Array.isArray(paths) ? paths : [] };
      })
      .catch((e) => console.warn('FolderScopeSelect: list_folders failed', e));
    return () => {
      live = false;
    };
  });
  const paths = $derived(read.acct === accountId ? read.paths : []);
  // The chosen folder stays an option while the list loads (or if it is gone).
  const options = $derived(value && !paths.includes(value) ? [value, ...paths] : paths);

  /** `Notes/Work/__Daily__` → `Notes / Work / Daily`: the whole path, since
   *  two folders can share a leaf name. */
  function folderPathLabel(path: string): string {
    return path.split('/').map(stripWorkflowMarkers).join(' / ');
  }

  function pick(path: string) {
    value = path;
    onchange?.(path);
  }
</script>

<label class="folder-scope">
  {#if showLabel}<span class="folder-scope-label">{label}</span>{/if}
  <select
    class="field"
    aria-label={label}
    value={value}
    onchange={(e) => pick(e.currentTarget.value)}
    {disabled}
  >
    {#if !value}<option value="" disabled>Choose a folder</option>{/if}
    {#each options as p (p)}
      {@const hidden = aiHiddenFor($hiddenFromAi, accountId, p)}
      <option value={p} disabled={hidden}>{folderPathLabel(p)}{hidden ? ' (hidden from AI)' : ''}</option>
    {/each}
  </select>
</label>

<style>
  /* In Ask Jodd's scope row (a wrapping flex row) this label is a flex item,
     and a flex item's default `min-width: auto` is its content's width — the
     longest folder path in the list. The select's own `max-width: 100%` then
     only caps it at the already-grown label: on the S23 FE the box ran past
     the screen's right edge (2026-12-10). Measured in Chromium at 360 px:
     551 px wide without these two lines, 344 px with them. */
  .folder-scope {
    display: flex;
    flex-direction: column;
    min-width: 0;
    max-width: 100%;
    gap: var(--space-1-5);
    font-size: var(--size-sm);
    color: var(--text-secondary);
  }
  .folder-scope select {
    font-size: var(--size);
    line-height: var(--leading);
    padding: 5px 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface-editor);
    color: var(--text);
    max-width: 100%;
  }
</style>
