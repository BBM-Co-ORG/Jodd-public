// Attachment helpers and controller extracted from NoteEditor.svelte.
// Handles Apple Notes <object data="cid:..."> round-trip conversion, inline
// image / non-image chip rendering, file insertion, and chip download.
import { invoke } from '@tauri-apps/api/core';
import { get } from 'svelte/store';
import { noteKey, sameNote } from '../noteIdentity';
import { notes, selectedNote, capabilitiesByAccount, canWrite, error } from '../stores/notes';
import type { Note } from '../types';

export type AttachmentSize = { key: string; count: number; bytes: number };

type AttachmentDto = {
  content_id: string;
  mime_type: string;
  filename?: string | null;
  data_uri: string;
  size: number;
};

/**
 * Convert rendered inline images and non-image attachment chips back to
 * Apple's `<object data="cid:...">` form before storing/saving, so the
 * persisted body stays Apple-canonical and round-trips (and matches
 * `lastPushedBody`, avoiding spurious re-saves).
 */
export function imgsToObjects(inner: string): string {
  let out = inner.replace(
    /<img[^>]*\bdata-jodd-cid="([^"]+)"[^>]*>/gi,
    (_m, cid) =>
      `<object type="application/x-apple-msg-attachment" data="cid:${cid}"></object>`,
  );
  if (out.includes('jodd-att-chip')) {
    const doc = new DOMParser().parseFromString(`<div>${out}</div>`, 'text/html');
    const root = doc.body.firstElementChild;
    if (root) {
      for (const chip of Array.from(root.querySelectorAll('.jodd-att-chip[data-jodd-cid]'))) {
        const cid = chip.getAttribute('data-jodd-cid');
        if (!cid) continue;
        const obj = doc.createElement('object');
        obj.setAttribute('type', 'application/x-apple-msg-attachment');
        obj.setAttribute('data', `cid:${cid}`);
        chip.replaceWith(obj);
      }
      out = root.innerHTML;
    }
  }
  return out;
}

export function formatAttSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function makeAttachmentChip(
  cid: string,
  name: string,
  size: number,
  mimeType: string,
): HTMLElement {
  const chip = document.createElement('span');
  chip.className = 'jodd-att-chip';
  chip.setAttribute('contenteditable', 'false');
  chip.setAttribute('data-jodd-cid', cid);
  chip.setAttribute('data-jodd-filename', name);
  chip.setAttribute('data-jodd-mime', mimeType);
  chip.setAttribute('data-jodd-size', String(size));
  chip.title = `${name} (${formatAttSize(size)}) — Click to download`;
  const label = document.createElement('span');
  label.className = 'jodd-att-name';
  label.textContent = name;
  const sz = document.createElement('span');
  sz.className = 'jodd-att-size';
  sz.textContent = ` (${formatAttSize(size)})`;
  chip.append(label, sz);
  return chip;
}

export function arrayBufferToBase64(buf: ArrayBuffer): string {
  const bytes = new Uint8Array(buf);
  const chunks: string[] = [];
  for (let i = 0; i < bytes.length; i += 0x8000) {
    chunks.push(String.fromCharCode(...bytes.subarray(i, i + 0x8000)));
  }
  return btoa(chunks.join(''));
}

export interface AttachmentHost {
  getEditorEl: () => HTMLElement | undefined;
  getEditorNote: () => Note | null;
  isEditable: () => boolean;
  getAttachmentSize: () => AttachmentSize | null;
  setAttachmentSize: (size: AttachmentSize | null) => void;
  onInput: () => void;
}

/**
 * After a note renders: render image attachments inline (swap `<object cid:...>`
 * for `<img>`), AND act as the data-loss safety net — if the note has stored
 * attachments but the body references NONE, the body is stale/over-stripped
 * (parsed before the title+image fix); editing it would push an
 * attachment-less message and lose them. Force one re-parse from Gmail to heal
 * before any edit. Guards against the selected note changing mid-fetch.
 */
export async function hydrateAttachments(
  uuid: string,
  accountId: string,
  noteId: string,
  host: Pick<AttachmentHost, 'getEditorEl' | 'getEditorNote' | 'setAttachmentSize'>,
  healedAttachmentNotes: Set<string>,
): Promise<void> {
  let atts: AttachmentDto[] = [];
  try {
    atts = await invoke<AttachmentDto[]>('get_note_attachments', { accountId, uuid });
  } catch {
    return;
  }
  const editorEl = host.getEditorEl();
  if (!editorEl || !sameNote(host.getEditorNote(), { account_id: accountId, uuid })) return;
  // The date tooltip's size line, kept with the note it was read for: the
  // meta line shows it only while that is the note on screen (gotcha #28).
  host.setAttachmentSize({
    key: noteKey({ account_id: accountId, uuid }),
    count: atts.length,
    bytes: atts.reduce((n, a) => n + (a.size ?? 0), 0),
  });
  if (!atts.length) return;

  const objects = editorEl.querySelectorAll('object[data^="cid:"]');
  if (objects.length === 0) {
    // Stale body — heal once via refetch (re-parses with the fixed strip).
    const key = noteKey({ account_id: accountId, uuid });
    if (noteId && !healedAttachmentNotes.has(key)) {
      healedAttachmentNotes.add(key);
      try {
        const fresh = await invoke<Note>('refetch_note', { accountId, id: noteId });
        notes.update((ns) => {
          const i = ns.findIndex((n) => sameNote(n, fresh));
          if (i >= 0) ns[i] = fresh;
          return ns;
        });
        // Re-renders + re-hydrates via the reactive load block (now with refs).
        if (sameNote(get(selectedNote), fresh)) selectedNote.set(fresh);
      } catch {
        // Offline, or remote also empty (already-damaged) — leave as-is.
      }
    }
    return;
  }

  // Render images inline; non-image attachments render as clickable chips.
  const byCid = new Map(atts.map((a) => [a.content_id, a]));
  objects.forEach((obj) => {
    const cid = (obj.getAttribute('data') || '').slice(4); // strip "cid:"
    const a = byCid.get(cid);
    if (!a) return;
    if (a.data_uri) {
      const img = document.createElement('img');
      img.src = a.data_uri;
      img.setAttribute('data-jodd-cid', cid);
      img.style.maxWidth = '100%';
      img.style.height = 'auto';
      obj.replaceWith(img);
    } else {
      obj.replaceWith(makeAttachmentChip(cid, a.filename || 'attachment', a.size, a.mime_type));
    }
  });
}

export async function attachFile(file: File, host: AttachmentHost): Promise<void> {
  const note = host.getEditorNote() ?? get(selectedNote);
  if (!note || !note.account_id || !host.isEditable()) return;
  if (!canWrite(get(capabilitiesByAccount)[note.account_id], 'attachments')) {
    error.set("This account can't accept attachments in Jodd.");
    return;
  }
  try {
    const bytesB64 = arrayBufferToBase64(await file.arrayBuffer());
    const dto = await invoke<AttachmentDto>('add_note_attachment', {
      accountId: note.account_id,
      uuid: note.uuid,
      filename: file.name || 'attachment',
      mimeType: file.type || 'application/octet-stream',
      bytesB64,
    });
    const editorEl = host.getEditorEl();
    if (!editorEl || !sameNote(host.getEditorNote(), note)) return;
    let node: HTMLElement;
    if (dto.data_uri) {
      const img = document.createElement('img');
      img.src = dto.data_uri;
      img.setAttribute('data-jodd-cid', dto.content_id);
      img.style.maxWidth = '100%';
      img.style.height = 'auto';
      node = img;
    } else {
      node = makeAttachmentChip(dto.content_id, dto.filename || file.name || 'attachment', dto.size, dto.mime_type);
    }
    const sel = window.getSelection();
    if (sel && sel.rangeCount > 0 && editorEl.contains(sel.anchorNode)) {
      const range = sel.getRangeAt(0);
      range.deleteContents();
      range.insertNode(node);
      range.setStartAfter(node);
      range.collapse(true);
      sel.removeAllRanges();
      sel.addRange(range);
    } else {
      const wrap = document.createElement('div');
      wrap.appendChild(node);
      editorEl.appendChild(wrap);
    }
    const cur = host.getAttachmentSize();
    host.setAttachmentSize({
      key: noteKey(note),
      count: (cur?.count ?? 0) + 1,
      bytes: (cur?.bytes ?? 0) + dto.size,
    });
    host.onInput();
  } catch (e) {
    error.set(e instanceof Error ? e.message : String(e));
  }
}

export async function openAttachmentChip(
  cid: string,
  host: Pick<AttachmentHost, 'getEditorNote'>,
): Promise<void> {
  const note = host.getEditorNote() ?? get(selectedNote);
  if (!note?.account_id) return;
  try {
    const payload = await invoke<{ filename: string; mime_type: string; bytes_b64: string }>(
      'read_note_attachment_bytes',
      { accountId: note.account_id, uuid: note.uuid, contentId: cid },
    );
    const bin = atob(payload.bytes_b64);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    const blob = new Blob([bytes], { type: payload.mime_type });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = payload.filename;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 5000);
  } catch (e) {
    error.set(e instanceof Error ? e.message : String(e));
  }
}
