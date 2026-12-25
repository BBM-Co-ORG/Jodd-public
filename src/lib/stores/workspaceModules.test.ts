// @vitest-environment jsdom
import { describe, it, expect, beforeEach } from 'vitest';
import { get } from 'svelte/store';
import {
  DEFAULT_WORKSPACE_MODULES,
  WORKSPACE_MODULES_KEY,
  reloadWorkspaceModules,
  setWorkspaceModule,
  workspaceModules,
} from './workspaceModules';
import { accounts, currentAccount, selectedFolder, selectedSmartFolder } from './notes';

beforeEach(() => {
  localStorage.clear();
  reloadWorkspaceModules();
  accounts.set([{ id: 'local:a', email: 'a', added_at: '' }] as never);
  currentAccount.set('local:a');
  selectedFolder.set('Notes/Work');
  selectedSmartFolder.set(null);
});

describe('workspaceModules', () => {
  it('defaults all four modules to true and tolerates corrupt storage', () => {
    expect(get(workspaceModules)).toEqual(DEFAULT_WORKSPACE_MODULES);
    localStorage.setItem(WORKSPACE_MODULES_KEY, '{bad json');
    expect(reloadWorkspaceModules()).toEqual(DEFAULT_WORKSPACE_MODULES);
  });

  it('persists module toggles immediately in localStorage', () => {
    setWorkspaceModule('rightPane', false);
    expect(get(workspaceModules).rightPane).toBe(false);
    expect(JSON.parse(localStorage.getItem(WORKSPACE_MODULES_KEY)!).rightPane).toBe(false);
  });

  it('bounces Today back to Notes when dailyTasks is turned off', () => {
    selectedSmartFolder.set({ account: null, kind: 'today' });
    setWorkspaceModule('dailyTasks', false);
    expect(get(selectedSmartFolder)).toBeNull();
    expect(get(selectedFolder)).toBe('Notes');
  });

  it('bounces smart/saved Views back to Notes when viewsProperties is turned off, leaving Today intact', () => {
    selectedSmartFolder.set({ account: 'local:a', kind: 'orphaned' });
    setWorkspaceModule('viewsProperties', false);
    expect(get(selectedSmartFolder)).toBeNull();
    expect(get(selectedFolder)).toBe('Notes');

    selectedSmartFolder.set({ account: null, kind: 'today' });
    expect(get(selectedSmartFolder)?.kind).toBe('today');
  });
});
