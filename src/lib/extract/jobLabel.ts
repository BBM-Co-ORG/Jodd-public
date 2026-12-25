// What the AI jobs list shows for an Extract / Make note run. The label is
// stored in `ai_jobs.label`, which outlives the job's input, so it must never
// carry pasted source text: a pasted-text job is named by its kind.
import { plural } from '../errorText';

export const PASTED_TEXT_LABEL = 'Pasted text';

export function extractJobLabel(opts: {
  ingesting: boolean;
  linkCount: number;
  /** The title the person typed for the new note, if any. */
  titleOverride: string;
  /** The title of the note being used as the source, when the source is a note. */
  sourceNoteTitle: string | null;
}): string {
  if (opts.ingesting) return plural(opts.linkCount, 'link');
  const named = opts.titleOverride.trim() || (opts.sourceNoteTitle ?? '').trim() || PASTED_TEXT_LABEL;
  return named.length > 80 ? `${named.slice(0, 79)}…` : named;
}
