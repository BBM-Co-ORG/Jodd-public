// Find / Replace controller extracted from NoteEditor.svelte.
// Search and replace operate by walking text nodes in the contenteditable —
// preserves HTML structure and keeps the caret out of match highlights (gotcha #34).
import { noteKey } from '../noteIdentity';
import { replaceRanges } from './bodyEdits';
import { compileFind, findBodyMatches, expandReplacement, type LineMatch } from './findMatches';
import {
  FIND_INPUT_DELAY_MS,
  createDebounce,
  overlapsAny,
  recordBodyReplacements,
  recordReplaced,
  replaceAllInTitle,
  type Span,
} from './findReplace';
import type { Note } from '../types';

export type FindMatch =
  | { kind: 'title'; lm: LineMatch }
  | { kind: 'body'; lm: LineMatch; range: Range; absStart: number; absEnd: number };

export interface FindState {
  show: boolean;
  query: string;
  replaceQuery: string;
  showReplace: boolean;
  matchCount: number;
  currentMatchIdx: number;
  matchCase: boolean;
  regex: boolean;
  error: string;
  currentInTitle: boolean;
}

export function emptyFindState(): FindState {
  return {
    show: false,
    query: '',
    replaceQuery: '',
    showReplace: false,
    matchCount: 0,
    currentMatchIdx: 0,
    matchCase: false,
    regex: false,
    error: '',
    currentInTitle: false,
  };
}

export interface FindHost {
  getEditorEl: () => HTMLElement | undefined;
  getTitle: () => string;
  setTitle: (next: string) => void;
  getSelectedNote: () => Note | null;
  getInputEl: () => HTMLInputElement | undefined;
  setFindRanges: (bodyRanges: Range[], currentRange: Range | undefined) => void;
  onInput: () => void;
  getState: () => FindState;
  setState: (patch: Partial<FindState>) => void;
}

export interface FindController {
  onUserEdit: () => void;
  open: () => void;
  close: () => void;
  onFindInput: () => void;
  onReplaceInput: () => void;
  toggleOption: (option: 'case' | 'regex') => void;
  nextMatch: () => void;
  prevMatch: () => void;
  replaceCurrent: () => void;
  replaceAll: () => void;
  onFindKey: (e: KeyboardEvent) => void;
  onFindBarKey: (e: KeyboardEvent) => void;
  dispose: () => void;
}

export function createFindController(host: FindHost): FindController {
  // What Replace put in is not a match (findReplace.ts, `recordReplaced`):
  // the inserted text is remembered as offsets so the next find skips it.
  // Forgotten when the query, the replacement, an option, the note or its text changes.
  let replacedTitle: Span[] = [];
  let replacedBody: Span[] = [];
  let replacedNote = '';
  let replacing = false;

  function forgetReplaced() {
    replacedTitle = [];
    replacedBody = [];
  }

  function findAllMatches(query: string): FindMatch[] {
    const state = host.getState();
    const compiled = compileFind(query, { matchCase: state.matchCase, regex: state.regex });
    host.setState({ error: compiled.ok ? '' : compiled.error });
    if (!compiled.ok) return [];
    const note = host.getSelectedNote();
    const key = note ? noteKey(note) : '';
    if (key !== replacedNote) {
      forgetReplaced();
      replacedNote = key;
    }
    const out: FindMatch[] = [];

    // Title matches come first in the ordered sequence; the title is one line.
    const title = host.getTitle();
    if (title) {
      for (const lm of compiled.match(title)) {
        if (!overlapsAny(replacedTitle, lm.start, lm.end)) out.push({ kind: 'title', lm });
      }
    }

    // Then body matches in document order.
    const editorEl = host.getEditorEl();
    if (editorEl) {
      for (const b of findBodyMatches(editorEl, compiled.match)) {
        if (!overlapsAny(replacedBody, b.absStart, b.absEnd)) {
          out.push({ kind: 'body', lm: b.match, range: b.range, absStart: b.absStart, absEnd: b.absEnd });
        }
      }
    }

    return out;
  }

  function paintFindHighlights(matches: FindMatch[], currentIdx: number) {
    const current = matches[currentIdx];
    host.setState({ currentInTitle: current?.kind === 'title' });
    const bodyRanges = matches
      .filter((m): m is Extract<FindMatch, { kind: 'body' }> => m.kind === 'body')
      .map((m) => m.range);
    const currentRange = current?.kind === 'body' ? current.range : undefined;
    host.setFindRanges(bodyRanges, currentRange);
  }

  function clearFindHighlights() {
    paintFindHighlights([], 0);
  }

  function scrollToCurrentMatch(matches: FindMatch[], currentIdx: number) {
    const editorEl = host.getEditorEl();
    if (!editorEl) return;
    const m = matches[currentIdx];
    if (m?.kind !== 'body') return;
    const rect = m.range.getBoundingClientRect();
    const editorRect = editorEl.getBoundingClientRect();
    if (rect.bottom > editorRect.bottom || rect.top < editorRect.top) {
      (m.range.startContainer.parentElement || editorEl).scrollIntoView({ block: 'center' });
    }
  }

  function selectMatch(idx: number, { scroll = true }: { scroll?: boolean } = {}) {
    const matches = findAllMatches(host.getState().query);
    const count = matches.length;
    host.setState({ matchCount: count });
    if (!count) {
      clearFindHighlights();
      return;
    }
    const nextIdx = ((idx % count) + count) % count;
    host.setState({ currentMatchIdx: nextIdx });
    paintFindHighlights(matches, nextIdx);
    if (scroll) scrollToCurrentMatch(matches, nextIdx);
  }

  // Leaving the bar with Escape is the one moment the caret should go to the
  // match, so the user can edit right where they found it.
  function placeCaretOnCurrentMatch() {
    const state = host.getState();
    const matches = findAllMatches(state.query);
    if (!matches.length) return;
    const m = matches[Math.min(state.currentMatchIdx, matches.length - 1)];
    if (m.kind === 'title') {
      const input = document.querySelector('.title-input') as HTMLTextAreaElement | null;
      input?.focus();
      input?.setSelectionRange(m.lm.start, m.lm.end);
    } else {
      const editorEl = host.getEditorEl();
      if (!editorEl) return;
      editorEl.focus();
      const sel = window.getSelection();
      sel?.removeAllRanges();
      sel?.addRange(m.range);
    }
  }

  // Find searches once typing pauses (FIND_INPUT_DELAY_MS).
  const findInputDelay = createDebounce(() => selectMatch(0), FIND_INPUT_DELAY_MS);

  function onFindInput() {
    forgetReplaced();
    if (!host.getState().query) {
      findInputDelay.cancel();
      selectMatch(0, { scroll: false });
      return;
    }
    findInputDelay.call();
  }

  function onReplaceInput() {
    forgetReplaced();
    selectMatch(host.getState().currentMatchIdx);
  }

  function toggleOption(option: 'case' | 'regex') {
    const state = host.getState();
    if (option === 'case') host.setState({ matchCase: !state.matchCase });
    else host.setState({ regex: !state.regex });
    forgetReplaced();
    findInputDelay.cancel();
    selectMatch(0);
  }

  function nextMatch() {
    selectMatch(host.getState().currentMatchIdx + 1);
  }

  function prevMatch() {
    selectMatch(host.getState().currentMatchIdx - 1);
  }

  function replaceCurrent() {
    const state = host.getState();
    if (!state.query) return;
    const matches = findAllMatches(state.query);
    if (!matches.length) return;
    const idx = Math.min(state.currentMatchIdx, matches.length - 1);
    const m = matches[idx];
    const text = expandReplacement(state.replaceQuery, m.lm, state.regex);
    replacing = true;
    try {
      if (m.kind === 'title') {
        const title = host.getTitle();
        host.setTitle(title.slice(0, m.lm.start) + text + title.slice(m.lm.end));
        replacedTitle = recordReplaced(replacedTitle, m.lm.start, m.lm.end, text.length);
      } else {
        const editorEl = host.getEditorEl();
        if (editorEl) {
          replaceRanges(editorEl, [m.range], text);
          replacedBody = recordReplaced(replacedBody, m.absStart, m.absEnd, text.length);
        }
      }
      host.onInput();
    } finally {
      replacing = false;
    }
    // What was replaced dropped out of the list, so `idx` is now the next one.
    setTimeout(() => selectMatch(idx), 0);
  }

  function replaceAll() {
    const state = host.getState();
    if (!state.query) return;
    const matches = findAllMatches(state.query);
    if (!matches.length) return;
    replacing = true;
    try {
      // Title first, building the new title left to right.
      const inTitle = matches.filter((m): m is Extract<FindMatch, { kind: 'title' }> => m.kind === 'title');
      if (inTitle.length) {
        const texts = inTitle.map((m) => expandReplacement(state.replaceQuery, m.lm, state.regex));
        const next = replaceAllInTitle(host.getTitle(), inTitle.map((m) => m.lm), texts, replacedTitle);
        host.setTitle(next.title);
        replacedTitle = next.spans;
      }

      // Then the body — as edit commands, so one Cmd+Z undoes every replacement.
      const inBody = matches.filter((m): m is Extract<FindMatch, { kind: 'body' }> => m.kind === 'body');
      const editorEl = host.getEditorEl();
      if (inBody.length && editorEl) {
        const texts = inBody.map((m) => expandReplacement(state.replaceQuery, m.lm, state.regex));
        replaceRanges(editorEl, inBody.map((m) => m.range), texts);
        replacedBody = recordBodyReplacements(replacedBody, inBody, texts);
      }
      host.onInput();
    } finally {
      replacing = false;
    }
    setTimeout(() => selectMatch(0), 0);
  }

  function open() {
    host.setState({ show: true });
    setTimeout(() => host.getInputEl()?.focus(), 0);
  }

  function close() {
    host.setState({
      show: false,
      showReplace: false,
      query: '',
      replaceQuery: '',
      matchCount: 0,
      error: '',
    });
    forgetReplaced();
    findInputDelay.cancel();
    clearFindHighlights();
  }

  function onFindKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      findInputDelay.cancel();
      placeCaretOnCurrentMatch();
      close();
      return;
    }
    if (e.key === 'Enter') {
      e.preventDefault();
      // User committed — cancel any pending debounced selectMatch(0) so it
      // doesn't snap them back to the first match after they pressed Enter.
      findInputDelay.cancel();
      if (e.shiftKey) prevMatch();
      else nextMatch();
    }
  }

  // Esc from anywhere in the find bar closes it, not only from its two inputs.
  function onFindBarKey(e: KeyboardEvent) {
    if (e.key !== 'Escape' || e.defaultPrevented) return;
    const t = e.target as HTMLElement | null;
    if (t?.classList.contains('find-input')) return; // onFindKey handles it
    e.preventDefault();
    findInputDelay.cancel();
    placeCaretOnCurrentMatch();
    close();
  }

  return {
    onUserEdit() {
      if (!replacing) forgetReplaced();
    },
    open,
    close,
    onFindInput,
    onReplaceInput,
    toggleOption,
    nextMatch,
    prevMatch,
    replaceCurrent,
    replaceAll,
    onFindKey,
    onFindBarKey,
    dispose() {
      findInputDelay.cancel();
    },
  };
}
