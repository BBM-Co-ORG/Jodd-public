// @vitest-environment jsdom
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import './__fixtures__/dialogStub';
import { mount, unmount, flushSync, tick } from 'svelte';
import { readable } from 'svelte/store';

const invoke = vi.fn(async (cmd: string) => {
  if (cmd === 'begin_ask') return { session_id: 's1', destination: 'local', scope: 'note' };
  if (cmd === 'related_notes') return [{ account_id: 'local:a', uuid: 'r1', title: 'Related Concept' }];
  return null;
});
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string) => invoke(cmd),
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {}, emit: async () => {} }));
vi.mock('../stores/platform', () => ({
  isAndroid: readable(false),
  isMacos: readable(true),
  supportsIcloud: readable(true),
}));

import RightContextPane from './RightContextPane.svelte';
import { noteContext, EMPTY_NOTE_CONTEXT } from '../stores/noteContext';
import { currentAccount, selectedNote } from '../stores/notes';
import { setRightPaneOpen, setRightPaneTab } from '../stores/rightPane';

let host: HTMLElement;
let comp: ReturnType<typeof mount> | undefined;

async function settle(rounds = 4) {
  for (let i = 0; i < rounds; i++) {
    await tick();
    await new Promise((r) => setTimeout(r, 0));
  }
  flushSync();
}

beforeEach(() => {
  localStorage.clear();
  invoke.mockClear();
  host = document.createElement('div');
  document.body.appendChild(host);
  currentAccount.set('local:a');
  selectedNote.set({
    account_id: 'local:a',
    uuid: 'n1',
    title: 'Design',
    label: 'Notes',
    body_html: '<h1>Intro</h1><h2>Details</h2>',
  } as never);
  const body = document.createElement('div');
  body.innerHTML = '<h1>Intro</h1><h2>Details</h2>';
  noteContext.set({
    ...EMPTY_NOTE_CONTEXT,
    noteKey: 'local:a/n1',
    outgoing: [{ account_id: 'local:a', uuid: 'n2', title: 'Target Note' } as never],
    backlinks: [],
    citations: ['https://example.com'],
    editorBodyEl: body,
    onOpenGraph: vi.fn(),
  });
  setRightPaneTab('context');
  setRightPaneOpen(true);
});

afterEach(() => {
  if (comp) unmount(comp);
  comp = undefined;
  host.remove();
});

describe('RightContextPane', () => {
  it('renders Context tab with Outline, Connections, Sources and switches to Ask tab', async () => {
    comp = mount(RightContextPane, { target: host, props: { mode: 'docked', width: 280 } });
    await settle();

    const text = host.textContent!;
    expect(text).toContain('Outline');
    expect(text).toContain('Intro');
    expect(text).toContain('Details');
    expect(text).toContain('Target Note');
    expect(text).toContain('Related Concept');
    expect(text).toContain('Open graph…');

    const askTab = host.querySelectorAll<HTMLButtonElement>('[role="tab"]')[1];
    askTab.click();
    await settle();
    expect(host.textContent).toContain('This note');
    expect(host.querySelector('[aria-label="Open full Ask Jodd window"]')).not.toBeNull();
  });

  it('closes drawer on Escape', async () => {
    comp = mount(RightContextPane, { target: host, props: { mode: 'drawer', width: 280 } });
    await settle();
    expect(host.querySelector('.right-context-pane.drawer')).not.toBeNull();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    await settle();
    expect(host.querySelector('.right-context-pane')).toBeNull();
  });
});
