import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { get } from 'svelte/store';

const invoke = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...a: unknown[]) => invoke(...a) }));

let mockStatusSeq = 0;
vi.mock('./accountActions', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./accountActions')>()),
  accountStatusChangeSeq: () => mockStatusSeq,
}));

import {
  createAccountPolling,
  PENDING_POLL_MS,
  COUNTS_POLL_MS,
} from './accountPolling';
import { accounts } from '../stores/notes';
import type { Account } from '../types';

const ACTIVE: Account = {
  id: 'gmail:a@b.com',
  email: 'a@b.com',
  added_at: '2026-01-01T00:00:00Z',
  backend_kind: 'gmail',
  status: 'active',
};
const DRAINING: Account = {
  id: 'icloud:d@e.com',
  email: 'd@e.com',
  added_at: '2026-01-01T00:00:00Z',
  backend_kind: 'icloud',
  status: 'draining',
};
const ZERO = { notes: 0, deletes: 0, pins: 0, folders: 0, blocked: 0 };

beforeEach(() => {
  vi.useFakeTimers();
  invoke.mockReset();
  mockStatusSeq = 0;
  accounts.set([ACTIVE, DRAINING]);
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('createAccountPolling', () => {
  it('drops stale count_pending_pushes responses via per-account sequence guard', async () => {
    let resolveFirst!: (v: unknown) => void;
    let resolveSecond!: (v: unknown) => void;
    let call = 0;
    invoke.mockImplementation(() => {
      call += 1;
      return new Promise((res) => {
        if (call === 1) resolveFirst = res;
        else resolveSecond = res;
      });
    });

    const polling = createAccountPolling();
    polling.refreshCounts([ACTIVE.id]);
    polling.refreshCounts([ACTIVE.id]);

    // Second (fresher) resolves first, then first (stale) resolves later.
    resolveSecond({ ...ZERO, notes: 1 });
    await Promise.resolve();
    expect(get(polling.countsByAccount)[ACTIVE.id]?.counts?.notes).toBe(1);

    resolveFirst({ ...ZERO, notes: 99 });
    await Promise.resolve();
    expect(get(polling.countsByAccount)[ACTIVE.id]?.counts?.notes).toBe(1);

    polling.dispose();
  });

  it('drops stale list_accounts poll if accountStatusChangeSeq changed while in flight', async () => {
    let resolveList!: (v: unknown) => void;
    invoke.mockImplementation((cmd: string) => {
      if (cmd === 'list_accounts') return new Promise((res) => { resolveList = res; });
      return Promise.resolve({ ...ZERO, notes: 2 });
    });

    const polling = createAccountPolling();
    polling.setPendingActive(true);
    await Promise.resolve();
    expect(get(polling.pending)[DRAINING.id]).toBe(2);

    // A status write happened while list_accounts was in flight.
    mockStatusSeq += 1;
    resolveList([ACTIVE]);
    await Promise.resolve();

    // Must not clobber accounts store.
    expect(get(accounts).map((a) => a.id)).toEqual([ACTIVE.id, DRAINING.id]);
    polling.dispose();
  });

  it('polls on 3s and 5s intervals and stops cleanly on dispose()', async () => {
    invoke.mockImplementation((cmd: string) => {
      if (cmd === 'list_accounts') return Promise.resolve([ACTIVE, DRAINING]);
      return Promise.resolve(ZERO);
    });

    const polling = createAccountPolling();
    polling.setPendingActive(true);
    polling.setActiveAccountIds([ACTIVE.id]);
    const initialCalls = invoke.mock.calls.length;
    expect(initialCalls).toBe(3); // draining pending + list_accounts + active counts

    await vi.advanceTimersByTimeAsync(PENDING_POLL_MS);
    expect(invoke.mock.calls.length).toBeGreaterThan(initialCalls);

    await vi.advanceTimersByTimeAsync(COUNTS_POLL_MS);
    const beforeDispose = invoke.mock.calls.length;
    polling.dispose();

    await vi.advanceTimersByTimeAsync(COUNTS_POLL_MS * 3);
    expect(invoke.mock.calls.length).toBe(beforeDispose);
  });
});
