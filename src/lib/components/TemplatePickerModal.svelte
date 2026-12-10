<script lang="ts">
  // New note from template (spec 2026-11-30 §6.1): every template across the
  // active accounts, applied into the folder being viewed (Notes when the
  // view is not a real folder). Applying works on any account that can save
  // notes — Microsoft included; only creating templates needs folders.
  import { untrack } from 'svelte';
  import Modal from './Modal.svelte';
  import {
    activeAccounts,
    capabilitiesByAccount,
    canWrite,
    currentAccount,
    selectedFolder,
    selectedSmartFolder,
  } from '../stores/notes';
  import { accountNameWithBackend } from '../stores/listView';
  import { writableAccounts, defaultAccount } from '../capture';
  import { isWorkspaceSystemFolder } from './sidebar/folderTree';
  import {
    createNoteFromTemplate,
    createStarterTemplate,
    refreshTemplates,
    templatePickerOpen,
    templates,
    type TemplateSummary,
  } from '../daily/workspaceStore';

  const TEMPLATES_NEED_FOLDERS = 'Templates need an account that can create folders.';

  let title = $state('');
  let accountId = $state<string | null>(null);
  let busy = $state(false);

  const targets = $derived(writableAccounts($activeAccounts, $capabilitiesByAccount));
  const multi = $derived($activeAccounts.length > 1);
  const canCreateTemplates = $derived(!!accountId && canWrite($capabilitiesByAccount[accountId], 'folders'));

  // The folder being viewed, when it is a real folder of the target account —
  // never __Templates__ or __Views__, where a new note would become one.
  const folder = $derived.by(() => {
    const f = $selectedFolder;
    const real =
      !$selectedSmartFolder && f && f !== '__ALL__' && f !== '__TRASH__' && !isWorkspaceSystemFolder(f);
    return real && accountId === $currentAccount ? f : 'Notes';
  });

  $effect(() => {
    if (!$templatePickerOpen) return;
    untrack(() => {
      title = '';
      busy = false;
      accountId = defaultAccount(targets, $currentAccount);
      void refreshTemplates();
    });
  });

  function close(): void {
    templatePickerOpen.set(false);
  }

  function accountName(id: string): string {
    const a = $activeAccounts.find((x) => x.id === id);
    return a ? accountNameWithBackend(a, $activeAccounts) : id;
  }

  async function apply(t: TemplateSummary): Promise<void> {
    if (busy || !accountId) return;
    busy = true;
    const note = await createNoteFromTemplate({
      accountId,
      folder,
      templateAccountId: t.account_id,
      templateUuid: t.uuid,
      title,
    });
    busy = false;
    if (note) close();
  }

  async function newTemplate(): Promise<void> {
    if (busy || !accountId || !canCreateTemplates) return;
    busy = true;
    const note = await createStarterTemplate(accountId);
    busy = false;
    if (note) close();
  }
</script>

{#if $templatePickerOpen}
  <Modal title="New note from template" size="md" phone="sheet" onclose={close}>
    <div class="picker">
      {#if targets.length === 0}
        <p class="hint" data-no-target>Add an account that can save notes to use templates.</p>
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
          placeholder="Note title (optional)"
          aria-label="Note title"
          disabled={busy}
        />
        <p class="hint" data-target-folder>Creates the note in {folder}</p>
        {#if $templates.length === 0}
          <p class="hint" data-empty>No templates yet. A template is any note in Notes/__Templates__.</p>
        {:else}
          <ul class="list">
            {#each $templates as t (`${t.account_id}\n${t.uuid}`)}
              <li>
                <button type="button" class="tmpl" data-template={t.uuid} disabled={busy} onclick={() => void apply(t)}>
                  <span class="tmpl-head">
                    <span class="tmpl-title">{t.title || 'Untitled'}</span>
                    {#if multi}<span class="badge">{accountName(t.account_id)}</span>{/if}
                  </span>
                  {#if t.preview}<span class="tmpl-preview">{t.preview}</span>{/if}
                </button>
              </li>
            {/each}
          </ul>
        {/if}
        <div class="actions">
          <button type="button" class="link-btn" data-new-template disabled={busy || !canCreateTemplates} onclick={newTemplate}>
            New template
          </button>
        </div>
        {#if accountId && !canCreateTemplates}
          <p class="hint" data-templates-need-folders>{TEMPLATES_NEED_FOLDERS}</p>
        {/if}
      {/if}
    </div>
  </Modal>
{/if}

<style>
  .picker { display: flex; flex-direction: column; gap: var(--space-2); }
  .field { display: flex; flex-direction: column; gap: var(--space-1); }
  .label { font-size: var(--size-sm); color: var(--text-secondary); }
  select,
  .title {
    width: 100%;
    box-sizing: border-box;
    padding: var(--space-1-5) var(--space-2);
    font: inherit;
    color: var(--text);
    background: var(--surface-panel);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
  }
  .hint { margin: 0; font-size: var(--size-sm); color: var(--text-muted); line-height: var(--leading); }
  .list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: var(--space-1); }
  .tmpl {
    display: flex;
    flex-direction: column;
    gap: var(--space-0-5);
    width: 100%;
    padding: var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: none;
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .tmpl:hover:not(:disabled) { background: var(--surface-hover); }
  .tmpl:disabled { cursor: default; }
  .tmpl-head { display: flex; align-items: center; gap: var(--space-2); min-width: 0; }
  .tmpl-title {
    flex: 1;
    min-width: 0;
    font-weight: var(--weight-semibold);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .tmpl-preview {
    font-size: var(--size-sm);
    color: var(--text-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .badge {
    flex-shrink: 0;
    font-size: var(--size-xs);
    color: var(--text-muted);
    background: var(--surface-badge);
    padding: var(--space-0-5) var(--space-1-5);
    border-radius: var(--radius-sm);
  }
  .actions { display: flex; gap: var(--space-3); }
  .link-btn {
    background: none; border: none; color: var(--accent-action); cursor: pointer;
    padding: 0; font: inherit; font-size: var(--size-sm); text-decoration: underline;
  }
  .link-btn:disabled { color: var(--text-disabled); cursor: not-allowed; text-decoration: none; }
</style>
