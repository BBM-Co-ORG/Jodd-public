<script lang="ts">
  // Context menus and phone bottom sheets for the Sidebar: Folder menu,
  // Account header menu, and Tag menu. Split out of Sidebar.svelte with zero
  // behavior change.
  import Icon from '../Icon.svelte';
  import Modal from '../Modal.svelte';
  import { menuKeys } from '../../menuKeys';
  import { isAndroid } from '../../stores/platform';
  import type { Pane } from '../../stores/phoneNav';
  import {
    activeAccounts,
    currentAccount,
    capabilitiesByAccount,
    accountDisplay,
    canWrite,
  } from '../../stores/notes';
  import { extractModalOpen, openAskWith } from '../../stores/ui';
  import { hiddenFromAi, aiHiddenFor } from '../../stores/aiScope';
  import { aiGate } from '../../controllers/aiActions';
  import type { AskScope } from '../askScope';
  import { studioRequest } from '../../studio';
  import { skillRequest } from '../../agentSkills';
  import { viewName } from '../../viewName';
  import { syncBlocks, folderBlockReason } from '../../syncBlocks';
  import { pinnedFolders, isFolderPinned, setFolderPin } from '../../stores/folderPins';
  import { openNewNote } from '../../controllers/viewSelection';
  import { ALL_ACCOUNTS } from '../../stores/sidebarScope';
  import {
    type FolderRow,
    stripWorkflowMarkers,
    isProtectedAgentFolder,
    moveTargetState,
  } from './folderTree';
  import { fitMenuToViewport, fitSubmenu, fitSubmenuAt } from './menuPosition';

  type SheetModal = {
    requestClose(): Promise<boolean>;
    closeInto(pane: Pane, title?: string): boolean;
  };

  interface Props {
    phoneSheet: boolean;
    rowsByAccount: Record<string, FolderRow[]>;
    foldersByAccount: Record<string, string[]>;
    folderKindsByAccount: Record<string, Record<string, string>>;
    folderName: (accountId: string, path: string) => string;
    oncreatefolder: (accountId: string, parentPath: string | null) => void;
    onrenamefolder: (accountId: string, path: string) => void;
    onmovefolder: (accountId: string, src: string, newParent: string) => void;
    ondeletefolder: (accountId: string, path: string) => void;
    onrenametag: (accountId: string, tag: string) => void;
    ondeletetag: (accountId: string, tag: string) => void;
  }

  let {
    phoneSheet,
    rowsByAccount,
    foldersByAccount,
    folderKindsByAccount,
    folderName,
    oncreatefolder,
    onrenamefolder,
    onmovefolder,
    ondeletefolder,
    onrenametag,
    ondeletetag,
  }: Props = $props();

  // ─── Folder context menu ──────────────────────────────────────────────────
  let menuPath = $state<string | null>(null);
  let menuAccountId = $state<string | null>(null);
  let menuX = $state(0);
  let menuY = $state(0);
  let menuAdjustedX = $state(0);
  let menuAdjustedY = $state(0);
  let menuEl = $state<HTMLDivElement | undefined>(undefined);
  let folderSheet = $state<SheetModal | undefined>(undefined);
  // "Move to" is a second level inside the same sheet, not a floating flyout.
  let folderSheetLevel = $state<'root' | 'move'>('root');
  // The anchored menu's Move to flyout: open on hover (CSS), and held open by
  // a click, Enter or → (menuKeys), so it is not a pointer-only control.
  let moveOpen = $state(false);

  // ─── Account context menu ─────────────────────────────────────────────────
  let accountMenuId = $state<string | null>(null);
  let accountMenuX = $state(0);
  let accountMenuY = $state(0);
  let accountMenuAdjustedX = $state(0);
  let accountMenuAdjustedY = $state(0);
  let accountMenuEl = $state<HTMLDivElement | undefined>(undefined);
  let accountSheet = $state<SheetModal | undefined>(undefined);

  // ─── Tag context menu (right-click a sidebar tag) ─────────────────────────
  let tagMenuName = $state<string | null>(null);
  let tagMenuAccountId = $state<string | null>(null);
  let tagMenuX = $state(0);
  let tagMenuY = $state(0);
  let tagMenuAdjustedX = $state(0);
  let tagMenuAdjustedY = $state(0);
  let tagMenuEl = $state<HTMLDivElement | undefined>(undefined);

  // Capabilities & derived state for the currently open menus.
  const menuCanWriteNotes = $derived(
    canWrite(menuAccountId ? $capabilitiesByAccount[menuAccountId] : undefined, 'notes'),
  );
  const menuCanWriteFolders = $derived(
    canWrite(menuAccountId ? $capabilitiesByAccount[menuAccountId] : undefined, 'folders'),
  );
  const tagMenuCanWriteSidecars = $derived(
    canWrite(tagMenuAccountId ? $capabilitiesByAccount[tagMenuAccountId] : undefined, 'sidecars'),
  );

  const folderSheetTitle = $derived(
    menuPath === null ? '' : folderName(menuAccountId ?? '', menuPath),
  );
  // Delete is refused for a folder with sub-folders; the menu says so up
  // front instead of offering it and then refusing.
  const menuHasSubfolders = $derived(
    menuPath !== null &&
      menuAccountId !== null &&
      (foldersByAccount[menuAccountId] ?? []).some((p) => p.startsWith(`${menuPath}/`)),
  );
  const menuFolderPinned = $derived(isFolderPinned($pinnedFolders, menuAccountId, menuPath));
  // `backend::folder_pin_key` is None for these two: the pin stays here.
  const menuPinLocalOnly = $derived.by(() => {
    const kind = $activeAccounts.find((a) => a.id === menuAccountId)?.backend_kind;
    return kind === 'icloud' || kind === 'microsoft';
  });
  const menuBlockReason = $derived(
    menuPath !== null && menuAccountId !== null
      ? folderBlockReason($syncBlocks, menuAccountId, menuPath)
      : null,
  );

  // Disabled only for a folder hidden from AI; an account's AI data permission
  // is granted from the popup's own consent step, so it never disables these.
  const menuAiHidden = $derived(aiHiddenFor($hiddenFromAi, menuAccountId, menuPath));
  const askFolderGate = $derived(aiGate({ hidden: menuAiHidden }));
  const studioGate = $derived(aiGate({ canWrite: menuCanWriteNotes, hidden: menuAiHidden }));
  const skillGate = $derived(aiGate({ hidden: menuAiHidden }));

  const accountSheetTitle = $derived(
    accountMenuId === null
      ? ''
      : (() => {
          const a = $activeAccounts.find((x) => x.id === accountMenuId);
          return a ? accountDisplay(a) : accountMenuId;
        })(),
  );

  // The layout can leave "phone" (rotation) while a sheet is open. The sheet's
  // Modal then unmounts without onclose, so the menu state would stay set and
  // the anchored menu would appear at stale touch coordinates: close instead.
  // Entering the phone closes an anchored tag menu left open on the tablet:
  // the phone has no tag menu here, and rotating back must not revive it.
  let wasPhoneSheet = false;
  $effect.pre(() => {
    if (wasPhoneSheet && !phoneSheet) {
      clearFolderMenu();
      clearAccountMenu();
    }
    if (phoneSheet) clearTagMenu();
    wasPhoneSheet = phoneSheet;
  });

  // Viewport-fit (D9 fix): on render, measure the menu and snap left/top back
  // inside the viewport.
  $effect(() => {
    if (menuEl && menuPath !== null) {
      const pos = fitMenuToViewport(menuEl.getBoundingClientRect(), menuX, menuY);
      menuAdjustedX = pos.x;
      menuAdjustedY = pos.y;
    }
  });
  $effect(() => {
    if (accountMenuEl && accountMenuId !== null) {
      const pos = fitMenuToViewport(accountMenuEl.getBoundingClientRect(), accountMenuX, accountMenuY);
      accountMenuAdjustedX = pos.x;
      accountMenuAdjustedY = pos.y;
    }
  });
  $effect(() => {
    if (tagMenuEl && tagMenuName !== null) {
      const pos = fitMenuToViewport(tagMenuEl.getBoundingClientRect(), tagMenuX, tagMenuY);
      tagMenuAdjustedX = pos.x;
      tagMenuAdjustedY = pos.y;
    }
  });

  // The sheets' Modals own Esc and outside taps (their rows live in a
  // <dialog>, outside .folder-menu).
  $effect(() => {
    function onWindowKey(e: KeyboardEvent) {
      if (phoneSheet) return;
      if (e.key !== 'Escape') return;
      closeAll();
    }
    function onWindowPointerDown(e: PointerEvent) {
      if (phoneSheet) return;
      const target = e.target as HTMLElement;
      if (!target.closest('.folder-menu')) closeAll();
    }
    window.addEventListener('keydown', onWindowKey);
    window.addEventListener('pointerdown', onWindowPointerDown, true);
    return () => {
      window.removeEventListener('keydown', onWindowKey);
      window.removeEventListener('pointerdown', onWindowPointerDown, true);
    };
  });

  // ─── Imperative API for Sidebar.svelte ────────────────────────────────────
  export function openFolderMenu(e: MouseEvent, accountId: string, path: string): void {
    e.preventDefault();
    e.stopPropagation();
    menuX = e.clientX;
    menuY = e.clientY;
    // Seed adjusted coords with the raw click so the first frame paints at
    // a sensible position. The effect above will fix them up once menuEl
    // binds and we have a real bounding rect to measure against.
    menuAdjustedX = e.clientX;
    menuAdjustedY = e.clientY;
    menuAccountId = accountId;
    menuPath = path;
  }

  function clearFolderMenu(): void {
    menuPath = null;
    menuAccountId = null;
    folderSheetLevel = 'root';
    moveOpen = false;
  }

  // On a phone the menu is a sheet: close it through its Modal. An item that
  // navigates passes the pane it lands on, so the sheet's history entry
  // becomes that pane's and Back returns beneath it.
  export function closeFolderMenu(into?: Pane, title?: string): void {
    if (folderSheet) {
      if (into && folderSheet.closeInto(into, title)) return;
      void folderSheet.requestClose();
    } else {
      clearFolderMenu();
    }
  }

  export function openAccountMenu(e: MouseEvent, accountId: string): void {
    e.preventDefault();
    e.stopPropagation();
    closeFolderMenu();
    closeTagMenu();
    accountMenuX = e.clientX;
    accountMenuY = e.clientY;
    accountMenuAdjustedX = e.clientX;
    accountMenuAdjustedY = e.clientY;
    accountMenuId = accountId;
  }

  function clearAccountMenu(): void {
    accountMenuId = null;
  }

  export function closeAccountMenu(): void {
    if (accountSheet) void accountSheet.requestClose();
    else clearAccountMenu();
  }

  // `accountId: null` is the All accounts cloud: its menu explains, instead of
  // offering rename and delete, which act on one account (spec 2026-11-13 §3.5).
  export function openTagMenu(e: MouseEvent, accountId: string | null, tag: string): void {
    e.preventDefault();
    e.stopPropagation();
    tagMenuX = e.clientX;
    tagMenuY = e.clientY;
    tagMenuAdjustedX = e.clientX;
    tagMenuAdjustedY = e.clientY;
    tagMenuAccountId = accountId ?? ALL_ACCOUNTS;
    tagMenuName = tag;
  }

  function clearTagMenu(): void {
    tagMenuName = null;
    tagMenuAccountId = null;
  }

  // Desktop and tablet only: on the phone the tags (and their sheet) are
  // the Tags pane's (PhoneTagsPane.svelte), and this markup has no tag rows.
  export function closeTagMenu(): void {
    clearTagMenu();
  }

  export function closeAll(): void {
    closeFolderMenu();
    closeTagMenu();
    closeAccountMenu();
  }

  // ─── Menu item handlers ───────────────────────────────────────────────────
  function toggleFolderPin(accountId: string, path: string): void {
    const pinned = isFolderPinned($pinnedFolders, accountId, path);
    closeFolderMenu();
    void setFolderPin(accountId, path, !pinned);
  }

  function askAboutFolder(accountId: string, path: string): void {
    closeFolderMenu();
    openAskWith({ kind: 'folder', account_id: accountId, label: path });
  }

  function newNoteInFolder(accountId: string, path: string): void {
    // Opens the folder's list, then the new note: the sheet closes into the
    // list pane (the pane picking a folder lands on), and the selection below
    // pushes the note pane on top, exactly as without the sheet.
    closeFolderMenu('list', viewName(null, path, ''));
    openNewNote(accountId, path);
  }

  // Opens Research Studio's dialog (StudioModal, mounted by App) for this
  // folder. The menu closes first: on a phone it is a sheet, and the dialog
  // opens over the pane beneath it.
  function generateFromFolder(accountId: string, path: string): void {
    closeFolderMenu();
    studioRequest.set({ accountId, label: path });
  }

  // Publish as a Claude Code skill (spec 2026-11-05 §6.1): SkillDialog,
  // mounted by App, opens while `skillRequest` is set. Desktop only.
  function publishFolderAsSkill(accountId: string, path: string): void {
    closeFolderMenu();
    skillRequest.set({ accountId, folder: path });
  }

  function askAbout(scope: AskScope): void {
    closeAccountMenu();
    openAskWith(scope);
  }

  // The account and the dialog change in one synchronous step, as the
  // account header's button did (gotcha #28: the dialog's account-change
  // reset sees one change, before it opens).
  function makeNoteIn(accountId: string): void {
    closeAccountMenu();
    if ($currentAccount !== accountId) currentAccount.set(accountId);
    extractModalOpen.set(true);
  }
</script>

{#snippet folderMenuItems(onPhone: boolean)}
    <button role="menuitem" class="item" onclick={() => askAboutFolder(menuAccountId!, menuPath!)} disabled={askFolderGate.disabled}
      title={askFolderGate.reason || 'Ask Jodd about the notes in this folder and its subfolders'}>
      <span class="icon"><Icon name="chat" /></span>
      <span class="label">Ask Jodd about this folder</span>
    </button>
    <!-- One reason line for the menu: hidden from AI is the only reason
         either AI item here is disabled, and it is the same folder. -->
    {#if askFolderGate.reason}<p class="menu-reason">{askFolderGate.reason}</p>{/if}
    <div class="sep"></div>
    {#if menuCanWriteNotes}
    <button role="menuitem" class="item" onclick={() => newNoteInFolder(menuAccountId!, menuPath!)}>
      <span class="icon"><Icon name="note-plus" /></span>
      <span class="label">New note here</span>
    </button>
    {/if}
    <!-- Research Studio (spec 2026-10-23 §3). Hidden where "New note here"
         is, and disabled on a folder hidden from AI — Studio's backend
         refuses one, so offering it only led to a refusal. -->
    {#if studioGate.show}
    <button role="menuitem" class="item" onclick={() => generateFromFolder(menuAccountId!, menuPath!)} disabled={studioGate.disabled}
      title={studioGate.reason || 'Generate a briefing, FAQ, timeline and more from this folder’s notes'}>
      <span class="icon"><Icon name="layers" /></span>
      <span class="label">Generate with Studio…</span>
    </button>
    {/if}
    <!-- Claude Code runs only on desktop. The backend refuses a folder an
         agent may write; the dialog shows that refusal. -->
    {#if !$isAndroid && menuPath !== 'Notes'}
    <button role="menuitem" class="item" onclick={() => publishFolderAsSkill(menuAccountId!, menuPath!)} disabled={skillGate.disabled}
      title={skillGate.reason || 'Let Claude Code follow this folder’s notes as a skill'}>
      <span class="icon"><Icon name="terminal" /></span>
      <span class="label">Publish as Claude Code skill…</span>
    </button>
    {/if}
    {#if menuPath !== 'Notes'}
    <!-- Folder pin (spec 2026-12-10-folder-pins-design): offered on every
         backend; where the backend keeps no folder pins (iCloud, Outlook)
         the label says it stays on this device. -->
    <div class="sep"></div>
    <button role="menuitem" class="item" onclick={() => toggleFolderPin(menuAccountId!, menuPath!)}
      title={menuPinLocalOnly ? 'This account has nowhere to keep folder pins, so other devices won’t see it' : undefined}>
      <span class="icon"><Icon name="pin" /></span>
      <span class="label">{menuFolderPinned ? 'Unpin folder' : 'Pin folder'}{menuPinLocalOnly && !menuFolderPinned ? ' on this device' : ''}</span>
    </button>
    {/if}
    {#if menuCanWriteFolders}
    <div class="sep"></div>
    <button role="menuitem" class="item" onclick={() => oncreatefolder(menuAccountId!, menuPath)}>
      <span class="icon"><Icon name="plus" /></span>
      <span class="label">New sub-folder</span>
    </button>
    {/if}
    {#if menuCanWriteFolders && menuPath !== 'Notes' && !isProtectedAgentFolder(folderKindsByAccount[menuAccountId!] ?? {}, menuPath!)}
      <button role="menuitem" class="item" onclick={() => onrenamefolder(menuAccountId!, menuPath!)}>
        <span class="icon"><Icon name="pencil" /></span>
        <span class="label">Rename</span>
      </button>
      <!-- Delete grouped with the other direct actions above, rather than
           isolated after "Move to" — a browsable folder list, not a single
           action, so it sits last. Mirrors NoteContextMenu's ordering. -->
      <!-- Anchored menu keeps Delete before "Move to"; the phone sheet puts
           Delete last (ruling R17), below. -->
      {#if !onPhone}
      <div class="sep"></div>
      <button role="menuitem" class="item danger" onclick={() => ondeletefolder(menuAccountId!, menuPath!)} disabled={menuHasSubfolders}>
        <span class="icon"><Icon name="trash" /></span>
        <span class="label">Delete</span>
      </button>
      {#if menuHasSubfolders}<p class="menu-reason">Delete or move its folders first.</p>{/if}
      <div class="sep"></div>
      {/if}
      <!-- Hover flyout, not an inline list — matches NoteContextMenu's
           "Move to" exactly (same .submenu-anchor/.submenu/fitSubmenu
           mechanism). Folders skip the account-picker layer notes have
           because a folder can only move within its own account. -->
      {#if onPhone}
        <button role="menuitem" class="item has-submenu" type="button" onclick={() => (folderSheetLevel = 'move')}>
          <span class="icon"><Icon name="folder" /></span>
          <span class="label">Move to</span>
          <span class="chevron"><Icon name="chevron-right" size={12} /></span>
        </button>
      {:else}
      <div class="submenu-anchor" class:open={moveOpen} role="none" onmouseenter={fitSubmenu}>
        <button
          role="menuitem"
          class="item has-submenu"
          type="button"
          aria-haspopup="menu"
          aria-expanded={moveOpen}
          onclick={(e) => { moveOpen = !moveOpen; fitSubmenuAt((e.currentTarget as HTMLElement).parentElement!); }}
        >
          <span class="icon"><Icon name="folder" /></span>
          <span class="label">Move to</span>
          <span class="chevron"><Icon name="chevron-right" size={12} /></span>
        </button>
        <div class="submenu folder-list" role="menu" aria-label="Move to">
          {#each (rowsByAccount[menuAccountId!] ?? [])
            .map((r) => ({ ...r, _state: moveTargetState(menuPath!, r.path, folderKindsByAccount[menuAccountId!] ?? {}) }))
            .filter((r) => r._state !== 'hide') as r (r.path)}
            <button
              role="menuitem"
              class="item folder"
              class:current-location={r._state === 'parent'}
              style="padding-left: calc(var(--space-6) + {r.depth} * var(--space-3))"
              onclick={() => r._state === 'valid' && onmovefolder(menuAccountId!, menuPath!, r.path)}
              disabled={r._state === 'parent'}
              title={r._state === 'parent' ? `${r.path} — folder is already here` : r.path}
              type="button"
            >
              <span class="label">{stripWorkflowMarkers(r.name)}</span>
              {#if r._state === 'parent'}
                <span class="here-tag">(current)</span>
              {/if}
            </button>
          {/each}
        </div>
      </div>
      {/if}
      {#if onPhone}
      <div class="sep"></div>
      <button role="menuitem" class="item danger" onclick={() => ondeletefolder(menuAccountId!, menuPath!)} disabled={menuHasSubfolders}>
        <span class="icon"><Icon name="trash" /></span>
        <span class="label">Delete</span>
      </button>
      {#if menuHasSubfolders}<p class="menu-reason">Delete or move its folders first.</p>{/if}
      {/if}
    {:else if !menuCanWriteFolders && menuPath !== 'Notes'}
      <!-- Folder writes unavailable (Microsoft): an ordinary folder from the
           user's own Exchange mailbox, not a Jodd-managed workflow folder, so
           it must not be labeled as one. Permanent, not a gap: Graph cannot
           create an IPF.StickyNote container (docs/BACKEND-MICROSOFT.md), so
           the line must not promise that it will come. -->
      <div class="sep"></div>
      <p class="menu-reason">Outlook folders can't be renamed, moved or deleted from Jodd.</p>
    {:else if menuPath !== 'Notes'}
      <!-- An agent folder (isProtectedAgentFolder): agents write here — the
           agent workspace's `__Agent__`, or the folder jodd-mcp's allowlist
           names (`__Claude__`). Rename/Move/Delete are hidden because the
           allowlist names it: renaming or moving it would cut it off from
           the agents. New note and New sub-folder stay: the user may file
           into it. -->
      <div class="sep"></div>
      <p class="menu-reason">Agent folder: agents write here, so it can't be renamed or moved.</p>
    {/if}
    <!-- The row's alert icon, said in words: a tooltip never shows on touch.
         The full banner, with Try again, is NoteList's when the folder is
         open. -->
    {#if menuBlockReason}
      <div class="sep"></div>
      <p class="menu-reason">Not synced: {menuBlockReason}</p>
    {/if}
{/snippet}

{#if menuPath !== null && menuAccountId !== null}
  {#if phoneSheet}
    <Modal
      bind:this={folderSheet}
      phone="sheet"
      title={folderSheetTitle}
      onclose={clearFolderMenu}
    >
      <div class="sheet-menu" role="menu">
        {#if folderSheetLevel === 'move'}
          <button role="menuitem" class="item back-row" type="button" onclick={() => (folderSheetLevel = 'root')}>
            <span class="icon"><Icon name="chevron-left" /></span>
            <span class="label">Back</span>
          </button>
          <div class="sep"></div>
          {#each (rowsByAccount[menuAccountId!] ?? [])
            .map((r) => ({ ...r, _state: moveTargetState(menuPath!, r.path, folderKindsByAccount[menuAccountId!] ?? {}) }))
            .filter((r) => r._state !== 'hide') as r (r.path)}
            <button
              role="menuitem"
              class="item folder"
              class:current-location={r._state === 'parent'}
              style="padding-left: calc(var(--space-6) + {r.depth} * var(--space-4))"
              onclick={() => r._state === 'valid' && onmovefolder(menuAccountId!, menuPath!, r.path)}
              disabled={r._state === 'parent'}
              title={r._state === 'parent' ? `${r.path} — folder is already here` : r.path}
              type="button"
            >
              <span class="label">{stripWorkflowMarkers(r.name)}</span>
              {#if r._state === 'parent'}
                <span class="here-tag">(current)</span>
              {/if}
            </button>
          {/each}
        {:else}
          {@render folderMenuItems(true)}
        {/if}
      </div>
    </Modal>
  {:else}
    <div
      bind:this={menuEl}
      class="folder-menu"
      style="left: {menuAdjustedX}px; top: {menuAdjustedY}px"
      role="menu"
      aria-label="{folderSheetTitle} folder"
      tabindex="-1"
      use:menuKeys={{ onclose: () => closeFolderMenu() }}
    >
      {@render folderMenuItems(false)}
    </div>
  {/if}
{/if}

{#snippet accountMenuItems(accountId: string)}
    <button role="menuitem" class="item" onclick={() => askAbout({ kind: 'account', account_id: accountId })}
      title="Ask Jodd about the notes in this account">
      <span class="icon"><Icon name="chat" /></span>
      <span class="label">Ask Jodd about this account</span>
    </button>
    <!-- Make a note with AI, filed in this account (spec 2026-10-28 §5.3):
         the account header's old ✦ button moved here. Hidden where the
         account cannot write notes (controllers/aiActions.ts). -->
    {#if aiGate({ canWrite: canWrite($capabilitiesByAccount[accountId], 'notes'), hidden: false }).show}
    <button role="menuitem" class="item" onclick={() => makeNoteIn(accountId)}
      title="Make a note with AI, filed in this account">
      <span class="icon"><Icon name="sparkle" /></span>
      <span class="label">Make a note with AI in this account…</span>
    </button>
    {/if}
    <!-- The header's lock, said in words: a tooltip never shows on touch. -->
    {#if !canWrite($capabilitiesByAccount[accountId], 'folders')}
    <div class="sep"></div>
    <p class="menu-reason">Folders can't be created, renamed or moved from Jodd in this account.</p>
    {/if}
{/snippet}

{#if accountMenuId !== null}
  {#if phoneSheet}
    <Modal bind:this={accountSheet} phone="sheet" title={accountSheetTitle} onclose={clearAccountMenu}>
      <div class="sheet-menu" role="menu">
        {@render accountMenuItems(accountMenuId)}
      </div>
    </Modal>
  {:else}
    <div
      bind:this={accountMenuEl}
      class="folder-menu account-menu"
      style="left: {accountMenuAdjustedX}px; top: {accountMenuAdjustedY}px"
      role="menu"
      aria-label={accountSheetTitle}
      tabindex="-1"
      use:menuKeys={{ onclose: () => closeAccountMenu() }}
    >
      {@render accountMenuItems(accountMenuId)}
    </div>
  {/if}
{/if}

<!-- Tag context menu — Rename / Delete operate across every note in the
     account. Reuses .folder-menu styling. -->
{#snippet tagMenuItems()}
    {#if tagMenuAccountId === ALL_ACCOUNTS}
    <p class="menu-reason">Pick an account in For to rename or delete this tag.</p>
    {:else if tagMenuCanWriteSidecars}
    <button role="menuitem" class="item" onclick={() => onrenametag(tagMenuAccountId!, tagMenuName!)}>
      <span class="icon"><Icon name="pencil" /></span>
      <span class="label">Rename tag</span>
    </button>
    <button role="menuitem" class="item danger" onclick={() => ondeletetag(tagMenuAccountId!, tagMenuName!)}>
      <span class="icon"><Icon name="trash" /></span>
      <span class="label">Delete tag</span>
    </button>
    {:else}
    <p class="menu-reason">Tags can't be renamed or deleted in this account from Jodd.</p>
    {/if}
{/snippet}

{#if tagMenuName !== null && tagMenuAccountId !== null && !phoneSheet}
    <div
      bind:this={tagMenuEl}
      class="folder-menu"
      style="left: {tagMenuAdjustedX}px; top: {tagMenuAdjustedY}px;"
      role="menu"
      aria-label="#{tagMenuName}"
      tabindex="-1"
      use:menuKeys={{ onclose: () => closeTagMenu() }}
    >
      <div class="item header" aria-hidden="true">#{tagMenuName}</div>
      {@render tagMenuItems()}
    </div>
{/if}

<style>
  .folder-menu {
    position: fixed;
    min-width: 180px;
    background: var(--surface-panel);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-menu);
    padding: 4px;
    z-index: var(--z-popover);
    font-size: var(--size);
    /* No max-height/overflow-y here (unlike the old D9 fix): this menu is
       now a fixed handful of items since Move-to is a flyout, not an inline
       list — see .submenu-anchor below. overflow on this ancestor would
       clip the flyout, which is position:absolute; left:100% and escapes
       this box on purpose. The flyout's own .submenu.folder-list carries
       max-height/overflow-y for its potentially-long folder list instead. */
  }

  .folder-menu .item {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 7px 12px;
    background: none;
    border: none;
    cursor: pointer;
    text-align: left;
    color: var(--text);
    border-radius: var(--radius-sm);
  }

  .folder-menu .item:hover {
    background: var(--surface-hover);
  }

  /* As NoteContextMenu and NoteMoreMenu: a disabled AI item (hidden from AI)
     must look inert, hover included. */
  .folder-menu .item:disabled {
    cursor: default;
    opacity: 0.4;
    background: transparent;
  }

  .folder-menu .item.danger {
    color: var(--danger);
  }

  .folder-menu .item.header {
    color: var(--text-muted);
    font-size: var(--size-xs);
    text-transform: uppercase;
    letter-spacing: 0.5px;
    cursor: default;
    padding-top: 6px;
    padding-bottom: 4px;
  }

  .folder-menu .item.header:hover {
    background: none;
  }

  .folder-menu .item.folder {
    padding-top: 5px;
    padding-bottom: 5px;
  }

  /* D10: parent row appears in the move-to list but disabled, with a
     "(current)" tag, so the user sees that the parent exists rather than
     thinking the folder vanished. Pointer cursor neutralized; hover
     background suppressed so it reads as inert. */
  .folder-menu .item.folder.current-location {
    color: var(--text-muted);
    cursor: default;
  }
  .folder-menu .item.folder.current-location:hover {
    background: none;
  }
  .folder-menu .here-tag {
    margin-left: 6px;
    font-size: var(--size-xs);
    color: var(--text-muted);
    font-style: italic;
  }

  .folder-menu .icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 16px;
    text-align: center;
    flex-shrink: 0;
  }

  .folder-menu .label {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    line-height: var(--leading);
  }

  .folder-menu .sep {
    height: 1px;
    background: var(--surface-active);
    margin: 4px 8px;
  }

  /* "Move to" hover flyout — ported from NoteContextMenu's .submenu-anchor
     so both context menus' Move-to behaves identically. */
  .folder-menu .submenu-anchor {
    position: relative;
  }
  .folder-menu .submenu-anchor > .submenu {
    display: none;
    position: absolute;
    left: 100%;
    top: -4px;
    min-width: 180px;
    background: var(--surface-panel);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-menu);
    padding: 4px;
    z-index: calc(var(--z-popover) + 1);
  }
  :global(.folder-menu .submenu-anchor > .submenu.flip-left) {
    left: auto;
    right: 100%;
  }
  .folder-menu .submenu-anchor > .submenu.folder-list {
    max-height: 60vh;
    max-width: 280px;
    overflow-y: auto;
  }
  .folder-menu .submenu-anchor:hover > .submenu,
  .folder-menu .submenu-anchor.open > .submenu {
    display: block;
  }
  .folder-menu .chevron {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: 0 0 auto;
    margin-left: auto;
    color: var(--text-disabled);
    font-size: var(--size-xs);
  }
  .folder-menu .item.has-submenu {
    cursor: default;
  }

  /* ─── Phone bottom sheets (the folder menu) ────────────────────────────
     The rows are src/styles/sheet-menu.css, shared by every sheet menu; only
     this menu's own row kinds are here. Tokens only. */
  .sheet-menu .item.folder.current-location {
    color: var(--text-muted);
    cursor: default;
  }
  .sheet-menu .here-tag {
    font-size: var(--size-xs);
    color: var(--text-muted);
    font-style: italic;
  }
</style>
