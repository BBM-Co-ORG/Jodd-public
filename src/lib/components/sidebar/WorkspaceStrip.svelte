<script lang="ts">
  // Top workspace strip shared by desktop/tablet Sidebar and phone Folders
  // pane (spec 2026-11-30 §2.2 & §7 just-in-time Sidebar refactor):
  //   - Today (virtual cross-account view, shares single Lamp Mark rail)
  //   - Daily Note (one-shot action button; never carries `.active`)
  import Icon from '../Icon.svelte';
  import { activeAccounts, selectedSmartFolder } from '../../stores/notes';
  import { selectToday } from '../../controllers/viewSelection';
  import { navigateToPane } from '../../stores/phoneNav';
  import { todayBadge } from '../../tasks/todayStore';
  import { openDailyNote } from '../../daily/workspaceStore';
  import { workspaceModules } from '../../stores/workspaceModules';

  interface Props {
    touch?: boolean;
    onpick?: () => void;
  }

  let { touch = false, onpick }: Props = $props();

  const todayOpen = $derived($selectedSmartFolder?.kind === 'today');

  function handleToday(): void {
    selectToday(null);
    if (touch) navigateToPane('list', 'Today');
    onpick?.();
  }

  function handleDailyNote(): void {
    void openDailyNote();
    onpick?.();
  }
</script>

{#if $workspaceModules.dailyTasks && $activeAccounts.length > 0}
  {#if touch}
    <section class="phone-workspace-strip" aria-label="Workspace">
      <button
        type="button"
        class="phone-strip-row"
        class:active={todayOpen}
        aria-current={todayOpen ? 'true' : undefined}
        data-view="today"
        onclick={handleToday}
      >
        <span class="strip-icon"><Icon name="checkbox" size={20} /></span>
        <span class="strip-text">
          <span class="strip-name">Today</span>
          <span class="strip-hint">Due tasks and notes</span>
        </span>
        {#if $todayBadge.total > 0}
          <span class="strip-count" class:overdue={$todayBadge.overdue > 0}>{$todayBadge.total}</span>
        {/if}
      </button>
      <button
        type="button"
        class="phone-strip-row"
        data-action="daily-note"
        onclick={handleDailyNote}
      >
        <span class="strip-icon"><Icon name="pencil" size={20} /></span>
        <span class="strip-text">
          <span class="strip-name">Daily Note</span>
          <span class="strip-hint">Open or create today’s note</span>
        </span>
      </button>
    </section>
  {:else}
    <div class="workspace-strip">
      <div
        class="strip-item folder-item"
        class:active={todayOpen}
        aria-current={todayOpen ? 'true' : undefined}
        role="button"
        tabindex="-1"
        data-view="today"
        title="Overdue and due today across your accounts"
        onclick={handleToday}
        onkeydown={(e) => {
          if (e.key === 'Enter' || e.key === ' ') {
            e.preventDefault();
            handleToday();
          }
        }}
      >
        <span class="strip-spacer" aria-hidden="true"></span>
        <span class="strip-icon"><Icon name="checkbox" /></span>
        <span class="strip-name">Today</span>
        {#if $todayBadge.total > 0}
          <span class="strip-count" class:overdue={$todayBadge.overdue > 0}>{$todayBadge.total}</span>
        {/if}
      </div>
      <div
        class="strip-item folder-item"
        role="button"
        tabindex="-1"
        data-action="daily-note"
        title="Open or create today’s daily note"
        onclick={handleDailyNote}
        onkeydown={(e) => {
          if (e.key === 'Enter' || e.key === ' ') {
            e.preventDefault();
            handleDailyNote();
          }
        }}
      >
        <span class="strip-spacer" aria-hidden="true"></span>
        <span class="strip-icon"><Icon name="pencil" /></span>
        <span class="strip-name">Daily Note</span>
      </div>
    </div>
  {/if}
{/if}

<style>
  .workspace-strip {
    display: flex;
    flex-direction: column;
    margin-bottom: var(--space-1);
  }

  .strip-item {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--space-1-5);
    width: calc(100% - var(--space-2));
    margin: 0 var(--space-1);
    padding: var(--space-2);
    border: none;
    border-radius: var(--radius);
    background: none;
    color: var(--text);
    text-align: left;
    cursor: pointer;
    transition: background var(--dur-fast) var(--ease-out);
  }

  .strip-item:hover {
    background: var(--surface-hover);
  }

  .strip-item.active {
    background: var(--surface-active);
  }

  /* Lamp Marks Here: single 3px inset rail on Today when active. */
  .strip-item.active::before {
    content: '';
    position: absolute;
    left: var(--space-0-5);
    top: var(--space-2);
    bottom: var(--space-2);
    width: 3px;
    border-radius: var(--radius-sm);
    background: var(--accent-mark);
  }

  .strip-spacer {
    width: 18px;
    height: 18px;
    flex-shrink: 0;
  }

  .strip-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: 0 0 auto;
    color: var(--text-secondary);
  }

  .strip-name {
    flex: 1;
    min-width: 0;
    font-size: var(--size);
    line-height: var(--leading);
    color: var(--text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .strip-count {
    flex-shrink: 0;
    font-size: var(--size-xs);
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
    color: var(--text-muted);
    background: var(--surface-badge);
    padding: var(--space-0-5) var(--space-1-5);
    border-radius: var(--radius-sm);
  }

  .strip-count.overdue {
    color: var(--danger);
  }

  /* Phone touch strip */
  .phone-workspace-strip {
    display: flex;
    flex-direction: column;
  }

  .phone-strip-row {
    position: relative;
    display: flex;
    align-items: center;
    box-sizing: border-box;
    width: 100%;
    min-height: var(--touch-target);
    padding: var(--space-1-5) var(--space-4) var(--space-1-5) calc(var(--touch-target) + var(--space-2));
    gap: var(--space-2);
    background: none;
    border: none;
    font: inherit;
    color: var(--text);
    text-align: left;
    cursor: pointer;
  }

  .phone-strip-row:hover {
    background: var(--surface-hover);
  }

  .phone-strip-row.active {
    background: var(--surface-active);
  }

  .phone-strip-row.active::before {
    content: '';
    position: absolute;
    left: var(--space-0-5);
    top: var(--space-3);
    bottom: var(--space-3);
    width: 3px;
    border-radius: var(--radius-sm);
    background: var(--accent-mark);
  }

  .strip-text {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
  }

  .strip-hint {
    font-size: var(--size-xs);
    line-height: var(--leading);
    color: var(--text-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  /* Slate Ink Look: inversion on active Today row, no fade. */
  :global(:root[data-look='slate']) .strip-item {
    transition: none;
  }

  :global(:root[data-look='slate']) .strip-item.active,
  :global(:root[data-look='slate']) .phone-strip-row.active {
    background: var(--text);
  }

  :global(:root[data-look='slate']) .strip-item.active::before,
  :global(:root[data-look='slate']) .phone-strip-row.active::before {
    display: none;
  }

  :global(:root[data-look='slate']) .strip-item.active .strip-name,
  :global(:root[data-look='slate']) .strip-item.active .strip-icon,
  :global(:root[data-look='slate']) .phone-strip-row.active .strip-name,
  :global(:root[data-look='slate']) .phone-strip-row.active .strip-icon,
  :global(:root[data-look='slate']) .phone-strip-row.active .strip-hint {
    color: var(--text-inverse);
  }

  :global(:root[data-look='slate']) .strip-item.active .strip-count,
  :global(:root[data-look='slate']) .phone-strip-row.active .strip-count {
    background: var(--text);
    color: var(--text-inverse);
    border: 1px solid var(--text-inverse);
  }
</style>
