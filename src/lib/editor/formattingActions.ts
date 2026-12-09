// Pure DOM formatting, checklist, indent, and caret helpers extracted from NoteEditor.svelte.
import { applyBlockStyle } from './blockStyle';

export function escapeText(s: string): string {
  return s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
}

export function escapeAttr(s: string): string {
  return escapeText(s).replace(/"/g, '&quot;');
}

/**
 * The NEAREST block-level ancestor of `el` — the caret's line (a `<div>`,
 * checklist row, `<li>`, ...). Nearest (not top-level) so a body wrapped in an
 * outer `<div>` indents the actual line, never the whole wrapper.
 */
export function topBlock(
  editorEl: HTMLElement | undefined,
  el: HTMLElement | null,
): HTMLElement | null {
  let cur: HTMLElement | null = el;
  while (cur && cur !== editorEl) {
    if (['DIV', 'LI', 'P', 'H1', 'H2', 'H3', 'H4', 'BLOCKQUOTE'].includes(cur.tagName)) return cur;
    cur = cur.parentElement;
  }
  return null;
}

/**
 * The caret's block if it's a checklist row (a line whose first child is a
 * checkbox), else null.
 */
export function taskBlock(editorEl: HTMLElement | undefined): HTMLElement | null {
  const sel = window.getSelection();
  if (!sel || sel.rangeCount === 0 || !editorEl) return null;
  const node = sel.getRangeAt(0).startContainer;
  const el = (node.nodeType === 3 ? node.parentElement : node) as HTMLElement | null;
  const block = topBlock(editorEl, el);
  return block && block.querySelector(':scope > input[type=checkbox]') ? block : null;
}

export function setCheckboxState(cb: HTMLInputElement, val: boolean): void {
  cb.checked = val;
  if (val) cb.setAttribute('checked', '');
  else cb.removeAttribute('checked');
}

/**
 * Nested-checklist propagation. Indent level (margin / 28) defines the tree:
 * a task's "subtree" is the consecutive deeper rows below it. Toggling a
 * parent sets its whole subtree; then, bottom-up, every parent becomes done
 * iff all of its subtree is done (so finishing the last subtask ticks the
 * parent, unticking one unticks it).
 *
 * This editor is where the 28px step and the 168px ceiling below ORIGINATE;
 * the Rust side mirrors them as `TASK_INDENT_PX` / `TASK_INDENT_MAX_PX` in
 * `src-tauri/src/llm/markdown.rs`, which jodd-mcp imports rather than
 * re-declaring. Changing either number here means changing them there.
 */
export function propagateChecklist(
  editorEl: HTMLElement | undefined,
  toggled: HTMLInputElement,
): void {
  if (!editorEl) return;
  const rows = (Array.from(editorEl.querySelectorAll('input[type=checkbox]')) as HTMLInputElement[]).map((cb) => {
    const line = cb.closest('div, li') as HTMLElement | null;
    const m = line ? parseInt(line.style.marginLeft || '0', 10) || 0 : 0;
    return { cb, level: Math.round(m / 28) };
  });
  const subtree = (i: number) => {
    const out: typeof rows = [];
    for (let j = i + 1; j < rows.length; j++) {
      if (rows[j].level > rows[i].level) out.push(rows[j]);
      else break;
    }
    return out;
  };
  const idx = rows.findIndex((r) => r.cb === toggled);
  if (idx >= 0) {
    const sub = subtree(idx);
    for (const r of sub) setCheckboxState(r.cb, toggled.checked); // parent → children
  }
  for (let i = rows.length - 1; i >= 0; i--) {
    const sub = subtree(i);
    if (sub.length) setCheckboxState(rows[i].cb, sub.every((r) => r.cb.checked)); // children → parent
  }
}

/**
 * Outline indent. List items nest via execCommand (→ nested `<ul>`/`<ol>`,
 * which round-trips to Apple). Other lines (plain paragraphs, checklists)
 * indent via margin-left in fixed steps.
 */
export function indentSelection(
  editorEl: HTMLElement | undefined,
  outdent: boolean,
  onInput: () => void,
): void {
  const sel = window.getSelection();
  if (!sel || sel.rangeCount === 0 || !editorEl) return;
  const node = sel.getRangeAt(0).startContainer;
  const el = (node.nodeType === 3 ? node.parentElement : node) as HTMLElement | null;
  const li = el?.closest('li');
  if (li && editorEl.contains(li)) {
    document.execCommand(outdent ? 'outdent' : 'indent');
  } else {
    const block = topBlock(editorEl, el);
    // Only indent a SINGLE line. If the block contains other block-level
    // children it's a container holding many lines — indenting it would push
    // the whole note in (the bug just reported), so skip it.
    if (block && !block.querySelector('div, ul, ol, li, p, blockquote, table')) {
      const cur = parseInt(block.style.marginLeft || '0', 10) || 0;
      const next = Math.max(0, Math.min(168, cur + (outdent ? -28 : 28)));
      block.style.marginLeft = next === 0 ? '' : `${next}px`;
    } else {
      return; // nothing safe to indent → don't fire a save
    }
  }
  onInput();
}

export function bodyRange(editorEl: HTMLElement | undefined): Range | null {
  const sel = window.getSelection();
  if (!editorEl || !sel || sel.rangeCount === 0) return null;
  const r = sel.getRangeAt(0);
  return editorEl.contains(r.startContainer) ? r.cloneRange() : null;
}

export function currentBlockTag(): string {
  try {
    const v = (document.queryCommandValue?.('formatBlock') || '').toLowerCase();
    return /^h[1-3]$/.test(v) ? v : 'div';
  } catch {
    return 'div';
  }
}

export function formatHeadingLevel(
  editorEl: HTMLElement | undefined,
  n: 1 | 2 | 3,
  onInput: () => void,
): void {
  const cur = (document.queryCommandValue('formatBlock') || '').toLowerCase();
  const tag = `h${n}`;
  const r = bodyRange(editorEl);
  if (!r || !editorEl) return;
  applyBlockStyle(editorEl, r, cur === tag ? 'div' : tag);
  onInput();
}

export function formatBlockquote(onInput: () => void): void {
  const cur = (document.queryCommandValue('formatBlock') || '').toLowerCase();
  document.execCommand('formatBlock', false, cur === 'blockquote' ? '<div>' : '<blockquote>');
  onInput();
}

export function formatInlineCode(onInput: () => void): void {
  const sel = window.getSelection();
  const text = sel?.toString() || '';
  // Multi-line selection: inline <code> would replace the line breaks
  // (execCommand insertHTML deletes the entire selected range as a unit),
  // collapsing N lines into 1. That's never what the user wants. Promote to
  // a block-level <pre><code>…</code></pre> which preserves the newlines.
  if (text.includes('\n')) {
    document.execCommand(
      'insertHTML',
      false,
      `<pre><code>${escapeText(text)}</code></pre>`,
    );
    onInput();
    return;
  }
  if (text) {
    document.execCommand('insertHTML', false, `<code>${escapeText(text)}</code>`);
  } else {
    // Zero-width space gives the caret a place to land inside the empty <code>.
    document.execCommand('insertHTML', false, '<code>\u200B</code>');
  }
  onInput();
}

export function formatCodeBlock(onInput: () => void): void {
  const cur = (document.queryCommandValue('formatBlock') || '').toLowerCase();
  document.execCommand('formatBlock', false, cur === 'pre' ? '<div>' : '<pre>');
  onInput();
}

/**
 * `#` and `[[` type their trigger at the caret, as an edit command (so it
 * undoes); the input event that fires is what opens the pickers.
 */
export function insertAtCaret(text: string): void {
  document.execCommand('insertText', false, text);
}

/**
 * The text the caret follows. A caret on an element boundary (after a tap,
 * or a selection set by script) types into the end of the node before it —
 * measured in Chrome: at (body, 2) after `<div>last line</div>` the `#`
 * landed as `last line#` — so read that node's deepest last text.
 */
export function textBeforeCaret(r: Range): string {
  const n = r.startContainer;
  if (n.nodeType === 3) return (n as Text).data.slice(0, r.startOffset);
  let c: Node | null = r.startOffset > 0 ? n.childNodes[r.startOffset - 1] : null;
  while (c && c.nodeType === 1 && c.lastChild) c = c.lastChild;
  return c && c.nodeType === 3 ? (c as Text).data : '';
}

/**
 * Caret-in-code: `<pre>` / `<code>` contexts where markdown triggers must NOT
 * fire (they would mangle the user's literal text) and where paste must always
 * be text/plain (so a pasted snippet doesn't get its angle-brackets interpreted).
 */
export function caretInCodeContext(): boolean {
  const sel = window.getSelection();
  if (!sel || sel.rangeCount === 0) return false;
  const node = sel.getRangeAt(0).startContainer;
  const el = (node.nodeType === 3 ? node.parentElement : node) as HTMLElement | null;
  return !!el?.closest('pre, code');
}
