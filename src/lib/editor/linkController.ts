// Link hit-testing, scanning, chip positioning, preview resolution, and router.
// Extracted from NoteEditor.svelte.
//
// IMPORTANT: Imports `scanLinks` from `../links/scan` so Vitest mocks in
// `noteEditorLinks.test.ts` continue to intercept it.
import { invoke } from '@tauri-apps/api/core';
import { openUrl } from '@tauri-apps/plugin-opener';
import { get } from 'svelte/store';
import { copyText } from '../clipboard';
import { sameNote } from '../noteIdentity';
import { currentAccount, error, selectedNote } from '../stores/notes';
import { isMacos } from '../stores/platform';
import { isShortcutMod } from './shortcutKeys';
import {
  buildLinkText,
  scanLinks,
  spanToRange,
  INLINE_TAGS,
  type LinkSpan,
  type LinkText,
} from '../links/scan';
import { targetFromHref, targetFromSpan, schemeOf, namedApp, type LinkTarget } from '../links/target';
import { primaryOpen, type LinkContext } from '../links/handlers';
import { hitTest } from '../links/paint';
import { propertyHintAt, type PropertyPaintItem } from './propertyPaint';
import {
  caretListInlineStyle,
  editorVisibleBox,
  LINK_PICKER_MAX_HEIGHT,
  LINK_PICKER_MAX_WIDTH,
  type CaretLayoutContext,
} from './caretPosition';
import type { Note } from '../types';

export type LinkPreview = { title: string; firstLine: string } | 'missing';
export type LinkLocator = () => DOMRect | null;
export type LinkChipState = {
  target: LinkTarget;
  preview: LinkPreview | null;
  style: string;
  locate: LinkLocator;
};
export type LinkHit = {
  anchor: HTMLAnchorElement | null;
  target: LinkTarget | null;
  rect: DOMRect;
  locate: LinkLocator;
};

type ResolvedLink = { note: Note; firstLine: string };

const pointIn = (r: DOMRect, x: number, y: number) =>
  x >= r.left && x < r.right && y >= r.top && y < r.bottom;

/** Which of a (wrapped) link's line boxes the point is in: -1 for none. */
export function rectIndexAt(target: Element | Range, x: number, y: number): number {
  return Array.from(target.getClientRects()).findIndex((r) => pointIn(r, x, y));
}

/** That line box again, wherever it is now (the whole box if it no longer exists). */
export function rectOf(target: Element | Range, index: number): DOMRect {
  return (index >= 0 ? target.getClientRects()[index] : undefined) ?? target.getBoundingClientRect();
}

export function lastTextIn(n: Node): Text | null {
  if (n.nodeType === Node.TEXT_NODE) return n as Text;
  for (let c = n.lastChild; c; c = c.previousSibling) {
    const t = lastTextIn(c);
    if (t) return t;
  }
  return null;
}

/** A DOM point → its offset in the link text; null when no text is next to it. */
export function linkTextOffset(lt: LinkText, node: Node, offset: number): number | null {
  if (node.nodeType === Node.TEXT_NODE) {
    const n = lt.nodes.find((x) => x.node === node);
    return n ? n.start + offset : null;
  }
  // Between children: the end of the inline text just before the point.
  const prev = node.childNodes[offset - 1];
  const inline =
    prev &&
    (prev.nodeType === Node.TEXT_NODE ||
      (prev instanceof Element && INLINE_TAGS.has(prev.localName.toLowerCase())));
  const last = inline ? lastTextIn(prev) : null;
  const n = last ? lt.nodes.find((x) => x.node === last) : undefined;
  return n ? n.start + n.node.data.length : null;
}

/** An `<a>` as a hit; `index` is the line box to measure (-1: the whole link). */
export function anchorHit(
  a: HTMLAnchorElement,
  index: number,
  getEditorEl: () => HTMLElement | undefined,
): LinkHit {
  return {
    anchor: a,
    target: targetFromHref(a.getAttribute('href') ?? '', a),
    rect: rectOf(a, index),
    locate: () => {
      const editorEl = getEditorEl();
      return editorEl && editorEl.contains(a) ? rectOf(a, index) : null;
    },
  };
}

export function spanHit(
  lt: LinkText,
  span: LinkSpan,
  index: number,
  getEditorEl: () => HTMLElement | undefined,
): LinkHit {
  const range = spanToRange(lt, span.start, span.end)!;
  const token = range.toString();
  return {
    anchor: null,
    target: targetFromSpan(span),
    rect: rectOf(range, index),
    // By the scan's offsets, so the Range is rebuilt each time; null once the
    // element was replaced or the text there is no longer this link.
    locate: () => {
      const editorEl = getEditorEl();
      if (!editorEl || lt.root !== editorEl) return null;
      try {
        const r = spanToRange(lt, span.start, span.end);
        return r && editorEl.contains(r.startContainer) && r.toString() === token
          ? rectOf(r, index)
          : null;
      } catch {
        return null; // an offset past a node's end: the text changed
      }
    },
  };
}

/**
 * The link under the pointer, if any. An `<a>` with a refused href (`javascript:`,
 * relative…) is still reported, with a null target, so its click is prevented.
 */
export function linkAt(
  e: MouseEvent,
  getEditorEl: () => HTMLElement | undefined,
  linkText: LinkText | null,
  linkSpans: LinkSpan[],
): LinkHit | null {
  const editorEl = getEditorEl();
  if (!editorEl) return null;
  const node = e.target as Node | null;
  const el = node instanceof Element ? node : node?.parentElement ?? null;
  const a = el?.closest('a');
  if (a instanceof HTMLAnchorElement && editorEl.contains(a)) {
    return anchorHit(a, rectIndexAt(a, e.clientX, e.clientY), getEditorEl);
  }
  // A scan of a replaced element is stale: no hits until the rescan lands.
  if (!linkText || linkText.root !== editorEl) return null;
  const span = hitTest(e.clientX, e.clientY, linkSpans, (s) => spanToRange(linkText, s.start, s.end));
  if (!span) return null;
  return spanHit(
    linkText,
    span,
    rectIndexAt(spanToRange(linkText, span.start, span.end)!, e.clientX, e.clientY),
    getEditorEl,
  );
}

export interface LinkControllerHost {
  getEditorEl: () => HTMLElement | undefined;
  isEditable: () => boolean;
  getLayout: () => CaretLayoutContext;
  getModKey: () => string;
  getEditGeneration: () => number;
  getLinkChip: () => LinkChipState | null;
  setLinkChip: (chip: LinkChipState | null) => void;
  getLinkChipLayerEl: () => HTMLDivElement | undefined;
  setLinkRanges: (ranges: Range[]) => void;
  getVisiblePropItems: () => PropertyPaintItem[];
  schedulePropertyScan: () => void;
  openConnection: (n: Note) => void;
  editLinkPrompt: (a: HTMLAnchorElement) => void;
  onInput: () => void;
}

export interface LinkController {
  scheduleScan: () => void;
  runScan: () => void;
  onEditorReplaced: (el: HTMLElement | null | undefined) => void;
  resetOnNoteSwitch: () => void;
  openLinkAtCaret: () => boolean;
  onLinkClick: (e: MouseEvent) => boolean;
  repositionChip: () => void;
  closeChip: () => void;
  onEditorMouseMove: (e: MouseEvent) => void;
  onWindowKey: (e: KeyboardEvent) => void;
  onWindowPointerDown: (e: PointerEvent) => void;
  linkCtx: LinkContext;
  dispose: () => void;
}

const previewOf = (r: ResolvedLink | null): LinkPreview =>
  r ? { title: r.note.title || 'Untitled', firstLine: r.firstLine } : 'missing';

function linkAccountId(): string | null {
  return get(selectedNote)?.account_id ?? get(currentAccount) ?? null;
}

export function createLinkController(host: LinkControllerHost): LinkController {
  // The last scan, as offsets (gotcha #34: a re-render kills Ranges). Only
  // spans outside an <a>: the anchor is the link, found by closest('a').
  let linkText: LinkText | null = null;
  let linkSpans: LinkSpan[] = [];
  let linkScanPending = false;
  let linkScanFrame = 0;
  let linkScannedEditor: HTMLElement | null = null;
  // A note link's preview by wikilink key — resolved once per key and forgotten on a note switch.
  let linkPreviews = new Map<string, LinkPreview>();
  let linkPreviewsInFlight = new Set<string>();
  // Bumped on every note switch (same branch as citeSeq/connSeq, gotcha #28).
  let linkEpoch = 0;
  let linkOpenSeq = 0;
  // Where the chip goes if a note link turns out to be missing.
  let linkOpenAt: LinkLocator | null = null;

  const linkChipStyle = (rect: DOMRect) =>
    `${caretListInlineStyle(rect, LINK_PICKER_MAX_WIDTH, LINK_PICKER_MAX_HEIGHT, host.getLayout())}; pointer-events: auto`;

  function closeChip() {
    if (host.getLinkChip()) host.setLinkChip(null);
  }

  function scheduleScan() {
    host.schedulePropertyScan(); // every change that moves links moves properties too
    if (linkScanPending) return;
    linkScanPending = true;
    linkScanFrame = requestAnimationFrame(() => {
      linkScanPending = false;
      runScan();
    });
  }

  function runScan() {
    const editorEl = host.getEditorEl();
    if (!editorEl) {
      linkText = null;
      linkSpans = [];
      host.setLinkRanges([]);
      return;
    }
    const lt = buildLinkText(editorEl);
    const spans = scanLinks(lt).filter((s) => !s.insideAnchor);
    const ranges: Range[] = [];
    for (const s of spans) {
      const r = spanToRange(lt, s.start, s.end);
      if (r) ranges.push(r);
    }
    linkText = lt;
    linkSpans = spans;
    host.setLinkRanges(ranges);
  }

  function onEditorReplaced(el: HTMLElement | null | undefined) {
    if ((el ?? null) === linkScannedEditor) return;
    linkScannedEditor = el ?? null;
    closeChip();
    if (el) scheduleScan();
  }

  function resetOnNoteSwitch() {
    linkEpoch++;
    linkOpenSeq++;
    linkPreviews = new Map();
    linkPreviewsInFlight = new Set();
    closeChip();
  }

  async function requestLinkPreview(key: string) {
    const accountId = linkAccountId();
    if (!accountId || linkPreviews.has(key) || linkPreviewsInFlight.has(key)) return;
    const epoch = linkEpoch;
    const inFlight = linkPreviewsInFlight;
    inFlight.add(key);
    try {
      const res = await invoke<ResolvedLink | null>('resolve_note_link', { accountId, key });
      if (epoch !== linkEpoch) return; // another note is open now
      const p = previewOf(res);
      linkPreviews.set(key, p);
      const chip = host.getLinkChip();
      if (chip?.target.kind === 'note' && chip.target.key === key && chip.preview === null) {
        host.setLinkChip({ ...chip, preview: p });
      }
    } catch (err) {
      console.warn('[links] resolve_note_link (preview) failed', err);
    } finally {
      inFlight.delete(key);
    }
  }

  function openLinkChip(t: LinkTarget, rect: DOMRect, locate: LinkLocator, preview?: LinkPreview) {
    linkOpenAt = locate;
    const known = preview ?? (t.kind === 'note' && t.key ? linkPreviews.get(t.key) ?? null : null);
    host.setLinkChip({ target: t, preview: known, style: linkChipStyle(rect), locate });
    if (t.kind === 'note' && t.key && known === null) void requestLinkPreview(t.key);
  }

  async function openNoteLink(t: LinkTarget): Promise<void> {
    const from = get(selectedNote);
    const accountId = linkAccountId();
    if (!t.key || !from || !accountId) return;
    const key = t.key;
    const locate = linkOpenAt;
    const seq = ++linkOpenSeq;
    const epoch = linkEpoch;
    const current = () =>
      seq === linkOpenSeq && epoch === linkEpoch && sameNote(get(selectedNote), from);
    let res: ResolvedLink | null;
    try {
      res = await invoke<ResolvedLink | null>('resolve_note_link', { accountId, key });
    } catch (err) {
      console.warn('[links] resolve_note_link failed', err);
      if (current()) error.set("Couldn't open the linked note.");
      return;
    }
    // Local-first: the reply is dropped unless the same note is still open.
    if (!current()) return;
    linkPreviews.set(key, previewOf(res));
    if (!res) {
      // "No note called …" + Copy, where the link is now — if it still is.
      const rect = locate?.();
      if (locate && rect) openLinkChip(t, rect, locate, 'missing');
      return;
    }
    host.openConnection(res.note);
  }

  const linkCtx: LinkContext = {
    async openUrl(url: string) {
      try {
        await openUrl(url);
      } catch (err) {
        console.warn('[links] open url failed', err);
        error.set("Couldn't open the link.");
      }
    },
    openNote: openNoteLink,
    scrollToAnchor(id: string) {
      const editorEl = host.getEditorEl();
      const passage = editorEl
        ? Array.from(editorEl.querySelectorAll('[id]')).find((el) => el.id === id)
        : undefined;
      passage?.scrollIntoView({ block: 'nearest' });
    },
    copy(text: string) {
      void copyText(text).then((ok) => {
        if (!ok) error.set("Couldn't copy the link.");
      });
    },
    editLink(a: HTMLAnchorElement) {
      if (!host.isEditable()) return;
      host.editLinkPrompt(a);
    },
    removeLink(a: HTMLAnchorElement) {
      if (!host.isEditable()) return;
      const editorEl = host.getEditorEl();
      const sel = window.getSelection();
      if (!sel || !editorEl?.contains(a)) return;
      const range = document.createRange();
      range.selectNodeContents(a);
      sel.removeAllRanges();
      sel.addRange(range);
      const generation = host.getEditGeneration();
      document.execCommand('unlink');
      if (host.getEditGeneration() === generation) host.onInput();
    },
  };

  /**
   * The link the caret is in, for Mod+Enter.
   */
  function linkAtCaret(): LinkHit | null {
    const editorEl = host.getEditorEl();
    const sel = window.getSelection();
    if (!editorEl || !sel || sel.rangeCount === 0 || !sel.isCollapsed) return null;
    const { startContainer: node, startOffset: offset } = sel.getRangeAt(0);
    if (!editorEl.contains(node)) return null;
    // This keystroke's text, not the last frame's: a scan may still be pending.
    cancelAnimationFrame(linkScanFrame);
    linkScanPending = false;
    runScan();
    const lt = linkText;
    if (!lt) return null;
    const p = linkTextOffset(lt, node, offset);
    if (p === null) return null;
    const before = lt.nodes.find((n) => n.start < p && p <= n.start + n.node.data.length);
    const a = before?.node.parentElement?.closest('a');
    if (a instanceof HTMLAnchorElement && editorEl.contains(a)) {
      const hit = anchorHit(a, 0, host.getEditorEl);
      return hit.target ? hit : null;
    }
    const span = linkSpans.find((s) => s.start < p && p <= s.end);
    return span ? spanHit(lt, span, 0, host.getEditorEl) : null;
  }

  function openByModifier(t: LinkTarget, hit: LinkHit) {
    linkOpenAt = hit.locate;
    if (!primaryOpen(t, linkCtx, 'modifier')) openLinkChip(t, hit.rect, hit.locate);
  }

  function openLinkAtCaret(): boolean {
    const hit = linkAtCaret();
    if (!hit?.target) return false;
    closeChip();
    openByModifier(hit.target, hit);
    return true;
  }

  function onLinkClick(e: MouseEvent): boolean {
    const hit = linkAt(e, host.getEditorEl, linkText, linkSpans);
    if (hit?.anchor) e.preventDefault();
    closeChip();
    if (!hit?.target) return false;
    if (isShortcutMod(e, get(isMacos))) {
      openByModifier(hit.target, hit);
      return true;
    }
    // Shift/Alt+click extend or adjust the selection; a drag that ends on a
    // link selected text. Neither is a request for the chip.
    if (e.shiftKey || e.altKey || e.metaKey || e.ctrlKey) return false;
    const sel = window.getSelection();
    if (sel && sel.rangeCount > 0 && !sel.isCollapsed) return false;
    openLinkChip(hit.target, hit.rect, hit.locate);
    return false; // the caret moved: the pickers below still re-read it
  }

  function repositionChip() {
    const chip = host.getLinkChip();
    if (!chip) return;
    const rect = chip.locate();
    const box = editorVisibleBox(host.getEditorEl(), host.getLayout());
    if (
      !rect ||
      !box ||
      rect.bottom <= box.top ||
      rect.top >= box.bottom ||
      rect.right <= box.left ||
      rect.left >= box.right
    ) {
      closeChip();
      return;
    }
    const style = linkChipStyle(rect);
    if (style !== chip.style) host.setLinkChip({ ...chip, style });
  }

  function linkHint(t: LinkTarget): string {
    if (t.kind === 'inert') return '';
    const scheme = schemeOf(t.uri);
    if (t.kind === 'os' && scheme && namedApp(scheme)) return '';
    let what = t.uri;
    if (t.kind === 'note' && t.key) {
      const p = linkPreviews.get(t.key);
      if (p === undefined) void requestLinkPreview(t.key); // the URI until it answers
      else if (p !== 'missing') what = p.title;
    }
    return `${host.getModKey()}+click to open ${what}`;
  }

  function onEditorMouseMove(e: MouseEvent) {
    const el = e.currentTarget as HTMLElement;
    const t = linkAt(e, host.getEditorEl, linkText, linkSpans)?.target ?? null;
    const cursor = t ? 'pointer' : '';
    if (el.style.cursor !== cursor) el.style.cursor = cursor;
    // Else a due date's day relative to today (propertyPaint), on-screen only.
    const hint = t ? linkHint(t) : propertyHintAt(e.clientX, e.clientY, host.getVisiblePropItems());
    if (el.title !== hint) el.title = hint;
  }

  function onWindowKey(e: KeyboardEvent) {
    if (e.key !== 'Escape' || !host.getLinkChip()) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    closeChip();
  }

  function onWindowPointerDown(e: PointerEvent) {
    if (!host.getLinkChip()) return;
    const layer = host.getLinkChipLayerEl();
    if (e.target instanceof Node && layer?.contains(e.target)) return;
    closeChip();
  }

  return {
    scheduleScan,
    runScan,
    onEditorReplaced,
    resetOnNoteSwitch,
    openLinkAtCaret,
    onLinkClick,
    repositionChip,
    closeChip,
    onEditorMouseMove,
    onWindowKey,
    onWindowPointerDown,
    linkCtx,
    dispose() {
      if (linkScanPending) cancelAnimationFrame(linkScanFrame);
      linkScanPending = false;
    },
  };
}
