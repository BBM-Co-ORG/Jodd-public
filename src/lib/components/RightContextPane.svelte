<script lang="ts">
  // Collapsible Right Context Pane (spec 2026-11-30 §5):
  //   - docked in-flow on wide Desktop/Tablet (>= 1024px)
  //   - overlay drawer on narrow Desktop / Portrait Tablet
  //   - <Modal phone="page"> on Phone
  // Two tabs: `Context` (Outline + Connections + Sources) and `Ask` (docked Ask).
  import { onDestroy, untrack } from 'svelte';
  import Icon from './Icon.svelte';
  import Modal from './Modal.svelte';
  import ContextPanel from './context/ContextPanel.svelte';
  import AskDockedPanel from './context/AskDockedPanel.svelte';
  import {
    rightPaneOpen,
    rightPaneTab,
    setRightPaneOpen,
    setRightPaneTab,
  } from '../stores/rightPane';
  import { pushOverlay, popOverlay, registerOverlayCloser } from '../stores/phoneNav';

  interface Props {
    mode: 'docked' | 'drawer' | 'phone';
    width?: number;
  }

  const RIGHT_DRAWER_ID = 'right-drawer';

  let { mode, width = 280 }: Props = $props();

  let askPanel: AskDockedPanel | undefined = $state();

  function close(): void {
    setRightPaneOpen(false);
  }

  // Drawer mode owns a history/Back entry (`'right-drawer'`) mutually
  // exclusive with TabletChrome's `'drawer'`.
  let drawerRegistered = false;
  const unregisterCloser = registerOverlayCloser(RIGHT_DRAWER_ID, async () => {
    if ($rightPaneOpen && mode === 'drawer') {
      setRightPaneOpen(false);
    }
    return true;
  });

  $effect(() => {
    const activeDrawer = $rightPaneOpen && mode === 'drawer';
    untrack(() => {
      if (activeDrawer && !drawerRegistered) {
        drawerRegistered = true;
        pushOverlay(RIGHT_DRAWER_ID);
      } else if (!activeDrawer && drawerRegistered) {
        drawerRegistered = false;
        popOverlay(RIGHT_DRAWER_ID);
      }
    });
  });

  onDestroy(() => {
    if (drawerRegistered) {
      drawerRegistered = false;
      popOverlay(RIGHT_DRAWER_ID);
    }
    unregisterCloser();
  });

  function onDrawerKey(e: KeyboardEvent): void {
    if (e.key === 'Escape' && mode === 'drawer' && $rightPaneOpen) {
      e.preventDefault();
      e.stopPropagation();
      close();
    }
  }
</script>

<svelte:window onkeydown={onDrawerKey} />

{#snippet paneBody(isPhone: boolean)}
  <div class="pane-header">
    <div class="tabs" role="tablist" aria-label="Note context">
      <button
        type="button"
        role="tab"
        class="tab-btn"
        class:active={$rightPaneTab === 'context'}
        aria-selected={$rightPaneTab === 'context'}
        onclick={() => setRightPaneTab('context')}
      >Context</button>
      <button
        type="button"
        role="tab"
        class="tab-btn"
        class:active={$rightPaneTab === 'ask'}
        aria-selected={$rightPaneTab === 'ask'}
        onclick={() => setRightPaneTab('ask')}
      >Ask</button>
    </div>
    <div class="header-actions">
      {#if $rightPaneTab === 'ask'}
        <button
          type="button"
          class="icon-btn"
          aria-label="Open full Ask Jodd window"
          title="Open full Ask Jodd window"
          onclick={() => askPanel?.expandToModal()}
        >
          <Icon name="copy-to" size={14} />
        </button>
      {/if}
      {#if !isPhone}
        <button
          type="button"
          class="icon-btn"
          aria-label="Close context pane"
          title="Close context pane"
          onclick={close}
        >
          <Icon name="close" size={14} />
        </button>
      {/if}
    </div>
  </div>
  <div class="pane-scroll">
    {#if $rightPaneTab === 'context'}
      <ContextPanel onpick={mode === 'docked' ? undefined : close} />
    {:else}
      <AskDockedPanel bind:this={askPanel} active={$rightPaneOpen && $rightPaneTab === 'ask'} onexpand={close} />
    {/if}
  </div>
{/snippet}

{#if $rightPaneOpen}
  {#if mode === 'phone'}
    <Modal title="Context & Ask" size="md" phone="page" onclose={close}>
      <div class="phone-pane-wrap">
        {@render paneBody(true)}
      </div>
    </Modal>
  {:else if mode === 'drawer'}
    <div
      class="drawer-scrim"
      role="presentation"
      onclick={close}
    ></div>
    <aside
      class="right-context-pane drawer"
      style:width={`${width}px`}
      aria-label="Note context"
    >
      {@render paneBody(false)}
    </aside>
  {:else}
    <aside
      class="right-context-pane docked"
      style:width={`${width}px`}
      aria-label="Note context"
    >
      {@render paneBody(false)}
    </aside>
  {/if}
{/if}

<style>
  .right-context-pane {
    display: flex;
    flex-direction: column;
    flex-shrink: 0;
    height: 100%;
    min-height: 0;
    background: var(--surface-list);
    border-left: 1px solid var(--border-subtle);
    transition: width var(--dur-move) var(--ease-out);
  }

  .right-context-pane.drawer {
    position: fixed;
    top: 0;
    right: 0;
    bottom: 0;
    z-index: var(--z-drawer);
    box-shadow: var(--shadow-menu);
  }

  .drawer-scrim {
    position: fixed;
    inset: 0;
    z-index: var(--z-drawer);
    background: var(--scrim);
  }

  .phone-pane-wrap {
    display: flex;
    flex-direction: column;
    min-height: 0;
    height: 100%;
  }

  .pane-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
    border-bottom: 1px solid var(--border-subtle);
    flex-shrink: 0;
  }

  .tabs {
    display: inline-flex;
    align-items: center;
    gap: var(--space-0-5);
    padding: var(--space-0-5);
    border-radius: var(--radius-sm);
    background: var(--surface-panel);
    border: 1px solid var(--border-subtle);
  }

  .tab-btn {
    min-height: var(--hit-target-desktop);
    padding: 0 var(--space-2-5, var(--space-2));
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--text-muted);
    font: inherit;
    font-size: var(--size-sm);
    font-weight: var(--weight-semibold);
    cursor: pointer;
    transition: background var(--dur-fast) var(--ease-out), color var(--dur-fast) var(--ease-out);
  }

  .tab-btn.active {
    background: var(--surface-active);
    color: var(--text);
  }

  .header-actions {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }

  .icon-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: var(--hit-target-desktop);
    min-height: var(--hit-target-desktop);
    padding: 0;
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--text-secondary);
    cursor: pointer;
  }

  .icon-btn:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .pane-scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
  }

  :global(:root[data-look='slate']) .tab-btn.active {
    background: var(--text);
    color: var(--text-inverse);
  }

  @media (prefers-reduced-motion: reduce) {
    .right-context-pane {
      transition: none;
    }
  }
</style>
