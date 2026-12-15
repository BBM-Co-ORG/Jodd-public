// Shared context for the currently open note (spec 2026-11-30 §5.3):
// populated by NoteEditor so RightContextPane's Context tab renders live
// Outline, Connections, and Sources without duplicating IPC queries.
import { writable } from 'svelte/store';
import type { Note } from '../types';

export interface NoteContextState {
  noteKey: string;
  outgoing: Note[];
  backlinks: Note[];
  citations: string[];
  citationsLoading: boolean;
  citationsFailed: boolean;
  editorBodyEl: HTMLElement | null;
  revision: number;
  onRetrySources: (() => void) | null;
  onOpenConnection: ((note: Note) => void) | null;
  onOpenGraph: (() => void) | null;
}

export const EMPTY_NOTE_CONTEXT: NoteContextState = {
  noteKey: '',
  outgoing: [],
  backlinks: [],
  citations: [],
  citationsLoading: false,
  citationsFailed: false,
  editorBodyEl: null,
  revision: 0,
  onRetrySources: null,
  onOpenConnection: null,
  onOpenGraph: null,
};

export const noteContext = writable<NoteContextState>({ ...EMPTY_NOTE_CONTEXT });
