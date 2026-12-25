// Ruling R15: an in-app AI write (Extract, ingest, a workflow, auto-link,
// wiki-link appends, action items, Organize) makes a note `unreviewed` with no
// remote-changed behind it, so App.loadNotes never runs and the chip stayed
// missing until focus or the 10-minute poll. Each call site must fire
// refreshUnreviewed itself once the invoke resolves. A source guard, because
// these components are modals whose full flows need a provider to mount.
import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';

const SITES: [file: string, command: string][] = [
  ['src/lib/components/LessonExtractModal.svelte', 'apply_action_items'],
  ['src/lib/extract/postSuggestions.ts', 'save_note'], // the auto-link "Related" line (moved out of LessonExtractModal)
  ['src/lib/controllers/noteActions.ts', 'save_note'], // Duplicate, and the auto-link "Related" line (NoteContextMenu's actions)
  ['src/lib/components/LinkSuggestionsModal.svelte', 'apply_wiki_link_appends'],
  ['src/lib/components/CurateReview.svelte', 'curate_apply'],
];

/** Every `invoke(... 'command'` in `src`, with the text that follows it. */
function invokesOf(src: string, command: string): string[] {
  const out: string[] = [];
  const re = new RegExp(`invoke(<[^(]*>)?\\(\\s*'${command}'`, 'g');
  for (let m = re.exec(src); m; m = re.exec(src)) out.push(src.slice(m.index, m.index + 1800));
  return out;
}

// Make note, Append, the link ingest and Studio run as background AI jobs
// (spec 2026-12-14): the dialog that followed its job refreshes once the job
// is done; a job that finishes with no dialog is painted by the jobs store
// (`paintCreatedNote`, which refreshes too).
const JOB_SITES: [file: string, call: RegExp][] = [
  ['src/lib/components/LessonExtractModal.svelte', /await runAsJob\(/g],
  ['src/lib/components/StudioModal.svelte', /row\?\.state === 'done' && row\.result_uuid/g],
  ['src/lib/openCreatedNote.ts', /export async function paintCreatedNote\(/g],
];

describe('in-app AI writes refresh the unreviewed set (R15)', () => {
  for (const [file, call] of JOB_SITES) {
    it(`${file.split('/').pop()}: a job's note`, () => {
      const src = readFileSync(file, 'utf8');
      const sites = [...src.matchAll(call)].map((m) => src.slice(m.index, m.index + 1800));
      expect(sites.length, `no ${call} in ${file}`).toBeGreaterThan(0);
      for (const after of sites) expect(after).toContain('refreshUnreviewed([');
    });
  }

  for (const [file, command] of SITES) {
    it(`${file.split('/').pop()}: ${command}`, () => {
      const sites = invokesOf(readFileSync(file, 'utf8'), command);
      expect(sites.length, `no invoke('${command}') in ${file}`).toBeGreaterThan(0);
      for (const after of sites) expect(after).toContain('refreshUnreviewed([');
    });
  }
});
