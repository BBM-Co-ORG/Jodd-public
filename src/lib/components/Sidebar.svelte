<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { notes, selectedNote, selectedFolder, accounts, activeAccounts, currentAccount, noteIndex, folderRefreshSignal, hydratedFolders, selectedTags, tagScope, tagsByAccount, accountDisplay, backendLabel, selectedSmartFolder, navigateToFolder, capabilitiesByAccount, setAccountCapabilities, shouldShowTrash, canWrite, error, type BackendCapabilities, type SmartFolderKind } from '../stores/notes';
  import { navRows } from '../navRows';
  import { partitionAccounts } from '../stores/accountStatus';
  import { accountNoteTotal, folderCounts } from '../folderCounts';
  import { isAndroid, isMacos, supportsIcloud } from '../stores/platform';
  import { navigateToPane } from '../stores/phoneNav';
  import { androidLayoutMode } from '../stores/viewport';
  import { displayTitle } from '../textDisplay';
  import { longpress } from '../longpress';
  import type { Account } from '../types';
  import { aboutModalOpen, settingsRoute, localFolderBusy, organizeAccount, dupReviewAccount, dupCleanupResult, commandPaletteOpen } from '../stores/ui';
  import { hotkeyLabel } from '../appHotkeys';
  import { dupStats, scheduleDupStatsRefresh, extraGmailCopies } from '../stores/dupStats';
  import { onMount, onDestroy, createEventDispatcher, tick } from 'svelte';
  import { getVersion } from '@tauri-apps/api/app';
  import { get } from 'svelte/store';
  import { workspaceModules } from '../stores/workspaceModules';
  import Icon from './Icon.svelte';
  import AiJobsBadge from './AiJobsBadge.svelte';
  import { SMART_FOLDER_NAMES } from '../viewName';
  import { plural } from '../errorText';
  import { SMART_FOLDER_ROWS, SMART_FOLDER_KINDS } from '../smartFolders';
  import PromptDialogs from './PromptDialogs.svelte';
  import Popover from './Popover.svelte';
  import AiMenu from './AiMenu.svelte';
  import {
    removeAccount as removeAccountAction, setAccountActive,
    startAddAccount, totalPending, type AddAccountKind,
    stopWaiting as stopWaitingAction, STOP_WAITING_FAILED,
  } from '../controllers/accountActions';
  import {
    createFolderUnder as createFolderUnderAction,
    renameFolder as renameFolderAction,
    moveFolderTo as moveFolderToAction,
    deleteFolder as deleteFolderAction,
    type FolderActionDeps,
  } from '../controllers/folderActions';
  import { createAccountPolling } from '../controllers/accountPolling';
  import {
    type FolderRow,
    ancestorPaths,
    buildRows,
    isRowVisible,
    rowHasChildren,
    pinnedFolderRows,
    pinnedNoteRows,
    splitAccountRows,
    stripWorkflowMarkers,
  } from './sidebar/folderTree';
  import { syncBlocks, refreshSyncBlocks, folderBlockReason } from '../syncBlocks';
  import { renameTag as renameTagAction, deleteTag as deleteTagAction } from '../controllers/tagActions';
  import type { ConfirmOptions } from '../controllers/confirmGate';
  import {
    selectFolder as selectFolderView, toggleTag as toggleTagView,
    selectSmartFolder as selectSmartFolderView, selectView as selectSavedView,
  } from '../controllers/viewSelection';
  import WorkspaceStrip from './sidebar/WorkspaceStrip.svelte';
  import { viewsByAccount, viewGroupsFor, viewIcon, createView, VIEWS_NEED_FOLDERS } from '../views/viewsStore';
  import { openCreatedNote } from '../openCreatedNote';
  import PhoneFolders from './sidebar/PhoneFolders.svelte';
  import { pinnedFolders, pinEpoch, applyPinnedFolders } from '../stores/folderPins';
  import ScopePicker from './sidebar/ScopePicker.svelte';
  import AccountPanel from './sidebar/AccountPanel.svelte';
  import TagCloud from './sidebar/TagCloud.svelte';
  import SidebarMenus from './sidebar/SidebarMenus.svelte';
  import { byUse, unionTags } from '../tagOrder';
  import { scope, ALL_ACCOUNTS } from '../stores/sidebarScope';
  import { loadViewsOpen, saveViewsOpen, loadTagsOpen, saveTagsOpen, loadCollapsedAccounts, toggleCollapsedAccount, loadCollapsedPinned, toggleCollapsedPinned } from '../sidebarFolds';
  import { accountDotState, accountHeaderMark, type AccountDot } from '../accountDot';
  import { isSignedOut, reconnectKind } from '../controllers/authLoss';
  import { accountNameBesideBackend, accountNameWithBackend, currentListTitle } from '../stores/listView';

  // `count_pending_pushes`' shape and its two totals live with the account
  // actions (controllers/accountActions.ts): the Inactive-group poll below
  // and the remove-account confirmation must sum the same fields.

  // Width is owned by App.svelte so the user can drag a resizer between panes.
  // Default keeps the original 200px look if the parent doesn't pass one.
  export let width: number = 200;
  // Set by TabletChrome: the Sidebar sits under (drawer) or beside (column)
  // the tablet top bar. Its header then takes the bar's padding and height,
  // so "JODD" lines up with "☰ <view>" (Galaxy Tab S7, 2026-10-21: it sat
  // higher), and the persistent column drops ‹ — ☰ already toggles it. The
  // drawer keeps ‹: there ☰ is under the scrim.
  export let tabletFrame: 'column' | 'drawer' | null = null;
  // `pick`: the user picked a view here (a folder, a tag, a Smart Folder, an
  // account's Notes). The tablet drawer closes on it (spec §5.4) — an event,
  // not a store diff, so re-picking the view already shown closes it too.
  const dispatch = createEventDispatcher<{ collapse: void; pick: void }>();

  // Per-path expand state for the folder tree. Defaults to expanded for the
  // implicit "Notes" root of every account so a fresh session still shows
  // top-level folders without the user having to twist them open. Other
  // sub-folders start collapsed (file-explorer convention).
  let expandedPaths: Record<string, boolean> = {};

  // Guards the one-time Notes-root auto-expand below. A plain boolean, not
  // `!expandedPaths['Notes']` — that check couldn't tell "never touched" apart
  // from "user just collapsed it" (both falsy), so the effect kept re-forcing
  // Notes back open on every $activeAccounts change, including the one caused
  // by the collapse click itself re-running this same reactive block.
  let hasAutoExpandedNotesRoot = false;

  // Last $selectedFolder the ancestor-auto-expand block below has already
  // processed — see that block's comment for why this gate is needed.
  let lastAutoExpandedSelection: string | null = null;

  function toggleExpand(e: MouseEvent | KeyboardEvent, path: string) {
    e.stopPropagation();
    expandedPaths = { ...expandedPaths, [path]: !expandedPaths[path] };
  }


  // FolderRow, isRowVisible, rowHasChildren, stripWorkflowMarkers: sidebar/folderTree.ts.

  // Per-account folder cache. Each account's "Notes/..." labels — including
  // empty ones the user just created — live here. Keyed by accountId.
  // Apple Notes uses the same model: each account section has its own tree.
  let foldersByAccount: Record<string, string[]> = {};

  // Per-account path → kind map ('user' | 'system_workflow' | 'smart_query').
  // Populated alongside foldersByAccount via list_folder_kinds (Task 16).
  // Paths missing from the map default to 'user' at the render site — most
  // notably the implicit "Notes" root, which has no cache row until first sync.
  let folderKindsByAccount: Record<string, Record<string, string>> = {};

  // Latest-call-wins sequence number. Multiple refreshFolders can be in
  // flight at once — the reactive `$: if ($activeAccounts...)` fires whenever
  // accounts change, and post-add flows bump $folderRefreshSignal too.
  // Without this counter, an in-flight call started with the OLD account
  // list could finish AFTER one that saw the NEW list and silently
  // overwrite the new account's folders with undefined.
  let refreshFoldersSeq = 0;
  async function refreshFolders() {
    const seq = ++refreshFoldersSeq;
    // Active only — matching the `$: if ($activeAccounts.length > 0)` trigger
    // below AND the `{#each $activeAccounts}` that renders the tree. Reading
    // the full list here meant a dismissed account still cost two invokes per
    // refresh for folders nothing renders.
    const list = get(activeAccounts);
    if (list.length === 0) {
      foldersByAccount = {};
      return;
    }
    // Same cadence as the folder tree: blocked pins/folders (gotcha #14) are
    // a pure SQLite read, and the worker's remote-changed after a block
    // reaches here through folderRefreshSignal (gotcha #6).
    void refreshSyncBlocks(list.map((a) => a.id));
    const pinsStartedAt = pinEpoch();
    try {
      const results = await Promise.allSettled(
        list.map((a) =>
          Promise.all([
            invoke<string[]>('list_folders', { accountId: a.id }),
            invoke<[string, string][]>('list_folder_kinds', { accountId: a.id })
              .catch(() => [] as [string, string][]),
            // Folder pins (spec 2026-12-10-folder-pins-design), read on the
            // same cadence: a pin pulled from another device lands in SQLite
            // during a refresh, and this is the read that follows it.
            invoke<string[]>('list_pinned_folders', { accountId: a.id })
              .catch(() => null),
          ]).then(([folders, kinds, pins]) => [a.id, folders, kinds, pins] as const),
        ),
      );
      // If a newer refreshFolders started while we were awaiting, drop our
      // result and let the newer one own foldersByAccount.
      if (seq !== refreshFoldersSeq) {
        console.log(`[jodd] refreshFolders: dropping stale seq=${seq}`);
        return;
      }
      const next: Record<string, string[]> = {};
      const nextKinds: Record<string, Record<string, string>> = {};
      // An account whose pin read failed keeps the pins it showed.
      const nextPins: Record<string, string[]> = { ...get(pinnedFolders) };
      results.forEach((r, i) => {
        if (r.status === 'fulfilled') {
          const [id, folders, kinds, pins] = r.value;
          next[id] = folders;
          if (pins) nextPins[id] = pins;
          const kmap: Record<string, string> = {};
          for (const [p, k] of kinds) kmap[p] = k;
          nextKinds[id] = kmap;
          console.log(`[jodd] refreshFolders: ${id} → ${folders.length} folders`);
        } else {
          // Surface rejections — a silent failure here was leaving the new
          // account's folders blank in the sidebar.
          console.error(`[jodd] refreshFolders REJECTED for ${list[i].id}:`, r.reason);
        }
      });
      foldersByAccount = next;
      folderKindsByAccount = nextKinds;
      applyPinnedFolders(pinsStartedAt, nextPins);
    } catch (e) {
      console.error('refreshFolders failed', e);
    }
  }

  // Refresh on mount, whenever the account list changes, AND whenever the note
  // index lands. The index arrives a moment after mount on cold start (via
  // index_account), and that same backend pass now reconciles the folders
  // cache — so re-reading list_folders here is what surfaces empty folders
  // (e.g. `Notes/play2`) that have no notes to infer their path from.
  // refreshFolders is a cheap pure-SQLite read with its own in-flight guard,
  // so firing it a few extra times during cold start is harmless.
  //
  // $folderRefreshSignal is the fourth trigger, and the only one that covers a
  // change touching ONLY the `folders` table — a folder created by jodd-mcp
  // writing straight to SQLite, or by the sync worker draining a dirty_new
  // row. $noteIndex cannot see those: it moves on cold start and on this
  // instance's own note saves, so a folder-only change stayed invisible until
  // restart. App.svelte fires the signal from scheduleRefresh(), the one
  // chokepoint every refresh path funnels through — poll, focus settle,
  // folder settle and the manual button alike.
  $: if ($activeAccounts.length > 0) {
    void $noteIndex;
    void $folderRefreshSignal;
    refreshFolders();
  }

  // Auto-expand the implicit "Notes" root once we know the account list, so a
  // fresh app launch shows the top-level tree without the user clicking ▸.
  // Fires exactly once — after that, user toggles are left alone.
  $: if ($activeAccounts.length > 0 && !hasAutoExpandedNotesRoot) {
    hasAutoExpandedNotesRoot = true;
    expandedPaths = { ...expandedPaths, Notes: true };
  }

  // Whenever selectedFolder points at a sub-path, auto-expand every ancestor
  // along the way. Without this, navigating to a deep folder (via folder
  // create, programmatic set, restoration, etc.) leaves the row rendered
  // but hidden under collapsed parents — looks like a deletion bug.
  //
  // Gated on an actual CHANGE of $selectedFolder (`lastAutoExpandedSelection`),
  // not merely on this block re-running — the block also reads `expandedPaths`,
  // so without the gate a manual collapse of an ancestor (itself an
  // `expandedPaths` write) would re-trigger this same block and immediately
  // force that ancestor back open, exactly like the Notes-root bug above.
  $: if ($selectedFolder !== lastAutoExpandedSelection) {
    const path = $selectedFolder;
    lastAutoExpandedSelection = path;
    if (path && path !== '__ALL__') {
      let needsUpdate = false;
      const updates: Record<string, boolean> = {};
      for (const ancestor of ancestorPaths(path)) {
        if (!expandedPaths[ancestor]) {
          updates[ancestor] = true;
          needsUpdate = true;
        }
      }
      if (needsUpdate) expandedPaths = { ...expandedPaths, ...updates };
    }
  }

  // Per-account folder counts, and which folders the notes put in the tree:
  // live $notes for a hydrated folder, the server-side index otherwise.
  // See `folderCounts`.
  $: folderCountsByAccount = folderCounts($notes, $noteIndex, $hydratedFolders);
  // Every note per account: desktop's "All <account>" row and the phone's
  // account label (PhoneFolders) show this same number.
  $: accountTotals = Object.fromEntries(
    $activeAccounts.map((a) => [a.id, accountNoteTotal(folderCountsByAccount[a.id])]),
  ) as Record<string, number>;

  // The current account: the one the footer chip names, and the one + and
  // New note act on — the account of the last thing picked, or the first
  // active account before anything is picked.
  $: currentAcct = $activeAccounts.find((a) => a.id === $currentAccount) ?? $activeAccounts[0];
  // The account the workspace's Views and Tags show (spec 2026-11-12 §3):
  // the "For ⌄" picker's choice, else the current account.
  // Under All accounts (spec 2026-11-13) there is no one account: Views read
  // every active account and Tags show their union.
  $: scopeAll = $scope?.kind === 'all';
  $: scopeAcct = scopeAll ? undefined : ($activeAccounts.find((a) => $scope?.kind === 'account' && a.id === $scope.accountId) ?? currentAcct);
  /** The account a Views or Tags pick acts on: one id, or null for all. */
  $: viewAccountId = scopeAll ? null : (scopeAcct?.id ?? null);
  // Most-used first (tagOrder.ts): the tags in use lead a long cloud.
  $: scopeTags = scopeAll
    ? byUse(unionTags($activeAccounts.map((a) => $tagsByAccount.get(a.id) ?? [])))
    : scopeAcct ? byUse($tagsByAccount.get(scopeAcct.id) ?? []) : [];
  // A tag reads as picked only in the account whose list it filters: the
  // same tag name in the scoped account is a different tag.
  $: scopeIsCurrent = !!scopeAcct && scopeAcct.id === $currentAccount;
  // Whether the tag filter on screen is this cloud's: the same scope, and
  // for one account, that account. A pill reads as picked only then.
  $: cloudOwnsFilter = scopeAll ? $tagScope === 'all' : scopeIsCurrent;
  // The Tags filter itself (its text, and when it shows) is TagCloud's.
  $: chipName = currentAcct ? accountNameBesideBackend(currentAcct, $activeAccounts) : '';

  // Top-level reactive: rows for every account, recomputed whenever any of
  // the underlying maps change. The template reads from this map instead of
  // calling buildRows(acct.id) inline — that previously hid the dependency
  // on folderCountsByAccount/foldersByAccount from Svelte's reactivity, so
  // the sub-folder tree never re-rendered after the data arrived.
  $: rowsByAccount = Object.fromEntries(
    $activeAccounts.map((a) => [
      a.id,
      buildRows(folderCountsByAccount[a.id] ?? {}, foldersByAccount[a.id] ?? []),
    ]),
  ) as Record<string, FolderRow[]>;

  // Split rows into ordinary folders and the "Agents" group (spec
  // 2026-10-28 §6); implementation lives in sidebar/folderTree.ts.
  $: splitRowsByAccount = Object.fromEntries(
    $activeAccounts.map((a) => [
      a.id,
      splitAccountRows(rowsByAccount[a.id] ?? [], folderKindsByAccount[a.id] ?? {}),
    ]),
  ) as Record<string, { user: FolderRow[]; workflow: FolderRow[] }>;

  // ─── Duplicate-count surfacing ──────────────────────────────────────
  // Passive indicator: the backend's list_notes pipeline already collapses
  // Gmail-side duplicate messages by uuid and records the count per account.
  // We expose that count as a tiny pill in the account header so the user
  // has a signal that cleanup_orphans is worth running. Click = run cleanup.
  // The counts live in stores/dupStats.ts, shared with Settings › Accounts.
  // Review opens app-wide (stores/ui.ts dupReviewAccount; DupReviewHost), so a
  // rotation that unmounts this Sidebar under it does not close it; the line
  // it leaves behind is $dupCleanupResult.
  // Curate (M2): the desktop/tablet popover and the phone AI sheet (via
  // PhoneFolders) open Organize through stores/ui.ts organizeAccount, and
  // OrganizeHost mounts it app-wide (spec 2026-10-28 §15). Never mount it
  // here: the portrait tablet drawer unmounts this Sidebar on the same tap.
  const openOrganize = (id: string) => organizeAccount.set(id);
  // The footer's AI menu (spec 2026-10-28 §5.2): an anchored popover on
  // desktop and tablet. The phone has its own way in, the Folders bar's ✦.
  let aiMenuAnchor: HTMLButtonElement | undefined;
  let aiMenuOpen = false;
  // Close the popover, then open the chosen dialog. The anchor takes focus
  // first, so the dialog hands focus back to it when it closes; `pick` closes
  // a tablet's portrait drawer, as a folder pick does (TabletChrome).
  // Opening moves focus to the first item: the popover sits after the rest
  // of the sidebar in the DOM, so Tab from the button would reach Settings
  // and About before it. Esc, or a click outside, hands focus back.
  async function toggleAiMenu() {
    aiMenuOpen = !aiMenuOpen;
    if (!aiMenuOpen) return;
    await tick();
    document.querySelector<HTMLButtonElement>('.ai-menu button:not(:disabled)')?.focus();
  }
  function runFromAiMenu(action: () => void) {
    aiMenuOpen = false;
    aiMenuAnchor?.focus();
    dispatch('pick');
    action();
  }

  // Reactive: whenever the notes store changes (a list_notes pass may just
  // have updated the backend's summary), refetch the stats for every
  // signed-in account. `$notes` also changes on every editor keystroke, so
  // the reads are coalesced until the notes go quiet (stores/dupStats.ts).
  $: if ($notes && $activeAccounts.length > 0) {
    scheduleDupStatsRefresh($activeAccounts.map((a) => a.id));
  }

  // backend_capabilities — whether THIS account has a Trash concept at all
  // (Microsoft does not: a Graph DELETE leaves no restore path). Reads the
  // account's stored backend_kind, no network call, so it's safe to call on
  // every account-list change the same way refreshFolders/refreshDupStats
  // already are. Fetched per account (not just $currentAccount) because the
  // Recently Deleted row below is rendered once per account section in the
  // {#each $activeAccounts} loop.
  async function refreshCapabilities(accountId: string) {
    try {
      const caps = await invoke<BackendCapabilities>('backend_capabilities', { accountId });
      setAccountCapabilities(accountId, caps);
    } catch {
      // Leave whatever's cached (or nothing — shouldShowTrash defaults
      // undefined to true) rather than hide Trash on a transient error.
    }
  }

  $: if ($activeAccounts.length > 0) {
    for (const a of $activeAccounts) refreshCapabilities(a.id);
  }

  // Write affordances are hidden per-area, matching what each button/menu
  // item actually invokes — `create_folder`/`rename_folder`/`delete_folder`
  // are `Write::Folders` server-side, `rename_tag`/`delete_tag` are
  // `Write::Sidecars` (lib.rs). Using the coarse `canWriteAccount` here would
  // read as writable on Microsoft — `canWriteAccount` only checks `notes`,
  // which IS true there — even though folders never reach Apple Notes (a
  // measured negative, 2026-08-15) and sidecars stay refused until M4:
  // exactly the frontend/backend divergence this split exists to describe.
  // The refusal itself lives in `refuse_write` (lib.rs); this only keeps the
  // user from reaching for a button that would answer with an error. See
  // `canWrite` for the optimistic default.
  $: currentCanWriteFolders = canWrite(
    $currentAccount ? $capabilitiesByAccount[$currentAccount] : undefined,
    'folders',
  );

  // If the account currently being viewed just turned out to have no Trash
  // (capabilities arrived, or the user switched to a no-trash account via a
  // path that doesn't already reassign selectedFolder — e.g. the ingest
  // button below, which changes $currentAccount without touching
  // $selectedFolder), the Recently Deleted row for it just vanished from
  // the list above. Bounce the selection back to the account's default view
  // rather than leaving $selectedFolder pointed at an entry with no visible
  // row — mirrors the reset the account-switcher panel already does at pick
  // time (pickAccount, below).
  $: if (
    $selectedFolder === '__TRASH__' &&
    $currentAccount &&
    $capabilitiesByAccount[$currentAccount] &&
    !shouldShowTrash($capabilitiesByAccount[$currentAccount])
  ) {
    selectedFolder.set('Notes');
  }

  function openReview(accountId: string) {
    dupReviewAccount.set(accountId);
  }

  // A pick's store writes are controllers/viewSelection.ts, shared with the
  // phone panes (sidebar/PhoneFolders, PhoneTagsPane).
  function selectFolder(accountId: string, path: string) {
    selectFolderView(accountId, path);
    // Phone stack: App.svelte's $selectedFolder watcher only calls
    // navigateToPane('list') when the VALUE changes, so re-tapping the
    // folder you're already in is invisible to that diff-based watcher.
    // Call it directly here — navigateToPane is a no-op if the list pane is
    // already active, and inert on tablet/desktop (isPhoneNavActive() gates
    // it). The title names the list for the Back label of a note opened from
    // it (§5.1).
    navigateToPane('list', currentListTitle());
    dispatch('pick');
  }

  // The desktop tag cloud toggles a tag in/out of the multi-tag filter.
  // App.svelte's $selectedTags reactive paints the union from cache, and
  // NoteList narrows to AND/OR.
  function selectTag(accountId: string | null, tag: string) {
    toggleTagView(accountId, tag);
    dispatch('pick');
  }

  // The Views rows' pick. NoteList checks selectedSmartFolder first, and the
  // folder rows' `active` highlight checks it the same way — without that,
  // the row underneath stayed lit too.
  function selectSmartFolder(accountId: string | null, kind: SmartFolderKind) {
    selectSmartFolderView(accountId, kind);
    dispatch('pick');
  }

  // The Views rows for the Smart Folders (icon, tooltip) live in
  // smartFolders.ts, shared with the phone Smart views pane.

  // Saved views (spec 2026-11-19 §8.5): rows under the four fixed ones, the
  // same pick model. Virtual — no folders row; App runs the view.
  $: viewGroups = viewGroupsFor(viewAccountId, $activeAccounts, $viewsByAccount);
  function selectView(accountId: string, uuid: string) {
    selectSavedView(accountId, uuid);
    dispatch('pick');
  }
  // New view: a starter note in the account's __Views__, opened there so its
  // query can be edited. `create_view` refuses an account that cannot create
  // folders; its text is shown as it comes.
  async function newView(accountId: string) {
    try {
      const created = await createView(accountId);
      await openCreatedNote(accountId, created);
    } catch (e) {
      error.set(e instanceof Error ? e.message : String(e));
      return;
    }
    dispatch('pick');
  }

  // The Views and Tags folds and the folded accounts: one stored choice per
  // device, shared with the phone's Folders pane (sidebarFolds.ts). Views
  // and Tags start closed, so the folders start near the top; Tags is one
  // choice for the column, so it no longer flips when its account changes.
  let viewsOpen = loadViewsOpen();
  function toggleViewsOpen() {
    viewsOpen = !viewsOpen;
    saveViewsOpen(viewsOpen);
  }
  let tagsOpen = loadTagsOpen();
  function toggleTagsOpen() {
    tagsOpen = !tagsOpen;
    saveTagsOpen(tagsOpen);
  }
  let collapsedAccounts = loadCollapsedAccounts();
  function toggleAccountCollapsed(accountId: string) {
    collapsedAccounts = toggleCollapsedAccount(collapsedAccounts, accountId);
  }
  let collapsedPinned = loadCollapsedPinned();
  function togglePinnedCollapsed(accountId: string) {
    collapsedPinned = toggleCollapsedPinned(collapsedPinned, accountId);
  }
  // A pinned note's shortcut goes through App's one open-a-note route (the
  // same event Ask Jodd's citation chips use): it switches account if needed
  // and, on the phone, moves to the note pane.
  function openPinnedNote(accountId: string, uuid: string) {
    window.dispatchEvent(new CustomEvent('jodd:open-note', { detail: { accountId, uuid } }));
    dispatch('pick');
  }

  // Phone (gate order: $isAndroid, then layout): the folder and account menus
  // open as bottom sheets instead of anchored context menus.
  $: phoneSheet = $isAndroid && $androidLayoutMode === 'phone';

  // Folder / Account / Tag context menus & phone bottom sheets live in
  // sidebar/SidebarMenus.svelte.
  let menus: SidebarMenus | undefined;
  function openFolderMenu(e: MouseEvent, accountId: string, path: string) {
    menus?.openFolderMenu(e, accountId, path);
  }
  function openAccountMenu(e: MouseEvent, accountId: string) {
    menus?.openAccountMenu(e, accountId);
  }
  function openTagMenu(e: MouseEvent, accountId: string | null, tag: string) {
    menus?.openTagMenu(e, accountId, tag);
  }

  // A folder as the user sees it in the tree — "Work", not "Notes/Work" —
  // for every prompt, confirm and error that names one.
  function folderName(accountId: string, path: string): string {
    const row = (rowsByAccount[accountId] ?? []).find((r) => r.path === path);
    return displayTitle(stripWorkflowMarkers(row?.name ?? path.split('/').pop() ?? path));
  }

  // The account panel closes on Esc and on a click outside it (context menus
  // own their own Esc and outside-tap handling inside SidebarMenus.svelte).
  function onWindowKey(e: KeyboardEvent) {
    if (phoneSheet) return;
    if (e.key !== 'Escape') return;
    if (accountPanelOpen) {
      accountPanelOpen = false;
      accountChipEl?.focus();
    }
  }
  function onWindowPointerDown(e: PointerEvent) {
    if (phoneSheet) return;
    const target = e.target as HTMLElement;
    // A prompt or confirm the panel opened sits in a <dialog> outside it.
    if (accountPanelOpen && !target.closest('.account-panel, .account-chip, dialog')) accountPanelOpen = false;
  }

  onMount(() => {
    window.addEventListener('keydown', onWindowKey);
    window.addEventListener('pointerdown', onWindowPointerDown, true);
  });
  onDestroy(() => {
    window.removeEventListener('keydown', onWindowKey);
    window.removeEventListener('pointerdown', onWindowPointerDown, true);
  });

  // ─── Inline prompt and confirm ────────────────────────────────────────────
  // Both live in PromptDialogs (shared with AccountAddHost); these forward to
  // it so every call site stays `await askName(...)` / `await askConfirm(...)`.
  let promptDialogs: PromptDialogs;
  function askName(title: string, defaultValue: string = ''): Promise<string | null> {
    return promptDialogs.askName(title, defaultValue);
  }
  // `checkboxLabel` is today only "Also remove Jodd's key from the server" on
  // a Managed SSH account's removal; null hides the checkbox.
  function askConfirm(
    title: string,
    message: string,
    checkboxLabel: string | null = null,
    options: ConfirmOptions = {},
  ): Promise<boolean> {
    return promptDialogs.askConfirm(title, message, checkboxLabel, options);
  }
  // Bound two-way into the confirm's checkbox. Defaults on (spec: checked
  // by default), and removeAccount's confirm resets it to true itself before
  // each new removal attempt so a cancelled attempt never leaves a stale
  // unchecked state for the next one.
  let removeRevokeKey = true;

  // The tag action bodies live in controllers/tagActions.ts, shared with the
  // phone Tags pane's sheet (PhoneTagsPane.svelte).
  function renameTag(accountId: string, tag: string) {
    menus?.closeTagMenu();
    return renameTagAction(accountId, tag, askName);
  }
  function deleteTag(accountId: string, tag: string) {
    menus?.closeTagMenu();
    return deleteTagAction(accountId, tag, (title, message, options) => askConfirm(title, message, null, options));
  }

  // Optimistic folder CRUD lives in controllers/folderActions.ts.
  const folderDeps: FolderActionDeps = {
    closeMenu: () => menus?.closeFolderMenu(),
    getFoldersByAccount: () => foldersByAccount,
    setFoldersByAccount: (next) => { foldersByAccount = next; },
    getFolderKinds: (accountId) => folderKindsByAccount[accountId] ?? {},
    getExpandedPaths: () => expandedPaths,
    setExpandedPaths: (next) => { expandedPaths = next; },
    folderName,
    refreshFolders,
    askName,
    askConfirm,
  };
  function createFolderUnder(accountId: string, parentPath: string | null, title?: string) {
    return createFolderUnderAction(accountId, parentPath, folderDeps, title);
  }
  function renameFolder(accountId: string, path: string) {
    return renameFolderAction(accountId, path, folderDeps);
  }
  function moveFolderTo(accountId: string, src: string, newParent: string) {
    return moveFolderToAction(accountId, src, newParent, folderDeps);
  }
  function deleteFolder(accountId: string, path: string) {
    return deleteFolderAction(accountId, path, folderDeps);
  }

  // Remove ANY signed-in account — the body is `removeAccount` in
  // controllers/accountActions.ts, shared with Settings › Accounts. What stays
  // here is this component's own part: the confirm and its bound revoke
  // checkbox, the folder tree, and closing the panel.
  async function removeAccount(a: Account) {
    const outcome = await removeAccountAction(a, {
      confirm: async (title, message, checkboxLabel, options) => {
        removeRevokeKey = true;
        const ok = await askConfirm(title, message, checkboxLabel, options);
        return { ok, checked: removeRevokeKey };
      },
      onRemoved: (accountId) => {
        const updated = { ...foldersByAccount };
        delete updated[accountId];
        foldersByAccount = updated;
      },
    });
    if (outcome === 'cancelled') return;
    if (outcome === 'failed') {
      // It used to close the panel and say nothing, so a failed remove looked
      // exactly like a successful one until the row turned out to still be
      // there. The panel stays open, on the account it failed to remove.
      error.set(`Couldn't remove ${accountDisplay(a)}. Its notes and settings are unchanged. Try again.`);
      return;
    }
    accountPanelOpen = false;
  }

  // Every add-account kind starts in controllers/accountActions.ts
  // (`startAddAccount`), shared with Settings › Accounts. Gmail, Microsoft
  // and iCloud run there; Local Folder and both SSH flows, and the
  // oauth-success post-add refresh, run in AccountAddHost, which App.svelte
  // keeps mounted in every layout — the phone layout unmounts this
  // component whenever the Folders pane is not showing.
  function addAccount(kind: AddAccountKind) {
    accountPanelOpen = false;
    startAddAccount(kind);
  }

  // App version — fetched once on mount, shown in the footer version label.
  let appVersion = '';
  onMount(async () => {
    try { appVersion = await getVersion(); } catch { appVersion = ''; }
  });

  // Bottom-left account-management panel state. Click the footer chip to
  // open; click outside or pick an action to close.
  let accountPanelOpen = false;
  let accountChipEl: HTMLButtonElement | undefined;
  function toggleAccountPanel() {
    accountPanelOpen = !accountPanelOpen;
  }
  // A row in the panel: open the account at its Notes folder, and close the
  // panel (and, on a tablet's drawer, the drawer: 'pick').
  function pickAccount(a: Account) {
    currentAccount.set(a.id);
    navigateToFolder('Notes');
    accountPanelOpen = false;
    dispatch('pick');
  }

  // Inactive group — draining/inactive accounts, tucked under a collapsible
  // header below the active list. `accounts` deliberately keeps everything
  // (see notes.ts activeAccounts doc comment); this is the one place in the
  // sidebar that reads the dismissed half of it.
  let inactiveOpen = false;
  $: dismissedAccounts = partitionAccounts($accounts).dismissed;

  // Both background polls (3s Inactive-group drain poll and 5s active sync
  // counts poll) live in controllers/accountPolling.ts.
  const polling = createAccountPolling();
  const { pending, pendingError, countsByAccount } = polling;
  $: polling.setPendingActive(accountPanelOpen && inactiveOpen);
  $: polling.setActiveAccountIds($activeAccounts.map((a) => a.id));
  onDestroy(() => polling.dispose());

  // Field Instrument's sync meter: eight segments, so a glance reads 1–7
  // exactly and "8 or more" as full.
  const METER = [0, 1, 2, 3, 4, 5, 6, 7];

  $: dotsByAccount = Object.fromEntries(
    $activeAccounts.map((a) => [
      a.id,
      accountDotState(a, $countsByAccount[a.id]?.counts, $countsByAccount[a.id]?.failed ?? false),
    ]),
  ) as Record<string, AccountDot>;
  $: chipRead = $currentAccount ? $countsByAccount[$currentAccount] : undefined;
  $: chipDot = accountDotState(
    $accounts.find((a) => a.id === $currentAccount),
    chipRead?.counts,
    chipRead?.failed ?? false,
  );

  // Status writes — Reactivate, Stop waiting, and Settings › Accounts'
  // Deactivate — live in controllers/accountActions.ts. Each bumps
  // `accountStatusChangeSeq()`, which refreshPending's poll above reads.
  // Reactivate's warm-up (`warmUpAccount`) runs there too.
  async function reactivate(a: Account) {
    try {
      await setAccountActive(a.id, true);
    } catch {
      // Logged and rolled back by the action; nothing to warm up.
    }
  }

  // Stop waiting — the rule (an unknown count warns too) and its wording
  // live in controllers/accountActions.ts, shared with the account page.
  async function stopWaitingFor(a: Account) {
    const outcome = await stopWaitingAction(a, { confirm: (title, message) => askConfirm(title, message) });
    if (outcome === 'failed') error.set(STOP_WAITING_FAILED);
  }

  // The row's gear opens that account's page in Settings › Accounts.
  function openSettings(a: Account) {
    accountPanelOpen = false; // hide the panel under the modal
    settingsRoute.set('accounts/' + a.id);
  }
</script>

{#if phoneSheet}
<!-- The phone's own Folders pane (spec 2026-10-20 §5.2). The folder tree's
     state and the folder sheet stay here, shared with the tablet layout. -->
<PhoneFolders
  split={splitRowsByAccount}
  totals={accountTotals}
  {expandedPaths}
  dots={dotsByAccount}
  {viewsOpen}
  {collapsedAccounts}
  {collapsedPinned}
  ontoggle={toggleExpand}
  ontoggleviews={toggleViewsOpen}
  ontoggleaccount={toggleAccountCollapsed}
  ontogglepinned={togglePinnedCollapsed}
  onfoldermenu={openFolderMenu}
  onaccountmenu={openAccountMenu}
  onnewfolder={(accountId, title) => createFolderUnder(accountId, null, title)}
  onorganize={openOrganize}
/>
{:else}
<aside class="sidebar" style="width: {width}px; min-width: {width}px;">
  <!-- Desktop and tablet only: on the phone the Folders pane's PaneHeader
       (App.svelte) is its header, and the collapse ‹ has nothing to collapse. -->
  <div class="sidebar-header" class:tablet-bar={tabletFrame !== null}>
    <span class="app-title">Jodd</span>
    <div class="header-actions">
      <button
        type="button"
        class="new-folder-btn"
        onclick={() => commandPaletteOpen.set(true)}
        title={`Command palette (${hotkeyLabel('palette', $isMacos)})`}
        aria-label="Command palette"
      ><Icon name="search" /></button>
      <button
        class="new-folder-btn"
        onclick={() => { if ($currentAccount) createFolderUnder($currentAccount, null); }}
        title={currentCanWriteFolders
          ? (currentAcct && $activeAccounts.length > 1 ? `New folder in ${accountNameWithBackend(currentAcct, $activeAccounts)}` : 'New folder')
          : "This account can't accept folder changes in Jodd yet"}
        aria-label={currentAcct && $activeAccounts.length > 1 ? `New folder in ${accountNameWithBackend(currentAcct, $activeAccounts)}` : 'New folder'}
        disabled={!$currentAccount || !currentCanWriteFolders}
      ><Icon name="plus" /></button>
      {#if tabletFrame !== 'column'}
      <button
        class="new-folder-btn"
        onclick={() => dispatch('collapse')}
        title="Collapse sidebar"
        aria-label="Collapse sidebar"
      ><Icon name="chevron-left" /></button>
      {/if}
    </div>
  </div>

  <nav class="folder-list" use:navRows aria-label="Folders">
    <!-- The workspace's Views and Tags, once (spec 2026-11-12 §1–§4), above
         the accounts, in the same order as the phone's Folders pane. With
         more than one account the "For ⌄" picker names the account they show
         and changes it; with one there is nothing to name. -->
    <ScopePicker dots={dotsByAccount} />
    <!-- Today + Daily Note (spec 2026-11-30 §7), shared with PhoneFolders. -->
    <WorkspaceStrip onpick={() => dispatch('pick')} />
    {#if scopeAll || scopeAcct}
      {#if $workspaceModules.viewsProperties}
      <div class="folder-group workspace-views" data-scope-account={viewAccountId ?? ALL_ACCOUNTS}>
        <h4 class="group-header views-header">
          <button
            type="button"
            class="views-toggle"
            aria-expanded={viewsOpen}
            onclick={toggleViewsOpen}
          >
            <span class="tags-caret"><Icon name={viewsOpen ? 'chevron-down' : 'chevron-right'} size={12} /></span>
            <span>Views</span>
          </button>
        </h4>
        {#if viewsOpen}
        {#each SMART_FOLDER_KINDS as kind (kind)}
          {@const open = !!$selectedSmartFolder && $selectedSmartFolder.account === viewAccountId && $selectedSmartFolder.kind === kind}
          <div
            class="folder-item view-row"
            class:active={open}
            aria-current={open ? 'true' : undefined}
            role="button"
            tabindex="-1"
            data-smart-folder={kind}
            title={SMART_FOLDER_ROWS[kind].title}
            onclick={() => selectSmartFolder(viewAccountId, kind)}
            onkeydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); selectSmartFolder(viewAccountId, kind); } }}
          >
            <span class="expand-toggle empty"></span>
            <span class="folder-icon"><Icon name={SMART_FOLDER_ROWS[kind].icon} /></span>
            <span class="folder-name">{SMART_FOLDER_NAMES[kind]}</span>
          </div>
        {/each}
        {#each viewGroups as group (group.accountId)}
          {#if group.headed}
            {@const groupAcct = $activeAccounts.find((a) => a.id === group.accountId)}
            <div class="view-account" data-view-account={group.accountId}>{groupAcct ? accountNameWithBackend(groupAcct, $activeAccounts) : group.accountId}</div>
          {/if}
          {#each group.views as v (v.uuid)}
            {@const open = $selectedSmartFolder?.kind === 'view' && $selectedSmartFolder.account === group.accountId && $selectedSmartFolder.uuid === v.uuid}
            <div
              class="folder-item view-row"
              class:active={open}
              aria-current={open ? 'true' : undefined}
              role="button"
              tabindex="-1"
              data-saved-view={v.uuid}
              title={v.lines.join('\n')}
              onclick={() => selectView(group.accountId, v.uuid)}
              onkeydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); selectView(group.accountId, v.uuid); } }}
            >
              <span class="expand-toggle empty"></span>
              <span class="folder-icon"><Icon name={viewIcon(v)} /></span>
              <span class="folder-name">{v.name}</span>
            </div>
          {/each}
        {/each}
        {#if viewAccountId}
          {#if canWrite($capabilitiesByAccount[viewAccountId], 'folders')}
            {@const newViewAccount = viewAccountId}
            <div
              class="folder-item view-row new-view"
              role="button"
              tabindex="-1"
              data-new-view
              title="A note in Views whose lines say what to list"
              onclick={() => newView(newViewAccount)}
              onkeydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); newView(newViewAccount); } }}
            >
              <span class="expand-toggle empty"></span>
              <span class="folder-icon"><Icon name="plus" /></span>
              <span class="folder-name">New view</span>
            </div>
          {:else}
            <p class="view-refusal">{VIEWS_NEED_FOLDERS}</p>
          {/if}
        {/if}
        {/if}
      </div>
      {/if}
      <!-- Tags (sidebar/TagCloud.svelte): renders nothing for a scope with none. -->
      <TagCloud
        tags={scopeTags}
        scopeKey={viewAccountId ?? ALL_ACCOUNTS}
        ownsFilter={cloudOwnsFilter}
        open={tagsOpen}
        ontoggle={toggleTagsOpen}
        onselect={(tag) => selectTag(viewAccountId, tag)}
        onmenu={(e, tag) => openTagMenu(e, viewAccountId, tag)}
      />
    {/if}

    {#each $activeAccounts as acct (acct.id)}
      {@const name = accountNameBesideBackend(acct, $activeAccounts)}
      {@const backend = backendLabel(acct.backend_kind ?? 'gmail')}
      {@const collapsed = collapsedAccounts.has(acct.id)}
      {@const allOpen = !$selectedSmartFolder && $selectedTags.size === 0 && $selectedFolder === '__ALL__' && $currentAccount === acct.id}
      {@const dot = dotsByAccount[acct.id]}
      {@const mark = dot ? accountHeaderMark(dot) : null}
      {@const waiting = $countsByAccount[acct.id]?.counts ? totalPending($countsByAccount[acct.id].counts!) : 0}
      {@const foldersLocked = !canWrite($capabilitiesByAccount[acct.id], 'folders')}
      {@const reconnect = reconnectKind(acct)}
      <!-- data-account-id is the only thing that tells two sections apart
           when two accounts share an address (gmail:a@b.com and
           microsoft:a@b.com). The group's name is the account, so a screen
           reader hears which account a folder belongs to. -->
      <!-- data-backend picks the account's colour in looks that give accounts
           one (a key, a line); data-suspended draws a signed-out or blocked
           account's line broken. Lamplit uses neither. -->
      <div
        class="account-section"
        class:current={acct.id === $currentAccount}
        data-account-id={acct.id}
        data-backend={acct.backend_kind ?? 'gmail'}
        data-suspended={acct.blocked_reason ? 'true' : undefined}
        role="group"
        aria-label={backend ? `${name} · ${backend}` : name}
      >
        <!-- The account's own row (spec 2026-11-10 §2): it opens every note
             in the account — the old "All <address>" row — and its chevron,
             or ←/→, folds the account away. -->
        <div
          class="folder-item account-header"
          class:active={allOpen}
          aria-current={allOpen ? 'true' : undefined}
          aria-expanded={!collapsed}
          data-depth="-1"
          role="button"
          tabindex="-1"
          title="All notes in {accountDisplay(acct)}"
          onclick={() => selectFolder(acct.id, '__ALL__')}
          onkeydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); selectFolder(acct.id, '__ALL__'); } }}
          oncontextmenu={(e) => openAccountMenu(e, acct.id)}
          use:longpress
        >
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
          <span
            class="expand-toggle"
            aria-hidden="true"
            onclick={(e) => { e.stopPropagation(); toggleAccountCollapsed(acct.id); }}
          ><Icon name={collapsed ? 'chevron-right' : 'chevron-down'} size={12} /></span>
          <span class="account-key" aria-hidden="true"></span>
          <span class="account-name">{name}</span>
          {#if acct.id === $currentAccount}<span class="sr-only">, current account</span>{/if}
          {#if backend}
            <span class="account-backend-tag">{backend}</span>
          {/if}
          {#if mark}
            <!-- Only what needs the user (PRODUCT.md principle 2): nothing for
                 synced, nothing while the first count is still on its way. -->
            <!-- The segments are Field Instrument's sync meter: one lit per
                 change waiting, up to eight. Other looks hide them and draw
                 the ring. The text stays the mark's name either way. -->
            <span class="account-mark" data-mark={mark} role="img" aria-label={dot.text} title={dot.text}>
              {#if mark === 'waiting'}
                {#each METER as i (i)}<span class="meter-seg" class:lit={i < waiting}></span>{/each}
              {/if}
            </span>
          {/if}
          {#if foldersLocked}
            <span
              class="account-lock"
              role="img"
              aria-label="Folders can't be changed from Jodd for this account"
              title="Folders can't be changed from Jodd for this account"
            ><Icon name="lock" size={12} /></span>
          {/if}
          <span class="folder-count">{accountTotals[acct.id] ?? 0}</span>
        </div>
        {#if acct.blocked_reason}
          <!-- Under its account, in the tree, not in a panel the user has to
               open: a signed-out account otherwise looks exactly like a
               healthy one (spec 2026-11-10 §3). Signed out gets the short
               form and the way back; any other reason (iCloud's Advanced
               Data Protection) names a setting in Apple's UI, so it stays
               whole. -->
          <div class="account-notice danger" role="status" title={acct.blocked_reason}>
            <span class="notice-text">{isSignedOut(acct) ? 'Signed out. Its notes and unsent changes are kept here.' : acct.blocked_reason}</span>
            {#if reconnect}
              <button type="button" class="notice-action" onclick={() => addAccount(reconnect)}>Sign in again</button>
            {/if}
          </div>
        {/if}
        {#if $dupCleanupResult[acct.id]}
          <p class="account-notice dup-pill result" role="status">{$dupCleanupResult[acct.id]}</p>
        {:else if extraGmailCopies($dupStats, acct.id) > 0}
          <div class="account-notice">
            <!-- "Extra Gmail copies", never "duplicates": Organize's AI finds
                 overlapping notes, a different thing (spec 2026-10-28
                 addendum 2026-11-18). -->
            <span class="notice-text">{plural($dupStats[acct.id].collapsed, 'extra Gmail copy', 'extra Gmail copies')}</span>
            <button
              type="button"
              class="notice-action dup-pill"
              onclick={() => openReview(acct.id)}
              title="{plural($dupStats[acct.id].collapsed, 'extra Gmail message')} for {plural($dupStats[acct.id].uuids_affected, 'note')}: the same note stored more than once. Review which copies to move to Trash."
            >Review</button>
          </div>
        {/if}
        {#if !collapsed}
        {#snippet folderRow(row: FolderRow, allRows: FolderRow[])}
          {#if isRowVisible(row.path, expandedPaths)}
            {@const hasKids = rowHasChildren(allRows, row.path)}
            {@const isOpenRow = !$selectedSmartFolder && $selectedTags.size === 0 && $selectedFolder === row.path && $currentAccount === acct.id}
            {@const blockReason = folderBlockReason($syncBlocks, acct.id, row.path)}
            <div
              class="folder-item"
              class:active={isOpenRow}
              aria-current={isOpenRow ? 'true' : undefined}
              aria-expanded={hasKids ? !!expandedPaths[row.path] : undefined}
              data-depth={row.depth}
              style="--depth: {row.depth}"
              role="button"
              tabindex="-1"
              onclick={() => selectFolder(acct.id, row.path)}
              onkeydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); selectFolder(acct.id, row.path); } }}
              oncontextmenu={(e) => openFolderMenu(e, acct.id, row.path)}
              use:longpress
            >
              {#if hasKids}
                <!-- The pointer's way in. The keyboard's is → and ← on the row,
                     which carries aria-expanded (navRows clicks this). -->
                <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
                <span
                  class="expand-toggle"
                  aria-hidden="true"
                  onclick={(e) => toggleExpand(e, row.path)}
                ><Icon name={expandedPaths[row.path] ? 'chevron-down' : 'chevron-right'} size={12} /></span>
              {:else}
                <span class="expand-toggle empty"></span>
              {/if}
              <span class="folder-icon"><Icon name="folder" /></span>
              <span class="folder-name" title={stripWorkflowMarkers(row.name)}>{stripWorkflowMarkers(row.name)}</span>
              {#if blockReason}
                <!-- The backend refused this folder permanently and the worker
                     stopped trying (gotcha #14). The reason as text, and Try
                     again, live in NoteList's banner when the folder is open. -->
                <span
                  class="folder-blocked-indicator"
                  role="img"
                  aria-label={`Folder not synced — ${blockReason}`}
                  title={`Not synced — ${blockReason}`}><Icon name="alert" size={14} /></span>
              {/if}
              {#if row.count > 0}<span class="folder-count">{row.count}</span>{/if}
            </div>
          {/if}
        {/snippet}
        {#if splitRowsByAccount[acct.id]}
          {@const split = splitRowsByAccount[acct.id]}
          {@const pinnedRows = pinnedFolderRows([...split.user, ...split.workflow], $pinnedFolders[acct.id] ?? [])}
          {@const pinnedNotes = pinnedNoteRows($notes, acct.id)}
          {#if pinnedRows.length > 0 || pinnedNotes.length > 0}
            {@const pinnedOpen = !collapsedPinned.has(acct.id)}
            <!-- The account's Pinned section (spec 2026-12-10-folder-pins-
                 design): shortcuts to its pinned folders, then its pinned
                 notes. Each also stays in its own place — the folder in the
                 tree, the note at the top of its folder's list. Folds per
                 account, remembered on this device. -->
            <div class="folder-group pinned-folders">
              <h4 class="group-header pinned-header">
                <button
                  type="button"
                  class="views-toggle pinned-toggle"
                  aria-expanded={pinnedOpen}
                  title={pinnedOpen ? 'Hide pinned' : 'Show pinned'}
                  onclick={() => togglePinnedCollapsed(acct.id)}
                >
                  <span class="tags-caret"><Icon name={pinnedOpen ? 'chevron-down' : 'chevron-right'} size={12} /></span>
                  <span class="group-icon"><Icon name="pin" size={13} /></span>
                  <span>Pinned</span>
                  {#if !pinnedOpen}<span class="pinned-total">{pinnedRows.length + pinnedNotes.length}</span>{/if}
                </button>
              </h4>
              {#if pinnedOpen}
              {#each pinnedRows as row (row.path)}
                {@const isOpenRow = !$selectedSmartFolder && $selectedTags.size === 0 && $selectedFolder === row.path && $currentAccount === acct.id}
                <div
                  class="folder-item pinned-folder"
                  class:active={isOpenRow}
                  aria-current={isOpenRow ? 'true' : undefined}
                  data-depth="0"
                  style="--depth: 0"
                  role="button"
                  tabindex="-1"
                  title={row.path}
                  onclick={() => selectFolder(acct.id, row.path)}
                  onkeydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); selectFolder(acct.id, row.path); } }}
                  oncontextmenu={(e) => openFolderMenu(e, acct.id, row.path)}
                  use:longpress
                >
                  <span class="expand-toggle empty"></span>
                  <span class="folder-icon"><Icon name="folder" /></span>
                  <span class="folder-name">{stripWorkflowMarkers(row.name)}{#if row.parentHint}<span class="folder-parent-hint"> · {row.parentHint}</span>{/if}</span>
                  {#if row.count > 0}<span class="folder-count">{row.count}</span>{/if}
                </div>
              {/each}
              {#each pinnedNotes as pn (pn.uuid)}
                {@const isOpenNote = $selectedNote?.uuid === pn.uuid && $selectedNote?.account_id === acct.id}
                <div
                  class="folder-item pinned-note"
                  class:active={isOpenNote}
                  aria-current={isOpenNote ? 'true' : undefined}
                  data-depth="0"
                  style="--depth: 0"
                  role="button"
                  tabindex="-1"
                  title={pn.title}
                  onclick={() => openPinnedNote(acct.id, pn.uuid)}
                  onkeydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); openPinnedNote(acct.id, pn.uuid); } }}
                >
                  <span class="expand-toggle empty"></span>
                  <span class="folder-icon"><Icon name="note" /></span>
                  <span class="folder-name">{pn.title}</span>
                </div>
              {/each}
              {/if}
            </div>
          {/if}
          <div class="folder-group">
            {#if pinnedRows.length > 0 || pinnedNotes.length > 0}
              <!-- Where the tree starts again. Without it a pinned folder,
                   drawn at the root's indent, read as the account's first
                   folder (Tab S7, 2026-12-10). The phone has the same label. -->
              <h4 class="group-header folders-header" title="Every folder in this account"><span class="group-icon"><Icon name="folder" size={13} /></span>Folders</h4>
            {/if}
            {#each split.user as row (row.path)}
              {@render folderRow(row, split.user)}
            {/each}
          </div>
          {#if $workspaceModules.aiAgents && split.workflow.length > 0}
            <div class="folder-group">
              <!-- Agent folders (spec 2026-10-28 §6): written by agents, not by
                   Jodd's own AI workflows, which file into Notes/Inbox. -->
              <h4 class="group-header" title="Folders that AI agents write to"><span class="group-icon"><Icon name="person" size={13} /></span>Agents</h4>
              {#each split.workflow as row (row.path)}
                {@render folderRow(row, split.workflow)}
              {/each}
            </div>
          {/if}
        {/if}
        <!-- The account's Recently Deleted, last in its tree as in Apple
             Notes (spec 2026-11-12 §2). It reads the backend's own trash, so
             it belongs to the account, not to the workspace Views. Gated on
             backend_capabilities: Microsoft has no trash at all — a Graph
             DELETE leaves no restore path — so that account has no row. -->
        {#if shouldShowTrash($capabilitiesByAccount[acct.id])}
          {@const open = !$selectedSmartFolder && $selectedTags.size === 0 && $selectedFolder === '__TRASH__' && $currentAccount === acct.id}
          <!-- Its own group, as the Agents group is, so a look that draws the
               account as a line (Midnight Line) puts this row's station on
               that line rather than beside it. -->
          <div class="folder-group">
          <div
            class="folder-item trash-row"
            class:active={open}
            aria-current={open ? 'true' : undefined}
            role="button"
            tabindex="-1"
            data-view="trash"
            data-depth="0"
            style="--depth: 0"
            onclick={() => selectFolder(acct.id, '__TRASH__')}
            onkeydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); selectFolder(acct.id, '__TRASH__'); } }}
          >
            <span class="expand-toggle empty"></span>
            <!-- Ink, not danger: this row goes to a place; it deletes nothing. -->
            <span class="folder-icon"><Icon name="trash" inherit /></span>
            <span class="folder-name">Recently Deleted</span>
          </div>
          </div>
        {/if}
        {/if}
      </div>
    {/each}
  </nav>

  <div class="sidebar-footer">
    <button
      bind:this={accountChipEl}
      class="account-chip"
      onclick={toggleAccountPanel}
      title="Manage accounts"
      aria-controls="sidebar-account-panel"
      aria-expanded={accountPanelOpen}
    >
      <span
        class="account-chip-dot"
        data-state={chipDot.kind}
        role="img"
        aria-label={chipDot.text}
        title={chipDot.text}
      ></span>
      <!-- The short name, as on the account's header; the full address is
           its title (spec 2026-11-10 §2). -->
      <span class="account-chip-email" title={accountDisplay(currentAcct, $currentAccount ?? 'No account')}>
        {currentAcct ? chipName : 'No account'}
      </span>
      {#if currentAcct}
        <span class="account-chip-backend">{backendLabel(currentAcct.backend_kind ?? 'gmail')}</span>
      {/if}
      <span class="account-chip-caret"><Icon name="chevron-down" size={12} /></span>
    </button>

    {#if accountPanelOpen}
      <!-- Esc and a click outside close it (onWindowKey / onWindowPointerDown). -->
      <AccountPanel
        accounts={$activeAccounts}
        dismissed={dismissedAccounts}
        currentId={$currentAccount}
        pending={$pending}
        pendingError={$pendingError}
        bind:inactiveOpen
        canAddIcloud={$supportsIcloud}
        canAddAdvancedSsh={!$isAndroid}
        localFolderBusy={$localFolderBusy}
        onpick={pickAccount}
        onsettings={openSettings}
        onremove={removeAccount}
        onstopwaiting={stopWaitingFor}
        onreactivate={reactivate}
        onadd={addAccount}
      />
    {/if}

    <div class="footer-row">
      <!-- The AI menu: Ask Jodd, Make a note with AI, Studio, Organize
           (AiMenu). Global, not per-account: each item acts on the current
           account and view, as Ask's own scope selector always has. -->
      {#if $workspaceModules.aiAgents}
        <button
          bind:this={aiMenuAnchor}
          class="settings-gear"
          onclick={toggleAiMenu}
          title="Ask Jodd, make a note with AI, Studio and Organize"
          aria-label="AI actions"
          aria-haspopup="menu"
          aria-expanded={aiMenuOpen}
          aria-describedby="ai-jobs-badge-sidebar"
        ><Icon name="sparkle" size={14} /><span class="settings-gear-label" aria-hidden="true">AI</span><AiJobsBadge id="ai-jobs-badge-sidebar" /></button>
      {/if}
      <button
        class="settings-gear"
        onclick={() => settingsRoute.set('appearance')}
        title="App settings"
        aria-label="App settings"
      ><Icon name="gear" size={14} /></button>
      <button
        class="version-label"
        onclick={() => aboutModalOpen.set(true)}
        title="About Jodd"
      >
        Jodd{appVersion ? ` v${appVersion}` : ''}
      </button>
    </div>
  </div>
</aside>
{/if}

<PromptDialogs bind:this={promptDialogs} bind:checkboxChecked={removeRevokeKey} />

{#if aiMenuAnchor}
  <Popover anchor={aiMenuAnchor} bind:open={aiMenuOpen} onclose={() => (aiMenuOpen = false)} label="AI">
    <div class="ai-menu" role="menu" aria-label="AI actions">
      <AiMenu run={runFromAiMenu} onorganize={openOrganize} />
    </div>
  </Popover>
{/if}

<SidebarMenus
  bind:this={menus}
  {phoneSheet}
  {rowsByAccount}
  {foldersByAccount}
  {folderKindsByAccount}
  {folderName}
  oncreatefolder={(accountId, parentPath) => createFolderUnder(accountId, parentPath)}
  onrenamefolder={renameFolder}
  onmovefolder={moveFolderTo}
  ondeletefolder={deleteFolder}
  onrenametag={renameTag}
  ondeletetag={deleteTag}
/>

<style>
  /* Folder/Workflow group split (Task 16). Workflow group only renders
     when the account has at least one system_workflow folder. */
  .folder-group {
    margin-bottom: 4px;
  }
  /* DESIGN.md's Section Label: 700, uppercase, 0.04em. */
  /* Two pinned folders with one name: the parent says which (folderTree's
     pinnedFolderRows). Quieter than the name it follows. */
  .folder-parent-hint {
    color: var(--text-muted);
  }
  .group-header {
    display: flex;
    align-items: center;
    min-width: 0;
    font-size: var(--size-xs);
    text-transform: uppercase;
    color: var(--text-muted);
    margin: var(--space-2) var(--space-2) var(--space-0-5) var(--space-3);
    font-weight: var(--weight-bold);
    letter-spacing: 0.04em;
    line-height: var(--leading-tight);
  }
  .group-icon {
    display: inline-flex;
    align-items: center;
    margin-right: var(--space-1);
  }

  .sidebar {
    /* width is set inline by the parent (App.svelte) so it can be resized */
    background: var(--surface-sidebar);
    display: flex;
    flex-direction: column;
    border-right: 1px solid var(--border);
    height: 100dvh;
    overflow: hidden;
  }

  .header-actions {
    display: flex;
    align-items: center;
    gap: 4px;
  }

  .sidebar-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    /* On the phone layout Sidebar renders bare, full-screen, as the Folders
       pane (App.svelte mounts it with no .phone-pane-header wrapper there) —
       so THIS is the surface that needs status-bar clearance, not
       .phone-pane-header (which never renders for this pane). Same pattern
       as .phone-pane-header's own fix: max() keeps the existing 20px as a
       floor on desktop/tablet, where the inset is 0. */
    padding: max(20px, env(safe-area-inset-top)) 16px 12px;
    border-bottom: 1px solid var(--border);
  }

  /* Under the tablet top bar: TabletChrome's .tablet-pane-header padding,
     min-height and box-sizing, so the two headers share one row. */
  .sidebar-header.tablet-bar {
    padding: max(var(--space-2), env(safe-area-inset-top)) var(--space-3) var(--space-2);
    min-height: var(--touch-target);
    box-sizing: content-box;
  }

  .app-title {
    font-size: var(--size);
    font-weight: var(--weight-bold);
    color: var(--text-muted);
    letter-spacing: 2px;
    text-transform: uppercase;
  }

  /* The desktop hit area (DESIGN.md: 28px), the icon unchanged. */
  .new-folder-btn {
    width: var(--hit-target-desktop);
    height: var(--hit-target-desktop);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border-radius: var(--radius-sm);
    background: none;
    border: none;
    cursor: pointer;
    color: var(--text-muted);
    padding: 0;
  }

  .new-folder-btn:hover {
    background: var(--surface-active);
    color: var(--text);
  }

  .folder-list {
    flex: 1;
    overflow: auto;
    padding: 4px 0;
  }

  .account-section {
    margin-top: var(--space-3);
  }

  /* The account's own row (spec 2026-11-10 §2): a .folder-item, so it is a
     navRows row with the lamp when its "All" view is open. Secondary ink
     unless it is the current account, the one Views, Tags and + act on. */
  .folder-item.account-header {
    padding-left: var(--space-2);
  }
  /* The name keeps its letters before anything else gives way: the backend
     tag ellipsizes first, so a header carrying a tag, a mark, a lock and a
     count no longer reads "kai…" (2026-11-12 critique). */
  .account-name {
    flex: 0 1 auto;
    min-width: 0;
    font-size: var(--size-sm);
    font-weight: var(--weight-semibold);
    line-height: var(--leading);
    color: var(--text-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .account-section.current .account-name {
    color: var(--text);
  }
  /* The header's count sits at the row's far end, as a folder's does. */
  .account-header .folder-count {
    margin-left: auto;
  }

  /* Only what needs the user: a refused change or a lost sign-in (filled,
     danger), or changes still waiting (a hollow ring in muted ink). Never
     colour alone — the mark carries its text as its name and title. */
  .account-mark {
    flex: 0 0 auto;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    box-sizing: border-box;
  }
  .account-mark[data-mark='alert'] {
    background: var(--danger);
  }
  .account-mark[data-mark='waiting'] {
    border: 1.5px solid var(--text-muted);
  }

  /* ---- Looks (src/styles/looks/, src/lib/theme.ts) ------------------- *
   * A look recolours this pane through the tokens alone, plus at most one
   * signature move, below. Lamplit Desk draws none of these. */

  /* The account's colour, in looks that give accounts one. */
  .account-section[data-backend='icloud'] { --account-line: var(--account-icloud); }
  .account-section[data-backend='gmail'] { --account-line: var(--account-gmail); }
  .account-section[data-backend='microsoft'] { --account-line: var(--account-microsoft); }
  /* The selector is the backend_kind as Rust serializes it (snake_case:
     `local_fs`); the token keeps its own name. tokens.test.ts holds both. */
  .account-section[data-backend='local_fs'] { --account-line: var(--account-localfs); }
  .account-section[data-backend='ssh'] { --account-line: var(--account-ssh); }
  .account-key,
  .meter-seg {
    display: none;
  }

  /* Field Instrument: a key-coloured square per account, and the segmented
     sync meter in place of the ring — one lit segment per change waiting.
     Lit is Signal Orange as a mark (--accent-mark, 3:1 on a selected row);
     a refused change or a lost sign-in is one taller segment in danger. */
  :global(:root[data-look='instrument']) .account-key {
    display: block;
    flex: 0 0 auto;
    width: 8px;
    height: 8px;
    border-radius: var(--radius-sm);
    background: var(--account-line);
  }
  :global(:root[data-look='instrument']) .account-mark[data-mark='waiting'] {
    display: inline-flex;
    /* Half the smallest step: eight segments in 23px, so the meter never
       takes the account name's room in a narrow sidebar. */
    gap: calc(var(--space-0-5) / 2);
    width: auto;
    height: auto;
    border: none;
    border-radius: 0;
  }
  :global(:root[data-look='instrument']) .meter-seg {
    display: block;
    width: 2px;
    height: 8px;
    background: var(--border-strong);
  }
  :global(:root[data-look='instrument']) .meter-seg.lit {
    background: var(--accent-mark);
  }
  :global(:root[data-look='instrument']) .account-mark[data-mark='alert'] {
    width: 4px;
    height: 10px;
    border-radius: 0;
  }

  /* Midnight Line: each account is a line in its colour, its folders are
     stations on it, and the open folder is the lit station. The line runs
     down each folder group at a fixed x; every station sits on it whatever
     the folder's depth (the name's indent still shows depth), a child's
     station smaller. A signed-out or blocked account's line is broken. */
  :global(:root[data-look='midnight']) .account-key {
    display: block;
    flex: 0 0 auto;
    width: 14px;
    height: 4px;
    border-radius: var(--radius-sm);
    background: var(--account-line);
  }
  :global(:root[data-look='midnight']) .account-section > .folder-group {
    position: relative;
  }
  :global(:root[data-look='midnight']) .account-section > .folder-group::before {
    content: '';
    position: absolute;
    left: var(--space-4);
    top: 0;
    bottom: 0;
    width: 3px;
    background: var(--account-line);
  }
  :global(:root[data-look='midnight']) .account-section[data-suspended] > .folder-group::before {
    background: repeating-linear-gradient(to bottom, var(--account-line) 0 6px, transparent 6px 10px);
  }
  /* Centred on the line: the row is inset one --space-1 from the group, and
     the line's centre is 1.5px into its 3px. */
  :global(:root[data-look='midnight']) .account-section .folder-item:not(.account-header)::before {
    content: '';
    position: absolute;
    left: calc(var(--space-3) + 1.5px);
    top: 50%;
    bottom: auto;
    width: 9px;
    height: 9px;
    transform: translate(-50%, -50%);
    box-sizing: border-box;
    border-radius: 50%;
    border: 2px solid var(--account-line);
    background: var(--surface-sidebar);
  }
  :global(:root[data-look='midnight']) .account-section .folder-item:not(.account-header):not([data-depth='0'])::before {
    width: 7px;
    height: 7px;
  }
  :global(:root[data-look='midnight']) .account-section .folder-item.active:not(.account-header)::before {
    width: 13px;
    height: 13px;
    border-width: 3px;
    background: var(--accent-mark);
  }

  /* The Pinned section is off the line: its rows are shortcuts, not stops.
     On the line, a pinned folder was drawn as the account's first station,
     ahead of Notes (Tab S7, 2026-12-10). The line starts at Folders. */
  :global(:root[data-look='midnight']) .account-section > .folder-group.pinned-folders::before,
  :global(:root[data-look='midnight']) .account-section .pinned-folders .folder-item::before {
    content: none;
  }

  /* Slate Ink: selection by inversion — the open row is ink with paper text,
     not a rail over an overlay. E-paper does not fade: the row switches. */
  :global(:root[data-look='slate']) .folder-item {
    transition: none;
  }
  :global(:root[data-look='slate']) .folder-item.active {
    background: var(--text);
    /* Icon.svelte's semantic colours are ink in Slate, the inverted row's own
       colour, so on it they turn to paper. */
    --icon-pin: var(--text-inverse);
    --icon-tag: var(--text-inverse);
    --icon-danger: var(--text-inverse);
  }
  :global(:root[data-look='slate']) .folder-item.active::before {
    display: none;
  }
  :global(:root[data-look='slate']) .folder-item.active .folder-name,
  :global(:root[data-look='slate']) .folder-item.active .folder-icon,
  :global(:root[data-look='slate']) .folder-item.active .expand-toggle,
  :global(:root[data-look='slate']) .folder-item.active .account-name,
  :global(:root[data-look='slate']) .folder-item.active .account-backend-tag,
  :global(:root[data-look='slate']) .folder-item.active .account-lock,
  :global(:root[data-look='slate']) .folder-item.active .folder-blocked-indicator {
    color: var(--text-inverse);
  }
  :global(:root[data-look='slate']) .folder-item.active .expand-toggle:not(.empty):hover {
    background: none;
  }
  :global(:root[data-look='slate']) .folder-item.active .account-mark[data-mark='waiting'] {
    border-color: var(--text-inverse);
  }
  :global(:root[data-look='slate']) .folder-item.active .account-mark[data-mark='alert'] {
    background: var(--text-inverse);
  }
  .account-lock {
    display: inline-flex;
    align-items: center;
    flex: 0 0 auto;
    color: var(--text-muted);
  }

  /* A notice under its account: the sign-in it lost, a block, duplicates.
     Wraps: a sentence cut to one line loses the half that says what to do. */
  .account-notice {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--space-1) var(--space-2);
    margin: 0 var(--space-2) var(--space-1) calc(var(--space-2) + 24px);
    font-size: var(--size-xs);
    line-height: var(--leading);
    color: var(--text-secondary);
  }
  .account-notice.danger {
    color: var(--danger);
  }
  .notice-text {
    min-width: 0;
  }
  .notice-action {
    font: inherit;
    font-weight: var(--weight-semibold);
    color: var(--text);
    background: var(--surface-badge);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    padding: 0 var(--space-1-5);
    cursor: pointer;
    transition: border-color var(--dur-fast) var(--ease-out);
  }
  /* Opaque in both states (The Overlaid Contrast Rule): the border moves,
     not a translucent wash. */
  .notice-action:hover {
    border-color: var(--text-muted);
  }

  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    padding: 0;
    margin: -1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
    white-space: nowrap;
    border: 0;
  }

  /* Named unconditionally beside the address, not only on collision —
     Account.id is now `{backend}:{email}`, so two accounts CAN share an
     address on different backends and the address alone can't tell them
     apart. Muted: informational, not interactive. */
  .account-backend-tag,
  .account-chip-backend {
    font-size: var(--size-xs);
    color: var(--text-muted);
    background: var(--surface-badge);
    border-radius: var(--radius-sm);
    padding: 0 var(--space-1);
    flex: 0 0 auto;
    white-space: nowrap;
  }
  .account-backend-tag {
    /* Gives way ten times faster than the name beside it. */
    flex: 0 10 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  /* The duplicates notice's Review button is a .notice-action: neutral, not
     the selected-chip amber it used to borrow, which the Meaningful Colour
     Rule keeps for selection. The result line after a cleanup is quiet. */
  .dup-pill.result {
    color: var(--text-muted);
    font-style: italic;
  }

  .folder-item {
    display: flex;
    align-items: center;
    gap: 6px;
    /* Was `width: max-content` + `min-width: calc(100% - 8px)`, which let a long
       name extend the row past the pane so .folder-list scrolled horizontally
       rather than truncating. Two problems in practice:
         1. On macOS the scrollbar is an overlay that stays hidden until you
            actually scroll, so the only affordance saying "there is more text"
            was invisible — the name just ran under the right border mid-word.
         2. Scrolling a *tree* sideways hides the left edge, which is where the
            indentation, disclosure arrow and icon live — i.e. it hides the
            hierarchy, the one thing the tree exists to show.
       The account header (.account-email) already truncated with an ellipsis,
       so folder rows were also inconsistent with the pane above them. Now both
       ellipsize, and the full name stays reachable via the title tooltip. */
    width: calc(100% - var(--space-2));
    padding: var(--space-2) var(--space-2) var(--space-2) var(--space-2);
    background: none;
    border: none;
    cursor: pointer;
    text-align: left;
    border-radius: var(--radius);
    margin: 0 4px;
    transition: background var(--dur-fast) var(--ease-out);
    position: relative;
  }

  /* A folder sits one step in from its account's row, and a step further
     per level (--depth, set on the row). */
  .folder-item[data-depth]:not(.account-header) {
    padding-left: calc(var(--space-2) + (var(--depth, 0) + 1) * var(--space-3));
  }

  .folder-item:hover {
    background: var(--surface-hover);
  }

  .folder-item.active {
    background: var(--surface-active);
  }

  /* The lamp (DESIGN.md, The Lamp Marks Here Rule): the open folder carries
     the same short Lamp Mark rail as the open note, inside the row's rounded
     edge. 3:1 against this row at worst; Lamp Amber would not be. */
  .folder-item.active::before {
    content: '';
    position: absolute;
    left: var(--space-0-5);
    top: var(--space-2);
    bottom: var(--space-2);
    width: 3px;
    border-radius: var(--radius-sm);
    background: var(--accent-mark);
  }

  .folder-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: 0 0 auto;
    font-size: var(--size-md);
  }

  .folder-name {
    flex: 1;
    /* min-width: 0 is load-bearing: a flex item defaults to min-width: auto,
       which refuses to shrink below its own content, so the ellipsis would
       never trigger and the row would just overflow again. */
    min-width: 0;
    font-size: var(--size);
    line-height: var(--leading);
    color: var(--text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .expand-toggle {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 18px;
    height: 18px;
    font-size: var(--size-md);
    line-height: var(--leading-tight);
    color: var(--text-muted);
    border-radius: var(--radius-sm);
    flex-shrink: 0;
    user-select: none;
  }

  .expand-toggle:not(.empty):hover {
    background: var(--surface-active);
    color: var(--text);
  }

  /* Same badge NoteList puts on a note whose push was refused. */
  .folder-blocked-indicator {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    /* A drawn alert icon now, not a `!` on a wash (spec 2026-11-10). */
    margin-left: var(--space-1);
    color: var(--danger);
  }

  .folder-count {
    font-size: var(--size-xs);
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
    color: var(--text-muted);
    /* Opaque, not black-at-8%. This badge sits inside .folder-item, whose
       own background darkens on hover (0.06) and again when active (0.10), so
       an alpha badge composited THREE layers deep: on a selected row the count
       ended up as #696969 on #c7c3ba = 3.08:1, well under AA, and the darker
       the row got the worse it read. An opaque badge makes the ratio
       independent of row state — 5.44:1 everywhere. */
    background: var(--surface-badge);
    padding: 1px 6px;
    border-radius: var(--radius-sm);
  }

  /* sidebar/TagCloud.svelte carries the same rule for .tags-toggle. */
  .views-toggle {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1-5);
    /* The desktop hit area (DESIGN.md: 28px). */
    min-height: var(--hit-target-desktop);
    padding: 0 var(--space-1);
    background: none;
    border: none;
    border-radius: var(--radius-sm);
    font: inherit;
    font-size: var(--size-xs);
    font-weight: var(--weight-bold);
    letter-spacing: 0.04em;
    line-height: var(--leading-tight);
    text-transform: uppercase;
    color: var(--text-muted);
    cursor: pointer;
  }
  .views-toggle:hover {
    background: var(--surface-hover);
    color: var(--text-secondary);
  }
  .tags-caret { display: inline-flex; align-items: center; justify-content: center; }
  /* The Views header is a Tags-style toggle, lined up with the Tags one. */
  .views-header { margin: var(--space-1) var(--space-2) 0; }
  /* The Pinned header folds like Views; it keeps its pin glyph. */
  .pinned-header { margin: var(--space-1) var(--space-2) 0; }
  .pinned-toggle .group-icon { margin-right: 0; }
  /* Folded: how many shortcuts are tucked away, quieter than the label. */
  .pinned-total {
    font-weight: var(--weight-regular);
    letter-spacing: 0;
    color: var(--text-muted);
  }
  /* Under All accounts, each account's saved views sit under its name. */
  .view-account {
    margin: var(--space-2) var(--space-2) 0 calc(var(--space-2) + 4px);
    color: var(--text-muted);
    font-size: var(--size-xs);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .new-view .folder-name { color: var(--text-muted); }
  /* New view's place for an account that cannot hold __Views__ (§8.7). */
  .view-refusal {
    margin: var(--space-1) var(--space-2) var(--space-1) calc(var(--space-2) + 4px);
    color: var(--text-muted);
    font-size: var(--size-xs);
  }
  .sidebar-footer {
    position: relative;
    padding: 8px 10px 12px;
    border-top: 1px solid var(--border);
  }

  .footer-row {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
    margin-top: 2px;
    /* Reserve space above Android's gesture nav bar so Ask Jodd / App
       settings / About stay tappable (reported on-device via screenshot,
       Galaxy S23 FE: this row sat behind the 3-button nav bar). .sidebar is
       height: 100dvh, which on Android does not itself reserve nav-bar space
       the way env(safe-area-inset-bottom) does. No `max()` floor here —
       .footer-row had no pre-existing bottom padding, so an artificial
       minimum (e.g. max(8px, ...)) would add visible padding on desktop
       too, where the inset is 0. Plain env() resolves to exactly 0 there,
       an honest no-op; on Android it adds exactly the real inset, which is
       already the nav bar's height (no extra cushion needed on top of it). */
    padding-bottom: env(safe-area-inset-bottom);
  }
  .settings-gear {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    background: none;
    border: none;
    cursor: pointer;
    color: var(--text-muted);
    font-size: var(--size);
    gap: var(--space-1);
    padding: var(--space-0-5) var(--space-1);
    line-height: var(--leading-tight);
    flex-shrink: 0;
  }
  .settings-gear-label {
    font-size: var(--size-xs);
    font-weight: var(--weight-semibold);
  }
  .settings-gear:hover { color: var(--text-secondary); }
  .version-label {
    display: block;
    text-align: center;
    padding: 4px 0;
    border: none;
    background: none;
    color: var(--text-muted);
    font-size: var(--size-xs);
    cursor: pointer;
  }
  .version-label:hover { color: var(--text-secondary); text-decoration: underline; }

  .account-chip {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding: 6px 8px;
    background: var(--surface-sunken);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius);
    cursor: pointer;
    font-family: inherit;
    color: var(--text);
    text-align: left;
  }

  .account-chip:hover {
    background: var(--surface-hover);
  }

  /* A drawn dot, not a ● in the user's font (DESIGN.md: no text glyphs as
     icons). Pending is a muted ring like the account header's: amber means
     the user touched it, and a queue draining on its own is not that. */
  .account-chip-dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    box-sizing: border-box;
    background: var(--text-muted);
    flex-shrink: 0;
  }
  .account-chip-dot[data-state='synced'] {
    background: var(--success);
  }
  .account-chip-dot[data-state='pending'] {
    background: none;
    border: 1.5px solid var(--text-muted);
  }
  .account-chip-dot[data-state='blocked'],
  .account-chip-dot[data-state='signed-out'] {
    background: var(--danger);
  }

  .account-chip-email {
    flex: 1;
    font-size: var(--size-sm);
    line-height: var(--leading);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .account-chip-caret {
    display: inline-flex;
    align-items: center;
    color: var(--text-muted);
    flex-shrink: 0;
  }

  /* Touch (critique 2026-11-10, P1): the tablet keeps the full column, and
     its rows and icon buttons were desktop-sized — 28px rows and 16px icon
     buttons under a finger. A coarse pointer gets the 48px Touch Target; a
     mouse keeps the desktop density. The phone has its own pane
     (PhoneFolders), sized for touch already. */
  @media (pointer: coarse) {
    .folder-item,
    .account-chip,
    .version-label {
      min-height: var(--touch-target);
    }
    .expand-toggle {
      width: var(--touch-target);
      height: var(--touch-target);
      margin: calc(var(--space-3) * -1) 0;
    }
    .new-folder-btn,
    .settings-gear,
    .views-toggle,
    .notice-action {
      display: inline-flex;
      align-items: center;
      justify-content: center;
      min-width: var(--touch-target);
      min-height: var(--touch-target);
    }
  }
</style>
