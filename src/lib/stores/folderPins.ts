// Folder pins (spec 2026-12-10-folder-pins-design): which folders each
// account has pinned, for the Sidebar's Pinned group (desktop and phone) and
// the folder menu's Pin / Unpin item.
//
// Local-first: `setFolderPin` changes this store before it calls the backend
// and puts it back if the call fails. The Sidebar's folder refresh replaces
// the whole map from SQLite (`list_pinned_folders`), which is also how a pin
// made on another device arrives — but a refresh that started before a local
// toggle would carry the pre-toggle list, so it is dropped (`pinEpoch`).

import { get, writable } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import { error } from './notes';
import { failureText } from '../errorText';

/** accountId → pinned folder paths, in path order. */
export const pinnedFolders = writable<Record<string, string[]>>({});

let epoch = 0;

/** Read before a refresh starts its `list_pinned_folders` calls. */
export function pinEpoch(): number {
  return epoch;
}

/**
 * A refresh's result. Ignored when a pin changed locally after the refresh
 * began: its lists may predate that change, and the next refresh is due
 * anyway.
 */
export function applyPinnedFolders(startedAt: number, next: Record<string, string[]>): void {
  if (startedAt !== epoch) return;
  pinnedFolders.set(next);
}

export function isFolderPinned(
  map: Record<string, string[]>,
  accountId: string | null | undefined,
  path: string | null | undefined,
): boolean {
  if (!accountId || !path) return false;
  return (map[accountId] ?? []).includes(path);
}

function withPin(list: string[], path: string, pinned: boolean): string[] {
  const rest = list.filter((p) => p !== path);
  return pinned ? [...rest, path].sort() : rest;
}

/** Pin or unpin one folder: the store now, SQLite next, rolled back on failure. */
export async function setFolderPin(accountId: string, path: string, pinned: boolean): Promise<void> {
  const prev = get(pinnedFolders);
  epoch += 1;
  pinnedFolders.set({ ...prev, [accountId]: withPin(prev[accountId] ?? [], path, pinned) });
  try {
    await invoke('set_folder_pin', { accountId, path, pinned });
  } catch (e) {
    console.error('set_folder_pin failed', e);
    epoch += 1;
    const now = get(pinnedFolders);
    pinnedFolders.set({ ...now, [accountId]: withPin(now[accountId] ?? [], path, !pinned) });
    error.set(failureText(pinned ? 'pin the folder' : 'unpin the folder', e));
  }
}
