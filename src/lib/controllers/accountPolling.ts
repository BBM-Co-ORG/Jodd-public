// Background polling for the Sidebar's two sync-state feeds:
//   1. Inactive-group pending poll (3s while the account panel's Inactive group
//      is open): counts remaining queued edits for draining accounts and picks
//      up the worker's draining → inactive transition via `list_accounts`,
//      guarded by `accountStatusChangeSeq()` so an in-flight poll never
//      clobbers a fresher optimistic status write.
//   2. Active-accounts sync counts poll (5s while active accounts are on
//      screen): reads `count_pending_pushes` per account with latest-call-wins
//      sequence guards so a slow response never overwrites a newer one.
import { invoke } from '@tauri-apps/api/core';
import { get, writable, type Readable } from 'svelte/store';
import { accounts } from '../stores/notes';
import { partitionAccounts } from '../stores/accountStatus';
import type { Account } from '../types';
import {
  accountStatusChangeSeq,
  totalPending,
  type PendingPushes,
} from './accountActions';

export const PENDING_POLL_MS = 3_000;
export const COUNTS_POLL_MS = 5_000;

export interface AccountCountRead {
  counts?: PendingPushes;
  failed: boolean;
}

export interface AccountPolling {
  readonly pending: Readable<Record<string, number>>;
  readonly pendingError: Readable<Record<string, boolean>>;
  readonly countsByAccount: Readable<Record<string, AccountCountRead>>;
  setPendingActive(active: boolean): void;
  setActiveAccountIds(ids: string[]): void;
  refreshPending(): void;
  refreshCounts(ids: string[]): void;
  dispose(): void;
}

export function createAccountPolling(): AccountPolling {
  const pendingStore = writable<Record<string, number>>({});
  // True for an account whose last count_pending_pushes call failed. Kept
  // separate from `pending` (rather than deleting the stale entry) so the
  // row can tell "never fetched yet" (shows "…") apart from "fetch keeps
  // failing" (shows an explicit warning) instead of both looking identical.
  const pendingErrorStore = writable<Record<string, boolean>>({});
  const countsByAccountStore = writable<Record<string, AccountCountRead>>({});

  let disposed = false;
  let pendingPollHandle: ReturnType<typeof setInterval> | null = null;

  const countSeq: Record<string, number> = {};
  let countsPollKey = '';
  let countsPollHandle: ReturnType<typeof setInterval> | null = null;

  function refreshPending(): void {
    const dismissedAccounts = partitionAccounts(get(accounts)).dismissed;
    for (const a of dismissedAccounts.filter((x) => x.status === 'draining')) {
      invoke<PendingPushes>('count_pending_pushes', { accountId: a.id })
        .then((c) => {
          if (disposed) return;
          pendingStore.update((prev) => ({ ...prev, [a.id]: totalPending(c) }));
          pendingErrorStore.update((prev) => (prev[a.id] ? { ...prev, [a.id]: false } : prev));
        })
        .catch((e) => {
          // Logged, not swallowed — a command that keeps failing must be
          // visible (see pendingError), not indistinguishable from a slow load.
          console.error(`count_pending_pushes failed for ${a.id}:`, e);
          if (disposed) return;
          pendingErrorStore.update((prev) => ({ ...prev, [a.id]: true }));
        });
    }
    // The worker flips draining -> inactive on its own 5s tick, entirely in
    // Rust, and emits no event — so the frontend `accounts` store (last
    // written by the optimistic status writes in accountActions) otherwise never
    // learns the drain finished. Piggyback that pickup on this same poll
    // (already scoped to exactly when the Inactive group is open) instead of
    // adding a second timer. The backend is authoritative here, so replace
    // the whole list rather than patch individual fields.
    //
    // Same latest-call-wins guard: this fetch can straddle a user click on
    // "Stop waiting" / "Reactivate", whose status write does its own optimistic
    // snapshot/mutate/invoke/rollback. If that happens, this response is a
    // stale snapshot from before (or during) that optimistic write and must not
    // clobber it — drop it and let the NEXT poll tick (3s later) pick up the
    // settled state instead.
    const seq = accountStatusChangeSeq();
    invoke<Account[]>('list_accounts')
      .then((list) => {
        if (disposed || accountStatusChangeSeq() !== seq) return;
        accounts.set(list);
      })
      .catch((e) => console.error('list_accounts (inactive-group poll) failed', e));
  }

  function setPendingActive(active: boolean): void {
    if (disposed) return;
    if (active) {
      if (pendingPollHandle === null) {
        refreshPending();
        pendingPollHandle = setInterval(refreshPending, PENDING_POLL_MS);
      }
    } else if (pendingPollHandle !== null) {
      clearInterval(pendingPollHandle);
      pendingPollHandle = null;
    }
  }

  function refreshCounts(ids: string[]): void {
    for (const id of ids) {
      const seq = (countSeq[id] = (countSeq[id] ?? 0) + 1);
      invoke<PendingPushes>('count_pending_pushes', { accountId: id })
        .then((counts) => {
          if (!disposed && countSeq[id] === seq) {
            countsByAccountStore.update((prev) => ({ ...prev, [id]: { counts, failed: false } }));
          }
        })
        .catch((e) => {
          console.error(`count_pending_pushes (sidebar) failed for ${id}:`, e);
          if (!disposed && countSeq[id] === seq) {
            countsByAccountStore.update((prev) => ({ ...prev, [id]: { failed: true } }));
          }
        });
    }
  }

  function stopCountsPoll(): void {
    if (countsPollHandle !== null) clearInterval(countsPollHandle);
    countsPollHandle = null;
    countsPollKey = '';
  }

  function setActiveAccountIds(ids: string[]): void {
    if (disposed) return;
    if (ids.length > 0) {
      const key = ids.join('\n');
      if (key !== countsPollKey) {
        stopCountsPoll();
        countsPollKey = key;
        const snapshot = [...ids];
        refreshCounts(snapshot);
        countsPollHandle = setInterval(() => refreshCounts(snapshot), COUNTS_POLL_MS);
      }
    } else {
      stopCountsPoll();
    }
  }

  function dispose(): void {
    disposed = true;
    if (pendingPollHandle !== null) {
      clearInterval(pendingPollHandle);
      pendingPollHandle = null;
    }
    stopCountsPoll();
  }

  return {
    pending: { subscribe: pendingStore.subscribe },
    pendingError: { subscribe: pendingErrorStore.subscribe },
    countsByAccount: { subscribe: countsByAccountStore.subscribe },
    setPendingActive,
    setActiveAccountIds,
    refreshPending,
    refreshCounts,
    dispose,
  };
}
