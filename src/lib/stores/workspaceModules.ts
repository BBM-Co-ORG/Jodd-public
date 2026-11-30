// Workspace Progressive Disclosure modules (spec 2026-11-30 §2.1):
// four independent boolean toggles persisted in `jodd.workspace.modules`.
// Hiding a module never deletes data or pauses sync; disabling `dailyTasks`
// or `viewsProperties` while its view is open bounces selection to `Notes`.
import { get, writable } from 'svelte/store';
import {
  activeAccounts,
  currentAccount,
  selectedFolder,
  selectedSmartFolder,
} from './notes';

export type WorkspaceModuleKey = 'dailyTasks' | 'viewsProperties' | 'rightPane' | 'aiAgents';

export interface WorkspaceModules {
  dailyTasks: boolean;
  viewsProperties: boolean;
  rightPane: boolean;
  aiAgents: boolean;
}

export const WORKSPACE_MODULES_KEY = 'jodd.workspace.modules';

export const DEFAULT_WORKSPACE_MODULES: WorkspaceModules = {
  dailyTasks: true,
  viewsProperties: true,
  rightPane: true,
  aiAgents: true,
};

function readModules(): WorkspaceModules {
  try {
    const raw = localStorage.getItem(WORKSPACE_MODULES_KEY);
    if (!raw) return { ...DEFAULT_WORKSPACE_MODULES };
    const parsed = JSON.parse(raw) as Partial<Record<WorkspaceModuleKey, unknown>>;
    return {
      dailyTasks: typeof parsed.dailyTasks === 'boolean' ? parsed.dailyTasks : true,
      viewsProperties: typeof parsed.viewsProperties === 'boolean' ? parsed.viewsProperties : true,
      rightPane: typeof parsed.rightPane === 'boolean' ? parsed.rightPane : true,
      aiAgents: typeof parsed.aiAgents === 'boolean' ? parsed.aiAgents : true,
    };
  } catch {
    return { ...DEFAULT_WORKSPACE_MODULES };
  }
}

function writeModules(m: WorkspaceModules): void {
  try {
    localStorage.setItem(WORKSPACE_MODULES_KEY, JSON.stringify(m));
  } catch {
    /* blocked storage: the toggle still applies for this session */
  }
}

export const workspaceModules = writable<WorkspaceModules>(readModules());

/**
 * Set a single workspace module toggle and persist it immediately.
 * If disabling `dailyTasks` or `viewsProperties` leaves a hidden smart/saved
 * view selected, bounce selection back to the current account's `Notes` folder.
 */
export function setWorkspaceModule(key: WorkspaceModuleKey, enabled: boolean): void {
  let next!: WorkspaceModules;
  workspaceModules.update((prev) => {
    next = { ...prev, [key]: enabled };
    return next;
  });
  writeModules(next);

  if (!enabled) {
    const sf = get(selectedSmartFolder);
    const shouldBounce =
      (key === 'dailyTasks' && sf?.kind === 'today') ||
      (key === 'viewsProperties' && sf !== null && sf.kind !== 'today');
    if (shouldBounce) {
      const acct = get(currentAccount) ?? get(activeAccounts)[0]?.id ?? null;
      if (acct && get(currentAccount) !== acct) currentAccount.set(acct);
      selectedSmartFolder.set(null);
      selectedFolder.set('Notes');
    }
  }
}

/** Reload from localStorage (used by tests). */
export function reloadWorkspaceModules(): WorkspaceModules {
  const m = readModules();
  workspaceModules.set(m);
  return m;
}
