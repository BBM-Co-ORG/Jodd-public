// The Sidebar's folder-tree helpers, shared by its desktop/tablet markup and
// the phone Folders pane (PhoneFolders.svelte).

import { displayTitle } from '../../textDisplay';
import type { Note } from '../../types';

// Each unique label path → its own row. Depth = number of '/' in the path,
// which the template uses as the indent multiplier. The displayed name is
// the last path segment ("mySubNotes") not the full path ("Notes/myNotes/mySubNotes").
export type FolderRow = { path: string; name: string; depth: number; count: number };

// A row is visible only if every ancestor path is expanded. The implicit
// "Notes" row itself is always visible (top of every account section).
export function isRowVisible(path: string, expanded: Record<string, boolean>): boolean {
  if (!path.includes('/')) return true;
  const segs = path.split('/');
  for (let i = 1; i < segs.length; i++) {
    const ancestor = segs.slice(0, i).join('/');
    if (!expanded[ancestor]) return false;
  }
  return true;
}

// Order folder paths as a tree: compare one segment at a time, so a folder's
// children follow it directly. Comparing whole paths is wrong: ' ', '-' and
// '.' sort before '/', which put `AI-VDO` between `AI` and `AI/Colibrì`.
export function compareFolderPaths(a: string, b: string): number {
  const as = a.split('/');
  const bs = b.split('/');
  const n = Math.min(as.length, bs.length);
  for (let i = 0; i < n; i++) {
    const c = as[i].localeCompare(bs[i]);
    if (c !== 0) return c;
  }
  return as.length - bs.length;
}

export function rowHasChildren(rows: FolderRow[], path: string): boolean {
  const prefix = path + '/';
  return rows.some((r) => r.path.startsWith(prefix));
}

// Strip Jodd's reserved `__name__` markers from a system-folder segment so
// the user sees a clean display name (e.g. `__Extracts__` → `Extracts`) in
// the sidebar. Mirror of strip_workflow_markers in src-tauri/src/lib.rs —
// any change to the marker pattern needs to land in both places.
export function stripWorkflowMarkers(name: string): string {
  return hasWorkflowMarkers(name) ? name.slice(2, -2) : name;
}

function hasWorkflowMarkers(name: string): boolean {
  return name.startsWith('__') && name.endsWith('__') && name.length > 4;
}

// ─── Agent folders (spec 2026-10-28 §6) ─────────────────────────────────
// What the Sidebar's "Agents" group holds. In production only agents write
// `__name__` folders — the agent workspace (`Notes/__Agent__`) and whatever
// folder jodd-mcp's allowlist names (`Notes/__Claude__` by convention); none
// of Jodd's own AI workflows file there (they use the ordinary Notes/Inbox).
//
// The leaf pattern is the contract (gotcha #4): `kind = 'system_workflow'`
// is derived from it on every reconciliation, never migrated.

// Folders Jodd once wrote to and no longer does: ordinary folders now, the
// user's to rename or delete, and listed with the other folders.
// `__Extracts__` retired with extract filing (2026-09-15).
export const RETIRED_WORKFLOW_FOLDERS: readonly string[] = ['__Extracts__'];

// Jodd's own non-agent system folders (spec 2026-11-30 §2.2, §6.1): saved
// views and templates. Their notes surface through the Views fold, the
// template picker and Settings › Workspace, never as folders in the tree or
// in the Agents group.
export const WORKSPACE_SYSTEM_FOLDERS: readonly string[] = ['__Views__', '__Templates__'];

/** `path` is, or is inside, a workspace system folder (`__Views__`, `__Templates__`). */
export function isWorkspaceSystemFolder(path: string): boolean {
  return path.split('/').some((seg) => WORKSPACE_SYSTEM_FOLDERS.includes(seg));
}

/** A leaf that names an agent folder by its pattern alone. */
export function isAgentLeaf(leaf: string): boolean {
  return (
    hasWorkflowMarkers(leaf) &&
    !RETIRED_WORKFLOW_FOLDERS.includes(leaf) &&
    !WORKSPACE_SYSTEM_FOLDERS.includes(leaf)
  );
}

/**
 * The agent folder `path` is in: itself, or its nearest ancestor, that is
 * kind `system_workflow` AND has a `__name__` leaf that is not retired.
 * `null` when there is none. A legacy plain-named `system_workflow` row
 * (`Notes/Lessons` — the kind is never demoted) is not an agent folder.
 */
export function agentFolderRoot(kinds: Record<string, string>, path: string): string | null {
  const segs = path.split('/');
  for (let i = segs.length; i >= 1; i--) {
    const p = segs.slice(0, i).join('/');
    if (kinds[p] === 'system_workflow' && isAgentLeaf(segs[i - 1])) return p;
  }
  return null;
}

/** In the Agents group: an agent folder or anything inside one. */
export function isAgentFolder(kinds: Record<string, string>, path: string): boolean {
  return agentFolderRoot(kinds, path) !== null;
}

/**
 * Rename, Move to and Delete are hidden: an agent folder itself, not what is
 * inside it (`__Agent__/Projects` stays the user's). Renaming one would cut
 * it off from the agents that write there — jodd-mcp's allowlist names it.
 */
export function isProtectedAgentFolder(kinds: Record<string, string>, path: string): boolean {
  return agentFolderRoot(kinds, path) === path;
}

/**
 * Every ancestor path above `path`, from shallowest to deepest
 * (e.g. `'Notes/Work/Q1'` → `['Notes', 'Notes/Work']`).
 * Returns `[]` for root-level or special sentinel paths without `'/'`.
 */
export function ancestorPaths(path: string): string[] {
  if (!path.includes('/')) return [];
  const segs = path.split('/');
  const out: string[] = [];
  for (let i = 1; i < segs.length; i++) {
    out.push(segs.slice(0, i).join('/'));
  }
  return out;
}

// Build the folder tree for ONE account from:
//   1) labels of that account's notes (counts)
//   2) any "Notes/..." paths from list_folders (fromBackend)
//   3) the implicit "Notes" root
export function buildRows(
  counts: Record<string, number>,
  fromBackend: string[],
): FolderRow[] {
  const paths = new Set<string>(['Notes']);
  for (const p of Object.keys(counts)) {
    const segs = p.split('/');
    for (let i = 1; i <= segs.length; i++) paths.add(segs.slice(0, i).join('/'));
  }
  for (const p of fromBackend) {
    const segs = p.split('/');
    for (let i = 1; i <= segs.length; i++) paths.add(segs.slice(0, i).join('/'));
  }
  return Array.from(paths)
    .map((path) => {
      const segs = path.split('/');
      return {
        path,
        name: segs[segs.length - 1],
        depth: segs.length - 1,
        count: counts[path] || 0,
      };
    })
    .sort((a, b) => compareFolderPaths(a.path, b.path));
}

// Split rows into ordinary folders and the "Agents" group (spec
// 2026-10-28 §6): agent folders and what is inside them. A retired
// `__Extracts__` and a legacy plain-named `system_workflow` row
// (`Notes/Lessons`) are ordinary folders. Saved views and templates
// (`__Views__`, `__Templates__`) are excluded from both groups.
export function splitAccountRows(
  rows: FolderRow[],
  kinds: Record<string, string>,
): { user: FolderRow[]; workflow: FolderRow[] } {
  const user: FolderRow[] = [];
  const workflow: FolderRow[] = [];
  for (const r of rows) {
    if (isWorkspaceSystemFolder(r.path)) continue;
    if (isAgentFolder(kinds, r.path)) workflow.push(r);
    else user.push(r);
  }
  return { user, workflow };
}

// Drag-and-drop was removed — WKWebView's HTML5 DnD silently swallowed
// dragenter/dragover events, so the right-click "Move to" menu handles
// folder reorganization instead. Same backend (`move_folder`); just no
// gesture wiring. Validity check kept here for the Move-to submenu filter.
export function isValidDropTarget(
  src: string,
  target: string,
  kinds: Record<string, string>,
): boolean {
  if (target === src) return false;
  // Never into an agent folder (spec 2026-10-28 §6.4): jodd-mcp's allowlist
  // matches a whole subtree, so the moved folder would become agent-writable.
  if (isAgentFolder(kinds, target)) return false;
  if (target.startsWith(`${src}/`)) return false; // descendant
  const parent = src.includes('/') ? src.slice(0, src.lastIndexOf('/')) : '';
  if (target === parent) return false; // no-op
  return true;
}

// Three-way classification for move-to submenu rendering. Filtering out
// the parent entirely makes it look like the folder vanished (e.g. when
// right-clicking play5a, play5 disappears from the move-to list because
// moving play5a into play5 is a no-op). Render the parent disabled with
// a "(current)" tag instead so the user can see the structure they're
// working inside. Self and descendants are still hidden — those targets
// are truly impossible, not just no-ops.
export function moveTargetState(
  src: string,
  target: string,
  kinds: Record<string, string>,
): 'valid' | 'parent' | 'hide' {
  if (target === src) return 'hide';
  if (isAgentFolder(kinds, target)) return 'hide'; // see isValidDropTarget
  if (target.startsWith(`${src}/`)) return 'hide';
  const parent = src.includes('/') ? src.slice(0, src.lastIndexOf('/')) : '';
  if (target === parent) return 'parent';
  return 'valid';
}

// ─── Pinned folders (spec 2026-12-10-folder-pins-design) ─────────────────
// The account's Pinned group, at the top of its tree. Each pinned folder
// also stays in its place in the tree: the group is a shortcut, not a move.

/** A pinned folder's row in the Pinned group: its tree row, flattened. */
export type PinnedFolderRow = FolderRow & {
  /** The parent folder's name, shown only when two pinned folders share a
   *  name — the group drops the indent that would otherwise tell them apart. */
  parentHint: string | null;
};

/**
 * The rows of `rows` whose path is in `pinned`, in tree order. A pinned path
 * with no row (hidden from the tree, or not pulled yet) is left out.
 */
export function pinnedFolderRows(rows: FolderRow[], pinned: readonly string[]): PinnedFolderRow[] {
  if (pinned.length === 0) return [];
  const want = new Set(pinned);
  const picked = rows.filter((r) => want.has(r.path)).sort((a, b) => compareFolderPaths(a.path, b.path));
  const byName = new Map<string, number>();
  for (const r of picked) byName.set(r.name, (byName.get(r.name) ?? 0) + 1);
  return picked.map((r) => {
    const segs = r.path.split('/');
    const parent = segs.length > 2 ? segs[segs.length - 2] : null;
    return {
      ...r,
      depth: 0,
      parentHint: (byName.get(r.name) ?? 0) > 1 && parent ? stripWorkflowMarkers(parent) : null,
    };
  });
}

/** A pinned note's shortcut in the account's Pinned section. */
export type PinnedNoteRow = { uuid: string; title: string };

/**
 * The account's pinned notes, for the Sidebar's Pinned section beside the
 * pinned folders (2026-12-10: "pinned note should be in PINNED section too").
 * A shortcut like a pinned folder: the note also stays at the top of its own
 * folder's list. Newest first, the order NoteList gives its Pinned group; one
 * row per uuid, since `$notes` can briefly hold a note twice across a save.
 */
export function pinnedNoteRows(notes: readonly Note[], accountId: string): PinnedNoteRow[] {
  const seen = new Set<string>();
  return notes
    .filter((n) => n.pinned && n.account_id === accountId && n.uuid)
    .sort((a, b) => (Date.parse(b.date) || 0) - (Date.parse(a.date) || 0))
    .filter((n) => (seen.has(n.uuid) ? false : (seen.add(n.uuid), true)))
    .map((n) => ({ uuid: n.uuid, title: displayTitle(n.title.trim()) || 'Untitled' }));
}
