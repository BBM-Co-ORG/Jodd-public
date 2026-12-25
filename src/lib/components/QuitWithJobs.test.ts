// @vitest-environment jsdom
//
// Closing or quitting with AI jobs left (spec 2026-12-14 §7.1): the backend
// sends `quit-requested` with how many jobs wait or run; the page asks, and
// answers `answer_quit` with the choice.
import './__fixtures__/dialogStub';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { mount, unmount, flushSync, tick } from 'svelte';

const invoke = vi.fn(async (..._a: unknown[]) => undefined);
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
let handler: ((e: { payload: { running: number } }) => void) | null = null;
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async (name: string, h: typeof handler) => {
    if (name === 'quit-requested') handler = h;
    return () => {};
  }),
}));

import QuitWithJobs from './QuitWithJobs.svelte';

let host: ReturnType<typeof mount> | null = null;
const flush = async () => {
  for (let i = 0; i < 6; i++) await tick();
  flushSync();
};

async function asked(running: number): Promise<HTMLElement> {
  const target = document.createElement('div');
  document.body.appendChild(target);
  host = mount(QuitWithJobs, { target });
  await flush();
  expect(handler, 'listens for quit-requested').not.toBeNull();
  handler!({ payload: { running } });
  await flush();
  return target;
}
const buttons = (t: HTMLElement) => [...t.querySelectorAll('button')].map((b) => b.textContent!.trim());
const press = async (t: HTMLElement, text: string) => {
  [...t.querySelectorAll('button')].find((b) => b.textContent!.trim() === text)!.click();
  await flush();
};

beforeEach(() => {
  if (host) unmount(host);
  host = null;
  handler = null;
  invoke.mockClear();
  document.body.innerHTML = '';
});

describe('QuitWithJobs', () => {
  it('shows nothing until it is asked', async () => {
    const target = document.createElement('div');
    document.body.appendChild(target);
    host = mount(QuitWithJobs, { target });
    await flush();
    expect(target.textContent!.trim()).toBe('');
  });

  it('says how many jobs are left, with plural(), and offers the three answers', async () => {
    const t = await asked(1);
    expect(t.textContent).toContain('1 AI job still running.');
    expect(buttons(t).filter((b) => b !== 'Back' && b !== 'Close')).toEqual(['Finish, then quit', 'Stop and quit', 'Cancel']);
    unmount(host!);
    host = null;
    document.body.innerHTML = '';
    const many = await asked(3);
    expect(many.textContent).toContain('3 AI jobs still running.');
  });

  it.each([
    ['Finish, then quit', 'finish_then_quit'],
    ['Stop and quit', 'stop_and_quit'],
    ['Cancel', 'cancel'],
  ])('%s answers %s and closes', async (label, choice) => {
    const t = await asked(2);
    await press(t, label);
    // Only the answer (the platform store asks `platform_name` on its own).
    const answers = invoke.mock.calls.filter((c) => c[0] === 'answer_quit');
    expect(answers).toEqual([['answer_quit', { choice }]]);
    expect(t.textContent).not.toContain('still running');
  });
});
