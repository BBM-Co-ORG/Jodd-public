// @vitest-environment jsdom
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { mount, unmount, flushSync, tick } from 'svelte';

const invoke = vi.fn(async (cmd: string, args?: unknown): Promise<unknown> => {
  if (cmd === 'get_embedding_status') {
    return {
      enabled: false,
      endpoint: 'http://127.0.0.1:11434/v1/embeddings',
      model: 'bge-m3',
      indexed_notes: 3,
      total_notes: 10,
    };
  }
  if (cmd === 'save_embedding_settings') {
    const cfg = (args as { config: { enabled: boolean; endpoint: string; model: string } }).config;
    return { ...cfg, indexed_notes: 3, total_notes: 10 };
  }
  if (cmd === 'index_note_embeddings_now') {
    return {
      enabled: true,
      endpoint: 'http://127.0.0.1:11434/v1/embeddings',
      model: 'bge-m3',
      indexed_notes: 10,
      total_notes: 10,
    };
  }
  return null;
});

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, args?: unknown) => invoke(cmd, args),
}));

import LocalEmbeddingsSettings from './LocalEmbeddingsSettings.svelte';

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
  invoke.mockClear();
  host = document.createElement('div');
  document.body.appendChild(host);
});

afterEach(() => {
  if (comp) unmount(comp);
  comp = undefined;
  host.remove();
});

describe('LocalEmbeddingsSettings', () => {
  it('loads status, toggles opt-in, and indexes notes on demand', async () => {
    comp = mount(LocalEmbeddingsSettings, { target: host });
    await settle();
    expect(host.querySelector('[data-embed-status]')!.textContent).toBe('3 / 10 notes indexed');

    const toggle = host.querySelector<HTMLInputElement>('[data-embed-toggle]')!;
    toggle.checked = true;
    toggle.dispatchEvent(new Event('change', { bubbles: true }));
    await settle();

    const btn = Array.from(host.querySelectorAll('button')).find((b) => b.textContent!.trim() === 'Index now')!;
    expect(btn.disabled).toBe(false);
    btn.click();
    await settle();
    expect(host.querySelector('[data-embed-status]')!.textContent).toBe('10 / 10 notes indexed');
  });
});
