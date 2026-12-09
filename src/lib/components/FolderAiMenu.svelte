<script lang="ts">
  // The folder AI actions for the folder a list shows (2026-12-10), the same
  // ones a right-click / long-press on the folder offers (SidebarMenus) and
  // with the same gates. Two wrappers present it: FolderAiSheet on the phone
  // (the list screen's ✦) and NoteList's header popover on desktop and
  // tablet. Each passes `run`, which closes the wrapper its own way before
  // the chosen dialog opens.
  //
  //   Ask Jodd about this folder     → openAskWith({ kind: 'folder' })
  //   Generate with Studio…          → studioRequest
  //   Publish as Claude Code skill…  → skillRequest (desktop only: Claude
  //                                    Code does not run on Android)
  import Icon from './Icon.svelte';
  import { openAskWith } from '../stores/ui';
  import { capabilitiesByAccount, canWrite } from '../stores/notes';
  import { hiddenFromAi, aiHiddenFor } from '../stores/aiScope';
  import { isAndroid } from '../stores/platform';
  import { aiGate } from '../controllers/aiActions';
  import { studioRequest } from '../studio';
  import { skillRequest } from '../agentSkills';

  let {
    accountId,
    path,
    run,
    iconSize = 16,
  }: {
    accountId: string;
    /** A real folder label, never a sentinel. */
    path: string;
    /** Close the wrapper, then do `action`. */
    run: (action: () => void) => void;
    iconSize?: number;
  } = $props();

  const hidden = $derived(aiHiddenFor($hiddenFromAi, accountId, path));
  const writesNotes = $derived(canWrite($capabilitiesByAccount[accountId], 'notes'));
  // As SidebarMenus' folder menu: Ask and the skill are disabled only for a
  // folder hidden from AI; Studio also needs an account that takes notes (it
  // writes one); the skill is not offered for the root `Notes`, as there.
  const askGate = $derived(aiGate({ hidden }));
  const studioGate = $derived(aiGate({ canWrite: writesNotes, hidden }));
  const skillGate = $derived(aiGate({ hidden }));
  const showSkill = $derived(!$isAndroid && path !== 'Notes');

  function ask() {
    const scope = { kind: 'folder' as const, account_id: accountId, label: path };
    run(() => openAskWith(scope));
  }
  function studio() {
    const req = { accountId, label: path };
    run(() => studioRequest.set(req));
  }
  function skill() {
    const req = { accountId, folder: path };
    run(() => skillRequest.set(req));
  }
</script>

<button class="item" type="button" role="menuitem" onclick={ask} disabled={askGate.disabled}
  title={askGate.reason || 'Ask Jodd about the notes in this folder and its subfolders'}>
  <span class="icon"><Icon name="chat" size={iconSize} /></span>
  <span class="label">Ask Jodd about this folder</span>
</button>
{#if studioGate.show}
  <button class="item" type="button" role="menuitem" onclick={studio} disabled={studioGate.disabled}
    title={studioGate.reason || 'Generate a briefing, FAQ, timeline and more from this folder’s notes'}>
    <span class="icon"><Icon name="layers" size={iconSize} /></span>
    <span class="label">Generate with Studio…</span>
  </button>
{/if}
{#if showSkill}
  <button class="item" type="button" role="menuitem" onclick={skill} disabled={skillGate.disabled}
    title={skillGate.reason || 'Let Claude Code follow this folder’s notes as a skill'}>
    <span class="icon"><Icon name="terminal" size={iconSize} /></span>
    <span class="label">Publish as Claude Code skill…</span>
  </button>
{/if}
<!-- One reason line: hidden from AI is the only reason any row is disabled,
     and it is the same folder. -->
{#if askGate.reason}<p class="menu-reason">{askGate.reason}</p>{/if}

<style>
  /* The anchored popover's rows (as AiMenu). Inside a phone sheet,
     src/styles/sheet-menu.css styles them instead (its selectors outrank
     these). */
  .item {
    display: flex;
    align-items: center;
    gap: calc(var(--space-2) + var(--space-0-5));
    width: 100%;
    min-width: 220px;
    padding: var(--space-1-5) var(--space-3);
    background: none;
    border: none;
    border-radius: var(--radius);
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .item:hover:not(:disabled) {
    background: var(--surface-hover);
  }
  .item:disabled {
    cursor: default;
    opacity: 0.4;
  }
  .icon {
    display: inline-flex;
    flex-shrink: 0;
    color: var(--accent-action);
  }
  .label {
    flex: 1;
    white-space: nowrap;
  }
</style>
