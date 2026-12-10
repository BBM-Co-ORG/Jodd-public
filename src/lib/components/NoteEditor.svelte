<script lang="ts">
  import SourceList from './SourceList.svelte';
  import ConnectionsDisclosure from './ConnectionsDisclosure.svelte';
  import { bodyContent } from '../noteHtml';
  import { deletingNotes, deletionEpoch } from '../deleteNote';
  import { registerEditorFlush, editorsLocked } from '../editorFlush';
  import { registerEditorTaskBridge } from '../tasks/todayStore';
  import { noteKey, sameNote, canonicalNote } from '../noteIdentity';
  import { failureText, DETAIL_PREFIX } from '../errorText';
  import { rekeyNoteStores, recordLocalSave, refreshNotePersistence, persistenceByNote, persistenceStatus, syncBlock, savingNoteKeys, pendingLocalEdits, acknowledgeLocalEdit, reasonForUser, blockedReasonText, ROOT_FOLDER } from '../notePersistence';
  import { invoke } from '@tauri-apps/api/core';
  import { onMount, onDestroy, tick } from 'svelte';
  import { get } from 'svelte/store';
  import { selectedNote, notes, isSaving, error, currentAccount, markRecentlySaved, indexUpsertOnSave, indexRemoveOnDelete, tagsByAccount, setNoteTags, selectedFolder, navigateToFolder, searchQuery, activeAccounts, accountDisplay, backendLabel, selectedSmartFolder, smartFolderNotes, toggleSelectedTag, clearSelectedTags, capabilitiesByAccount, canWrite, lastPushConfirmation, folderSuggestions, folderSuggestionKey, clearFolderSuggestion, unreviewedTrust, unreviewedKey, selectedTags, newNoteFn, currentAccountCanWrite, noteTagsByAccount, tagMatchMode, tagScope, type Trust } from '../stores/notes';
  import { markReviewed, isAgentWorkspace, relativeAgo } from '../unreviewed';
  import { navigateToPane, type Pane } from '../stores/phoneNav';
  import { currentListTitle, listTitle, listNoteCount, listLoading, accountPrefixOf, namedSmart } from '../stores/listView';
  import { autoOpenPending } from '../controllers/selection';
  import { claimEditorSaveState, shortSaveState, EXTERNAL_CHANGE_NOTICE, EXTERNAL_CHANGE_DETAIL, USE_OTHER_VERSION_LABEL, USE_OTHER_VERSION_TITLE } from '../stores/editorSaveState';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import { duplicateNote } from '../controllers/noteActions';
  import { showToast } from '../stores/toast';
  import FormatBar, { FORMAT_COMMANDS, FORMAT_BAR_HEIGHT, type FormatCommand } from './FormatBar.svelte';
  import HashtagPicker from './HashtagPicker.svelte';
  import { sanitizePastedHtml } from '../editor/pasteHtml';
  import { stripLeakedEditorStyles } from '../editor/editorStyleLeaks';
  import {
    imgsToObjects,
    hydrateAttachments as hydrateNoteAttachments,
    attachFile as attachNoteFile,
    openAttachmentChip as openNoteAttachmentChip,
    type AttachmentSize,
  } from '../editor/attachments';
  import { applyBlockStyle } from '../editor/blockStyle';
  import Modal from './Modal.svelte';
  import { refreshSelection } from '../selectionRefresh';
  import { moveNoteOptimistic } from '../moveNotes';
  import { viewPath, smartEmptyText } from '../viewName';
  import { viewsByAccount } from '../views/viewsStore';
  import { contextNotice } from '../editorContextNotice';
  import type { Note } from '../types';
  import { tryExitSpecialBlock } from '../editor/exitSpecialBlock';
  import { measureShrink, shrinkRefusalText, type Shrink, type ShrinkPath } from '../editor/shrinkGuard';
  import { applyTriggerAtCaret, revertTrigger, continueChecklist, exitChecklist, ensureCheckboxesNotEditable, type AppliedTrigger } from '../editor/markdownTriggers';
  import { appendTagToBody, replaceRanges, findTextRanges, hashMarkMatches, insertChecklist } from '../editor/bodyEdits';
  import { normalizeTag, tagsInEditor, tagsEditable, tagModelOf } from '../editor/bodyTags';
  import FindBar from './FindBar.svelte';
  import LinkPrompt from './LinkPrompt.svelte';
  import LinkPicker from './LinkPicker.svelte';
  import ShortcutsCheatsheetModal from './ShortcutsCheatsheetModal.svelte';
  import EmptyEditor from './EmptyEditor.svelte';
  import TextStyleModal from './TextStyleModal.svelte';
  import { createHighlightController } from '../editor/highlightController';
  import { createFindController, emptyFindState } from '../editor/findController';
  import { tryBackspaceMergeEmptyPrevious } from '../editor/backspaceMergeEmpty';
  import { pastePlainText } from '../editor/pastePlainText';
  import { shouldRenderExternalBody, nextExternalChangeBanner, pushedBodyAfterConfirmation, isVersionRefusal, conflictCopyTitle, sameInSubstance, bannerDiagnostic, appendedSuffix } from '../editorRenderDecision';
  import Icon from './Icon.svelte';
  import EditorMetaLine from './EditorMetaLine.svelte';
  import ViewPreview from './ViewPreview.svelte';
  import LineGutter from './LineGutter.svelte';
  import { lineNumbers } from '../editor/lineNumbersPref';
  import TagsPopover from './TagsPopover.svelte';
  import Popover from './Popover.svelte';
  import {
    taskBlock as getTaskBlock,
    setCheckboxState,
    propagateChecklist as propagateEditorChecklist,
    indentSelection as indentEditorSelection,
    bodyRange as getBodyRange,
    currentBlockTag,
    formatHeadingLevel as applyFormatHeadingLevel,
    formatBlockquote as applyFormatBlockquote,
    formatInlineCode as applyFormatInlineCode,
    formatCodeBlock as applyFormatCodeBlock,
    insertAtCaret,
    textBeforeCaret,
    caretInCodeContext,
  } from '../editor/formattingActions';
  import {
    PRESSABLE,
    buildFormatItems,
    readFmtPressed as readEditorFmtPressed,
    keepCaretStill,
    rovingToolbar,
    watchToolbarOverflow,
    type FmtId,
    type FmtItem,
    type PressableId,
  } from '../editor/toolbarActions';
  import {
    emptyLinkPrompt,
    focusLinkPromptInput,
    createNewLinkPromptState,
    createEditLinkPromptState,
    closeLinkPromptState,
    applyLinkPromptState,
    handleLinkPromptKey,
  } from '../editor/linkPromptController';
  import { pickMetaStatus, type MetaStatus } from '../editor/metaStatus';
  import { COPY_TO_NEW_NOTE, MOVE_TO_NOTES } from '../editor/editorStatus';
  import { markCaret, restoreCaret, type CaretMark } from '../editor/caretMemory';
  import NoteMoreMenu from './NoteMoreMenu.svelte';
  import { rankTagSuggestions } from '../editor/tagSuggestions';
  import { workspaceModules } from '../stores/workspaceModules';
  import { rightPaneOpen, toggleRightPane } from '../stores/rightPane';
  import { EMPTY_NOTE_CONTEXT, noteContext } from '../stores/noteContext';
  import { claimNoteActionsMenu } from '../stores/noteActionsMenu';
  import { registerTagEditReceiver, handOffTagEdits, type TagEdit, type TagEditReceiver } from '../editor/tagEditHandoff';
  import { startsWithOrphanCombiningMark, displayTitle } from '../textDisplay';
  import { isMacos, isAndroid } from '../stores/platform';
  import { androidLayoutMode, keyboardInset } from '../stores/viewport';
  import { isShortcutMod, shortcutModLabel } from '../editor/shortcutKeys';
  import { createLinkController, type LinkChipState } from '../editor/linkController';
  import { createPropertyController, emptyPropertyState } from '../editor/propertyController';
  import {
    createLinkPickerController,
    createHashtagPickerController,
    emptyLinkPickerState,
    emptyHashtagPickerState,
  } from '../editor/caretPickers';
  import PropertyPicker from './PropertyPicker.svelte';
  import LinkChip from './LinkChip.svelte';
  import { syncBlocks, pinBlockReason, retryPinBlock } from '../syncBlocks';

  let title = '';

  // ─── Tags ───────────────────────────────────────────────────────────────
  // Tags derive from the note BODY (inline #hashtags) — the round-trips-to-
  // Apple source of truth. bodyTags is re-parsed from the editor on note load
  // and on every input; the metadata line's #N and the tags popover
  // (TagsPopover, spec 2026-10-20 §6.2) reflect it. Adding a tag injects a
  // #hashtag into the body; removing one deletes its `#`. The client
  // normalization (normalizeTag) mirrors the backend's normalize_tag exactly.
  let bodyTags: string[] = [];
  // Does the account this note belongs to accept note edits? Title, body and
  // the inline #hashtags are all `Write::Notes` server-side (tags
  // here inject into the BODY and ride the normal content save — no separate
  // sidecar write, see `addNormalizedTag`/`removeTag` below), so one gate
  // covers the whole editor. `save_note` refuses independently if this ever
  // drifts. Optimistic `true` while capabilities load; see `canWrite`.
  $: editorAccountId = $selectedNote?.account_id || $currentAccount;
  // The context notice and the save label resolve the SELECTED note's
  // account specifically (not editorAccountId, which falls back to
  // $currentAccount for a brand-new note with no account_id yet) so they name
  // the account the open note actually belongs to. The metadata line's
  // account prefix (accountPrefixOf, in `meta` below) names the backend too:
  // Account.id is `{backend}:{email}`, so two accounts can share an address.
  $: ctxAccountInfo = $activeAccounts.find((a) => a.id === $selectedNote?.account_id);
  // The note is not in the view the list shows: say where each is, in words
  // (editorContextNotice.ts).
  $: contextNoticeText = $selectedNote
    ? contextNotice({
        note: $selectedNote,
        folder: $selectedFolder,
        smart: $selectedSmartFolder,
        search: $searchQuery,
        tags: $selectedTags,
        tagMatchMode: $tagMatchMode,
        tagScope: $tagScope,
        noteTags: $noteTagsByAccount,
        currentAccount: $currentAccount,
        viewTitle: $listTitle,
        noteAccountName: accountDisplay(ctxAccountInfo, $selectedNote.account_id ?? ''),
      })
    : null;
  // Names the view — never the raw `$selectedSmartFolder` object, which
  // rendered as "[object Object]".
  $: emptyContextName = viewPath(
    namedSmart($selectedSmartFolder, $viewsByAccount),
    $selectedFolder,
    accountDisplay($activeAccounts.find((a) => a.id === $currentAccount), $currentAccount ?? ''),
  );
  // The empty pane (spec 2026-10-20 §5.5, desktop and tablet). It says "no
  // notes" only when the mounted list has REPORTED an empty, settled listing:
  // with no list (count null), a list still loading, or a pick waiting for its
  // listing to open the first note, it stays the neutral "Select a note".
  let emptyKind: 'select' | 'search' | 'view' | 'folder' = 'select';
  $: emptyKind = $autoOpenPending || $listLoading !== false || $listNoteCount !== 0 ? 'select'
    : $searchQuery.trim() ? 'search'
    : $selectedSmartFolder || $selectedTags.size > 0 ? 'view'
    : 'folder';
  $: emptyAccount = $activeAccounts.find((a) => a.id === $currentAccount);
  // Unknown (accounts not loaded, or an account without a backend kind): say
  // nothing about where notes sync rather than guess.
  $: emptyBackendLabel = emptyAccount?.backend_kind ? backendLabel(emptyAccount.backend_kind) : '';
  function newNoteFromEmpty() {
    get(newNoteFn)();
  }

  $: persistenceKey = $selectedNote ? noteKey($selectedNote) : '';
  let persistenceReadKey = '';
  $: {
    const key = `${persistenceKey}:${$selectedNote?.local_version}`;
    if (key !== persistenceReadKey) {
      persistenceReadKey = key;
      if ($selectedNote) void refreshNotePersistence($selectedNote);
    }
  }
  $: savedStatus = $selectedNote
    ? persistenceStatus($selectedNote, $persistenceByNote[persistenceKey], ctxAccountInfo?.backend_kind === 'local_fs')
    : { word: '', sentence: '' };
  onMount(() => {
    const timer = setInterval(() => { const n = get(selectedNote); if (n) void refreshNotePersistence(n); }, 2500);
    return () => clearInterval(timer);
  });

  // ─── Folder suggestion chip (extract filing) ─────────────────────────
  // Gotcha #28: the open note's identity and the proposal compared against
  // it are read in ONE reactive expression, so switching notes can never
  // show the previous note's proposal for a pass. The chip also hides once
  // the note already sits in the proposed folder — which is also what makes
  // an optimistic move hide it, and a rollback bring it back.
  $: chipSuggestion = (() => {
    const n = $selectedNote;
    if (!n?.uuid || !n.account_id) return null;
    const s = $folderSuggestions[folderSuggestionKey(n.account_id, n.uuid)];
    if (!s || s.path === n.label) return null;
    return s;
  })();
  // ─── Trust chip (note provenance) ────────────────────────────────────
  // Same shape as chipSuggestion: identity and the entry compared against it
  // are read in ONE expression (gotcha #28). The agent workspace is never
  // flagged. The store is refreshed by App.loadNotes on every remote-changed.
  $: trustChip = (() => {
    const n = $selectedNote;
    if (!n?.uuid || !n.account_id || isAgentWorkspace(n.label ?? '')) return null;
    return $unreviewedTrust[unreviewedKey(n.account_id, n.uuid)]?.trust ?? null;
  })();
  let trustError = '';
  // Mark reviewed certifies what is ON SCREEN (spec §5.2). The chip's trust is
  // read from SQLite, but the open note's body reaches the store by another
  // route — the full listing, which waits on the remote — so the chip can name
  // a change the editor has not rendered: a stale verify puts the new writer
  // back at once, and refreshUnreviewed can land after a listing that predates
  // the change. Found live 2026-10-08: ~48 s in which a second click certified
  // an agent's line the user never saw.
  //
  // So whenever the chip's trust for the open note changes, re-read the note
  // from SQLite and hand it to refreshSelection — reconcileSelection's route,
  // so the render decision below renders it, or holds it back behind the
  // "Edited on another device" banner while there is unsaved work. Until that
  // read lands, and while a change is held back, the button is disabled. Key
  // and flag are set in the pass that changes the chip (gotcha #28).
  //
  // The selection's own body and version are in the key too: a listing fetched
  // before the change can land AFTER this read and put the old body back
  // (PR #139 review). Any body change under a shown chip therefore re-reads
  // SQLite before the button comes back; a read that changes nothing settles.
  let reviewReadKey = '';
  let reviewReadPending = false;
  const READ_FAILED = "Couldn't load the latest version.";
  $: {
    const n = $selectedNote;
    const k = n && trustChip
      ? `${noteKey(n)}:${trustChip.event_id}:${trustChip.note_local_version}:${n.local_version}:${n.body_html}`
      : '';
    if (k !== reviewReadKey) {
      reviewReadKey = k;
      reviewReadPending = !!k;
      if (n && k) void rereadForReview(n, k);
    }
  }
  async function rereadForReview(n: Note, k: string) {
    let fresh: Note | null;
    try {
      fresh = await invoke<Note | null>('get_cached_note', { accountId: n.account_id, uuid: n.uuid });
    } catch (e) {
      console.error('get_cached_note failed', e);
      // Stays disabled: nothing shows the body on screen is current. Opening
      // the note again retries.
      if (k === reviewReadKey) trustError = READ_FAILED;
      return;
    }
    if (k !== reviewReadKey) return; // another note, or a newer chip, has its own read
    // Same synchronous turn as the selection update: the flush that clears the
    // flag also runs the render decision, so a held-back change raises the
    // banner in that same pass and the button never shows enabled between.
    // A pre-rekey uuid read through its alias (gotcha #16): forward the
    // selection first, or refreshSelection would not recognise the note.
    if (fresh && n.account_id && fresh.uuid !== n.uuid) rekeyNoteStores(n.account_id, n.uuid, fresh.uuid);
    if (fresh) refreshSelection(fresh);
    if (trustError === READ_FAILED) trustError = '';
    reviewReadPending = false;
  }
  $: reviewBlocked = reviewReadPending || externalChangePending;
  // ⋯'s Mark reviewed (ruling R25: offered whenever trust is pending, even
  // while a higher-priority status holds the indicator) runs the SAME handler
  // as the status popover's button. Its error line lives in that popover,
  // which is closed when the user acted from ⋯, so a failure also goes to the
  // global error bar — never silent.
  async function markReviewedFromMenu() {
    await onMarkReviewed();
    if (trustError) error.set(trustError);
  }
  async function onMarkReviewed() {
    const n = $selectedNote;
    if (!n?.uuid || !n.account_id || reviewBlocked) return;
    trustError = '';
    // In the Unreviewed view the row leaves together with the chip, before the
    // IPC (local-first doctrine, spec §5.2), and comes back at its old index if
    // the review is refused as stale or fails.
    let removed: { index: number; note: Note } | null = null;
    if ($selectedSmartFolder?.kind === 'unreviewed') {
      const list = get(smartFolderNotes);
      const index = list.findIndex((x) => sameNote(x, n));
      if (index >= 0) {
        removed = { index, note: list[index] };
        smartFolderNotes.set([...list.slice(0, index), ...list.slice(index + 1)]);
      }
    }
    // The version the text on screen derives from, not the chip's: if the UI
    // ever races, Db::verify_note still refuses an event newer than it.
    const r = await markReviewed(n.account_id, n.uuid, saveBaseVersions.get(noteKey(n)));
    if (r === 'failed') trustError = "Couldn't mark the note reviewed.";
    if (r !== 'verified' && removed) {
      const back = removed;
      smartFolderNotes.update((l) =>
        l.some((x) => sameNote(x, back.note)) ? l : [...l.slice(0, back.index), back.note, ...l.slice(back.index)],
      );
    }
  }
  // R14: name who wrote what is unreviewed (`unreviewed_by`), not the latest
  // writer (`by`) — a typo the user fixed in an Extract note must not read as
  // the user's.
  function trustLabel(t: Trust): string {
    // Sentence case, like every other status on the line ("Not synced",
    // "Read-only", "Pin not synced").
    if (t.unrecorded_change) return 'Changed without a record';
    if (!t.unreviewed_by) return 'Changed elsewhere';
    const ago = t.unreviewed_at ? relativeAgo(t.unreviewed_at) : '';
    return `${t.unreviewed_by.split('/')[0]}${ago ? ` · ${ago}` : ''}`;
  }
  // The full sentence the metadata line's status popover shows for the
  // indicator's trustLabel (spec 2026-10-20 §6.3).
  function trustSentence(t: Trust): string {
    if (t.unrecorded_change) return 'Changed without a record of who changed it.';
    if (!t.unreviewed_by) return 'Changed elsewhere and not reviewed yet.';
    const ago = t.unreviewed_at ? relativeAgo(t.unreviewed_at) : '';
    return `Changed by ${t.unreviewed_by.split('/')[0]}${ago ? ` ${ago}` : ''} and not reviewed yet.`;
  }
  $: canRelocate = canWrite(
    editorAccountId ? $capabilitiesByAccount[editorAccountId] : undefined,
    'relocate',
  );

  // A SNAPSHOT of the account's folder list, taken once when the chip
  // appears — not re-read at click time, because re-reading would await IPC
  // before the optimistic write (local-first doctrine). It catches a proposal
  // naming a folder that was already gone when the chip appeared. A folder
  // deleted AFTER that is not seen here; it is left to `move_notes_batch`.
  // `null` = not loaded yet: the move proceeds on the same terms.
  let chipFolderPaths: Set<string> | null = null;
  let chipFolderKey = '';
  $: {
    const acct = $selectedNote?.account_id;
    const key = chipSuggestion && acct ? `${acct}:${$selectedNote?.uuid}:${chipSuggestion.path}` : '';
    if (key !== chipFolderKey) {
      chipFolderKey = key;
      chipFolderPaths = null;
      if (key && acct) {
        invoke<string[]>('list_folders', { accountId: acct })
          .then((paths) => {
            if (chipFolderKey === key) chipFolderPaths = new Set(paths);
          })
          .catch((e) => console.warn('folder list for the suggestion chip failed', e));
      }
    }
  }

  async function acceptFolderSuggestion() {
    const n = $selectedNote;
    const s = chipSuggestion;
    if (!n?.account_id || !s) return;
    const accountId = n.account_id;
    const uuid = n.uuid;
    if (chipFolderPaths && !chipFolderPaths.has(s.path)) {
      clearFolderSuggestion(accountId, uuid);
      error.set(`The folder "${s.path}" no longer exists.`);
      return;
    }
    const result = await moveNoteOptimistic({
      aiResultId: s.ai_result_id ?? '',
      accountId,
      uuid,
      fromLabel: n.label,
      toLabel: s.path,
      remoteId: n.id,
    });
    if (result.ok) {
      clearFolderSuggestion(accountId, uuid);
    } else {
      // Rolled back by the helper; the proposal stays so the user can retry.
      console.error('move to suggested folder failed', result.error);
      error.set(failureText(`move the note to ${s.path}`, result.error));
    }
  }

  function dismissFolderSuggestion() {
    const n = $selectedNote;
    if (n?.account_id) clearFolderSuggestion(n.account_id, n.uuid);
  }

  $: canWriteNotes = canWrite(
    editorAccountId ? $capabilitiesByAccount[editorAccountId] : undefined,
    'notes',
  );
  // The account may write notes, but THIS note's last push was refused by the
  // remote's own document (iCloud per-note writability, gotcha #24): no edit
  // made here can get past that, so the note is locked rather than inviting
  // edits that are each refused in turn. Other blocks stay editable — an edit
  // or a move may be their fix, and it re-arms the push (gotcha #14).
  // Locked too while Jodd closes for an update, after its last save
  // (editorFlush.ts): a keystroke then would never reach SQLite.
  $: editable = canWriteNotes && !$selectedNote?.push_blocked_by_remote && !$editorsLocked;

  $: currentTags = $selectedNote ? bodyTags : [];

  // What a tag is on this account (gotcha #38): a `#word` in the text, or —
  // on iCloud — only a hashtag span, which Jodd cannot create. There the tags
  // popover is display-only: adding would write `#tag` TEXT, which Apple never
  // treats as a tag, and a real tag's note is not writable anyway. Known on
  // the first render: `tagModelOf` falls back to the account id's backend
  // while capabilities load, so nothing re-reads the tags when they arrive.
  $: editorTagModel = tagModelOf(editorAccountId ? $capabilitiesByAccount[editorAccountId] : undefined, editorAccountId);
  $: canEditTags = editable && tagsEditable(editorTagModel);
  // The popover's Learn more, where tags are read-only because of what a tag
  // IS on this account — not where only this note is locked. A note not yet
  // saved (`tmp:`) gets neither line: it takes tags once its first save lands.
  $: tagsReadOnlyReason = tagsEditable(editorTagModel)
    ? null
    : "Apple Notes stores tags as special objects Jodd can't create yet.";

  // Autocomplete: existing tags for this account that match what's typed and
  // aren't already on the note. Empty input → all available (focus to
  // browse). A new function whenever the account's tags or the note's change,
  // so the popover's list recomputes with them.
  $: tagSuggestions = (() => {
    const accountId = $selectedNote ? $selectedNote.account_id ?? $currentAccount : null;
    const own = new Set(bodyTags);
    const all = accountId
      ? ($tagsByAccount.get(accountId) ?? []).map((t) => t.tag).filter((t) => !own.has(t))
      : [];
    return (typed: string): string[] => {
      const q = normalizeTag(typed);
      // Prefix matches first (rankTagSuggestions).
      return rankTagSuggestions(all, q, 8);
    };
  })();

  function refreshBodyTags() {
    // The model is read here, from the note being read, not from a reactive
    // copy: the load path calls this on a note switch, and a `$:` value could
    // still hold the previous note's account in that turn (gotcha #28).
    const shown = get(selectedNote);
    const shownAccount = shown?.account_id || get(currentAccount) || null;
    const model = tagModelOf(shownAccount ? get(capabilitiesByAccount)[shownAccount] : undefined, shownAccount);
    const next = editorEl ? tagsInEditor(editorEl, model) : [];
    const changed =
      next.length !== bodyTags.length || next.some((t, i) => t !== bodyTags[i]);
    bodyTags = next;
    // Keep the shared tag store in sync with the body LIVE — that store derives
    // tagsByAccount, which drives the sidebar Tags filter + note-list filtering.
    // Without this the sidebar only picked up new tags on the next app load.
    if (changed) {
      const note = get(selectedNote);
      if (note && !note.uuid.startsWith('tmp:')) {
        const accountId = note.account_id ?? get(currentAccount);
        if (accountId) setNoteTags(accountId, note.uuid, next);
      }
    }
  }

  // The add path for the tags popover — typing-then-Enter and picking a
  // suggestion alike.
  // Injects the hashtag into the BODY (source of truth) and lets the normal
  // content save derive + round-trip it; no separate sidecar write.
  function addNormalizedTag(tag: string) {
    const note = $selectedNote;
    if (!note || !tag || !editorEl || !canEditTags) return;
    if (note.uuid.startsWith('tmp:')) return; // hidden for tmp: notes anyway
    if (bodyTags.includes(tag)) return;
    // As an edit command, so Cmd+Z can take it back (../editor/bodyEdits.ts).
    appendTagToBody(editorEl, tag);
    refreshBodyTags();
    onInput(); // optimistic store update + schedule the content save
  }

  // Un-tag every occurrence in the body (inline + the trailing tag line) by
  // deleting its `#` and keeping the word — Apple's own Delete Tag keeps its
  // text too — then save. hashMarkMatches keeps #work from also matching
  // #working; the deletes are edit commands so Cmd+Z restores the tag.
  function removeTag(tag: string) {
    const note = $selectedNote;
    if (!note || !editorEl || !canEditTags) return;
    replaceRanges(editorEl, findTextRanges(editorEl, hashMarkMatches(tag)), '');
    refreshBodyTags();
    onInput();
  }
  // Backlinks / outgoing links ([[wikilink]] graph) for the open note. Fetched
  // from the edges table on load + after each save; rendered in a footer panel.
  let connections: { outgoing: Note[]; backlinks: Note[] } = { outgoing: [], backlinks: [] };
  let connSeq = 0;
  async function refreshConnections() {
    const note = get(selectedNote);
    if (!note || note.uuid.startsWith('tmp:')) {
      connections = { outgoing: [], backlinks: [] };
      return;
    }
    const accountId = note.account_id ?? get(currentAccount);
    if (!accountId) return;
    const seq = ++connSeq;
    try {
      const res = await invoke<{ outgoing: Note[]; backlinks: Note[] }>('note_connections', {
        accountId,
        uuid: note.uuid,
      });
      if (seq === connSeq && sameNote(get(selectedNote), note)) connections = res;
    } catch (e) {
      if (seq === connSeq && sameNote(get(selectedNote), note)) connections = { outgoing: [], backlinks: [] };
    }
  }

  // URLs this note cites (`cites` edges). Fetched alongside connections;
  // sequence-guarded the same way to drop stale responses.
  let citations: string[] = [];
  let citeSeq = 0;
  let citationsLoading = false;
  let citationsFailed = false;
  // True once this note's citations have been read at least once. A re-read
  // after every save of a note with no sources must not flash "Sources…" in the
  // connections line (it would appear and vanish under the caret's pane).
  let citationsSettled = false;
  async function refreshCitations() {
    const note = get(selectedNote);
    const seq = ++citeSeq;
    citationsFailed = false;
    citationsLoading = false;
    if (!note || note.uuid.startsWith('tmp:')) {
      citations = [];
      return;
    }
    const accountId = note.account_id ?? get(currentAccount);
    if (!accountId) return;
    citationsLoading = true;
    try {
      const res = await invoke<string[]>('note_citations', { accountId, uuid: note.uuid });
      if (seq === citeSeq && sameNote(get(selectedNote), note)) { citations = res; citationsSettled = true; }
    } catch (e) {
      // Nothing is known about this note's sources any more: a Retry must
      // say "Sources…" while it reads, not hide the line as a settled empty
      // list would.
      if (seq === citeSeq && sameNote(get(selectedNote), note)) { citations = []; citationsFailed = true; citationsSettled = false; }
    } finally {
      if (seq === citeSeq && sameNote(get(selectedNote), note)) citationsLoading = false;
    }
  }
  function openConnection(n: Note) {
    if (n.account_id && n.account_id !== get(currentAccount)) currentAccount.set(n.account_id);
    // The linked note may live in a folder that isn't the one currently
    // loaded into $notes. Without upserting it here, the next background
    // reconciliation (sweep tick / folder settle / poll) fetches only the
    // loaded scope, can't find this uuid, and App.svelte's reconcileSelection
    // treats that as "deleted externally" and clears the selection — the note
    // opens for a moment and then reverts to the empty state.
    notes.update((ns) => {
      const i = ns.findIndex((x) => sameNote(x, n));
      if (i >= 0) ns[i] = n;
      else ns.push(n);
      return ns;
    });
    selectedNote.set(n);
  }

  // ─── Caret pickers (`[[`, `#`), property authoring, and Fix-It ──────────
  const getCaretLayout = () => ({ phoneLayout, formatBarShown, formatBarHeight: FORMAT_BAR_HEIGHT });

  let linkPicker = emptyLinkPickerState();
  const linkPickerCtrl = createLinkPickerController({
    getEditorEl: () => editorEl,
    getLayout: getCaretLayout,
    getState: () => linkPicker,
    setState: (patch) => { linkPicker = { ...linkPicker, ...patch }; },
    onInput: () => onInput(),
  });
  function detectLinkPicker() { linkPickerCtrl.detect(); }

  let hashtagPicker = emptyHashtagPickerState();
  const hashtagPickerCtrl = createHashtagPickerController({
    getEditorEl: () => editorEl,
    isEditable: () => editable,
    isLinkPickerOpen: () => linkPicker.open,
    getLayout: getCaretLayout,
    getState: () => hashtagPicker,
    setState: (patch) => { hashtagPicker = { ...hashtagPicker, ...patch }; },
    onInput: () => onInput(),
  });
  function closeHashtagPicker() { hashtagPickerCtrl.close(); }
  function detectHashtagPicker() { hashtagPickerCtrl.detect(); }
  function refreshOpenHashtagPicker() { hashtagPickerCtrl.refreshOpen(); }

  // Ids for the caret lists' rows: the body keeps focus while a list is
  // open, so it names the active row with aria-activedescendant.
  const caretListUid = `caret-list-${Math.random().toString(36).slice(2, 8)}`;
  $: activeCaretOption = hashtagPicker.items.length && !titleFocused
    ? `${caretListUid}-tag-${hashtagPicker.index}`
    : linkPicker.open && linkPicker.results.length
      ? `${caretListUid}-link-${linkPicker.index}`
      : propState.picker && propState.items.length && !titleFocused
        ? `${caretListUid}-prop-${propState.index}`
        : undefined;

  let propState = emptyPropertyState();
  // Gutter lines (noteLines indices) of the recognized property lines.
  let propLines = new Set<number>();
  const propCtrl = createPropertyController({
    getEditorEl: () => editorEl,
    isEditable: () => editable,
    getLayout: getCaretLayout,
    hasBlockingPickerOpen: () => linkPicker.open || hashtagPicker.items.length > 0,
    closeHashtagPicker,
    getState: () => propState,
    setState: (patch) => { propState = { ...propState, ...patch }; },
    getPropLines: () => propLines,
    setPropLines: (lines) => { propLines = lines; },
    setPropItems: (items) => highlights.setPropItems(items),
    onInput: () => onInput(),
  });
  function closePropertyPicker() { propCtrl.closePicker(); }
  function detectPropertyPicker() { propCtrl.detectPicker(); }
  function refreshOpenPropertyPicker() { propCtrl.refreshOpenPicker(); }
  function addProperty() { propCtrl.addProperty(); }
  function openDuePicker() { propCtrl.openDuePicker(); }
  function closeFixIt() { propCtrl.closeFixIt(); }
  function detectFixIt() { propCtrl.detectFixIt(); }

  // Due date is for a task row (§7): off elsewhere, said by its title.
  let caretOnTask = false;
  function refreshCaretOnTask() {
    const v = !!taskBlock();
    if (v !== caretOnTask) caretOnTask = v;
  }

  // Re-evaluate the [[ picker after caret-moving keys so it closes once the
  // caret leaves the [[query context — otherwise it stays open and swallows the
  // arrow keys (you couldn't move the cursor).
  function onEditorKeyup(e: KeyboardEvent) {
    if (['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Home', 'End', 'PageUp', 'PageDown'].includes(e.key)) {
      detectLinkPicker();
      refreshOpenHashtagPicker();
      refreshOpenPropertyPicker();
      detectFixIt();
    }
  }

  // Tab indents in the body (lists, checklists, lines), so it cannot also
  // move focus — a keyboard trap (WCAG 2.1.2, final re-critique). The code
  // editors' convention releases it: Esc, then Tab (or Shift+Tab), leaves the
  // note. Any other key re-arms Tab as indent. Said to screen readers by the
  // body's description, and in the shortcut sheet.
  let tabReleases = false;

  function onEditorKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      tabReleases = true;
    } else if (e.key === 'Tab' && tabReleases) {
      tabReleases = false;
      return; // the browser moves focus
    } else if (e.key !== 'Shift' && e.key !== 'Meta' && e.key !== 'Control' && e.key !== 'Alt') {
      tabReleases = false;
    }
    // Backspace immediately after a markdown trigger reverts it. We consume
    // the Backspace (preventDefault) so the user gets the trigger text back
    // instead of also deleting a character.
    if (lastTrigger && e.key === 'Backspace' && !e.metaKey && !e.ctrlKey && !e.altKey) {
      e.preventDefault();
      const applied = lastTrigger;
      lastTrigger = null;
      revertTrigger(applied);
      return;
    }
    // Any other keystroke invalidates the pending revert — the trigger has
    // been "accepted" by continued typing.
    if (lastTrigger && e.key !== 'Shift' && e.key !== 'Meta' && e.key !== 'Control' && e.key !== 'Alt') {
      lastTrigger = null;
    }

    // WebKit's native backspace-merge loses the current block's tag when the
    // previous line is empty (a heading merging backward into a blank line
    // comes out demoted to plain text) — see backspaceMergeEmpty.ts.
    if (e.key === 'Backspace' && !e.metaKey && !e.ctrlKey && !e.altKey && tryBackspaceMergeEmptyPrevious(editorEl)) {
      e.preventDefault();
      onInput();
      return;
    }

    // Keyboard shortcuts for first-class formatting. All listed in the
    // ⋯ › Keyboard shortcuts cheatsheet so they are not undocumented behaviour. We use e.code (the
    // physical key, e.g. 'Digit8') rather than e.key (the produced character)
    // because Shift+8 produces '*' on US layouts, Alt+1 produces '¡' on macOS,
    // and AZERTY shifts the entire digit row — all of which would silently
    // break e.key-based matching. e.code is layout- and modifier-independent.
    const mod = isShortcutMod(e, $isMacos);
    // Mod+Enter with the caret in a link opens it. It is the first branch to
    // look at Enter: the checklist branch below ignores modifiers, so a link
    // on a checklist row would otherwise add a row. Outside a link it falls
    // through untouched.
    if (mod && !e.altKey && !e.shiftKey && e.key === 'Enter' && !e.isComposing && openLinkAtCaret()) {
      e.preventDefault();
      return;
    }
    if (mod && !e.altKey) {
      // Undo/redo are handled here rather than left to the platform. On macOS,
      // Tauri's default Edit menu does carry Undo ⌘Z / Redo ⇧⌘Z — measured in
      // WKWebView (2026-09-14): this handler runs first, and its
      // preventDefault keeps the menu from undoing a second time.
      // Mod+Shift+Z is redo everywhere; Ctrl+Y only off macOS, where it is the
      // Windows redo convention (on macOS it was an undocumented Cmd+Y).
      if (!e.shiftKey && e.code === 'KeyZ') { e.preventDefault(); formatUndo(); onInput(); return; }
      if (e.shiftKey && e.code === 'KeyZ') { e.preventDefault(); formatRedo(); onInput(); return; }
      if (!$isMacos && !e.shiftKey && e.code === 'KeyY') { e.preventDefault(); formatRedo(); onInput(); return; }
      // Cmd/Ctrl+B/I/U: WebKit normally handles these via its built-in editing
      // key bindings, but in Tauri 2 on macOS Tahoe the Cocoa menu doesn't have
      // matching key equivalents (no Format menu), and the chord never reaches
      // WebKit's editing pipeline — Cmd+B silently no-ops. Intercepting in JS
      // and calling execCommand directly makes it work regardless of the menu.
      if (!e.shiftKey && e.code === 'KeyB') { e.preventDefault(); formatBold(); onInput(); return; }
      if (!e.shiftKey && e.code === 'KeyI') { e.preventDefault(); formatItalic(); onInput(); return; }
      if (!e.shiftKey && e.code === 'KeyU') { e.preventDefault(); formatUnderline(); onInput(); return; }
      if (e.shiftKey && e.code === 'KeyX') { e.preventDefault(); formatStrike(); onInput(); return; }
      if (e.shiftKey && e.code === 'KeyK') { e.preventDefault(); formatLink(); return; }
      if (e.shiftKey && e.code === 'Digit7') { e.preventDefault(); formatOrderedList(); onInput(); return; }
      if (e.shiftKey && e.code === 'Digit8') { e.preventDefault(); formatList(); onInput(); return; }
      if (e.shiftKey && e.code === 'Digit9') { e.preventDefault(); formatTask(); return; }
      if (e.shiftKey && e.code === 'Period') { e.preventDefault(); formatBlockquote(); return; }
      if (!e.shiftKey && e.code === 'KeyE') { e.preventDefault(); formatInlineCode(); return; }
      if (e.shiftKey && e.code === 'KeyC') { e.preventDefault(); formatCodeBlock(); return; }
    }
    if (mod && e.altKey && !e.shiftKey) {
      if (e.code === 'Digit1') { e.preventDefault(); formatHeadingLevel(1); return; }
      if (e.code === 'Digit2') { e.preventDefault(); formatHeadingLevel(2); return; }
      if (e.code === 'Digit3') { e.preventDefault(); formatHeadingLevel(3); return; }
    }

    // An open caret list takes the navigation keys first (Tab = accept, like
    // Enter) — never mid-composition (pickerKeyAction's IME guard).
    if (linkPickerCtrl.handleKeydown(e)) return;
    if (hashtagPickerCtrl.handleKeydown(e)) return;
    if (propCtrl.handleKeydown(e, titleFocused)) return;
    // Enter on a checklist line → continue the checklist with a new task (or
    // exit to a plain line when the task is empty), carrying the indent level.
    if (e.key === 'Enter' && !e.shiftKey) {
      const tb = taskBlock();
      if (tb) {
        e.preventDefault();
        const text = (tb.textContent || '').replace(/ /g, '').trim();
        // Through execCommand, not replaceWith/after: WebKit's undo history
        // never saw those, so Cmd+Z could not remove the row they added
        // (measured — see ../editor/markdownTriggers.ts).
        if (text === '') exitChecklist(tb);
        else continueChecklist(tb);
        onInput();
        return;
      }
      // Enter on an empty line inside a blockquote / heading → exit the block
      // to a plain paragraph below. Same UX pattern as Notion / Bear: one Enter
      // adds a new line within the special block; a second Enter (now on an
      // empty line) exits it.
      if (!e.metaKey && !e.ctrlKey && !e.altKey && tryExitSpecialBlock(editorEl)) {
        e.preventDefault();
        onInput();
        return;
      }
      // Enter at the very start of the first block is left to WebKit. It was
      // split by hand (splitFirstBlock.ts, 2026-07) for a misfire that no
      // longer reproduces — 2026-09-14, native Enter moves the content down
      // for a heading, a <div> and a bare text node, caret placed by script
      // or by keyboard — and the hand-built split could not be undone.
    }
    // Tab / Shift-Tab → outline indent / outdent.
    if (e.key === 'Tab') {
      e.preventDefault();
      indentSelection(e.shiftKey);
    }
  }

  function taskBlock(): HTMLElement | null { return getTaskBlock(editorEl); }
  function propagateChecklist(toggled: HTMLInputElement) { propagateEditorChecklist(editorEl, toggled); }
  function indentSelection(outdent: boolean) { indentEditorSelection(editorEl, outdent, onInput); }

  // Local "connections graph" for the open note — its folder (child_of), tags
  // (tagged), outgoing + backlinks (mentions) laid out radially. Reads the data
  // the editor already has; the same relationships live in the fact-schema
  // `edges` table.
  let showGraph = false;
  let graphModal: { closeInto(pane: Pane): boolean } | undefined;
  // A node that navigates closes the graph INTO its destination pane, so
  // Android Back from there lands beneath the graph rather than reopening it.
  function closeGraphInto(pane: Pane) {
    if (!graphModal?.closeInto(pane)) showGraph = false;
  }

  $: noteContext.set({
    noteKey: $selectedNote ? noteKey($selectedNote) : '',
    outgoing: connections.outgoing,
    backlinks: connections.backlinks,
    citations,
    citationsLoading,
    citationsFailed,
    editorBodyEl: editorEl ?? null,
    revision: previewRev,
    onRetrySources: refreshCitations,
    onOpenConnection: openConnection,
    onOpenGraph: () => (showGraph = true),
  });
  onDestroy(() => noteContext.set({ ...EMPTY_NOTE_CONTEXT }));
  // A folder or tag node lands on the list. Its title depends on the store
  // writes that follow the close (a tag node TOGGLES into the selection), so
  // it is named once they are done: a rename of the list the close landed on
  // — or, if the close was refused, the same push App's watchers would make.
  function titleGraphList() {
    navigateToPane('list', currentListTitle());
  }
  function gtrunc(s: string): string {
    return s.length > 16 ? s.slice(0, 15) + '…' : s;
  }
  $: graphNodes = (() => {
    if (!$selectedNote) return [] as any[];
    const items: any[] = [];
    if ($selectedNote.label) items.push({ kind: 'folder', label: $selectedNote.label });
    for (const t of bodyTags) items.push({ kind: 'tag', label: '#' + t });
    for (const n of connections.outgoing) items.push({ kind: 'link', label: n.title || 'Untitled', note: n });
    for (const n of connections.backlinks) items.push({ kind: 'backlink', label: n.title || 'Untitled', note: n });
    const N = items.length;
    const cx = 300, cy = 200, r = N <= 6 ? 125 : 160;
    return items.map((it, i) => {
      const a = (i / Math.max(1, N)) * 2 * Math.PI - Math.PI / 2;
      return { ...it, x: cx + r * Math.cos(a), y: cy + r * Math.sin(a) };
    });
  })();
  // Every node in the graph is actionable, not just the note ones. Folder and
  // tag nodes make the same VIEW writes, in the same order, as a sidebar pick
  // (controllers/viewSelection.ts selectFolder / toggleTag), so the list they
  // land on is the one a sidebar click shows. They deliberately skip that
  // pick's note step (afterPick: open the view's first note on desktop and
  // tablet, clear it on the phone). The graph is drawn for the open note, and
  // both destinations contain it — a folder node is that note's own folder, a
  // tag node one of its own tags — so the note stays open (and selected in
  // the list) instead of being replaced by whichever note sorts first.
  function openGraphNode(gn: any) {
    if (gn.note) {
      closeGraphInto('note');
      openConnection(gn.note);
      return;
    }
    // The note's own account, not $currentAccount — the graph can be open on a
    // note belonging to a different account than the one the sidebar shows.
    const acct = $selectedNote?.account_id || $currentAccount;
    if (!acct) return;

    if (gn.kind === 'folder') {
      closeGraphInto('list');
      if ($currentAccount !== acct) currentAccount.set(acct);
      // Folder, tag and Smart Folder views are mutually exclusive, and folder
      // navigation also exits search — a "results across folders" view is
      // incoherent with "show me this folder". Same reasoning as the sidebar.
      if ($searchQuery) searchQuery.set('');
      navigateToFolder(gn.label);
      titleGraphList();
    } else if (gn.kind === 'tag') {
      closeGraphInto('list');
      if ($currentAccount !== acct) {
        currentAccount.set(acct);
        clearSelectedTags();
      }
      selectedSmartFolder.set(null);
      // Graph tag labels carry the display '#'; the store holds bare tags.
      toggleSelectedTag(gn.label.replace(/^#/, ''));
      titleGraphList();
    }
  }

  let editorEl: HTMLDivElement;
  // Bumped on every full body render so `{#key}` mounts a FRESH editor
  // element instead of reusing the old one via `innerHTML =`. WebKit's undo
  // history is a page-wide list of edit commands holding node references,
  // and `innerHTML =` neither clears it nor detaches the editor root — so a
  // stale step that re-inserts a node into the root lands in the new body.
  // Measured 2026-09-27 in scripts/webkit-editor-harness (render-undo.txt):
  // delete a line in note A, open note B, add a line, Cmd+Z twice → A's
  // deleted line appeared inside B. Against a fresh element the stale steps
  // act on the detached old root and change nothing on screen.
  let editorRenderKey = 0;
  let saveTimer: ReturnType<typeof setTimeout>;
  // True only after a REAL user edit (set in onInput, which fires on genuine
  // input events — NOT on programmatic innerHTML or the browser's re-serialize/
  // normalize of the loaded body). Gates all saves so merely viewing a note and
  // switching away can't spuriously insert-new + trash-old (which was sending
  // untouched notes' old revisions to Gmail Trash). Reset when a note loads.
  let userEdited = false;
  let editGeneration = 0;

  // The open note's permanently refused push (gotcha #14), from the row OR
  // the persisted state of its current version — the worker's refusal
  // reaches the frontend through the latter first. One rule (syncBlock) for
  // the toolbar, the metadata line and the persistence label: a refused push
  // must never read "Saved".
  $: syncBlockNow = $selectedNote ? syncBlock($selectedNote, $persistenceByNote[persistenceKey]) : null;

  // The open note's save state: one value that both the toolbar's {#if} chain
  // below branches on and the phone note PaneHeader shows in short form
  // (spec 2026-10-20 §6.1), so the two cannot disagree.
  $: saveState = $selectedNote ? shortSaveState({
    saving: $savingNoteKeys.has(persistenceKey),
    unsaved: userEdited || !!$pendingLocalEdits[persistenceKey],
    draft: !$selectedNote.uuid || $selectedNote.uuid.startsWith('tmp:'),
    // The notice says a refused push, and a retry of one: the word is held for both.
    blocked: !!syncBlockNow || !!blockedNotice,
    saved: savedStatus,
  }) : null;
  // Owned, not set: during a rotation's layout swap a second editor is alive,
  // and the one destroyed last must not wipe the live one's state.
  const saveStatePub = claimEditorSaveState();
  $: saveStatePub.set(saveState);
  onDestroy(() => saveStatePub.release());

  // uuid of the note currently rendered into editorEl. We repopulate the
  // contenteditable DOM when (a) the user switches to a different note, or
  // (b) the SAME note's body changed externally — e.g. polling picked up
  // Apple Notes' edit. Tracked separately from selectedNote.body_html so we
  // can tell "this is fresh server content" from "this is the body we wrote".
  let editorUuid: string | undefined;
  let lastRenderedBody: string | undefined;
  // Last (body, title) confirmed as pushed to Gmail. Distinct from
  // lastRenderedBody because lastRenderedBody is updated on every onInput
  // keystroke (for optimistic store sync), so it equals the live editor —
  // useless for "has anything actually changed vs server" comparisons.
  // These two ONLY move forward when a save succeeds (or on initial render
  // from cached/pulled content, which is the server's truth at that moment).
  let lastPushedBody: string | undefined;
  let lastPushedTitle: string | undefined;

  // What the BACKEND is confirmed to hold — the only honest answer to "is
  // this incoming body one we put there?", and deliberately NOT the same
  // thing as `lastPushedBody` above.
  //
  // `lastPushedBody` moves when `save_note` returns, and `save_note` is
  // local-first: it commits to SQLite and returns while the sync worker
  // pushes on a later tick. So between a local save and its push,
  // `lastPushedBody` names a body the backend has never seen. Anchoring
  // `isEcho` there meant a refresh landing in that gap (App.svelte's 10s
  // focus/folder settle reads the backend) delivered the PREVIOUS body —
  // matching neither the rendered body nor the "pushed" one — and the editor
  // announced "Edited on another device" for this device's own sync lag.
  //
  // Kept as a second variable rather than by fixing `lastPushedBody`'s
  // timing, because its other two readers genuinely want "last committed
  // LOCALLY": `hasPendingEdit` (or the editor would look dirty until a push
  // landed, blocking every re-render) and `autoSave`'s dedupe guard (or
  // type-then-undo would re-push identical content, and on Gmail every push
  // is an insert-new + trash-old).
  let lastRemoteBody: string | undefined;

  // The worker's receipt for a push it completed. Subscribed rather than
  // wired as a `$:` reaction so it cannot join the render block's dependency
  // graph: that block already re-runs on every keystroke, and giving it one
  // more input whose write it also reads is how the banner became a latch
  // with no release the first time (see `nextExternalChangeBanner`).
  onMount(() =>
    lastPushConfirmation.subscribe((confirmation) => {
      lastRemoteBody = pushedBodyAfterConfirmation({
        confirmation,
        editorUuid,
        editorAccountId,
        currentPushedBody: lastRemoteBody,
      });
    }),
  );

  // This note changed somewhere else while there was unsaved work here, so the
  // fresh content was deliberately NOT rendered (see shouldRenderExternalBody)
  // and the user needs telling. Latched: see nextExternalChangeBanner for why
  // the raise condition is an edge that cannot simply be recomputed.
  let externalChangePending = false;
  // Every body that raised (or re-raised) the banner since it last went down.
  // One can be this editor's own save, read from SQLite by a refresh after the
  // row was written and before `save_note`'s reply set `lastPushedBody` — the
  // same window `heldBackNotes` is released from in `doSaveNote`. The banner
  // latches, so the reply must take it down too, and only when EVERY body that
  // raised it is accounted for: a foreign edit arriving in the same window
  // keeps it up. Exact bytes, because the row holds exactly what was sent.
  const externalChangeBodies = new Set<string>();
  function logBanner(event: string, note: Note, flags: Record<string, boolean>) {
    const line = bannerDiagnostic({
      event, uuid: note.uuid, accountId: note.account_id, localVersion: note.local_version,
      incoming: note.body_html, lastPushedBody, lastRemoteBody, lastRenderedBody, flags,
    });
    console.log(`[jodd] ${line}`);
    void Promise.resolve(invoke('editor_diagnostic', { line })).catch(() => {});
  }
  // Per note (noteKey), the `local_version` this editor's text for it derives
  // from — what a save sends as `expectedLocalVersion`. NOT the store row's:
  // a held-back remote change replaces that row (and, after a keep-both
  // reconcile, its version) while the text on screen is still based on the
  // old one, and saving with the refreshed version made SQLite's
  // compare-and-swap accept a write over the other device's edit.
  //
  // Moves only in a pass that holds nothing back (a render, an echo of our
  // own save, a version bump that changed nothing shown — a move), and on this
  // editor's own confirmed save. Keyed per note rather than one variable
  // because `flushPendingEdit` saves the PREVIOUS note after the selection has
  // already moved on, and queued saves run later still.
  const saveBaseVersions = new Map<string, number | undefined>();
  // Per note, the BODY at the version above — what a refused or held-back save
  // is merged against (`mergeOntoRow`). Recorded only where the body is known
  // for that version: a render, this editor's own save, an append merge, a
  // copy. The version also moves on passes that know no body; then the entry
  // no longer matches and the editor keeps both, as it always did.
  const saveBaseBodies = new Map<string, { version: number | undefined; body: string }>();
  // Notes whose remote change this editor is holding back right now, with the
  // body that was held back. A save for one of these must not land on the
  // note — see `isVersionRefusal`. Per note for the same reason: the flush on a
  // note switch runs after the banner for that note has already been cleared.
  //
  // Narrower than the banner on purpose. The banner compares bytes and has a
  // known false positive (iCloud returns our own push re-encoded); it costs a
  // dismissible line. A mark here costs a conflict copy, so a change is marked
  // only when it differs in SUBSTANCE from what this device last saved or saw
  // confirmed (`sameInSubstance`).
  const heldBackNotes = new Map<string, string>();
  // The held-back version as plain lines, for "See the other version": the
  // choice the notice offers is not made blind (re-critique after #296).
  let otherVersionText: string | null = null;
  function linesOf(html: string): string {
    const doc = new DOMParser().parseFromString(html, 'text/html');
    const lines = Array.from(doc.body.childNodes).map((n) => (n.textContent ?? '').replace(/\s+$/, ''));
    return lines.join('\n').trim();
  }
  // When "Edited on another device" arrived, and whether the user has typed
  // since: until they do, or until NOTICE_READ_MS passes, the autosave does
  // not answer the notice for them (autoSaveWhenFree).
  let noticeArrivedAt = 0;
  let typedSinceNotice = false;
  const NOTICE_READ_MS = 10_000;
  // Bumped by reloadFromRemote() purely to re-run the render decision below.
  // Neither condition that button clears is reliably observable as a change:
  // DOM focus is not reactive at all, and a note that was focused but not yet
  // typed in already has lastPushedBody === lastRenderedBody, so writing them
  // assigns the same value and Svelte's safe_not_equal skips the invalidate.
  // Without this the button silently did nothing in exactly that case.
  let externalReloadNonce = 0;
  // An IME composition is open in the body (Thai and most phone keyboards
  // compose). A remote change is not rendered under one: its text is not
  // committed yet. Reset with each fresh element — a new one has none open.
  let composing = false;

  // The Note object the editor is currently bound to. Distinct from
  // $selectedNote because $selectedNote may have already changed to a NEW
  // note inside the reactive block — we need the OLD note's identity to
  // flush a pending save before the swap.
  let editorNote: Note | null = null;
  let emptyEditorEl: HTMLDivElement | undefined;
  async function closeContextNote() {
    selectedNote.set(null); // existing selection path flushes through the save chain
    await tick();
    if (!get(selectedNote)) emptyEditorEl?.focus();
  }

  // Re-render decisions:
  //   - UUID changed → user selected a different note → always re-render,
  //     but flush any pending edit for the OLD note first (or it's lost forever)
  //   - Same UUID but body changed externally (poll picked up Apple Notes' edit)
  //     → re-render, BUT only when safe (not saving, not typing)
  //   - Same UUID, body matches what we last wrote out → no re-render
  $: if ($selectedNote) {
    void externalReloadNonce; // dependency only — see its declaration
    const uuidChanged = !sameNote($selectedNote, editorNote);
    if (!uuidChanged && editorNote && editorUuid !== $selectedNote.uuid) {
      editorUuid = $selectedNote.uuid;
      editorNote = { ...editorNote, uuid: $selectedNote.uuid };
    }
    const bodyChanged = $selectedNote.body_html !== lastRenderedBody;
    // Treat ANY element inside the editor as "user is interacting" — not
    // just the editor div itself. Clicking a checkbox shifts focus to the
    // <input>; the original check (activeElement === editorEl) missed
    // that and let polls re-render the body, wiping the user's toggle.
    const activeIsInEditor =
      typeof document !== 'undefined' &&
      !!editorEl &&
      document.activeElement instanceof Node &&
      (document.activeElement === editorEl ||
        editorEl.contains(document.activeElement));
    // Broader than activeIsInEditor: catches unsaved work even when DOM
    // focus is elsewhere in the note-editing surface (e.g. the title
    // <input>, a sibling of editorEl) or transiently lost (window
    // blur/refocus). Without this, editing the title right after editing
    // the body — focus now outside editorEl, autosave still debouncing —
    // let a background poll/settle/sweep overwrite editorEl.innerHTML with
    // the stale pre-edit body, silently discarding the edit and resetting
    // WKWebView's native undo stack.
    const hasPendingEdit =
      lastRenderedBody !== lastPushedBody ||
      (typeof title === 'string' && title !== lastPushedTitle);
    const shouldRender = shouldRenderExternalBody({
      uuidChanged,
      bodyChanged,
      isSaving: $isSaving,
      activeIsInEditor,
      hasPendingEdit,
      composing,
      // Only asked when it can matter: a focused body receiving a change.
      incomingSameAsShown: activeIsInEditor && bodyChanged && !uuidChanged
        && sameInSubstance($selectedNote.body_html, lastRenderedBody),
    });
    // The render below replaces the focused element ({#key editorRenderKey}).
    // The caret goes back where it was, and focus with it, so the phone's
    // keyboard stays up — the user only sees the other device's lines arrive.
    const keepFocus = shouldRender && !uuidChanged && activeIsInEditor && !!editorEl;
    const keepCaret: CaretMark | null = keepFocus && editorEl ? markCaret(editorEl) : null;
    if (keepFocus) {
      logBanner('RENDERED-under-focus', $selectedNote, { isSaving: $isSaving, activeIsInEditor, hasPendingEdit, composing });
    }

    // P1: what arrived is another device's APPEND to text this editor already
    // has (`appendedSuffix`) — Share to Jodd's dated blocks landing while the
    // note is open, either merged into the dirty row by reconcile or pulled
    // into a clean one. Holding it back would end in a conflict copy; instead
    // the appended blocks join the end of the editor, in this same pass
    // (gotcha #28): no banner, no held-back mark, no re-render of the user's
    // text (the caret and undo stay). The next save is based on the row that
    // carried the append, so SQLite's compare-and-swap accepts it. The base is
    // what this editor last SAVED — never an older body (see `appendedSuffix`).
    // Never while this note's own save is in flight: a refresh can read that
    // save from SQLite before its reply arrives, and it too is "the last saved
    // body plus an ending" — the user's own text, which they may since have
    // deleted. That echo has its own handling (the banner's save-reply release).
    // Nor on a body already merged: the merge's own refresh, or any re-read of
    // the same row before the save lands, hands it back (equal version,
    // different body) — appending again would double it.
    const appended =
      !uuidChanged && bodyChanged && !shouldRender && !externalChangePending && editorEl
      && !get(savingNoteKeys).has(noteKey($selectedNote))
      && $selectedNote.body_html !== lastRemoteBody
        ? appendedSuffix(lastPushedBody ?? lastRemoteBody, $selectedNote.body_html)
        : null;
    if (appended !== null && editorEl) {
      const incoming = $selectedNote.body_html;
      saveBaseVersions.set(noteKey($selectedNote), $selectedNote.local_version);
      saveBaseBodies.set(noteKey($selectedNote), { version: $selectedNote.local_version, body: incoming });
      lastRemoteBody = incoming;
      editorEl.insertAdjacentHTML('beforeend', appended);
      scheduleLinkScan(); // the appended blocks may carry links
      if (hasPendingEdit) {
        onInput(); // the user's text plus the append is now the edit to save
      } else {
        // Nothing of the user's is pending: the row already IS the editor.
        lastRenderedBody = incoming;
        lastPushedBody = incoming;
        previewRev++; // the body changed without onInput: the live strip re-runs
      }
    }
    const bodyChangedHere = bodyChanged && appended === null;

    // The other half of the same decision. `shouldRender === false` here means
    // content arrived and we refused to apply it because the user is mid-edit
    // — correct, and until now silent: they went on typing against a body the
    // server had moved past, and learned about it when the reconciler minted a
    // conflict copy behind them.
    const bannerWasShown = externalChangePending;
    // Ours twice over: the body the backend confirmed, OR the body this
    // editor last committed to SQLite. A refresh answers from the cache row,
    // which holds the local save until the worker pushes it — comparing
    // against the remote alone blamed another device for that gap
    // (noteEditorLocalSaveEcho.test.ts). Neither comparison alone suffices.
    const isEcho =
      $selectedNote.body_html === lastRemoteBody ||
      $selectedNote.body_html === lastPushedBody;
    externalChangePending = nextExternalChangeBanner({
      shown: externalChangePending,
      uuidChanged,
      willRender: shouldRender,
      bodyChanged: bodyChangedHere,
      isEcho,
    });
    // Same turn as the banner (gotcha #28): the save base and the held-back
    // mark are both functions of it, and a pass landing between them would
    // save with one and not the other.
    // Marked on the pass a change ARRIVES, not on every pass while the banner
    // is latched: those passes are keystrokes, and by then the store holds the
    // editor's own text.
    const raisedBy = externalChangePending && !uuidChanged && bodyChangedHere && !isEcho
      && !externalChangeBodies.has($selectedNote.body_html);
    if (!externalChangePending) externalChangeBodies.clear();
    else if (raisedBy) externalChangeBodies.add($selectedNote.body_html);
    if (raisedBy) {
      noticeArrivedAt = Date.now();
      typedSinceNotice = false;
    }
    // Names what raised or cleared it, into jodd.log. Three conditions can hold
    // a change back, they resolve in completely different ways, and the banner
    // looks identical for all of them — and it went up falsely after five fixes
    // with its reason visible only in a console a release build does not have.
    if (raisedBy || (bannerWasShown && !externalChangePending)) {
      logBanner(
        !raisedBy ? (uuidChanged ? 'CLEARED-by-switch' : 'CLEARED-by-render') : bannerWasShown ? 'RE-RAISED' : 'RAISED',
        $selectedNote,
        { isSaving: $isSaving, activeIsInEditor, hasPendingEdit, saveInFlight: get(savingNoteKeys).has(noteKey($selectedNote)) },
      );
    }
    const selectedKey = noteKey($selectedNote);
    if (!externalChangePending) {
      heldBackNotes.delete(selectedKey);
      saveBaseVersions.set(selectedKey, $selectedNote.local_version);
      otherVersionText = null;
    } else if (
      !uuidChanged && bodyChangedHere && !isEcho &&
      !sameInSubstance($selectedNote.body_html, lastPushedBody) &&
      !sameInSubstance($selectedNote.body_html, lastRemoteBody)
    ) {
      heldBackNotes.set(selectedKey, $selectedNote.body_html);
      otherVersionText = linesOf($selectedNote.body_html);
    }

    if (shouldRender) {
      // FLUSH then clear — never just clear. If we're switching away from a
      // note that has a pending unsaved edit, the user's typing only exists
      // in DOM/title-variable; canceling the autosave timer without firing
      // a save would silently discard it. Capture the previous note's
      // identity + current editor contents and fire a save in the background.
      if (uuidChanged && editorNote && editorEl) {
        const prevBody = wrapBody(editorEl.innerHTML);
        flushPendingEdit(editorNote, title, prevBody);
        // If the previous note was an untouched tmp: blank (default title,
        // no real body content), drop it from the notes array. Otherwise
        // every `+` click without typing leaves a permanent ghost row in
        // the sidebar, which is how 8 real notes became 15 visible rows.
        if (
          editorNote.uuid?.startsWith('tmp:') &&
          title === 'New Note'
        ) {
          const inner = prevBody.match(/<body[^>]*>([\s\S]*)<\/body>/i)?.[1] ?? '';
          const stripped = inner.replace(/<[^>]*>/g, '').replace(/\s|&nbsp;/g, '');
          if (stripped === '') {
            const dropNote = editorNote;
            notes.update((ns) => ns.filter((n) => !sameNote(n, dropNote)));
          }
        }
      }
      clearTimeout(saveTimer);
      if (uuidChanged) {
        // Invalidate before the deferred DOM refresh: no previous account's evidence
        // may appear beneath the new title while its local read is pending.
        citeSeq++; connSeq++;
        citations = []; connections = { outgoing: [], backlinks: [] };
        // Same turn for the link router: no previous note's chip, preview or
        // late resolve survives into this one.
        linkCtrl.resetOnNoteSwitch();
        resetHighlightBudget();
        // The previous note's tags must not reach the metadata line's #N (or
        // the tag row) for the pass before the tick below re-reads them.
        bodyTags = [];
        citationsLoading = false; citationsFailed = false; citationsSettled = false;
        // "Saved as a separate copy" is about the note it was shown on; it
        // goes with that note's identity, in this same turn (gotcha #28).
        conflictCopyNotice = null;
      }
      editorNote = $selectedNote;
      editorUuid = $selectedNote.uuid;
      title = typeof $selectedNote.title === 'string' ? $selectedNote.title : '';
      // Defer innerHTML until after Svelte's DOM update (bind:this timing).
      const targetUuid = $selectedNote.uuid;
      const targetBody = $selectedNote.body_html;
      const targetAccount = $selectedNote.account_id ?? $currentAccount;
      const targetId = $selectedNote.id;
      // `.editor-body` is its own scroll container, and the fresh element below
      // starts at 0. A same-note render is a refresh (on Gmail, every push reads
      // back as new bytes), so it must land where the user was reading — or the
      // note jumps to the top a few seconds after they type at the bottom.
      const keepScrollTop = !uuidChanged && editorEl ? editorEl.scrollTop : 0;

      // Baselines move WITH the identity, synchronously — never on the other
      // side of the tick. Only `editorEl.innerHTML` needs the DOM (bind:this
      // timing); these three are pure functions of `targetBody`, which is in
      // hand already.
      //
      // Deferring them split one state change across two turns: `editorUuid`
      // updated now, the baselines a microtask later. Any reactive pass in the
      // gap saw `uuidChanged` false (so the banner was not cleared),
      // `bodyChanged` true and `isEcho` false against the PREVIOUS note's body
      // — and "Edited on another device" latched with no other device in
      // existence. Measured live 2026-09-05: a 266-byte note compared against
      // a 383-byte body belonging to the note viewed before it.
      //
      // The gap needs no external trigger, which is why it fired on every
      // open: `title = …` immediately below is itself a reactive write, so the
      // block re-enters on its own before a deferred assignment could land.
      lastRenderedBody = targetBody;
      // Initial render = the server's confirmed state for this note.
      // Anchor the "did anything change since push?" comparison here.
      const pendingDraft = get(pendingLocalEdits)[noteKey($selectedNote)];
      lastPushedBody = pendingDraft ? undefined : targetBody;
      // A draft is not the row at this version, so it is no base to merge on.
      if (pendingDraft) saveBaseBodies.delete(noteKey($selectedNote));
      else saveBaseBodies.set(noteKey($selectedNote), { version: $selectedNote.local_version, body: targetBody });
      lastPushedTitle = pendingDraft ? undefined : title;
      // The body being rendered came from a read, so it is also the
      // backend's state as of now — the anchor for a note whose push
      // predates this editor ever opening it.
      lastRemoteBody = targetBody;
      // Fresh note loaded — no pending user edit yet. Critical: prevents a
      // view-then-switch from being treated as an edit (see flushPendingEdit).
      userEdited = !!pendingDraft;
      // A fresh element for the new body (see editorRenderKey), and nothing
      // that points into the old one survives it.
      editorRenderKey++;
      // A body replaced from outside (a pull, another device) is a new query
      // on a view note: the live strip re-runs, not only on typing (gotcha #6).
      previewRev++;
      composing = false;
      lastTrigger = null;
      closeHashtagPicker();
      closePropertyPicker();
      closeFixIt();
      bodyRenderedKey = null;

      tick().then(() => {
        if (editorEl && sameNote(editorNote, { account_id: targetAccount, uuid: targetUuid })) {
          editorEl.innerHTML = extractBody(targetBody);
          if (keepScrollTop) editorEl.scrollTop = keepScrollTop;
          if (keepFocus) {
            if (keepCaret) restoreCaret(editorEl, keepCaret);
            else editorEl.focus({ preventScroll: true });
          }
          scheduleLinkScan(); // the new body's links
          refreshBodyTags(); // chips reflect the freshly-loaded note's #hashtags
          bodyRenderedKey = noteKey({ account_id: targetAccount, uuid: targetUuid });
          applyHandedOffTagEdits(); // a rotation's queued tag edits, if any
          refreshConnections(); // backlinks / outgoing links for this note
          refreshCitations(); // URLs this note cites
          // Render inline images + run the stale-body safety net. Called
          // unconditionally (not gated on cid in body) so a stale body with no
          // refs but stored attachments is detected and healed.
          if (targetAccount) {
            hydrateAttachments(targetUuid, targetAccount, targetId);
          }
        }
      });
    }
  } else {
    // No note selected → flush any pending edit before clearing state
    conflictCopyNotice = null;
    if (editorNote && editorEl) {
      flushPendingEdit(editorNote, title, wrapBody(editorEl.innerHTML));
    }
    clearTimeout(saveTimer);
    citeSeq++; connSeq++;
    citations = []; connections = { outgoing: [], backlinks: [] };
    citationsLoading = false; citationsFailed = false; citationsSettled = false;
    linkCtrl.resetOnNoteSwitch();
    resetHighlightBudget();
    editorNote = null;
    editorUuid = undefined;
    lastRenderedBody = undefined;
  }

  // Fire-and-forget save with an explicit note identity (not $selectedNote).
  // Called when the user switches notes before the debounced autosave fires —
  // the captured `note` parameter carries the previous note's id/uuid/label
  // so the save targets the right Gmail message, not whichever note is
  // currently selected after the swap.
  // Destroyed with an autosave pending — typing within 1.5 s of a rotation
  // (App mounts a separate editor per layout) or of the phone's Back from the
  // note pane. The timer used to outlive the editor and fire autoSave on it
  // later, saving this editor's body and title into whatever `$selectedNote`
  // was by then: another note, if the user had opened one (found 2026-10-21).
  // Save the pending edit now, against this editor's own note, as a note
  // switch does; flushPendingEdit skips a note nobody edited.
  onDestroy(() => {
    clearTimeout(saveTimer);
    if (editorNote && editorEl) flushPendingEdit(editorNote, title, wrapBody(editorEl.innerHTML));
  });

  // Windows' updater ends the process with exit(0): neither a note switch nor
  // onDestroy runs, so an edit inside the 1.5 s autosave debounce would be
  // lost. The updater asks for it here and waits until it is in SQLite, and
  // refuses to install if it could not be saved (spec 2026-11-11 §6).
  onMount(() =>
    registerEditorFlush(async () => {
      clearTimeout(saveTimer);
      const saved = editorNote && editorEl ? flushPendingEdit(editorNote, title, wrapBody(editorEl.innerHTML)) : null;
      if (saved) {
        if (!(await saved)) throw new Error('the save did not go through');
      } else {
        // An autosave may already be on its way; let it land.
        await savePromiseChain;
      }
    }),
  );

  // TaskPane direct task mutations (spec 2026-11-30 §4): flush any unsaved
  // keystrokes on the open note first, then accept the saved echo in sync so
  // the editor reflects the toggled/rescheduled task without raising a false
  // "Edited on another device" notice (gotcha #6 & #41).
  onMount(() =>
    registerEditorTaskBridge({
      async flushIfOpen(accountId, uuid) {
        if (!editorNote || !sameNote(editorNote, { account_id: accountId, uuid })) return;
        clearTimeout(saveTimer);
        const saved = editorEl ? flushPendingEdit(editorNote, title, wrapBody(editorEl.innerHTML)) : null;
        if (saved) await saved;
        else await savePromiseChain;
      },
      applySavedNote(accountId, saved) {
        const cur = get(selectedNote);
        if (!cur || !sameNote(cur, { account_id: accountId, uuid: saved.uuid })) return;
        const nextNote: Note = {
          ...cur,
          id: saved.id || cur.id,
          date: saved.date || cur.date,
          body_html: saved.body_html,
          local_version: saved.local_version,
        };
        if (editorNote && sameNote(editorNote, nextNote)) {
          const key = noteKey(nextNote);
          const keepScrollTop = editorEl ? editorEl.scrollTop : 0;
          editorNote = nextNote;
          lastRenderedBody = saved.body_html;
          lastPushedBody = saved.body_html;
          lastRemoteBody = saved.body_html;
          saveBaseVersions.set(key, saved.local_version);
          saveBaseBodies.set(key, { version: saved.local_version, body: saved.body_html });
          externalChangePending = false;
          externalChangeBodies.clear();
          heldBackNotes.delete(key);
          otherVersionText = null;
          userEdited = false;
          editorRenderKey++;
          previewRev++;
          const targetUuid = saved.uuid;
          const targetBody = saved.body_html;
          const targetId = nextNote.id;
          void tick().then(() => {
            if (editorEl && sameNote(editorNote, { account_id: accountId, uuid: targetUuid })) {
              editorEl.innerHTML = extractBody(targetBody);
              if (keepScrollTop) editorEl.scrollTop = keepScrollTop;
              scheduleLinkScan();
              refreshBodyTags();
              bodyRenderedKey = noteKey({ account_id: accountId, uuid: targetUuid });
              hydrateAttachments(targetUuid, accountId, targetId);
            }
          });
        }
        selectedNote.set(nextNote);
      },
    }),
  );

  // Returns the save it started — resolving to whether it landed — or null
  // when there was nothing to save. Most callers don't wait; the updater's
  // flush (editorFlush.ts) does.
  function flushPendingEdit(note: Note, noteTitle: string, bodyHtml: string): Promise<boolean> | null {
    if (deletingNotes.has(noteKey(note))) return null;
    // No genuine user edit on this note → never save. Without this, the
    // browser's innerHTML re-serialization (attribute order, whitespace,
    // entities) makes a merely-VIEWED note's body differ from lastPushedBody,
    // which the string compare below reads as a change → spurious insert-new +
    // trash-old → the untouched note's old revision lands in Gmail Trash.
    if (!userEdited) return null;
    // Skip if nothing has changed since the last confirmed push (same logic
    // as autoSave). Compare against lastPushedBody/Title, NOT lastRenderedBody
    // — lastRenderedBody moves on every keystroke (see autoSave for the full
    // reasoning).
    if (bodyHtml === lastPushedBody && noteTitle === lastPushedTitle) return null;
    // Skip if this is an untouched brand-new note (tmp: UUID, default title,
    // no real body content). The wrap-on-flush adds a style attribute that
    // makes the string compare above false-positive — without this guard,
    // clicking + and then clicking another note saves a blank "New Note"
    // to Gmail. We use the tmp: prefix as proof the note has never been
    // persisted; for real notes we always honor the user's edits (even
    // emptying them deliberately).
    if (note.uuid?.startsWith('tmp:') && noteTitle === 'New Note') {
      const inner = bodyHtml.match(/<body[^>]*>([\s\S]*)<\/body>/i)?.[1] ?? '';
      const stripped = inner.replace(/<[^>]*>/g, '').replace(/\s|&nbsp;/g, '');
      if (stripped === '') return null;
    }
    // The same data-loss guard as autoSave. A refused edit is not left in the
    // list either: onInput already copied it there and into the pending
    // drafts, and reopening the note would render it with no baseline to
    // measure the next save against. Put back what the backend confirmed.
    const shrink = measureShrink(lastPushedBody, bodyHtml);
    if (shrink) {
      const confirmed = { body_html: lastPushedBody!, title: lastPushedTitle ?? note.title };
      refuseShrink(note, confirmed.title, shrink, 'leaving');
      const restore = (n: Note) => (sameNote(n, note) ? { ...n, ...confirmed } : n);
      notes.update((ns) => ns.map(restore));
      selectedNote.update((n) => (n ? restore(n) : n));
      pendingLocalEdits.update((m) => {
        const next = { ...m };
        delete next[noteKey(note)];
        return next;
      });
      return Promise.resolve(false);
    }
    // Don't block the swap. Save runs concurrently with the new note rendering.
    return saveNote(note, noteTitle, bodyHtml).catch((e) => {
      error.set(failureText('save your last edit', e));
      return false;
    });
  }

  // Includes content an older build stranded after `</html>` (gotcha #37):
  // otherwise the editor hides it and its next save drops it.
  function extractBody(html: string): string {
    return bodyContent(html);
  }

  // Every save goes through here, so the editor's own CSS variables that
  // WebKit copies onto merged lines never reach the note (editorStyleLeaks.ts).
  function wrapBody(inner: string): string {
    return `<html><head></head><body style="overflow-wrap: break-word; -webkit-nbsp-mode: space; line-break: after-white-space;">${imgsToObjects(stripLeakedEditorStyles(inner))}</body></html>`;
  }

  // What the cache holds as attachments for one note, read by
  // hydrateAttachments; `key` is that note's noteKey.
  let attachmentSize: AttachmentSize | null = null;
  const healedAttachmentNotes = new Set<string>();
  const attachmentHost = {
    getEditorEl: () => editorEl,
    getEditorNote: () => editorNote,
    isEditable: () => editable,
    getAttachmentSize: () => attachmentSize,
    setAttachmentSize: (s: AttachmentSize | null) => { attachmentSize = s; },
    onInput: () => onInput(),
  };

  function hydrateAttachments(uuid: string, accountId: string, noteId: string) {
    return hydrateNoteAttachments(uuid, accountId, noteId, attachmentHost, healedAttachmentNotes);
  }

  let attachInputEl: HTMLInputElement | undefined;
  $: canAttach = $selectedNote ? canWrite($capabilitiesByAccount[$selectedNote.account_id ?? ''], 'attachments') : false;

  function attachFile(file: File): Promise<void> {
    return attachNoteFile(file, attachmentHost);
  }

  function openAttachPicker(): void {
    if (!canAttach) {
      error.set("This account can't accept attachments in Jodd.");
      return;
    }
    attachInputEl?.click();
  }

  function onAttachPicked(e: Event): void {
    const input = e.currentTarget as HTMLInputElement;
    const files = input.files;
    if (files) {
      for (const f of Array.from(files)) void attachFile(f);
    }
    input.value = '';
  }

  function openAttachmentChip(cid: string): Promise<void> {
    return openNoteAttachmentChip(cid, attachmentHost);
  }

  // Bumped on every body input and every body that arrives from outside (a
  // render or a merged append): the view note's live strip watches it.
  let previewRev = 0;
  function onInput(e?: Event) {
    // Typing on after "Edited on another device" appeared: the user has seen
    // it and carries on, so the autosave may answer it (autoSaveWhenFree).
    if (externalChangePending) typedSinceNotice = true;
    // The user's own edit invalidates the offsets Replace remembered; Replace's
    // own edits are what it is remembering.
    findCtrl.onUserEdit();
    closeLinkChip(); // typing closes the link chip
    scheduleLinkScan(); // links follow the text, one scan per frame
    ++editGeneration;
    previewRev++; // the live strip on a view note re-runs (debounced there)
    userEdited = true;
    // Defer markdown-trigger detection by a frame: under accessibility-API
    // text input (e.g. computer-use 'type'), the input event fires BEFORE
    // WebKit finishes updating the DOM, so reading textContent/cursor offset
    // immediately would see stale state. requestAnimationFrame guarantees the
    // browser has painted before we read.
    const inputEvt = e as InputEvent | undefined;
    requestAnimationFrame(() => {
      if (!editorEl) return;
      const applied = applyTriggerAtCaret(editorEl, inputEvt);
      if (applied) lastTrigger = applied;
    });
    if (editorEl) ensureCheckboxesNotEditable(editorEl);
    refreshBodyTags(); // keep chip row in sync as #hashtags are typed/edited
    detectLinkPicker(); // open the [[ note-link autocomplete when relevant
    detectHashtagPicker(); // and the # tag autocomplete (after: [[ wins)
    detectPropertyPicker(); // and the key / value / date pickers (after: # wins)
    closeFixIt(); // typing closes a fix-it offer; a click or caret key re-offers it
    clearTimeout(saveTimer);
    saveTimer = setTimeout(autoSaveWhenFree, 1500);

    // Optimistic store update: reflect the live edit in the note list immediately
    // (title chip, body preview) without waiting for the 1.5s autosave debounce.
    // The actual Gmail save still goes through autoSave; this just keeps the
    // user-visible store in sync with what they're typing.
    //
    // We update lastRenderedBody to the same value we're putting in the store,
    // so the editor's re-render reactive block doesn't see this as an "external
    // change" and try to re-render (which would destroy the cursor).
    if ($selectedNote && editorEl) {
      const liveBody = wrapBody(editorEl.innerHTML);
      const liveTitle = typeof title === 'string' ? title : '';
      // Skip if nothing actually changed since last render.
      if (liveBody === lastRenderedBody && liveTitle === $selectedNote.title) return;
      const updated: Note = {
        ...$selectedNote,
        title: liveTitle,
        body_html: liveBody,
      };
      pendingLocalEdits.update(m => ({ ...m, [noteKey(updated)]: { title: liveTitle, body_html: liveBody } }));
      lastRenderedBody = liveBody;
      notes.update((ns) => {
        const idx = ns.findIndex((n) => sameNote(n, updated));
        if (idx >= 0) ns[idx] = updated;
        return ns;
      });
      selectedNote.set(updated);
    }
  }

  // True when the title starts with an orphaned combining mark (e.g. a lone
  // Thai sara-uee, U+0E37) — a character that renders BLANK in Jodd on Windows
  // (WebView2) while iCloud shows it as a dotted circle plus the mark. The user
  // cannot see it to delete it, so the banner below surfaces it (rendered the
  // way iOS does) with a one-click remove. See src/lib/textDisplay.ts.
  $: titleHasOrphanMark = startsWithOrphanCombiningMark(typeof title === 'string' ? title : '');

  // Strips the leading orphaned combining marks — an EXPLICIT user action
  // (never silent), then persists through the ordinary input/save path.
  function removeLeadingOrphanMarks() {
    if (typeof title !== 'string') return;
    title = title.replace(/^\p{M}+/u, '');
    onInput();
  }

  // A fresh draft's title is the stand-in "New Note", not the user's text —
  // but it stays the stored default: the untouched-draft guards (flush, the
  // ghost-row drop, isEmptyDraft) and every backend's title round trip
  // (gotchas #11 / #17 / #27) count on a non-empty title. So while the note
  // is an untouched draft, focusing the title selects it and typing replaces
  // it (live pass 2026-10-21: typing appended — "New Live pass…").
  function titleIsDraftDefault(): boolean {
    return !!$selectedNote?.uuid?.startsWith('tmp:') && title === 'New Note';
  }
  // A touch tap focuses the field and only then places the caret where the
  // finger was (its click), which would undo the focus's selection: the first
  // click after such a focus selects again.
  let reselectTitleOnClick = false;
  function onTitleFocus() {
    if (!titleIsDraftDefault() || !titleEl) return;
    titleEl.select();
    reselectTitleOnClick = true;
  }
  function onTitleClick() {
    if (!reselectTitleOnClick) return;
    reselectTitleOnClick = false;
    if (titleIsDraftDefault()) titleEl?.select();
  }

  function onTitleKeydown(e: KeyboardEvent) {
    reselectTitleOnClick = false;
    if (e.key === 'Enter') {
      e.preventDefault();
      editorEl?.focus();
    }
    // DO NOT call onInput() here. The title input already has `oninput={onInput}`
    // which fires only when the *value* actually changes. Calling onInput from
    // keydown would schedule autosave on every key — including navigation keys
    // (Tab, arrows, Esc) and modifier shortcuts (Cmd+C etc) that don't change
    // the value but would still trigger a save 1.5s later. That was the silent
    // path that allowed an empty-editor autosave to fire without any real edit.
  }

  // The title is a textarea (so it wraps) holding one line. A soft
  // keyboard's Enter may arrive as a line-break input rather than a keydown.
  function onTitleBeforeInput(e: InputEvent) {
    if (e.inputType === 'insertLineBreak' || e.inputType === 'insertParagraph') {
      e.preventDefault();
      reselectTitleOnClick = false;
      editorEl?.focus();
    }
  }
  function onTitleInput(e: Event) {
    const el = e.currentTarget as HTMLTextAreaElement;
    if (/[\r\n]/.test(el.value)) {
      el.value = el.value.replace(/\r\n|\r|\n/g, ' ');
      title = el.value;
    }
    fitTitle();
    onInput();
  }

  // `field-sizing: content` grows the title with its text. A webview without
  // it (macOS WebKit before Safari 26) would keep a rows=1 textarea one line
  // tall and hide the rest, so there the height follows scrollHeight: on
  // input, when the note's title is set, and when the width changes.
  const titleSizesItself =
    typeof CSS !== 'undefined' && typeof CSS.supports === 'function' && CSS.supports('field-sizing', 'content');
  function fitTitle() {
    const el = titleEl;
    if (titleSizesItself || !el) return;
    const cs = getComputedStyle(el);
    const pad = (parseFloat(cs.paddingTop) || 0) + (parseFloat(cs.paddingBottom) || 0);
    el.style.height = 'auto';
    el.style.height = `${Math.max(el.scrollHeight - pad, 0)}px`;
  }
  $: refitTitle(titleEl, title);
  function refitTitle(..._deps: unknown[]) {
    if (!titleSizesItself) void tick().then(fitTitle);
  }
  let titleWidth = 0;
  let titleResize: ResizeObserver | null = null;
  $: if (titleEl && !titleSizesItself && !titleResize && typeof ResizeObserver !== 'undefined') {
    titleResize = new ResizeObserver(() => {
      const w = titleEl?.clientWidth ?? 0;
      if (w === titleWidth) return;
      titleWidth = w;
      fitTitle();
    });
    titleResize.observe(titleEl);
  }
  onDestroy(() => titleResize?.disconnect());

  // The debounced autosave waits while the user is answering "Edited on
  // another device": the notice is new and they have not typed since (up to
  // NOTICE_READ_MS), the Use-other-version dialog is open, or keyboard focus
  // is on the notice. Saving then would merge or fork the note under the
  // question and pull the dialog away (~1.3s after it opened, focus dropped
  // to <body> — re-critique after #293). Only the timer waits: every explicit
  // flush (switching notes, closing) still calls autoSave directly, so typing
  // is never held back from SQLite by this.
  function autoSaveWhenFree() {
    // Also while the notice is new and the user has not typed since it
    // appeared: reading it is not an answer, and the question used to settle
    // itself ~1.5s after the last keystroke (re-critique after #294–#296).
    // Bounded, so the edits still reach SQLite if they simply walk away.
    const reading = externalChangePending && !typedSinceNotice && Date.now() - noticeArrivedAt < NOTICE_READ_MS;
    const answering = reading || confirmUseOther || (!!externalNoticeEl && !!document.activeElement && externalNoticeEl.contains(document.activeElement));
    if (answering) {
      clearTimeout(saveTimer);
      saveTimer = setTimeout(autoSaveWhenFree, 1500);
      return;
    }
    void autoSave();
  }

  // Says which note a refused save was for, and leaves the counts in the
  // console: the refused body is kept nowhere, so this is all there is to
  // trace a refusal by (one on 2026-11-22 could not be traced at all).
  function refuseShrink(note: Note, shownTitle: string, shrink: Shrink, path: ShrinkPath) {
    error.set(shrinkRefusalText(shrink, shownTitle, path));
    console.warn('[jodd] save refused: it would remove most of the note', {
      uuid: note.uuid, account_id: note.account_id, title: shownTitle, path, ...shrink,
    });
  }

  async function autoSave() {
    if (!$selectedNote) return;
    const bodyHtml = wrapBody(editorEl?.innerHTML || '');

    // Skip if nothing has changed since the LAST CONFIRMED PUSH to Gmail.
    // The 1.5s debounce reschedules on every keystroke, so type+delete leaves
    // a save pending with byte-identical content; without this guard Jodd
    // would insert a new Gmail message + trash the prior one for zero net
    // change. Compare against lastPushedBody/lastPushedTitle (server truth),
    // NOT lastRenderedBody — that one tracks the live editor and would
    // always equal `bodyHtml`, falsely skipping legitimate edits.
    const titleStr = typeof title === 'string' ? title : '';
    if (bodyHtml === lastPushedBody && titleStr === lastPushedTitle) {
      acknowledgeLocalEdit({ ...$selectedNote, title: titleStr, body_html: bodyHtml });
      userEdited = false;
      return;
    }

    // ─── Data-loss guard ────────────────────────────────────────────────
    // Measured against what the backend last confirmed, never against
    // $selectedNote: onInput already put the live body there, so that
    // compare could not see a wipe (shrinkGuard.ts has the history).
    const shrink = measureShrink(lastPushedBody, bodyHtml);
    if (shrink) {
      refuseShrink($selectedNote, titleStr || $selectedNote.title, shrink, 'autosave');
      return;
    }
    // ────────────────────────────────────────────────────────────────────

    const target = $selectedNote;
    const generation = editGeneration;
    const ok = await saveNote(target, title, bodyHtml);
    // Only clear the pending-edit flag on a CONFIRMED save. A rejected save
    // (a real conflict, or a stale-version false conflict) must leave
    // userEdited true so a later flush/autosave retries instead of treating
    // a failed write as if it had landed — otherwise the edit is silently
    // lost the moment the user navigates away without typing again.
    if (ok && sameNote(get(selectedNote), target) && generation === editGeneration) {
      userEdited = false;
      refreshConnections(); // [[links]] just saved → refresh the graph panel
      refreshCitations(); // URLs just saved → refresh the sources panel
    }
  }

  // saveNote takes an explicit Note parameter rather than reading
  // $selectedNote inline. This matters for two paths:
  //   1) autoSave passes $selectedNote (current note being edited)
  //   2) flushPendingEdit passes the PREVIOUS note (already off-screen because
  //      the user just clicked a different note) — we must save against THAT
  //      identity, not the currently-selected one
  // Serialize all saves through a single Promise chain so multiple in-flight
  // autosaves can't race. Each save sees the previous one's resolved Gmail id
  // (via the updated store) before deciding what to trash — eliminating the
  // "every save tracks the same stale OLD id and orphans the previous NEW id"
  // failure mode that was causing dozens of duplicate messages to accumulate.
  let savePromiseChain: Promise<unknown> = Promise.resolve();

  // Returns whether the save actually landed. Callers that need to know
  // whether it's safe to treat the edit as flushed (autoSave clearing
  // userEdited) must check this instead of assuming a resolved promise
  // means success — doSaveNote deliberately never rejects (it catches
  // internally so one failed save doesn't break the chain for the next
  // queued save), so "didn't throw" is NOT the same as "succeeded".
  function saveNote(note: Note, noteTitle: string, bodyHtml: string): Promise<boolean> {
    const epoch = deletionEpoch(note);
    const next = savePromiseChain
      .catch(() => {}) // previous failure doesn't block this one
      .then(() => deletionEpoch(note) === epoch ? doSaveNote(note, noteTitle, bodyHtml) : false);
    savePromiseChain = next.catch(() => {});
    return next;
  }

  // A save handed the wrong shape is a bug in Jodd, not the user's doing:
  // say so, and keep the shape in the details for the report.
  const SAVE_BUG = "Couldn't save this note because of a problem inside Jodd. The details below help fix it.";

  async function doSaveNote(note: Note, noteTitle: string, bodyHtml: string): Promise<boolean> {
    // Defensive: if any of these are the wrong type, Tauri's serde rejects
    // the invoke with a cryptic "invalid type: map, expected a string" that
    // tells us nothing about which value was wrong. Catch it here with a
    // useful message so we can diagnose.
    if (typeof noteTitle !== 'string') {
      const sample = (() => { try { return JSON.stringify(noteTitle).slice(0, 200); } catch { return String(noteTitle); } })();
      error.set(`${SAVE_BUG}\n${DETAIL_PREFIX}noteTitle is ${typeof noteTitle}, expected string. Value: ${sample}`);
      console.error('saveNote: noteTitle bad type', noteTitle);
      return false;
    }
    if (typeof bodyHtml !== 'string') {
      const sample = (() => { try { return JSON.stringify(bodyHtml).slice(0, 200); } catch { return String(bodyHtml); } })();
      error.set(`${SAVE_BUG}\n${DETAIL_PREFIX}bodyHtml is ${typeof bodyHtml}, expected string. Value: ${sample}`);
      console.error('saveNote: bodyHtml bad type', bodyHtml);
      return false;
    }
    if (!note || typeof note !== 'object') {
      error.set(`${SAVE_BUG}\n${DETAIL_PREFIX}note is ${typeof note}, expected object`);
      console.error('saveNote: note bad type', note);
      return false;
    }

    // Re-read the latest note from the store. If a previous queued save
    // updated this note's Gmail id, we want to use the freshest id — not
    // the one captured when this save was queued. Without this re-read,
    // the queue serialization helps but the second save still tracks the
    // stale id that the first save just replaced.
    note = { ...note, uuid: canonicalNote(note).uuid };
    const cur = get(selectedNote);
    if (cur && sameNote(cur, note)) {
      note = {
        ...note,
        id: cur.id,
        x_mail_created_date: cur.x_mail_created_date ?? note.x_mail_created_date,
        // Repair local_version too, not just id — a queued second autosave
        // must CAS against the version the FIRST save just landed, not the
        // pre-first-save snapshot it was queued with. Without this, save #2
        // sends a stale expectedLocalVersion and gets a false conflict
        // against this app's own prior save, not a real external writer.
        local_version: cur.local_version ?? note.local_version,
      };
    } else {
      const fromArr = get(notes).find((n) => sameNote(n, note));
      if (fromArr) {
        note = {
          ...note,
          id: fromArr.id,
          x_mail_created_date: fromArr.x_mail_created_date ?? note.x_mail_created_date,
          local_version: fromArr.local_version ?? note.local_version,
        };
      }
    }
    // …but the version the TEXT derives from, when this editor knows it. The
    // store row can already be a remote change the editor held back, and its
    // version is the one thing the compare-and-swap below must not be handed.
    // The queued-second-autosave case above still holds: a confirmed save
    // advances this entry before the next queued save reads it.
    if (saveBaseVersions.has(noteKey(note))) {
      note = { ...note, local_version: saveBaseVersions.get(noteKey(note)) };
    }

    const savingEpoch = deletionEpoch(note);
    const savingKey = noteKey(note);
    savingNoteKeys.update(s => new Set([...s, savingKey]));
    isSaving.set(true);
    error.set(null);
    try {
      const existingGmailId = note.id || null;
      // A `tmp:` prefix marks a client-side temporary uuid for a brand-new
      // note that has never been saved. Strip it before sending — Rust
      // generates a real Apple-format UUID when existing_uuid is empty.
      const existingUuid = note.uuid && !note.uuid.startsWith('tmp:') ? note.uuid : null;
      const tmpUuidToReplace = note.uuid && note.uuid.startsWith('tmp:') ? note.uuid : null;
      const existingXMailCreatedDate = note.x_mail_created_date || null;
      const label = note.label || 'Notes';

      const noteAcct = note.account_id ?? null;
      const curAcct = get(currentAccount);
      const accountId = noteAcct || curAcct;
      if (typeof accountId !== 'string' || accountId.length === 0) {
        error.set(
          `Couldn't save this note: Jodd doesn't know which account it belongs to.\n${DETAIL_PREFIX}note.account_id=${JSON.stringify(noteAcct)}, currentAccount=${JSON.stringify(curAcct)}`,
        );
        return false;
      }

      const send = (body: string, version: number | null | undefined) =>
        invoke<{ id: string; uuid: string; local_version: number }>('save_note', {
          accountId,
          title: noteTitle,
          bodyHtml: body,
          existingGmailId,
          existingUuid,
          existingXMailCreatedDate,
          label,
          // Only meaningful when editing an existing note — a brand-new note
          // (no existingUuid yet) has no prior version to guard against.
          expectedLocalVersion: existingUuid ? (version ?? null) : null,
        });
      let sendVersion = note.local_version;
      // Never write held-back text over the note as it is — see
      // `isVersionRefusal`. It merges with the row when the row only added
      // lines (`mergeOntoRow`), and otherwise keeps both.
      if (existingUuid && heldBackNotes.has(savingKey)) {
        const m = await mergeOntoRow(note, noteTitle, bodyHtml, accountId);
        if (m === 'stale') return false;
        if (!m) return await saveAsConflictCopy(note, noteTitle, bodyHtml, accountId, label);
        ({ body: bodyHtml, version: sendVersion } = m);
      }
      let saved!: { id: string; uuid: string; local_version: number };
      // One merge per save: a row that moves again while it is being saved
      // keeps both rather than chase it.
      for (let attempt = 0; ; attempt++) {
        try {
          saved = await send(bodyHtml, sendVersion);
          break;
        } catch (e) {
          if (!(existingUuid && isVersionRefusal(e))) throw e;
          const m = attempt === 0 ? await mergeOntoRow(note, noteTitle, bodyHtml, accountId) : null;
          if (m === 'stale') return false;
          if (!m) return await saveAsConflictCopy(note, noteTitle, bodyHtml, accountId, label);
          ({ body: bodyHtml, version: sendVersion } = m);
        }
      }

      if (deletionEpoch(note) !== savingEpoch) return true;
      rekeyNoteStores(accountId, note.uuid, saved.uuid);
      const savedKey = noteKey({ account_id: accountId, uuid: saved.uuid });
      saveBaseVersions.set(savedKey, saved.local_version);
      saveBaseBodies.set(savedKey, { version: saved.local_version, body: bodyHtml });
      // A change held back while THIS save was in flight can be this save, read
      // from SQLite before its reply arrived. Now that it has, it is ours.
      if (sameInSubstance(heldBackNotes.get(savedKey), bodyHtml)) heldBackNotes.delete(savedKey);
      // The banner is the other half of that decision — see `externalChangeBodies`.
      const shown = get(selectedNote);
      if (externalChangePending && shown && sameNote(shown, note) && externalChangeBodies.delete(bodyHtml)) {
        const released = externalChangeBodies.size === 0;
        logBanner(released ? 'RELEASED-by-save-reply' : 'KEPT-after-save-reply', { ...shown, body_html: bodyHtml }, { othersPending: !released });
        if (released) externalChangePending = false;
      }
      const updatedNote: Note = {
        ...note,
        id: saved.id,
        uuid: saved.uuid,
        title: noteTitle,
        body_html: bodyHtml,
        date: new Date().toISOString(),
        label,
        x_mail_created_date: existingXMailCreatedDate,
        account_id: accountId,
        local_version: saved.local_version,
      };

      const live = get(selectedNote);
      acknowledgeLocalEdit(updatedNote);
      // A closed note can still have a newer queued draft. Advancing the saved
      // identity/version must not replace that draft with an older acknowledgement:
      // the following serialized write may fail and the user must be able to reopen
      // their latest text. The account-qualified draft map also follows UUID aliases.
      const pendingDraft = get(pendingLocalEdits)[noteKey(updatedNote)];
      const visibleNote = live && sameNote(live, updatedNote)
        ? { ...updatedNote, title: live.title, body_html: live.body_html }
        : pendingDraft ? { ...updatedNote, ...pendingDraft } : updatedNote;
      recordLocalSave(updatedNote);
      void refreshNotePersistence(updatedNote);
      notes.update(ns => {
        // Match on the uuid we SENT as well as the one we got back, because
        // those two differ whenever Rust resolved the save onto a different
        // row than the one we addressed. Two cases, one rule:
        //
        //  - First save of a new note: we sent a tmp: uuid, Rust minted a
        //    real one.
        //  - A note the worker REKEYED: the backend assigned the identity at
        //    create time (Exchange's internetMessageId), so the row moved to
        //    a new PRIMARY KEY while this editor kept the old uuid. Rust
        //    follows its forwarding address and echoes the note's CURRENT
        //    uuid — see `save_note_db` in lib.rs.
        //
        // Matching only on `saved.uuid` misses both, so the note falls to
        // the `else` below and is PREPENDED: the same note twice in the
        // list, one entry stuck at a uuid that no longer exists.
        const isThisNote = (n: Note) =>
          n.account_id === accountId && (n.uuid === saved.uuid || sameNote(n, note) || (tmpUuidToReplace !== null && n.uuid === tmpUuidToReplace));
        const idx = ns.findIndex(isThisNote);
        if (idx < 0) return [visibleNote, ...ns];
        // Collapse any OTHER entry for the same note before writing. After a
        // rekey the list can legitimately hold two: the stale one this
        // editor is still using, and the new-uuid one a background poll
        // already pulled in. Keeping the found position stops the note from
        // jumping to the top of the list on an ordinary autosave.
        const collapsed = ns.filter((n, i) => i === idx || !isThisNote(n));
        collapsed[collapsed.findIndex(isThisNote)] = visibleNote;
        return collapsed;
      });

      // Protect this note from being overwritten by a background poll that
      // fires before Gmail's index has propagated our insert. App.svelte's
      // loadNotes merges recently-saved notes back in if the fetch missed them.
      // Scoped per-account so Account A's save doesn't suppress Account B's
      // remote change for the same uuid (cross-mailbox notes can collide).
      markRecentlySaved(accountId, saved.uuid);

      // Keep the sidebar folder counts honest. The index is a sign-in
      // snapshot; without this patch a fresh note never bumps its folder.
      indexUpsertOnSave(accountId, existingGmailId, saved.id, label);

      // CRITICAL guard: only mutate selectedNote / lastRenderedBody if the
      // user is STILL viewing the note we just saved. Otherwise a flush-on-
      // switch would yank the user back to the previous note after they've
      // already navigated away — terrible UX.
      const cur = get(selectedNote);
      if (sameNote(cur, note)) {
        // ALSO sync editorUuid/editorNote BEFORE selectedNote.set fires the
        // reactive block. Otherwise: when we save a brand-new note (whose
        // captured uuid was ''), the resulting selectedNote.set(updatedNote)
        // changes $selectedNote.uuid to a real value, the reactive block
        // sees uuidChanged=true and fires flushPendingEdit(blank_note, ...),
        // which invokes save_note AGAIN with empty existing_uuid → Rust
        // generates ANOTHER fresh UUID → a 2× duplicate of the new note.
        // Keeping editorUuid/editorNote in lockstep with selectedNote means
        // the reactive block sees "no change, no flush needed."
        lastRenderedBody = visibleNote.body_html;
        // Anchor the "did anything change since push?" check to what we just
        // confirmed on Gmail. Without this, the next autoSave would compare
        // against lastRenderedBody (which moves on every keystroke) and skip
        // a legitimate edit because "live editor == lastRenderedBody" by
        // construction.
        lastPushedBody = updatedNote.body_html;
        lastPushedTitle = updatedNote.title;
        editorUuid = updatedNote.uuid;
        editorNote = visibleNote;
        selectedNote.set(visibleNote);
        if (visibleNote.title === updatedNote.title && visibleNote.body_html === updatedNote.body_html) userEdited = false;
      }
      return true;
    } catch (e) {
      // A rejected save (a real conflict, or save_note's "changed elsewhere"
      // error) must be reported as a failure to the caller — NOT swallowed
      // as if the write had landed. See the callers (autoSave) for why:
      // treating this as success would clear the pending-edit flag and the
      // edit would never be retried, silently discarding it.
      error.set(failureText('save this note', e));
      return false;
    } finally {
      savingNoteKeys.update(s => { const next = new Set(s); next.delete(savingKey); return next; });
      isSaving.set(false);
    }
  }

  // `merge_onto_row`'s answer (Rust `MovedRowMerge`).
  interface MovedRowMerge {
    bodyHtml: string;
    localLines: number;
    inserts: [number, string][];
    localVersion: number;
    rowBody: string;
  }

  // The merge answer to a save that must not land on its note as it is: the
  // row moved under the editor, but only by ADDING lines the editor's text
  // does not touch (2026-11-05, note 80D6C8E1 — a Share on a day-stale device,
  // then the share marker removed while another device's links sat in the
  // row). Rust merges against the body the text was built on
  // (`saveBaseBodies`) and says where the row's lines go; they go INTO the
  // editor's DOM, around the user's own nodes, so nothing re-renders and the
  // caret and undo stay. Returns what to save and the version to save it
  // against; `null` to keep both (`saveAsConflictCopy`); 'stale' when the
  // user typed while Rust was asked — that typing has its own autosave
  // coming, which asks again.
  async function mergeOntoRow(note: Note, noteTitle: string, bodyHtml: string, accountId: string): Promise<{ body: string; version: number } | null | 'stale'> {
    const key = noteKey(note);
    const base = saveBaseBodies.get(key);
    if (!base || base.version !== note.local_version) return null;
    let m: MovedRowMerge | null;
    try {
      m = await invoke<MovedRowMerge | null>('merge_onto_row', { accountId, uuid: note.uuid, title: noteTitle, baseBody: base.body, bodyHtml });
    } catch {
      return null;
    }
    if (!m || typeof m.bodyHtml !== 'string' || !Array.isArray(m.inserts) || typeof m.localVersion !== 'number') return null;
    const live = get(selectedNote);
    if (!editorEl || !live || !sameNote(live, note) || !sameNote(editorNote, note)) {
      // A flush after the user moved on: nothing on screen to follow.
      heldBackNotes.delete(key);
      return { body: m.bodyHtml, version: m.localVersion };
    }
    if (wrapBody(editorEl.innerHTML) !== bodyHtml || (typeof title === 'string' ? title : '') !== noteTitle) return 'stale';
    const nodes = Array.from(editorEl.childNodes);
    if (nodes.length !== m.localLines) return null;
    for (const [at, html] of m.inserts) {
      const t = document.createElement('template');
      t.innerHTML = html;
      editorEl.insertBefore(t.content, nodes[at] ?? null);
    }
    // Same turn (gotcha #28): the held-back change is in the text now, so the
    // mark, the banner and the baselines all move with the DOM.
    heldBackNotes.delete(key);
    externalChangeBodies.clear();
    externalChangePending = false;
    lastRemoteBody = m.rowBody;
    const liveBody = wrapBody(editorEl.innerHTML);
    lastRenderedBody = liveBody;
    pendingLocalEdits.update((d) => ({ ...d, [key]: { title: noteTitle, body_html: liveBody } }));
    const shown: Note = { ...live, title: noteTitle, body_html: liveBody };
    notes.update((ns) => ns.map((n) => (sameNote(n, shown) ? shown : n)));
    selectedNote.set(shown);
    scheduleLinkScan(); // the row's lines may carry links
    return { body: liveBody, version: m.localVersion };
  }

  // The keep-both answer to a save that must not land on its note (see
  // `isVersionRefusal`): the text becomes a NEW note beside it, and the note
  // keeps the version that arrived from elsewhere. Same shape as the conflict
  // copy `reconcile_one_db` mints, created through the ordinary new-note save
  // so every backend pushes it the way it pushes any note.
  //
  // If the editor is still on the note, it follows its text into the copy in
  // lockstep — identity, baselines and selection in one turn, exactly like the
  // tmp:→real rekey in doSaveNote — so nothing re-renders: the caret and the
  // undo stack stay where they were, and the user keeps typing into the copy.
  async function saveAsConflictCopy(note: Note, noteTitle: string, bodyHtml: string, accountId: string, label: string): Promise<boolean> {
    const copyTitle = conflictCopyTitle(noteTitle, new Date());
    const saved = await invoke<{ id: string; uuid: string; local_version: number }>('save_note', {
      accountId,
      title: copyTitle,
      bodyHtml,
      existingGmailId: null,
      existingUuid: null,
      existingXMailCreatedDate: null,
      label,
      expectedLocalVersion: null,
    });
    const copy: Note = {
      ...note,
      id: saved.id,
      uuid: saved.uuid,
      title: copyTitle,
      body_html: bodyHtml,
      date: new Date().toISOString(),
      label,
      x_mail_created_date: null,
      account_id: accountId,
      pinned: false,
      local_version: saved.local_version,
      push_blocked_reason: null,
    };
    const primaryKey = noteKey(note), copyKey = noteKey(copy);
    heldBackNotes.delete(primaryKey);
    saveBaseVersions.set(copyKey, saved.local_version);
    saveBaseBodies.set(copyKey, { version: saved.local_version, body: bodyHtml });
    // The draft under the note's key is this text; it belongs to the copy now,
    // and only if the user typed past what was just saved.
    pendingLocalEdits.update((m) => {
      const draft = m[primaryKey];
      const next = { ...m };
      delete next[primaryKey];
      if (draft && draft.body_html !== bodyHtml) next[copyKey] = { title: copyTitle, body_html: draft.body_html };
      return next;
    });
    recordLocalSave(copy);
    void refreshNotePersistence(copy);
    markRecentlySaved(accountId, copy.uuid);
    indexUpsertOnSave(accountId, null, saved.id, label);

    const live = get(selectedNote);
    const stillHere = !!live && sameNote(live, note);
    const visibleCopy = stillHere ? { ...copy, body_html: live!.body_html } : copy;
    notes.update((ns) => [visibleCopy, ...ns.filter((n) => !sameNote(n, copy))]);
    if (stillHere) {
      lastRenderedBody = visibleCopy.body_html;
      lastPushedBody = bodyHtml;
      lastPushedTitle = copyTitle;
      title = copyTitle;
      editorUuid = copy.uuid;
      editorNote = visibleCopy;
      externalChangePending = false;
      selectedNote.set(visibleCopy);
      userEdited = visibleCopy.body_html !== bodyHtml;
    }
    // A keep-both is the safe outcome, not a failure: say what happened where
    // the user is looking (the notice row, if they are still on the text; a
    // toast, if they had moved on) — never the red error bar.
    const sentence = conflictCopySentence(noteTitle);
    if (stillHere) conflictCopyNotice = { original: note, text: sentence };
    else showToast(sentence, 6000);
    void showNoteAsStored(note, accountId, label);
    return true;
  }

  // Put the note's own row back in the list. While its change was held back,
  // every keystroke wrote the editor's text into the list under the note's
  // key (onInput's optimistic update), and on the SQLite-refused path the list
  // never saw the other version at all — so neither is what the row holds.
  // A local read, not a remote one: the row is the truth of the moment.
  async function showNoteAsStored(note: Note, accountId: string, label: string) {
    try {
      const rows = await invoke<Note[]>('list_cached_notes_in_folder', { accountId, path: label });
      const stored = rows.find((n) => sameNote({ ...n, account_id: n.account_id ?? accountId }, note));
      if (!stored) return;
      notes.update((ns) => ns.map((n) => (sameNote(n, note) ? { ...stored, account_id: accountId } : n)));
    } catch { /* the next refresh repaints it */ }
  }

  // Load the version that arrived from elsewhere, discarding the unsaved edit
  // that was keeping it out.
  //
  // Deliberately does NOT force a render past `shouldRenderExternalBody`. It
  // clears the two conditions that made that function answer "unsafe" — the
  // pending edit and the focus — and lets the existing reactive block reach
  // its own conclusion. Overriding the policy would put a second, weaker copy
  // of the mid-edit-clobber rule in the codebase, and that rule is the one
  // whose absence cost a user's typing and WKWebView's undo stack.
  //
  // Clearing those conditions is NOT enough to make the block re-run, which
  // is what `externalReloadNonce` is for — see its declaration.
  //
  // A save in flight ($isSaving) still refuses, and correctly: the block re-runs
  // when the save settles and renders then. The banner stays up until it does.
  // The cursor leaving the editor is what makes a held-back remote change safe
  // to apply — and it moved nothing the render decision reads, so nothing
  // re-evaluated it. `activeIsInEditor` is computed from
  // `document.activeElement`, which is not reactive; the only two things that
  // clear the banner both require the STORE to change again. So a change that
  // arrived while the cursor was parked in the body was refused once and then
  // never reconsidered: the note list showed the new content, the editor pane
  // kept the old, and the banner stayed up until the user switched notes.
  //
  // Measured with a mounted-component probe before fixing (2026-08-27): focus
  // outside → rendered on pass 3, banner never raised; focus inside → banner
  // raised on pass 3 and NO pass 4 ever ran. Then confirmed live on
  // icloud:alex@icloud.example, twice.
  //
  // `tick()` first because focusout fires BEFORE focus settles, so reading
  // activeElement in the same turn still sees the editor.
  async function onEditorFocusOut() {
    await tick();
    externalReloadNonce += 1;
  }

  // "Use other version" in the notice row. The edits here are kept by default
  // (the next autosave merges them in or saves them as a copy), so this is the
  // one way to drop them — and it drops only what has not been saved yet:
  // `reloadFromRemote` cancels the pending autosave. When there is nothing
  // unsaved, nothing can be lost, so it acts at once; otherwise it asks.
  //
  // No Undo: restoring the text after the reload would land it on the NEW
  // base, i.e. overwrite the other device's version — the very thing the
  // user chose not to do.
  let confirmUseOther = false;
  let externalNoticeEl: HTMLElement | null = null;
  let noticeStackEl: HTMLElement | null = null;
  // The banner went down while the dialog was open (the autosave waits for
  // the dialog, so this is another path: the note was switched or reloaded).
  // The question no longer applies, so the dialog goes too, and focus goes
  // back to the text rather than to <body>.
  $: if (confirmUseOther && !externalChangePending) {
    confirmUseOther = false;
    void tick().then(returnFocusToText);
  }
  // Focus back to the text after a notice's action, or a dialog the notice
  // opened — not to <body>, where a keyboard or screen-reader user loses
  // their place (re-critique after #293). Only when focus would otherwise be
  // lost, and only into a body that takes typing.
  function returnFocusToText() {
    const at = document.activeElement;
    const lost = !at || at === document.body || (!!noticeStackEl && noticeStackEl.contains(at));
    if (!lost || !editable || !editorEl) return;
    // Back to where the caret was, not to line 1 at the top: a bare focus()
    // on the body starts at its beginning once a dialog or a notice button has
    // taken the selection (re-critique after #295).
    const mark = caretMark && caretMark.key === persistenceKey ? caretMark.mark : null;
    if (mark) restoreCaret(editorEl, mark);
    else editorEl.focus({ preventScroll: true });
  }
  // Where the caret was when focus last left the body (for returnFocusToText),
  // tied to the note it was in.
  let caretMark: { key: string; mark: CaretMark } | null = null;
  function rememberCaret() {
    const mark = editorEl ? markCaret(editorEl) : null;
    if (mark) caretMark = { key: persistenceKey, mark };
  }
  // "Keep my edits": the answer the autosave was waiting for. Save now, and
  // put the user back where they were typing.
  function keepMyEdits() {
    confirmUseOther = false;
    clearTimeout(saveTimer);
    void autoSave();
    void tick().then(returnFocusToText);
  }
  function useOtherVersion() {
    const unsaved = userEdited || !!get(pendingLocalEdits)[persistenceKey] || get(savingNoteKeys).has(persistenceKey);
    if (unsaved) confirmUseOther = true;
    else reloadFromRemote();
  }
  function confirmUseOtherVersion() {
    confirmUseOther = false;
    // A second line behind the auto-close above: with the banner down, the
    // edits are already merged in or in their copy, and there is nothing
    // left to switch to.
    if (externalChangePending) reloadFromRemote();
    // Back to the text once the other version is on screen, not to <body>
    // (reloadFromRemote blurs the editor so the reload can render).
    void tick().then(tick).then(returnFocusToText);
  }

  // After a keep-both with the editor still on the text: the editor is now
  // on the copy, and the original holds the other device's version.
  let conflictCopyNotice: { original: Note; text: string } | null = null;
  function conflictCopySentence(originalTitle: string): string {
    const name = displayTitle(originalTitle) || 'Untitled';
    return `Saved as a separate copy. “${name}” kept the other device's version.`;
  }
  function openConflictOriginal() {
    const original = conflictCopyNotice?.original;
    if (!original) return;
    // The list's row, when it has one: `showNoteAsStored` put the stored
    // version there, which is what the user is asking to see.
    openConnection(get(notes).find((n) => sameNote(n, original)) ?? original);
  }

  function reloadFromRemote() {
    clearTimeout(saveTimer);
    userEdited = false;
    // The other device's version, as it arrived. Each keystroke writes the
    // editor's text into the open note (onInput), over the version that was
    // held back, so re-rendering the store alone re-rendered the user's own
    // text: Discard did nothing once they had typed after the notice
    // appeared (re-critique after #296). Put the held version back first.
    const held = $selectedNote ? heldBackNotes.get(noteKey($selectedNote)) : undefined;
    if (held !== undefined && $selectedNote) {
      const other: Note = { ...$selectedNote, body_html: held };
      notes.update((ns) => ns.map((n) => (sameNote(n, other) ? other : n)));
      selectedNote.set(other);
    }
    // The edits here are being thrown away: drop their pending draft too, or
    // the save word keeps saying "Unsaved" for text that no longer exists
    // (re-critique after #294) and a later render reads it back as unsaved.
    pendingLocalEdits.update((m) => {
      if (!(persistenceKey in m)) return m;
      const next = { ...m };
      delete next[persistenceKey];
      return next;
    });
    if (editorEl && document.activeElement instanceof Node && editorEl.contains(document.activeElement)) {
      (document.activeElement as HTMLElement).blur();
    }
    lastPushedBody = lastRenderedBody;
    lastPushedTitle = title;
    externalReloadNonce += 1;
  }

  // Re-arm THIS note's push, so the worker tries it again on its next tick.
  //
  // One note, not the account (2026-09-30). The account-wide retry assumed a
  // refusal is rarely about the note — true of Microsoft's missing folder id,
  // false of iCloud's per-note refusals, where it unlocked notes the user was
  // not looking at until the worker refused each again. Other blocked notes
  // re-arm on their own "Try again", or on an edit or a move.
  //
  // Optimistic, per the local-first doctrine: clear the flag in the store
  // FIRST so the toolbar stops saying "not synced" the instant the button is
  // pressed, then send. On failure the flag goes back. If the cause is still
  // there, the worker re-blocks the row on its next tick and the message
  // returns on its own — which is the honest outcome, not a rollback.
  // The pin push was refused permanently (migration 23, gotcha #14): pinned
  // here, never on other devices. Independent of the content's own block.
  $: pinBlock = $selectedNote?.pinned
    ? pinBlockReason($syncBlocks, $selectedNote.account_id || $currentAccount, $selectedNote.uuid)
    : null;
  function retryPin() {
    const n = $selectedNote;
    const accountId = n?.account_id || $currentAccount;
    if (!n || !accountId) return;
    retryPinBlock(accountId, n.uuid).catch((e) => error.set(failureText('retry syncing the pin', e)));
  }

  // Clear the open note's refusal on screen at once, run `rearm` (which
  // re-arms it in SQLite), and put the refusal back if that fails — unless
  // something newer replaced the note meanwhile: a later edit re-arms it
  // anyway, and a later block carries the current reason.
  async function rearmBlocked(rearm: (target: Note, accountId: string) => Promise<unknown>, action: 'retry' | 'move' = 'retry') {
    const target = $selectedNote;
    const accountId = target?.account_id || $currentAccount;
    if (!target || !accountId) return;
    // Before the notice's buttons are held: a disabled button drops focus.
    returnFocusToText();
    const key = { account_id: accountId, uuid: target.uuid };
    // The user asked for an answer: the notice says it is trying until it comes.
    const asked = syncBlock(target, $persistenceByNote[noteKey(key)]);
    if (asked?.reason && !asked.byRemote) {
      refusalMemo.v = { key: noteKey(key), reason: asked.reason, label: target.label ?? null, asked: action };
    }
    const before = { push_blocked_reason: target.push_blocked_reason, push_blocked_by_remote: target.push_blocked_by_remote };
    const cleared = (n: Note) => sameNote(n, key) ? { ...n, push_blocked_reason: null, push_blocked_by_remote: false } : n;
    notes.update((ns) => ns.map(cleared));
    selectedNote.update((n) => (n ? cleared(n) : n));
    // The refusal can also be held by the persisted state (syncBlock): clear
    // that too, or the notice would stay up after the press.
    const pKey = noteKey(key);
    const persistedBefore = $persistenceByNote[pKey];
    if (persistedBefore?.push_blocked_reason) {
      persistenceByNote.update((m) => ({ ...m, [pKey]: { ...persistedBefore, push_blocked_reason: null, push_blocked_by_remote: false } }));
    }
    try {
      await rearm(target, accountId);
    } catch (e) {
      const restore = (n: Note) => sameNote(n, key) && n.local_version === target.local_version && !n.push_blocked_reason
        ? { ...n, ...before } : n;
      notes.update(ns => ns.map(restore));
      selectedNote.update(n => n ? restore(n) : n);
      if (persistedBefore?.push_blocked_reason) {
        persistenceByNote.update((m) => {
          const now = m[pKey];
          return now && now.local_version === persistedBefore.local_version && !now.push_blocked_reason
            ? { ...m, [pKey]: persistedBefore } : m;
        });
      }
      error.set(failureText(action === 'move' ? 'move the note' : 'retry syncing the note', e));
    }
  }

  function retrySync() {
    return rearmBlocked((target, accountId) => invoke('retry_blocked_push', { accountId, uuid: target.uuid }));
  }

  // The fix for a folder the server refused: Notes is the folder every
  // account can write (ROOT_FOLDER). A move re-arms the push in SQLite
  // (db::move_notes_batch clears push_blocked_reason), so it is retried there.
  function moveToRootFolder() {
    return rearmBlocked(async (target, accountId) => {
      const r = await moveNoteOptimistic({
        accountId,
        uuid: target.uuid,
        fromLabel: target.label || ROOT_FOLDER,
        toLabel: ROOT_FOLDER,
        remoteId: target.id || '',
      });
      if (!r.ok) throw r.error;
    }, 'move');
  }

  // "Copy to a new note": the editor moves to the copy, so say so — it used
  // to switch notes silently and leave focus on <body> (re-critique after
  // #296) — and keep a way back to the original, which is still not synced
  // (or still locked). The same notice as a keep-both copy.
  async function copyToNewNote() {
    const original = $selectedNote;
    if (!original) return;
    const locked = !!original.push_blocked_by_remote;
    await duplicateNote(original);
    const now = get(selectedNote);
    if (!now || sameNote(now, original)) return; // it failed: the error bar says so
    await tick();
    conflictCopyNotice = {
      original,
      text: locked ? 'Copied to a new note. The original stays read-only in Jodd.' : "Copied to a new note. The original still isn't synced.",
    };
    void tick().then(returnFocusToText);
  }

  // ─── Metadata line (spec 2026-10-20 §6.1) ───────────────────────────
  // Every prop of the line is derived from the open note in THIS one pass
  // (gotcha #28): the note it is about travels with its account prefix,
  // folder, status and tag count, so no element can show the previous note's
  // data for a render. The per-note states compete for the one indicator by
  // pickMetaStatus's priority; their sentences are the old banners' wording.
  //
  // The whole-account read-only state is NOT a status: it stays a visible
  // notice under the line (the spec's exception), and while it shows, the
  // refused-push notice does not.
  //
  // A refused push (or a remote lock) is said by ONE voice, its notice above
  // the title (the One Voice Rule, editor/editorStatus.ts) — not also by the
  // chip and its popover, which once made three copies of it with two Try
  // again buttons (re-critique after #291). The reason is a plain sentence
  // with the next step; the backend's own text is behind "Details".
  // The last refusal seen for the open note, kept while its push is retried.
  // The notice stays up, word for word, until the push succeeds or is refused
  // again. It used to unmount on the first keystroke and come back after
  // every pause (re-critique after #293); then it flipped its lead and greyed
  // its buttons on every pause instead (after #294). Typing changes nothing
  // now: an edit re-arms the push (gotcha #14), but the last answer was a
  // refusal and that stays what the notice says. Only an explicit Try again
  // or Move to Notes says it is trying, because the user asked for an answer.
  // Plain memory, not reactive state: blockedNotice re-derives on every input
  // it reads, and this only remembers across those runs.
  const refusalMemo: { v: { key: string; reason: string; label: string | null; asked: false | 'retry' | 'move' } | null } = { v: null };
  const REFUSED_LEAD = 'Not synced. Your text is saved on this device.';
  // No longer than REFUSED_LEAD, so it never wraps where that does not and
  // the notice keeps its height (350px: a longer lead moved the text 18px).
  const RETRYING_LEAD = 'Trying again. Your text is saved here.';
  // A refusal that ended in a sync, for the announcer's "Synced." (the notice
  // just goes, and the save word is not a live region).
  let syncedAfterRefusal: string | null = null;
  $: blockedNotice = (() => {
    const n = $selectedNote;
    if (!n || !canWriteNotes) return null;
    const key = noteKey(n);
    if (refusalMemo.v && refusalMemo.v.key !== key) refusalMemo.v = null;
    const state = $persistenceByNote[key];
    const block = syncBlock(n, state);
    // A remote lock is only ever left by a refused push of an edit made here,
    // so that edit is on this device alone: say so first, and offer the copy
    // that keeps it (re-critique after #292: "Edit it in Apple Notes" sent
    // the user where their edit is not). The editor is locked: no retry phase.
    if (block?.reason && block.byRemote) {
      return { lead: 'Read-only in Jodd. Your last edit is saved on this device only.', ...reasonForUser(block.reason, true, n.label), retrying: false };
    }
    // Re-armed (gotcha #14): an edit is pending, or SQLite already says this
    // version is not refused — a save, Try again or a move cleared it there
    // before the row the editor holds caught up.
    const editPending = userEdited || !!$pendingLocalEdits[persistenceKey] || $savingNoteKeys.has(persistenceKey);
    const rearmed = editPending || (!!state && state.local_version >= (n.local_version ?? 0) && !state.push_blocked_reason);
    if (block?.reason && !rearmed) {
      refusalMemo.v = { key, reason: block.reason, label: n.label ?? null, asked: false };
      return { lead: REFUSED_LEAD, ...reasonForUser(block.reason, false, n.label), retrying: false };
    }
    const last = refusalMemo.v ?? (block?.reason ? { key, reason: block.reason, label: n.label ?? null, asked: false } : null);
    const synced = !!state && state.local_version === n.local_version && state.sync_state === 'clean';
    if (!last || synced) {
      if (synced && refusalMemo.v) syncedAfterRefusal = key;
      refusalMemo.v = null;
      return null;
    }
    // An asked-for retry: the lead says so and the buttons hold (disabled)
    // until the answer. Otherwise the last refusal, unchanged.
    // After Move to Notes the refusal's own sentence ("Move the note to
    // Notes") is what the user just did: say what is happening instead.
    if (last.asked === 'move') return { lead: RETRYING_LEAD, sentence: 'Moved to Notes. Sending it now.', detail: null, actions: [], retrying: true };
    return last.asked
      ? { lead: RETRYING_LEAD, ...reasonForUser(last.reason, false, last.label), retrying: true }
      : { lead: REFUSED_LEAD, ...reasonForUser(last.reason, false, last.label), retrying: false };
  })();
  // What the notices' one live region says: the notice that needs the user
  // most, by its lead (not its buttons), or "Synced." once a refusal clears.
  $: noticeAnnouncement = externalChangePending
    ? EXTERNAL_CHANGE_NOTICE
    : blockedNotice
      ? `${blockedNotice.lead} ${blockedNotice.sentence}`
      : conflictCopyNotice
        ? conflictCopyNotice.text
        : syncedAfterRefusal === persistenceKey
          ? 'Synced.'
          : '';
  $: meta = (() => {
    const n = $selectedNote;
    if (!n) return null;
    const status = pickMetaStatus([
      !!trustChip && {
        kind: 'trust',
        label: trustLabel(trustChip),
        detail: trustSentence(trustChip),
        icon: trustChip.unrecorded_change ? 'pencil' : !trustChip.unreviewed_by ? 'refresh' : 'eye',
        note: trustChip.created_by ? `Created by ${trustChip.created_by}.` : undefined,
        action: {
          label: 'Mark reviewed',
          run: onMarkReviewed,
          disabled: reviewBlocked,
          title: reviewBlocked ? 'Load the latest version of this note first' : '',
        },
        error: trustError || null,
      } satisfies MetaStatus,
      // Independent of the content's own block: the content can be synced
      // while the pin is not. Text, not only NoteList's tooltip — Android has
      // no hover.
      !!pinBlock && {
        kind: 'pinBlocked',
        label: 'Pin not synced',
        // The note-push sentences name the note's folder; a pin's refusal is
        // about Jodd's own sidecar, so it keeps a plain sentence of its own,
        // with the backend's words as the extra line.
        detail: 'Pin not synced. The pin is kept on this device.',
        note: `Details: ${blockedReasonText(pinBlock)}`,
        action: { label: 'Try again', run: retryPin },
      } satisfies MetaStatus,
    ]);
    return {
      note: n,
      accountLabel: accountPrefixOf($activeAccounts.find((a) => a.id === n.account_id), $activeAccounts),
      folderPath: n.label || 'Notes',
      status,
      tagCount: currentTags.length,
      tagsEditable: canEditTags && !n.uuid?.startsWith('tmp:'),
      // Another note's reading never shows here: same pass as `note`.
      attachments: attachmentSize && attachmentSize.key === noteKey(n) ? attachmentSize : null,
    };
  })();

  function revealFolder() {
    const lbl = $selectedNote?.label || 'Notes';
    const acct = $selectedNote?.account_id;
    if (acct && acct !== $currentAccount) currentAccount.set(acct);
    if ($searchQuery) searchQuery.set('');
    // Leaves a Smart Folder or tag filter too: either would keep the list.
    navigateToFolder(lbl);
    // Phone: App.svelte's folder watcher moves panes only when the
    // folder VALUE changes, and leaving a Smart Folder for the folder
    // underneath changes nothing there. Same reason as Sidebar's
    // selectFolder; a no-op off the phone layout. The title names the
    // list for the Back label of the note opened from it.
    navigateToPane('list', currentListTitle());
  }

  // The tags popover (TagsPopover, spec 2026-10-20 §6.2), opened from #N or
  // ⋯ › Tags…. Open for ONE note, as ⋯ is: `tagsFor` is the note it was
  // opened on, so a switch hides it in the same pass that changes the note
  // (gotcha #28), and it stays closed when that note comes back.
  let metaTagsBtn: HTMLButtonElement | null = null;
  let tagsAnchor: HTMLElement | null = null;
  let tagsOpen = false;
  let tagsFor = '';
  $: tagsShown = tagsOpen && !!$selectedNote && tagsFor === noteKey($selectedNote);
  function closeTagsOnSwitch(n: Note | null) {
    if (tagsOpen && (!n || noteKey(n) !== tagsFor)) tagsOpen = false;
  }
  $: closeTagsOnSwitch($selectedNote);
  function openTags(anchor: HTMLElement) {
    // #N again while it is open closes it (the Popover leaves its anchor's
    // own clicks alone).
    if (tagsShown && anchor === tagsAnchor) {
      tagsOpen = false;
      return;
    }
    tagsAnchor = anchor;
    tagsFor = $selectedNote ? noteKey($selectedNote) : '';
    tagsOpen = true;
  }
  // The sheet's edits land after it has closed: only on the note it was for.
  // On an editor already destroyed (its sheet's edits arrive after a
  // rotation swapped it out) they go to the live editor for that note.
  function addTagFromPopover(tag: string) {
    if (editorDestroyed) return void handOffTagEdits(tagEditReceiver, tagsFor, [{ op: 'add', tag }]);
    if ($selectedNote && noteKey($selectedNote) === tagsFor) addNormalizedTag(tag);
  }
  function removeTagFromPopover(tag: string) {
    if (editorDestroyed) return void handOffTagEdits(tagEditReceiver, tagsFor, [{ op: 'remove', tag }]);
    if ($selectedNote && noteKey($selectedNote) === tagsFor) removeTag(tag);
  }

  // Tag edits handed over from a sheet whose editor a rotation destroyed
  // (editor/tagEditHandoff.ts). This editor takes them only for the note it
  // shows, and applies them once that note's body is in editorEl — on a
  // freshly created editor that is after its first render.
  let editorDestroyed = false;
  let bodyRenderedKey: string | null = null;
  let handedOffTagEdits: { key: string; ops: TagEdit[] } | null = null;
  const tagEditReceiver: TagEditReceiver = {
    accept(key, ops) {
      if (editorDestroyed || !$selectedNote || noteKey($selectedNote) !== key) return false;
      handedOffTagEdits = { key, ops: [...(handedOffTagEdits?.key === key ? handedOffTagEdits.ops : []), ...ops] };
      applyHandedOffTagEdits();
      return true;
    },
  };
  function applyHandedOffTagEdits() {
    const h = handedOffTagEdits;
    if (!h || bodyRenderedKey === null) return;
    handedOffTagEdits = null;
    // R26: never on another note — the body rendered, or the note now
    // selected, being a different one drops them.
    if (bodyRenderedKey !== h.key || !$selectedNote || noteKey($selectedNote) !== h.key) return;
    for (const o of h.ops) (o.op === 'add' ? addNormalizedTag : removeTag)(o.tag);
  }
  const unregisterTagEditReceiver = registerTagEditReceiver(tagEditReceiver);
  onDestroy(() => {
    editorDestroyed = true;
    unregisterTagEditReceiver();
  });

  // ⋯ (NoteMoreMenu, spec 2026-10-20 §6.1): the toolbar's on desktop and
  // tablet; on a phone, where the toolbar row does not render (§5.6), the
  // note PaneHeader's — NoteActionsButton, which reaches this menu through
  // the noteActionsMenu store. One menu either way, wired to this editor's
  // handlers; only its anchor differs. Open for ONE note: `moreFor` is the
  // note it was opened on, and the menu shows only while that is still the
  // open note — a switch hides it in the same pass that changes the note
  // (gotcha #28), with no stale note's actions on screen.
  // A rotation closes it, on purpose: App mounts one editor per layout, so
  // the swap destroys the editor that owns the menu, and its sheet's history
  // entry goes with it — the next Back goes to the list. The tags sheet
  // closes the same way (noteActionsSheetRotation.test.ts).
  let moreBtn: HTMLButtonElement | undefined;
  let headerMoreBtn: HTMLElement | undefined;
  let moreOpen = false;
  let moreFor = '';
  $: moreShown = moreOpen && !!$selectedNote && moreFor === noteKey($selectedNote);
  // …and stays closed: switching back to the note it was opened on must not
  // reopen it by itself. (A call, so the statement depends on the note only.)
  function closeMoreOnSwitch(n: Note | null) {
    if (moreOpen && (!n || noteKey(n) !== moreFor)) moreOpen = false;
  }
  $: closeMoreOnSwitch($selectedNote);
  function toggleMore() {
    const key = $selectedNote ? noteKey($selectedNote) : '';
    moreOpen = !moreShown;
    moreFor = key;
  }
  // The header's ⋯ asks: it becomes the anchor in the same step as the open,
  // so the menu mounts on it.
  function toggleMoreFromHeader(anchor: HTMLElement) {
    headerMoreBtn = anchor;
    toggleMore();
  }
  $: moreAnchor = phoneLayout ? headerMoreBtn : moreBtn;
  const noteActionsPub = claimNoteActionsMenu();
  $: noteActionsPub.set(
    phoneLayout && $selectedNote ? { toggle: toggleMoreFromHeader, open: moreShown } : null,
  );
  onDestroy(() => noteActionsPub.release());

  // ── Toolbar overflow (Task 6.4, spec §5.6) ────────────────────────────────
  $: fmtItems = buildFormatItems({
    modKey,
    altKey,
    canAttach,
    viewsProperties: $workspaceModules.viewsProperties,
    caretOnTask,
    handlers: {
      bold: formatBold,
      italic: formatItalic,
      underline: formatUnderline,
      strike: formatStrike,
      code: formatInlineCode,
      heading: openTextStyle,
      quote: formatBlockquote,
      bullets: formatList,
      numbered: formatOrderedList,
      task: formatTask,
      link: formatLink,
      attach: openAttachPicker,
      property: addProperty,
      due: openDuePicker,
    },
  });
  // The first item of each group after the first draws the divider.
  $: fmtGroupStart = new Set(fmtItems.filter((it, i) => i > 0 && fmtItems[i - 1].group !== it.group).map((it) => it.id));

  let fmtPressed: Partial<Record<PressableId, boolean>> = {};
  function refreshFmtPressed() {
    const next = readEditorFmtPressed(editorEl);
    if (PRESSABLE.some((k) => !!next[k] !== !!fmtPressed[k])) fmtPressed = next;
  }
  // `pressed` is passed in, not read from `fmtPressed` here: this component
  // uses legacy reactivity, where the template tracks only the variables its
  // expressions name. Read inside the function, a selection change never
  // repainted the button (found by the mounted test).
  function pressedFor(id: FmtId, pressed: Partial<Record<PressableId, boolean>>): boolean | undefined {
    return (PRESSABLE as readonly FmtId[]).includes(id) ? !!pressed[id as PressableId] : undefined;
  }
  onMount(() => {
    const onSel = () => {
      refreshFmtPressed();
      refreshCaretOnTask();
    };
    document.addEventListener('selectionchange', onSel);
    return () => document.removeEventListener('selectionchange', onSel);
  });
  // The phone format bar's names for the same marks.
  $: formatBarPressed = {
    bold: !!fmtPressed.bold, italic: !!fmtPressed.italic, underline: !!fmtPressed.underline,
    strike: !!fmtPressed.strike, code: !!fmtPressed.code, quote: !!fmtPressed.quote,
    bullet: !!fmtPressed.bullets, numbered: !!fmtPressed.numbered,
  } satisfies Partial<Record<FormatCommand, boolean>>;
  function runFmtFromRow(run: () => void) {
    run();
    refreshFmtPressed();
  }

  // How many of fmtItems (a suffix) are in the menu instead of the row.
  let overflowN = 0;
  let moreFmtOpen = false;
  let moreFmtBtn: HTMLButtonElement | undefined;
  $: showMoreFmt = overflowN > 0;
  $: if (!showMoreFmt) moreFmtOpen = false;
  function handleToolbarOverflow(count: number) {
    if (count !== overflowN) overflowN = count;
  }

  // The format applies to the selection (the item's mousedown kept it in the
  // editor); then the menu closes and typing resumes in the body.
  function runFmtFromMenu(run: () => void) {
    editorEl?.focus();
    run();
    moreFmtOpen = false;
    refreshFmtPressed();
  }

  // formatting commands
  function formatUndo() { document.execCommand('undo'); }
  function formatRedo() { document.execCommand('redo'); }
  function formatBold() { document.execCommand('bold'); }
  function formatItalic() { document.execCommand('italic'); }
  function formatUnderline() { document.execCommand('underline'); }
  function formatStrike() { document.execCommand('strikeThrough'); }
  function formatList() { document.execCommand('insertUnorderedList'); }
  function formatOrderedList() { document.execCommand('insertOrderedList'); }

  function formatTask() {
    if (!editorEl) return;
    insertChecklist(editorEl);
    onInput();
  }

  let linkPrompt = emptyLinkPrompt();
  let linkPromptUrlEl: HTMLInputElement | null = null;
  function formatLink() {
    linkPrompt = createNewLinkPromptState();
    focusLinkPromptInput(() => linkPromptUrlEl);
  }
  function editLinkPrompt(a: HTMLAnchorElement) {
    const next = createEditLinkPromptState(a, editorEl);
    if (!next) return;
    linkPrompt = next;
    focusLinkPromptInput(() => linkPromptUrlEl);
  }
  function closeLinkPrompt() {
    linkPrompt = closeLinkPromptState(linkPrompt);
  }
  function applyLinkPrompt() {
    applyLinkPromptState(linkPrompt, {
      editorEl,
      getEditGeneration: () => editGeneration,
      onInput,
      onClose: closeLinkPrompt,
    });
  }
  function onLinkPromptKey(e: KeyboardEvent) {
    handleLinkPromptKey(e, applyLinkPrompt, closeLinkPrompt);
  }
  function formatHeadingLevel(n: 1 | 2 | 3) { applyFormatHeadingLevel(editorEl, n, onInput); }
  function formatBlockquote() { applyFormatBlockquote(onInput); }
  function formatInlineCode() { applyFormatInlineCode(onInput); }
  function formatCodeBlock() { applyFormatCodeBlock(onInput); }
  // ─── Phone format bar (spec 2026-10-20 §5.6) ──────────────────────────────
  // On a phone the toolbar row does not render (it wrapped onto 2–3 rows of
  // ~22px buttons); FormatBar sits above the soft keyboard instead, while the
  // title or the body has focus. Its commands are the toolbar's handlers
  // above — formatting has one implementation.
  $: phoneLayout = $isAndroid && $androidLayoutMode === 'phone';
  let titleEl: HTMLTextAreaElement | undefined;
  // Is focus in the title or the body? From the focus events' own targets:
  // during focusout document.activeElement is already <body>, and the new
  // owner is relatedTarget.
  let editingFocused = false;
  let titleFocused = false;
  function isEditingTarget(t: EventTarget | null): boolean {
    return t instanceof Node && (t === titleEl || (!!editorEl && editorEl.contains(t)));
  }
  function setEditingFocus(t: EventTarget | null) {
    editingFocused = isEditingTarget(t);
    titleFocused = !!t && t === titleEl;
  }
  function onEditingFocusIn(e: FocusEvent) {
    setEditingFocus(e.target);
    keyboardDismissed = false;
  }
  function onEditingFocusOut(e: FocusEvent) {
    setEditingFocus(e.relatedTarget);
    // The # list belongs to the body's caret: gone once focus leaves the body
    // (the title included). Its own rows never take focus.
    const to = e.relatedTarget;
    if (!(to instanceof Node && editorEl?.contains(to))) closeHashtagPicker();
    // The property picker's date field takes focus on purpose; anything else
    // closes it, and the fix-it offer, as the # list.
    const intoPicker = to instanceof Element && !!to.closest('[data-property-picker]');
    if (!(to instanceof Node && editorEl?.contains(to)) && !intoPicker) {
      closePropertyPicker();
      closeFixIt();
    }
  }
  // A body re-render ({#key editorRenderKey}) replaces the focused element
  // without a focusout: re-read focus once the new element is in.
  function refreshEditingFocus(_key: number) {
    void tick().then(() => setEditingFocus(document.activeElement));
  }
  $: refreshEditingFocus(editorRenderKey);
  // Android Back hides the keyboard without blurring the body, and the bar
  // stayed behind at the very bottom, over the navigation bar's buttons (live
  // pass 2026-10-21). The keyboard going away (its inset falling to 0) hides
  // the bar like ⌄ does; the keyboard coming back, or focus arriving again,
  // shows it. A device that never reports an inset never hides it this way —
  // FormatBar then clears the navigation bar itself.
  let keyboardDismissed = false;
  let lastKeyboardInset = 0;
  function trackKeyboard(px: number) {
    if (px > 0) keyboardDismissed = false;
    else if (lastKeyboardInset > 0) keyboardDismissed = true;
    lastKeyboardInset = px;
  }
  $: trackKeyboard($keyboardInset);
  $: formatBarShown = phoneLayout && editable && editingFocused && !keyboardDismissed;
  // Every command but Hide keyboard acts on the body: from the title, `#` and
  // `[[` would type into the title and inline code would insert a zero-width
  // space there. They are off while the title has focus.
  const TITLE_DISABLED: readonly FormatCommand[] = FORMAT_COMMANDS.filter((c) => c !== 'dismiss');
  // `#` is also off where a tag is an object Jodd cannot create (iCloud,
  // gotcha #38): it would type `#` text that Apple never treats as a tag, and
  // the tag list it exists to open is off there too.
  const NO_HASHTAG: readonly FormatCommand[] = ['hashtag'];
  $: formatBarDisabled = titleFocused
    ? TITLE_DISABLED
    : [
        ...(tagsEditable(editorTagModel) ? [] : NO_HASHTAG),
        ...(caretOnTask ? [] : (['due'] as FormatCommand[])),
      ];

  // Aa: the text-style sheet. The sheet is a modal <dialog>, so the editor
  // behind it is inert while it is up (focus refused, execCommand false — see
  // ruling R26): the caret is remembered as it opens, and the pick is applied
  // once the sheet has gone, against the note it was opened on.
  let textStyleOpen = false;
  let textStyleRange: Range | null = null;
  let textStyleFor = '';
  let textStylePick: string | null = null;
  let textStyleCurrent = '';
  function bodyRange(): Range | null { return getBodyRange(editorEl); }
  function openTextStyle() {
    // A style is a body line's: from the title there is nothing to style.
    const r = bodyRange();
    if (!r || !$selectedNote) return;
    textStyleRange = r;
    textStyleFor = noteKey($selectedNote);
    textStylePick = null;
    textStyleCurrent = currentBlockTag();
    textStyleOpen = true;
  }
  function pickTextStyle(tag: string) {
    textStylePick = tag;
  }
  function onTextStyleClose() {
    textStyleOpen = false;
    const range = textStyleRange;
    const tag = textStylePick;
    const forNote = textStyleFor;
    textStyleRange = null;
    textStylePick = null;
    void tick().then(() => {
      const n = get(selectedNote);
      if (!range || !editorEl || !n || noteKey(n) !== forNote || !editorEl.contains(range.startContainer)) return;
      editorEl.focus();
      const sel = window.getSelection();
      sel?.removeAllRanges();
      sel?.addRange(range);
      if (!tag) return;
      applyBlockStyle(editorEl, range, tag);
      onInput();
    });
  }

  // `#` right after a word would not start a tag (hashtagQueryAtCaret), so
  // the button puts a space before it there — a tap on # always opens the
  // tag list.
  function insertHashtagTrigger() {
    const r = bodyRange();
    insertAtCaret(r && r.collapsed && /[\p{L}\p{N}\p{M}_\-]$/u.test(textBeforeCaret(r)) ? ' #' : '#');
  }
  function dismissKeyboard() {
    const a = document.activeElement;
    if (a instanceof HTMLElement && isEditingTarget(a)) a.blur();
  }
  const formatCommands: Record<FormatCommand, () => void> = {
    heading: openTextStyle,
    // A toggle re-reads the pressed marks after it runs: toggling bold at a
    // caret changes no selection, so no selectionchange would.
    bold: () => runFmtFromRow(formatBold),
    italic: () => runFmtFromRow(formatItalic),
    underline: () => runFmtFromRow(formatUnderline),
    strike: () => runFmtFromRow(formatStrike),
    bullet: () => runFmtFromRow(formatList),
    numbered: () => runFmtFromRow(formatOrderedList),
    task: formatTask,
    quote: () => runFmtFromRow(formatBlockquote),
    code: () => runFmtFromRow(formatInlineCode),
    link: formatLink,
    hashtag: insertHashtagTrigger,
    wikilink: () => insertAtCaret('[['),
    property: addProperty,
    due: openDuePicker,
    dismiss: dismissKeyboard,
  };

  // Markdown-style typing triggers (`# `, `- `, `1. `, `> `). Matching, the
  // live-keystroke gate and the execCommand-only DOM changes live in
  // ../editor/markdownTriggers.ts. The trigger just applied is kept here so a
  // Backspace as the very next keystroke (onEditorKeydown) reverts it instead
  // of deleting a character.
  let lastTrigger: AppliedTrigger | null = null;

  // Cheatsheet modal — surfaces every shortcut + the markdown triggers so they
  // are not hidden behaviour. Opened from ⋯ › Keyboard shortcuts (desktop only:
  // NoteMoreMenu hides it on Android, where there is no keyboard to list).
  let showCheatsheet = false;
  // The empty body's hint. It used to say "click ⓘ for shortcuts" for a
  // toolbar button that had moved into ⋯ — and Android has no shortcuts
  // entry at all, so there it names only the markdown triggers.
  $: bodyPlaceholder = $isAndroid
    ? 'Start writing… (type # > - or 1. for formatting)'
    : 'Start writing… (type # > - or 1. for formatting · shortcuts in the ⋯ menu)';
  // What the cheatsheet and toolbar tooltips call the modifiers — the keys
  // isShortcutMod actually accepts on this platform.
  $: modKey = shortcutModLabel($isMacos);
  $: altKey = $isMacos ? 'Option' : 'Alt';
  // Sanitize pasted rich HTML so foreign font sizes / colors / fonts do not leak
  // into the note. Spotlight, Quick Look, and many web pages put inline
  // style="font-size:..." on the clipboard HTML, which the default contenteditable
  // paste would preserve — pasted text then appears much bigger than the
  // surrounding line. We keep structural tags (links, lists, headings, basic
  // emphasis) so pastes from articles still carry meaning; we drop presentation.
  function onEditorPaste(e: ClipboardEvent) {
    const cd = e.clipboardData;
    if (!cd) return;
    if (cd.files && cd.files.length > 0) {
      e.preventDefault();
      for (const f of Array.from(cd.files)) void attachFile(f);
      return;
    }
    e.preventDefault();
    const html = cd.getData('text/html');
    const text = cd.getData('text/plain');
    // Inside <pre>/<code>, ALWAYS paste as plain text. Code blocks are for
    // literal source — sanitizing a syntax-highlighted clipboard would let
    // DOMParser interpret pasted <b>foo</b> as an actual bold tag.
    if (caretInCodeContext()) {
      document.execCommand('insertText', false, text);
      onInput();
      return;
    }
    // No HTML on the clipboard (a URL from a browser's address bar): not
    // insertText, which would fold consecutive pastes into one undo step.
    if (!html) {
      if (pastePlainText(text)) onInput();
      return;
    }
    const cleaned = sanitizePastedHtml(html);
    document.execCommand('insertHTML', false, cleaned);
    onInput();
  }

  // Click handler for checkboxes inside the editor body.
  //
  // Critical: DO NOT call e.preventDefault(). In WKWebView's contenteditable,
  // preventDefault on a checkbox click suppresses the native visual repaint —
  // the .checked property updates but the box stays painted in its previous
  // state. The earlier version did preventDefault to avoid double-toggling,
  // but the cost was invisible UI updates.
  //
  // Instead: let the native click toggle the property (visual repaints
  // immediately), then sync the `checked` attribute in a microtask so
  // innerHTML serialization captures the new state (innerHTML only serializes
  // the attribute, never the property).
  function onEditorClick(e: MouseEvent) {
    const attChip = (e.target as HTMLElement)?.closest?.('.jodd-att-chip[data-jodd-cid]') as HTMLElement | null;
    if (attChip) {
      const cid = attChip.getAttribute('data-jodd-cid');
      if (cid) void openAttachmentChip(cid);
      return;
    }
    if (e.button === 0 && onLinkClick(e)) return;
    detectLinkPicker(); // clicking elsewhere closes a stale [[ picker
    refreshOpenHashtagPicker(); // … and a stale # one (never opens one)
    refreshOpenPropertyPicker(); // … and a property one
    detectFixIt(); // a click on a wavy underline's line offers its fix
    const t = e.target as HTMLElement;
    if (t.tagName === 'INPUT' && (t as HTMLInputElement).type === 'checkbox') {
      // Defer to a microtask so the native click has already flipped
      // .checked. Reading the property at that point tells us the new state.
      queueMicrotask(() => {
        const cb = t as HTMLInputElement;
        setCheckboxState(cb, cb.checked);
        propagateChecklist(cb); // finishing all subtasks ticks the parent (& vice-versa)
        onInput();
      });
    }
  }

  // ─── Links & Highlight budget ──────────────────────────────────────────
  let linkChip: LinkChipState | null = null;
  let linkChipLayerEl: HTMLDivElement | undefined;
  let highlightsPaused = false;
  const highlights = createHighlightController({
    getEditorEl: () => editorEl,
    onPausedChange: (p) => { highlightsPaused = p; },
  });
  function scheduleVisibleRepaint() { highlights.scheduleVisibleRepaint(); }
  function resetHighlightBudget() { highlights.resetBudget(); }

  const linkCtrl = createLinkController({
    getEditorEl: () => editorEl,
    isEditable: () => editable,
    getLayout: getCaretLayout,
    getModKey: () => modKey,
    getEditGeneration: () => editGeneration,
    getLinkChip: () => linkChip,
    setLinkChip: (chip) => { linkChip = chip; },
    getLinkChipLayerEl: () => linkChipLayerEl,
    setLinkRanges: (ranges) => highlights.setLinkRanges(ranges),
    getVisiblePropItems: () => highlights.getVisiblePropItems(),
    schedulePropertyScan: () => propCtrl.scheduleScan(),
    openConnection,
    editLinkPrompt,
    onInput: () => onInput(),
  });
  function scheduleLinkScan() { linkCtrl.scheduleScan(); }
  function openLinkAtCaret(): boolean { return linkCtrl.openLinkAtCaret(); }
  function onLinkClick(e: MouseEvent): boolean { return linkCtrl.onLinkClick(e); }
  function closeLinkChip() { linkCtrl.closeChip(); }
  function onEditorMouseMove(e: MouseEvent) { linkCtrl.onEditorMouseMove(e); }
  $: linkCtrl.onEditorReplaced(editorEl);
  function linkChipLayoutChanged(_inset: number, _bar: boolean, _phone: boolean) {
    void tick().then(linkCtrl.repositionChip); // after the layout the change implies
  }
  $: linkChipLayoutChanged($keyboardInset, formatBarShown, phoneLayout);

  function onEditorScroll() {
    linkCtrl.repositionChip();
    scheduleVisibleRepaint();
  }
  onMount(() => {
    window.addEventListener('keydown', linkCtrl.onWindowKey, true);
    window.addEventListener('pointerdown', linkCtrl.onWindowPointerDown, true);
  });
  onDestroy(() => {
    window.removeEventListener('keydown', linkCtrl.onWindowKey, true);
    window.removeEventListener('pointerdown', linkCtrl.onWindowPointerDown, true);
    linkCtrl.dispose();
    propCtrl.dispose();
  });

  // ─── Find / Replace ───────────────────────────────────────────────
  let find = emptyFindState();
  let findInputEl: HTMLInputElement | undefined;
  const findCtrl = createFindController({
    getEditorEl: () => editorEl,
    getTitle: () => title,
    setTitle: (next) => { title = next; },
    getSelectedNote: () => $selectedNote,
    getInputEl: () => findInputEl,
    setFindRanges: (bodyRanges, currentRange) => highlights.setFindRanges(bodyRanges, currentRange),
    onInput: () => onInput(),
    getState: () => find,
    setState: (patch) => { find = { ...find, ...patch }; },
  });

  // Cmd+F / Ctrl+F to open find bar — only when the editor is in scope.
  function onWindowKey(e: KeyboardEvent) {
    const cmd = isShortcutMod(e, $isMacos);
    if (cmd && e.key.toLowerCase() === 'f' && $selectedNote) {
      e.preventDefault();
      findCtrl.open();
    }
  }

  onMount(() => window.addEventListener('keydown', onWindowKey));
  onDestroy(() => {
    window.removeEventListener('keydown', onWindowKey);
    findCtrl.dispose();
    highlights.dispose();
  });
</script>

{#if $selectedNote}
  <div class="editor-pane" class:format-bar-shown={formatBarShown} class:touch={$isAndroid}>
    <!-- Not on a phone (spec 2026-10-20 §5.6): there the note PaneHeader
         carries the save state, "Edited on another device" and ⋯, and the
         formatting buttons are FormatBar's, above the keyboard. -->
    {#if !phoneLayout}
    {#snippet fmtGlyph(id: FmtId)}
      {#if id === 'bold'}<b>B</b>
      {:else if id === 'italic'}<i>I</i>
      {:else if id === 'underline'}<u>U</u>
      {:else if id === 'strike'}<s>S</s>
      {:else if id === 'link'}<Icon name="link" size={14} />
      {:else if id === 'heading'}Aa
      {:else if id === 'quote'}<Icon name="quote" size={14} />
      {:else if id === 'code'}&lt;/&gt;
      {:else if id === 'bullets'}•
      {:else if id === 'numbered'}1.
      {:else if id === 'task'}<Icon name="checkbox" size={14} />
      {:else if id === 'property'}<Icon name="tag" size={14} />
      {:else if id === 'due'}<Icon name="clock" size={14} />
      {:else if id === 'attach'}<Icon name="paperclip" size={14} />
      {/if}
    {/snippet}
    <!-- One button, two homes: the toolbar row and the More formatting menu.
         onmousedown preventDefault keeps focus + selection IN the editor so a
         click applies to the selected text instead of blurring. In the menu a
         pick also returns focus to the editor and closes the menu. -->
    {#snippet fmtButton(item: FmtItem, inMenu: boolean, hidden: boolean)}
      <button
        class="fmt-btn"
        class:fmt-menu-item={inMenu}
        class:fmt-overflowed={hidden}
        class:fmt-group-start={fmtGroupStart.has(item.id)}
        class:fmt-pressed={!inMenu && pressedFor(item.id, fmtPressed) === true}
        type="button"
        role={inMenu ? 'menuitem' : undefined}
        data-fmt={inMenu ? undefined : item.id}
        inert={hidden}
        title={item.title}
        aria-label={item.label}
        aria-pressed={inMenu ? undefined : pressedFor(item.id, fmtPressed)}
        aria-disabled={item.disabled ? 'true' : undefined}
        onmousedown={(e) => e.preventDefault()}
        onclick={() => { if (!item.disabled) (inMenu ? runFmtFromMenu(item.run) : runFmtFromRow(item.run)); }}
      >
        {#if inMenu}
          <span class="fmt-glyph" aria-hidden="true">{@render fmtGlyph(item.id)}</span>
          <span class="fmt-label">{item.label}</span>
          {#if item.keys}<span class="fmt-keys">{item.keys}</span>{/if}
        {:else}
          {@render fmtGlyph(item.id)}
        {/if}
      </button>
    {/snippet}
    <div class="editor-toolbar" class:touch={$isAndroid} use:watchToolbarOverflow={{ editable, onOverflow: handleToolbarOverflow }}>
      <!-- The formatting row only when typing can change the note: on a
           read-only account or a remote-locked note it offered buttons that
           did nothing. The save state and ⋯ on the right stay. -->
      <div class="toolbar-actions" role={editable ? 'toolbar' : undefined} aria-label={editable ? 'Formatting' : undefined} use:rovingToolbar>
        {#if editable}
        <!-- Task 6.4: the row never wraps. Buttons that do not fit stay in the
             DOM, hidden and inert (so they keep a measurable width), and move
             from the right into the "More formatting" popover; the SAME
             fmtButton snippet and handlers render them there. -->
        {#each fmtItems as item, i (item.id)}
          {@render fmtButton(item, false, i >= fmtItems.length - overflowN)}
        {/each}
        {#if showMoreFmt}
          <button
            bind:this={moreFmtBtn}
            class="fmt-btn more-fmt-btn"
            type="button"
            title="More formatting"
            aria-label="More formatting"
            aria-haspopup="menu"
            aria-expanded={moreFmtOpen}
            onmousedown={(e) => e.preventDefault()}
            onclick={() => (moreFmtOpen = !moreFmtOpen)}
          ><Icon name="chevron-down" size={14} /></button>
          {#if moreFmtBtn}
            <Popover anchor={moreFmtBtn} bind:open={moreFmtOpen} onclose={() => (moreFmtOpen = false)}>
              <div class="fmt-menu" class:touch={$isAndroid} role="menu" aria-label="More formatting" data-testid="more-formatting-menu">
                {#each fmtItems.slice(fmtItems.length - overflowN) as item (item.id)}
                  {@render fmtButton(item, true, false)}
                {/each}
              </div>
            </Popover>
          {/if}
        {/if}
        {/if}
      </div>
      <!-- Spec 2026-10-20 §6.1: the save state as short text, then ⋯. Each
           short string's former sentence is its title and accessible name
           (saveState.title, editorSaveState.ts). Graph, the shortcuts cheat
           sheet and Delete moved from here into ⋯ (NoteMoreMenu). -->
      <div class="toolbar-right">
        <!-- The save word: routine progress, so it is NOT a live region (the
             One Voice Rule, editor/editorStatus.ts) — announcing Unsaved,
             Saving…, Sync pending, Synced on every autosave was noise to a
             screen reader (re-critique after #291). Always mounted: while a
             push is refused the word is held invisible, keeping its fixed
             width, so the formatting row does not reflow; the refused-push
             notice above the title says that state. -->
        {#if saveState}
          <span
            class="save-status"
            class:saving={saveState.kind === 'saving' || saveState.kind === 'unsaved'}
            class:draft={saveState.kind === 'draft'}
            class:saved={saveState.kind === 'saved'}
            class:held={saveState.kind === 'blocked'}
            aria-hidden={saveState.kind === 'blocked' ? 'true' : undefined}
            title={saveState.kind === 'blocked' ? undefined : saveState.title}
          >{saveState.text}</span>
        {/if}
        <!-- No toolbar copy of "Edited on another device": the notice row
             under the metadata line says it, always on screen, with the
             reassurance and the action. The duplicate reflowed four
             formatting buttons into More formatting at a narrow editor,
             mid-edit (final re-critique). -->
        {#if $workspaceModules.rightPane && !($isAndroid && $androidLayoutMode === 'phone')}
          <button
            class="fmt-btn context-pane-btn"
            class:active={$rightPaneOpen}
            type="button"
            title={`Context pane (${modKey}+Shift+\\)`}
            aria-label="Toggle context pane"
            aria-pressed={$rightPaneOpen}
            onclick={() => toggleRightPane()}
          ><Icon name="layers" size={14} /></button>
        {/if}
        <button
          bind:this={moreBtn}
          class="fmt-btn more-btn"
          type="button"
          title="Note actions"
          aria-label="Note actions"
          aria-haspopup="menu"
          aria-expanded={moreShown}
          onclick={toggleMore}
        ><Icon name="more" size={14} /></button>
      </div>
    </div>
    {/if}
    <!-- Always mounted while it has an anchor (only `open` toggles), so its
         ConfirmDialog survives the menu closing. Tags… anchors to #N when the
         metadata line shows it, else to whichever ⋯ opened the menu. -->
    {#if moreAnchor}
      <NoteMoreMenu
        note={$selectedNote}
        anchor={moreAnchor}
        open={moreShown}
        onclose={() => (moreOpen = false)}
        onFind={() => findCtrl.open()}
        onShowGraph={() => (showGraph = true)}
        onShortcuts={() => (showCheatsheet = true)}
        trustPending={!!trustChip}
        onMarkReviewed={markReviewedFromMenu}
        {reviewBlocked}
        onTags={() => { const a = metaTagsBtn ?? moreAnchor; if (a) openTags(a); }}
        showTags={!!meta && (meta.tagCount > 0 || meta.tagsEditable)}
      />
    {/if}

    {#if linkPrompt.open}
      <LinkPrompt
        bind:text={linkPrompt.text}
        bind:url={linkPrompt.url}
        bind:urlEl={linkPromptUrlEl}
        hasSelection={linkPrompt.hasSelection}
        touch={$isAndroid}
        onkey={onLinkPromptKey}
        onapply={applyLinkPrompt}
        oncancel={closeLinkPrompt}
      />
    {/if}

    {#if find.show}
      <FindBar
        bind:query={find.query}
        bind:replaceQuery={find.replaceQuery}
        bind:showReplace={find.showReplace}
        bind:inputEl={findInputEl}
        matchCount={find.matchCount}
        currentIdx={find.currentMatchIdx}
        error={find.error}
        matchCase={find.matchCase}
        regex={find.regex}
        touch={$isAndroid}
        paused={highlightsPaused}
        onfindinput={findCtrl.onFindInput}
        onreplaceinput={findCtrl.onReplaceInput}
        onfieldkey={findCtrl.onFindKey}
        onbarkey={findCtrl.onFindBarKey}
        ontoggle={findCtrl.toggleOption}
        onprev={findCtrl.prevMatch}
        onnext={findCtrl.nextMatch}
        onreplace={findCtrl.replaceCurrent}
        onreplaceall={findCtrl.replaceAll}
        onclose={findCtrl.close}
      />
    {/if}

    {#if meta}
      <!-- One line in place of the breadcrumb row, the centred date, the trust
           chip, the [[slug]] chip and the push/pin banners (spec 2026-10-20
           §6.1). The banners' sentences are in its status popover. -->
      <EditorMetaLine
        note={meta.note}
        accountLabel={meta.accountLabel}
        folderPath={meta.folderPath}
        onRevealFolder={revealFolder}
        status={meta.status}
        tagCount={meta.tagCount}
        tagsEditable={meta.tagsEditable}
        attachments={meta.attachments}
        onOpenTags={openTags}
        bind:tagsButton={metaTagsBtn}
      />
      {#if tagsAnchor}
        <TagsPopover
          anchor={tagsAnchor}
          open={tagsShown}
          onclose={() => (tagsOpen = false)}
          tags={currentTags}
          editable={meta.tagsEditable}
          suggestions={tagSuggestions}
          onAdd={addTagFromPopover}
          onRemove={removeTagFromPopover}
          onabandon={(ops) => handOffTagEdits(tagEditReceiver, tagsFor, ops)}
          readOnlyHint={meta.note.uuid?.startsWith('tmp:') ? null : 'Add or remove tags in Apple Notes.'}
          readOnlyReason={meta.note.uuid?.startsWith('tmp:') ? null : tagsReadOnlyReason}
        />
      {/if}
    {/if}

    <!-- The notices that need the user, in one stack: keepCaretStill holds
         the line being typed in place while a notice comes or goes above
         it, and the stack is the container its narrow layout queries. -->
    <div class="notice-stack" bind:this={noticeStackEl} use:keepCaretStill={{ body: editorEl, title: titleEl }}>
      <!-- The one live region for the notices (editor/editorStatus.ts): always
           mounted, so a notice's arrival is a change it announces. Each notice
           used to be its own role="status", inserted already full, which many
           screen readers do not announce, and which read its buttons out too
           (re-critique after #296). -->
      <span class="visually-hidden" role="status" aria-live="polite" data-testid="notice-announcer">{noticeAnnouncement}</span>
      <!-- First among the notices: the one that is about the text being typed.
           Shown on every layout (on phone the header carries only the label).
           The reassurance comes first; "Use other version" is the one way to
           drop the edits here, and asks before dropping any unsaved typing. -->
      {#if externalChangePending}
        <div bind:this={externalNoticeEl} class="meta-notice touched-notice external-notice" data-testid="external-change-notice">
          <span class="touched-notice-text">
            <span class="touched-notice-lead">{EXTERNAL_CHANGE_NOTICE}</span>
            <span class="touched-notice-detail">{EXTERNAL_CHANGE_DETAIL}</span>
            {#if otherVersionText}
              <details class="learn-more notice-details">
                <summary>See the other version</summary>
                <div class="other-version-text" data-testid="other-version">{otherVersionText}</div>
              </details>
            {/if}
          </span>
          <button type="button" class="ctx-suggestion-btn" title={USE_OTHER_VERSION_TITLE} onclick={useOtherVersion}>{USE_OTHER_VERSION_LABEL}</button>
        </div>
      {/if}
      <!-- A refused push: its one voice (editor/editorStatus.ts), said where
           the user is looking and announced. The text is safe on this
           device, so that leads; then what happened and what to do, in plain
           words, with the backend's own text behind Details. The buttons are
           the refusal class's own (noteStatus reasonForUser): Move to Notes
           for a folder the server refused, Try again where trying again can
           work, and a copy as a new note where the copy can sync. A note
           Apple has locked offers the copy only: a retry never works there. -->
      {#if blockedNotice}
        <div class="meta-notice blocked-notice" class:retrying={blockedNotice.retrying} data-testid="blocked-notice">
          <span class="touched-notice-text">
            <span class="blocked-notice-lead">{blockedNotice.lead}</span>
            <span class="touched-notice-detail">{blockedNotice.sentence}</span>
            {#if blockedNotice.detail}
              <details class="learn-more notice-details">
                <summary>Details</summary>
                <span class="notice-details-text">{blockedNotice.detail}</span>
              </details>
            {/if}
          </span>
          {#if blockedNotice.actions.includes('moveToRoot')}
            <button type="button" class="ctx-suggestion-btn" title="Move this note to Notes, the folder every account can sync" disabled={blockedNotice.retrying} onclick={moveToRootFolder}>{MOVE_TO_NOTES}</button>
          {/if}
          {#if blockedNotice.actions.includes('retry')}
            <button type="button" class="ctx-suggestion-btn" disabled={blockedNotice.retrying} onclick={retrySync}>Try again</button>
          {/if}
          {#if blockedNotice.actions.includes('copy')}
            <button type="button" class="ctx-suggestion-btn" title="Make a new note with this text" disabled={blockedNotice.retrying || !$selectedNote?.id} onclick={copyToNewNote}>{COPY_TO_NEW_NOTE}</button>
          {/if}
        </div>
      {/if}
      {#if conflictCopyNotice}
        <div class="meta-notice touched-notice conflict-copy-notice" data-testid="conflict-copy-notice">
          <span class="touched-notice-text"><span class="touched-notice-lead">{conflictCopyNotice.text}</span></span>
          <button type="button" class="ctx-suggestion-btn" onclick={openConflictOriginal}>Open original</button>
          <button type="button" class="ctx-suggestion-btn notice-dismiss" aria-label="Dismiss" title="Dismiss" onclick={() => (conflictCopyNotice = null)}><Icon name="close" size={12} /></button>
        </div>
      {/if}
      <!-- Read-only account (a backend whose `Writes.notes` is false):
           the backend refuses the save outright, so offering an editor that
           silently discards the user's typing would be worse than showing it
           locked. See `canWrite`. A visible notice, not a status in the line:
           it explains why typing does nothing. -->
      {#if !canWriteNotes}
        <div class="read-only-banner meta-notice" title="Read-only in Jodd for now — edit this note in Apple Notes and it will sync back.">
          Read-only in Jodd for now — edit this note in Apple Notes and it will sync back.
        </div>
      {/if}
      <!-- Not while a retry the user asked for runs: after Move to Notes it
           said "This note is in Notes. You're viewing Ideas." under the
           refusal, two notices for one action (re-critique after #296). -->
      {#if contextNoticeText && !blockedNotice?.retrying}
        <div class="context-notice meta-notice" class:two-lines={$isAndroid && $androidLayoutMode === 'phone'}>
          <span title={contextNoticeText}>{contextNoticeText}</span>
          <button type="button" onclick={closeContextNote}>Close note</button>
        </div>
      {/if}
      {#if chipSuggestion && canRelocate}
        <div class="meta-notice folder-suggestion" data-testid="folder-suggestion" title={chipSuggestion.reason ?? ''}>
          <span class="folder-suggestion-text">Suggested folder: <span class="ctx-suggestion-path">{chipSuggestion.path}</span></span>
          <button type="button" class="ctx-suggestion-btn" onclick={acceptFolderSuggestion}>Move</button>
          <button type="button" class="ctx-suggestion-btn" onclick={dismissFolderSuggestion}>Keep here</button>
        </div>
      {/if}
    </div>

    <!-- A one-row textarea that grows, so a long title wraps instead of
         being clipped — on every layout (phone: live pass 2026-10-21, "6
         Things You Should Never A"; tablet: Galaxy Tab S7 the same day, "…for
         basically fre"). It still holds one line: Enter goes to the body, and
         a pasted line break becomes a space (onTitleInput). -->
    <textarea
      class:find-current={find.show && find.currentInTitle}
      class="title-input"
      rows="1"
      enterkeyhint="next"
      bind:this={titleEl}
      bind:value={title}
      onkeydown={onTitleKeydown}
      onbeforeinput={onTitleBeforeInput}
      oninput={onTitleInput}
      onfocus={onTitleFocus}
      onclick={onTitleClick}
      onfocusin={onEditingFocusIn}
      onfocusout={(e) => {
        reselectTitleOnClick = false;
        onEditingFocusOut(e);
      }}
      placeholder="Title"
      aria-label="Note title"
      readonly={!editable}
    ></textarea>

    <!-- The invisible-title guard. A leading orphaned combining mark (e.g. a
         lone Thai sara-uee, U+0E37) is blank on Windows but real, stored, and
         synced to Apple, which draws it as a dotted circle plus the mark. Warn,
         show it the way iOS does, and offer a one-click removal rather than
         leaving the user with a title they cannot see. -->
    {#if titleHasOrphanMark}
      <div class="orphan-mark-warning">
        <span
          >This title starts with a hidden character that shows in Apple Notes as
          <strong>“{displayTitle(title)}”</strong>.</span
        >
        {#if editable}
          <button type="button" class="orphan-mark-remove" onclick={removeLeadingOrphanMarks}
            >Remove it</button
          >
        {/if}
      </div>
    {/if}

    {#if $workspaceModules.viewsProperties && $selectedNote?.account_id}
      <ViewPreview
        noteKey={noteKey($selectedNote)}
        accountId={$selectedNote.account_id}
        label={$selectedNote.label}
        title={title}
        getBody={() => wrapBody(editorEl?.innerHTML || '')}
        editRev={previewRev}
      />
    {/if}

    {#key editorRenderKey}
      <div
        class="editor-body"
        class:line-numbers={$lineNumbers}
        contenteditable={editable}
        bind:this={editorEl}
        oninput={onInput}
        onclick={onEditorClick}
        onmousemove={onEditorMouseMove}
        onscroll={onEditorScroll}
        onkeydown={onEditorKeydown}
        onkeyup={onEditorKeyup}
        onpaste={onEditorPaste}
        oncompositionstart={() => { composing = true; }}
        oncompositionend={() => { composing = false; }}
        role="textbox"
        aria-multiline="true"
        aria-label="Note body"
        aria-readonly={editable ? undefined : 'true'}
        tabindex={editable ? 0 : undefined}
        aria-activedescendant={activeCaretOption}
        onfocusin={onEditingFocusIn}
        onfocusout={(e) => { rememberCaret(); tabReleases = false; onEditingFocusOut(e); void onEditorFocusOut(); }}
        ondragover={(e) => { if (e.dataTransfer?.types?.includes('Files')) e.preventDefault(); }}
        ondrop={(e) => {
          const files = e.dataTransfer?.files;
          if (files?.length) {
            e.preventDefault();
            for (const f of Array.from(files)) void attachFile(f);
          }
        }}
        aria-describedby={`${caretListUid}-body-hint`}
        data-placeholder={bodyPlaceholder}
      ></div>
    {/key}
    <input
      bind:this={attachInputEl}
      type="file"
      multiple
      class="visually-hidden"
      aria-hidden="true"
      tabindex="-1"
      onchange={onAttachPicked}
    />
    <!-- ⋯ › Show line numbers: beside the body, never in it (it is saved).
         Keyed with editorRenderKey so switching notes never leaves stale marks
         attached to a detached editorEl. -->
    {#if $lineNumbers}{#key editorRenderKey}<LineGutter editor={editorEl} dataLines={propLines} />{/key}{/if}
    <span id={`${caretListUid}-body-hint`} class="visually-hidden">Tab indents. To leave the note, press Escape, then Tab.</span>
    <!-- documented exemption: the ⋯ in bodyPlaceholder lives inside a
         data-placeholder attribute string — an <Icon> component cannot be
         rendered inside an attribute value. -->
    {#if linkPicker.open && linkPicker.results.length}
      <LinkPicker results={linkPicker.results} activeIndex={linkPicker.index} style={linkPicker.style} touch={$isAndroid}
        id={`${caretListUid}-link`} onpick={linkPickerCtrl.pick} />
    {/if}
    {#if linkChip}
      <!-- Fixed at the viewport origin so the chip's absolute position uses
           the same coordinates as linkPickerStyle (the caret lists' fixed
           ones). The layer passes clicks through; the chip takes them. -->
      <div class="link-chip-layer" bind:this={linkChipLayerEl}>
        <LinkChip
          target={linkChip.target}
          preview={linkChip.preview}
          style={linkChip.style}
          ctx={linkCtrl.linkCtx}
          canEdit={editable}
          onclose={closeLinkChip}
        />
      </div>
    {/if}
    {#if hashtagPicker.items.length && !titleFocused}
      <HashtagPicker
        items={hashtagPicker.items}
        activeIndex={hashtagPicker.index}
        position={hashtagPicker.position}
        onPick={hashtagPickerCtrl.pick}
        touch={$isAndroid}
        id={`${caretListUid}-tag`}
      />
    {/if}
    {#if propState.picker && !titleFocused}
      <PropertyPicker
        items={propState.items}
        activeIndex={propState.index}
        position={propState.position}
        onPick={propCtrl.pickProperty}
        dateInput={propState.picker.trigger.kind === 'date'}
        dateValue={propState.dateValue}
        label={propState.picker.trigger.kind === 'key' ? 'Property keys' : propState.picker.trigger.kind === 'value' ? 'Values' : 'Dates'}
        touch={$isAndroid}
        id={`${caretListUid}-prop`}
        onFocusLeave={propCtrl.leavePicker}
        onEscape={propCtrl.escapePicker}
      />
    {/if}
    {#if propState.fixIt && !titleFocused}
      <div class="prop-fixit" style={propState.fixIt.style} data-testid="property-fixit">
        <button
          type="button"
          title={`Fix: ${propState.fixIt.label} (${altKey}+Enter)`}
          onpointerdown={(e) => e.preventDefault()}
          onmousedown={(e) => e.preventDefault()}
          onclick={propCtrl.acceptFixIt}
        >Fix: <span class="prop-fixit-text">{propState.fixIt.label}</span></button>
      </div>
    {/if}

    {#if !$workspaceModules.rightPane}
      <ConnectionsDisclosure
        sources={citations.length}
        links={connections.outgoing.length}
        backlinks={connections.backlinks.length}
        sourcesState={citationsFailed ? 'failed' : citationsLoading && !citations.length && !citationsSettled ? 'loading' : 'ok'}
        onRetrySources={refreshCitations}
      >
        <div class="connections">
          {#if connections.outgoing.length}
            <div class="conn-group">
              <span class="conn-label">→ Links to</span>
              {#each connections.outgoing as n (noteKey(n))}
                <button class="conn-link" type="button" title={n.title || 'Untitled'} onclick={() => openConnection(n)}
                  >{n.title || 'Untitled'}</button>
              {/each}
            </div>
          {/if}
          {#if connections.backlinks.length}
            <div class="conn-group">
              <span class="conn-label">← Linked from</span>
              {#each connections.backlinks as n (noteKey(n))}
                <button class="conn-link" type="button" title={n.title || 'Untitled'} onclick={() => openConnection(n)}
                  >{n.title || 'Untitled'}</button>
              {/each}
            </div>
          {/if}
          {#key $selectedNote ? noteKey($selectedNote) : ''}
            <SourceList urls={citations} loading={citationsLoading} failed={citationsFailed} onretry={refreshCitations} />
          {/key}
        </div>
      </ConnectionsDisclosure>
    {/if}

    <!-- The error bar moved to App.svelte's <ErrorBar />. `error` is a global
         store, and this editor is not always the mounted pane — App.svelte
         swaps it for TrashPreview in Recently Deleted — so a failure raised
         there rendered nowhere, then appeared under whatever note the user
         opened next. Do not re-add a copy here. -->

    {#if formatBarShown}
      <FormatBar commands={formatCommands} disabled={formatBarDisabled} pressed={formatBarPressed} />
    {/if}

    {#if textStyleOpen}
      <TextStyleModal current={textStyleCurrent} onpick={pickTextStyle} onclose={onTextStyleClose} />
    {/if}

    {#if confirmUseOther}
      <ConfirmDialog
        title="Use the other version?"
        message="Your latest edits on this device haven't been saved yet. Using the other device's version discards them."
        confirmLabel="Discard my edits"
        cancelLabel="Keep my edits"
        destructive
        onConfirm={confirmUseOtherVersion}
        onCancel={keepMyEdits}
      />
    {/if}
    {#if showCheatsheet}
      <ShortcutsCheatsheetModal {modKey} {altKey} isMacos={$isMacos} onclose={() => (showCheatsheet = false)} />
    {/if}

    {#if showGraph && $selectedNote}
      <Modal bind:this={graphModal} size="lg" phone="page" title="Note graph" onclose={() => (showGraph = false)}>
        {#if graphNodes.length === 0}
          <div class="graph-empty">Nothing connects to this note yet. Add a folder, a #tag, or a [[link]] and it will show up here.</div>
        {:else}
          <svg viewBox="0 0 600 400" class="graph-svg">
            {#each graphNodes as gn (gn.label)}
              <line x1="300" y1="200" x2={gn.x} y2={gn.y} class="g-edge g-{gn.kind}" />
            {/each}
            {#each graphNodes as gn (gn.label)}
              <!-- Every node is actionable: notes open, folders navigate,
                   tags filter. role/tabindex/keydown so the graph is usable
                   without a mouse — an SVG <g> is not focusable by default. -->
              <g
                class="g-node g-{gn.kind} clickable"
                role="button"
                tabindex="0"
                aria-label={gn.kind === 'folder'
                  ? `Go to folder ${gn.label}`
                  : gn.kind === 'tag'
                    ? `Filter by ${gn.label}`
                    : `Open note ${gn.label}`}
                onclick={() => openGraphNode(gn)}
                onkeydown={(e) => {
                  if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); openGraphNode(gn); }
                }}
              >
                <title>{gn.label}</title>
                <rect x={gn.x - 56} y={gn.y - 14} width="112" height="28" rx="9" />
                <text x={gn.x} y={gn.y}>{gtrunc(gn.label)}</text>
              </g>
            {/each}
            <g class="g-node g-center">
              <title>{$selectedNote.title || 'Untitled'}</title>
              <rect x="238" y="184" width="124" height="32" rx="9" />
              <text x="300" y="200">{gtrunc($selectedNote.title || 'Untitled')}</text>
            </g>
          </svg>
          <div class="graph-legend">
            <span class="lg lg-folder">folder</span>
            <span class="lg lg-tag">tag</span>
            <span class="lg lg-link">→ links to</span>
            <span class="lg lg-backlink">← linked from</span>
          </div>
        {/if}
      </Modal>
    {/if}

  </div>
{:else}
  <EmptyEditor
    bind:el={emptyEditorEl}
    kind={emptyKind}
    searchQuery={$searchQuery}
    viewHeadline={$selectedSmartFolder ? smartEmptyText($selectedSmartFolder) : `No notes in ${$listTitle}`}
    listTitle={$listTitle}
    canWrite={$currentAccountCanWrite}
    backendLabel={emptyBackendLabel}
    isMacos={$isMacos}
    {modKey}
    contextName={emptyContextName}
    onClearSearch={() => searchQuery.set('')}
    onNewNote={newNoteFromEmpty}
  />
{/if}

<style>
  .context-notice { color:var(--text); }
  .context-notice button { color:var(--text); background:var(--surface-editor); border:1px solid var(--border); border-radius:var(--radius-sm); padding:0 var(--space-2); font:inherit; cursor:pointer; }

  .editor-pane {
    flex: 1;
    display: flex;
    flex-direction: column;
    background: var(--surface-editor);
    height: 100dvh;
    overflow: hidden;
    /* Android draws edge to edge: the pane's last row (the Sources / Links
       disclosure) sat under the navigation bar and could not be tapped (live
       pass 2026-10-21). The same inset PhoneBar keeps; 0 on desktop. */
    box-sizing: border-box;
    padding-bottom: env(safe-area-inset-bottom);
  }
  /* The keyboard is up: it covers the navigation bar, and the format bar
     reserves its own room (.format-bar-shown .editor-body). */
  .editor-pane.format-bar-shown {
    padding-bottom: 0;
  }

  .editor-toolbar {
    display: flex;
    /* One row, always (Task 6.4): what does not fit moves into the More
       formatting menu instead of wrapping onto a second line. */
    flex-wrap: nowrap;
    gap: var(--space-2);
    align-items: center;
    justify-content: space-between;
    padding: 8px 20px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--surface-editor);
  }

  /* Save state, then ⋯, on the right (spec 2026-10-20 §6.1). */
  .toolbar-right {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    margin-left: auto;
    flex: 0 0 auto;
  }
  .toolbar-right .save-status { white-space: nowrap; }
  /* A fixed width for the save word, so the row does not reflow (and push a
     formatting button into More formatting and back) on every
     Unsaved → Saving… → Sync pending → Synced while typing. Right-aligned,
     against ⋯. The rarer, longer states may still widen it. */
  .toolbar-right .save-status:not(.external) {
    display: inline-block;
    min-width: 7em;
    text-align: right;
  }

  .save-status {
    font-size: var(--size-xs);
  }

  /* A refused push: the notice says it; the word keeps its slot, invisible. */
  .save-status.held { visibility: hidden; }
  .save-status.saving { color: var(--text-muted); }
  .save-status.saved { color: var(--text-muted); }
  /* Not amber: amber among the editor's states means another device or an
     agent touched this note (DESIGN.md, The Touched Amber Rule), and a draft
     is neither. Muted, as the phone header already shows it. */
  .save-status.draft { color: var(--text-muted); font-style: italic; }
  /* Field Instrument reads status like an instrument's display: the figures
     face (Geist Mono there), never the accent. */
  :global(:root[data-look='instrument']) .save-status { font-family: var(--font-mono); }


  .toolbar-actions {
    position: relative;
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-wrap: nowrap;
    align-items: center;
    gap: var(--space-1);
  }
  /* A button that moved into the menu: out of the flow but still laid out, so
     its width stays measurable. `inert` (on the element) takes it out of the
     tab order and the accessibility tree. */
  .toolbar-actions > .fmt-btn.fmt-overflowed {
    position: absolute;
    top: 0;
    left: 0;
    visibility: hidden;
    pointer-events: none;
  }
  .fmt-menu {
    display: flex;
    flex-direction: column;
    min-width: calc(var(--space-8) * 6);
    font-size: var(--size);
  }
  .fmt-btn.fmt-menu-item {
    justify-content: flex-start;
    gap: var(--space-3);
    width: 100%;
    padding: var(--space-1-5) var(--space-3);
    color: var(--text);
    border-radius: var(--radius-sm);
    text-align: left;
  }
  /* The shortcut, right-aligned and muted, as a native menu shows it. */
  .fmt-menu-item .fmt-keys {
    margin-left: auto;
    padding-left: var(--space-4);
    font-size: var(--size-xs);
    color: var(--text-muted);
  }
  .fmt-menu-item .fmt-glyph {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: var(--space-6);
  }

  .fmt-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    /* The overflow measurement (watchToolbarOverflow) reads each button's
       natural width: a button that shrank or wrapped its label would read
       narrower than it draws, and the row would keep one too many. */
    white-space: nowrap;
    flex-shrink: 0;
    /* The anchor for a group divider (::before). Lower in specificity than
       .fmt-overflowed's position: absolute, which must win. */
    position: relative;
    /* DESIGN.md: hit areas at least 28px on desktop (48px on touch, the
       .touch rules). Italic measured 19.6×23 before this. */
    min-height: var(--hit-target-desktop);
    min-width: var(--hit-target-desktop);
    padding: 4px 8px;
    background: none;
    border: none;
    border-radius: var(--radius-sm);
    cursor: pointer;
    font-size: var(--size);
    color: var(--text-muted);
    transition: background var(--dur-fast) var(--ease-out);
  }

  .fmt-btn:hover {
    background: var(--surface-hover);
  }
  .fmt-btn[aria-disabled='true'] {
    opacity: 0.45;
    cursor: default;
  }
  /* On: the caret or selection already has this mark (aria-pressed). The
     active overlay, as a selected list row has — a state, not amber. */
  .fmt-btn.fmt-pressed {
    background: var(--surface-active);
    color: var(--text);
  }
  /* The first button of a group: a hairline divider in the extra space
     before it. A margin, so watchToolbarOverflow counts it (it adds each
     button's left margin to its width). */
  .toolbar-actions > .fmt-btn.fmt-group-start {
    margin-left: var(--space-2);
  }
  .toolbar-actions > .fmt-btn.fmt-group-start::before {
    content: '';
    position: absolute;
    left: calc(-1 * (var(--space-2) + var(--space-1)) / 2);
    top: 25%;
    bottom: 25%;
    width: 1px;
    background: var(--border);
  }
  /* In the More formatting menu the same groups, by a rule above each. */
  .fmt-menu > .fmt-btn.fmt-group-start:not(:first-child) {
    border-top: 1px solid var(--border-subtle);
    border-radius: 0;
  }

  /* Painted by paintFindHighlights. :global because ::highlight() styles the
     element holding the text, and body markup comes from {@html} — unscoped.
     Each `-gone` rule MUST precede its active highlights: WebKit breaks
     equal-priority highlight ties by CSS source order, so a `-gone` rule
     declared later overwrites every active highlight on the second paint
     (measured 2026-11-29 in WKWebView — gotcha #34). */
  :global(::highlight(jodd-find-gone)) { background-color: transparent; }
  :global(::highlight(jodd-find)) { background-color: var(--accent-wash-strong); }
  /* The current match is a FILL, not a lighter/darker wash: --accent-tint
     beside the 20% wash measured nearly identical in WebKit, and ‹ › looked
     like they did nothing. Same pair as the primary buttons (AskJoddModal). */
  :global(::highlight(jodd-find-current)) { background-color: var(--accent-action); color: var(--text-inverse); }
  /* Links drawn by src/lib/links/paint.ts. Same two-highlight dance as Find:
     a range that stops being a link spends one paint in -gone (gotcha #34). */
  :global(::highlight(jodd-link-gone)) { color: inherit; text-decoration: none; }
  :global(::highlight(jodd-link)) { color: var(--accent-action); text-decoration: underline; }
  /* Recognized properties and due dates, drawn by src/lib/editor/propertyPaint.ts
     (spec 2026-11-19 §7): the key muted, the value as data, a due date by
     state — overdue red, today amber, later neutral — and a near miss of the
     property grammar a wavy underline. Same -gone dance (gotcha #34). */
  :global(::highlight(jodd-prop-gone)) { color: inherit; text-decoration: none; }
  :global(::highlight(jodd-prop-key)) { color: var(--text-muted); }
  :global(::highlight(jodd-prop-value)) { color: var(--accent-action); }
  :global(::highlight(jodd-due-overdue)) { color: var(--danger); }
  :global(::highlight(jodd-due-today)) { color: var(--accent-action); }
  :global(::highlight(jodd-due-future)) { color: var(--text-secondary); }
  :global(::highlight(jodd-due-done)) { color: var(--text-muted); }
  :global(::highlight(jodd-prop-warn)) { text-decoration: underline wavy var(--danger); }
  /* The fix-it offer under a wavy underline: a quiet chip, like the link chip. */
  .prop-fixit {
    position: fixed;
    z-index: var(--z-popover);
    max-width: min(340px, calc(100vw - 2 * var(--space-2)));
  }
  .prop-fixit button {
    display: flex;
    align-items: baseline;
    gap: var(--space-1);
    max-width: 100%;
    min-height: var(--hit-target-desktop);
    padding: var(--space-1) var(--space-2);
    background: var(--surface-panel);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-menu);
    font: inherit;
    color: var(--text-muted);
    cursor: pointer;
  }
  .prop-fixit button:hover {
    background: var(--surface-hover);
  }
  .prop-fixit-text {
    color: var(--text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  /* The notices in one column (keepCaretStill measures it; a flex column so
     its children's margins do not collapse through it and go unmeasured).
     Also the container the narrow layout below queries: not the pane, whose
     size containment would trap its position: fixed panels. */
  .notice-stack {
    display: flex;
    flex-direction: column;
    flex: none;
    min-width: 0;
    container-type: inline-size;
  }
  /* A narrow editor: the notice's text takes the full width and its buttons
     drop beneath it, instead of squeezing the reason into a column of two or
     three words at 350px (re-critique after #291). */
  @container (max-width: 480px) {
    .touched-notice,
    .blocked-notice {
      flex-wrap: wrap;
    }
    .touched-notice > .touched-notice-text,
    .blocked-notice > .touched-notice-text {
      flex-basis: 100%;
    }
  }
  /* The backend's own words for a refusal, for whoever needs them (a bug
     report, support): one click away, never the first thing read. The shared
     Learn more disclosure (App.svelte, DESIGN.md), its Amber Ink summary
     measured on the danger wash in tokens.test.ts; tightened to the notice. */
  .notice-details {
    margin: 0;
  }
  .editor-pane.touch .notice-details > summary {
    min-height: var(--touch-target);
  }
  /* The other device's version, read-only, before the user chooses: its own
     scroller, so a long note does not push the text down a screen. */
  .other-version-text {
    max-height: 12em;
    overflow-y: auto;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    margin-top: var(--space-1);
    padding: var(--space-1-5) var(--space-2);
    border-radius: var(--radius-sm);
    background: var(--surface-panel);
    color: var(--text);
  }
  .notice-details-text {
    display: block;
    overflow-wrap: anywhere;
    font-size: var(--size-xs);
  }

  /* One-line notices under the metadata line (spec 2026-10-20 §6.1): the
     whole-account read-only notice, the context notice and the folder
     suggestion. Each stays on one line; its text truncates, its buttons do
     not. */
  .meta-notice {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    margin: var(--space-1) calc(var(--space-6) + var(--space-1)) 0;
    font-size: var(--size-xs);
    color: var(--text-muted);
    line-height: var(--leading);
    white-space: nowrap;
  }
  .meta-notice > span {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .meta-notice > button {
    flex: none;
    /* 28px on desktop (DESIGN.md); 48px on Android, below. */
    min-height: var(--hit-target-desktop);
  }
  /* A warning may take two lines (copy rule): this one is the instruction
     that explains why typing does nothing, so it is not cut to one. */
  .read-only-banner {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
    white-space: normal;
  }
  /* Phone: the context notice's sentence names two places; two lines. */
  .context-notice.two-lines > span {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    white-space: normal;
  }
  .ctx-suggestion-path {
    color: var(--text-secondary);
  }
  .ctx-suggestion-btn {
    border: none;
    background: var(--surface-hover);
    color: var(--text-secondary);
    font: inherit;
    line-height: var(--leading);
    padding: 0 var(--space-1-5);
    border-radius: var(--radius-sm);
    cursor: pointer;
  }
  .ctx-suggestion-btn:hover {
    color: var(--accent-action);
  }
  /* Held while a retry the user asked for runs: visibly not pressable
     (DESIGN.md, disabled at 60%), so it does not read as broken. */
  .ctx-suggestion-btn:disabled {
    opacity: 0.6;
    cursor: default;
  }
  .ctx-suggestion-btn:disabled:hover {
    color: inherit;
  }
  /* Android: the notices' buttons ("Use other version", "Open original",
     Move / Keep here, Close note, Dismiss) are 48px hit areas, like the rest
     of the editor's chrome (step 4). The text stays the notice's size. */
  .editor-pane.touch .meta-notice > button {
    min-height: var(--touch-target);
    min-width: var(--touch-target);
  }
  .notice-dismiss {
    justify-content: center;
    min-width: var(--hit-target-desktop);
    display: inline-flex;
    align-items: center;
    align-self: stretch;
  }
  /* The collision and keep-both notices are what tell the user their text is
     safe, so they are the loudest notices, not the quietest: body-size ink on
     the touched-state wash (DESIGN.md, The Touched Amber Rule), wrapping on
     every layout instead of an 11px muted ellipsis ("Your edits her…" at
     390px, re-critique step 7). The reassurance leads; how the edits are kept
     follows as visible text, which touch can read (a title cannot). No side
     stripe: a wash, not an alert rail. */
  .touched-notice {
    align-items: flex-start;
    padding: var(--space-1-5) var(--space-2);
    border-radius: var(--radius-sm);
    background: var(--accent-wash);
    font-size: var(--size-sm);
    color: var(--text);
    white-space: normal;
  }
  .touched-notice > .touched-notice-text {
    flex: 1 1 auto;
    display: flex;
    flex-direction: column;
    overflow: visible;
  }
  .touched-notice-lead {
    font-weight: var(--weight-semibold);
  }
  .touched-notice-detail {
    color: var(--text-secondary);
  }
  .touched-notice > button {
    background: var(--surface-panel);
    color: var(--text);
  }
  /* A failure: the danger wash, the lead in Danger (measured on that wash
     over editor paper, tokens.test.ts auditWashChip), the reason in body ink. */
  .blocked-notice {
    align-items: flex-start;
    padding: var(--space-1-5) var(--space-2);
    border-radius: var(--radius-sm);
    background: var(--danger-wash);
    font-size: var(--size-sm);
    color: var(--text);
    white-space: normal;
  }
  .blocked-notice > .touched-notice-text {
    flex: 1 1 auto;
    display: flex;
    flex-direction: column;
    overflow: visible;
  }
  .blocked-notice-lead {
    font-weight: var(--weight-semibold);
    color: var(--danger);
  }
  /* Trying again: not a failure yet, so the lead is body ink; the box stays
     the same so nothing moves when the answer comes. */
  .blocked-notice.retrying .blocked-notice-lead {
    color: var(--text);
  }
  .blocked-notice > button {
    background: var(--surface-panel);
    color: var(--text);
  }
  .visually-hidden {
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

  .orphan-mark-warning {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 0 28px 8px;
    padding: 6px 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface-panel);
    color: var(--text-muted);
    font-size: var(--size-xs);
  }

  .orphan-mark-warning strong {
    color: var(--text);
    font-weight: var(--weight-semibold);
  }

  .orphan-mark-remove {
    flex: none;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    padding: 3px 10px;
    background: transparent;
    color: var(--text);
    font-size: var(--size-xs);
    cursor: pointer;
  }

  .orphan-mark-remove:hover {
    background: var(--surface-hover, var(--surface-panel));
  }

  .title-input {
    font-size: var(--size-xl);
    font-weight: var(--weight-bold);
    color: var(--text);
    line-height: var(--leading);
    border: none;
    outline: none;
    padding: 8px 28px 8px;
    background: transparent;
    width: 100%;
    font-family: var(--font-note);
  }

  /* Wraps and grows with its text instead of clipping (every layout). */
  textarea.title-input {
    display: block;
    resize: none;
    overflow: hidden;
    field-sizing: content;
    min-height: calc(var(--size-xl) * var(--leading) + 16px);
    overflow-wrap: anywhere;
  }

  /* The current find match is in the title (see findCurrentInTitle): the
     strong find wash behind the whole field, the match's own colour. */
  .title-input.find-current {
    background: var(--accent-wash-strong);
    border-radius: var(--radius-sm);
  }
  .title-input::placeholder {
    color: var(--text-muted);
  }

  .editor-body {
    flex: 1;
    padding: 8px 28px 28px;
    font-size: var(--size-md);
    line-height: var(--leading-body);
    color: var(--text);
    outline: none;
    overflow-y: auto;
    font-family: var(--font-note);
  }
  /* Room for LineGutter's numbers, right-aligned in the first
     --line-gutter-width of the padding. */
  .editor-pane {
    --line-gutter-width: var(--space-8);
  }
  .editor-body.line-numbers {
    padding-left: calc(var(--line-gutter-width) + var(--space-3));
  }

  /* The phone format bar (FormatBar.svelte) is fixed over the bottom of the
     pane, on the keyboard. The body is the scroller: scroll-padding keeps the
     caret's line above the bar when the browser scrolls it into view, and the
     extra bottom padding lets the last line scroll up past the bar at all.
     --kb-inset is the keyboard's overlap when the window does not resize
     (0 when it does, where the bar's bottom is the shrunk viewport's). */
  .format-bar-shown .editor-body {
    scroll-padding-bottom: calc(var(--touch-target) + var(--kb-inset, 0px));
    padding-bottom: calc(var(--space-6) + var(--space-1) + var(--touch-target) + var(--kb-inset, 0px));
  }

  /* Inline styles inside body_html win over anything we set on .editor-body,
     because they are element-level. 11 of 188 notes in a real vault carry
     font-family / background-color baked in by Apple Notes or by pasted
     content.

     Neutralised here at RENDER time, never by rewriting body_html -- that
     content round-trips to Apple Notes and mutating it is a correctness
     change dressed up as a styling one.

     Deliberately surgical. font-family and background-color are properties
     the app owns: a note has no legitimate reason to pick its own UI face,
     and a hardcoded white background is a dark-mode landmine. `color` is NOT
     overridden in general -- a span the user deliberately made red is
     content, and flattening it would be destroying information the user put
     there. Near-black is the exception, below. */
  .editor-body :global([style*='font-family']) {
    font-family: var(--font-note) !important;
  }
  /* Only NEAR-WHITE and faint-neutral backgrounds are neutralised, not every
     background-color. The blanket rule this replaces also erased a highlight
     the user deliberately applied in Apple Notes, which is content by exactly
     the argument used above to preserve `color`.

     Enumerated rather than computed, for two reasons. CSS cannot do luminance
     maths. And doing it in JS is not an option here: .editor-body IS the
     contenteditable whose innerHTML gets saved, so mutating its DOM would
     write the change back into body_html and out to Apple Notes — the one
     thing this whole override exists to avoid.

     Measured against the real vault (2026-07-29): across all 188 notes there
     are only four distinct background values — pure white (15 uses), off-white
     (2), and neutral black at 4% and 6% alpha (6 between them). All white or
     faint grey; zero highlights. The list below covers every one, plus the
     common spellings of white. A yellow, green or pink highlight matches
     nothing here and survives. Add a value if a new near-white turns up. */
  .editor-body :global([style*='background-color: rgb(255, 255, 255)' i]),
  .editor-body :global([style*='background-color:rgb(255,255,255)' i]),
  .editor-body :global([style*='background-color: rgb(253, 253, 252)' i]),
  .editor-body :global([style*='background-color: #fff' i]),
  .editor-body :global([style*='background-color:#fff' i]),
  .editor-body :global([style*='background-color: white' i]),
  .editor-body :global([style*='background-color: rgba(10, 10, 10, 0.0' i]),
  .editor-body :global([style*='background-color: rgba(0, 0, 0, 0.0' i]) {
    background-color: transparent !important;
  }
  /* Near-black TEXT, the other half of the same paste. Text copied from Gmail
     on the web carries `color: rgb(34, 34, 34); background-color: rgb(255,
     255, 255)` on every line: the rule above cleared the white, and the
     dark-grey text was left on the dark editor — a receipt-address note read
     as blank lines (live, 2026-11-12). A page's default text colour is not a
     choice the user made, so it takes the theme's: `inherit`, which reaches
     .editor-body's --text through any nesting of such spans. A red, a blue or
     any colour that is not near-black matches nothing here and survives.

     Matched as a whole declaration — at the start of the attribute or after
     "; " — so `background-color`, `border-color` and `caret-color` with the
     same value never match. The rgb() spellings only: that is how WebKit
     writes a colour into pasted HTML, and a hex prefix such as `#000` would
     also match `#0000ff`. Add a value if a new near-black turns up
     (designGuards.test.ts checks each one against real style strings). */
  .editor-body :global([style^='color: rgb(0, 0, 0)' i]),
  .editor-body :global([style*='; color: rgb(0, 0, 0)' i]),
  .editor-body :global([style^='color: rgba(0, 0, 0, ' i]),
  .editor-body :global([style*='; color: rgba(0, 0, 0, ' i]),
  .editor-body :global([style^='color: rgb(34, 34, 34)' i]),
  .editor-body :global([style*='; color: rgb(34, 34, 34)' i]),
  .editor-body :global([style^='color: rgb(32, 33, 36)' i]),
  .editor-body :global([style*='; color: rgb(32, 33, 36)' i]),
  .editor-body :global([style^='color: rgb(51, 51, 51)' i]),
  .editor-body :global([style*='; color: rgb(51, 51, 51)' i]) {
    color: inherit !important;
  }

  /* A <p> keeps the browser's one-line gap above and below. App.svelte's
     `* { margin: 0 }` reset had flattened it, so a note mixing <div> lines with
     <p> lines (a pasted list, an extraction, a wiki-link append) showed the <p>
     run packed tight where Gmail, and Apple's own HTML, set it apart (live
     2026-11-13: four <p> links, 13px gaps in Gmail, none in Jodd). In em, so it
     follows the note's font size. The first one sits flush under the title. */
  .editor-body :global(p) {
    margin: 1em 0;
  }
  .editor-body :global(p:first-child) {
    margin-top: 0;
  }

  /* Blockquote: visually distinct from regular text — left bar + indent +
     muted color so a `> ` line reads as a quote, not a paragraph. */
  .editor-body :global(blockquote) {
    margin: 6px 0;
    padding: 2px 0 2px 14px;
    border-left: 3px solid var(--accent);
    color: var(--text-secondary);
    font-style: italic;
  }
  /* Outline lists: indent + a distinct bullet per nesting level so Tab-nested
     items read as a hierarchy. :global — list markup is injected via innerHTML. */
  .editor-body :global(ul),
  .editor-body :global(ol) {
    padding-left: 26px;
    margin: 0;
  }
  /* Links in Jodd's text accent, not the webview's default blue: a plain
     click opens the link chip, Cmd/Ctrl+click opens them (onLinkClick). The
     underline stays so a link never rests on colour alone. */
  .editor-body :global(a) { color: var(--accent-action); }
  .editor-body :global(ul) { list-style: disc; }
  .editor-body :global(ul ul) { list-style: circle; }
  .editor-body :global(ul ul ul) { list-style: square; }

  .editor-body:empty::before {
    content: attr(data-placeholder);
    color: var(--text-muted);
    pointer-events: none;
  }

  .link-chip-layer {
    position: fixed;
    inset: 0;
    z-index: var(--z-popover);
    pointer-events: none;
  }

  .graph-empty {
    color: var(--text-muted);
    font-size: var(--size);
    text-align: center;
    padding: 40px 0;
  }

  /* Android, every layout: a finger-sized hit area (--touch-target, 48px) on
     every control in the editor's own chrome. From 700px Android renders the
     desktop toolbar, whose buttons were 22-25px tall; the find bar's were
     22px and the [[ picker's rows about 31px. The desktop sizes are
     untouched. The phone's own FormatBar and the metadata line (.meta-line
     .touch) already have theirs, and so do FindBar, LinkPrompt and
     LinkPicker, each in its own file. */
  .editor-toolbar.touch {
    padding-top: 0;
    padding-bottom: 0;
  }
  .editor-toolbar.touch .fmt-btn,
  .fmt-menu.touch .fmt-btn {
    min-height: var(--touch-target);
    min-width: var(--touch-target);
  }
  .graph-svg {
    width: 100%;
    height: auto;
    display: block;
  }
  .g-edge {
    stroke-width: 1.5;
  }
  .g-edge.g-folder { stroke: var(--graph-folder); }
  .g-edge.g-tag { stroke: var(--graph-tag); }
  .g-edge.g-link { stroke: var(--graph-link); }
  .g-edge.g-backlink { stroke: var(--graph-backlink); }
  .g-node rect { stroke-width: 1.2; }
  .g-node text {
    font-size: var(--size-xs);
    text-anchor: middle;
    dominant-baseline: middle;
    fill: var(--text);
  }
  .g-node.clickable { cursor: pointer; }
  .g-node.clickable:hover rect { filter: brightness(0.95); }
  /* brightness(0.95) darkens — right on the light fills, invisible on the dark
     theme's low-luminance ones, so dark lightens instead. Mirrors the token
     architecture exactly: the media query follows the OS, the attribute
     overrides it in both directions. `:not([data-theme='light'])` alone would
     be wrong — with no attribute set (System) it also matches a light OS. */
  @media (prefers-color-scheme: dark) {
    :global(:root:not([data-theme='light'])) .g-node.clickable:hover rect {
      filter: brightness(1.25);
    }
  }
  :global(:root[data-theme='dark']) .g-node.clickable:hover rect {
    filter: brightness(1.25);
  }
  .g-node.clickable:focus-visible { outline: none; }
  .g-node.clickable:focus-visible rect { stroke-width: 3; filter: brightness(1.1); }
  .g-center rect { fill: var(--accent-on-tint); stroke: var(--accent-on-tint); }
  .g-center text { fill: var(--surface-panel); font-weight: var(--weight-semibold); }
  .g-folder rect { fill: var(--graph-folder-fill); stroke: var(--graph-folder); }
  .g-tag rect { fill: var(--graph-tag-fill); stroke: var(--graph-tag); }
  .g-link rect { fill: var(--graph-link-fill); stroke: var(--graph-link); }
  .g-backlink rect { fill: var(--graph-backlink-fill); stroke: var(--graph-backlink); }
  .graph-legend {
    display: flex;
    gap: 12px;
    flex-wrap: wrap;
    margin-top: 8px;
    font-size: var(--size-xs);
    color: var(--text-muted);
  }
  /* documented exemption: ● here is a CSS content: bullet, not markup —
     an <Icon> component cannot be rendered inside a content: value. */
  .lg::before { content: '●'; margin-right: 4px; }
  .lg-folder::before { color: var(--graph-folder); }
  .lg-tag::before { color: var(--graph-tag); }
  .lg-link::before { color: var(--graph-link); }
  .lg-backlink::before { color: var(--graph-backlink); }

  /* The disclosure line owns the border and the horizontal padding. */
  .connections {
    display: flex;
    flex-direction: column;
    gap: 6px;
    flex-shrink: 0;
  }
  .conn-group {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .conn-label {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: var(--size-xs);
    font-weight: var(--weight-bold);
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--text-muted);
  }
  .conn-link {
    border: none;
    background: var(--surface-hover);
    color: var(--text-secondary);
    font-size: var(--size-sm);
    line-height: var(--leading);
    font-family: inherit;
    padding: 2px 9px;
    /* A chip: DESIGN.md's chips take the small radius, not a hand-set pill. */
    border-radius: var(--radius-sm);
    cursor: pointer;
    max-width: 220px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    text-decoration: none;
    display: inline-block;
  }
  .conn-link:hover {
    background: var(--accent-wash);
    color: var(--text);
  }
  .editor-body :global(.jodd-att-chip) {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    padding: var(--space-0-5) var(--space-2);
    margin: var(--space-0-5) var(--space-0-5);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-panel);
    color: var(--accent-action);
    font-size: var(--size-sm);
    line-height: var(--leading);
    cursor: pointer;
    user-select: none;
  }
  .editor-body :global(.jodd-att-chip:hover) {
    background: var(--surface-hover);
  }
  .editor-body :global(.jodd-att-size) {
    color: var(--text-muted);
    font-size: var(--size-xs);
  }

</style>
