<script lang="ts">
  // Command Palette (spec 2026-11-30 §3): keyboard-first jump across notes,
  // views, folders, tags, and core actions inside `<Modal size="palette">`.
  import { tick } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import Modal from './Modal.svelte';
  import Icon from './Icon.svelte';
  import {
    commandPaletteOpen,
    askModalOpen,
    extractModalOpen,
    organizeAccount,
    settingsRoute,
  } from '../stores/ui';
  import {
    activeAccounts,
    currentAccount,
    newNoteFn,
    selectedFolder,
    selectedSmartFolder,
    selectedTags,
    tagsByAccount,
    type SmartFolderKind,
  } from '../stores/notes';
  import { viewsByAccount } from '../views/viewsStore';
  import { studioRequest } from '../studio';
  import { isAndroid, isMacos } from '../stores/platform';
  import { androidLayoutMode } from '../stores/viewport';
  import { navigateToPane } from '../stores/phoneNav';
  import {
    selectFolder,
    selectOnlyTags,
    selectSmartFolder,
    selectToday,
    selectView,
  } from '../controllers/viewSelection';
  import { hotkeyLabel } from '../appHotkeys';
  import { recentNotes } from '../palette/recentNotes';
  import {
    buildPaletteGroups,
    parsePaletteQuery,
    type PaletteCommand,
    type PaletteItem,
    type PaletteNoteHit,
  } from '../palette/search';
  import { SMART_FOLDER_NAMES } from '../viewName';
  import { openDailyNote, quickCaptureOpen, templatePickerOpen } from '../daily/workspaceStore';
  import { workspaceModules } from '../stores/workspaceModules';
  import { toggleRightPane } from '../stores/rightPane';

  interface Props {
    onOpenNote: (accountId: string, uuid: string) => void;
    onToggleSidebar: () => void;
  }

  let { onOpenNote, onToggleSidebar }: Props = $props();

  let query = $state('');
  let activeIndex = $state(0);
  let noteHits = $state<PaletteNoteHit[]>([]);
  let foldersByAccount = $state<Record<string, string[]>>({});
  let searching = $state(false);
  let inputEl: HTMLInputElement | undefined = $state();
  let listEl: HTMLDivElement | undefined = $state();

  let searchSeq = 0;
  let debounceTimer: ReturnType<typeof setTimeout> | null = null;

  const isPhone = $derived($isAndroid && $androidLayoutMode === 'phone');

  function close(): void {
    commandPaletteOpen.set(false);
  }

  function currentStudioFolder(): string | null {
    if ($selectedSmartFolder || $selectedTags.size > 0) return null;
    const f = $selectedFolder;
    if (!f || f === '__ALL__' || f === '__TRASH__') return null;
    return f;
  }

  const commands = $derived.by((): PaletteCommand[] => {
    const mac = $isMacos;
    const acct = $currentAccount ?? $activeAccounts[0]?.id ?? null;
    const studioFolder = currentStudioFolder();
    const list: PaletteCommand[] = [];
    if ($workspaceModules.dailyTasks) {
      list.push({
        id: 'open-today',
        label: 'Open Today',
        keywords: 'tasks due overdue schedule agenda checklist',
        icon: 'checkbox',
        run: () => {
          selectToday(null);
          if (isPhone) navigateToPane('list', 'Today');
        },
      });
    }
    list.push({
      id: 'new-note',
      label: 'New note',
      keywords: 'create blank write',
      shortcut: hotkeyLabel('newNote', mac),
      icon: 'note-plus',
      run: () => $newNoteFn(),
    });
    if ($activeAccounts.length > 0) {
      if ($workspaceModules.dailyTasks) {
        list.push({
          id: 'open-daily-note',
          label: 'Open Daily Note',
          keywords: 'journal diary today date log',
          icon: 'pencil',
          run: () => void openDailyNote(),
        });
      }
      list.push(
        {
          id: 'new-from-template',
          label: 'New note from template…',
          keywords: 'template boilerplate meeting snippet',
          icon: 'copy',
          run: () => templatePickerOpen.set(true),
        },
        {
          id: 'quick-capture',
          label: 'Quick Capture',
          keywords: 'inbox jot capture idea thought',
          icon: 'plus',
          run: () => quickCaptureOpen.set(true),
        },
      );
    }
    if ($workspaceModules.aiAgents) {
      list.push(
        {
          id: 'ask-jodd',
          label: 'Ask Jodd…',
          keywords: 'ai chat question search',
          shortcut: hotkeyLabel('ask', mac),
          icon: 'chat',
          run: () => askModalOpen.set(true),
        },
        {
          id: 'make-note-ai',
          label: 'Make a note with AI…',
          keywords: 'extract summarize youtube link url ingest',
          shortcut: hotkeyLabel('makeNote', mac),
          icon: 'sparkle',
          run: () => extractModalOpen.set(true),
        },
      );
      if (acct && studioFolder) {
        list.push({
          id: 'studio',
          label: 'Studio…',
          subtitle: `Generate from ${studioFolder}`,
          keywords: 'research briefing faq timeline study guide',
          icon: 'sparkle',
          run: () => studioRequest.set({ accountId: acct, label: studioFolder }),
        });
      }
      if (acct) {
        list.push({
          id: 'organize',
          label: 'Organize…',
          keywords: 'curate tidy clean folders',
          icon: 'folder-suggest',
          run: () => organizeAccount.set(acct),
        });
      }
    }
    if ($workspaceModules.rightPane) {
      list.push({
        id: 'toggle-context-pane',
        label: 'Toggle context pane',
        keywords: 'outline links backlinks sources ask context',
        shortcut: hotkeyLabel('toggleRightPane', mac),
        icon: 'layers',
        run: () => toggleRightPane(),
      });
    }
    if (!$isAndroid) {
      list.push({
        id: 'toggle-sidebar',
        label: 'Toggle sidebar',
        keywords: 'collapse expand navigation folders',
        shortcut: hotkeyLabel('toggleSidebar', mac),
        icon: 'chevron-left',
        run: () => onToggleSidebar(),
      });
    }
    list.push({
      id: 'settings',
      label: 'Open Settings',
      keywords: 'preferences theme look accounts ai backup',
      icon: 'gear',
      run: () => settingsRoute.set(isPhone ? '' : 'appearance'),
    });
    return list;
  });

  function handleOpenNote(accountId: string, uuid: string): void {
    onOpenNote(accountId, uuid);
  }

  function handleOpenFolder(accountId: string, path: string): void {
    selectFolder(accountId, path);
    if (isPhone) {
      const leaf = path.split('/').pop() || path;
      navigateToPane('list', leaf);
    }
  }

  function handleOpenSmartFolder(accountId: string | null, kind: SmartFolderKind): void {
    selectSmartFolder(accountId, kind);
    if (isPhone) navigateToPane('list', SMART_FOLDER_NAMES[kind]);
  }

  function handleOpenView(accountId: string, uuid: string): void {
    selectView(accountId, uuid);
    if (isPhone) {
      const def = ($viewsByAccount[accountId] ?? []).find((v) => v.uuid === uuid);
      navigateToPane('list', def?.name || 'View');
    }
  }

  function handleOpenTag(accountId: string | null, tag: string): void {
    selectOnlyTags(accountId, [tag], 'OR');
    if (isPhone) navigateToPane('list', `#${tag}`);
  }

  const groups = $derived(
    buildPaletteGroups({
      query,
      activeAccounts: $activeAccounts,
      recentNotes: $recentNotes,
      noteHits,
      viewsByAccount: $workspaceModules.viewsProperties ? $viewsByAccount : {},
      foldersByAccount,
      tagsByAccount: $tagsByAccount,
      commands,
      onOpenNote: handleOpenNote,
      onOpenFolder: handleOpenFolder,
      onOpenSmartFolder: handleOpenSmartFolder,
      onOpenView: handleOpenView,
      onOpenTag: handleOpenTag,
    }),
  );

  const flatItems = $derived(groups.flatMap((g) => g.items));

  const activeItem = $derived<PaletteItem | null>(
    flatItems.length > 0 ? flatItems[Math.min(activeIndex, flatItems.length - 1)] : null,
  );
  const activeOptionId = $derived(activeItem ? `palette-opt-${activeIndex}` : undefined);

  // Clamp activeIndex whenever the visible list shrinks.
  $effect(() => {
    if (flatItems.length === 0) {
      activeIndex = 0;
    } else if (activeIndex >= flatItems.length) {
      activeIndex = 0;
    }
  });

  // Reset state, load cached folders, and focus the search input each time palette opens.
  $effect(() => {
    if (!$commandPaletteOpen) {
      if (debounceTimer) {
        clearTimeout(debounceTimer);
        debounceTimer = null;
      }
      return;
    }
    query = '';
    activeIndex = 0;
    noteHits = [];
    searching = false;
    searchSeq++;
    void loadFolders();
    void tick().then(() => {
      inputEl?.focus();
    });
  });

  async function loadFolders(): Promise<void> {
    const accts = $activeAccounts;
    const entries = await Promise.all(
      accts.map(async (a): Promise<[string, string[]]> => {
        try {
          const list = await invoke<string[]>('list_folders', { accountId: a.id });
          return [a.id, list];
        } catch {
          return [a.id, []];
        }
      }),
    );
    foldersByAccount = Object.fromEntries(entries);
  }

  // Trigger lightweight Rust search_palette on non-empty `all`-mode queries.
  $effect(() => {
    if (!$commandPaletteOpen) return;
    const parsed = parsePaletteQuery(query);
    if (debounceTimer) {
      clearTimeout(debounceTimer);
      debounceTimer = null;
    }
    if (parsed.mode !== 'all' || !parsed.term) {
      searchSeq++;
      noteHits = [];
      searching = false;
      return;
    }
    const seq = ++searchSeq;
    const term = parsed.term;
    searching = true;
    debounceTimer = setTimeout(() => {
      void (async () => {
        try {
          const hits = await invoke<PaletteNoteHit[]>('search_palette', {
            query: term,
            limit: 25,
          });
          if (seq === searchSeq) {
            noteHits = hits;
          }
        } catch {
          if (seq === searchSeq) noteHits = [];
        } finally {
          if (seq === searchSeq) searching = false;
        }
      })();
    }, 60);
  });

  function scrollActiveIntoView(): void {
    void tick().then(() => {
      const el = listEl?.querySelector<HTMLElement>('.palette-row.active');
      el?.scrollIntoView({ block: 'nearest' });
    });
  }

  function runItem(item: PaletteItem): void {
    close();
    item.run();
  }

  function onPaletteKeydown(e: KeyboardEvent): void {
    // Intercept Mod+K (toggle close) and Mod+P (prevent native WebView Print).
    const cmd = e.metaKey || e.ctrlKey;
    if (cmd && !e.altKey && !e.shiftKey) {
      if (e.code === 'KeyK' || e.code === 'KeyP' || (!e.code && (e.key === 'k' || e.key === 'p'))) {
        e.preventDefault();
        e.stopPropagation();
        close();
        return;
      }
    }

    if (e.key === 'ArrowDown') {
      if (flatItems.length === 0) return;
      e.preventDefault();
      activeIndex = (activeIndex + 1) % flatItems.length;
      scrollActiveIntoView();
    } else if (e.key === 'ArrowUp') {
      if (flatItems.length === 0) return;
      e.preventDefault();
      activeIndex = (activeIndex - 1 + flatItems.length) % flatItems.length;
      scrollActiveIntoView();
    } else if (e.key === 'Home') {
      if (flatItems.length === 0) return;
      e.preventDefault();
      activeIndex = 0;
      scrollActiveIntoView();
    } else if (e.key === 'End') {
      if (flatItems.length === 0) return;
      e.preventDefault();
      activeIndex = flatItems.length - 1;
      scrollActiveIntoView();
    } else if (e.key === 'Enter') {
      if (!activeItem) return;
      e.preventDefault();
      runItem(activeItem);
    }
  }

  function flatIndexOf(item: PaletteItem): number {
    return flatItems.indexOf(item);
  }
</script>

{#if $commandPaletteOpen}
  <Modal size="palette" phone="sheet" title="Command palette" onclose={close}>
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="palette" onkeydown={onPaletteKeydown}>
      <div class="palette-search">
        <span class="palette-search-icon" aria-hidden="true"><Icon name="search" size={16} /></span>
        <input
          bind:this={inputEl}
          type="text"
          class="palette-input"
          bind:value={query}
          placeholder="Jump to note, view, folder, or command…"
          aria-label="Jump to note, view, folder, or command"
          role="combobox"
          aria-expanded="true"
          aria-autocomplete="list"
          aria-controls="palette-results"
          aria-activedescendant={activeOptionId}
          autocomplete="off"
          spellcheck="false"
        />
        {#if query}
          <button
            type="button"
            class="palette-clear"
            aria-label="Clear query"
            onclick={() => { query = ''; activeIndex = 0; inputEl?.focus(); }}
          >
            <Icon name="close" size={14} />
          </button>
        {:else if !isPhone}
          <kbd class="palette-esc">Esc</kbd>
        {/if}
      </div>

      <div
        bind:this={listEl}
        id="palette-results"
        class="palette-results"
        role="listbox"
        aria-label="Command palette results"
      >
        {#if groups.length === 0}
          <div class="palette-empty">
            {#if searching}
              <p class="palette-empty-title">Searching…</p>
            {:else}
              <p class="palette-empty-title">No matching notes, views, folders, or commands.</p>
              <p class="palette-empty-hint">Prefix with &gt; commands, / folders, or # tags.</p>
            {/if}
          </div>
        {:else}
          {#each groups as group (group.kind)}
            <div class="palette-group" role="group" aria-labelledby={`palette-group-${group.kind}`}>
              <div id={`palette-group-${group.kind}`} class="palette-group-label">{group.title}</div>
              {#each group.items as item (item.id)}
                {@const idx = flatIndexOf(item)}
                <button
                  type="button"
                  id={`palette-opt-${idx}`}
                  role="option"
                  aria-selected={idx === activeIndex}
                  class="palette-row"
                  class:active={idx === activeIndex}
                  onmouseenter={() => (activeIndex = idx)}
                  onclick={() => runItem(item)}
                >
                  <span class="palette-row-icon" aria-hidden="true">
                    <Icon name={item.icon} size={15} />
                  </span>
                  <span class="palette-row-main">
                    <span class="palette-row-title">{item.label}</span>
                    {#if item.subtitle}
                      <span class="palette-row-sub">{item.subtitle}</span>
                    {/if}
                  </span>
                  {#if item.badge || item.shortcut}
                    <span class="palette-row-meta">
                      {#if item.badge}
                        <span class="palette-badge">{item.badge}</span>
                      {/if}
                      {#if item.shortcut}
                        <kbd class="palette-kbd">{item.shortcut}</kbd>
                      {/if}
                    </span>
                  {/if}
                </button>
              {/each}
            </div>
          {/each}
        {/if}
      </div>

      {#if !isPhone}
        <div class="palette-footer" aria-hidden="true">
          <span><kbd class="palette-kbd">&gt;</kbd> commands</span>
          <span><kbd class="palette-kbd">/</kbd> folders</span>
          <span><kbd class="palette-kbd">#</kbd> tags</span>
        </div>
      {/if}
    </div>
  </Modal>
{/if}

<style>
  .palette {
    display: flex;
    flex-direction: column;
    min-height: 0;
    flex: 1 1 auto;
    background: var(--surface-panel);
    color: var(--text);
  }

  .palette-search {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-3) var(--space-4);
    border-bottom: 1px solid var(--border-subtle);
    flex: none;
  }

  .palette-search-icon {
    display: inline-flex;
    color: var(--text-muted);
    flex: none;
  }

  .palette-input {
    flex: 1 1 auto;
    min-width: 0;
    border: 0;
    padding: var(--space-1) 0;
    background: var(--surface-panel);
    color: var(--text);
    font-family: inherit;
    font-size: var(--size-md);
    line-height: var(--leading);
    outline: none;
  }

  .palette-input::placeholder {
    color: var(--text-muted);
  }

  .palette-clear {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: var(--hit-target-desktop);
    min-height: var(--hit-target-desktop);
    padding: var(--space-1);
    border: 0;
    border-radius: var(--radius);
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
  }

  .palette-clear:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .palette-esc,
  .palette-kbd {
    font-family: var(--font-mono);
    font-size: var(--size-xs);
    line-height: var(--leading-tight);
    padding: var(--space-0-5) var(--space-1-5);
    border-radius: var(--radius-sm);
    border: 1px solid var(--border);
    background: var(--surface-badge);
    color: var(--text-muted);
    white-space: nowrap;
  }

  .palette-results {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    padding: var(--space-2) 0;
  }

  .palette-group {
    padding: var(--space-1) 0;
  }

  .palette-group + .palette-group {
    border-top: 1px solid var(--border-subtle);
    margin-top: var(--space-1);
    padding-top: var(--space-2);
  }

  .palette-group-label {
    padding: var(--space-1) var(--space-4);
    font-size: var(--size-xs);
    font-weight: var(--weight-bold);
    line-height: var(--leading-tight);
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  .palette-row {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    padding: var(--space-2) var(--space-4);
    border: 0;
    background: transparent;
    color: var(--text);
    text-align: left;
    font-family: inherit;
    font-size: var(--size);
    line-height: var(--leading);
    cursor: pointer;
    transition: background-color var(--dur-instant) var(--ease-out);
  }

  .palette-row:hover {
    background: var(--surface-hover);
  }

  .palette-row.active {
    background: var(--surface-active);
  }

  .palette-row.active::before {
    content: '';
    position: absolute;
    left: var(--space-1);
    top: var(--space-1-5);
    bottom: var(--space-1-5);
    width: 3px;
    border-radius: var(--radius-sm);
    background: var(--accent-mark);
  }

  .palette-row-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    color: var(--text-muted);
    flex: none;
  }

  .palette-row-main {
    display: flex;
    flex-direction: column;
    flex: 1 1 auto;
    min-width: 0;
  }

  .palette-row-title {
    font-size: var(--size);
    font-weight: var(--weight-regular);
    line-height: var(--leading);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .palette-row-sub {
    font-size: var(--size-sm);
    line-height: var(--leading);
    color: var(--text-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .palette-row-meta {
    display: flex;
    align-items: center;
    gap: var(--space-1-5);
    flex: none;
  }

  .palette-badge {
    font-size: var(--size-xs);
    line-height: var(--leading);
    padding: var(--space-0-5) var(--space-1-5);
    border-radius: var(--radius-sm);
    background: var(--surface-badge);
    border: 1px solid var(--border-subtle);
    color: var(--text-muted);
    max-width: 120px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .palette-empty {
    padding: var(--space-6) var(--space-4);
    text-align: center;
  }

  .palette-empty-title {
    margin: 0 0 var(--space-1);
    font-size: var(--size);
    line-height: var(--leading);
    color: var(--text-secondary);
  }

  .palette-empty-hint {
    margin: 0;
    font-size: var(--size-sm);
    line-height: var(--leading);
    color: var(--text-muted);
  }

  .palette-footer {
    display: flex;
    align-items: center;
    gap: var(--space-4);
    padding: var(--space-2) var(--space-4);
    border-top: 1px solid var(--border-subtle);
    font-size: var(--size-xs);
    line-height: var(--leading);
    color: var(--text-muted);
    flex: none;
  }

  /* Slate Ink Look parity: selection by inversion (DESIGN.md). */
  :global(:root[data-look='slate']) .palette-row.active {
    background: var(--text);
    color: var(--text-inverse);
    transition: none;
  }
  :global(:root[data-look='slate']) .palette-row.active::before {
    display: none;
  }
  :global(:root[data-look='slate']) .palette-row.active .palette-row-icon,
  :global(:root[data-look='slate']) .palette-row.active .palette-row-sub {
    color: var(--text-inverse);
  }
  :global(:root[data-look='slate']) .palette-row.active .palette-badge,
  :global(:root[data-look='slate']) .palette-row.active .palette-kbd {
    background: var(--text);
    border-color: var(--text-inverse);
    color: var(--text-inverse);
  }
</style>
