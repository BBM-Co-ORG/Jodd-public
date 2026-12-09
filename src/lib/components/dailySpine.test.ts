// @vitest-environment jsdom
//
// P5 surfaces (spec 2026-11-30 §6): the Quick Capture box, the template
// picker, the Settings › Workspace page and the shared WorkspaceStrip.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import './__fixtures__/dialogStub';
import { mount, unmount, flushSync, tick } from 'svelte';
import { readable } from 'svelte/store';

const invoke = vi.fn(async (_cmd: string, _args?: unknown): Promise<unknown> => null);
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, args?: unknown) => invoke(cmd, args),
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {}, emit: async () => {} }));
vi.mock('../stores/platform', () => ({
  isAndroid: readable(false),
  isMacos: readable(true),
  supportsIcloud: readable(true),
}));

import QuickCaptureModal from './QuickCaptureModal.svelte';
import TemplatePickerModal from './TemplatePickerModal.svelte';
import WorkspacePage from './settings/WorkspacePage.svelte';
import WorkspaceStrip from './sidebar/WorkspaceStrip.svelte';
import { accounts, capabilitiesByAccount, currentAccount, selectedFolder, selectedSmartFolder } from '../stores/notes';
import {
  DEFAULT_WORKSPACE_SETTINGS,
  quickCaptureOpen,
  templatePickerOpen,
  templates,
  workspaceSettings,
} from '../daily/workspaceStore';

const LOCAL = 'localfs:/tmp/jodd';
const MS = 'microsoft:me@x.com';

const CAPS_ALL = { writes: { notes: true, folders: true } };
const CAPS_NO_FOLDERS = { writes: { notes: true, folders: false } };

const TEMPLATE = { account_id: LOCAL, uuid: 't1', title: 'Meeting', label: 'Notes/__Templates__', preview: 'Agenda' };

let host: HTMLElement;
let comp: ReturnType<typeof mount> | undefined;

async function settle(rounds = 6) {
  for (let i = 0; i < rounds; i++) {
    await tick();
    await new Promise((r) => setTimeout(r, 0));
  }
  flushSync();
}
const calls = (cmd: string) => invoke.mock.calls.filter((c) => c[0] === cmd);
const q = <T extends Element = HTMLElement>(sel: string) => document.body.querySelector<T>(sel);
const buttonByText = (label: string) =>
  Array.from(document.body.querySelectorAll('button')).find((b) => b.textContent!.trim() === label) as
    | HTMLButtonElement
    | undefined;

function backend(over: Record<string, (args?: unknown) => unknown> = {}) {
  invoke.mockImplementation(async (cmd: string, args?: unknown) => {
    if (over[cmd]) return over[cmd](args);
    if (cmd === 'list_templates') return [TEMPLATE];
    if (cmd === 'get_workspace_settings') return { ...DEFAULT_WORKSPACE_SETTINGS };
    if (cmd === 'save_workspace_settings') return (args as { settings: unknown }).settings;
    return null;
  });
}

function setAccounts(ids: string[], caps: Record<string, unknown>) {
  accounts.set(ids.map((id) => ({ id, email: id, added_at: '' })) as never);
  capabilitiesByAccount.set(caps as never);
  currentAccount.set(ids[0] ?? null);
}

beforeEach(() => {
  invoke.mockReset();
  backend();
  host = document.createElement('div');
  document.body.appendChild(host);
  setAccounts([LOCAL], { [LOCAL]: CAPS_ALL });
  selectedFolder.set('Notes/Projects');
  selectedSmartFolder.set(null);
  templates.set([TEMPLATE]);
  workspaceSettings.set({ ...DEFAULT_WORKSPACE_SETTINGS });
  quickCaptureOpen.set(false);
  templatePickerOpen.set(false);
});

afterEach(() => {
  if (comp) unmount(comp);
  comp = undefined;
  host.remove();
  document.body.innerHTML = '';
});

describe('QuickCaptureModal', () => {
  it('stays closed until asked, then saves to Inbox with Cmd+Enter', async () => {
    comp = mount(QuickCaptureModal, { target: host });
    await settle();
    expect(q('textarea')).toBeNull();

    quickCaptureOpen.set(true);
    await settle();
    expect(q('[data-destination]')!.textContent).toContain('Notes/Inbox');
    const ta = q<HTMLTextAreaElement>('textarea')!;
    ta.value = 'buy milk';
    ta.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    backend({ quick_capture_note: () => ({ account_id: LOCAL, uuid: 'c1', title: 'buy milk', label: 'Notes/Inbox' }) });
    ta.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', metaKey: true, bubbles: true }));
    await settle();
    expect(calls('quick_capture_note')[0][1]).toEqual({ accountId: LOCAL, text: 'buy milk', title: null });
    expect(q('textarea')).toBeNull();
  });

  it('names Notes as the destination on an account without folders', async () => {
    setAccounts([MS], { [MS]: CAPS_NO_FOLDERS });
    comp = mount(QuickCaptureModal, { target: host });
    quickCaptureOpen.set(true);
    await settle();
    expect(q('[data-destination]')!.textContent).toContain('Saves to Notes ');
  });

  it('keeps the box open and shows the error when saving fails', async () => {
    comp = mount(QuickCaptureModal, { target: host });
    quickCaptureOpen.set(true);
    await settle();
    const ta = q<HTMLTextAreaElement>('textarea')!;
    ta.value = 'x';
    ta.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    backend({ quick_capture_note: () => { throw new Error('Disk full'); } });
    ta.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, bubbles: true }));
    await settle();
    expect(q('[role="alert"]')!.textContent).toContain('Disk full');
    expect(q('textarea')).not.toBeNull();
  });
});

describe('TemplatePickerModal', () => {
  it('applies a template into the folder being viewed', async () => {
    comp = mount(TemplatePickerModal, { target: host });
    templatePickerOpen.set(true);
    await settle();
    expect(q('[data-target-folder]')!.textContent).toContain('Notes/Projects');
    backend({ create_note_from_template: () => ({ account_id: LOCAL, uuid: 'n9', title: 'Meeting', label: 'Notes/Projects' }) });
    q<HTMLButtonElement>('[data-template="t1"]')!.click();
    await settle();
    expect(calls('create_note_from_template')[0][1]).toMatchObject({
      accountId: LOCAL,
      folder: 'Notes/Projects',
      templateAccountId: LOCAL,
      templateUuid: 't1',
    });
    expect(q('[data-template="t1"]')).toBeNull();
  });

  it('never targets __Templates__: a note made there would become a template', async () => {
    selectedFolder.set('Notes/__Templates__');
    comp = mount(TemplatePickerModal, { target: host });
    templatePickerOpen.set(true);
    await settle();
    expect(q('[data-target-folder]')!.textContent).toBe('Creates the note in Notes');
  });

  it('on Microsoft, applying works but creating a template is refused honestly', async () => {
    setAccounts([MS], { [MS]: CAPS_NO_FOLDERS });
    comp = mount(TemplatePickerModal, { target: host });
    templatePickerOpen.set(true);
    await settle();
    expect(q<HTMLButtonElement>('[data-new-template]')!.disabled).toBe(true);
    expect(q('[data-templates-need-folders]')!.textContent).toBe(
      'Templates need an account that can create folders.',
    );
    expect(q<HTMLButtonElement>('[data-template="t1"]')!.disabled).toBe(false);
  });
});

describe('WorkspacePage', () => {
  it('shows only live P5 settings and saves the folder through forms()', async () => {
    comp = mount(WorkspacePage, { target: host, props: {} });
    await settle();
    const text = host.textContent!;
    expect(text).toContain('Daily Note');
    expect(text).toContain('Templates');
    expect(text).toContain('Global Quick Capture');
    expect(q('[data-template-count]')!.textContent!.trim()).toBe('1 template');

    const folder = q<HTMLInputElement>('input[placeholder="Notes/Daily"]')!;
    folder.value = 'Notes/Journal';
    folder.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    const forms = (comp as unknown as { forms(): { isDirty(): boolean; save(): Promise<void> }[] }).forms();
    expect(forms[0].isDirty()).toBe(true);
    await forms[0].save();
    const sent = calls('save_workspace_settings').at(-1)![1] as { settings: { daily_folder: string } };
    expect(sent.settings.daily_folder).toBe('Notes/Journal');
  });

  it('shows the shortcut conflict inline when enabling capture fails', async () => {
    backend({
      save_workspace_settings: () => {
        throw 'Could not register shortcut "CommandOrControl+Shift+Space" — another app or the OS may already use it.';
      },
    });
    comp = mount(WorkspacePage, { target: host, props: {} });
    await settle();
    const box = q<HTMLInputElement>('input[type="checkbox"]')!;
    box.checked = true;
    box.dispatchEvent(new Event('change', { bubbles: true }));
    await settle();
    expect(q('[data-capture-error]')!.textContent).toContain('Could not register shortcut');
  });
});

describe('WorkspaceStrip', () => {
  it('desktop: Today and Daily Note rows, Daily Note never active', async () => {
    backend({
      open_or_create_daily_note: () => ({
        note: { account_id: LOCAL, uuid: 'd1', title: '2026-11-30', label: 'Notes/Daily' },
        created: true,
      }),
    });
    const onpick = vi.fn();
    comp = mount(WorkspaceStrip, { target: host, props: { onpick } });
    await settle();
    expect(q('.workspace-strip')).not.toBeNull();
    expect(q('.folder-group')).toBeNull();
    const daily = q<HTMLElement>('[data-action="daily-note"]')!;
    daily.click();
    await settle();
    expect(calls('open_or_create_daily_note')).toHaveLength(1);
    expect(daily.classList.contains('active')).toBe(false);
    expect(onpick).toHaveBeenCalled();
  });

  it('phone: touch rows that never collide with the Views fold selectors', async () => {
    comp = mount(WorkspaceStrip, { target: host, props: { touch: true } });
    await settle();
    expect(host.querySelectorAll('.phone-strip-row')).toHaveLength(2);
    expect(host.querySelector('[data-smart-folder]')).toBeNull();
    expect(host.querySelector('.phone-view-row')).toBeNull();
  });
});
