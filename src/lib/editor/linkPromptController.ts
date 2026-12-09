// LinkPrompt controller helpers extracted from NoteEditor.svelte.
// Tauri 2's WKWebView silently suppresses window.prompt(), so we render a small
// in-editor popover instead. Selection is captured before the popover steals
// focus, then restored on submit.
import { escapeAttr, escapeText } from './formattingActions';

export interface LinkPromptState {
  open: boolean;
  url: string;
  text: string;
  hasSelection: boolean;
  savedRange: Range | null;
  /** The existing `<a>` being edited, or null when creating a new link. */
  editing: HTMLAnchorElement | null;
  /** The anchor's text when the edit began: unchanged text means a URL-only edit. */
  editingText: string;
}

export function emptyLinkPrompt(): LinkPromptState {
  return {
    open: false,
    url: '',
    text: '',
    hasSelection: false,
    savedRange: null,
    editing: null,
    editingText: '',
  };
}

export function focusLinkPromptInput(getEl: () => HTMLInputElement | null): void {
  // setTimeout 0 lets Svelte mount the input before we focus it.
  setTimeout(() => {
    const el = getEl();
    el?.focus();
    el?.select();
  }, 0);
}

export function createNewLinkPromptState(): LinkPromptState {
  const sel = window.getSelection();
  let savedRange: Range | null = null;
  let hasSelection = false;
  let text = '';
  if (sel && sel.rangeCount > 0) {
    savedRange = sel.getRangeAt(0).cloneRange();
    hasSelection = sel.toString().length > 0;
    text = hasSelection ? sel.toString() : '';
  }
  return {
    open: true,
    url: 'https://',
    text,
    hasSelection,
    savedRange,
    editing: null,
    editingText: '',
  };
}

export function createEditLinkPromptState(
  a: HTMLAnchorElement,
  editorEl: HTMLElement | undefined,
): LinkPromptState | null {
  if (!editorEl?.contains(a)) return null;
  const text = a.textContent ?? '';
  return {
    open: true,
    url: a.getAttribute('href') ?? '',
    text,
    hasSelection: false, // show the text field: the label is editable too
    savedRange: null,
    editing: a,
    editingText: text,
  };
}

export function closeLinkPromptState(state: LinkPromptState): LinkPromptState {
  return {
    ...state,
    open: false,
    savedRange: null,
    editing: null,
    editingText: '',
  };
}

export interface ApplyLinkPromptHost {
  editorEl: HTMLElement | undefined;
  getEditGeneration: () => number;
  onInput: () => void;
  onClose: () => void;
}

/**
 * Replace `a` with the edited link in ONE edit command, so one Undo restores
 * it. A URL-only edit keeps everything else: the anchor is cloned and only
 * its href changes, so `<b>` inside it, a linked `<img>`, its spacing and its
 * other attributes survive. Only a changed label rebuilds the link from the
 * typed text, as typed (never trimmed: "link " + "now" must not merge).
 */
function replaceLink(
  state: LinkPromptState,
  a: HTMLAnchorElement,
  url: string,
  host: ApplyLinkPromptHost,
): void {
  const text = state.text;
  const textChanged = text !== state.editingText;
  host.onClose();
  const sel = window.getSelection();
  // The body may have been replaced under the prompt (a note switch, a
  // re-render): then there is nothing left to edit.
  if (!sel || !host.editorEl?.contains(a)) return;
  const range = document.createRange();
  range.selectNode(a);
  sel.removeAllRanges();
  sel.addRange(range);
  // As removeLink: the webview's own `input` event already ran onInput.
  let html: string;
  if (textChanged) {
    html = `<a href="${escapeAttr(url)}">${escapeText(text.trim() ? text : url)}</a>`;
  } else {
    const clone = a.cloneNode(true) as HTMLAnchorElement;
    clone.setAttribute('href', url);
    html = clone.outerHTML;
  }
  const generation = host.getEditGeneration();
  document.execCommand('insertHTML', false, html);
  if (host.getEditGeneration() === generation) host.onInput();
}

export function applyLinkPromptState(state: LinkPromptState, host: ApplyLinkPromptHost): void {
  const url = state.url.trim();
  if (!url || url === 'https://') {
    host.onClose();
    return;
  }
  if (state.editing) {
    replaceLink(state, state.editing, url, host);
    return;
  }
  // Restore the saved selection so createLink / insertHTML targets the
  // original caret position instead of the popover input.
  if (state.savedRange) {
    const sel = window.getSelection();
    if (sel) {
      sel.removeAllRanges();
      sel.addRange(state.savedRange);
    }
  }
  if (state.hasSelection) {
    document.execCommand('createLink', false, url);
  } else {
    const label = (state.text || url).trim();
    document.execCommand(
      'insertHTML',
      false,
      `<a href="${escapeAttr(url)}">${escapeText(label)}</a>`,
    );
  }
  host.onClose();
  host.onInput();
}

export function handleLinkPromptKey(
  e: KeyboardEvent,
  onApply: () => void,
  onClose: () => void,
): void {
  if (e.key === 'Enter') {
    e.preventDefault();
    onApply();
  } else if (e.key === 'Escape') {
    e.preventDefault();
    onClose();
  }
}
