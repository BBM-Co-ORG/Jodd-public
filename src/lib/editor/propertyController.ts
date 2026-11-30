// Property authoring, vocabulary loading, due-date picker, property scan, and Fix-It controller.
// Extracted from NoteEditor.svelte (spec 2026-11-19 §7).
import { invoke } from '@tauri-apps/api/core';
import { get } from 'svelte/store';
import { noteKey } from '../noteIdentity';
import { selectedNote } from '../stores/notes';
import { replaceRanges } from './bodyEdits';
import { markCaret, restoreCaret, type CaretMark } from './caretMemory';
import { caretTextContext, pickerKeyAction, type CaretTextContext } from './hashtagTrigger';
import { bodyLines, propertyRanges, rowText, type PropertyPaintItem } from './propertyPaint';
import {
  propertyTriggerAt,
  dateTriggerStart,
  rankKeys,
  rankValues,
  propertyEnterPicks,
  fixItEditAt,
  dateChoices,
  isoDay,
  type PropertyTrigger,
  type PropertyVocabulary,
  type PickerItem,
} from './propertyTrigger';
import { insertPropertyLine, applyFixIt, applyDueDate, caretBodyLine } from './propertyEdits';
import { parseDue, parsePropertyBlock, parsePropertyLine } from '../props/grammar';
import { bodyRange, taskBlock } from './formattingActions';
import {
  caretListPosition,
  PROPERTY_PICKER_MAX_HEIGHT,
  PROPERTY_PICKER_MAX_WIDTH,
  type CaretLayoutContext,
  type CaretListPosition,
} from './caretPosition';

export type PropPicker = {
  trigger: Exclude<PropertyTrigger, null>;
  /** Opened by Add property: `Key` is selected and is what a pick replaces. */
  placeholder: boolean;
  /** Opened by toolbar Due date: a pick sets the caret's task row's date. */
  toolbarDue: boolean;
  forNote: string;
  /** The caret when the list opened, for when the date field took focus. */
  mark: CaretMark | null;
  /** The note had no property block when the list opened (ruling R13). */
  blockless?: boolean;
  /** For toolbar Due date: the task row's text when the picker opened. */
  expectedRowText?: string;
};

export type FixItState = {
  forNote: string;
  line: number;
  expected: string;
  label: string;
  style: string;
};

export interface PropertyAuthoringState {
  picker: PropPicker | null;
  items: PickerItem[];
  index: number;
  moved: boolean;
  position: CaretListPosition;
  dateValue: string;
  fixIt: FixItState | null;
}

export function emptyPropertyState(): PropertyAuthoringState {
  return {
    picker: null,
    items: [],
    index: 0,
    moved: false,
    position: { left: 0, top: 0 },
    dateValue: '',
    fixIt: null,
  };
}

type CaretProperty = {
  trigger: PropertyTrigger;
  line: string;
  ctx: CaretTextContext;
  caret: Range;
  blockless: boolean;
};

const rectOfRange = (r: Range): DOMRect | null =>
  typeof r.getBoundingClientRect === 'function' ? r.getBoundingClientRect() : null;

/** A `: ` already after the key (Add property's line, a key being retyped) is part of what a key pick writes. */
function takeKeyColon(r: Range) {
  const n = r.endContainer;
  if (n.nodeType !== 3) return;
  const m = /^:[ \u00A0]*/.exec((n as Text).data.slice(r.endOffset));
  if (m) r.setEnd(n, r.endOffset + m[0].length);
}

/** The text a pick replaces: the key typed so far (and a `: ` after it), the value so far, or a partial date. */
function propertyPickRange(found: CaretProperty): Range | null {
  const t = found.trigger;
  if (!t) return null;
  const { ctx, line, caret } = found;
  const lineStart = ctx.before.length - line.length;
  const from =
    t.kind === 'key'
      ? lineStart
      : t.kind === 'value'
        ? ctx.before.length - t.prefix.length
        : lineStart + (dateTriggerStart(line) ?? line.length);
  const start =
    from >= ctx.before.length
      ? { node: caret.startContainer, offset: caret.startOffset }
      : ctx.locate(from);
  if (!start) return null;
  const r = document.createRange();
  r.setStart(start.node, start.offset);
  r.setEnd(caret.startContainer, caret.startOffset);
  if (t.kind === 'key') takeKeyColon(r);
  return r;
}

export interface PropertyControllerHost {
  getEditorEl: () => HTMLElement | undefined;
  isEditable: () => boolean;
  getLayout: () => CaretLayoutContext;
  hasBlockingPickerOpen: () => boolean;
  closeHashtagPicker: () => void;
  getState: () => PropertyAuthoringState;
  setState: (patch: Partial<PropertyAuthoringState>) => void;
  getPropLines: () => Set<number>;
  setPropLines: (lines: Set<number>) => void;
  setPropItems: (items: PropertyPaintItem[]) => void;
  onInput: () => void;
}

export interface PropertyController {
  scheduleScan: () => void;
  runScan: () => void;
  closePicker: (keepVocabulary?: boolean) => void;
  leavePicker: (to: EventTarget | null) => void;
  escapePicker: () => void;
  dismissPicker: () => void;
  detectPicker: (followOnly?: boolean) => void;
  refreshOpenPicker: () => void;
  pickProperty: (value: string) => void;
  addProperty: () => void;
  openDuePicker: () => void;
  closeFixIt: () => void;
  detectFixIt: () => void;
  acceptFixIt: () => void;
  handleKeydown: (e: KeyboardEvent, titleFocused: boolean) => boolean;
  dispose: () => void;
}

export function createPropertyController(host: PropertyControllerHost): PropertyController {
  // The caret line's text when Esc or a value pick closed the list: stays closed until that text changes.
  let propPickDismissed: string | null = null;
  // property_vocabulary, read once per opening for the note the list opened on; dropped when closed.
  let propVocab: PropertyVocabulary | null = null;
  let propVocabFor = '';
  let propVocabSeq = 0;
  let addingProperty = false;
  let propScanFrame = 0;

  function scheduleScan() {
    if (propScanFrame) return;
    propScanFrame = requestAnimationFrame(() => {
      propScanFrame = 0;
      runScan();
    });
  }

  function runScan() {
    const editorEl = host.getEditorEl();
    // "Today" is the device's local date when the note is painted, never stored.
    const items = editorEl ? propertyRanges(editorEl, new Date()) : [];
    const lines = new Set(items.filter((i) => i.kind === 'prop-key').map((i) => i.line));
    const prev = host.getPropLines();
    if (lines.size !== prev.size || [...lines].some((l) => !prev.has(l))) host.setPropLines(lines);
    host.setPropItems(items);
  }

  function closePicker(keepVocabulary = false) {
    const state = host.getState();
    const patch: Partial<PropertyAuthoringState> = {};
    if (state.picker) patch.picker = null;
    if (state.items.length) patch.items = [];
    if (patch.picker !== undefined || patch.items !== undefined) host.setState(patch);
    if (!keepVocabulary && (propVocab || propVocabFor)) {
      propVocab = null;
      propVocabFor = '';
      propVocabSeq++;
    }
  }

  function leavePicker(to: EventTarget | null) {
    const editorEl = host.getEditorEl();
    if (!(to instanceof Node && editorEl?.contains(to))) closePicker();
  }

  function escapePicker() {
    const p = host.getState().picker;
    closePicker();
    const editorEl = host.getEditorEl();
    if (p?.mark && editorEl) restoreCaret(editorEl, p.mark);
  }

  function caretProperty(): CaretProperty | null {
    const editorEl = host.getEditorEl();
    const sel = typeof window !== 'undefined' ? window.getSelection() : null;
    if (!sel || sel.rangeCount === 0 || !editorEl) return null;
    const caret = sel.getRangeAt(0);
    const node = caret.startContainer;
    if (!caret.collapsed || node.nodeType !== 3 || !editorEl.contains(node)) return null;
    const holder = node.parentElement?.closest('pre, code, a');
    if (holder && editorEl.contains(holder)) return null;
    const ctx = caretTextContext(editorEl, node as Text, caret.startOffset);
    const line = ctx.before.slice(ctx.before.lastIndexOf('\n') + 1);
    const lines = bodyLines(editorEl, (t) => parsePropertyLine(t) === null);
    const n = parsePropertyBlock(lines.map((l) => l.text)).length;
    const i = caretBodyLine(lines, node, caret.startOffset);
    const inBlock = i >= 0 && i <= n && lines[i].at[0] !== null ? i : null;
    return { trigger: propertyTriggerAt(inBlock, line), line, ctx, caret, blockless: n === 0 };
  }

  function dismissPicker() {
    const p = host.getState().picker;
    closePicker();
    if (p && !p.placeholder && !p.toolbarDue) propPickDismissed = caretProperty()?.line ?? null;
  }

  function propertyItems(t: Exclude<PropertyTrigger, null>): PickerItem[] {
    if (t.kind === 'date') return dateChoices(new Date()).map((c) => ({ ...c, detail: c.value }));
    const vocab = propVocab ?? [];
    const list = t.kind === 'key' ? rankKeys(t.prefix, vocab) : rankValues(t.key, t.prefix, vocab);
    return list.map((v) => ({ label: v, value: v }));
  }

  function showPicker(p: PropPicker, rect: DOMRect | null) {
    const state = host.getState();
    const items = propertyItems(p.trigger);
    const changed =
      items.length !== state.items.length ||
      items.some((it, i) => it.value !== state.items[i]?.value);
    const patch: Partial<PropertyAuthoringState> = {
      picker: p,
      items,
    };
    if (changed) {
      patch.index = 0;
      patch.moved = false;
    }
    if (rect) {
      patch.position = caretListPosition(
        rect,
        PROPERTY_PICKER_MAX_WIDTH,
        PROPERTY_PICKER_MAX_HEIGHT,
        host.getLayout(),
      );
    }
    host.setState(patch);
    if (p.trigger.kind !== 'date') void loadVocabulary(p.forNote);
  }

  async function loadVocabulary(forNote: string) {
    if (propVocabFor === forNote) return;
    const note = get(selectedNote);
    if (!note || noteKey(note) !== forNote) return;
    propVocabFor = forNote;
    const seq = ++propVocabSeq;
    let vocab: PropertyVocabulary = [];
    try {
      vocab = await invoke<PropertyVocabulary>('property_vocabulary', { accountId: note.account_id });
    } catch {
      vocab = [];
    }
    const picker = host.getState().picker;
    if (seq !== propVocabSeq || !picker || picker.forNote !== forNote) return;
    propVocab = vocab;
    showPicker(picker, null);
  }

  function detectPicker(followOnly = false) {
    if (addingProperty) return;
    const editorEl = host.getEditorEl();
    if (!editorEl || !host.isEditable() || host.hasBlockingPickerOpen()) return closePicker();
    const note = get(selectedNote);
    if (!note) return closePicker();
    const found = caretProperty();
    if (!found || !found.trigger || found.ctx.continuesWord) {
      propPickDismissed = null;
      return closePicker();
    }
    if (propPickDismissed !== null && propPickDismissed === found.line) return closePicker();
    propPickDismissed = null;
    const t = found.trigger;
    const open = host.getState().picker;
    if (followOnly && !(open && !open.placeholder && !open.toolbarDue && open.trigger.kind === t.kind)) {
      return closePicker();
    }
    const forNote = noteKey(note);
    if (open && open.forNote !== forNote) closePicker();
    if (t.kind === 'date') host.setState({ dateValue: isoDay(new Date()) });
    showPicker(
      {
        trigger: t,
        placeholder: false,
        toolbarDue: false,
        forNote,
        mark: markCaret(editorEl),
        blockless: found.blockless,
      },
      rectOfRange(found.caret),
    );
  }

  function refreshOpenPicker() {
    const open = host.getState().picker;
    if (open && !open.placeholder && !open.toolbarDue) detectPicker(true);
    else if (open) closePicker();
  }

  function pickProperty(value: string) {
    const p = host.getState().picker;
    const editorEl = host.getEditorEl();
    const note = get(selectedNote);
    if (!p || !editorEl || !note || noteKey(note) !== p.forNote) return closePicker();
    if (p.mark && (p.toolbarDue || document.activeElement !== editorEl)) restoreCaret(editorEl, p.mark);
    if (p.toolbarDue) {
      const row = taskBlock(editorEl);
      closePicker();
      if (row && applyDueDate(editorEl, row, value, p.expectedRowText)) {
        editorEl.focus();
        host.onInput();
      }
      return;
    }
    let range: Range | null = null;
    let text = value;
    if (p.trigger.kind === 'key') text = `${value}: `;
    if (p.placeholder) {
      const sel = window.getSelection();
      range = sel && sel.rangeCount ? sel.getRangeAt(0).cloneRange() : null;
      if (range && editorEl.contains(range.startContainer)) takeKeyColon(range);
      else range = null;
    } else {
      const found = caretProperty();
      if (found?.trigger && found.trigger.kind === p.trigger.kind) range = propertyPickRange(found);
    }
    // A key pick leads straight on to its values: keep the vocabulary.
    closePicker(p.trigger.kind === 'key');
    if (!range) return;
    replaceRanges(editorEl, [range], text, { giveBackFocus: false });
    editorEl.focus();
    // A finished value stays closed until its line changes: Enter after it is a new line.
    if (p.trigger.kind === 'value') propPickDismissed = caretProperty()?.line ?? null;
    host.onInput(); // save + derive; after a key, opens that key's values
  }

  function closeFixIt() {
    if (host.getState().fixIt) host.setState({ fixIt: null });
  }

  function addProperty() {
    const editorEl = host.getEditorEl();
    const note = get(selectedNote);
    if (!editorEl || !host.isEditable() || !note) return;
    host.closeHashtagPicker();
    closeFixIt();
    closePicker();
    addingProperty = true;
    let at = -1;
    try {
      at = insertPropertyLine(editorEl);
    } finally {
      addingProperty = false;
    }
    host.onInput();
    if (at < 0) return;
    const sel = window.getSelection();
    const r = sel && sel.rangeCount ? sel.getRangeAt(0) : null;
    showPicker(
      {
        trigger: { kind: 'key', prefix: '' },
        placeholder: true,
        toolbarDue: false,
        forNote: noteKey(note),
        mark: markCaret(editorEl),
      },
      r ? rectOfRange(r) : null,
    );
  }

  function openDuePicker() {
    const editorEl = host.getEditorEl();
    const note = get(selectedNote);
    if (!editorEl || !host.isEditable() || !note) return;
    const row = taskBlock(editorEl);
    if (!row) return;
    host.closeHashtagPicker();
    closeFixIt();
    const expectedRowText = rowText(row).text;
    host.setState({ dateValue: parseDue(expectedRowText) ?? isoDay(new Date()) });
    const r = bodyRange(editorEl);
    showPicker(
      {
        trigger: { kind: 'date' },
        placeholder: false,
        toolbarDue: true,
        forNote: noteKey(note),
        mark: markCaret(editorEl),
        expectedRowText,
      },
      r ? rectOfRange(r) : row.getBoundingClientRect(),
    );
  }

  function detectFixIt() {
    const editorEl = host.getEditorEl();
    const note = get(selectedNote);
    const sel = typeof window !== 'undefined' ? window.getSelection() : null;
    if (!editorEl || !host.isEditable() || !note || !sel || sel.rangeCount === 0) return closeFixIt();
    const caret = sel.getRangeAt(0);
    if (!editorEl.contains(caret.startContainer)) return closeFixIt();
    const lines = bodyLines(editorEl, (t) => parsePropertyLine(t) === null);
    const i = caretBodyLine(lines, caret.startContainer, caret.startOffset);
    const fix = i < 0 ? null : fixItEditAt(lines.map((l) => l.text), i, new Date());
    if (fix === null) return closeFixIt();
    const a = lines[i].at.find((x) => x !== null);
    let rect: DOMRect | null = null;
    if (a) {
      const r = document.createRange();
      r.setStart(a.node, a.offset);
      r.collapse(true);
      rect = rectOfRange(r);
    }
    const p = caretListPosition(
      rect ?? rectOfRange(caret) ?? ({ left: 0, top: 0, bottom: 0 } as DOMRect),
      PROPERTY_PICKER_MAX_WIDTH,
      48,
      host.getLayout(),
    );
    const vertical = p.top !== undefined ? `top:${p.top}px` : `bottom:${p.bottom}px`;
    host.setState({
      fixIt: {
        forNote: noteKey(note),
        line: i,
        expected: lines[i].text,
        label: fix.label,
        style: `left:${p.left}px; ${vertical}`,
      },
    });
  }

  function acceptFixIt() {
    const f = host.getState().fixIt;
    closeFixIt();
    const editorEl = host.getEditorEl();
    const note = get(selectedNote);
    if (!f || !editorEl || !note || noteKey(note) !== f.forNote) return;
    if (applyFixIt(editorEl, f.line, f.expected, new Date())) {
      editorEl.focus();
      host.onInput();
    }
  }

  function handleKeydown(e: KeyboardEvent, titleFocused: boolean): boolean {
    const state = host.getState();
    // Alt+Enter accepts an active fix-it chip for keyboard users without
    // colliding with Mod+Enter (open link) or plain Enter (newline).
    if (
      state.fixIt &&
      !titleFocused &&
      e.altKey &&
      !e.metaKey &&
      !e.ctrlKey &&
      !e.shiftKey &&
      e.key === 'Enter' &&
      !e.isComposing
    ) {
      e.preventDefault();
      acceptFixIt();
      return true;
    }
    const propPicker = state.picker;
    if (propPicker && state.items.length > 0 && !e.metaKey && !e.ctrlKey && !e.altKey) {
      const a = pickerKeyAction(e.key, state.index, state.items.length, e);
      const prefix = propPicker.trigger.kind === 'date' ? '' : propPicker.trigger.prefix;
      const asked = propPicker.placeholder || propPicker.toolbarDue;
      const onlyIfMoved = propPicker.trigger.kind === 'key' && propPicker.blockless;
      if (onlyIfMoved && a && a !== 'close') {
        // Leave arrows/Enter/Tab to the editor on a blockless note's prose line.
      } else {
        const picks =
          a === 'pick' &&
          !e.shiftKey &&
          (asked ||
            propertyEnterPicks(
              prefix,
              state.items.map((i) => i.value),
              state.moved,
              onlyIfMoved,
            ));
        if (a && (a !== 'pick' || picks)) {
          e.preventDefault();
          if (a === 'pick') pickProperty(state.items[state.index].value);
          else if (a === 'close') dismissPicker();
          else host.setState({ index: a.move, moved: true });
          return true;
        }
      }
    }
    return false;
  }

  return {
    scheduleScan,
    runScan,
    closePicker,
    leavePicker,
    escapePicker,
    dismissPicker,
    detectPicker,
    refreshOpenPicker,
    pickProperty,
    addProperty,
    openDuePicker,
    closeFixIt,
    detectFixIt,
    acceptFixIt,
    handleKeydown,
    dispose() {
      if (propScanFrame) cancelAnimationFrame(propScanFrame);
      propScanFrame = 0;
    },
  };
}
