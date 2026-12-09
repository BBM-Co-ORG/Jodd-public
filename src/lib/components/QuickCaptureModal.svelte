<script lang="ts">
  // Quick Capture (spec 2026-11-30 §6.3): a small local-first capture box,
  // opened by the desktop global shortcut (`quick-capture-open`) or the
  // Command Palette. Cmd/Ctrl+Enter saves into Notes/Inbox (Notes on an
  // account that cannot create folders); the sync worker pushes it later.
  import { untrack } from 'svelte';
  import Modal from './Modal.svelte';
  import { activeAccounts, capabilitiesByAccount, canWrite, currentAccount } from '../stores/notes';
  import { accountNameWithBackend } from '../stores/listView';
  import { writableAccounts, defaultAccount } from '../capture';
  import { showToast } from '../stores/toast';
  import { quickCaptureOpen, saveQuickCapture } from '../daily/workspaceStore';

  let title = $state('');
  let text = $state('');
  let accountId = $state<string | null>(null);
  let busy = $state(false);
  let errorMsg = $state('');
  let textArea: HTMLTextAreaElement | undefined = $state();

  const targets = $derived(writableAccounts($activeAccounts, $capabilitiesByAccount));
  const destination = $derived(
    accountId && canWrite($capabilitiesByAccount[accountId], 'folders') ? 'Notes/Inbox' : 'Notes',
  );
  const dirty = $derived(text.trim() !== '' || title.trim() !== '');

  // Each opening starts clean, in the current account when it can take notes.
  $effect(() => {
    if (!$quickCaptureOpen) return;
    untrack(() => {
      title = '';
      text = '';
      errorMsg = '';
      busy = false;
      accountId = defaultAccount(targets, $currentAccount);
      queueMicrotask(() => textArea?.focus());
    });
  });

  function close(): void {
    quickCaptureOpen.set(false);
  }

  async function save(): Promise<void> {
    if (busy || !accountId || !text.trim()) return;
    busy = true;
    errorMsg = '';
    try {
      await saveQuickCapture({ accountId, text, title });
      // Clear first so the dirty guard does not ask about a saved capture.
      text = '';
      title = '';
      close();
      showToast(`Saved to ${destination}`);
    } catch (e) {
      errorMsg = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }

  function onKey(e: KeyboardEvent): void {
    if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      void save();
    }
  }
</script>

{#if $quickCaptureOpen}
  <Modal
    title="Quick Capture"
    size="md"
    phone="sheet"
    {dirty}
    onclose={close}
    primary={{
      label: busy ? 'Saving…' : 'Save',
      onclick: () => void save(),
      disabled: !accountId || !text.trim(),
      busy,
    }}
  >
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="capture" onkeydown={onKey}>
      {#if targets.length === 0}
        <p class="hint" data-no-target>Add an account that can save notes to capture here.</p>
      {:else}
        {#if targets.length > 1}
          <label class="field">
            <span class="label">Account</span>
            <select bind:value={accountId} disabled={busy}>
              {#each targets as a (a.id)}
                <option value={a.id}>{accountNameWithBackend(a, $activeAccounts)}</option>
              {/each}
            </select>
          </label>
        {/if}
        <input
          class="title"
          type="text"
          bind:value={title}
          placeholder="Title (optional)"
          aria-label="Title"
          disabled={busy}
        />
        <textarea
          bind:this={textArea}
          bind:value={text}
          rows="6"
          placeholder="What’s on your mind?"
          aria-label="Capture text"
          disabled={busy}
        ></textarea>
        <p class="hint" data-destination>Saves to {destination} · ⌘/Ctrl+Enter</p>
      {/if}
      {#if errorMsg}<p class="hint error" role="alert">{errorMsg}</p>{/if}
    </div>
  </Modal>
{/if}

<style>
  .capture { display: flex; flex-direction: column; gap: var(--space-2); }
  .field { display: flex; flex-direction: column; gap: var(--space-1); }
  .label { font-size: var(--size-sm); color: var(--text-secondary); }
  select,
  .title,
  textarea {
    width: 100%;
    box-sizing: border-box;
    padding: var(--space-1-5) var(--space-2);
    font: inherit;
    color: var(--text);
    background: var(--surface-panel);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
  }
  textarea { resize: vertical; line-height: var(--leading); }
  .hint { margin: 0; font-size: var(--size-sm); color: var(--text-muted); line-height: var(--leading); }
  .hint.error { color: var(--danger); }
</style>
