// @vitest-environment jsdom
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { invoke } from '@tauri-apps/api/core';
import './__fixtures__/dialogStub';
import TaskPane from './TaskPane.svelte';
import { accounts, selectedSmartFolder } from '../stores/notes';
import { openViewState, type ViewTaskRow } from '../views/viewsStore';
import {
  activeTaskKey,
  todayError,
  todayFilter,
  todayLoading,
  todayResult,
} from '../tasks/todayStore';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
}));

const mockInvoke = vi.mocked(invoke);

function makeTask(overrides: Partial<ViewTaskRow> = {}): ViewTaskRow {
  return {
    account_id: 'gmail:a@x.com',
    uuid: 'n1',
    title: 'Weekly Plan',
    label: 'Notes/Work',
    idx: 0,
    depth: 0,
    text: 'Review PR 📅 2026-11-30',
    done: false,
    due: '2026-11-30',
    local_version: 2,
    writable: true,
    ...overrides,
  };
}

describe('TaskPane.svelte', () => {
  let host: HTMLDivElement;
  let component: Record<string, unknown> | null = null;

  beforeEach(() => {
    mockInvoke.mockReset();
    mockInvoke.mockResolvedValue('macos');
    host = document.createElement('div');
    document.body.appendChild(host);
    accounts.set([
      { id: 'gmail:a@x.com', email: 'a@x.com', added_at: '', backend_kind: 'gmail', status: 'active' },
      { id: 'localfs:/vault', email: '/vault', added_at: '', backend_kind: 'local_fs', status: 'active' },
    ]);
    selectedSmartFolder.set({ account: null, kind: 'today' });
    openViewState.set(null);
    todayFilter.set('today');
    todayLoading.set(false);
    todayError.set(null);
    activeTaskKey.set(null);
  });

  afterEach(() => {
    if (component) {
      unmount(component);
      component = null;
    }
    host.remove();
  });

  it('renders Overdue, Due today, Notes due today, and cross-account badges with single active rail', () => {
    const overdueRow = makeTask({
      account_id: 'localfs:/vault',
      uuid: 'n-over',
      title: 'Vault Note',
      idx: 0,
      text: 'Fix build 📅 2026-11-28',
      due: '2026-11-28',
    });
    const dueRow = makeTask({
      account_id: 'gmail:a@x.com',
      uuid: 'n-today',
      title: 'Work Note',
      idx: 1,
      text: 'Write summary 📅 2026-11-30',
      due: '2026-11-30',
    });
    todayResult.set({
      today: '2026-11-30',
      overdue: [overdueRow],
      due_today: [dueRow],
      notes_due: [
        {
          account_id: 'gmail:a@x.com',
          uuid: 'n-prop',
          title: 'Quarterly Review',
          label: 'Notes/Reviews',
          modified_ms: 1,
          due: '2026-11-30',
        },
      ],
      upcoming: [],
      completed_today: [],
    });

    const onOpenNote = vi.fn();
    const onCopyUnwritable = vi.fn();
    component = mount(TaskPane, {
      target: host,
      props: { onOpenNote, onCopyUnwritable },
    });
    flushSync();

    expect(host.textContent).toContain('Overdue');
    expect(host.textContent).toContain('Due today');
    expect(host.textContent).toContain('Notes due today');
    expect(host.textContent).toContain('Fix build');
    expect(host.textContent).toContain('Write summary');
    expect(host.textContent).toContain('Quarterly Review');

    // Note due row has NO checkbox.
    const noteDueItem = host.querySelector('.note-due-item');
    expect(noteDueItem?.querySelector('[role="checkbox"]')).toBeNull();

    // Clicking a task body opens its source note and activates ONLY that row.
    const bodyBtns = host.querySelectorAll<HTMLButtonElement>('.task-body-btn');
    bodyBtns[0].click();
    flushSync();
    expect(onOpenNote).toHaveBeenCalledWith('localfs:/vault', 'n-over');
    expect(host.querySelectorAll('.task-item.active')).toHaveLength(1);
  });

  it('shows lock + Copy to new note fallback on unwritable rows', () => {
    const locked = makeTask({
      writable: false,
      unwritable_reason: 'This note has Apple Notes elements Jodd cannot edit yet.',
    });
    todayResult.set({
      today: '2026-11-30',
      overdue: [],
      due_today: [locked],
      notes_due: [],
      upcoming: [],
      completed_today: [],
    });

    const onOpenNote = vi.fn();
    const onCopyUnwritable = vi.fn();
    component = mount(TaskPane, {
      target: host,
      props: { onOpenNote, onCopyUnwritable },
    });
    flushSync();

    const lockedBtn = host.querySelector<HTMLButtonElement>('.task-check-btn.locked');
    expect(lockedBtn?.disabled).toBe(true);
    const copyBtn = host.querySelector<HTMLButtonElement>('.task-copy-btn');
    expect(copyBtn?.textContent).toContain('Copy to new note');
    copyBtn?.click();
    expect(onCopyUnwritable).toHaveBeenCalledWith('gmail:a@x.com', 'n1');
  });

  it('renders interactive rows for a saved Show: tasks view with truncation notice', () => {
    selectedSmartFolder.set({ account: 'gmail:a@x.com', kind: 'view', uuid: 'v-1' });
    openViewState.set({
      key: 'gmail:a@x.com|v-1',
      errors: null,
      notices: ['Ignored unknown key'],
      show: 'tasks',
      rowCount: 1,
      truncated: true,
      meta: new Map(),
      tasks: [makeTask({ text: 'Saved view task', due: null })],
    });

    component = mount(TaskPane, {
      target: host,
      props: { onOpenNote: vi.fn(), onCopyUnwritable: vi.fn() },
    });
    flushSync();

    expect(host.textContent).toContain('Saved view task');
    expect(host.textContent).toContain('Ignored unknown key');
    expect(host.textContent).toContain('Showing first 1 tasks.');
  });
});
