// What runs after an AI run made a note: the folder proposal and the Related
// links (extract filing spec Decision 8, #465's rule). Lived in
// LessonExtractModal; moved here so a background job that finishes after the
// dialog closed runs the same calls (spec 2026-12-14 §5.3).
//
// Every call here is a SOFT failure: logged, never shown — the note is
// already saved and a missing suggestion costs nothing.
import { invoke } from '@tauri-apps/api/core';
import { get } from 'svelte/store';
import { appendHtml } from '../noteHtml';
import { automaticEnrichmentEnabled } from '../aiLimits';
import { requestFolderSuggestion, recordFolderSuggestion } from '../folderSuggestion';
import { refreshUnreviewed } from '../unreviewed';
import { notes } from '../stores/notes';
import { newRequestId, type SecondaryLlmPolicy } from './helpers';
import type { Note } from '../types';

export interface ProposedAppend {
  uuid: string;
  title: string;
  addition_text: string;
}

export interface PostSuggestionOpts {
  /** The dialog's "link after extract" tick (a job: the form's value). */
  linkTicked: boolean;
  /** There is no run to join: the person opened a finished background job
   *  (spec 2026-12-14 §6.7), so these are requests of their own. Without it a
   *  null `parentRequestId` means they chose to save without AI. */
  ownRequest?: boolean;
  /** Where a non-empty proposal goes. The dialog opens LinkSuggestionsModal;
   *  a job that finished with no dialog open has none, and drops it. */
  onProposedAppends?: (proposals: ProposedAppend[]) => void;
}

async function secondaryLlmPolicyFor(acct: string): Promise<SecondaryLlmPolicy> {
  try {
    const cfg = await invoke<{ secondary_llm_calls?: SecondaryLlmPolicy | null }>('get_llm_settings', { accountId: acct });
    return cfg?.secondary_llm_calls ?? 'ask';
  } catch {
    return 'ask';
  }
}

// `parentRequestId` joins the call to the main result's AI run, which the
// ledger (llm/budget.rs) allows only while automatic enrichment is on.
// Without one the call is the user's own request, like the note menu's
// "Link into wiki" (linkIntoWiki in noteActions.ts).
async function runAutoLinkSuggestions(
  acct: string,
  savedUuid: string,
  savedTitle: string,
  savedBody: string,
  parentRequestId: string | undefined,
  onProposedAppends: ((p: ProposedAppend[]) => void) | undefined,
): Promise<void> {
  try {
    const res = await invoke<{
      ai_result_id: string;
      auto_links: { uuid: string; title: string; slug: string }[];
      proposed_appends: ProposedAppend[];
    }>('suggest_wiki_links', {
      accountId: acct,
      text: savedBody,
      excludeUuid: savedUuid,
      newNoteTitle: savedTitle,
      newNoteUuid: savedUuid,
      requestId: newRequestId(),
      ...(parentRequestId ? { parentRequestId } : {}),
    });

    if (res.auto_links.length > 0) {
      const linksLine = `<p>Related: ${res.auto_links.map((l) => `[[${l.slug}]]`).join(', ')}</p>`;
      // $notes is a view of whichever folder last painted, not the truth: a
      // folder settle that runs before the new note reaches the remote
      // drops it (measured 2026-09-16). Fall back to SQLite, and write
      // nothing if the row is in neither — `label: ''` would file the note
      // under the root `Notes`, moving it out of Inbox.
      const current =
        get(notes).find((n: Note) => n.account_id === acct && n.uuid === savedUuid) ??
        (await invoke<Note[]>('list_cached_notes', { accountId: acct })).find(
          (n: Note) => n.account_id === acct && n.uuid === savedUuid,
        );
      if (!current) {
        console.warn('auto-link: saved note not found locally — skipping the Related line', savedUuid);
      } else {
        // save_note's real signature (lib.rs:1168-1180) requires
        // existingGmailId/existingUuid/existingXMailCreatedDate — passing
        // `uuid` (not a real param) and omitting the rest would silently
        // create a SECOND note instead of editing this one, since a missing
        // existingUuid makes the backend treat it as brand-new (lib.rs:1186-1191).
        await invoke('save_note', {
          aiResultId: res.ai_result_id ?? '',
          accountId: acct,
          title: savedTitle,
          bodyHtml: appendHtml(current.body_html ?? savedBody, linksLine),
          existingGmailId: current.id ?? null,
          existingUuid: savedUuid,
          existingXMailCreatedDate: current.x_mail_created_date ?? null,
          label: current.label,
        });
        void refreshUnreviewed([acct]); // R15: an AI write makes a note unreviewed with no remote-changed behind it.
      }
    }

    if (res.proposed_appends.length > 0) onProposedAppends?.(res.proposed_appends);
  } catch (e) {
    console.warn('suggest_wiki_links failed — skipping auto-link suggestions', e);
  }
}

// Automatic caller of suggest_note_folder (extract filing). False when the
// call failed: the ledger then closes the run it shared.
async function runFolderSuggestion(acct: string, uuid: string, parentRequestId: string | undefined): Promise<boolean> {
  try {
    recordFolderSuggestion(acct, uuid, await requestFolderSuggestion(acct, uuid, parentRequestId));
    return true;
  } catch (e) {
    console.warn('suggest_note_folder failed — no folder suggestion', e);
    return false;
  }
}

async function readNote(acct: string, uuid: string): Promise<Note | undefined> {
  return (
    get(notes).find((n: Note) => n.account_id === acct && n.uuid === uuid) ??
    (await invoke<Note[]>('list_cached_notes', { accountId: acct }).catch(() => [] as Note[])).find(
      (n: Note) => n.account_id === acct && n.uuid === uuid,
    )
  );
}

// Both post-Extract LLM calls, strictly in order: nothing records whether
// two agent-CLI subprocesses may run at once (gotcha #7). Counts as part of
// the Extract the user triggered (spec Decision 8) — roadmap #0b's
// per-account gate on untriggered calls must cover both.
//
// A null `parentRequestId` means the person chose to save without AI: no
// suggestions, ticked or not. The folder proposal runs only under automatic
// enrichment; a ticked link always runs, in the main result's run while that
// is still open and otherwise as its own.
export async function runPostExtractSuggestions(
  accountId: string,
  created: { uuid: string },
  parentRequestId: string | null,
  opts: PostSuggestionOpts,
): Promise<void> {
  if (!parentRequestId && !opts.ownRequest) return;
  const parent = parentRequestId ?? undefined;
  if ((await secondaryLlmPolicyFor(accountId)) === 'off') return;
  const found = await readNote(accountId, created.uuid);
  if (!found) return;
  const linkAsked = opts.linkTicked;
  const runOpen = (await automaticEnrichmentEnabled()) && (await runFolderSuggestion(accountId, created.uuid, parent));
  const enrichment = await automaticEnrichmentEnabled();
  if (!linkAsked && !enrichment) return;
  const ownRun = linkAsked && !(enrichment && runOpen);
  await runAutoLinkSuggestions(accountId, created.uuid, found.title, found.body_html, ownRun ? undefined : parent, opts.onProposedAppends);
}

// Append into an existing note: the note is already filed, so only a ticked
// link runs.
export async function runPostAppendLinks(
  accountId: string,
  created: { uuid: string },
  parentRequestId: string | null,
  opts: PostSuggestionOpts,
): Promise<void> {
  if (!opts.linkTicked || (await secondaryLlmPolicyFor(accountId)) === 'off') return;
  const found = await readNote(accountId, created.uuid);
  if (!found) return;
  const enrichment = await automaticEnrichmentEnabled();
  await runAutoLinkSuggestions(accountId, created.uuid, found.title, found.body_html, enrichment ? (parentRequestId ?? undefined) : undefined, opts.onProposedAppends);
}
