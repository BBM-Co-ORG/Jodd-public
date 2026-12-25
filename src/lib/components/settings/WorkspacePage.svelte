<script lang="ts">
  // Settings › Workspace (spec 2026-11-30 §6): only the live P5 settings —
  // Daily Note, Templates and (desktop) Global Quick Capture. No inert
  // toggles for later phases.
  //
  // Save model (Settings.svelte): choices (account, template, the capture
  // toggle) apply at once; the two text fields (daily folder, shortcut) are
  // section forms covered by the page's one Save.
  import { onMount } from 'svelte';
  import SaveError from './SaveError.svelte';
  import type { PageSaveError, SectionForm } from '../../settings/sectionForm';
  import { activeAccounts, capabilitiesByAccount, canWrite, currentAccount } from '../../stores/notes';
  import { accountNameWithBackend } from '../../stores/listView';
  import { isAndroid } from '../../stores/platform';
  import { setWorkspaceModule, workspaceModules } from '../../stores/workspaceModules';
  import {
    DEFAULT_WORKSPACE_SETTINGS,
    createStarterTemplate,
    loadWorkspaceSettings,
    openDailyNote,
    refreshTemplates,
    saveWorkspaceSettings,
    templatePickerOpen,
    templates,
    workspaceSettings,
    type WorkspaceSettings,
  } from '../../daily/workspaceStore';
  import { settingsRoute } from '../../stores/ui';

  let { saveError = null }: { saveError?: PageSaveError } = $props();

  const TEMPLATES_NEED_FOLDERS = 'Templates need an account that can create folders.';

  const saved = $derived($workspaceSettings);
  let folderDraft = $state(DEFAULT_WORKSPACE_SETTINGS.daily_folder);
  let shortcutDraft = $state(DEFAULT_WORKSPACE_SETTINGS.global_capture_shortcut);
  let choiceError = $state('');
  let captureError = $state('');

  function syncDrafts(s: WorkspaceSettings): void {
    folderDraft = s.daily_folder;
    shortcutDraft = s.global_capture_shortcut;
  }

  onMount(() => {
    syncDrafts($workspaceSettings);
    void loadWorkspaceSettings().then(syncDrafts);
    void refreshTemplates();
  });

  /** Apply a choice at once, keeping the saved text fields as they are. */
  async function applyChoice(patch: Partial<WorkspaceSettings>): Promise<void> {
    choiceError = '';
    try {
      await saveWorkspaceSettings({ ...saved, ...patch });
    } catch (e) {
      choiceError = e instanceof Error ? e.message : String(e);
    }
  }

  async function toggleCapture(enabled: boolean): Promise<void> {
    captureError = '';
    try {
      await saveWorkspaceSettings({
        ...saved,
        global_capture_enabled: enabled,
        global_capture_shortcut: shortcutDraft.trim() || saved.global_capture_shortcut,
      });
    } catch (e) {
      captureError = e instanceof Error ? e.message : String(e);
    }
  }

  const dailyForm: SectionForm = {
    isDirty: () => folderDraft.trim() !== saved.daily_folder,
    save: async () => {
      const next = await saveWorkspaceSettings({ ...saved, daily_folder: folderDraft.trim() });
      folderDraft = next.daily_folder;
    },
  };

  const captureForm: SectionForm = {
    isDirty: () => shortcutDraft.trim() !== saved.global_capture_shortcut,
    save: async () => {
      captureError = '';
      try {
        const next = await saveWorkspaceSettings({ ...saved, global_capture_shortcut: shortcutDraft.trim() });
        shortcutDraft = next.global_capture_shortcut;
      } catch (e) {
        captureError = e instanceof Error ? e.message : String(e);
        throw e instanceof Error ? e : new Error(captureError);
      }
    },
  };

  /** The section-form contract (lib/settings/sectionForm.ts). Order = SaveError index. */
  export function forms(): SectionForm[] {
    return $isAndroid ? [dailyForm] : [dailyForm, captureForm];
  }

  // Template keys travel as `account_id\nuuid` so one <select> names both.
  const templateKey = $derived(
    saved.daily_template_account_id && saved.daily_template_uuid
      ? `${saved.daily_template_account_id}\n${saved.daily_template_uuid}`
      : '',
  );

  function pickTemplate(key: string): void {
    const [acct, uuid] = key ? key.split('\n') : [null, null];
    void applyChoice({ daily_template_account_id: acct || null, daily_template_uuid: uuid || null });
  }

  const multi = $derived($activeAccounts.length > 1);
  const templateAccount = $derived(
    $activeAccounts.find((a) => a.id === $currentAccount)?.id ?? $activeAccounts[0]?.id ?? null,
  );
  const canCreateTemplates = $derived(
    !!templateAccount && canWrite($capabilitiesByAccount[templateAccount], 'folders'),
  );

  function accountName(id: string): string {
    const a = $activeAccounts.find((x) => x.id === id);
    return a ? accountNameWithBackend(a, $activeAccounts) : id;
  }

  async function newTemplate(): Promise<void> {
    if (!templateAccount) return;
    const note = await createStarterTemplate(templateAccount);
    if (note) settingsRoute.set(null);
  }

  function openPicker(): void {
    settingsRoute.set(null);
    templatePickerOpen.set(true);
  }

  async function openToday(): Promise<void> {
    const res = await openDailyNote();
    if (res) settingsRoute.set(null);
  }
</script>

<section class="section" aria-labelledby="ws-daily">
  <h4 id="ws-daily">Daily Note</h4>
  <p class="help">One note per day, titled with the date, kept in one flat folder.</p>
  {#if choiceError}<p class="help error" role="alert">{choiceError}</p>{/if}
  {#if multi}
    <label class="field">
      <span class="label">Account</span>
      <select
        value={saved.daily_account_id ?? ''}
        onchange={(e) => void applyChoice({ daily_account_id: e.currentTarget.value || null })}
      >
        <option value="">First writable account</option>
        {#each $activeAccounts as a (a.id)}
          <option value={a.id}>{accountNameWithBackend(a, $activeAccounts)}</option>
        {/each}
      </select>
    </label>
  {/if}
  <SaveError error={saveError} index={0} />
  <label class="field">
    <span class="label">Folder</span>
    <input type="text" bind:value={folderDraft} placeholder="Notes/Daily" spellcheck="false" />
  </label>
  <label class="field">
    <span class="label">Template</span>
    <select value={templateKey} onchange={(e) => pickTemplate(e.currentTarget.value)}>
      <option value="">None (blank note)</option>
      {#each $templates as t (`${t.account_id}\n${t.uuid}`)}
        <option value={`${t.account_id}\n${t.uuid}`}>
          {t.title || 'Untitled'}{multi ? ` · ${accountName(t.account_id)}` : ''}
        </option>
      {/each}
    </select>
  </label>
  <div class="actions">
    <button type="button" class="link-btn" onclick={openToday} disabled={$activeAccounts.length === 0}>
      Open today’s Daily Note
    </button>
  </div>
</section>

<section class="section" aria-labelledby="ws-templates">
  <h4 id="ws-templates">Templates</h4>
  <p class="help">Notes in Notes/__Templates__. Use {'{{date}}'}, {'{{time}}'}, {'{{weekday}}'} and {'{{title}}'}.</p>
  <p class="help" data-template-count>
    {$templates.length === 1 ? '1 template' : `${$templates.length} templates`}
  </p>
  <div class="actions">
    <button type="button" class="link-btn" onclick={openPicker} disabled={$activeAccounts.length === 0}>
      New note from template…
    </button>
    <button type="button" class="link-btn" onclick={newTemplate} disabled={!canCreateTemplates}>
      New template
    </button>
  </div>
  {#if templateAccount && !canCreateTemplates}
    <p class="help" data-templates-need-folders>{TEMPLATES_NEED_FOLDERS}</p>
  {/if}
</section>

{#if !$isAndroid}
  <section class="section" aria-labelledby="ws-capture">
    <h4 id="ws-capture">Global Quick Capture</h4>
    <p class="help">A system-wide shortcut that opens a small capture box, even when Jodd is in the background.</p>
    <label class="check">
      <input
        type="checkbox"
        checked={saved.global_capture_enabled}
        onchange={(e) => void toggleCapture(e.currentTarget.checked)}
      />
      <span>Enable global shortcut</span>
    </label>
    <SaveError error={saveError} index={1} />
    <label class="field">
      <span class="label">Shortcut</span>
      <input
        type="text"
        bind:value={shortcutDraft}
        placeholder="CommandOrControl+Shift+Space"
        spellcheck="false"
        data-capture-shortcut
      />
    </label>
    {#if captureError}<p class="help error" role="alert" data-capture-error>{captureError}</p>{/if}
  </section>
{/if}

<section class="section" aria-labelledby="ws-modules">
  <h4 id="ws-modules">Workspace modules</h4>
  <p class="help">Show or hide workspace tools in the sidebar and editor. Your notes stay safe.</p>
  <details class="learn-more">
    <summary>Learn more</summary>
    <p>Hiding a module never deletes notes, saved views, templates, or agent folders, and background sync keeps running.</p>
  </details>
  <label class="check">
    <input
      type="checkbox"
      data-module-toggle="dailyTasks"
      checked={$workspaceModules.dailyTasks}
      onchange={(e) => setWorkspaceModule('dailyTasks', e.currentTarget.checked)}
    />
    <span>Daily &amp; Tasks</span>
  </label>
  <label class="check">
    <input
      type="checkbox"
      data-module-toggle="viewsProperties"
      checked={$workspaceModules.viewsProperties}
      onchange={(e) => setWorkspaceModule('viewsProperties', e.currentTarget.checked)}
    />
    <span>Views &amp; Properties</span>
  </label>
  <label class="check">
    <input
      type="checkbox"
      data-module-toggle="rightPane"
      checked={$workspaceModules.rightPane}
      onchange={(e) => setWorkspaceModule('rightPane', e.currentTarget.checked)}
    />
    <span>Right Context Pane</span>
  </label>
  <label class="check">
    <input
      type="checkbox"
      data-module-toggle="aiAgents"
      checked={$workspaceModules.aiAgents}
      onchange={(e) => setWorkspaceModule('aiAgents', e.currentTarget.checked)}
    />
    <span>AI &amp; Agents</span>
  </label>
</section>

<style>
  .section { margin-bottom: var(--space-6); }
  h4 { margin: 0 0 var(--space-1-5); font-size: var(--size-md); font-weight: var(--weight-semibold); }
  .help { font-size: var(--size-sm); color: var(--text-muted); margin: 0 0 var(--space-3); line-height: var(--leading); }
  .help.error { color: var(--danger); }
  .field { display: flex; flex-direction: column; gap: var(--space-1); margin: 0 0 var(--space-3); }
  .label { font-size: var(--size-sm); color: var(--text-secondary); }
  input[type='text'],
  select {
    width: 100%;
    box-sizing: border-box;
    padding: var(--space-1-5) var(--space-2);
    font: inherit;
    color: var(--text);
    background: var(--surface-panel);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
  }
  .check { display: flex; align-items: center; gap: var(--space-2); margin: 0 0 var(--space-3); font-size: var(--size); }
  .check input { background: var(--surface-panel); }
  .actions { display: flex; flex-wrap: wrap; gap: var(--space-3); margin: 0 0 var(--space-3); }
  .link-btn {
    background: none; border: none; color: var(--accent-action); cursor: pointer;
    padding: 0; font: inherit; font-size: var(--size-sm); text-decoration: underline;
  }
  .link-btn:disabled { color: var(--text-disabled); cursor: not-allowed; text-decoration: none; }
</style>
