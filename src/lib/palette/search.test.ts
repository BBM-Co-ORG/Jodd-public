import { describe, expect, it, vi, beforeEach } from 'vitest';
import { get } from 'svelte/store';
import { parsePaletteQuery, buildPaletteGroups, type PaletteBuildInput } from './search';
import { recentNotes, recordRecentNote, pruneRecentNotes, clearRecentNotes } from './recentNotes';
import type { Account } from '../types';

const ACCTS: Account[] = [
  { id: 'gmail:a@example.com', email: 'a@example.com', backend_kind: 'gmail', status: 'active' } as Account,
  { id: 'icloud:b@example.com', email: 'b@example.com', backend_kind: 'icloud', status: 'active' } as Account,
];

function makeInput(overrides: Partial<PaletteBuildInput> = {}): PaletteBuildInput {
  return {
    query: '',
    activeAccounts: ACCTS,
    recentNotes: [
      { account_id: 'gmail:a@example.com', uuid: 'u1', title: 'Weekly Plan', label: 'Notes/Work' },
      { account_id: 'icloud:b@example.com', uuid: 'u2', title: 'สรุปประชุม', label: 'Notes' },
    ],
    noteHits: [],
    viewsByAccount: {
      'gmail:a@example.com': [
        { uuid: 'v1', name: 'Open Tasks', label: 'Notes/__Views__', lines: ['Show: tasks', 'Done: no'], errors: [] },
      ],
    },
    foldersByAccount: {
      'gmail:a@example.com': ['Notes', 'Notes/Work', 'Notes/__Views__', 'Notes/__Templates__', 'Notes/__Sources__'],
      'icloud:b@example.com': ['Notes', 'Notes/โครงการ'],
    },
    tagsByAccount: new Map([
      ['gmail:a@example.com', [{ tag: 'work', count: 3 }, { tag: 'urgent', count: 1 }]],
      ['icloud:b@example.com', [{ tag: 'work', count: 2 }, { tag: 'ส่วนตัว', count: 4 }]],
    ]),
    commands: [
      { id: 'new-note', label: 'New note', shortcut: 'Cmd+N', icon: 'note-plus', run: vi.fn() },
      { id: 'ask-jodd', label: 'Ask Jodd…', keywords: 'ai chat', shortcut: 'Cmd+Shift+J', icon: 'chat', run: vi.fn() },
    ],
    onOpenNote: vi.fn(),
    onOpenFolder: vi.fn(),
    onOpenSmartFolder: vi.fn(),
    onOpenView: vi.fn(),
    onOpenTag: vi.fn(),
    ...overrides,
  };
}

describe('parsePaletteQuery', () => {
  it('parses prefix modes and trims cleanly', () => {
    expect(parsePaletteQuery('')).toEqual({ mode: 'all', term: '' });
    expect(parsePaletteQuery('  roadmap  ')).toEqual({ mode: 'all', term: 'roadmap' });
    expect(parsePaletteQuery('> ask')).toEqual({ mode: 'commands', term: 'ask' });
    expect(parsePaletteQuery('#ส่วนตัว')).toEqual({ mode: 'tags', term: 'ส่วนตัว' });
    expect(parsePaletteQuery('/โครงการ')).toEqual({ mode: 'folders', term: 'โครงการ' });
  });
});

describe('buildPaletteGroups', () => {
  it('shows Recent notes and Quick actions on empty query, with multi-account badges', () => {
    const groups = buildPaletteGroups(makeInput());
    expect(groups.map((g) => g.kind)).toEqual(['recent', 'commands']);
    expect(groups[0].items).toHaveLength(2);
    expect(groups[0].items[0].badge).toBeTruthy();
    expect(groups[1].items[0].shortcut).toBe('Cmd+N');
  });

  it('omits account badges when only one active account exists', () => {
    const groups = buildPaletteGroups(makeInput({ activeAccounts: [ACCTS[0]] }));
    expect(groups[0].items).toHaveLength(1);
    expect(groups[0].items[0].badge).toBeUndefined();
  });

  it('excludes __Views__, __Templates__, and __Sources__ from folder hits', () => {
    const groups = buildPaletteGroups(makeInput({ query: '/' }));
    expect(groups).toHaveLength(1);
    expect(groups[0].kind).toBe('folders');
    const labels = groups[0].items.map((i) => i.label);
    expect(labels).toContain('Work');
    expect(labels).toContain('โครงการ');
    expect(labels).not.toContain('__Views__');
    expect(labels).not.toContain('__Templates__');
    expect(labels).not.toContain('__Sources__');
  });

  it('matches Thai folders and tags across prefix modes', () => {
    const folderGroups = buildPaletteGroups(makeInput({ query: '/โครง' }));
    expect(folderGroups[0].items.map((i) => i.label)).toEqual(['โครงการ']);

    const tagGroups = buildPaletteGroups(makeInput({ query: '#ส่วน' }));
    expect(tagGroups[0].items.map((i) => i.label)).toEqual(['#ส่วนตัว']);
  });

  it('deduplicates tags across accounts and surfaces saved + built-in views', () => {
    const tagGroups = buildPaletteGroups(makeInput({ query: '#work' }));
    expect(tagGroups[0].items).toHaveLength(1);

    const viewGroups = buildPaletteGroups(makeInput({ query: 'Open Tasks' }));
    const views = viewGroups.find((g) => g.kind === 'views');
    expect(views?.items[0].label).toBe('Open Tasks');
    expect(views?.items[0].icon).toBe('checkbox');

    const builtIn = buildPaletteGroups(makeInput({ query: 'Not linked' }));
    expect(builtIn.find((g) => g.kind === 'views')?.items[0].label).toBe('Not linked');
  });

  it('includes noteHits in default mode and wires selection callbacks', () => {
    const onOpenNote = vi.fn();
    const groups = buildPaletteGroups(
      makeInput({
        query: 'alpha',
        onOpenNote,
        noteHits: [
          {
            account_id: 'gmail:a@example.com',
            uuid: 'n-alpha',
            title: 'Alpha spec',
            label: 'Notes/Work',
            snippet: 'Details about alpha',
            modified_ms: 100,
            pinned: true,
          },
        ],
      }),
    );
    const notesGroup = groups.find((g) => g.kind === 'notes');
    expect(notesGroup?.items).toHaveLength(1);
    expect(notesGroup?.items[0].icon).toBe('pin');
    notesGroup?.items[0].run();
    expect(onOpenNote).toHaveBeenCalledWith('gmail:a@example.com', 'n-alpha');
  });
});

describe('recentNotes store', () => {
  beforeEach(() => clearRecentNotes());

  it('ignores tmp: notes, deduplicates by (account_id, uuid), caps at 5, and prunes inactive accounts', () => {
    recordRecentNote({ account_id: 'gmail:a@example.com', uuid: 'tmp:123', title: 'Draft', label: 'Notes' });
    expect(get(recentNotes)).toHaveLength(0);

    for (let i = 1; i <= 6; i++) {
      recordRecentNote({ account_id: 'gmail:a@example.com', uuid: `u${i}`, title: `Note ${i}`, label: 'Notes' });
    }
    expect(get(recentNotes).map((n) => n.uuid)).toEqual(['u6', 'u5', 'u4', 'u3', 'u2']);

    // Same uuid on different account stays distinct.
    recordRecentNote({ account_id: 'icloud:b@example.com', uuid: 'u6', title: 'iCloud copy', label: 'Notes' });
    expect(get(recentNotes)[0]).toMatchObject({ account_id: 'icloud:b@example.com', uuid: 'u6' });
    expect(get(recentNotes)[1]).toMatchObject({ account_id: 'gmail:a@example.com', uuid: 'u6' });

    pruneRecentNotes(new Set(['gmail:a@example.com']));
    expect(get(recentNotes).every((n) => n.account_id === 'gmail:a@example.com')).toBe(true);
  });
});
