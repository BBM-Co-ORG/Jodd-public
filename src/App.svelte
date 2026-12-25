<script lang="ts">
  import { createRefreshQueue } from "./lib/controllers/refreshQueue";
  import { noteKey, sameNote } from './lib/noteIdentity';
  import { refreshNotePersistence } from './lib/notePersistence';
  import { fetchFolderNotes, isFolderGone } from './lib/folderFetch';
  import { REFRESH_FOLDER_EVENT, type RefreshFolderRequest } from './lib/capture';
  import { mergeAccountListings } from './lib/mergeListings';
  import { createListingErrors, LEAVE, type ListingOutcome } from './lib/listingErrors';
  import { failureText, listingFailureText, placeName } from './lib/errorText';
  import { isRealFolderSelection } from './lib/components/askScope';
  import { settleReads, openNoteFolder, folderReadKey } from './lib/settleReads';
  import { onMount, onDestroy } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import AuthScreen from './lib/components/AuthScreen.svelte';
  import AccountAddHost from './lib/components/AccountAddHost.svelte';
  import Sidebar from './lib/components/Sidebar.svelte';
  import NoteList from './lib/components/NoteList.svelte';
  import TaskPane from './lib/components/TaskPane.svelte';
  import TrashList from './lib/components/TrashList.svelte';
  import TrashPreview from './lib/components/TrashPreview.svelte';
  import TabletChrome from './lib/components/TabletChrome.svelte';
  import NoteEditor from './lib/components/NoteEditor.svelte';
  import LessonExtractModal from './lib/components/LessonExtractModal.svelte';
  import StudioModal from './lib/components/StudioModal.svelte';
  import SkillDialog from './lib/components/SkillDialog.svelte';
  import AskJoddModal from './lib/components/AskJoddModal.svelte';
  import CommandPalette from './lib/components/CommandPalette.svelte';
  import TemplatePickerModal from './lib/components/TemplatePickerModal.svelte';
  import QuickCaptureModal from './lib/components/QuickCaptureModal.svelte';
  import RightContextPane from './lib/components/RightContextPane.svelte';
  import { loadWorkspaceSettings, refreshTemplates, quickCaptureOpen } from './lib/daily/workspaceStore';
  import { workspaceModules } from './lib/stores/workspaceModules';
  import {
    openRightPaneAsk,
    resolveDesktopRightPaneLayout,
    rightPaneOpen,
    rightPaneWidth,
    setRightPaneWidth,
    toggleRightPane,
  } from './lib/stores/rightPane';
  import OrganizeHost from './lib/components/OrganizeHost.svelte';
  import AiJobsHost from './lib/components/AiJobsHost.svelte';
import DupReviewHost from './lib/components/DupReviewHost.svelte';
  import AiConsentPrompt from './lib/components/AiConsentPrompt.svelte';
  import LinkSuggestionsModal from './lib/components/LinkSuggestionsModal.svelte';
  import About from './lib/components/About.svelte';
  import SignInBlocked from './lib/components/SignInBlocked.svelte';
  import WhatsNew from './lib/components/WhatsNew.svelte';
  import Settings from './lib/components/Settings.svelte';
  import ReindexRecoveryBanner from './lib/components/ReindexRecoveryBanner.svelte';
  import UpdateBanner from './lib/components/UpdateBanner.svelte';
  import ErrorBar from './lib/components/ErrorBar.svelte';
  import Toast from './lib/components/Toast.svelte';
  import TransferConfirm from './lib/components/TransferConfirm.svelte';
  import { calledOffText, type TransferCalledOff } from './lib/controllers/noteTransfer';
  import Arrival from './lib/components/Arrival.svelte';
  import { announceArrival, dismissArrival } from './lib/stores/arrival';
  import CaptureSheet from './lib/components/CaptureSheet.svelte';
  import type { PushConfirmation } from './lib/editorRenderDecision';
  import { isAuthenticated, notes, isLoading, isSaving, error, refreshNotes, accounts, activeAccounts, currentAccount, selectedNote, selectedFolder, navigateToFolder, recentlySavedUuids, recentSaveTimestamp, noteIndex, requestFolderRefresh, hydratedFolders, markFolderHydrated, selectedTags, setAccountNoteTags, selectedSmartFolder, smartSelectionKey, smartFolderNotes, newNoteFn, currentAccountCanWrite, lastPushConfirmation, viewSnapshot, tagScope, type SmartFolderKind } from './lib/stores/notes';
  import { listingLoaded, openFirstNoteAtStartup } from './lib/controllers/selection';
  import { createAuthLossHandler, isAuthLostError } from './lib/controllers/authLoss';
  import { smartFolderCommand } from './lib/smartFolders';
  import { onRemoteChanged as viewsOnRemoteChanged, onListingRefreshed as viewsOnListingRefreshed, runSelectedView, startViewRefreshRoutes, onViewPainted, openViewState } from './lib/views/viewsStore';
  import { refreshToday, refreshTodayBadge, onTodayRemoteChanged, startTodayRefreshRoutes } from './lib/tasks/todayStore';
  import { duplicateNote } from './lib/controllers/noteActions';
  import { refreshUnreviewed } from './lib/unreviewed';
  import { isInMemoryOnly, refreshSelection } from './lib/selectionRefresh';
  import { startAiJobsListener } from './lib/stores/aiJobs';
  import { extractModalOpen, whatsNewOpen, whatsNewVersions, askModalOpen, commandPaletteOpen, signInBlocked, linkSuggestions } from './lib/stores/ui';
  import { recordRecentNote, pruneRecentNotes } from './lib/palette/recentNotes';
  import { runAppHotkey } from './lib/appHotkeys';
  import { routeOauthError, type OauthErrorPayload } from './lib/signInBlocked';
  import { whatsNewForLaunch } from './lib/whatsNew';
  import { shouldFlush } from './lib/lifecycle';
  import type { MessageIndex, Note } from './lib/types';
  import { get } from 'svelte/store';
  import type { Account } from './lib/types';
  import { isAndroid } from './lib/stores/platform';
  import { refreshHiddenFromAi } from './lib/stores/aiScope';
  import { loadTvs } from './lib/tvs';
  import { ANDROID_TABLET_WIDE_BREAKPOINT, viewportWidth, androidLayoutMode, installKeyboardInsetVar } from './lib/stores/viewport';
  import { initCalendarPrefOnce } from './lib/format/dates';
  import { activePane, backLabel, navigateToPane, initPhoneNavHistory, handlePopState, hardwareBackFallback } from './lib/stores/phoneNav';
  type JoddBackWindow = Window & { __joddHardwareBack?: () => boolean };
  import { listTitle, listSubtitle, currentListTitle } from './lib/stores/listView';
  import { editorSaveState } from './lib/stores/editorSaveState';
  import { dupStats, extraGmailCopies } from './lib/stores/dupStats';
  import { settingsRoute } from './lib/stores/ui';
  import FolderAiSheet from './lib/components/FolderAiSheet.svelte';
  import PaneHeader from './lib/components/PaneHeader.svelte';
  import PhoneBar from './lib/components/PhoneBar.svelte';
  import PhoneTagsPane from './lib/components/PhoneTagsPane.svelte';
  import Icon from './lib/components/Icon.svelte';
  import NoteActionsButton from './lib/components/NoteActionsButton.svelte';

  // Dev-only window-title stamp. It is normal to have an installed
  // /Applications/Jodd.app AND a `tauri dev` build running at the same time,
  // and both windows are titled "Jodd" — so screenshots, clicks and hotkeys
  // silently go to whichever one macOS fronted. Stamping the dev window with
  // its page-load time makes the two impossible to confuse (and distinguishes
  // two dev windows from each other). import.meta.env.DEV is compiled out by
  // `vite build`, so a release window keeps the plain "Jodd" title.
  // Needs `core:window:allow-set-title` in capabilities/default.json —
  // core:window:default does NOT include it, and without it setTitle()
  // rejects. Log rather than swallow, so a missing permission is visible
  // instead of silently leaving both windows titled "Jodd".
  if (import.meta.env.DEV) {
    const stamp = new Date().toLocaleTimeString([], { hour12: false });
    getCurrentWindow()
      .setTitle(`Jodd — DEV ${stamp}`)
      .catch((e) => console.warn('dev title stamp failed:', e));
  }

  // Long safety net: every 10 min while focused do a full Notes-tree refresh.
  // Catches anything that drifted in other folders we haven't visited.
  const POLL_MS = 600_000;
  const REFRESH_THROTTLE_MS = 2_000;
  // Settle windows — refresh only fires if user "stays" (focused / on a folder)
  // for this long. Skips API calls during rapid Cmd-Tab and folder hopping.
  const FOCUS_SETTLE_MS = 10_000;
  // Becoming VISIBLE again is not a Cmd-Tab glance: on Android it is the app
  // coming back from a freeze that stopped every pull (it may have slept for
  // a day), and on desktop it is an un-minimize. Only long enough to collapse
  // the burst of focus events that arrive with it.
  const VISIBLE_SETTLE_MS = 1_000;
  const FOLDER_SETTLE_MS = 10_000;
  let pollTimer: ReturnType<typeof setInterval> | null = null;
  let focusSettleTimer: ReturnType<typeof setTimeout> | null = null;
  // When the pending focus settle fires; a later trigger never pushes an
  // earlier one back (see startFocusSettle).
  let focusSettleDue = 0;
  // Folders someone asked to have re-read (`REFRESH_FOLDER_EVENT`), per
  // account. Not a refresh intent of their own: the queue keeps only the
  // LATEST intent, so a focus settle landing behind one would drop it.
  // Instead every scheduled refresh drains these after its own read.
  const owedFolderReads = new Map<string, RefreshFolderRequest>();
  const owedKey = (r: RefreshFolderRequest) => `${r.accountId}\u0000${r.folder}`;
  let folderSettleTimer: ReturnType<typeof setTimeout> | null = null;
  let lastFolderSeen: string | null = null;
  let unlistenFocus: (() => void) | null = null;
  let lastRefreshAt = 0; // monotonic timestamp of the most recent loadNotes invocation
  const refreshQueue = createRefreshQueue(() => $isSaving, e => error.set(failureText('refresh your notes', e)));
  // Queue + drain: register an intent to refresh. If the blockers (in-flight
  // refresh OR active save) are clear, runs immediately. Otherwise the
  // function is parked in pendingRefresh — a single slot, not a queue, so
  // newer intents replace older ones (coalesce-to-latest). Once the blocker
  // clears, drainQueue picks it up and runs it.
  function scheduleRefresh(fn: () => Promise<void>) {
    // Folders re-read on every refresh path, not just the note-shaped ones.
    // `fn` only ever reloads NOTES, so $noteIndex — Sidebar's other folder
    // trigger — cannot see a change that touched only the `folders` table
    // (jodd-mcp writing straight to SQLite, or the sync worker draining a
    // dirty_new row). Those stayed invisible until the app restarted.
    //
    // Fired here rather than in requestRefresh() because requestRefresh is
    // NOT the single gate its comment claims: startFocusSettle() calls
    // scheduleRefresh directly, so focusing the window bypassed it entirely
    // and the only surviving trigger was the 10-minute poll. scheduleRefresh
    // is the real chokepoint every path funnels through.
    requestFolderRefresh();
    refreshQueue.schedule(async () => {
      try {
        await fn();
      } finally {
        await readOwedFolders();
        // And again after `fn`: the full listing is what DELETES folder rows
        // the remote no longer has, so the read above, fired before it ran,
        // always saw the rows it was about to prune. 2026-11-22, Tab S7: the
        // poll pruned 5 SSH folders and the sidebar kept showing them until
        // the next refresh (gotcha #6).
        requestFolderRefresh();
      }
    });
  }

  async function readOwedFolders() {
    // `loadFolderNotes` takes each one out as it reads it.
    for (const r of [...owedFolderReads.values()]) await loadFolderNotes(r.folder, r.accountId);
  }

  function onRefreshFolderEvent(e: Event) {
    const r = (e as CustomEvent<RefreshFolderRequest>).detail;
    if (!r?.accountId || !r.folder) return;
    owedFolderReads.set(owedKey(r), r);
    scheduleRefresh(async () => {});
  }

  function drainQueue() { refreshQueue.drain(); }

  // React to $isSaving falling false. The save path doesn't know about
  // pendingRefresh, but flipping $isSaving from true → false signals
  // "blocker cleared, try the queue".
  let lastSaving = false;
  $: {
    if (!$isSaving && lastSaving) drainQueue();
    lastSaving = $isSaving;
  }

  // Settles fire a SCOPED refresh (just the active folder) instead of the
  // full Notes-tree sweep. The 10-min poll handles drift in other folders.
  function startFocusSettle(ms = FOCUS_SETTLE_MS) {
    // The burst on return (onFocusChanged + tauri://focus + visibilitychange)
    // still collapses to one refresh, but a 10 s focus trigger arriving just
    // after the 1 s visible one must not push it back.
    if (focusSettleTimer !== null && focusSettleDue <= Date.now() + ms) return;
    cancelFocusSettle();
    focusSettleDue = Date.now() + ms;
    focusSettleTimer = setTimeout(() => {
      focusSettleTimer = null;
      // Queue rather than fire directly — if a save is in flight when this
      // settle hits, we want the refresh to happen as soon as the save
      // finishes, not be lost.
      scheduleRefresh(readSettleTargets);
    }, ms);
  }
  function cancelFocusSettle() {
    if (focusSettleTimer !== null) {
      clearTimeout(focusSettleTimer);
      focusSettleTimer = null;
    }
  }

  function startFolderSettle() {
    cancelFolderSettle();
    folderSettleTimer = setTimeout(() => {
      folderSettleTimer = null;
      scheduleRefresh(readSettleTargets);
    }, FOLDER_SETTLE_MS);
  }
  function cancelFolderSettle() {
    if (folderSettleTimer !== null) {
      clearTimeout(folderSettleTimer);
      folderSettleTimer = null;
    }
  }

  // What a settle reads: the selected folder AND the open note's own folder
  // (`settleReads`). With "All" selected the selected folder is a sentinel and
  // read nothing, so on Gmail — no minute detector — the open note was never
  // re-read on a return to the app, and typing into it forked a conflict copy
  // against the other device's newer revision (2026-11-12, Android).
  async function readSettleTargets() {
    for (const r of settleReads(get(selectedFolder), get(currentAccount), get(selectedNote))) {
      await loadFolderNotes(r.folder, r.accountId);
    }
  }

  // When each folder was last read from the backend, so opening a note can
  // skip a read a settle has just made.
  const folderReadAt = new Map<string, number>();
  // Opening a note reads its folder, unless something read it this recently.
  // The base a save builds on must be the remote's current one: Gmail has no
  // minute detector, and a folder read when it was selected can be many
  // minutes old by the time a note in it is opened and typed into.
  const NOTE_OPEN_READ_MS = 1_000;
  const NOTE_OPEN_FRESH_MS = 30_000;
  let noteOpenReadTimer: ReturnType<typeof setTimeout> | null = null;
  function startNoteOpenRead() {
    if (noteOpenReadTimer !== null) clearTimeout(noteOpenReadTimer);
    // Collapses a run of note hops into one read, of the note left open.
    noteOpenReadTimer = setTimeout(() => {
      noteOpenReadTimer = null;
      if (!get(isAuthenticated) || get(selectedFolder) === '__TRASH__') return;
      const r = openNoteFolder(get(selectedNote), get(currentAccount));
      if (!r || Date.now() - (folderReadAt.get(folderReadKey(r)) ?? 0) < NOTE_OPEN_FRESH_MS) return;
      // Owed rather than run directly: it waits behind a save in flight and
      // an in-flight refresh like every other read (scheduleRefresh).
      owedFolderReads.set(owedKey(r), r);
      scheduleRefresh(async () => {});
    }, NOTE_OPEN_READ_MS);
  }
  function cancelNoteOpenRead() {
    if (noteOpenReadTimer !== null) {
      clearTimeout(noteOpenReadTimer);
      noteOpenReadTimer = null;
    }
  }

  // A dismissed account must not stay selected — every read for it is either
  // filtered out or refused, so the UI would sit on an account that returns
  // nothing and explains nothing.
  $: if ($currentAccount && !$activeAccounts.some((a) => a.id === $currentAccount)) {
    currentAccount.set($activeAccounts[0]?.id ?? null);
  }

  // Watch $selectedFolder. Doctrine: navigation must never block on Gmail.
  // First step is ALWAYS to paint from the SQLite cache — sub-ms read,
  // synchronous to the user. Reconciliation against Gmail (refresh + merge
  // + prune) is handed off to the existing settle/sweep machinery as a
  // background concern. The brand-new-folder case "Folder not found" can't
  // happen here: list_cached_notes_in_folder returns [] for any unknown
  // label, no error.
  $: if ($selectedFolder !== lastFolderSeen) {
    lastFolderSeen = $selectedFolder;
    if ($isAuthenticated) {
      const acctNow = get(currentAccount);
      const f = $selectedFolder;
      // Recently Deleted ("__TRASH__") has its own loader (TrashList) and is
      // NOT a real Notes label — skip the cache paint + Gmail settle entirely.
      if (f !== '__TRASH__') {
        if (acctNow && f === '__ALL__') {
          // The "All <account>" row filters $notes by account rather than by
          // label — so what it shows is whatever the last folder happened to
          // load, and clicking it appeared to do nothing at all. It needs the
          // account painted, not a folder.
          paintAccountFromCache(acctNow);
        } else if (acctNow && f) {
          // Immediate cache paint — does not touch the remote.
          paintFolderFromCache(acctNow, f);
        }
        // Background reconciliation: a fresh server fetch lands within ~10s
        // via the folder settle, which goes through the queue and respects
        // the $isSaving / inFlightRefresh blockers. The sweep tick handles
        // catch-up for folders the user lingered on long enough to miss.
        startFolderSettle();
      }
      // Titled: the note opened from this list names it in its Back (§5.1).
      navigateToPane('list', currentListTitle());
    }
  }

  // Parallel to the folder-change watcher above: pushes the phone nav stack
  // to the note pane whenever a DIFFERENT note becomes selected. Covers
  // every path that calls selectedNote.set() — NoteList's click/keyboard
  // selection and new-note creation — without NoteList needing to know
  // navigation exists. The one path it cannot see is a tap on the note that
  // is ALREADY selected (no change to observe), so NoteList's plain click
  // also calls navigateToPane('note'). Clearing the selection (uuid → null, e.g. a note
  // deleted out from under the editor) intentionally does not pop the
  // stack; the user backs out via the phone pane header or system back.
  let lastNoteUuidSeen: string | null = null;
  $: {
    const uuid = $selectedNote ? noteKey($selectedNote) : null;
    if (uuid !== lastNoteUuidSeen) {
      lastNoteUuidSeen = uuid;
      if (uuid) navigateToPane('note');
      if (uuid) startNoteOpenRead();
    }
  }

  // Tag navigation, parallel to the folder block above. Selecting tags paints
  // the UNION of their notes from the SQLite cache into $notes (one IPC, no
  // Gmail); NoteList then narrows to AND/OR per the match mode. Paint depends
  // only on WHICH tags are selected, not the mode — the union is a superset of
  // both, so toggling AND/OR re-filters without a re-fetch. Folder and tag
  // views are mutually exclusive — Sidebar.selectFolder clears the selection.
  let lastTagKey = '';
  let lastTagAccount: string | null = null;
  $: {
    const key = JSON.stringify([...$selectedTags].sort());
    const account = $currentAccount;
    if (key !== lastTagKey || account !== lastTagAccount) {
      const tagsChanged = key !== lastTagKey;
      lastTagKey = key;
      lastTagAccount = account;
      if ($isAuthenticated && $selectedTags.size > 0) {
        // The same tag set in another account is another listing, so the
        // account counts for the PAINT (a pick waits on it to open its first
        // note — controllers/selection.ts). Not under the all-accounts tag
        // scope: NoteList's cross-account read already covers every account,
        // and an account change there is a row tap following its note
        // (NoteList.followNoteContext), not a new view.
        if (account && (tagsChanged || get(tagScope) !== 'all')) paintTagsFromCache(account, [...$selectedTags]);
        // Phone stack: selecting a tag from the Folders pane must land on the
        // list pane, same as picking a folder. Sidebar.selectTag never
        // touches $selectedFolder, so the folder watcher above can't see
        // this — it needs its own navigateToPane call. Titled `#tag`. Only
        // for a new tag set: an account change alone (a tapped note's
        // account, a dismissed account's fallback) is not a navigation, and
        // pushing the list then would pull the user off the note pane.
        if (tagsChanged) navigateToPane('list', currentListTitle());
      }
    }
  }

  // Smart Folder navigation, parallel to the folder/tag blocks above.
  // Fully virtual (design spec decision 4) — no folders-table row, so this
  // is a dedicated fetch path, not a variant of paintFolderFromCache.
  let lastSmartFolderKey = '';
  $: {
    const sf = $selectedSmartFolder;
    const key = sf ? smartSelectionKey(sf) : '';
    if (key !== lastSmartFolderKey) {
      lastSmartFolderKey = key;
      // A saved view's errors and notices belong to that view only.
      if (sf?.kind !== 'view') openViewState.set(null);
      if (sf) {
        if (sf.kind === 'view') loadSavedView();
        else if (sf.kind === 'today') void refreshToday(sf.account);
        else loadSmartFolderNotes(sf.account, sf.kind);
        // Phone stack: entering a Smart Folder from the Folders pane must
        // land on the list pane. Sidebar.selectSmartFolder deliberately
        // leaves $selectedFolder untouched (see its comment), so the folder
        // watcher above never fires for this path. Titled by the Smart
        // Folder's name.
        navigateToPane('list', currentListTitle());
      } else {
        smartFolderNotes.set([]);
      }
    }
  }

  // `accountId: null` is All accounts: the command reads every active
  // account (lib.rs `accounts_in_scope`, spec 2026-11-13 §3.3).
  async function loadSmartFolderNotes(accountId: string | null, kind: SmartFolderKind) {
    const view = viewSnapshot();
    // A load that finishes after the user moved to another Smart Folder must
    // not paint its rows under that one's name.
    const stillShown = () => {
      const sf = get(selectedSmartFolder);
      return sf?.account === accountId && sf.kind === kind;
    };
    try {
      const command = smartFolderCommand(kind);
      const rows = await invoke<any[]>(command, { accountId });
      if (stillShown()) smartFolderNotes.set(rows);
    } catch (e) {
      console.error('loadSmartFolderNotes failed', e);
      if (stillShown()) smartFolderNotes.set([]);
    } finally {
      listingLoaded('smart', view);
    }
  }

  // A saved view (spec 2026-11-19 §8.5): run it from SQLite. runSelectedView
  // paints only while it is the newest run of the view still selected. The
  // pick waiting on it is settled by whichever run PAINTS (onViewPainted,
  // registered in onMount) — this one, or a save / remote-changed re-run that
  // superseded it mid-flight. Settling here in `finally` answered the pick
  // with the empty list a superseded run left (task 10 review, round 1).
  // Only a run that failed outright settles from here, so the pick never hangs.
  function loadSavedView() {
    const view = viewSnapshot();
    void runSelectedView().catch((e) => {
      console.error('runSelectedView failed', e);
      listingLoaded('smart', view);
    });
  }

  // Ensure every note carrying any selected tag is present and fresh in $notes.
  // Unlike the folder paint we don't drop anything — folder notes stay put;
  // they just won't match the tag filter. Existing copies of these uuids are
  // replaced with the cache rows so the list shows current content.
  async function paintTagsFromCache(accountId: string, tags: string[]) {
    if (tags.length === 0) return;
    const view = viewSnapshot();
    try {
      const cached = await invoke<any[]>('list_cached_notes_with_tags', {
        accountId,
        tags,
      });
      if (cached.length === 0) return;
      const byUuid = new Set(cached.map((n: any) => n.uuid));
      notes.update((ns) => {
        const kept = ns.filter(
          (n) => !(n.account_id === accountId && byUuid.has(n.uuid)),
        );
        return [...kept, ...cached];
      });
      reconcileSelection(get(notes));
    } catch (e) {
      console.error('paintTagsFromCache failed', e);
    } finally {
      listingLoaded('tags', view);
    }
  }

  // Doctrine-compliant navigation: replace just this folder's notes with
  // the SQLite snapshot, in one synchronous IPC. Survivors (tmp: blanks
  // and notes saved within the last 30s) are preserved exactly as
  // loadFolderNotes does, so a save-then-navigate sequence doesn't drop
  // the user's in-flight work.
  // The "All <account>" counterpart of paintFolderFromCache. Same doctrine —
  // one local SQLite read, no remote — but scoped to the account rather than
  // to a label, because the All row has no label to scope by.
  //
  // Until this existed, selecting All left $notes holding only the folder the
  // user came from, so the list did not change and the header count disagreed
  // with the sidebar. The sidebar was right: its number comes from the index,
  // which knows the whole account.
  async function paintAccountFromCache(accountId: string) {
    const view = viewSnapshot();
    try {
      const cached = await invoke<any[]>('list_cached_notes', { accountId });
      const cachedUuids = new Set(cached.map((n: any) => n.uuid));
      const recents = get(recentlySavedUuids);
      const cutoff = Date.now() - 30_000;
      notes.update((ns) => {
        // Everything belonging to OTHER accounts is untouched — the All view
        // is per-account, and other accounts' notes are not ours to drop.
        const others = ns.filter((n) => n.account_id !== accountId);
        const mine = ns.filter((n) => n.account_id === accountId);
        const survivors = mine.filter(
          (n) =>
            n.uuid &&
            !cachedUuids.has(n.uuid) &&
            (n.uuid.startsWith('tmp:') ||
              recentSaveTimestamp(recents, n.account_id, n.uuid) > cutoff),
        );
        return [...others, ...survivors, ...cached];
      });
      reconcileSelection(get(notes));
    } catch (e) {
      // Same posture as paintFolderFromCache: a failed local read is
      // exceptional and the next navigation retries. Never an error banner
      // for something the cache recovers from on its own.
      console.error('paintAccountFromCache failed', e);
    } finally {
      listingLoaded('folder', view);
    }
  }

  async function paintFolderFromCache(accountId: string, folderPath: string) {
    const view = viewSnapshot();
    try {
      const cached = await invoke<any[]>('list_cached_notes_in_folder', {
        accountId,
        path: folderPath,
      });
      const cachedUuids = new Set(cached.map((n: any) => n.uuid));
      const recents = get(recentlySavedUuids);
      const cutoff = Date.now() - 30_000;
      // One account's folder: another account's folder of the same name is
      // not what this read covered (as in `loadFolderNotes`).
      const inThis = (n: any) => n.label === folderPath && (n.account_id ?? accountId) === accountId;
      notes.update((ns) => {
        const out: any[] = [];
        for (const n of ns) {
          if (!inThis(n)) out.push(n);
        }
        const localInFolder = ns.filter(inThis);
        const survivors = localInFolder.filter(
          (n) =>
            n.uuid &&
            !cachedUuids.has(n.uuid) &&
            (n.uuid.startsWith('tmp:') ||
              recentSaveTimestamp(recents, n.account_id, n.uuid) > cutoff),
        );
        return [...out, ...survivors, ...cached];
      });
      reconcileSelection(get(notes));
      // Under-hydration guard. The server index ($noteIndex) drives the
      // sidebar count and may know this folder holds notes the local cache
      // hasn't fetched yet (notes created on another device, or a cache that
      // was pruned). The paint above is authoritative for what's local, but
      // leaving the user on an empty list while the badge says N is the
      // count-vs-list gap we're fixing. If the index reports more notes in
      // this folder than the cache returned, fetch it NOW instead of waiting
      // for the ~10s folder settle. Navigation still felt instant (we already
      // painted); this only closes the gap fast. loadFolderNotes reconciles,
      // so a stale over-count costs at most one harmless fetch.
      const idx = get(noteIndex).get(accountId) ?? [];
      let indexCount = 0;
      for (const s of idx) if (s.label === folderPath) indexCount++;
      if (indexCount > cached.length) {
        scheduleRefresh(() => loadFolderNotes(folderPath));
      }
    } catch (e) {
      // SQLite read failing is exceptional; log and let the next refresh
      // try again. Don't surface to the user — navigation should never
      // show errors that the cache can transparently recover from.
      console.error('paintFolderFromCache failed', e);
    } finally {
      // A pick waiting on this folder's listing opens its first note now
      // (controllers/selection.ts) — only if the view is still this one.
      listingLoaded('folder', view);
    }
  }

  // The list entry's title follows the view while the list shows: accounts
  // loading (the cold-start "All <account>" renames from the id to the
  // account's name), a search starting or ending ("Search"), a tag chip
  // toggled in the list. Every list PUSH names its title at the push; this
  // keeps the entry honest afterwards, so Back from a note opened here names
  // what the user actually saw. navigateToPane on the active pane is a
  // rename — queued safely while a history jump is in flight — and inert off
  // the phone layout.
  let phoneNavSeeded = false;
  $: if (phoneNavSeeded && $activePane === 'list') navigateToPane('list', $listTitle);

  // Phone Folders gear: a dot while any active account has duplicates to
  // review (the same count as the Sidebar's dup pill, stores/dupStats.ts).
  $: anyDuplicates = $activeAccounts.some((a) => extraGmailCopies($dupStats, a.id) > 0);

  // The phone list header's Search action focuses NoteList's own field.
  function focusListSearch() {
    document.querySelector<HTMLInputElement>('.note-list .search-input')?.focus();
  }

  // React to the false → true transition of $isAuthenticated, regardless of
  // which path flipped it (initial check, oauth-success event, or AuthScreen's
  // polling fallback). Avoids the case where the event is missed and polling
  // sets the flag but nobody triggers loadNotes.
  let lastAuthed = false;
  // True when this session's sign-in came through the door (AuthScreen):
  // the first check said signed out, or the user was signed out since. Only
  // then does the index pass end in the arrival line; a launch that was
  // already signed in has nothing to announce.
  let cameThroughDoor = false;
  $: if ($isAuthenticated && !lastAuthed) {
    lastAuthed = true;
    const arriving = cameThroughDoor;
    cameThroughDoor = false;
    (async () => {
      // The cold-start list's name, for the Back label of a note opened from
      // it. Accounts may not be loaded yet; the id stands in for the name,
      // which only the "All <account>" view shows — the title sync above
      // renames it once they load.
      initPhoneNavHistory(currentListTitle());
      phoneNavSeeded = true;
      await refreshAccounts();
      // Phase 2 paint: SQLite replica → UI in sub-ms, so the user sees a
      // populated list before any network call returns.
      await loadCachedNotes();
      // Desktop and tablet open the starting view's first note, as a pick
      // would (controllers/selection.ts) — once, here, never on a refresh.
      openFirstNoteAtStartup();
      // Provenance is local too: the unreviewed chip must not wait on the
      // index pass below, nor on the first loadNotes (a 48 s Gmail pull on
      // 2026-10-08 held it back).
      refreshUnreviewedLocal(get(activeAccounts).map((a) => a.id));
      void refreshTodayBadge();
      // P5 (spec 2026-11-30 §6): local reads, never waiting on the network.
      void loadWorkspaceSettings();
      void refreshTemplates();
      // Phase C — fast index pass first: every account's {msg_id, label}
      // list. This is what populates the sidebar counts. No bodies yet.
      await indexAllAccounts();
      if (arriving) announceArrivalFromIndex();
      // Tags are Jodd-local SQLite state — load each account's full tag map
      // so the sidebar Tags section and note chips are populated on cold
      // start, before any Gmail fetch. Cheap, pure-local; failures log.
      await loadTags();
      // Cross-Jodd pin sync: pull each account's meta_label sidecars and
      // apply pin state to the cache. Runs in parallel across accounts —
      // each one only hits meta_label (small, scoped) so this completes
      // in a second or two even on mailboxes with many sidecars. Failures
      // log but don't block the cold-start path; pins will catch up on
      // the next sync_pin_state trigger or a list_notes refresh.
      try {
        const list = get(activeAccounts);
        // sync_tag_state is a disabled no-op (tags round-trip via inline
        // #hashtags in the body, not a sidecar) — kept in the Promise.allSettled
        // alongside sync_pin_state only so removing it doesn't require touching
        // this call site too.
        await Promise.allSettled(
          list.flatMap((a) => [
            invoke<number>('sync_pin_state', { accountId: a.id }).catch((e) => {
              console.warn(`sync_pin_state failed for ${a.id}:`, e);
              return 0;
            }),
            invoke<number>('sync_tag_state', { accountId: a.id }).catch((e) => {
              console.warn(`sync_tag_state failed for ${a.id}:`, e);
              return 0;
            }),
          ]),
        );
        // Re-paint from the cache: pin reorders the list, and tag rows
        // landing in note_tags need to be reloaded into the noteTagsByAccount
        // store so chips + sidebar count cloud reflect the synced state.
        await loadCachedNotes();
        await loadTags();
        // sync_pin_state also applied folder pins (spec
        // 2026-12-10-folder-pins-design); the Sidebar's Pinned group reads
        // them on its folder refresh (gotcha #6).
        requestFolderRefresh();
      } catch (e) {
        console.warn('cold-start sidecar sync failed:', e);
      }
      // Phase C — hydrate the focused folder FIRST so the visible NoteList
      // has fresh server data immediately. Other folders are filled in by
      // the background sweep below.
      const acctNow = get(currentAccount);
      const folderNow = get(selectedFolder);
      if (acctNow && isRealFolderSelection(folderNow)) {
        try { await loadFolderNotes(folderNow); } catch (e) { console.error(e); }
      }
      startBackgroundSweep();
    })();
    startFocusPolling();
  } else if (!$isAuthenticated && lastAuthed) {
    lastAuthed = false;
    cameThroughDoor = true;
    dismissArrival();
    stopPolling();
    cancelFocusSettle();
    cancelFolderSettle();
    cancelNoteOpenRead();
    stopBackgroundSweep();
  }

  function startPolling() {
    stopPolling();
    pollTimer = setInterval(() => {
      // Use the throttled gate so the periodic poll doesn't double-up
      // with focus/activity refreshes that fire on the same tick.
      requestRefresh('poll');
    }, POLL_MS);
  }

  // Single throttled gate for ALL refresh triggers. Coalesces:
  //   - focus events (onFocusChanged, tauri://focus, visibilitychange)
  //   - activity events (mouseenter, keydown)
  //   - periodic poll
  //   - manual refresh button
  //
  // Two layers of guarding:
  //   1) inFlightRefresh — if a fetch is already running, return its Promise.
  //      Without this, Cmd-Tab back fires onFocusChanged + tauri://focus +
  //      visibilitychange all within ~16ms, each calling loadNotes() in
  //      parallel — 3 round-trips for one user event.
  //   2) lastRefreshAt + per-source min-gap — protects against bursty
  //      triggers from the same source (e.g. mousemove storms).
  function requestRefresh(source: 'focus' | 'poll' | 'manual' | 'folder' | 'remote') {
    // Throttle prevents bursty triggers (poll + manual click in the same tick)
    // from queuing redundant work. Manual button skips it — explicit user
    // action wins. Settle/folder paths go through scheduleRefresh directly.
    const minGap = source === 'manual' ? 0 : REFRESH_THROTTLE_MS;
    if (Date.now() - lastRefreshAt < minGap) return Promise.resolve();
    lastRefreshAt = Date.now();
    scheduleRefresh(() => loadNotes());
    return Promise.resolve();
  }

  function stopPolling() {
    if (pollTimer !== null) {
      clearInterval(pollTimer);
      pollTimer = null;
    }
  }

  async function startFocusPolling() {
    // Listen to native window focus (fires on Cmd-Tab away too, unlike browser
    // visibilitychange). Pause polling when unfocused to save battery/quota;
    // refresh immediately when focus returns (highest-value moment for sync).
    const win = getCurrentWindow();
    console.log('[jodd] registering onFocusChanged listener');

    // All three focus paths route through startFocusSettle(), which restarts
    // the same 10s settle timer each time — so the burst that fires when
    // Cmd-Tab back triggers onFocusChanged + tauri://focus + visibilitychange
    // within one animation frame collapses to a single refresh. Note this
    // path reaches scheduleRefresh DIRECTLY, not via requestRefresh(): the
    // throttle gate there covers the poll and manual paths only.
    const unlisten1 = await win.onFocusChanged(({ payload: focused }) => {
      if (focused) {
        startFocusSettle();
        startPolling();
      } else {
        cancelFocusSettle();
        stopPolling();
      }
    });
    const unlisten2 = await listen('tauri://focus', () => {
      startFocusSettle();
      startPolling();
    });
    const unlisten3 = await listen('tauri://blur', () => {
      cancelFocusSettle();
      stopPolling();
    });

    // The sync worker's change detector found a real remote change and dropped
    // the cached read (see `detect_remote_changes` / `frontend_wakeup_needed`).
    // Dropping a cache is invisible from here: nothing re-reads through it
    // until the 10-minute poll comes round, so an edit made in Apple Notes sat
    // unseen for up to ten minutes with the backend having known about it the
    // whole time.
    //
    // The payload is an account id and nothing else. It is a nudge, not a
    // delivery — the authoritative read this schedules is the same one the
    // poll performs, which is what keeps this from becoming a second, thinner
    // copy of the pull path. Routed through requestRefresh rather than
    // scheduleRefresh so the throttle covers several accounts detecting in the
    // same tick.
    const unlisten4 = await listen<string>('remote-changed', (e) => {
      console.log(`[jodd] remote change on ${e.payload} — refreshing`);
      // The worker records provenance before it emits, so the chip can be
      // refreshed from SQLite now — not behind an in-flight pull in the refresh
      // queue, and not dropped by requestRefresh's throttle (gotcha #6).
      refreshUnreviewedLocal(get(activeAccounts).map((a) => a.id));
      onTodayRemoteChanged();
      // Saved views read SQLite the worker just changed: their list and the
      // open view are re-read now, not behind the throttled refresh (gotcha #6).
      viewsOnRemoteChanged(e.payload);
      requestRefresh('remote');
    });

    // A receipt, not a nudge — so unlike `remote-changed` it DOES carry
    // content. It names the bytes the backend accepted, which is the one
    // thing the editor cannot re-read for itself: the cache row holds
    // whatever the note looks like NOW, and a local edit landing mid-push has
    // already moved past what actually went out. Deliberately does not
    // schedule a refresh; nothing on screen is stale because of a push.
    const unlistenPersistence = await listen<{ accountId: string; uuid: string }>('note-persistence-changed', (e) => {
      void refreshNotePersistence({ account_id: e.payload.accountId, uuid: e.payload.uuid });
    });
    const unlisten5 = await listen<PushConfirmation>('note-pushed', (e) => {
      lastPushConfirmation.set(e.payload);
    });
    // A move to another account the worker called off (spec
    // 2026-11-13-cross-account-move-copy §4.3). The list already refreshes on
    // the `remote-changed` sent beside it; this says why the original is back.
    const unlistenTransfer = await listen<TransferCalledOff>('note-transfer-called-off', (e) => {
      error.set(calledOffText(e.payload));
    });
    // Desktop Global Quick Capture (spec 2026-11-30 §6.3): the OS-wide
    // shortcut focuses the window in Rust, then asks for the capture box.
    const unlistenQuickCapture = await listen('quick-capture-open', () => {
      quickCaptureOpen.set(true);
    });

    // Background AI jobs: keeps the jobs list current and announces a finished
    // note wherever the user is (spec 2026-12-14 §5.3).
    const unlistenAiJobs = await startAiJobsListener();

    const onVis = () => {
      if (document.visibilityState === 'visible') {
        startFocusSettle(VISIBLE_SETTLE_MS);
        startPolling();
      } else {
        cancelFocusSettle();
        stopPolling();
      }
    };
    document.addEventListener('visibilitychange', onVis);

    // Activity-based refreshes (mouseenter/keydown) were removed — they
    // overlapped with focus-settle + the 10-min poll, and produced up to 6
    // calls/min for active users without adding signal. Focus settle + poll
    // + manual ⟳ button + folder settle cover all the cases.

    unlistenFocus = () => {
      unlisten1();
      unlisten2();
      unlisten3();
      unlistenTransfer();
      unlistenQuickCapture();
      unlisten4();
      unlisten5();
      unlistenPersistence();
      unlistenAiJobs();
      document.removeEventListener('visibilitychange', onVis);
    };

    // Assume the window is focused on mount (it usually is — sign-in just happened).
    startPolling();
  }

  // onMount is async, so its return value cannot be a cleanup; keep it here.
  let stopKeyboardInsetVar: (() => void) | undefined;
  let stopViewRefreshRoutes: (() => void) | undefined;
  let stopTodayRefreshRoutes: (() => void) | undefined;
  let stopViewPainted: (() => void) | undefined;

  onMount(async () => {
    // Sync, before any await: --kb-inset must exist before the first paint
    // that could reference it.
    stopKeyboardInsetVar = installKeyboardInsetVar();
    // Saved views: each active account's list, and the local routes back
    // (a save, a move or delete, an account change) — gotcha #6.
    stopViewRefreshRoutes = startViewRefreshRoutes();
    // Today badge + open Today view refresh routes + midnight rollover.
    stopTodayRefreshRoutes = startTodayRefreshRoutes();
    // A run painted the selected view: settle a pick waiting on its listing.
    // The snapshot is now's — a paint only lands while that view is still
    // selected, and listingLoaded ignores it unless a pick for this view waits.
    stopViewPainted = onViewPainted(() => listingLoaded('smart', viewSnapshot()));
    // Sync too: seeds the Date display setting before any date is rendered.
    initCalendarPrefOnce();
    // Sync, before any await: What's New below pushes a history entry, and
    // the phone stack is seeded as soon as is_authenticated returns. A jump
    // that lands before this listener exists is lost, and phoneNav waits for
    // it forever (live pass 2026-10-21: "‹ Folders" dead after What's New).
    window.addEventListener('popstate', handlePopState);
    // Android Back the WebView refuses reaches MainActivity, which asks this
    // before it backgrounds Jodd (see hardwareBackFallback).
    (window as JoddBackWindow).__joddHardwareBack = hardwareBackFallback;

    // What's New: show release notes once per version bump (see src/lib/whatsNew.ts).
    try {
      const versions = await whatsNewForLaunch();
      if (versions.length > 0) {
        whatsNewVersions.set(versions);
        whatsNewOpen.set(true);
      }
    } catch (e) {
      console.error('whats-new check failed', e);
    }

    const authed = await invoke<boolean>('is_authenticated');
    if (!authed) cameThroughDoor = true;
    isAuthenticated.set(authed);
    if (authed) void refreshHiddenFromAi();
    // Flag file only (gotcha #15): the AI menu's "What's on my TV" reads this store.
    void loadTvs();

    await listen<string>('oauth-success', async () => {
      isAuthenticated.set(true);
    });

    // Payload gained a second field on 2026-08-17 (see `OauthError` in
    // src-tauri/src/lib.rs): a Microsoft refusal may carry the URL an IT
    // administrator needs, which a bare string could not.
    await listen<OauthErrorPayload>('oauth-error', (event) => {
      const routed = routeOauthError(event.payload);
      if ('panel' in routed) signInBlocked.set(routed.panel);
      else error.set(routed.errorText);
    });

    window.addEventListener('jodd:open-note', onOpenNoteEvent);
    window.addEventListener(REFRESH_FOLDER_EVENT, onRefreshFolderEvent);

    // Flush the sync worker on visibility transitions. Android freezes
    // backgrounded processes, which stops the worker's 5s sleep/tick loop
    // mid-cycle — a note edited just before switching apps would otherwise
    // sit `dirty` with no signal to the user. Going hidden is the last
    // chance to push before the freeze; becoming visible again is a chance
    // to catch up rather than waiting out the remaining sleep. Errors are
    // swallowed deliberately: a failed opportunistic flush must never
    // surface as a user-visible error — the row stays dirty and the 5s
    // loop retries. See src/lib/lifecycle.ts.
    document.addEventListener('visibilitychange', onVisibility);
    window.addEventListener('pagehide', onPageHide);
  });

  onDestroy(() => {
    stopKeyboardInsetVar?.();
    stopViewRefreshRoutes?.();
    stopTodayRefreshRoutes?.();
    stopViewPainted?.();
    refreshQueue.dispose();
    stopPolling();
    cancelFocusSettle();
    cancelFolderSettle();
    unlistenFocus?.();
    window.removeEventListener('jodd:open-note', onOpenNoteEvent);
    window.removeEventListener(REFRESH_FOLDER_EVENT, onRefreshFolderEvent);
    document.removeEventListener('visibilitychange', onVisibility);
    window.removeEventListener('pagehide', onPageHide);
    window.removeEventListener('popstate', handlePopState);
    delete (window as JoddBackWindow).__joddHardwareBack;
  });

  function onVisibility() {
    if (shouldFlush(document.visibilityState)) {
      invoke('flush_sync').catch(() => {});
      return;
    }
    // Becoming visible again is a repair point, not just a flush point.
    //
    // On Android the iCloud sign-in page does not sit *over* Jodd — wry
    // attaches it with `activity.setContentView`, which detaches Jodd's own
    // webview from the view hierarchy (gotcha #31). A detached WebView is
    // hidden as far as the page is concerned, and 0.28.2 shipped with the
    // symptom that proves something is lost across that gap: a signed-in
    // iCloud account was written to accounts.json, indexed, and announced with
    // `oauth-success`, and the sidebar still showed one account until the app
    // was restarted.
    //
    // Whatever was missed — the awaited reply, the event, or both — the cure
    // is the same and is cheap: re-read the authoritative list from SQLite the
    // moment the page is back on screen. `refreshAccounts` is a local command,
    // so this costs no network and runs on every platform, where it is simply
    // a no-op that re-confirms what is already displayed.
    console.log('[jodd] page visible again — re-reading accounts');
    refreshAccounts().catch((e) => console.warn('visibility refresh failed', e));
  }

  function onPageHide() {
    invoke('flush_sync').catch(() => {});
  }

  // Ask Jodd citation chips dispatch this event (see AskJoddModal's
  // onAnswerClick — chips are rendered from a string via {@html} so they
  // can't carry Svelte handlers directly). Mirrors NoteEditor's
  // openConnection(): switch $currentAccount if the note lives in a
  // different account, then select it. Uses list_cached_notes (pure local
  // read, no Gmail touch — doctrine) rather than $notes, since a note cited
  // from a folder that hasn't been navigated to yet may not be loaded there.
  function onOpenNoteEvent(e: Event) {
    const { uuid, accountId } = (e as CustomEvent).detail;
    selectNoteByUuid(accountId, uuid);
  }

  async function selectNoteByUuid(accountId: string, uuid: string) {
    if (!accountId || !uuid) return;
    try {
      await refreshNotePersistence({ account_id: accountId, uuid });
      const cached = await invoke<Note[]>('list_cached_notes', {
        accountId,
      });
      const found = cached.find((n) => sameNote(n, { account_id: accountId, uuid }));
      if (!found) {
        console.warn('selectNoteByUuid: uuid not found in cache', accountId, uuid);
        return;
      }
      if (get(currentAccount) !== accountId) currentAccount.set(accountId);
      selectedNote.set(found);
      if (get(isAndroid) && get(androidLayoutMode) === 'phone') {
        navigateToPane('note', found.title || 'Untitled');
      }
    } catch (e) {
      console.warn('selectNoteByUuid failed', e);
    }
  }

  async function copyUnwritableNote(accountId: string, uuid: string) {
    if (!accountId || !uuid) return;
    try {
      const found = await invoke<Note | null>('get_cached_note', { accountId, uuid });
      if (!found) return;
      if (get(currentAccount) !== accountId) currentAccount.set(accountId);
      await duplicateNote(found);
      if (get(isAndroid) && get(androidLayoutMode) === 'phone') {
        const opened = get(selectedNote);
        if (opened) navigateToPane('note', opened.title || 'Untitled');
      }
    } catch (e) {
      error.set(failureText('copy the note', e));
    }
  }

  // The phone list screen's folder AI sheet (its ✦ in the header): only
  // while the list shows a real folder — not All, Recently Deleted, a Smart
  // Folder, a view or a tag, which have no folder to ask about.
  let listAiSheetOpen = false;
  $: listAiFolder =
    isRealFolderSelection($selectedFolder) && !$selectedSmartFolder && $selectedTags.size === 0
      ? $selectedFolder
      : null;
  // Leaving the list closes it, so it never comes back over a note or the
  // Folders screen on the way back.
  $: if ($activePane !== 'list') listAiSheetOpen = false;
  $: showTaskPane =
    $selectedSmartFolder?.kind === 'today' ||
    ($selectedSmartFolder?.kind === 'view' &&
      $openViewState?.show === 'tasks' &&
      !$openViewState?.errors?.length);

  // An account whose refresh token cannot be read ("no refresh token in
  // keychain for <id>"): keep it and its notes, and say how to reconnect.
  // It used to be removed, which wiped its unsent edits — see authLoss.ts.
  const handleAuthLoss = createAuthLossHandler({
    refreshAccounts,
    getAccounts: () => get(accounts),
    setError: (message) => error.set(message),
  });

  // Fetch the current account list from the backend (loaded from accounts.json).
  // Sets currentAccount to the first account if none is selected yet.
  async function refreshAccounts() {
    try {
      const list = await invoke<Account[]>('list_accounts');
      accounts.set(list);
      if (list.length > 0) {
        let cur: string | null = null;
        currentAccount.subscribe((v) => (cur = v))();
        if (!cur || !list.some((a) => a.id === cur)) {
          currentAccount.set(list[0].id);
        }
      } else {
        currentAccount.set(null);
      }
    } catch (e) {
      error.set(failureText('load your accounts', e));
    }
  }

  // Scoped per-folder refresh. Replaces only the notes in `folderPath` with
  // fresh server data; notes in OTHER folders are left untouched. Far
  // cheaper than the full Notes-tree sweep — and matches the user's intent
  // when they're focused on one folder. The 10-min poll catches anything
  // that drifted elsewhere.
  // A listing failure's message comes down once that account lists again —
  // but only while the bar still shows it (lib/listingErrors.ts), so a
  // "Signed out" or a dismissed message is never touched.
  const listingErrors = createListingErrors();
  // The account a listing message names: its place, and its address too
  // when another account shares the backend (two Gmail accounts).
  function listingPlace(accountId: string): string {
    const all = get(accounts);
    const a = all.find((x) => x.id === accountId);
    if (!a) return 'your account';
    const kind = a.backend_kind ?? 'gmail';
    const shared = all.filter((x) => (x.backend_kind ?? 'gmail') === kind).length > 1;
    return shared ? `${placeName(kind)} (${a.email})` : placeName(kind);
  }
  function settleListingErrors(outcomes: ListingOutcome[], opts?: { complete?: boolean }) {
    const next = listingErrors.settle(outcomes, get(error), opts);
    if (next !== LEAVE) error.set(next);
  }

  // `account` defaults to the current one; a share target can live in another.
  async function loadFolderNotes(folderPath: string, account?: string) {
    // Sidebar stores TWO UI-only sentinels in $selectedFolder — '__ALL__'
    // for the "All <account>" virtual row and '__TRASH__' for Recently
    // Deleted. Neither has a Gmail label or a folders-table row, so either
    // one reaching the backend is an error, not an empty result.
    //
    // This guard is not about what the CALLER selected. Every deferred
    // refresh path above reads `get(selectedFolder)` when its timer FIRES —
    // the folder settle, the focus settle, and cold-start Phase C — so the
    // path arriving here is whatever the user had selected a beat later.
    // Arming a settle on a real folder and then clicking Recently Deleted
    // within the window is what shipped "Folder not found: __TRASH__" to
    // the user (2026-09-20): all three sites listed '__ALL__' inline and
    // none listed '__TRASH__'. The sentinel set now has ONE owner —
    // `isRealFolderSelection` — rather than a copy per call site.
    if (!isRealFolderSelection(folderPath)) return;
    const accountId: string | null = account ?? get(currentAccount);
    if (!accountId) return;
    owedFolderReads.delete(owedKey({ accountId, folder: folderPath }));
    const inThis = (n: any) => n.label === folderPath && (n.account_id ?? accountId) === accountId;
    // No local $isSaving / inFlightRefresh guards here — scheduleRefresh
    // (the only caller path from settles/poll/manual) handles those before
    // we ever get invoked. Direct callers (initial auth load) run in a
    // known-quiet state where neither blocker applies.
    isLoading.set(true);
    try {
      // `null` means the path was not a fetchable folder after all. The
      // guard above already refused those, so this is the second layer, not
      // the first: it keeps the refusal attached to the IPC itself, where a
      // future caller cannot route around it.
      const fetched = await fetchFolderNotes(accountId, folderPath);
      if (fetched === null) return;
      const fetchedUuids = new Set(fetched.map((n: any) => n.uuid));
      const recents = get(recentlySavedUuids);
      const cutoff = Date.now() - 30_000;
      notes.update((ns) => {
        const out: any[] = [];
        // Keep notes from OTHER folders unchanged — and another account's
        // folder of the same name, which this read did not cover.
        for (const n of ns) {
          if (!inThis(n)) out.push(n);
        }
        // For THIS folder: protect tmp: blanks and notes saved within the
        // last 30s (Gmail may not have indexed them yet). Drop everything
        // else that isn't in the fetched list.
        const localInFolder = ns.filter(inThis);
        const survivors = localInFolder.filter(
          (n) =>
            n.uuid &&
            !fetchedUuids.has(n.uuid) &&
            (n.uuid.startsWith('tmp:') ||
              recentSaveTimestamp(recents, n.account_id, n.uuid) > cutoff),
        );
        return [...out, ...survivors, ...fetched];
      });
      reconcileSelection(get(notes));
      // This read is the folder's pull: saved views and tags re-read what it wrote (gotcha #6).
      void viewsOnListingRefreshed([accountId]);
      void loadTags([accountId]);
      lastRefreshAt = Date.now();
      // Mark this folder as hydrated so the Phase-C background sweep skips
      // it. The currently-selected folder is normally first to be marked.
      markFolderHydrated(accountId, folderPath);
      folderReadAt.set(folderReadKey({ accountId, folder: folderPath }), Date.now());
      settleListingErrors([{ accountId }]);
    } catch (e) {
      if (isAuthLostError(e) && accountId) {
        await handleAuthLoss(accountId);
      } else if (isFolderGone(e, folderPath)) {
        // Removed elsewhere and pruned here while it was selected. Left
        // alone, every settle re-asks for it, the ErrorBar names it, and the
        // header keeps showing a folder the sidebar no longer has. Back to
        // the root — the same landing an account removal uses — but only if
        // the user has not moved on while this fetch was out.
        console.log(`[jodd] loadFolderNotes: '${folderPath}' no longer exists — selecting Notes`);
        if (get(selectedFolder) === folderPath && get(currentAccount) === accountId) selectedFolder.set('Notes');
        settleListingErrors([{ accountId }]);
      } else {
        settleListingErrors([{ accountId, error: listingFailureText(listingPlace(accountId), e) }]);
      }
    } finally {
      isLoading.set(false);
    }
  }

  // Phase 2: cache-first read. Returns the local replica's snapshot of
  // every account's notes — fast, sync to the user, no network. Called
  // ONCE on cold start before the first network fetch lands.
  //
  // We don't reconcile here (no recently-saved protection, no merging) —
  // it's the simplest possible "show me what I last saw, instantly". The
  // subsequent loadNotes() does the proper merge with fresh server data.
  // Every fan-out in this file reads `activeAccounts`, never `accounts`. A
  // dismissed account must be inert, not merely hidden: for a Draining one a
  // `list_notes` pull runs prune_clean, folder reconciliation and
  // reconcile_one, which can mint fresh dirty conflict copies and so EXTEND
  // the very drain the user is waiting on; for an Inactive one `vertical_for`
  // refuses the command every time, and the rejection drops it from `fetched`
  // so the merge below would wipe its cached rows out of the store on every
  // poll. (`accounts` still holds both halves — see notes.ts.)
  async function loadCachedNotes() {
    const accountList = get(activeAccounts);
    if (accountList.length === 0) return;
    try {
      const results = await Promise.allSettled(
        accountList.map((a) => invoke<any[]>('list_cached_notes', { accountId: a.id })),
      );
      const cached: any[] = [];
      results.forEach((r, i) => {
        if (r.status === 'fulfilled') {
          cached.push(...r.value);
        } else {
          console.error(`list_cached_notes failed for ${accountList[i].id}:`, r.reason);
        }
      });
      if (cached.length > 0) {
        notes.set(cached);
        console.log(`[jodd] cache-first: painted ${cached.length} notes`);
      }
    } catch (e) {
      error.set(failureText('load the notes saved on this device', e));
    }
  }

  // Phase C: build the per-account stub index. Each call is paginated and
  // cheap (no body fetches), so even a 6k-note mailbox completes in
  // ~5-10s. Runs across all signed-in accounts in parallel — they have
  // separate Gmail quota buckets so there's no point serializing them.
  async function indexAllAccounts() {
    const accountList = get(activeAccounts);
    if (accountList.length === 0) return;
    const results = await Promise.allSettled(
      accountList.map((a) =>
        invoke<MessageIndex[]>('index_account', { accountId: a.id }).then(
          (idx) => [a.id, idx] as const,
        ),
      ),
    );
    const authLost: string[] = [];
    noteIndex.update((m) => {
      results.forEach((r, i) => {
        if (r.status === 'fulfilled') {
          const [id, idx] = r.value;
          m.set(id, idx);
          console.log(`[jodd] index: ${id} → ${idx.length} stubs`);
        } else {
          console.error('index_account failed:', r.reason);
          if (isAuthLostError(r.reason)) authLost.push(accountList[i].id);
        }
      });
      return m;
    });
    for (const id of authLost) await handleAuthLoss(id);
  }

  // What the first index pass found, per account, in the words of the
  // arrival line. Counted from the same index the sidebar counts from, so the
  // two numbers agree; an account whose index failed says nothing.
  function announceArrivalFromIndex() {
    const idx = get(noteIndex);
    announceArrival(
      get(activeAccounts)
        .filter((a) => idx.has(a.id))
        .map((a) => ({ kind: a.backend_kind ?? 'gmail', count: idx.get(a.id)!.length })),
    );
  }

  // Load Jodd-local tag map (uuid → tags) from SQLite into the store for the
  // given accounts (or every active account when omitted). Parallel across
  // accounts; failures log but never block cold start or sync.
  async function loadTags(accountIds?: string[]) {
    const ids = accountIds ?? get(activeAccounts).map((a) => a.id);
    if (ids.length === 0) return;
    await Promise.allSettled(
      ids.map(async (id) => {
        try {
          const rows = await invoke<{ uuid: string; tag: string }[]>('list_note_tags', {
            accountId: id,
          });
          setAccountNoteTags(id, rows);
        } catch (e) {
          console.warn(`list_note_tags failed for ${id}:`, e);
        }
      }),
    );
  }

  // Phase C background sweep: walk every folder in every account, hydrating
  // one folder per tick via the cache-aware list_notes_in_folder. After the
  // first pass each folder is in SQLite, so subsequent ticks return ~instantly
  // and reconcile_one / prune_clean keep state fresh.
  //
  // Priority is "focused folder first": we always pick a folder from the
  // current account, and within the account skip ones already hydrated this
  // session. Re-clicking a folder doesn't re-hydrate (cache covers it) — the
  // 10-min full poll handles real drift.
  const SWEEP_INTERVAL_MS = 2_500;
  let sweepTimer: ReturnType<typeof setInterval> | null = null;
  let sweepBusy = false;

  // Accounts whose tag map has been reloaded since their sweep last drained.
  //
  // Tags are DERIVED FROM NOTE BODIES, and the sweep is what fetches bodies —
  // so the tag table is still filling while this runs. Both cold-start
  // `loadTags()` calls happen before any body has landed, which on a fresh
  // install leaves the sidebar showing however many tags happened to exist at
  // that instant and never correcting: measured 23 against a true 28, with
  // SQLite holding all 28 the whole time.
  //
  // Existing installs hide this completely — their `note_tags` is already
  // populated from previous sessions, so the cold-start read is complete. It
  // only ever bites the first sign-in on a new device, which is why it
  // surfaced on Android rather than on desktop.
  //
  // Same shape as the AccountStatus bug in edge #10: each half was correct on
  // its own and the missing piece was a route back to the UI. Firing on the
  // has-candidates → none edge (rather than every tick) keeps it to one extra
  // local query per drain, and clearing the mark when candidates reappear
  // means a later poll that adds folders gets a fresh reload too.
  let tagsReloadedForAccount = new Set<string>();

  function startBackgroundSweep() {
    stopBackgroundSweep();
    sweepTimer = setInterval(sweepTick, SWEEP_INTERVAL_MS);
  }
  function stopBackgroundSweep() {
    if (sweepTimer !== null) {
      clearInterval(sweepTimer);
      sweepTimer = null;
    }
  }

  async function sweepTick() {
    if (sweepBusy) return;          // previous tick still hydrating
    if ($isSaving) return;          // save path owns the cache for a beat
    if (refreshQueue.running) return;    // full refresh has higher priority
    const acctId = get(currentAccount);
    if (!acctId) return;

    // Build the candidate set for THIS account: every folder appearing in
    // the index that hasn't been hydrated yet this session.
    const idx = $noteIndex.get(acctId) ?? [];
    if (idx.length === 0) return;
    const hyd = $hydratedFolders.get(acctId) ?? new Set<string>();
    const candidates = new Set<string>();
    for (const stub of idx) {
      if (!hyd.has(stub.label)) candidates.add(stub.label);
    }
    // Already prioritized: drop the currently-focused folder so we don't
    // re-fetch what loadFolderNotes just covered. (markFolderHydrated has
    // already added it to `hyd` by now anyway, but keep this defensive.)
    candidates.delete(get(selectedFolder));
    if (candidates.size === 0) {
      // Drain complete: every folder this account knows about now has its
      // bodies in SQLite, so `note_tags` is finally whole. Reload once.
      if (!tagsReloadedForAccount.has(acctId)) {
        tagsReloadedForAccount.add(acctId);
        void loadTags();
      }
      return;
    }
    // Candidates exist again (first pass, or a poll surfaced new folders), so
    // the next drain has something new to report.
    tagsReloadedForAccount.delete(acctId);

    const next = candidates.values().next().value as string;
    sweepBusy = true;
    try {
      console.log(`[jodd] sweep: hydrating ${acctId}:${next}`);
      await loadFolderNotes(next);
    } catch (e) {
      console.error('sweep tick failed', e);
    } finally {
      sweepBusy = false;
    }
  }

  // Both halves of spec §5 read local provenance: the chip's store and, when it
  // is open, the Unreviewed smart folder. Fire-and-forget — no list waits on it.
  function refreshUnreviewedLocal(accountIds: string[]) {
    void refreshUnreviewed(accountIds).catch((e) => console.error('refreshUnreviewed failed', e));
    const sf = get(selectedSmartFolder);
    if (sf?.kind === 'unreviewed') void loadSmartFolderNotes(sf.account, sf.kind);
  }

  async function loadNotes() {
    lastRefreshAt = Date.now();
    const accountList = get(activeAccounts);
    if (accountList.length === 0) {
      notes.set([]);
      reconcileSelection([]);
      return;
    }
    isLoading.set(true);
    // Provenance route back to the chip and the Unreviewed view (gotcha #6):
    // remote-changed -> requestRefresh -> loadNotes -> store -> chip. Before the
    // fan-out: the worker has already recorded its pull's `remote` events, so
    // local trust must not wait on this refresh's own list_notes. The call after
    // the merge stays — that pull may record more. requestRefresh drops nudges
    // inside its throttle window; the next focus/poll carries it.
    refreshUnreviewedLocal(accountList.map((a) => a.id));
    try {
      // Multi-account: fan out across every signed-in account in parallel.
      // Each note carries its account_id in the response; downstream filters
      // (NoteList, Sidebar) use it to scope display to the active account.
      // Parallel because they're independent Gmail accounts with separate
      // rate-limit buckets — sequential would multiply latency by N accounts.
      const results = await Promise.allSettled(
        accountList.map((a) => invoke<any[]>('list_notes', { accountId: a.id })),
      );
      results.forEach((r, i) => {
        if (r.status === 'rejected') console.error(`list_notes failed for ${accountList[i].id}:`, r.reason);
      });
      // Merge (lib/mergeListings.ts): protect locally-saved notes that haven't
      // propagated yet and client-side-only `tmp:` entries, and KEEP a failed
      // account's existing notes — an unreadable vault must not vanish from
      // the All view silently (gotcha #6). Auth loss is unchanged.
      const recents = get(recentlySavedUuids);
      const cutoff = Date.now() - 30_000;
      const { merged, authLost } = mergeAccountListings(
        accountList.map((a) => a.id),
        results,
        get(notes),
        isAuthLostError,
        (n: any) => recentSaveTimestamp(recents, n.account_id, n.uuid) > cutoff,
      );
      // Run auth-loss recovery in a microtask, AFTER notes.set(merged) below:
      // recovery re-reads the account list, which then shows the account's
      // signed-out row. Its notes stay (mergeAccountListings keeps them).
      queueMicrotask(async () => {
        for (const id of authLost) await handleAuthLoss(id);
      });
      // Same error store and ErrorBar as loadFolderNotes. Every active
      // account is listed here, so the settle is complete: a removed
      // account's stale failure is forgotten too. An auth-lost account
      // counts as settled — handleAuthLoss posts its own message.
      settleListingErrors(
        accountList.map((a, i): ListingOutcome => {
          const r = results[i];
          return r.status === 'rejected' && !isAuthLostError(r.reason)
            ? { accountId: a.id, error: listingFailureText(listingPlace(a.id), r.reason) }
            : { accountId: a.id };
        }),
        { complete: true },
      );
      notes.set(merged);
      reconcileSelection(merged);
      // Again after the merge: this pull may have recorded new `remote` events.
      refreshUnreviewedLocal(accountList.map((a) => a.id));
      // Saved views and tags read the SQLite this pull just wrote (gotcha #6).
      // This is the point the rows exist: `remote-changed` fires before an
      // iCloud pull and not at all for a Gmail/Microsoft/LocalFs/SSH listing.
      const accountIds = accountList.map((a) => a.id);
      void viewsOnListingRefreshed(accountIds);
      void loadTags(accountIds);
    } catch (e) {
      error.set(failureText('refresh your notes', e));
    } finally {
      isLoading.set(false);
    }
  }

  // Reconcile the editor's selection with the fetched list:
  //   - Brand-new note (`tmp:` uuid) → keep; it lives only in memory, and the
  //     list's copy of it is older than what the user typed. NOT "no `id`":
  //     an unpushed note in SQLite has none either (lib/selectionRefresh.ts).
  //   - Saved note no longer in fetched → deleted externally. Clear.
  //   - Saved note still in fetched AND its content changed → push the fresh
  //     version into selectedNote so NoteEditor's reactive picks it up.
  //     Without this, an Apple Notes edit updates the list preview but the
  //     editor pane keeps showing the stale content until the user clicks
  //     the note again. Unsaved typing is protected there, by the render
  //     decision, which holds the change back behind its banner.
  async function reconcileSelection(fetched: Note[]) {
    const cur = get(selectedNote);
    if (!cur || isInMemoryOnly(cur)) return;
    const updated = fetched.find((n) => sameNote(n, cur));
    if (!updated) {
      // A worker rekey may precede its event. Resolve against SQLite before
      // interpreting a missing old UUID as deletion. Unknown/failed reads
      // preserve the editor; only authoritative absence clears selection.
      const status = await refreshNotePersistence(cur);
      const current = get(selectedNote);
      if (status === null && sameNote(current, cur) && current?.local_version === cur.local_version && !get(isSaving)) selectedNote.set(null);
      return;
    }
    // The same route NoteEditor's review re-read takes (lib/selectionRefresh.ts),
    // so the two cannot drift: same gate, same identity check, and the
    // selection is set only if something it shows or saves against changed.
    refreshSelection(updated);
  }

  // Expose a hook other components (the refresh button in NoteList) can call.
  // Setting the store-side function pointer here keeps the side effects in App.svelte.
  // Manual refresh button skips the throttle (source='manual') but still
  // dedup's against an in-flight fetch — so spam-clicking doesn't multiply load.
  refreshNotes.set(() => requestRefresh('manual'));

  // ─── Pane widths + sidebar collapse ──────────────────────────────────────
  // Lifted up from the child components so a thin resizer between panes can
  // mutate them on drag. Clamped to a sensible range so a user can't make a
  // pane unusably narrow or push the editor off-screen.
  const SIDEBAR_MIN = 140;
  const SIDEBAR_MAX = 480;
  const NOTELIST_MIN = 180;
  const NOTELIST_MAX = 600;

  let sidebarWidth = 200;
  let noteListWidth = 240;
  let sidebarCollapsed = false;

  $: if ($selectedNote && !$selectedNote.uuid.startsWith('tmp:')) {
    recordRecentNote($selectedNote);
  }
  $: pruneRecentNotes(new Set($activeAccounts.map((a) => a.id)));

  // Global hotkeys (lib/appHotkeys.ts holds the table and what each must
  // not collide with):
  //   Cmd/Ctrl+K or P  — Command palette.
  //   Cmd/Ctrl+\       — toggle sidebar (desktop).
  //   Cmd/Ctrl+Shift+L — Make a note with AI.
  //   Cmd/Ctrl+Shift+J — Ask Jodd.
  //   Cmd/Ctrl+N       — new note in the current folder + account.
  // None of them fire on the sign-in screen or over an open modal. Cmd+N yields
  // to any editable surface that owns the focus — same guard NoteList's Cmd+A uses.
  // Modal own onkeydown handles Escape-to-close.
  $: desktopRightLayout = resolveDesktopRightPaneLayout({
    viewportWidth: $viewportWidth,
    leftWidth: (sidebarCollapsed ? 0 : sidebarWidth) + noteListWidth,
    desiredRightWidth: $rightPaneWidth,
  });

  function onGlobalKey(e: KeyboardEvent) {
    runAppHotkey(e, {
      signedIn: $isAuthenticated,
      editableFocused: isEditableFocused,
      palette: () => commandPaletteOpen.set(true),
      makeNote: () => { if ($workspaceModules.aiAgents) extractModalOpen.set(true); },
      ask: () => {
        if (!$workspaceModules.aiAgents) return;
        if ($workspaceModules.rightPane && !$isAndroid && $viewportWidth >= ANDROID_TABLET_WIDE_BREAKPOINT) {
          openRightPaneAsk();
        } else {
          askModalOpen.set(true);
        }
      },
      newNote: () => $newNoteFn(),
      toggleSidebar: () => { if (!$isAndroid) sidebarCollapsed = !sidebarCollapsed; },
      toggleRightPane: () => { if ($workspaceModules.rightPane && !$isAndroid) toggleRightPane(); },
    });
  }

  // Mirrors the check in NoteList.onKey — an INPUT/TEXTAREA, or the editor's
  // contenteditable (or anything inside it), currently has focus.
  function isEditableFocused(): boolean {
    const ae = document.activeElement;
    return !!(
      ae &&
      (ae.tagName === 'INPUT' ||
        ae.tagName === 'TEXTAREA' ||
        ae.getAttribute('contenteditable') === 'true' ||
        ae.closest('[contenteditable="true"]'))
    );
  }

  // Accepts MouseEvent (desktop) or TouchEvent (Android tablet) — the only
  // property read off the initiating event is clientX, and a Touch object
  // carries that too, so widening the signature is enough; no separate
  // touch-specific branch is needed beyond reading .touches[0] up front.
  function startResize(e: MouseEvent | TouchEvent, which: 'sidebar' | 'notelist' | 'right') {
    e.preventDefault();
    const startX = 'touches' in e ? e.touches[0].clientX : e.clientX;
    const startW = which === 'sidebar' ? sidebarWidth : which === 'notelist' ? noteListWidth : $rightPaneWidth;
    const min = which === 'sidebar' ? SIDEBAR_MIN : which === 'notelist' ? NOTELIST_MIN : 240;
    const max = which === 'sidebar' ? SIDEBAR_MAX : which === 'notelist' ? NOTELIST_MAX : 420;
    // Disable text selection + show resize cursor for the duration of the drag,
    // otherwise WKWebView highlights pane contents as the user moves the mouse.
    const prevUserSelect = document.body.style.userSelect;
    const prevCursor = document.body.style.cursor;
    document.body.style.userSelect = 'none';
    document.body.style.cursor = 'col-resize';
    const clamp = (clientX: number) => {
      const delta = which === 'right' ? startX - clientX : clientX - startX;
      const next = Math.max(min, Math.min(max, startW + delta));
      if (which === 'sidebar') sidebarWidth = next;
      else if (which === 'notelist') noteListWidth = next;
      else setRightPaneWidth(next);
    };
    const onMove = (ev: MouseEvent) => clamp(ev.clientX);
    const onTouchMove = (ev: TouchEvent) => clamp(ev.touches[0].clientX);
    const onUp = () => {
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
      window.removeEventListener('touchmove', onTouchMove);
      window.removeEventListener('touchend', onUp);
      window.removeEventListener('touchcancel', onUp);
      document.body.style.userSelect = prevUserSelect;
      document.body.style.cursor = prevCursor;
    };
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
    window.addEventListener('touchmove', onTouchMove, { passive: false });
    window.addEventListener('touchend', onUp);
    window.addEventListener('touchcancel', onUp);
  }
</script>

<svelte:window onkeydown={onGlobalKey} />

<ReindexRecoveryBanner />
<ErrorBar />
<UpdateBanner />
<Toast />
<TransferConfirm />
<Arrival />
<LessonExtractModal bind:open={$extractModalOpen} />
<StudioModal />
<SkillDialog />
<CaptureSheet />
<AskJoddModal bind:open={$askModalOpen} />
<AiConsentPrompt />
<!-- "Find related notes" review, from the note list's menu or the editor's
     ⋯ (stores/ui.ts linkSuggestions): app-level, as on a phone the list is
     not on screen while the editor is. -->
{#if $linkSuggestions}
  <LinkSuggestionsModal
    accountId={$linkSuggestions.accountId}
    proposedAppends={$linkSuggestions.appends}
    onClose={() => linkSuggestions.set(null)}
  />
{/if}
<!-- Organize (stores/ui.ts organizeAccount): app-level, as the portrait
     tablet drawer and the phone's AI sheet close on the tap that opens it. -->
<OrganizeHost />
<AiJobsHost />
<!-- Extra Gmail copies › Review (stores/ui.ts dupReviewAccount): app-level,
     as a rotation closes the portrait drawer under an open review. -->
<DupReviewHost />
<About />
<SignInBlocked />
<WhatsNew bind:open={$whatsNewOpen} versions={$whatsNewVersions} />
<Settings />
<!-- Add-account flows (Local Folder, SSH, the oauth-success post-add
     refresh) live here rather than in the Sidebar, which the phone layout
     unmounts. Signed-in only: AuthScreen mounts its own first-run copy (for
     "Start with a Local Folder / SSH server"), and first-run sign-in
     completes through the script's isAuthenticated transition
     (refreshAccounts). -->
{#if $isAuthenticated}
  <AccountAddHost />
  <CommandPalette
    onOpenNote={(accountId, uuid) => void selectNoteByUuid(accountId, uuid)}
    onToggleSidebar={() => { if (!$isAndroid) sidebarCollapsed = !sidebarCollapsed; }}
  />
  <TemplatePickerModal />
  <QuickCaptureModal />
{/if}

{#if !$isAuthenticated}
  <AuthScreen />
{:else if $isAndroid && $androidLayoutMode === 'phone'}
  <div class="app-layout phone-layout">
    {#if $activePane === 'folders'}
      <PaneHeader title="Folders" back={null}>
        {#snippet actions()}
          <button
            type="button"
            aria-label="Command palette"
            title="Command palette"
            onclick={() => commandPaletteOpen.set(true)}
          >
            <Icon name="search" size={20} />
          </button>
          <!-- '' is Settings' section list, the phone's root page (§4.3):
               the gear lands there, not on a section, so Back from it
               closes Settings in one press. -->
          <button
            type="button"
            class="pane-gear"
            aria-label="Settings"
            title={anyDuplicates ? 'Settings — extra Gmail copies to review' : 'Settings'}
            onclick={() => settingsRoute.set('')}
          >
            <Icon name="gear" size={20} />
            {#if anyDuplicates}<span class="pane-dot" aria-hidden="true"></span>{/if}
          </button>
        {/snippet}
      </PaneHeader>
      <Sidebar width={$viewportWidth} />
    {:else if $activePane === 'tags'}
      <PhoneTagsPane />
    {:else}
      <!-- The list stays mounted under an open note, hidden and frozen, so
           Back returns to the same rows, scroll and tag scope instead of
           rebuilding them (workspace review 2026-11-09). Desktop and tablet
           keep the list beside the editor all along. -->
      <div class="phone-pane" hidden={$activePane !== 'list'}>
        <PaneHeader title={$listTitle} subtitle={$listSubtitle} back={$backLabel}>
          {#snippet actions()}
            {#if $selectedFolder !== '__TRASH__'}
              <!-- The folder's AI actions (S23 FE, 2026-12-10): tapping a
                   folder lands on this screen, and they were only on the
                   Folders screen. FolderAiSheet. -->
              {#if $workspaceModules.aiAgents && $currentAccount && listAiFolder}
                <button
                  type="button"
                  aria-label="AI for this folder"
                  title="Ask Jodd about this folder, or generate with Studio"
                  onclick={() => (listAiSheetOpen = true)}
                ><Icon name="sparkle" size={20} /></button>
              {/if}
              <button type="button" aria-label="Search" title="Search" onclick={focusListSearch}>
                <Icon name="search" size={20} />
              </button>
              <!-- ⟳ lives here on the phone: NoteList's header row held only
                   this button (S23 FE, v0.35.1), so the row is gone there. -->
              <button
                type="button"
                aria-label="Refresh notes"
                title="Refresh"
                disabled={$isLoading}
                onclick={() => $refreshNotes()}
              ><span class="pane-refresh" class:spinning={$isLoading}><Icon name="refresh" size={20} /></span></button>
            {/if}
          {/snippet}
        </PaneHeader>
        {#if $selectedFolder === '__TRASH__'}
          <TrashList width={$viewportWidth} />
        {:else if showTaskPane}
          <TaskPane
            width={$viewportWidth}
            frozen={$activePane !== 'list'}
            onOpenNote={(accountId, uuid) => void selectNoteByUuid(accountId, uuid)}
            onCopyUnwritable={(accountId, uuid) => void copyUnwritableNote(accountId, uuid)}
          />
        {:else}
          <NoteList width={$viewportWidth} frozen={$activePane !== 'list'} />
          <!-- The list's bottom bar (§5.1): New note, on the right. NoteList's
               own + does not render on the phone. -->
          <PhoneBar label="List actions">
            <button
              type="button"
              aria-label="New note"
              title="New note"
              disabled={!$currentAccountCanWrite}
              onclick={() => $newNoteFn()}
            ><Icon name="note-plus" size={22} /></button>
          </PhoneBar>
        {/if}
      </div>
      <!-- Closes when the list does (Back, another pane): a sheet left open
           must not come back over a note or the Folders screen. -->
      {#if listAiSheetOpen && $activePane === 'list' && $workspaceModules.aiAgents && $currentAccount && listAiFolder}
        <FolderAiSheet
          accountId={$currentAccount}
          path={listAiFolder}
          onclose={() => (listAiSheetOpen = false)}
        />
      {/if}
      {#if $activePane === 'note'}
        <PaneHeader back={$backLabel}>
          {#snippet actions()}
            {#if $selectedFolder !== '__TRASH__'}
              <!-- No word while a push is refused: the editor's refused-push
                   notice is that state's one voice. Not a live region: the save
                   word is routine progress (editor/editorStatus.ts). -->
              {#if $editorSaveState && $editorSaveState.kind !== 'blocked'}
                <span
                  class="pane-save-state"
                  title={$editorSaveState.title}
                >{$editorSaveState.text}</span>
              {/if}
              <!-- "Edited on another device" is the editor's notice row, on
                   the phone too; the header no longer repeats it beside the
                   save word (final re-critique). -->
              <!-- Spec §5.6: the editor's own ⋯ menu, as a sheet — the open
                   NoteEditor publishes it (stores/noteActionsMenu.ts). -->
              <NoteActionsButton />
            {/if}
          {/snippet}
        </PaneHeader>
        {#if $selectedFolder === '__TRASH__'}
          <TrashPreview />
        {:else}
          <NoteEditor />
        {/if}
      {/if}
    {/if}
    {#if $workspaceModules.rightPane}
      <RightContextPane mode="phone" />
    {/if}
  </div>
{:else if $isAndroid && $androidLayoutMode !== 'phone'}
  <TabletChrome>
    {#if $selectedFolder === '__TRASH__'}
      <TrashList width={noteListWidth} />
    {:else if showTaskPane}
      <TaskPane
        width={noteListWidth}
        onOpenNote={(accountId, uuid) => void selectNoteByUuid(accountId, uuid)}
        onCopyUnwritable={(accountId, uuid) => void copyUnwritableNote(accountId, uuid)}
      />
    {:else}
      <NoteList width={noteListWidth} />
    {/if}
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div
      class="resizer"
      role="separator"
      aria-orientation="vertical"
      aria-label="Resize note list"
      onmousedown={(e) => startResize(e, 'notelist')}
      ontouchstart={(e) => startResize(e, 'notelist')}
    ></div>
    {#if $selectedFolder === '__TRASH__'}
      <TrashPreview />
    {:else}
      <NoteEditor />
    {/if}
  </TabletChrome>
{:else}
  <div class="app-layout">
    {#if !sidebarCollapsed}
      <Sidebar width={sidebarWidth} on:collapse={() => (sidebarCollapsed = true)} />
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div
        class="resizer"
        role="separator"
        aria-orientation="vertical"
        aria-label="Resize sidebar"
        onmousedown={(e) => startResize(e, 'sidebar')}
      ></div>
    {:else}
      <button
        class="expand-sidebar"
        onclick={() => (sidebarCollapsed = false)}
        title="Show sidebar"
        aria-label="Show sidebar"
      ><Icon name="chevron-right" size={14} /></button>
    {/if}
    {#if $selectedFolder === '__TRASH__'}
      <TrashList width={noteListWidth} />
    {:else if showTaskPane}
      <TaskPane
        width={noteListWidth}
        onOpenNote={(accountId, uuid) => void selectNoteByUuid(accountId, uuid)}
        onCopyUnwritable={(accountId, uuid) => void copyUnwritableNote(accountId, uuid)}
      />
    {:else}
      <NoteList width={noteListWidth} />
    {/if}
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div
      class="resizer"
      role="separator"
      aria-orientation="vertical"
      aria-label="Resize note list"
      onmousedown={(e) => startResize(e, 'notelist')}
    ></div>
    {#if $selectedFolder === '__TRASH__'}
      <TrashPreview />
    {:else}
      <NoteEditor />
    {/if}
    {#if $workspaceModules.rightPane && $rightPaneOpen && desktopRightLayout.mode === 'docked'}
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div
        class="resizer"
        role="separator"
        aria-orientation="vertical"
        aria-label="Resize context pane"
        onmousedown={(e) => startResize(e, 'right')}
      ></div>
    {/if}
    {#if $workspaceModules.rightPane}
      <RightContextPane mode={desktopRightLayout.mode} width={desktopRightLayout.width} />
    {/if}
  </div>
{/if}

<style>
  :global(*, *::before, *::after) {
    box-sizing: border-box;
    margin: 0;
    padding: 0;
  }

  /* The page behind the panes. The resizers between them are transparent 5px
     gaps, so this is the colour of every pane seam: with nothing set, they
     showed the webview's default white in dark mode and in every dark look. */
  :global(html) {
    background: var(--border-subtle);
  }

  :global(body) {
    font-family: var(--font-sans);
    overflow: hidden;
    /* Without this, every element that does not set its own `color` inherits
       the user agent's default BLACK. In light mode that looked correct by
       coincidence; in dark mode it made headings, button labels and typed
       input text render black on a dark surface. 73 rules set a background
       without setting a colour, so this is the root fix rather than 73
       patches. */
    color: var(--text);
  }

  /* Form controls do NOT inherit colour — the user agent gives button, input,
     select and textarea their own black regardless of what `body` says. They
     have to be told explicitly. Component rules that set their own colour
     (e.g. .btn-save using --text-inverse) are more specific and still win. */
  :global(button, input, select, textarea) {
    color: inherit;
    /* And the face: without this, buttons drew in the user agent's control
       font (Arial at 13.33px measured in the ⋯ menu), not IBM Plex Sans
       Thai, so Thai and Latin labels used a different face per OS. Sizes
       stay each component's own. */
    font-family: inherit;
  }

  /* The same bug one property over: a button that sets no `background` got
     the user agent's face, which does not follow --text. `color-scheme` in
     tokens.css stops it being light-on-light in Dark, but the dark face is a
     neutral #6b6b6b that is off-palette and held "Delete all receipts" at
     2.3:1. --surface-panel is the token every pair in tokens.test.ts already
     proves --text, --text-secondary and --text-muted against. Element
     specificity: any component rule, including `background: none`, wins. */
  :global(button) {
    background-color: var(--surface-panel);
  }

  /* A disabled button with no styling of its own (AiHostPanel's "Change
     server" / "Remove" while a test runs) drew the user agent's pale disabled
     face with the inherited --text on it, so its label vanished. A disabled
     look it can read: --text-disabled on the panel face. `button:where(
     :disabled)` is one element selector, the same weight as the reset above
     and later, so it beats `color: inherit` but any class rule (a primary
     button's --text-inverse on its accent fill) still wins. */
  :global(button:where(:disabled)) {
    color: var(--text-disabled);
  }

  /* Keyboard focus indicator. Nothing in the app defined one before, so a
     keyboard user had no idea where focus was. :focus-visible (not :focus)
     so a mouse click on a button doesn't leave a ring behind. Matters more
     here than on the web: in WKWebView on macOS, Full Keyboard Access is
     off by default, so this only shows up once the user turns it on — but
     when they do, it has to be there. Colour matches .prompt-input:focus
     in PromptDialogs.svelte; keep the two in sync. */
  /* No border-radius here: it re-shaped the focused element itself (a 6px
     or 10px control squared to 3px, off the radius scale, while focused).
     The outline follows the element's own corners. */
  :global(:focus-visible) {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }

  /* The note body is a full-pane contenteditable whose focus signal is the
     caret — NoteEditor already sets `outline: none` on it. That rule and the
     one above have equal specificity, so which wins would depend on the order
     Svelte emits the two component stylesheets. Pin it explicitly instead. */
  :global([contenteditable='true']:focus-visible) {
    outline: none;
  }

  /* "Learn more": the inline disclosure that holds an explanation's second
     sentence onward (spec §4.4). Not a tooltip -- touch has no hover -- and
     not a link, so it works offline. One style for every screen that uses it. */
  :global(details.learn-more) {
    margin: 0 0 var(--space-3);
    font-size: var(--size-sm);
    color: var(--text-muted);
    line-height: var(--leading);
  }
  :global(details.learn-more > summary) {
    display: inline-flex;
    align-items: center;
    min-height: var(--hit-target-desktop);
    color: var(--accent-action);
    font-weight: var(--weight-regular);
    cursor: pointer;
  }
  :global(.modal.touch details.learn-more > summary) {
    min-height: var(--touch-target);
  }
  :global(details.learn-more > :not(summary)) {
    margin: var(--space-1-5) 0 0;
  }
  :global(details.learn-more code) {
    font-family: var(--font-mono);
    font-size: var(--size-xs);
  }

  .app-layout {
    display: flex;
    height: 100dvh;
    overflow: hidden;
  }

  /* A wrapper for keeping the phone list mounted; its children lay out as
     the pane's own. */
  .phone-pane {
    display: contents;
  }
  .phone-pane[hidden] {
    display: none;
  }

  .phone-layout {
    flex-direction: column;
    /* A phone narrow enough to keep this layout in landscape has the
       navigation bar (and the cutout) at a side. PaneHeader and PhoneBar
       clear the top and bottom; the sides are cleared here, for every pane. */
    box-sizing: border-box;
    padding-left: env(safe-area-inset-left);
    padding-right: env(safe-area-inset-right);
  }

  /* Phone PaneHeader actions (the bar itself is PaneHeader.svelte's). */
  .pane-gear {
    position: relative;
  }
  .pane-refresh {
    display: inline-flex;
  }
  .pane-refresh.spinning {
    animation: pane-spin var(--dur-spin) linear infinite;
  }
  /* The OS "reduce motion" setting: no turning icon. The button is disabled
     while it loads, which carries the busy state (tokens.css, Reduced motion). */
  @media (prefers-reduced-motion: reduce) {
    .pane-refresh.spinning {
      animation: none;
    }
  }
  @keyframes pane-spin {
    to { transform: rotate(360deg); }
  }
  .pane-dot {
    position: absolute;
    top: var(--space-3);
    right: var(--space-3);
    width: var(--space-2);
    height: var(--space-2);
    border-radius: 50%;
    background: var(--danger);
  }
  .pane-save-state {
    font-size: var(--size-sm);
    color: var(--text-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    min-width: 0;
  }
  /* Thin draggable divider between panes. 5px wide so it's grabbable
     without being visually loud; col-resize cursor signals the affordance. */
  .resizer {
    flex: 0 0 5px;
    width: 5px;
    cursor: col-resize;
    background: transparent;
    border-left: 1px solid transparent;
    border-right: 1px solid transparent;
    transition: background var(--dur-fast) var(--ease-out);
  }
  .resizer:hover,
  .resizer:active {
    background: var(--accent-wash-strong);
  }

  /* Narrow strip shown when the sidebar is collapsed — one click to bring
     the sidebar back. Matches the sidebar's beige so it reads as the same
     surface, just minimized. */
  .expand-sidebar {
    flex: 0 0 18px;
    width: 18px;
    background: var(--surface-sidebar);
    border: none;
    border-right: 1px solid var(--border);
    cursor: pointer;
    color: var(--text-muted);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;
  }
  .expand-sidebar:hover {
    background: var(--surface-sidebar);
    color: var(--text);
  }
</style>
