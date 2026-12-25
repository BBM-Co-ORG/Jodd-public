<script lang="ts">
  import { failureText } from '../errorText';
  import { smartEmptyText } from '../viewName';
  import { openViewState, stateFor, viewsByAccount, dueText, dueState } from '../views/viewsStore';
  import { onMount, onDestroy, tick } from 'svelte';
  import { reasonForUser } from '../controllers/noteStatus';
  import { get } from 'svelte/store';
  import { pendingDeletedNoteKeys, noteMutationRevision, notes, selectedFolder, selectedNote, isLoading, refreshNotes, currentAccount, activeAccounts, selectedUuids, clearSelectedUuids, selectedTags, tagMatchMode, noteTagsByAccount, searchQuery, accountDisplay, selectedSmartFolder, smartFolderNotes, noteIndex, hydratedFolders, claimNewNoteFn, currentAccountCanWrite, navigateToFolder, tagScope, crossAccountTagNotes, viewSnapshot } from '../stores/notes';
  import { listedNotes, tagSetKey } from '../noteListing';
  import { listingLoaded } from '../controllers/selection';
  import type { Note } from '../types';
  import { navigateToPane } from '../stores/phoneNav';
  import { claimListNoteCount, claimShownNotes, claimListLoading, listTitleOf, accountNameWithBackend, namedSmart } from '../stores/listView';
  import { isAndroid } from '../stores/platform';
  import { androidLayoutMode } from '../stores/viewport';
  import { longpress } from '../longpress';
  // One cached title + preview per row object: every row re-renders on each
  // editor keystroke (listRowCost.test.ts).
  import { rowView } from '../noteRowView';
  import NoteContextMenu from './NoteContextMenu.svelte';
  import { noteKey, sameNote } from '../noteIdentity';
  import { invoke } from '@tauri-apps/api/core';
  import Icon from './Icon.svelte';
  import Popover from './Popover.svelte';
  import FolderAiMenu from './FolderAiMenu.svelte';
  import { isRealFolderSelection } from './askScope';
  import { workspaceModules } from '../stores/workspaceModules';
  // A title that is only, or starts with, an orphaned combining mark (e.g. a
  // lone Thai sara-uee, U+0E37) renders BLANK in Jodd on Windows while iCloud
  // shows a dotted circle plus the mark; this makes the hidden character
  // visible for display only (never stored). See src/lib/textDisplay.ts.
  import { syncBlocks, pinBlockReason, folderBlockReason, retryFolderBlock } from '../syncBlocks';
  import { error } from '../stores/notes';
  import { calendarPref, formatListDate } from '../format/dates';

  // Width is owned by App.svelte so the divider between this pane and the
  // sidebar can be dragged. Default matches the pre-resizer 240px look.
  export let width: number = 240;
  // The phone keeps this list mounted, hidden, while a note is open (App.svelte),
  // so Back returns to the same rows and scroll. Frozen meanwhile: the
  // listing is not re-derived on every edit of the open note, and the list
  // takes no keys. It catches up the moment it shows again.
  export let frozen: boolean = false;

  // Cross-note search query (shared store — Sidebar/Editor can clear it).
  // When non-empty, the filtered list switches from "notes in current folder"
  // to "notes matching query across all folders" — mirrors Apple Notes' search.

  // FTS-backed search — covers ALL notes via the SQLite index (Thai-aware,
  // trigram), at a user-chosen scope. Filled by a debounced backend call; a
  // sequence guard drops stale responses.
  type SearchScope = 'folder' | 'account' | 'all';
  let searchScope: SearchScope = 'account';
  let searchResults: Note[] = [];
  let searchTimer: ReturnType<typeof setTimeout> | undefined;
  let searchSeq = 0;
  let destroyed = false;
  type RequestState = 'idle' | 'loading' | 'ready' | 'error';
  let searchState: RequestState = 'idle';
  let tagState: RequestState = 'idle';
  $: hasSearch = !!$searchQuery.trim();
  $: hasFolderScope = !!$selectedFolder && $selectedFolder !== '__ALL__' && $selectedFolder !== '__TRASH__';
  $: scopeName = searchScope === 'all' ? 'all accounts'
    : searchScope === 'folder' && hasFolderScope ? 'this folder' : 'this account';
  $: requestState = hasSearch ? searchState
    : $selectedTags.size > 0 && $tagScope === 'all' ? tagState : 'idle';
  $: resultStatus = hasSearch
    ? searchState === 'loading' ? 'Searching…'
      : searchState === 'error' ? 'Could not search. Please retry.'
      : `${filteredNotes.length} results in ${scopeName}`
    : $selectedTags.size > 0
      ? tagState === 'loading' && $tagScope === 'all' ? 'Loading tagged notes…'
        : tagState === 'error' && $tagScope === 'all' ? 'Could not load tagged notes. Please retry.'
        : `${filteredNotes.length} tagged notes`
      : '';

  function retryQuery() {
    if (hasSearch) scheduleSearch($searchQuery, searchScope, $currentAccount, $selectedFolder);
    else fetchCrossAccountTags($selectedTags, $tagScope, $currentAccount);
  }

  onDestroy(() => {
    destroyed = true;
    ++searchSeq;
    ++tagSeq;
    clearTimeout(searchTimer);
  });
  $: { void $noteMutationRevision; scheduleSearch($searchQuery, searchScope, $currentAccount, $selectedFolder); }

  function scheduleSearch(raw: string, scope: SearchScope, account: string | null, folder: string) {
    clearTimeout(searchTimer);
    // Invalidate before the debounce, including clear and missing-account paths.
    const seq = ++searchSeq;
    searchResults = [];
    searchState = 'idle';
    const query = raw.trim();
    if (!query) return;
    // Resolve scope → optional account/label filters (null = don't filter).
    let accountId: string | null = null;
    let label: string | null = null;
    if (scope === 'folder') {
      accountId = account;
      label = folder && folder !== '__ALL__' && folder !== '__TRASH__' ? folder : null;
    } else if (scope === 'account') {
      accountId = account;
    } // 'all' → both null = every account
    if (scope !== 'all' && !account) return;
    searchState = 'loading';
    const isCurrent = () => !destroyed && seq === searchSeq
      && get(searchQuery) === raw && searchScope === scope
      && get(currentAccount) === account && get(selectedFolder) === folder;
    searchTimer = setTimeout(async () => {
      if (!isCurrent()) return;
      try {
        const res = await invoke<Note[]>('search_notes', { accountId, label, query });
        if (!isCurrent()) return;
        searchResults = res;
        searchState = 'ready';
      } catch (e) {
        if (isCurrent()) searchState = 'error';
      }
    }, 150);
  }

  // Context menu state. menuNote === null means hidden.
  // menuSelection is the multi-note batch to operate on; populated when the
  // user right-clicks a note that's part of the current multi-select. When
  // length <= 1, the menu falls back to single-note mode.
  let menuNote: Note | null = null;
  let menuSelection: Note[] = [];
  let menuX = 0;
  let menuY = 0;

  function openContextMenu(e: MouseEvent, note: Note) {
    e.preventDefault(); // suppress the OS default menu
    e.stopPropagation();
    menuX = e.clientX;
    menuY = e.clientY;
    menuNote = note;
    // If the right-clicked note is part of the active multi-select, the
    // menu operates on the whole batch. Otherwise treat this as a single-
    // note action (and don't disturb the existing selection — the user
    // may have selected a batch and is just inspecting a different note).
    const sel = $selectedUuids;
    if (sel.size > 1 && sel.has(noteKey(note))) {
      menuSelection = filteredNotes.filter((n) => sel.has(noteKey(n)));
    } else {
      menuSelection = [];
    }
  }

  function closeContextMenu() {
    menuNote = null;
    menuSelection = [];
  }

  // Last single-clicked (non-modifier) uuid. Used as the anchor for shift-
  // click range selection. Reset whenever the user does a plain click.
  let selectionAnchor: string | null = null;

  async function refresh() {
    await $refreshNotes();
  }

  // Display only the last path segment in the header so deep folders don't
  // push the action buttons out of the column. Full path stays on
  // $selectedFolder for filtering and "new note" label assignment.
  $: currentAccountDisplay = accountDisplay($activeAccounts.find((a) => a.id === $currentAccount), $currentAccount ?? '');
  // The view, named as the tablet top bar and the phone PaneHeader name it
  // (listTitleOf): a tag filter is `#tag`, not the folder underneath it
  // (Galaxy Tab S7, 2026-10-21: the bar read "#ai-agents", this read
  // "_test_"). A search is left out — the header shows its own state then.
  $: headerName = listTitleOf({
    smart: namedSmart($selectedSmartFolder, $viewsByAccount),
    folder: $selectedFolder,
    tags: $selectedTags,
    search: '',
    accountDisplay: currentAccountDisplay,
  });
  // The hover text: a folder's full path; any other view, its name.
  $: headerHover = $selectedSmartFolder || $selectedTags.size > 0 ? headerName : $selectedFolder;
  // On the phone the pane's PaneHeader (App.svelte) carries the title and the
  // count, so this list's own <h2> stays hidden there (spec 2026-10-20 §5.1).
  // Gate order: $isAndroid, then the layout.
  $: phoneHeader = $isAndroid && $androidLayoutMode === 'phone';
  // On a tablet the top bar above (TabletChrome) names the view, so this
  // header keeps only ⟳ and + — "☰ Notes" over "Notes ⟳ ＋" said it twice
  // (Galaxy Tab S7, 2026-10-21). A search's state has no other place.
  $: tabletHeader = $isAndroid && ($androidLayoutMode === 'tablet' || $androidLayoutMode === 'tabletWide');

  // Phone: the list remounts on every return from a note, and the open
  // note's row was left under the search / refresh area with its title hidden
  // (live pass 2026-10-21). Once the list is laid out, show that row whole
  // inside the list's own scroller — the <ul>, which starts below the search
  // bar.
  // Scrolls only the <ul> (scrollIntoView would move the page too), and only
  // when the row is not already fully in view.
  // Runs when the <ul> mounts and when a frozen (hidden) list shows again:
  // the open note may have changed meanwhile, through a link in the note.
  let listEl: HTMLElement | undefined;
  $: if (!frozen && listEl) revealActiveRow(listEl);
  function revealActiveRow(list: HTMLElement) {
    const show = () => {
      if (!phoneHeader || !list.isConnected) return;
      const row = list.querySelector<HTMLElement>('.note-item.active');
      if (!row) return;
      const box = list.getBoundingClientRect();
      const r = row.getBoundingClientRect();
      if (r.top < box.top) list.scrollTop -= box.top - r.top;
      else if (r.bottom > box.bottom) list.scrollTop += Math.min(r.bottom - box.bottom, r.top - box.top);
    };
    const frame = typeof requestAnimationFrame === 'function' ? requestAnimationFrame : (f: () => void) => setTimeout(f, 0);
    void tick().then(() => frame(show));
  }
  // A view that is not a folder: + and ⌘N file the note in the Notes root and
  // open it there (see newNote).
  $: inFilteredView = $selectedSmartFolder !== null || $selectedTags.size > 0;
  // The open folder's push was refused permanently (gotcha #14). Text, not
  // only the sidebar badge's tooltip: Android has no hover.
  $: folderBlock = $selectedSmartFolder ? null : folderBlockReason($syncBlocks, $currentAccount, $selectedFolder);
  function retryFolder() {
    const accountId = $currentAccount;
    const path = $selectedFolder;
    if (!accountId || !path) return;
    retryFolderBlock(accountId, path).catch((e) => error.set(failureText('retry syncing the folder', e)));
  }

  // True when the current folder shows an empty list ONLY because its notes
  // haven't been hydrated into the local cache yet — as opposed to being
  // genuinely empty. The server index ($noteIndex, id + label, no bodies)
  // lands on cold start before the per-folder cache, so it can know a folder
  // has notes the painted list doesn't yet.
  //   - Only meaningful in the plain single-folder view; search / tags / smart
  //     folders / __ALL__ + __TRASH__ don't map to one label.
  //   - Gated on $hydratedFolders: once loadFolderNotes has reconciled this
  //     folder against Gmail this session, the cache is authoritative, so an
  //     empty list means empty — even if the (never-updated-on-delete) index
  //     still counts a just-deleted note. Prevents a stuck "Loading…" after
  //     deleting a folder's last note.
  $: folderLoading = (() => {
    if ($searchQuery.trim() || $selectedTags.size > 0 || $selectedSmartFolder) return false;
    if (!$selectedFolder || $selectedFolder === '__ALL__' || $selectedFolder === '__TRASH__') return false;
    const acct = $currentAccount ?? '';
    if (($hydratedFolders.get(acct) ?? new Set<string>()).has($selectedFolder)) return false;
    const idx = $noteIndex.get(acct) ?? [];
    return idx.some((s) => s.label === $selectedFolder);
  })();

  // Cmd+A in the list pane selects all notes in the current filtered view
  // (but yields to the editor's native Cmd+A when the editor is focused).
  // Arrows are the rows' own (onRowKey): caught here at window level they
  // swapped the open note when pressed on a sidebar row or a select, and the
  // selection moved while focus stayed behind (workspace review 2026-11-09).
  function onKey(e: KeyboardEvent) {
    const cmd = e.metaKey || e.ctrlKey;
    if (cmd && e.key.toLowerCase() === 'a') {
      const ae = document.activeElement;
      // Only intercept when no editable surface owns the focus.
      if (ae && (ae.tagName === 'INPUT' || ae.tagName === 'TEXTAREA' || ae.getAttribute('contenteditable') === 'true')) {
        return;
      }
      e.preventDefault();
      const all = new Set(filteredNotes.map(noteKey));
      selectedUuids.set(all);
    }
  }

  // The list's one Tab stop: the open note's row, else the first row.
  $: tabStop = Math.max(0, filteredNotes.findIndex((n) => sameNote(n, $selectedNote)));

  // A row's keys: Enter/Space open it; ↑ ↓ Home End open the neighbouring
  // note and take focus with it; Shift+F10 / ContextMenu open its menu.
  function onRowKey(e: KeyboardEvent, note: Note, i: number) {
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      selectNote(note);
      return;
    }
    const row = e.currentTarget as HTMLElement;
    if (e.key === 'ContextMenu' || (e.key === 'F10' && e.shiftKey)) {
      const r = row.getBoundingClientRect();
      openContextMenu(new MouseEvent('contextmenu', { cancelable: true, clientX: r.left + 24, clientY: r.bottom }), note);
      e.preventDefault();
      return;
    }
    const last = filteredNotes.length - 1;
    const next =
      e.key === 'ArrowDown' ? Math.min(i + 1, last)
      : e.key === 'ArrowUp' ? Math.max(i - 1, 0)
      : e.key === 'Home' ? 0
      : e.key === 'End' ? last
      : -1;
    if (next < 0) return;
    e.preventDefault();
    if (next === i) return;
    clearSelectedUuids();
    selectedNote.set(filteredNotes[next]);
    selectionAnchor = noteKey(filteredNotes[next]);
    // Section headers (Pinned / Notes) hold no .note-btn, so the n-th button
    // is the n-th note.
    const target = row.closest('ul')?.querySelectorAll<HTMLElement>('.note-btn')[next];
    target?.focus();
    target?.scrollIntoView?.({ block: 'nearest' });
  }

  const onWindowKey = (e: KeyboardEvent) => { if (!frozen) onKey(e); };
  onMount(() => window.addEventListener('keydown', onWindowKey));
  onDestroy(() => window.removeEventListener('keydown', onWindowKey));

  // Search-aware filter:
  //  - When query is empty → notes in current folder only.
  //  - When query has text → notes whose title OR plain-text body contains
  //    the query, across ALL folders. Case-insensitive.
  // Filter scope:
  //   selectedFolder === '__ALL__' → every note in currentAccount
  //   no search → notes in (currentAccount, selectedFolder)
  //   with search → notes in currentAccount across all its folders
  // The '__ALL__' sentinel is the convention for Sidebar's "All <account>"
  // virtual folder (matches Apple Notes' per-account aggregate view).
  // Tag-filter scope (parallel to searchScope): 'account' = current account
  // (in-memory $notes), 'all' = every account, fetched from the backend.
  let tagSeq = 0;
  // The cross-account read does not depend on the current account: opening
  // one of its notes makes that note's account current (selection.ts,
  // followNoteContext), and that must not refetch — and blank — the list.
  $: crossTagAccount = $tagScope === 'all' ? null : $currentAccount;
  $: { void $noteMutationRevision; fetchCrossAccountTags($selectedTags, $tagScope, crossTagAccount); }
  async function fetchCrossAccountTags(tags: Set<string>, scope: 'account' | 'all', account: string | null) {
    const seq = ++tagSeq;
    crossAccountTagNotes.set({ key: '', notes: [] });
    tagState = 'idle';
    if (scope !== 'all' || tags.size === 0) return;
    const requestedTags = [...tags];
    // The view this load answers, for a pick waiting on it (selection.ts).
    const view = viewSnapshot();
    const isCurrent = () => !destroyed && seq === tagSeq && scope === get(tagScope)
      && (scope === 'all' || get(currentAccount) === account)
      && requestedTags.length === get(selectedTags).size
      && requestedTags.every((tag) => get(selectedTags).has(tag));
    tagState = 'loading';
    try {
      const result = await invoke<Note[]>('list_cached_notes_with_tags', {
        accountId: null, // null → every account; preserve backend union semantics
        tags: requestedTags,
      });
      if (!isCurrent()) return;
      crossAccountTagNotes.set({ key: tagSetKey(requestedTags), notes: result });
      tagState = 'ready';
    } catch (e) {
      if (isCurrent()) tagState = 'error';
    } finally {
      if (isCurrent()) listingLoaded('crossTags', view);
    }
  }

  // Apple splits the list into a "Pinned" group and everything else, with a
  // heading over each. filteredNotes is already sorted pinned-first, so the
  // boundary is just the count — no second pass, and no risk of the headings
  // disagreeing with the order.
  //
  // Suppressed when nothing is pinned (Apple shows no headings then either)
  // and while searching, where the result set is the point and a "Pinned"
  // heading over part of it reads as a filter the user did not ask for.
  $: pinnedCount = filteredNotes.filter((n) => n.pinned).length;
  // Not in a saved view either: it keeps its query's order (noteListing.ts),
  // so pinned notes are not gathered at the top for a heading to sit over.
  $: showPinSections = pinnedCount > 0 && !$searchQuery.trim() && !isSavedView;

  // A saved view (spec 2026-11-19 §8.5): its errors replace the list, its
  // notices sit above it, and a tasks view's rows carry their count and
  // earliest due (§6.5). `viewState` is null until this view's run lands.
  $: isSavedView = $selectedSmartFolder?.kind === 'view';
  $: viewState = stateFor($openViewState, $selectedSmartFolder);
  $: viewPending = isSavedView && !viewState && !hasSearch;
  $: viewErrors = !hasSearch ? viewState?.errors ?? null : null;
  $: viewNotices = !hasSearch && viewState && !viewState.errors
    ? [
        ...viewState.notices,
        ...(viewState.truncated
          ? [`Showing first ${viewState.rowCount ?? filteredNotes.length}+ ${viewState.show}.`]
          : []),
      ]
    : [];
  $: taskMeta = !hasSearch && viewState?.show === 'tasks' ? viewState.meta : null;
  const plainTasks = (n: number) => `${n} ${n === 1 ? 'task' : 'tasks'}`;

  // The listing itself is lib/noteListing.ts, shared with the selection rules
  // (controllers/selection.ts) so "the first note in list order" is this
  // list's first row, never a re-sort that could disagree with it.
  let filteredNotes: Note[] = [];
  $: if (!frozen) filteredNotes = listedNotes({
    query: $searchQuery,
    searchResults,
    smartFolder: $selectedSmartFolder,
    smartFolderNotes: $smartFolderNotes,
    selectedTags: $selectedTags,
    tagMatchMode: $tagMatchMode,
    noteTags: $noteTagsByAccount,
    tagScope: $tagScope,
    crossAccountTagNotes: $crossAccountTagNotes,
    notes: $notes,
    currentAccount: $currentAccount,
    selectedFolder: $selectedFolder,
    pendingDeleted: $pendingDeletedNoteKeys,
  });
  // The phone list header's "N notes" (stores/listView.ts). Cleared on
  // destroy so a header never shows a count for a list that is gone — and
  // while frozen: a frozen list stops following the notes, so its length is
  // stale. The editor's empty state read a stale 0 as an empty folder and
  // said "No notes in _test_" over 15 notes (S23 FE, 0.53.0, 2026-11-22).
  const noteCount = claimListNoteCount();
  $: noteCount.set(frozen ? null : filteredNotes.length);
  onDestroy(() => noteCount.release());
  // The rows on screen, for the selection rules that act on the list as shown
  // (the neighbour opened after a delete, selection.ts), and whether the list
  // is still loading, for the editor's empty state (spec §5.5).
  const shownNotes = claimShownNotes();
  $: shownNotes.set(filteredNotes);
  onDestroy(() => shownNotes.release());
  const listLoading = claimListLoading();
  $: listLoading.set(requestState === 'loading' || folderLoading || viewPending || ($isLoading && $notes.length === 0));
  onDestroy(() => listLoading.release());
  // The tag scope and its results were this component's locals: reset them
  // with it, so a remount starts from "This account" as before.
  onDestroy(() => {
    tagScope.set('account');
    crossAccountTagNotes.set({ key: '', notes: [] });
  });

  // Three click modes:
  //   - plain click      → single select (clears multi), sets editor focus
  //   - cmd/ctrl+click   → toggle this note in the multi-select set
  //   - shift+click      → range select from anchor to this note in
  //                        filteredNotes order; if no anchor, falls back
  //                        to single
  // The "primary" $selectedNote (what the editor shows) is the most
  // recently clicked note regardless of mode, so cmd-clicking adds to the
  // batch AND shifts the editor to that note. Matches Apple Notes' feel.
  // When the user picks a note from a search-result list, light up its
  // containing folder in the sidebar so they can see where the note lives.
  // Keep search active — clearing it would collapse the result list and
  // throw away the context they navigated through. Skipped outside search
  // to honour the virtual "All <account>" view (user intentionally chose
  // the aggregate; per-note folder switching would feel jumpy).
  function followNoteContext(note: Note) {
    if (note.account_id && note.account_id !== $currentAccount) {
      currentAccount.set(note.account_id);
    }
    if ($searchQuery && note.label && $selectedFolder !== note.label) {
      selectedFolder.set(note.label);
    }
  }

  function onNoteClick(e: MouseEvent, note: Note) {
    const cmd = e.metaKey || e.ctrlKey;
    const shift = e.shiftKey;

    if (cmd) {
      selectedUuids.update((s) => {
        const next = new Set(s);
        if (next.has(noteKey(note))) next.delete(noteKey(note));
        else next.add(noteKey(note));
        return next;
      });
      selectedNote.set(note);
      selectionAnchor = noteKey(note);
      return;
    }

    if (shift && selectionAnchor) {
      const list = filteredNotes;
      const a = list.findIndex((n) => noteKey(n) === selectionAnchor);
      const b = list.findIndex((n) => sameNote(n, note));
      if (a >= 0 && b >= 0) {
        const [lo, hi] = a <= b ? [a, b] : [b, a];
        const range = new Set<string>();
        for (let i = lo; i <= hi; i++) range.add(noteKey(list[i]));
        selectedUuids.set(range);
        selectedNote.set(note);
        return;
      }
    }

    // Plain click: clear multi, single-select.
    clearSelectedUuids();
    selectedNote.set(note);
    selectionAnchor = noteKey(note);
    followNoteContext(note);
    // App.svelte opens the note pane when the selection CHANGES; a tap on the
    // note that is already selected (the one Extract or ingest just created)
    // changes nothing, so open it here. A no-op off the phone layout and when
    // the note pane is already showing.
    navigateToPane('note');
  }

  // A tap on a row's checkbox (multi-select, DESIGN.md The Lamp Marks Here
  // Rule): adds or removes that note and opens nothing, so it works the same
  // on a touch screen as ⌘-click does with a mouse.
  function toggleChecked(e: MouseEvent, note: Note) {
    e.preventDefault();
    e.stopPropagation();
    const k = noteKey(note);
    selectedUuids.update((s) => {
      const next = new Set(s);
      if (next.has(k)) next.delete(k);
      else next.add(k);
      return next;
    });
    selectionAnchor = k;
  }

  // Legacy helper for keyboard activation paths.
  function selectNote(note: Note) {
    clearSelectedUuids();
    followNoteContext(note);
    selectedNote.set(note);
    selectionAnchor = noteKey(note);
  }

  // Clear multi-select whenever the folder or account scope changes — keeps
  // selections from leaking across views in a way users can't see.
  $: if ($selectedFolder || $currentAccount) {
    clearSelectedUuids();
    selectionAnchor = null;
  }

  // (Cmd+A is wired in the main `onKey` listener below.)

  // Depending on $calendarPref re-creates the formatter when the setting changes.
  $: fmtListDate = (void $calendarPref, (s: string) => formatListDate(s));

  function newNote() {
    // Same gate the button/prompt below hide behind, checked again here so
    // App.svelte's ⌘N — which calls this function directly via `newNoteFn`,
    // bypassing whatever's rendered — can't create a note the backend will
    // then refuse. `refuse_if_read_only` (lib.rs) refuses the eventual push
    // regardless, but that leaves a `tmp:` row stuck in the list forever,
    // since nothing ever calls mark_pushed for it — a ghost note that looks
    // like data loss. See `canWriteAccount` for the optimistic default.
    if (!get(currentAccountCanWrite)) return;
    const tmpUuid = 'tmp:' + Math.random().toString(36).slice(2, 10);
    // When the user is viewing the virtual "All <account>" folder, default
    // the new note to the account's "Notes" root — '__ALL__' is not a real
    // Gmail label and would either silently fall back or fail on save.
    // A Smart Folder or tag filter goes to the root too, and opens it: the
    // folder underneath either view is whatever was open before (possibly in
    // another account), so a note filed there is one the user never sees.
    const label = inFilteredView || $selectedFolder === '__ALL__' ? 'Notes' : $selectedFolder;
    if (inFilteredView) navigateToFolder(label);
    const blank: Note = {
      id: '', uuid: tmpUuid,
      title: 'New Note',
      body_html: '<html><head></head><body></body></html>',
      date: new Date().toISOString(),
      label,
      x_mail_created_date: null,
      account_id: $currentAccount,
    };
    // Prepend so it shows at the top of the list immediately.
    notes.update((ns) => [blank, ...ns]);
    selectedNote.set(blank);
  }

  // Publish newNote() so App.svelte's global ⌘N can reach it — same
  // function-pointer idiom as $refreshNotes, pointing the other way. Released
  // on destroy so a stale pointer into an unmounted NoteList can't be invoked
  // (and so a list destroyed after its replacement leaves that one's pointer).
  // The folder's AI actions (2026-12-10): a ✦ in the header opens
  // FolderAiMenu for the folder the list shows — only a real folder, not
  // All, Recently Deleted, a Smart Folder, a view or a tag. The phone's list
  // header is App.svelte's PaneHeader, with FolderAiSheet; this is desktop
  // and tablet. Off with the AI module, as the sidebar's ✦ AI.
  $: listAiFolder =
    isRealFolderSelection($selectedFolder) && !$selectedSmartFolder && $selectedTags.size === 0
      ? $selectedFolder
      : null;
  let folderAiAnchor: HTMLButtonElement | undefined;
  let folderAiOpen = false;
  // A folder change under an open popover closes it: its rows would act on
  // the new folder, not the one it was opened for.
  $: listAiFolder, (folderAiOpen = false);
  // Opening moves focus to the first row (as the sidebar's AI menu).
  async function toggleFolderAi() {
    folderAiOpen = !folderAiOpen;
    if (!folderAiOpen) return;
    await tick();
    document.querySelector<HTMLButtonElement>('.folder-ai-menu button:not(:disabled)')?.focus();
  }
  // Close, hand focus back to ✦ (the dialog returns it there when it
  // closes), then open the chosen dialog.
  function runFromFolderAi(action: () => void) {
    folderAiOpen = false;
    folderAiAnchor?.focus();
    action();
  }

  const newNotePub = claimNewNoteFn();
  newNotePub.set(newNote);
  onDestroy(() => newNotePub.release());
</script>

<div class="note-list" class:phone={phoneHeader} style="width: {width}px; min-width: {width}px;">
  <div class="search-bar">
    <svg class="search-icon" width="12" height="12" viewBox="0 0 16 16" fill="none">
      <circle cx="7" cy="7" r="5" stroke="currentColor" stroke-width="1.5"/>
      <path d="M11 11l3 3" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>
    </svg>
    <input
      class="search-input"
      type="search"
      bind:value={$searchQuery}
      placeholder={`Search ${scopeName}...`}
      aria-label={`Search ${scopeName}`}
    />
    {#if $searchQuery}
      <button class="clear-btn" onclick={() => ($searchQuery = '')} aria-label="Clear search"><Icon name="close" size={12} /></button>
    {/if}
  </div>
  {#if hasSearch}
    <div class="search-scope">
      <span class="scope-label">Search in:</span>
      <select class="scope-select" aria-label="Search scope" bind:value={searchScope}>
        <option value="folder">{hasFolderScope ? 'This folder' : 'This account (all folders)'}</option>
        <option value="account">This account</option>
        <option value="all">All accounts</option>
      </select>
    </div>
  {:else if $selectedTags.size > 0}
    <div class="search-scope">
      <span class="scope-label"><Icon name="tag" size={12} /> {[...$selectedTags].map((t) => '#' + t).join(' ')} — search in:</span>
      <select class="scope-select" aria-label="Tag scope" bind:value={$tagScope}>
        <option value="account">This account</option>
        <option value="all">All accounts</option>
      </select>
    </div>
  {/if}
  <!-- Not on the phone: there the title is the PaneHeader's and ⟳ sits in
       it beside Search (App.svelte); a row holding only ⟳ wasted a line
       under the search field (S23 FE, v0.35.1). -->
  {#if !phoneHeader}
  <div class="list-header">
    {#if hasSearch}
      <h2>{searchState === 'loading' ? 'Searching…' : searchState === 'error' ? 'Search unavailable' : `Results: ${filteredNotes.length}`}</h2>
    {:else if !tabletHeader}
      <h2 title={headerHover}>{headerName}</h2>
    {/if}
    <div class="header-actions">
      {#if $selectedUuids.size > 0}
        <span class="selection-count" aria-live="polite">{$selectedUuids.size} selected</span>
      {/if}
      {#if $workspaceModules.aiAgents && $currentAccount && listAiFolder}
        <button
          bind:this={folderAiAnchor}
          class="icon-btn"
          onclick={toggleFolderAi}
          title="Ask Jodd about this folder, Studio and more"
          aria-label="AI for this folder"
          aria-haspopup="menu"
          aria-expanded={folderAiOpen}
        ><Icon name="sparkle" size={14} /></button>
      {/if}
      <button
        class="icon-btn"
        onclick={refresh}
        disabled={$isLoading}
        title="Refresh"
        aria-label="Refresh notes"
      >
        <svg width="14" height="14" viewBox="0 0 16 16" fill="none" class:spinning={$isLoading}>
          <path d="M13.5 8a5.5 5.5 0 1 1-1.61-3.89L13.5 5.5M13.5 2v3.5H10" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>
        </svg>
      </button>
      <!-- On the phone, New note is the list's bottom bar (App.svelte, §5.1). -->
      {#if $currentAccountCanWrite}
      <button class="icon-btn new-note" onclick={newNote} title={inFilteredView ? 'New note in Notes' : 'New Note'} aria-label="New note">
        <svg width="16" height="16" viewBox="0 0 16 16" fill="none">
          <path d="M8 3v10M3 8h10" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>
        </svg>
      </button>
      {/if}
    </div>
  </div>
  {/if}
  {#if folderAiAnchor && folderAiOpen && $currentAccount && listAiFolder}
    <Popover anchor={folderAiAnchor} bind:open={folderAiOpen} onclose={() => (folderAiOpen = false)} label="AI for this folder">
      <div class="folder-ai-menu" role="menu" aria-label="AI for this folder">
        <FolderAiMenu accountId={$currentAccount} path={listAiFolder} run={runFromFolderAi} />
      </div>
    </Popover>
  {/if}
  {#if viewNotices.length > 0}
    <ul class="view-notices" role="status">
      {#each viewNotices as notice}<li>{notice}</li>{/each}
    </ul>
  {/if}
  {#if folderBlock}
    <div class="folder-blocked-banner" role="status">
      <span>This folder hasn't synced — {folderBlock}</span>
      <button type="button" onclick={retryFolder}>Try again</button>
    </div>
  {/if}

  <!-- Only show the full-pane spinner on first load (no notes in store yet).
       Background refreshes (focus/poll/activity) keep the current list visible
       — the ⟳ button's spinning icon already signals "refresh in progress". -->
  <div class="query-status" role="status" aria-live="polite" aria-atomic="true">{resultStatus}</div>
  {#if requestState === 'loading'}
    <div class="empty-state" aria-busy="true"><div class="spinner"></div><p>{hasSearch ? 'Searching…' : 'Loading tagged notes…'}</p></div>
  {:else if requestState === 'error'}
    <div class="empty-state"><p>{hasSearch ? 'Could not search.' : 'Could not load tagged notes.'}</p><button class="new-note-prompt" onclick={retryQuery}>Retry</button></div>
  {:else if hasSearch && filteredNotes.length === 0}
    <div class="empty-state"><p>No results for “{$searchQuery.trim()}” in {scopeName}</p><button class="new-note-prompt" onclick={() => ($searchQuery = '')}>Clear search</button></div>
  {:else if $selectedTags.size > 0 && filteredNotes.length === 0}
    <div class="empty-state"><p>No notes match the selected tags</p></div>
  {:else if $isLoading && $notes.length === 0}
    <div class="empty-state">
      <div class="spinner"></div>
      <p>Loading notes...</p>
    </div>
  {:else if filteredNotes.length === 0 && folderLoading}
    <!-- Not empty — the server index knows this folder has notes the local
         cache hasn't hydrated yet. Show a loading state, NOT "No notes /
         Create one", which wrongly implies the folder is empty. paintFolder-
         FromCache has already kicked off an immediate fetch to fill it. -->
    <div class="empty-state">
      <div class="spinner"></div>
      <p>Loading notes...</p>
    </div>
  {:else if viewErrors}
    <!-- A view that does not parse does not run (spec §8.3): say why, list
         nothing — a filter that quietly widens is worse than none. -->
    <div class="view-errors" role="alert">
      <p class="view-errors-head">This view can't run</p>
      <ul>
        {#each viewErrors as e}
          <li>{#if e.key && e.line >= 0}<span class="view-error-line">Line {e.line + 1}</span> {/if}{e.message}</li>
        {/each}
      </ul>
      <p class="view-errors-hint">Edit the view's note to fix its lines.</p>
    </div>
  {:else if viewPending}
    <!-- The view's run has not landed: neither "no notes" nor a spinner for a
         read that takes milliseconds. -->
    <div class="empty-state" aria-busy="true"></div>
  {:else if $selectedSmartFolder && filteredNotes.length === 0}
    <!-- No "Create one": a new note cannot be filed into a Smart Folder, so the
         prompt would put it somewhere else under a label that says "here". -->
    <div class="empty-state"><p>{smartEmptyText($selectedSmartFolder)}</p></div>
  {:else if filteredNotes.length === 0}
    <div class="empty-state">
      <p>No notes in this folder</p>
      {#if $currentAccountCanWrite}
      <button class="new-note-prompt" onclick={newNote}>Create one</button>
      {/if}
    </div>
  {:else}
    <ul bind:this={listEl}>
      {#each filteredNotes as note, i (noteKey(note))}
        {#if showPinSections && i === 0}
          <li class="list-section" role="presentation">Pinned</li>
        {:else if showPinSections && i === pinnedCount}
          <li class="list-section" role="presentation">Notes</li>
        {/if}
        <li
          class="note-item"
          class:active={sameNote($selectedNote, note)}
          class:multi-selected={$selectedUuids.has(noteKey(note))}
        >
          <div
            class="note-btn"
            class:selecting={$selectedUuids.size > 0}
            role="button"
            tabindex={i === tabStop ? 0 : -1}
            aria-current={sameNote($selectedNote, note) ? 'true' : undefined}
            onclick={(e) => onNoteClick(e, note)}
            onkeydown={(e) => onRowKey(e, note, i)}
            oncontextmenu={(e) => openContextMenu(e, note)}
            use:longpress
            draggable={!!note.id}
            ondragstart={(e) => {
              if (!note.id || !e.dataTransfer) return;
              // Payload schema understood by Sidebar's onDrop. Custom MIME
              // distinguishes note drags from folder drags on the same drop target.
              e.dataTransfer.effectAllowed = 'move';
              e.dataTransfer.setData(
                'application/x-jodd-note',
                JSON.stringify({ id: note.id, uuid: note.uuid, label: note.label, account_id: note.account_id })
              );
            }}
          >
            {#if $selectedUuids.size > 0}
              {@const checked = $selectedUuids.has(noteKey(note))}
              <!-- The pointer's and finger's way to add or drop a note; the
                   state is announced by the "Selected" text below. -->
              <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
              <span class="note-check" class:checked aria-hidden="true" onclick={(e) => toggleChecked(e, note)}>
                {#if checked}<Icon name="check" size={12} />{/if}
              </span>
              {#if checked}<span class="sr-only">Selected</span>{/if}
            {/if}
            <div class="note-title" title={rowView(note).title}>
              {#if note.pinned}
                {@const pinBlock = pinBlockReason($syncBlocks, note.account_id, note.uuid)}
                <!-- A pin the backend refused permanently stays pinned here
                     but never reaches other devices; the editor says why. -->
                <span
                  class="pin-indicator"
                  class:pin-blocked={!!pinBlock}
                  role="img"
                  aria-label={pinBlock ? 'Pinned, not synced' : 'Pinned'}
                  title={pinBlock ? `Pin not synced — ${pinBlock}` : 'Pinned'}><Icon name="pin" size={12} /></span>
              {/if}
              <!-- The worker has stopped trying to send this note. It is in
                   this list only because list_notes/list_notes_in_folder now
                   merge blocked cache rows back in (append_blocked_notes,
                   lib.rs) — a note whose create was refused has no remote
                   object, so before that it disappeared 30s after the user
                   saved it. Marked here so it doesn't read as an ordinary
                   synced note; the reason and the retry live in the editor. -->
              {#if note.push_blocked_reason}<span
                class="unsynced-indicator"
                role="img"
                aria-label="Not synced"
                title={`Not synced — ${reasonForUser(note.push_blocked_reason, !!note.push_blocked_by_remote).sentence}`}>!</span>{/if}
              {rowView(note).title}
            </div>
            <div class="note-meta">
              {#if note.account_id && (($searchQuery && searchScope === 'all') || ($selectedTags.size > 0 && $tagScope === 'all') || ($selectedSmartFolder && $selectedSmartFolder.account === null))}
                <!-- Which account a row is in, in a list that mixes them: the
                     short name and backend, as the sidebar names accounts. -->
                {@const rowAcct = $activeAccounts.find((a) => a.id === note.account_id)}
                <span class="acct-badge" title={rowAcct ? accountDisplay(rowAcct) : note.account_id}>{rowAcct ? accountNameWithBackend(rowAcct, $activeAccounts) : note.account_id.split('@')[0]}</span>
              {/if}
              {#if taskMeta?.get(note.uuid)}
                {@const m = taskMeta.get(note.uuid)!}
                <!-- §6.5: how many of the note's rows match, and the earliest due. -->
                <span class="view-tasks">{plainTasks(m.taskCount)}{#if m.earliestDue}<span class="view-due" data-due={dueState(m.earliestDue)}>{` · ${dueText(m.earliestDue)}`}</span>{/if}</span>
              {/if}
              <span class="note-date">{fmtListDate(note.date)}</span>
              <span class="note-preview" title={rowView(note).preview}>{rowView(note).preview}</span>
            </div>
          </div>
        </li>
      {/each}
    </ul>
  {/if}
</div>

{#if menuNote}
  <NoteContextMenu
    x={menuX}
    y={menuY}
    note={menuNote}
    selection={menuSelection}
    onClose={closeContextMenu}
  />
{/if}


<style>
  .query-status {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  .note-list {
    /* width is set inline by the parent (App.svelte) so it can be resized */
    background: var(--surface-list);
    border-right: 1px solid var(--border-subtle);
    display: flex;
    flex-direction: column;
    height: 100dvh;
    overflow: hidden;
  }

  .search-bar {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 10px 12px 0;
    padding: 6px 10px;
    background: var(--surface-sunken);
    border-radius: var(--radius);
  }

  /* The input drops its own outline (it is a borderless field inside this
     pill), which also beat App.svelte's global :focus-visible ring — so the
     search field showed no focus at all. The pill carries the ring instead,
     in the global ring's colour. :focus-within, not :focus-visible: a text
     field takes keyboard input however it was focused, so it always shows. */
  .search-bar:focus-within {
    outline: 2px solid var(--focus);
    outline-offset: 0;
  }

  .search-icon {
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .search-scope {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 6px 12px 0;
    font-size: var(--size-xs);
    color: var(--text-muted);
  }
  .scope-label {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .scope-select {
    font-size: var(--size-xs);
    padding: 2px 4px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface-panel);
    color: var(--text-secondary);
  }
  .acct-badge {
    background: var(--surface-sidebar);
    color: var(--accent-action);
    border-radius: var(--radius-sm);
    padding: 0 5px;
    font-size: var(--size-xs);
    white-space: nowrap;
    flex-shrink: 0;
  }

  .search-input {
    flex: 1;
    background: none;
    border: none;
    outline: none;
    font-size: var(--size-sm);
    line-height: var(--leading);
    color: var(--text);
    font-family: inherit;
    min-width: 0;
  }

  .search-input::placeholder { color: var(--text-muted); }

  .clear-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    background: none;
    border: none;
    color: var(--text-muted);
    cursor: pointer;
    font-size: var(--size-xs);
    padding: 0 4px;
  }

  .clear-btn:hover { color: var(--text-secondary); }

  .list-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 14px 16px 12px;
    border-bottom: 1px solid var(--border-subtle);
  }

  /* Phone: a pane between App's PaneHeader above and the list's bottom bar
     below, so it takes the space left rather than the whole viewport. */
  .note-list.phone {
    height: auto;
    flex: 1;
    min-height: 0;
  }

  /* Headline, like every pane title (DESIGN.md Typography): the list's name
     is the largest thing in its column. */
  h2 {
    font-size: var(--size-xl);
    font-weight: var(--weight-bold);
    line-height: var(--leading);
    color: var(--text);
    margin: 0;
    min-width: 0;
    flex: 1;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .header-actions {
    flex-shrink: 0;
    /* Right-aligned even when the row has no title (tablet). */
    margin-left: auto;
  }

  .header-actions {
    display: flex;
    gap: 4px;
  }

  .icon-btn {
    width: 28px;
    height: 28px;
    border-radius: var(--radius);
    background: none;
    border: none;
    cursor: pointer;
    color: var(--text-muted);
    display: flex;
    align-items: center;
    justify-content: center;
    transition: background var(--dur-fast) var(--ease-out), color var(--dur-fast) var(--ease-out);
  }

  .icon-btn:hover:not(:disabled) {
    background: var(--surface-active);
    color: var(--text);
  }

  /* The header's one accent: New note, in Amber Ink (5.16:1 on the list's
     hover overlay). */
  .icon-btn.new-note {
    color: var(--accent-action);
  }
  .icon-btn.new-note:hover:not(:disabled) {
    color: var(--accent-action);
  }

  .selection-count {
    align-self: center;
    margin-right: var(--space-1);
    font-size: var(--size-sm);
    color: var(--text-muted);
    white-space: nowrap;
  }

  /* While any note is selected, every row makes room for its checkbox. */
  .note-btn.selecting {
    padding-left: calc(var(--space-4) + 14px + var(--space-2));
  }
  .note-check {
    position: absolute;
    left: var(--space-4);
    top: var(--space-3);
    width: 14px;
    height: 14px;
    box-sizing: border-box;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 1.5px solid var(--border-strong);
    border-radius: var(--radius-sm);
    background: var(--surface-panel);
    color: var(--text-inverse);
  }
  .note-check.checked {
    background: var(--accent-action);
    border-color: var(--accent-action);
  }

  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  .icon-btn:disabled {
    cursor: not-allowed;
    opacity: 0.6;
  }

  .spinning {
    animation: spin var(--dur-spin) linear infinite;
  }

  @keyframes spin {
    to { transform: rotate(360deg); }
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 8px 0;
    overflow-y: auto;
    flex: 1;
  }

  .note-item {
    border-bottom: 1px solid var(--border-subtle);
  }

  .list-section {
    padding: 10px 16px 4px;
    font-size: var(--size-sm);
    font-weight: var(--weight-semibold);
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--text-muted);
    /* Thai tone marks sit above the ascender; anything under 1.5 clips them. */
    line-height: 1.5;
  }

  .note-item.active .note-btn {
    background: var(--surface-active);
  }

  /* The lamp (DESIGN.md, The Lamp Marks Here Rule): the open note carries a
     short Lamp Mark rail, inset from the row's ends, over the neutral overlay.
     Lamp Mark, not Lamp Amber: a state mark must hold 3:1 against this row. */
  .note-item.active .note-btn::before {
    content: '';
    position: absolute;
    left: var(--space-1);
    top: var(--space-2);
    bottom: var(--space-2);
    width: 3px;
    border-radius: var(--radius-sm);
    background: var(--accent-mark);
  }

  /* The 0.08 overlay drops --text-muted to 4.25:1 on this row — under AA, and
     these two are body text, not decoration. They step up one rung on the
     selected row (5.90:1) instead of darkening --text-muted globally: to clear
     AA on the darkest overlay that token would have to go below
     --text-secondary, inverting the muted/secondary ladder everywhere else. */
  .note-item.active .note-date,
  .note-item.active .note-preview {
    color: var(--text-secondary);
  }

  /* Slate Ink (src/styles/looks/slate.css): selection by inversion — the
     open note is ink with paper text, not a rail over an overlay. E-paper
     does not fade: the row switches. */
  :global(:root[data-look='slate']) .note-btn {
    transition: none;
  }
  :global(:root[data-look='slate']) .note-item.active .note-btn {
    background: var(--text);
    /* Icon.svelte draws pin, tag and trash in these; in Slate they are ink,
       the inverted row's own colour, so on it they turn to paper. */
    --icon-pin: var(--text-inverse);
    --icon-tag: var(--text-inverse);
    --icon-danger: var(--text-inverse);
  }
  :global(:root[data-look='slate']) .note-item.active .note-btn::before {
    display: none;
  }
  :global(:root[data-look='slate']) .note-item.active .note-title,
  :global(:root[data-look='slate']) .note-item.active .note-date,
  :global(:root[data-look='slate']) .note-item.active .note-preview,
  :global(:root[data-look='slate']) .note-item.active .pin-indicator,
  :global(:root[data-look='slate']) .note-item.active .unsynced-indicator,
  :global(:root[data-look='slate']) .note-item.active .view-tasks,
  :global(:root[data-look='slate']) .note-item.active .view-due {
    color: var(--text-inverse);
  }

  /* Multi-select: the amber wash and a checked box. The rail belongs to the
     open note alone, so a row that is both shows the rail and the wash. */
  .note-item.multi-selected .note-btn {
    background: var(--accent-wash);
  }
  .note-item.multi-selected.active .note-btn {
    background: var(--accent-wash-strong);
  }

  .note-btn {
    position: relative;
    width: 100%;
    padding: 10px 16px;
    background: none;
    border: none;
    cursor: pointer;
    text-align: left;
    display: block;
    transition: background var(--dur-fast) var(--ease-out);
  }

  .note-btn:hover {
    background: var(--surface-sunken);
  }

  .note-title {
    font-size: var(--size);
    font-weight: var(--weight-semibold);
    color: var(--text);
    line-height: var(--leading);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    margin-bottom: 3px;
  }

  /* Small leading pushpin for pinned notes. Sized down so it doesn't crowd
     the title; aligned visually with cap-height by nudging baseline. */
  .pin-indicator {
    display: inline-flex;
    align-items: center;
    margin-right: 4px;
    vertical-align: middle;
  }

  .pin-indicator.pin-blocked {
    color: var(--danger);
  }

  .view-notices {
    flex: none;
    overflow: visible;
    list-style: none;
    margin: 0 12px 8px;
    padding: 0;
    color: var(--text-muted);
    font-size: var(--size-sm);
  }

  .view-errors {
    margin: 12px;
    padding: 8px 10px;
    border-radius: var(--radius-sm);
    background: var(--danger-wash);
    color: var(--danger);
    font-size: var(--size-sm);
  }

  .view-errors ul {
    flex: none;
    overflow: visible;
    margin: 4px 0;
    padding-left: 16px;
  }

  .view-errors-head {
    margin: 0;
    font-weight: var(--weight-semibold);
  }

  .view-errors-hint {
    margin: 0;
    color: var(--text-muted);
  }

  .view-error-line {
    font-variant-numeric: tabular-nums;
    font-weight: var(--weight-semibold);
  }

  .view-tasks {
    color: var(--text-muted);
    font-size: var(--size-xs);
    white-space: nowrap;
    flex-shrink: 0;
  }

  .view-due[data-due='overdue'] {
    color: var(--danger);
  }

  .view-due[data-due='today'] {
    color: var(--accent-action);
  }

  .folder-blocked-banner {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0 12px 8px;
    padding: 6px 10px;
    border-radius: var(--radius-sm);
    background: var(--danger-wash);
    color: var(--danger);
    font-size: var(--size-sm);
  }

  .folder-blocked-banner span {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .folder-blocked-banner button {
    flex-shrink: 0;
  }

  /* Same slot as the pushpin, opposite meaning: this note is NOT anywhere but
     here. Text glyph rather than an Icon because the icon set has no
     "unsynced" and inventing one is a bigger change than this warrants. */
  .unsynced-indicator {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 14px;
    height: 14px;
    margin-right: 4px;
    border-radius: 50%;
    background: var(--danger-wash);
    color: var(--danger);
    font-size: var(--size-xs);
    font-weight: var(--weight-bold);
    vertical-align: middle;
  }

  .note-meta {
    display: flex;
    gap: 8px;
    align-items: baseline;
  }

  .note-date {
    font-size: var(--size-xs);
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
    color: var(--text-muted);
    white-space: nowrap;
    flex-shrink: 0;
  }

  .note-preview {
    font-size: var(--size-xs);
    color: var(--text-muted);
    line-height: var(--leading);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .empty-state {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    flex: 1;
    color: var(--text-muted);
    font-size: var(--size);
    gap: 8px;
  }

  .new-note-prompt {
    background: none;
    border: none;
    color: var(--text-muted);
    font-size: var(--size);
    cursor: pointer;
    text-decoration: underline;
  }

  .spinner {
    width: 20px;
    height: 20px;
    border: 2px solid var(--border-subtle);
    border-top-color: var(--text-muted);
    border-radius: 50%;
    animation: spin var(--dur-spin) linear infinite;
  }

  /* Reduced motion: the ring and the ⟳ icon stop. Stopped as drawn the ring
     would keep one arbitrary dark arc — a broken shape, not a busy indicator —
     so its border evens out into a deliberate still ring; the adjacent
     "Loading notes…" text carries the busy state, and ⟳ is disabled while it
     loads. */
  @media (prefers-reduced-motion: reduce) {
    .spinner,
    .spinning {
      animation: none;
    }
    .spinner {
      border-color: var(--border-strong);
    }
  }

  @keyframes spin {
    to { transform: rotate(360deg); }
  }
</style>
