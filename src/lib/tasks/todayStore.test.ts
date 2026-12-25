import { describe, it, expect, vi, beforeEach } from 'vitest';
import { get } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import {
  accounts,
  error,
  notes,
  selectedNote,
  selectedSmartFolder,
} from '../stores/notes';
import type { ViewTaskRow } from '../views/viewsStore';
import {
  refreshToday,
  refreshTodayBadge,
  registerEditorTaskBridge,
  rescheduleTask,
  todayBadge,
  todayResult,
  toggleTask,
  type SavedNoteEcho,
  type TodayResult,
} from './todayStore';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
}));

const mockInvoke = vi.mocked(invoke);

function sampleRow(overrides: Partial<ViewTaskRow> = {}): ViewTaskRow {
  return {
    account_id: 'gmail:a@x.com',
    uuid: 'u-1',
    title: 'Project Plan',
    label: 'Notes/Work',
    idx: 0,
    depth: 0,
    text: 'Ship Phase 2b 📅 2026-11-30',
    done: false,
    due: '2026-11-30',
    local_version: 3,
    writable: true,
    ...overrides,
  };
}

function sampleToday(row: ViewTaskRow): TodayResult {
  return {
    today: '2026-11-30',
    overdue: [],
    due_today: [row],
    notes_due: [],
    upcoming: [],
    completed_today: [],
    badge: { total: 1, overdue: 0 },
  };
}

describe('tasks/todayStore', () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    accounts.set([
      { id: 'gmail:a@x.com', email: 'a@x.com', added_at: '', backend_kind: 'gmail', status: 'active' },
    ]);
    selectedSmartFolder.set({ account: null, kind: 'today' });
    notes.set([]);
    selectedNote.set(null);
    error.set(null);
    todayResult.set(null);
    todayBadge.set({ total: 0, overdue: 0 });
  });

  it('refreshes Today composite and sidebar badge', async () => {
    const row = sampleRow();
    mockInvoke.mockImplementation(async (cmd) => {
      if (cmd === 'run_today_view') return sampleToday(row);
      if (cmd === 'today_badge_count') return { total: 3, overdue: 1 };
      return null;
    });

    await refreshToday(null);
    await refreshTodayBadge();

    expect(get(todayResult)?.due_today).toHaveLength(1);
    expect(get(todayBadge)).toEqual({ total: 3, overdue: 1 });
  });

  it('toggles a writable task, flushes open editor first, and applies echo', async () => {
    const row = sampleRow();
    todayResult.set(sampleToday(row));

    const calls: string[] = [];
    const echo: SavedNoteEcho = {
      id: 'm1',
      version: 'v2',
      uuid: 'u-1',
      date: '2026-11-30T10:00:00Z',
      body_html: '<div><input type="checkbox" checked>&nbsp;Ship Phase 2b 📅 2026-11-30</div>',
      local_version: 4,
    };

    const unregister = registerEditorTaskBridge({
      async flushIfOpen(acct, uuid) {
        calls.push(`flush:${acct}:${uuid}`);
      },
      applySavedNote(acct, saved) {
        calls.push(`apply:${acct}:${saved.local_version}`);
      },
    });

    mockInvoke.mockImplementation(async (cmd) => {
      calls.push(`invoke:${cmd}`);
      if (cmd === 'toggle_task_item') return echo;
      if (cmd === 'run_today_view') {
        return {
          ...sampleToday(row),
          due_today: [],
          completed_today: [{ ...row, done: true, local_version: 4 }],
        };
      }
      if (cmd === 'today_badge_count') return { total: 0, overdue: 0 };
      return null;
    });

    const ok = await toggleTask(row, true);
    unregister();

    expect(ok).toBe(true);
    expect(calls[0]).toBe('flush:gmail:a@x.com:u-1');
    expect(calls[1]).toBe('invoke:toggle_task_item');
    expect(calls[2]).toBe('apply:gmail:a@x.com:4');
    expect(get(todayResult)?.due_today).toHaveLength(0);
    expect(get(todayResult)?.completed_today).toHaveLength(1);
  });

  it('rolls back optimistic reschedule and sets error bar when backend refuses', async () => {
    const row = sampleRow();
    todayResult.set(sampleToday(row));

    mockInvoke.mockImplementation(async (cmd) => {
      if (cmd === 'reschedule_task_item') throw new Error('This task changed before your edit');
      if (cmd === 'run_today_view') return sampleToday(row);
      if (cmd === 'today_badge_count') return { total: 1, overdue: 0 };
      return null;
    });

    const ok = await rescheduleTask(row, '2026-12-01');
    expect(ok).toBe(false);
    expect(get(todayResult)?.due_today[0].due).toBe('2026-11-30');
    expect(get(error)).toContain('reschedule the task');
  });

  it('refuses to mutate an unwritable task without invoking backend', async () => {
    const locked = sampleRow({ writable: false, unwritable_reason: 'Locked in Apple Notes' });
    const ok = await toggleTask(locked, true);
    expect(ok).toBe(false);
    expect(mockInvoke).not.toHaveBeenCalled();
  });
});
