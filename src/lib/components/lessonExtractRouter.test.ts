// @vitest-environment jsdom
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { mount, unmount, flushSync, tick } from 'svelte';
import { get } from 'svelte/store';
import LessonExtractModal from './LessonExtractModal.svelte';
import { currentAccount, accounts, capabilitiesByAccount, searchQuery } from '../stores/notes';

const invokeMock = vi.fn();

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
  Channel: class {
    onmessage: ((msg: unknown) => void) | null = null;
  },
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn().mockResolvedValue(() => {}),
}));

describe('LessonExtractModal — #0b Extract input router & gating', () => {
  let host: HTMLDivElement;
  let app: Record<string, unknown> | undefined;

  beforeEach(() => {
    vi.useFakeTimers();
    if (!HTMLDialogElement.prototype.showModal) {
      HTMLDialogElement.prototype.showModal = function () {
        this.setAttribute('open', '');
      };
    }
    if (!HTMLDialogElement.prototype.close) {
      HTMLDialogElement.prototype.close = function () {
        this.removeAttribute('open');
      };
    }
    invokeMock.mockReset();
    accounts.set([{ id: 'localfs:vault', email: 'vault', backend: 'local_fs' } as never]);
    currentAccount.set('localfs:vault');
    capabilitiesByAccount.set({
      'localfs:vault': {
        writes: {
          notes: true,
          folders: true,
          tags: true,
          pins: true,
          attachments: true,
          move: true,
          trash: true,
          archive: true,
        },
        sync: { background: false, delta: false },
      } as never,
    });
    searchQuery.set('');
    host = document.createElement('div');
    document.body.appendChild(host);
  });

  afterEach(() => {
    if (app) {
      unmount(app);
      app = undefined;
    }
    host.remove();
    vi.useRealTimers();
  });

  function setupInvoke(policy: 'auto' | 'ask' | 'off', classifyResult: unknown) {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === 'get_llm_settings') return { secondary_llm_calls: policy };
      if (cmd === 'classify_source_input') return classifyResult;
      if (cmd === 'analyze_ingest_sources') return { mostly_urls: false, sources: [] };
      if (cmd === 'get_link_settings') return { auto_follow: false };
      if (cmd === 'get_stt_config') return { configured: false };
      if (cmd === 'list_cached_notes') return [];
      return null;
    });
  }

  it('auto-link checkbox reflects Ask (unchecked), Auto (checked), and Off (hidden)', async () => {
    setupInvoke('ask', { kind: { kind: 'prose' }, evidence: '', actions: [] });
    app = mount(LessonExtractModal, { target: host, props: { open: true, onClose: () => {} } });
    await vi.runAllTimersAsync();
    await tick();
    flushSync();

    let cb = host.querySelector('.link-after-extract input[type="checkbox"]') as HTMLInputElement | null;
    expect(cb).not.toBeNull();
    expect(cb!.checked).toBe(false);

    unmount(app);
    setupInvoke('auto', { kind: { kind: 'prose' }, evidence: '', actions: [] });
    app = mount(LessonExtractModal, { target: host, props: { open: true, onClose: () => {} } });
    await vi.runAllTimersAsync();
    await tick();
    flushSync();

    cb = host.querySelector('.link-after-extract input[type="checkbox"]') as HTMLInputElement | null;
    expect(cb).not.toBeNull();
    expect(cb!.checked).toBe(true);

    unmount(app);
    setupInvoke('off', { kind: { kind: 'prose' }, evidence: '', actions: [] });
    app = mount(LessonExtractModal, { target: host, props: { open: true, onClose: () => {} } });
    await vi.runAllTimersAsync();
    await tick();
    flushSync();

    cb = host.querySelector('.link-after-extract input[type="checkbox"]') as HTMLInputElement | null;
    expect(cb).toBeNull();
  });

  it('does not render router strip for Prose or Empty, and renders chips for Question', async () => {
    setupInvoke('ask', {
      kind: { kind: 'question' },
      evidence: 'Looks like a question, not source material',
      actions: [
        { id: 'search_notes', available: true, unavailable_reason: null },
        { id: 'save_as_plain_note', available: true, unavailable_reason: null },
      ],
    });
    app = mount(LessonExtractModal, { target: host, props: { open: true } });
    await vi.runAllTimersAsync();
    await tick();
    flushSync();

    expect(host.querySelector('[data-testid="input-router-strip"]')).toBeNull();

    const textarea = host.querySelector('textarea') as HTMLTextAreaElement;
    textarea.value = 'How does sync work?';
    textarea.dispatchEvent(new Event('input', { bubbles: true }));
    await vi.advanceTimersByTimeAsync(350);
    await tick();
    flushSync();

    const strip = host.querySelector('[data-testid="input-router-strip"]');
    expect(strip).not.toBeNull();
    expect(strip!.textContent).toContain('Looks like a question');
    const searchBtn = Array.from(strip!.querySelectorAll('button')).find((b) =>
      b.textContent?.includes('Search your notes'),
    );
    expect(searchBtn).toBeTruthy();
    searchBtn!.click();
    await tick();
    flushSync();
    expect(get(searchQuery)).toBe('How does sync work?');
    expect(host.querySelector('[data-testid="input-router-strip"]')).toBeNull();
  });
});
