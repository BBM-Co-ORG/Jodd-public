// Pure query parsing, ranking, and grouping for the Command Palette
// (spec 2026-11-30 §3.2). Kept framework-free so unit tests exercise every
// prefix mode, Thai substring match, and account-scoped badge rule directly.

import type { IconName } from '../components/Icon.svelte';
import type { RecentNoteRef } from './recentNotes';
import type { Account } from '../types';
import type { SmartFolderKind } from '../stores/notes';
import type { ViewDef } from '../views/viewsStore';
import { SMART_FOLDER_NAMES } from '../viewName';
import { accountShortName } from '../stores/listView';
import { displayTitle } from '../textDisplay';

export type PaletteMode = 'all' | 'commands' | 'tags' | 'folders';

export interface ParsedPaletteQuery {
  mode: PaletteMode;
  term: string;
}

export function parsePaletteQuery(raw: string): ParsedPaletteQuery {
  const trimmed = raw.trimStart();
  if (trimmed.startsWith('>')) {
    return { mode: 'commands', term: trimmed.slice(1).trim() };
  }
  if (trimmed.startsWith('#')) {
    return { mode: 'tags', term: trimmed.slice(1).trim() };
  }
  if (trimmed.startsWith('/')) {
    return { mode: 'folders', term: trimmed.slice(1).trim() };
  }
  return { mode: 'all', term: trimmed.trim() };
}

export interface PaletteNoteHit {
  account_id: string;
  uuid: string;
  title: string;
  label: string;
  snippet: string;
  modified_ms: number;
  pinned: boolean;
}

export interface PaletteCommand {
  id: string;
  label: string;
  subtitle?: string;
  keywords?: string;
  shortcut?: string;
  icon: IconName;
  run: () => void;
}

export type PaletteGroupKind = 'recent' | 'commands' | 'notes' | 'views' | 'folders' | 'tags';

export interface PaletteItem {
  id: string;
  group: PaletteGroupKind;
  label: string;
  subtitle?: string;
  badge?: string;
  shortcut?: string;
  icon: IconName;
  run: () => void;
}

export interface PaletteGroup {
  kind: PaletteGroupKind;
  title: string;
  items: PaletteItem[];
}

export interface PaletteBuildInput {
  query: string;
  activeAccounts: Account[];
  recentNotes: RecentNoteRef[];
  noteHits: PaletteNoteHit[];
  viewsByAccount: Record<string, ViewDef[]>;
  foldersByAccount: Record<string, string[]>;
  tagsByAccount: Map<string, { tag: string; count: number }[]>;
  commands: PaletteCommand[];
  onOpenNote: (accountId: string, uuid: string) => void;
  onOpenFolder: (accountId: string, path: string) => void;
  onOpenSmartFolder: (accountId: string | null, kind: SmartFolderKind) => void;
  onOpenView: (accountId: string, uuid: string) => void;
  onOpenTag: (accountId: string | null, tag: string) => void;
}

const HIDDEN_WORKFLOW_LEAVES = new Set(['__Views__', '__Templates__', '__Sources__', '__Extracts__']);

function leafOf(path: string): string {
  const idx = path.lastIndexOf('/');
  return idx >= 0 ? path.slice(idx + 1) : path;
}

function matchScore(haystack: string, needleLower: string): number {
  if (!needleLower) return 1;
  const h = haystack.toLowerCase();
  if (h === needleLower) return 3;
  if (h.startsWith(needleLower)) return 2;
  if (h.includes(needleLower)) return 1;
  return 0;
}

function folderDisplayPath(path: string): string {
  return path.startsWith('Notes/') ? path.slice('Notes/'.length) : path;
}

export function buildPaletteGroups(input: PaletteBuildInput): PaletteGroup[] {
  const { mode, term } = parsePaletteQuery(input.query);
  const needle = term.toLowerCase();
  const multiAccount = input.activeAccounts.length > 1;
  const activeMap = new Map(input.activeAccounts.map((a) => [a.id, a]));

  const badgeFor = (accountId: string): string | undefined => {
    if (!multiAccount) return undefined;
    const acct = activeMap.get(accountId);
    return acct ? accountShortName(acct, input.activeAccounts) : accountId;
  };

  // Zero-query state: Recent notes (up to 5) + Quick actions.
  if (mode === 'all' && !needle) {
    const groups: PaletteGroup[] = [];
    const recentItems: PaletteItem[] = input.recentNotes
      .filter((n) => activeMap.has(n.account_id))
      .slice(0, 5)
      .map((n) => ({
        id: `recent:${n.account_id}:${n.uuid}`,
        group: 'recent',
        label: displayTitle(n.title || 'Untitled'),
        subtitle: folderDisplayPath(n.label),
        badge: badgeFor(n.account_id),
        icon: 'clock',
        run: () => input.onOpenNote(n.account_id, n.uuid),
      }));
    if (recentItems.length > 0) {
      groups.push({ kind: 'recent', title: 'Recent notes', items: recentItems });
    }
    const quickCommands: PaletteItem[] = input.commands.map((c) => ({
      id: `cmd:${c.id}`,
      group: 'commands',
      label: c.label,
      subtitle: c.subtitle,
      shortcut: c.shortcut,
      icon: c.icon,
      run: c.run,
    }));
    if (quickCommands.length > 0) {
      groups.push({ kind: 'commands', title: 'Quick actions', items: quickCommands });
    }
    return groups;
  }

  const groups: PaletteGroup[] = [];

  // Commands
  if (mode === 'all' || mode === 'commands') {
    const cap = mode === 'commands' ? 25 : 5;
    const matched = input.commands
      .map((c) => {
        const s = Math.max(
          matchScore(c.label, needle),
          c.keywords ? (c.keywords.toLowerCase().includes(needle) ? 1 : 0) : 0,
          c.subtitle ? (c.subtitle.toLowerCase().includes(needle) ? 1 : 0) : 0,
        );
        return { c, s };
      })
      .filter(({ s }) => s > 0)
      .sort((a, b) => b.s - a.s)
      .slice(0, cap)
      .map(({ c }): PaletteItem => ({
        id: `cmd:${c.id}`,
        group: 'commands',
        label: c.label,
        subtitle: c.subtitle,
        shortcut: c.shortcut,
        icon: c.icon,
        run: c.run,
      }));
    if (matched.length > 0) {
      groups.push({ kind: 'commands', title: 'Commands', items: matched });
    }
  }

  // Notes (from Rust search_palette)
  if (mode === 'all' && input.noteHits.length > 0) {
    const items: PaletteItem[] = input.noteHits.slice(0, 12).map((hit) => ({
      id: `note:${hit.account_id}:${hit.uuid}`,
      group: 'notes',
      label: displayTitle(hit.title || 'Untitled'),
      subtitle: hit.snippet || folderDisplayPath(hit.label),
      badge: badgeFor(hit.account_id),
      icon: hit.pinned ? 'pin' : 'pencil',
      run: () => input.onOpenNote(hit.account_id, hit.uuid),
    }));
    groups.push({ kind: 'notes', title: 'Notes', items });
  }

  // Views (built-in 4 + saved __Views__)
  if (mode === 'all') {
    const viewHits: { item: PaletteItem; score: number }[] = [];
    const builtInAccount = multiAccount ? null : (input.activeAccounts[0]?.id ?? null);
    const builtIns: { kind: SmartFolderKind; icon: IconName }[] = [
      { kind: 'orphaned', icon: 'link' },
      { kind: 'stale', icon: 'clock' },
      { kind: 'extracts', icon: 'sparkle' },
      { kind: 'unreviewed', icon: 'eye' },
    ];
    for (const b of builtIns) {
      const name = SMART_FOLDER_NAMES[b.kind];
      const s = matchScore(name, needle);
      if (s > 0) {
        viewHits.push({
          score: s,
          item: {
            id: `smart:${b.kind}`,
            group: 'views',
            label: name,
            subtitle: multiAccount ? 'All accounts' : 'View',
            icon: b.icon,
            run: () => input.onOpenSmartFolder(builtInAccount, b.kind),
          },
        });
      }
    }
    for (const acct of input.activeAccounts) {
      const defs = input.viewsByAccount[acct.id] ?? [];
      for (const def of defs) {
        const s = matchScore(def.name, needle);
        if (s > 0) {
          const isTaskView = def.lines.some((l) => /^show\s*:\s*tasks\b/i.test(l));
          viewHits.push({
            score: s,
            item: {
              id: `view:${acct.id}:${def.uuid}`,
              group: 'views',
              label: displayTitle(def.name),
              subtitle: 'Saved view',
              badge: badgeFor(acct.id),
              icon: isTaskView ? 'checkbox' : 'search',
              run: () => input.onOpenView(acct.id, def.uuid),
            },
          });
        }
      }
    }
    const items = viewHits
      .sort((a, b) => b.score - a.score || a.item.label.localeCompare(b.item.label))
      .slice(0, 6)
      .map((x) => x.item);
    if (items.length > 0) {
      groups.push({ kind: 'views', title: 'Views', items });
    }
  }

  // Folders
  if (mode === 'all' || mode === 'folders') {
    const cap = mode === 'folders' ? 25 : 6;
    const folderHits: { item: PaletteItem; score: number }[] = [];
    for (const acct of input.activeAccounts) {
      const paths = input.foldersByAccount[acct.id] ?? [];
      for (const path of paths) {
        const leaf = leafOf(path);
        if (HIDDEN_WORKFLOW_LEAVES.has(leaf)) continue;
        const display = folderDisplayPath(path);
        const s = Math.max(matchScore(leaf, needle), matchScore(display, needle));
        if (s > 0) {
          folderHits.push({
            score: s,
            item: {
              id: `folder:${acct.id}:${path}`,
              group: 'folders',
              label: leaf,
              subtitle: display !== leaf ? display : undefined,
              badge: badgeFor(acct.id),
              icon: 'folder',
              run: () => input.onOpenFolder(acct.id, path),
            },
          });
        }
      }
    }
    const items = folderHits
      .sort((a, b) => b.score - a.score || a.item.label.localeCompare(b.item.label))
      .slice(0, cap)
      .map((x) => x.item);
    if (items.length > 0) {
      groups.push({ kind: 'folders', title: 'Folders', items });
    }
  }

  // Tags
  if (mode === 'all' || mode === 'tags') {
    const cap = mode === 'tags' ? 25 : 6;
    const tagCounts = new Map<string, number>();
    for (const acct of input.activeAccounts) {
      for (const entry of input.tagsByAccount.get(acct.id) ?? []) {
        tagCounts.set(entry.tag, (tagCounts.get(entry.tag) ?? 0) + entry.count);
      }
    }
    const tagTargetAccount = multiAccount ? null : (input.activeAccounts[0]?.id ?? null);
    const items = [...tagCounts.entries()]
      .map(([tag, count]) => ({ tag, count, score: matchScore(tag, needle) }))
      .filter(({ score }) => score > 0)
      .sort((a, b) => b.score - a.score || b.count - a.count || a.tag.localeCompare(b.tag))
      .slice(0, cap)
      .map(({ tag, count }): PaletteItem => ({
        id: `tag:${tag}`,
        group: 'tags',
        label: `#${tag}`,
        subtitle: `${count} ${count === 1 ? 'note' : 'notes'}${multiAccount ? ' · All accounts' : ''}`,
        icon: 'tag',
        run: () => input.onOpenTag(tagTargetAccount, tag),
      }));
    if (items.length > 0) {
      groups.push({ kind: 'tags', title: 'Tags', items });
    }
  }

  return groups;
}
