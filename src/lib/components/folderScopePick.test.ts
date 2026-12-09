// @vitest-environment jsdom
//
// Ask Jodd and Studio on a folder the person picks (2026-12-09, S23 FE).
// From the phone Folders screen's AI ✦ no folder is open: Ask's "This folder
// and below" was greyed out and Studio was disabled. Both now carry a folder
// picker (FolderScopeSelect, a `list_folders` cache read), and neither ever
// widens an unchosen folder to the whole account.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import './__fixtures__/dialogStub';
import { mount, unmount, flushSync, tick } from 'svelte';
import { get } from 'svelte/store';

vi.mock('../stores/platform', async () => {
  const { writable } = await import('svelte/store');
  return { isAndroid: writable(false), supportsIcloud: writable(false) };
});
vi.mock('../stores/viewport', async () => {
  const { writable } = await import('svelte/store');
  return { androidLayoutMode: writable('phone') };
});
const invoke = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...a: unknown[]) => invoke(...a),
  Channel: class { onmessage: (m: unknown) => void = () => {}; },
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock('../openCreatedNote', () => ({ openCreatedNote: vi.fn(async () => undefined) }));
vi.mock('../unreviewed', () => ({ refreshUnreviewed: vi.fn(async () => {}) }));

import AskJoddModal from './AskJoddModal.svelte';
import StudioModal from './StudioModal.svelte';
import { currentAccount, selectedFolder } from '../stores/notes';
import { hiddenFromAi } from '../stores/aiScope';
import { studioRequest, PLAN_DEBOUNCE_MS, type StudioPlan } from '../studio';

const ACCT = 'gmail:a@b.com';
const FOLDERS = ['Notes', 'Notes/Work', 'Notes/Work/__Daily__', 'Notes/Home'];
const SESSION = { session_id: 'session', destination: 'HTTP https://example.test/v1 · test', scope: 'x' };
const PLAN: StudioPlan = {
  notes: [{ uuid: 'u1', title: 'A source', label: 'Notes/Work', date_ms: 1, chars: 10, is_studio: false }],
  not_shown: 0,
  selected: ['u1'],
  estimate: { calls: 1, bytes: 10, map_reduce: false, refusal: null },
};

async function settle() {
  for (let i = 0; i < 20; i++) {
    await Promise.resolve();
    flushSync();
  }
  await tick();
  flushSync();
}
const calls = (cmd: string) => invoke.mock.calls.filter((c) => c[0] === cmd).map((c) => c[1] as Record<string, unknown>);
function choose(sel: HTMLSelectElement, value: string) {
  sel.value = value;
  sel.dispatchEvent(new Event('change', { bubbles: true }));
  flushSync();
}

let target: HTMLElement;
let host: ReturnType<typeof mount> | null;

beforeEach(() => {
  invoke.mockReset();
  invoke.mockImplementation((cmd: string) => {
    switch (cmd) {
      case 'list_folders': return Promise.resolve(FOLDERS);
      case 'begin_ask': return Promise.resolve(SESSION);
      case 'get_app_llm_provider': return Promise.resolve({ provider: 'http' });
      case 'studio_plan': return Promise.resolve(PLAN);
      case 'studio_related': return Promise.resolve({ notes: [], capped: false });
      default: return Promise.resolve(null);
    }
  });
  vi.spyOn(console, 'warn').mockImplementation(() => {});
  currentAccount.set(ACCT);
  hiddenFromAi.set({});
  studioRequest.set(null);
  target = document.createElement('div');
  document.body.appendChild(target);
  host = null;
});
afterEach(async () => {
  if (host) await unmount(host);
  target.remove();
  studioRequest.set(null);
  vi.restoreAllMocks();
});

describe('Ask Jodd: a folder the person picks', () => {
  async function openAsk(folder: string) {
    selectedFolder.set(folder);
    host = mount(AskJoddModal, { target, props: { open: true } });
    await settle();
  }
  const scopeSelect = () => target.querySelector('select[aria-label="Scope"]') as HTMLSelectElement;
  const folderSelect = () => target.querySelector('select[aria-label="Folder"]') as HTMLSelectElement | null;
  const lastScope = () => calls('begin_ask').at(-1)?.scope;

  it('with no folder open, "A folder and below" is offered and asks which folder', async () => {
    await openAsk('__ALL__');
    expect(lastScope()).toEqual({ kind: 'account', account_id: ACCT });
    const folderOption = scopeSelect().querySelector('option[value="folder"]') as HTMLOptionElement;
    expect(folderOption.disabled).toBe(false);
    expect(folderOption.textContent).toBe('A folder and below');
    const before = calls('begin_ask').length;
    choose(scopeSelect(), 'folder');
    await settle();
    // No folder chosen yet: nothing is opened for it, and never the whole account.
    expect(folderSelect()!.value).toBe('');
    expect(calls('begin_ask').length).toBe(before);
    const labels = [...folderSelect()!.querySelectorAll('option')].map((o) => o.textContent);
    expect(labels).toEqual(['Choose a folder', 'Notes', 'Notes / Work', 'Notes / Work / Daily', 'Notes / Home']);
    choose(folderSelect()!, 'Notes/Home');
    await settle();
    expect(lastScope()).toEqual({ kind: 'folder', account_id: ACCT, label: 'Notes/Home' });
  });

  it('starts at the open folder, and any other can be picked', async () => {
    await openAsk('Notes/Work');
    expect(lastScope()).toEqual({ kind: 'folder', account_id: ACCT, label: 'Notes/Work' });
    expect(folderSelect()!.value).toBe('Notes/Work');
    choose(folderSelect()!, 'Notes/Home');
    await settle();
    expect(lastScope()).toEqual({ kind: 'folder', account_id: ACCT, label: 'Notes/Home' });
    expect(get(selectedFolder)).toBe('Notes/Work'); // the list is not navigated
  });

  it('a folder hidden from AI is listed but cannot be picked', async () => {
    hiddenFromAi.set({ [ACCT]: ['Notes/Home'] });
    await openAsk('Notes/Work');
    const home = folderSelect()!.querySelector('option[value="Notes/Home"]') as HTMLOptionElement;
    expect(home.disabled).toBe(true);
    expect(home.textContent).toBe('Notes / Home (hidden from AI)');
  });

  it('a folder from another account is never sent with this one', async () => {
    await openAsk('Notes/Work');
    currentAccount.set('gmail:other@b.com');
    await settle();
    // selectedFolder is still Notes/Work here, so the reset takes it; what
    // matters is that the scope names the new account, never a mix.
    const scope = lastScope() as { account_id: string };
    expect(scope.account_id).toBe('gmail:other@b.com');
  });
});

describe('Studio: a folder the person picks', () => {
  async function openStudio(label: string) {
    host = mount(StudioModal, { target });
    studioRequest.set({ accountId: ACCT, label });
    await settle();
  }
  const folderSelect = () => target.querySelector('select[aria-label="Notes from"]') as HTMLSelectElement;
  const generateBtn = () =>
    [...target.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Generate') as HTMLButtonElement;

  it('opened with no folder, plans nothing until one is picked', async () => {
    await openStudio('');
    expect(calls('studio_plan')).toHaveLength(0);
    expect(folderSelect().value).toBe('');
    expect(generateBtn().disabled).toBe(true);
    choose(folderSelect(), 'Notes/Work');
    await settle();
    expect(get(studioRequest)).toEqual({ accountId: ACCT, label: 'Notes/Work' });
    expect(calls('studio_plan').at(-1)).toMatchObject({ accountId: ACCT, label: 'Notes/Work' });
    expect(generateBtn().disabled).toBe(false);
  });

  it('another folder keeps the output and Focus already chosen', async () => {
    await openStudio('Notes/Work');
    (target.querySelector('input[value="faq"]') as HTMLInputElement).click();
    const focusBox = target.querySelector('input.studio-focus') as HTMLInputElement;
    focusBox.value = 'pricing';
    focusBox.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    await new Promise((r) => setTimeout(r, PLAN_DEBOUNCE_MS + 20));
    await settle();
    choose(folderSelect(), 'Notes/Home');
    await settle();
    expect(calls('studio_plan').at(-1)).toMatchObject({ label: 'Notes/Home', output: 'faq', focus: 'pricing' });
    expect((target.querySelector('input[value="faq"]') as HTMLInputElement).checked).toBe(true);
    expect((target.querySelector('input.studio-focus') as HTMLInputElement).value).toBe('pricing');
  });
});
