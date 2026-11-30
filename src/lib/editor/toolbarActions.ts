// Toolbar items, pressed-state reader, and Svelte actions extracted from NoteEditor.svelte.
import { tick } from 'svelte';
import { overflowWithMore } from './toolbarOverflow';

export type FmtId =
  | 'bold'
  | 'italic'
  | 'underline'
  | 'strike'
  | 'link'
  | 'attach'
  | 'heading'
  | 'quote'
  | 'code'
  | 'bullets'
  | 'numbered'
  | 'task'
  | 'property'
  | 'due';

// Three groups, in this order, with a divider between them: what changes
// the letters (inline), what changes the line (block), and what inserts
// something (insert). Overflow takes from the right, so `insert` moves into
// More formatting first and the inline marks last.
export type FmtGroup = 'inline' | 'block' | 'insert';

export type FmtItem = {
  id: FmtId;
  /** The accessible name, always set: a glyph ("B", "Aa", "1.") is not a name. */
  label: string;
  /** The tooltip: the name and its shortcut. */
  title: string;
  /** The shortcut alone, for the More formatting menu's right column. */
  keys?: string;
  group: FmtGroup;
  run: () => void;
  /** Shown but inert (aria-disabled, so it keeps its place and its title explains). */
  disabled?: boolean;
};

export type PressableId = 'bold' | 'italic' | 'underline' | 'strike' | 'code' | 'quote' | 'bullets' | 'numbered';

export const PRESSABLE: readonly PressableId[] = [
  'bold',
  'italic',
  'underline',
  'strike',
  'code',
  'quote',
  'bullets',
  'numbered',
];

export interface BuildFormatItemsOpts {
  modKey: string;
  altKey: string;
  canAttach: boolean;
  viewsProperties: boolean;
  caretOnTask: boolean;
  handlers: {
    bold: () => void;
    italic: () => void;
    underline: () => void;
    strike: () => void;
    code: () => void;
    heading: () => void;
    quote: () => void;
    bullets: () => void;
    numbered: () => void;
    task: () => void;
    link: () => void;
    attach: () => void;
    property: () => void;
    due: () => void;
  };
}

export function buildFormatItems(opts: BuildFormatItemsOpts): FmtItem[] {
  const { modKey, altKey, canAttach, viewsProperties, caretOnTask, handlers } = opts;
  return [
    { id: 'bold', label: 'Bold', title: `Bold (${modKey}+B)`, keys: `${modKey}+B`, group: 'inline', run: handlers.bold },
    { id: 'italic', label: 'Italic', title: `Italic (${modKey}+I)`, keys: `${modKey}+I`, group: 'inline', run: handlers.italic },
    { id: 'underline', label: 'Underline', title: `Underline (${modKey}+U)`, keys: `${modKey}+U`, group: 'inline', run: handlers.underline },
    { id: 'strike', label: 'Strikethrough', title: `Strikethrough (${modKey}+Shift+X)`, keys: `${modKey}+Shift+X`, group: 'inline', run: handlers.strike },
    { id: 'code', label: 'Inline code', title: `Inline code (${modKey}+E)`, keys: `${modKey}+E`, group: 'inline', run: handlers.code },
    // Aa: the same Title / Heading / Subheading / Body sheet as the phone's
    // format bar, Apple Notes' own names, instead of a bare "H" that only
    // ever made a Heading 2.
    { id: 'heading', label: 'Text style', title: `Text style (${modKey}+${altKey}+1/2/3)`, keys: `${modKey}+${altKey}+1/2/3`, group: 'block', run: handlers.heading },
    { id: 'quote', label: 'Blockquote', title: `Blockquote (${modKey}+Shift+.)`, keys: `${modKey}+Shift+.`, group: 'block', run: handlers.quote },
    { id: 'bullets', label: 'Bullet list', title: `Bullet list (${modKey}+Shift+8)`, keys: `${modKey}+Shift+8`, group: 'block', run: handlers.bullets },
    { id: 'numbered', label: 'Numbered list', title: `Numbered list (${modKey}+Shift+7)`, keys: `${modKey}+Shift+7`, group: 'block', run: handlers.numbered },
    { id: 'task', label: 'Checklist', title: `Checklist (${modKey}+Shift+9)`, keys: `${modKey}+Shift+9`, group: 'block', run: handlers.task },
    { id: 'link', label: 'Link', title: `Link (${modKey}+Shift+K)`, keys: `${modKey}+Shift+K`, group: 'insert', run: handlers.link },
    {
      id: 'attach',
      label: 'Attach file',
      group: 'insert',
      run: handlers.attach,
      disabled: !canAttach,
      title: canAttach ? 'Attach image or file' : "This account can't accept attachments in Jodd.",
    },
    // Spec 2026-11-19 §7: help typing the property block and a task's due
    // date in the form Jodd reads — the text is still plain text.
    ...(viewsProperties
      ? [
          { id: 'property' as const, label: 'Add property', title: 'Add property', group: 'insert' as const, run: handlers.property },
          {
            id: 'due' as const,
            label: 'Due date',
            group: 'insert' as const,
            run: handlers.due,
            disabled: !caretOnTask,
            title: caretOnTask ? 'Due date' : 'Due date (put the caret on a checklist row)',
          },
        ]
      : []),
  ];
}

export function readFmtPressed(editorEl: HTMLElement | undefined): Partial<Record<PressableId, boolean>> {
  const sel = typeof window === 'undefined' ? null : window.getSelection();
  if (!editorEl || !sel || sel.rangeCount === 0 || !editorEl.contains(sel.anchorNode)) return {};
  const state = (cmd: string) => {
    try { return !!document.queryCommandState?.(cmd); } catch { return false; }
  };
  let block = '';
  try { block = (document.queryCommandValue?.('formatBlock') || '').toLowerCase(); } catch { /* none */ }
  const anchor = sel.anchorNode instanceof Element ? sel.anchorNode : sel.anchorNode?.parentElement ?? null;
  const inside = (tag: string) => {
    const el = anchor?.closest(tag);
    return !!el && editorEl.contains(el);
  };
  return {
    bold: state('bold'),
    italic: state('italic'),
    underline: state('underline'),
    strike: state('strikeThrough'),
    code: inside('code'),
    quote: block === 'blockquote' || inside('blockquote'),
    bullets: state('insertUnorderedList'),
    numbered: state('insertOrderedList'),
  };
}

/**
 * Holds the line being typed in place while a notice comes or goes above
 * it. The notice stack sits above the title, so its height pushes the body
 * (the scroller) down; scrolling the body by the same amount cancels that
 * before paint.
 */
export function keepCaretStill(node: HTMLElement, p: { body?: HTMLElement; title?: HTMLElement }) {
  let body = p.body;
  let title = p.title;
  const total = () => node.offsetHeight + (title?.offsetHeight ?? 0);
  let last = total();
  const ro = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(() => {
    const h = total();
    const delta = h - last;
    last = h;
    if (delta && body && body.contains(document.activeElement)) body.scrollTop += delta;
  });
  ro?.observe(node);
  if (title) ro?.observe(title);
  return {
    update(np: { body?: HTMLElement; title?: HTMLElement }) {
      body = np.body;
      if (np.title !== title) {
        if (title) ro?.unobserve(title);
        title = np.title;
        if (title) ro?.observe(title);
        last = total();
      }
    },
    destroy() { ro?.disconnect(); },
  };
}

/**
 * The formatting row as one toolbar: one Tab stop, arrow keys inside
 * (Home and End too), the stop following the last button used.
 * Buttons moved into More formatting are inert, so they are skipped.
 */
export function rovingToolbar(node: HTMLElement) {
  const items = () =>
    Array.from(node.querySelectorAll<HTMLButtonElement>(':scope > button')).filter(
      (b) => !b.inert && !b.disabled,
    );
  const sync = (current?: Element | null) => {
    const list = items();
    if (!list.length) return;
    const stop =
      (current && list.find((b) => b === current)) || list.find((b) => b.tabIndex === 0) || list[0];
    for (const b of list) b.tabIndex = b === stop ? 0 : -1;
  };
  const onKey = (e: KeyboardEvent) => {
    const list = items();
    const i = list.indexOf(document.activeElement as HTMLButtonElement);
    if (i < 0) return;
    const j =
      e.key === 'ArrowRight' ? (i + 1) % list.length
      : e.key === 'ArrowLeft' ? (i - 1 + list.length) % list.length
      : e.key === 'Home' ? 0
      : e.key === 'End' ? list.length - 1
      : -1;
    if (j < 0) return;
    e.preventDefault();
    list[j].focus();
    sync(list[j]);
  };
  const onFocusIn = (e: FocusEvent) => sync(e.target as Element);
  const mo = typeof MutationObserver === 'undefined' ? null : new MutationObserver(() => sync());
  mo?.observe(node, { childList: true, subtree: true, attributes: true, attributeFilter: ['inert', 'disabled'] });
  node.addEventListener('keydown', onKey);
  node.addEventListener('focusin', onFocusIn);
  sync();
  return {
    destroy() {
      mo?.disconnect();
      node.removeEventListener('keydown', onKey);
      node.removeEventListener('focusin', onFocusIn);
    },
  };
}

export interface WatchToolbarOverflowParams {
  editable?: boolean;
  onOverflow: (count: number) => void;
}

/**
 * Measures the toolbar row and reports how many trailing items must move into
 * the More formatting menu. Buttons hidden by overflow keep their layout box
 * (`visibility: hidden`), so every width stays real.
 */
export function watchToolbarOverflow(node: HTMLElement, params: WatchToolbarOverflowParams) {
  let lastEditable = params.editable;
  let onOverflow = params.onOverflow;
  let moreFmtWidth = 0;
  const px = (v: string) => parseFloat(v) || 0;
  const measure = () => {
    const buttons = Array.from(node.querySelectorAll<HTMLElement>('.toolbar-actions > .fmt-btn[data-fmt]'));
    const right = node.querySelector<HTMLElement>('.toolbar-right');
    if (!buttons.length || !right || node.clientWidth === 0) return;
    // A group's first button carries the divider as a left margin, which
    // offsetWidth leaves out: count it, or the row keeps one too many.
    const raw = buttons.map((b) => b.offsetWidth);
    if (raw.every((w) => w === 0)) return;
    const margins = buttons.map((b) => px(getComputedStyle(b).marginLeft));
    const cs = getComputedStyle(node);
    const actionsGap = px(getComputedStyle(buttons[0].parentElement as HTMLElement).columnGap);
    const widths = raw.map((w, i) => w + margins[i] + actionsGap);
    const more = node.querySelector<HTMLElement>('.more-fmt-btn');
    if (more && more.offsetWidth) moreFmtWidth = more.offsetWidth + actionsGap;
    const available = node.clientWidth - px(cs.paddingLeft) - px(cs.paddingRight);
    const reserved = right.offsetWidth + px(cs.columnGap);
    const { count } = overflowWithMore(available, widths, reserved, moreFmtWidth || Math.max(...widths));
    onOverflow(count);
  };
  // No observer (jsdom): the row simply never overflows.
  const ro = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(measure);
  ro?.observe(node);
  const right = node.querySelector('.toolbar-right');
  if (right) ro?.observe(right);
  measure();
  void document.fonts?.ready?.then(measure);
  return {
    // `editable` toggles the formatting row: when it comes back, nothing the
    // observer watches has changed size, so measure on the update instead.
    update(np: WatchToolbarOverflowParams) {
      onOverflow = np.onOverflow;
      if (np.editable !== lastEditable) {
        lastEditable = np.editable;
        void tick().then(measure);
      }
    },
    destroy: () => ro?.disconnect(),
  };
}
