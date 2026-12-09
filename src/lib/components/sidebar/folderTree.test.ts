// Agent folders (spec 2026-10-28 §6): one rule for the Sidebar's "Agents"
// group and for which folders are protected from rename/move/delete.
import { describe, it, expect } from 'vitest';
import {
  agentFolderRoot,
  ancestorPaths,
  buildRows,
  compareFolderPaths,
  isAgentFolder,
  isAgentLeaf,
  isProtectedAgentFolder,
  isValidDropTarget,
  isWorkspaceSystemFolder,
  moveTargetState,
  splitAccountRows,
  stripWorkflowMarkers,
} from './folderTree';

const KINDS: Record<string, string> = {
  'Notes/__Agent__': 'system_workflow',
  'Notes/__Claude__': 'system_workflow',
  'Notes/__Extracts__': 'system_workflow', // retired
  'Notes/Lessons': 'system_workflow', // legacy plain name, never demoted
  'Notes/__Agent__/__Scratch__': 'system_workflow', // nested agent folder
};

describe('agent folders', () => {
  it.each([
    // [path, root, in the group, protected]
    ['Notes', null, false, false],
    ['Notes/Work', null, false, false],
    ['Notes/__Agent__', 'Notes/__Agent__', true, true],
    ['Notes/__Agent__/Projects', 'Notes/__Agent__', true, false],
    ['Notes/__Agent__/Projects/EV', 'Notes/__Agent__', true, false],
    ['Notes/__Agent__/__Scratch__', 'Notes/__Agent__/__Scratch__', true, true],
    ['Notes/__Claude__', 'Notes/__Claude__', true, true],
    ['Notes/__Extracts__', null, false, false],
    ['Notes/__Extracts__/old', null, false, false],
    ['Notes/Lessons', null, false, false],
  ] as const)('%s', (path, root, inGroup, isProtected) => {
    expect(agentFolderRoot(KINDS, path)).toBe(root);
    expect(isAgentFolder(KINDS, path)).toBe(inGroup);
    expect(isProtectedAgentFolder(KINDS, path)).toBe(isProtected);
  });

  it('needs the kind as well as the leaf: a __name__ path the kinds map has not stamped yet is ordinary', () => {
    expect(isAgentFolder({}, 'Notes/__Claude__')).toBe(false);
  });

  it('isAgentLeaf reads the leaf pattern alone, retired names excluded', () => {
    expect(isAgentLeaf('__Claude__')).toBe(true);
    expect(isAgentLeaf('__Extracts__')).toBe(false);
    expect(isAgentLeaf('Claude')).toBe(false);
    expect(isAgentLeaf('____')).toBe(false);
  });

  it('saved views and templates are never agent folders (spec 2026-11-30 §6.1)', () => {
    expect(isAgentLeaf('__Views__')).toBe(false);
    expect(isAgentLeaf('__Templates__')).toBe(false);
    const kinds = { 'Notes/__Templates__': 'system_workflow', 'Notes/__Views__': 'system_workflow' };
    expect(isAgentFolder(kinds, 'Notes/__Templates__')).toBe(false);
    expect(isAgentFolder(kinds, 'Notes/__Views__')).toBe(false);
    expect(isWorkspaceSystemFolder('Notes/__Templates__')).toBe(true);
    expect(isWorkspaceSystemFolder('Notes/__Views__/Old')).toBe(true);
    expect(isWorkspaceSystemFolder('Notes/Templates')).toBe(false);
  });

  it('stripWorkflowMarkers keeps a name without markers', () => {
    expect(stripWorkflowMarkers('__Agent__')).toBe('Agent');
    expect(stripWorkflowMarkers('Work')).toBe('Work');
    expect(stripWorkflowMarkers('____')).toBe('____');
  });
});

// A folder's children must list right under it. Sorting whole paths put
// `AI-VDO` between `AI` and `AI/Colibrì`, because '-' (and ' ', '.') sort
// before '/', so expanding AI showed its children under the wrong row.
describe('compareFolderPaths', () => {
  it('keeps a folder and its children together ahead of a sibling sharing its prefix', () => {
    const paths = [
      'Notes/Learning/AI-VDO',
      'Notes/Learning/AI/Colibrì',
      'Notes/Learning/AI',
      'Notes/Learning/AI Tools',
      'Notes/Learning/AI.old',
      'Notes/Learning/AI/Mew',
      'Notes/Learning/Cloudflare',
      'Notes/Learning',
    ];
    expect([...paths].sort(compareFolderPaths)).toEqual([
      'Notes/Learning',
      'Notes/Learning/AI',
      'Notes/Learning/AI/Colibrì',
      'Notes/Learning/AI/Mew',
      'Notes/Learning/AI Tools',
      'Notes/Learning/AI-VDO',
      'Notes/Learning/AI.old',
      'Notes/Learning/Cloudflare',
    ]);
  });

  it('orders segments the way the sidebar always has (case-insensitive, Thai included)', () => {
    expect(['Notes/b', 'Notes/มนต์', 'Notes/A'].sort(compareFolderPaths)).toEqual([
      'Notes/A',
      'Notes/b',
      'Notes/มนต์',
    ]);
  });
});

describe('ancestorPaths', () => {
  it('returns empty for root or sentinel paths without slashes', () => {
    expect(ancestorPaths('Notes')).toEqual([]);
    expect(ancestorPaths('__ALL__')).toEqual([]);
  });

  it('returns every ancestor from shallowest to deepest', () => {
    expect(ancestorPaths('Notes/Work')).toEqual(['Notes']);
    expect(ancestorPaths('Notes/Work/Q1/Draft')).toEqual([
      'Notes',
      'Notes/Work',
      'Notes/Work/Q1',
    ]);
  });
});

describe('buildRows', () => {
  it('merges counts, backend folders, implicit ancestors, and the Notes root in tree order', () => {
    const rows = buildRows(
      { 'Notes/Work/Q1': 3, Notes: 2 },
      ['Notes/Home', 'Notes/Work/Archive'],
    );
    expect(rows).toEqual([
      { path: 'Notes', name: 'Notes', depth: 0, count: 2 },
      { path: 'Notes/Home', name: 'Home', depth: 1, count: 0 },
      { path: 'Notes/Work', name: 'Work', depth: 1, count: 0 },
      { path: 'Notes/Work/Archive', name: 'Archive', depth: 2, count: 0 },
      { path: 'Notes/Work/Q1', name: 'Q1', depth: 2, count: 3 },
    ]);
  });
});

describe('splitAccountRows', () => {
  it('routes agent folders to workflow, hides workspace system folders, and keeps retired/ordinary rows in user', () => {
    const rows = buildRows(
      {},
      [
        'Notes/Work',
        'Notes/__Agent__',
        'Notes/__Agent__/Projects',
        'Notes/__Extracts__',
        'Notes/Lessons',
        'Notes/__Views__',
        'Notes/__Templates__/Daily',
      ],
    );
    const split = splitAccountRows(rows, {
      ...KINDS,
      'Notes/__Views__': 'system_workflow',
      'Notes/__Templates__': 'system_workflow',
    });
    expect(split.user.map((r) => r.path)).toEqual([
      'Notes',
      'Notes/__Extracts__',
      'Notes/Lessons',
      'Notes/Work',
    ]);
    expect(split.workflow.map((r) => r.path)).toEqual([
      'Notes/__Agent__',
      'Notes/__Agent__/Projects',
    ]);
  });
});

describe('isValidDropTarget & moveTargetState', () => {
  it('rejects self, descendants, agent folders, and current parent', () => {
    expect(isValidDropTarget('Notes/Work', 'Notes/Work', KINDS)).toBe(false);
    expect(isValidDropTarget('Notes/Work', 'Notes/Work/Q1', KINDS)).toBe(false);
    expect(isValidDropTarget('Notes/Work', 'Notes/__Agent__', KINDS)).toBe(false);
    expect(isValidDropTarget('Notes/Work', 'Notes/__Agent__/Projects', KINDS)).toBe(false);
    expect(isValidDropTarget('Notes/Work', 'Notes', KINDS)).toBe(false);
    expect(isValidDropTarget('Notes/Work', 'Notes/Home', KINDS)).toBe(true);
    expect(isValidDropTarget('Notes/Work/Q1', 'Notes', KINDS)).toBe(true);
  });

  it('classifies move targets into hide, parent, and valid', () => {
    expect(moveTargetState('Notes/Work', 'Notes/Work', KINDS)).toBe('hide');
    expect(moveTargetState('Notes/Work', 'Notes/Work/Q1', KINDS)).toBe('hide');
    expect(moveTargetState('Notes/Work', 'Notes/__Agent__', KINDS)).toBe('hide');
    expect(moveTargetState('Notes/Work', 'Notes', KINDS)).toBe('parent');
    expect(moveTargetState('Notes/Work', 'Notes/Home', KINDS)).toBe('valid');
  });
});
