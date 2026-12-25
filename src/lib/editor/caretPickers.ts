// `[[` LinkPicker and `#` HashtagPicker caret autocomplete controllers.
// Extracted from NoteEditor.svelte.
import { invoke } from '@tauri-apps/api/core';
import { get } from 'svelte/store';
import {
  capabilitiesByAccount,
  currentAccount,
  noteTagsByAccount,
  selectedNote,
  tagsByAccount,
} from '../stores/notes';
import { replaceRanges } from './bodyEdits';
import { tagsEditable, tagModelOf } from './bodyTags';
import {
  caretTextContext,
  enterPicks,
  hashtagQueryAtCaret,
  hashtagVocabulary,
  pickerKeyAction,
  rankTags,
} from './hashtagTrigger';
import {
  caretListInlineStyle,
  caretListPosition,
  HASHTAG_PICKER_MAX_HEIGHT,
  HASHTAG_PICKER_MAX_WIDTH,
  LINK_PICKER_MAX_HEIGHT,
  LINK_PICKER_MAX_WIDTH,
  type CaretLayoutContext,
  type CaretListPosition,
} from './caretPosition';

export type LinkCandidate = { uuid: string; title: string; label: string; slug: string };

export interface LinkPickerState {
  open: boolean;
  results: LinkCandidate[];
  index: number;
  style: string;
}

export function emptyLinkPickerState(): LinkPickerState {
  return { open: false, results: [], index: 0, style: '' };
}

export interface LinkPickerHost {
  getEditorEl: () => HTMLElement | undefined;
  getLayout: () => CaretLayoutContext;
  getState: () => LinkPickerState;
  setState: (patch: Partial<LinkPickerState>) => void;
  onInput: () => void;
}

export interface LinkPickerController {
  close: () => void;
  detect: () => void;
  pick: (c: LinkCandidate) => void;
  handleKeydown: (e: KeyboardEvent) => boolean;
}

export function createLinkPickerController(host: LinkPickerHost): LinkPickerController {
  let linkQuery = '';
  let linkAnchor: { node: Text; start: number; end: number } | null = null;
  let linkSeq = 0;

  function close() {
    linkAnchor = null;
    const state = host.getState();
    if (state.open || state.results.length) {
      host.setState({ open: false, results: [] });
    }
  }

  async function fetchResults() {
    const note = get(selectedNote);
    const accountId = note?.account_id ?? get(currentAccount);
    if (!accountId) {
      host.setState({ results: [] });
      return;
    }
    const seq = ++linkSeq;
    try {
      const res = await invoke<LinkCandidate[]>('search_note_links', { accountId, query: linkQuery });
      if (seq === linkSeq) {
        host.setState({
          results: res.filter((r) => r.uuid !== note?.uuid), // can't link to self
          index: 0,
        });
      }
    } catch {
      if (seq === linkSeq) host.setState({ results: [] });
    }
  }

  function detect() {
    const editorEl = host.getEditorEl();
    const sel = typeof window !== 'undefined' ? window.getSelection() : null;
    if (!sel || sel.rangeCount === 0 || !editorEl) return close();
    const range = sel.getRangeAt(0);
    const node = range.startContainer;
    if (!range.collapsed || node.nodeType !== 3 || !editorEl.contains(node)) return close();
    const before = (node as Text).data.slice(0, range.startOffset);
    const m = before.match(/\[\[([^\[\]\n]*)$/);
    if (!m) return close();
    // Don't trigger when the caret is INSIDE an already-completed [[link]].
    const after = (node as Text).data.slice(range.startOffset);
    if (/^[^[\n]*\]\]/.test(after)) return close();
    linkQuery = m[1];
    linkAnchor = { node: node as Text, start: range.startOffset - m[0].length, end: range.startOffset };
    const style = caretListInlineStyle(
      range.getBoundingClientRect(),
      LINK_PICKER_MAX_WIDTH,
      LINK_PICKER_MAX_HEIGHT,
      host.getLayout(),
    );
    host.setState({ style, open: true });
    void fetchResults();
  }

  function pick(c: LinkCandidate) {
    if (!linkAnchor) return;
    const editorEl = host.getEditorEl();
    const { node, start, end } = linkAnchor;
    if (!editorEl || !editorEl.contains(node) || end > node.data.length) {
      close();
      return;
    }
    const range = document.createRange();
    range.setStart(node, start);
    range.setEnd(node, end);
    replaceRanges(editorEl, [range], `[[${c.slug}]]`, { giveBackFocus: false });
    close();
    editorEl.focus();
    host.onInput(); // save + derive the edge
  }

  function handleKeydown(e: KeyboardEvent): boolean {
    const state = host.getState();
    if (!state.open || state.results.length === 0) return false;
    const a = pickerKeyAction(e.key, state.index, state.results.length, e);
    if (!a) return false;
    e.preventDefault();
    if (a === 'pick') pick(state.results[state.index]);
    else if (a === 'close') close();
    else host.setState({ index: a.move });
    return true;
  }

  return { close, detect, pick, handleKeydown };
}

export interface HashtagPickerState {
  items: string[];
  index: number;
  query: string;
  moved: boolean;
  position: CaretListPosition;
}

export function emptyHashtagPickerState(): HashtagPickerState {
  return { items: [], index: 0, query: '', moved: false, position: { left: 0, top: 0 } };
}

export interface HashtagPickerHost {
  getEditorEl: () => HTMLElement | undefined;
  isEditable: () => boolean;
  isLinkPickerOpen: () => boolean;
  getLayout: () => CaretLayoutContext;
  getState: () => HashtagPickerState;
  setState: (patch: Partial<HashtagPickerState>) => void;
  onInput: () => void;
}

export interface HashtagPickerController {
  close: () => void;
  detect: (followOnly?: boolean) => void;
  refreshOpen: () => void;
  dismiss: () => void;
  pick: (tag: string) => void;
  handleKeydown: (e: KeyboardEvent) => boolean;
}

export function createHashtagPickerController(host: HashtagPickerHost): HashtagPickerController {
  let hashtagAnchor: Range | null = null;
  let hashtagDismissed: { node: Node; offset: number } | null = null;

  function close() {
    if (host.getState().items.length) host.setState({ items: [] });
    if (hashtagAnchor) hashtagAnchor = null;
  }

  function detect(followOnly = false) {
    const editorEl = host.getEditorEl();
    const sel = typeof window !== 'undefined' ? window.getSelection() : null;
    if (!sel || sel.rangeCount === 0 || !editorEl || host.isLinkPickerOpen() || !host.isEditable()) {
      return close();
    }
    const note = get(selectedNote);
    const accountId = note?.account_id || get(currentAccount) || null;
    if (!note || !accountId) return close();
    if (!tagsEditable(tagModelOf(get(capabilitiesByAccount)[accountId], accountId))) return close();
    const range = sel.getRangeAt(0);
    const node = range.startContainer;
    if (!range.collapsed || node.nodeType !== 3 || !editorEl.contains(node)) return close();
    const ctx = caretTextContext(editorEl, node as Text, range.startOffset);
    const inCodeOrLink = (n: Node) => {
      const holder = n.parentElement?.closest('pre, code, a');
      return !!holder && editorEl.contains(holder);
    };
    const query = hashtagQueryAtCaret(ctx.before, inCodeOrLink(node));
    if (query === null || ctx.continuesWord) {
      hashtagDismissed = null;
      return close();
    }
    const hash = ctx.locate(ctx.before.length - query.length - 1);
    if (!hash || hash.node.data[hash.offset] !== '#' || inCodeOrLink(hash.node)) return close();
    const hashNode = hash.node;
    const at = hash.offset;
    if (hashtagDismissed && hashtagDismissed.node === hashNode && hashtagDismissed.offset === at) {
      return close();
    }
    if (
      followOnly &&
      !(hashtagAnchor && hashtagAnchor.startContainer === hashNode && hashtagAnchor.startOffset === at)
    ) {
      return close();
    }
    hashtagDismissed = null;
    const anchor = document.createRange();
    anchor.setStart(hashNode, at);
    anchor.setEnd(node, range.startOffset);
    const own = get(noteTagsByAccount).get(accountId)?.get(note.uuid) ?? [];
    const cloud = get(tagsByAccount).get(accountId) ?? [];
    const items = rankTags(query, hashtagVocabulary(cloud, own, query));
    const prev = host.getState().items;
    const patch: Partial<HashtagPickerState> = { query, items };
    if (items.length !== prev.length || items.some((t, i) => t !== prev[i])) {
      patch.index = 0;
      patch.moved = false;
    }
    hashtagAnchor = anchor;
    if (items.length) {
      const r = anchor.getBoundingClientRect();
      patch.position = caretListPosition(
        r,
        HASHTAG_PICKER_MAX_WIDTH,
        HASHTAG_PICKER_MAX_HEIGHT,
        host.getLayout(),
      );
    }
    host.setState(patch);
  }

  function refreshOpen() {
    if (host.getState().items.length) detect(true);
    else close();
  }

  function dismiss() {
    if (hashtagAnchor) {
      hashtagDismissed = { node: hashtagAnchor.startContainer, offset: hashtagAnchor.startOffset };
    }
    close();
  }

  function pick(tag: string) {
    const anchor = hashtagAnchor;
    close();
    const editorEl = host.getEditorEl();
    if (
      !anchor ||
      !editorEl ||
      !editorEl.contains(anchor.startContainer) ||
      !editorEl.contains(anchor.endContainer)
    ) {
      return;
    }
    if (anchor.startContainer.nodeType !== 3 || !anchor.toString().startsWith('#')) return;
    replaceRanges(editorEl, [anchor], `#${tag} `, { giveBackFocus: false });
    editorEl.focus();
    host.onInput(); // save + derive the tag
  }

  function handleKeydown(e: KeyboardEvent): boolean {
    const state = host.getState();
    if (state.items.length === 0 || e.metaKey || e.ctrlKey || e.altKey) return false;
    const a = pickerKeyAction(e.key, state.index, state.items.length, e);
    const picks = a === 'pick' && !e.shiftKey && enterPicks(state.query, state.items, state.moved);
    if (!a || (a === 'pick' && !picks)) return false;
    e.preventDefault();
    if (a === 'pick') pick(state.items[state.index]);
    else if (a === 'close') dismiss();
    else host.setState({ index: a.move, moved: true });
    return true;
  }

  return { close, detect, refreshOpen, dismiss, pick, handleKeydown };
}
