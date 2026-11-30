<script lang="ts">
  // Interactive Task Pane & Cross-Account Today View (spec 2026-11-30 §4).
  // Renders either:
  //   1. Cross-account (or single-account) Today composite (`kind === 'today'`),
  //   2. Any saved `Show: tasks` view (`kind === 'view' && openViewState.show === 'tasks'`).
  import Icon from './Icon.svelte';
  import Popover from './Popover.svelte';
  import {
    activeAccounts,
    selectedSmartFolder,
  } from '../stores/notes';
  import { accountNameWithBackend, accountShortName } from '../stores/listView';
  import { isAndroid } from '../stores/platform';
  import { androidLayoutMode } from '../stores/viewport';
  import { calendarPref, resolveCalendar } from '../format/dates';
  import { displayTitle } from '../textDisplay';
  import { stripWorkflowMarkers } from './sidebar/folderTree';
  import { selectToday } from '../controllers/viewSelection';
  import {
    dueState,
    dueText,
    openViewState,
    runSelectedView,
    stateFor,
    viewNameOf,
    viewsByAccount,
    type ViewTaskRow,
  } from '../views/viewsStore';
  import {
    activeTaskKey,
    refreshToday,
    rescheduleTask,
    taskRowKey,
    todayError,
    todayFilter,
    todayLoading,
    todayResult,
    toggleTask,
    type TodayFilter,
    type TodayNoteRow,
  } from '../tasks/todayStore';
  import { localTodayIso, reschedulePresets } from '../tasks/reschedule';

  interface Props {
    width?: number;
    frozen?: boolean;
    onOpenNote: (accountId: string, uuid: string) => void;
    onCopyUnwritable: (accountId: string, uuid: string) => void;
  }

  let {
    width = 240,
    frozen = false,
    onOpenNote,
    onCopyUnwritable,
  }: Props = $props();

  const isPhone = $derived($isAndroid && $androidLayoutMode === 'phone');
  const isToday = $derived($selectedSmartFolder?.kind === 'today');
  const todayAccount = $derived(
    $selectedSmartFolder?.kind === 'today' ? $selectedSmartFolder.account : null,
  );
  const viewState = $derived(stateFor($openViewState, $selectedSmartFolder));
  const title = $derived(
    isToday
      ? 'Today'
      : (viewNameOf($viewsByAccount, $selectedSmartFolder) ?? 'Tasks'),
  );
  const showAccountBadge = $derived(
    isToday && todayAccount === null && $activeAccounts.length > 1,
  );

  // Scope picker popover (Today view, 2+ active accounts).
  let scopeAnchor: HTMLElement | null = $state(null);
  let scopeOpen = $state(false);
  const scopeLabel = $derived.by(() => {
    if (todayAccount === null) return 'All accounts';
    const acct = $activeAccounts.find((a) => a.id === todayAccount);
    return acct ? accountShortName(acct, $activeAccounts) : todayAccount;
  });

  // Reschedule popover state.
  let rescheduleAnchor: HTMLElement | null = $state(null);
  let rescheduleTarget: ViewTaskRow | null = $state(null);

  const todayIso = $derived($todayResult?.today ?? localTodayIso());
  const presets = $derived(reschedulePresets(todayIso));

  // Filter tab counts on Today.
  const todayCount = $derived(
    $todayResult
      ? $todayResult.overdue.length +
        $todayResult.due_today.length +
        $todayResult.notes_due.length
      : 0,
  );
  const upcomingCount = $derived($todayResult?.upcoming.length ?? 0);
  const completedCount = $derived($todayResult?.completed_today.length ?? 0);

  function accountShortFor(accountId: string): string {
    const acct = $activeAccounts.find((a) => a.id === accountId);
    return acct ? accountShortName(acct, $activeAccounts) : accountId;
  }

  function folderLeaf(label: string): string {
    const leaf = label.split('/').pop() || label;
    return stripWorkflowMarkers(leaf);
  }

  /** Strip trailing inline due token when rendered as a separate due pill. */
  function displayTaskText(text: string, hasDuePill: boolean): string {
    if (!hasDuePill) return text;
    const cleaned = text
      .replace(/\s*(?:📅\uFE0F?\s*\d{4}-\d{2}-\d{2}|\bdue:\s*\d{4}-\d{2}-\d{2})\s*/gi, ' ')
      .replace(/\s{2,}/g, ' ')
      .trim();
    return cleaned || text;
  }

  function openTaskNote(row: ViewTaskRow): void {
    activeTaskKey.set(taskRowKey(row));
    onOpenNote(row.account_id, row.uuid);
  }

  function openDueNote(row: TodayNoteRow): void {
    activeTaskKey.set(`note|${row.account_id}|${row.uuid}`);
    onOpenNote(row.account_id, row.uuid);
  }

  function openReschedule(anchor: HTMLElement, row: ViewTaskRow): void {
    if (!row.writable) return;
    rescheduleAnchor = anchor;
    rescheduleTarget = row;
  }

  function closeReschedule(): void {
    rescheduleTarget = null;
  }

  async function applyReschedule(dueIso: string | null): Promise<void> {
    const target = rescheduleTarget;
    rescheduleTarget = null;
    if (!target) return;
    await rescheduleTask(target, dueIso);
  }

  function onPickCustomDate(e: Event): void {
    const value = (e.currentTarget as HTMLInputElement).value.trim();
    if (/^\d{4}-\d{2}-\d{2}$/.test(value)) {
      void applyReschedule(value);
    }
  }

  function onRowBodyKeydown(e: KeyboardEvent, row: ViewTaskRow): void {
    if (
      (e.key === 'd' || e.key === 'D') &&
      !e.metaKey &&
      !e.ctrlKey &&
      !e.altKey &&
      row.writable
    ) {
      e.preventDefault();
      const li = (e.currentTarget as HTMLElement).closest('li');
      const dueBtn = li?.querySelector<HTMLElement>('.task-due-btn');
      openReschedule(dueBtn ?? (e.currentTarget as HTMLElement), row);
    }
  }

  function pickScope(accountId: string | null): void {
    scopeOpen = false;
    selectToday(accountId);
  }

  function setFilter(next: TodayFilter): void {
    todayFilter.set(next);
  }

  function handleRefresh(): void {
    if (isToday) void refreshToday(todayAccount);
    else void runSelectedView();
  }

  function formatPresetDate(iso: string): string {
    const [y, m, d] = iso.split('-').map(Number);
    const calendar = resolveCalendar($calendarPref);
    return new Date(y, (m || 1) - 1, d || 1).toLocaleDateString([], {
      month: 'short',
      day: 'numeric',
      calendar,
    });
  }
</script>

<section
  class="task-pane"
  class:phone={isPhone}
  style:width={isPhone ? undefined : `${width}px`}
  aria-label={title}
  data-frozen={frozen ? 'true' : undefined}
>
  {#if !isPhone}
    <header class="pane-header">
      <h2 class="pane-title">{title}</h2>
      <div class="header-actions">
        {#if isToday && $activeAccounts.length > 1}
          <button
            bind:this={scopeAnchor}
            type="button"
            class="scope-btn"
            aria-haspopup="menu"
            aria-expanded={scopeOpen}
            onclick={() => (scopeOpen = !scopeOpen)}
          >
            <span class="scope-label">{scopeLabel}</span>
            <Icon name="chevron-down" size={12} />
          </button>
        {/if}
        <button
          type="button"
          class="refresh-btn"
          aria-label="Refresh tasks"
          title="Refresh tasks"
          disabled={$todayLoading}
          onclick={handleRefresh}
        >
          <span class="refresh-icon" class:spinning={$todayLoading}>
            <Icon name="refresh" size={14} />
          </span>
        </button>
      </div>
    </header>
  {/if}

  {#if isToday}
    <div class="filter-bar" role="tablist" aria-label="Today sections">
      <button
        type="button"
        role="tab"
        class="filter-tab"
        class:active={$todayFilter === 'today'}
        aria-selected={$todayFilter === 'today'}
        onclick={() => setFilter('today')}
      >
        <span>Today</span>
        {#if todayCount > 0}<span class="tab-count">{todayCount}</span>{/if}
      </button>
      <button
        type="button"
        role="tab"
        class="filter-tab"
        class:active={$todayFilter === 'upcoming'}
        aria-selected={$todayFilter === 'upcoming'}
        onclick={() => setFilter('upcoming')}
      >
        <span>Upcoming</span>
        {#if upcomingCount > 0}<span class="tab-count">{upcomingCount}</span>{/if}
      </button>
      <button
        type="button"
        role="tab"
        class="filter-tab"
        class:active={$todayFilter === 'completed'}
        aria-selected={$todayFilter === 'completed'}
        onclick={() => setFilter('completed')}
      >
        <span>Completed</span>
        {#if completedCount > 0}<span class="tab-count">{completedCount}</span>{/if}
      </button>
      {#if isPhone && $activeAccounts.length > 1}
        <button
          bind:this={scopeAnchor}
          type="button"
          class="scope-btn phone-scope-btn"
          aria-haspopup="menu"
          aria-expanded={scopeOpen}
          onclick={() => (scopeOpen = !scopeOpen)}
        >
          <span class="scope-label">{scopeLabel}</span>
          <Icon name="chevron-down" size={12} />
        </button>
      {/if}
    </div>
  {/if}

  {#if isToday && $todayError}
    <div class="view-errors" role="alert">
      <p class="view-errors-head">Could not load Today</p>
      <p class="view-errors-hint">{$todayError}</p>
    </div>
  {/if}

  {#if !isToday && viewState?.errors?.length}
    <div class="view-errors" role="alert">
      <p class="view-errors-head">This view cannot run</p>
      <ul>
        {#each viewState.errors as err, i (i)}
          <li>
            {#if err.line >= 0}<span class="view-error-line">Line {err.line + 1}:</span> {/if}{err.message}
          </li>
        {/each}
      </ul>
    </div>
  {/if}

  {#if !isToday && viewState && (viewState.notices.length > 0 || viewState.truncated)}
    <ul class="view-notices">
      {#each viewState.notices as n, i (i)}
        <li>{n}</li>
      {/each}
      {#if viewState.truncated}
        <li>Showing first {viewState.tasks?.length ?? 0} tasks.</li>
      {/if}
    </ul>
  {/if}

  {#snippet taskRow(row: ViewTaskRow)}
    {@const key = taskRowKey(row)}
    {@const isActive = $activeTaskKey === key}
    {@const dueKind = row.done ? 'done' : (row.due ? dueState(row.due) : 'none')}
    {@const dueFormatted = row.due ? (void $calendarPref, dueText(row.due)) : null}
    <li
      class="task-item"
      class:active={isActive}
      class:done={row.done}
      class:locked={!row.writable}
      data-task-key={key}
    >
      <div class="task-row">
        {#if row.writable}
          <button
            type="button"
            class="task-check-btn"
            role="checkbox"
            aria-checked={row.done}
            aria-label={row.done ? `Mark "${row.text}" incomplete` : `Mark "${row.text}" complete`}
            onclick={() => void toggleTask(row, !row.done)}
          >
            <span class="task-check-box" class:checked={row.done}>
              {#if row.done}<Icon name="check" size={12} />{/if}
            </span>
          </button>
        {:else}
          <button
            type="button"
            class="task-check-btn locked"
            disabled
            aria-label={row.unwritable_reason ?? 'This note is read-only in Jodd'}
            title={row.unwritable_reason ?? 'This note is read-only in Jodd'}
          >
            <span class="task-lock"><Icon name="lock" size={13} /></span>
          </button>
        {/if}

        <div class="task-content">
          <button
            type="button"
            class="task-body-btn"
            aria-current={isActive ? 'true' : undefined}
            onclick={() => openTaskNote(row)}
            onkeydown={(e) => onRowBodyKeydown(e, row)}
          >
            <span class="task-text">{displayTaskText(row.text, !!row.due)}</span>
            <span class="task-meta">
              <span class="task-source">{displayTitle(row.title) || 'Untitled'} · {folderLeaf(row.label)}</span>
              {#if showAccountBadge}
                <span class="task-account">{accountShortFor(row.account_id)}</span>
              {/if}
            </span>
          </button>

          <div class="task-trailing">
            {#if !row.writable}
              <button
                type="button"
                class="task-copy-btn"
                title={row.unwritable_reason ?? 'Copy to a new note to edit this task'}
                onclick={() => onCopyUnwritable(row.account_id, row.uuid)}
              >Copy to new note</button>
            {:else}
              <button
                type="button"
                class="task-due-btn"
                data-due={dueKind}
                aria-label={dueFormatted ? `Reschedule (${dueFormatted})` : 'Set due date'}
                title={dueFormatted ? `${dueFormatted} — click or press D to reschedule` : 'Set due date (D)'}
                onclick={(e) => openReschedule(e.currentTarget, row)}
              >
                {#if dueFormatted}
                  <span>{dueFormatted}</span>
                {:else}
                  <Icon name="clock" size={13} />
                {/if}
              </button>
            {/if}
          </div>
        </div>
      </div>
    </li>
  {/snippet}

  {#snippet noteDueRow(row: TodayNoteRow)}
    {@const key = `note|${row.account_id}|${row.uuid}`}
    {@const isActive = $activeTaskKey === key}
    <li class="task-item note-due-item" class:active={isActive} data-note-due-key={key}>
      <div class="task-row">
        <span class="note-due-icon" aria-hidden="true">
          <Icon name="clock" size={14} />
        </span>
        <div class="task-content">
          <button
            type="button"
            class="task-body-btn"
            aria-current={isActive ? 'true' : undefined}
            onclick={() => openDueNote(row)}
          >
            <span class="task-text">{displayTitle(row.title) || 'Untitled'}</span>
            <span class="task-meta">
              <span class="task-source">{folderLeaf(row.label)}</span>
              {#if showAccountBadge}
                <span class="task-account">{accountShortFor(row.account_id)}</span>
              {/if}
            </span>
          </button>
          <div class="task-trailing">
            <span class="note-due-pill" data-due={dueState(row.due)}>{(void $calendarPref, dueText(row.due))}</span>
          </div>
        </div>
      </div>
    </li>
  {/snippet}

  <div class="task-scroll">
    {#if isToday}
      {#if !$todayResult && $todayLoading}
        <div class="empty-state">Loading tasks…</div>
      {:else if $todayFilter === 'today'}
        {#if todayCount === 0}
          <div class="empty-state">Nothing due today.</div>
        {:else}
          {#if $todayResult && $todayResult.overdue.length > 0}
            <section class="task-section" aria-label="Overdue">
              <h3 class="section-label section-overdue">Overdue</h3>
              <ul class="task-list">
                {#each $todayResult.overdue as row (taskRowKey(row))}
                  {@render taskRow(row)}
                {/each}
              </ul>
            </section>
          {/if}
          {#if $todayResult && $todayResult.due_today.length > 0}
            <section class="task-section" aria-label="Due today">
              <h3 class="section-label">Due today</h3>
              <ul class="task-list">
                {#each $todayResult.due_today as row (taskRowKey(row))}
                  {@render taskRow(row)}
                {/each}
              </ul>
            </section>
          {/if}
          {#if $todayResult && $todayResult.notes_due.length > 0}
            <section class="task-section" aria-label="Notes due today">
              <h3 class="section-label">Notes due today</h3>
              <ul class="task-list">
                {#each $todayResult.notes_due as row (`${row.account_id}|${row.uuid}`)}
                  {@render noteDueRow(row)}
                {/each}
              </ul>
            </section>
          {/if}
        {/if}
      {:else if $todayFilter === 'upcoming'}
        {#if upcomingCount === 0}
          <div class="empty-state">Nothing due in the next 7 days.</div>
        {:else if $todayResult}
          <section class="task-section" aria-label="Upcoming">
            <h3 class="section-label">Next 7 days</h3>
            <ul class="task-list">
              {#each $todayResult.upcoming as row (taskRowKey(row))}
                {@render taskRow(row)}
              {/each}
            </ul>
          </section>
        {/if}
      {:else}
        {#if completedCount === 0}
          <div class="empty-state">No tasks completed today.</div>
        {:else if $todayResult}
          <section class="task-section" aria-label="Completed">
            <h3 class="section-label">Completed</h3>
            <ul class="task-list">
              {#each $todayResult.completed_today as row (taskRowKey(row))}
                {@render taskRow(row)}
              {/each}
            </ul>
          </section>
        {/if}
      {/if}
    {:else if viewState && !viewState.errors}
      {#if (viewState.tasks?.length ?? 0) === 0}
        <div class="empty-state">No tasks match this view.</div>
      {:else}
        <ul class="task-list">
          {#each viewState.tasks ?? [] as row (taskRowKey(row))}
            {@render taskRow(row)}
          {/each}
        </ul>
      {/if}
    {/if}
  </div>
</section>

{#if scopeAnchor}
  <Popover anchor={scopeAnchor} bind:open={scopeOpen} onclose={() => (scopeOpen = false)} label="Account scope">
    <div class="popover-menu" role="menu" aria-label="Today account scope">
      <button
        type="button"
        role="menuitemradio"
        class="popover-item"
        aria-checked={todayAccount === null}
        onclick={() => pickScope(null)}
      >
        <span>All accounts</span>
        {#if todayAccount === null}<Icon name="check" size={13} />{/if}
      </button>
      {#each $activeAccounts as acct (acct.id)}
        <button
          type="button"
          role="menuitemradio"
          class="popover-item"
          aria-checked={todayAccount === acct.id}
          onclick={() => pickScope(acct.id)}
        >
          <span>{accountNameWithBackend(acct, $activeAccounts)}</span>
          {#if todayAccount === acct.id}<Icon name="check" size={13} />{/if}
        </button>
      {/each}
    </div>
  </Popover>
{/if}

{#if rescheduleAnchor && rescheduleTarget}
  <Popover
    anchor={rescheduleAnchor}
    open={!!rescheduleTarget}
    onclose={closeReschedule}
    label="Reschedule task"
  >
    <div class="popover-menu reschedule-menu" role="menu" aria-label="Reschedule task">
      {#each presets as p (p.id)}
        <button
          type="button"
          role="menuitem"
          class="popover-item"
          onclick={() => void applyReschedule(p.date)}
        >
          <span>{p.label}</span>
          <span class="preset-date">{formatPresetDate(p.date)}</span>
        </button>
      {/each}
      <div class="popover-sep"></div>
      <label class="reschedule-pick">
        <span class="reschedule-pick-label">Pick date</span>
        <input
          type="date"
          class="reschedule-date-input"
          value={rescheduleTarget.due ?? todayIso}
          onchange={onPickCustomDate}
        />
      </label>
      {#if rescheduleTarget.due}
        <button
          type="button"
          role="menuitem"
          class="popover-item reschedule-clear"
          onclick={() => void applyReschedule(null)}
        >
          <span class="clear-inner"><Icon name="close" size={13} /><span>Clear date</span></span>
        </button>
      {/if}
    </div>
  </Popover>
{/if}

<style>
  .task-pane {
    display: flex;
    flex-direction: column;
    flex-shrink: 0;
    height: 100%;
    background: var(--surface-list);
    border-right: 1px solid var(--border);
    overflow: hidden;
  }

  .task-pane.phone {
    flex: 1;
    width: 100%;
    border-right: none;
  }

  .pane-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-1-5);
    padding: var(--space-3) var(--space-3) var(--space-2);
    border-bottom: 1px solid var(--border-subtle);
    flex-shrink: 0;
  }

  .pane-title {
    font-size: var(--size-lg);
    font-weight: var(--weight-semibold);
    color: var(--text);
    line-height: var(--leading);
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .header-actions {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    flex-shrink: 0;
  }

  .scope-btn,
  .refresh-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: var(--space-1);
    min-height: var(--hit-target-desktop);
    padding: var(--space-1) var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-panel);
    color: var(--text-secondary);
    font-size: var(--size-xs);
    cursor: pointer;
    transition: background var(--dur-fast) var(--ease-out);
  }

  .refresh-btn {
    min-width: var(--hit-target-desktop);
    padding: var(--space-1);
    border-color: transparent;
    background: none;
  }

  .scope-btn:hover,
  .refresh-btn:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .scope-label {
    max-width: 14ch;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .refresh-icon {
    display: inline-flex;
  }

  .refresh-icon.spinning {
    animation: task-spin var(--dur-spin) linear infinite;
  }

  @media (prefers-reduced-motion: reduce) {
    .refresh-icon.spinning {
      animation: none;
    }
  }

  @keyframes task-spin {
    to { transform: rotate(360deg); }
  }

  .filter-bar {
    display: flex;
    align-items: center;
    gap: var(--space-0-5);
    padding: var(--space-1-5) var(--space-2);
    border-bottom: 1px solid var(--border-subtle);
    flex-shrink: 0;
    overflow-x: auto;
  }

  .filter-tab {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    min-height: var(--hit-target-desktop);
    padding: var(--space-1) var(--space-1-5);
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--text-muted);
    font-size: var(--size-xs);
    font-weight: var(--weight-regular);
    cursor: pointer;
    white-space: nowrap;
    transition: background var(--dur-fast) var(--ease-out);
  }

  .phone .filter-tab,
  .phone .phone-scope-btn {
    min-height: var(--touch-target);
  }

  .filter-tab:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .filter-tab.active {
    background: var(--surface-active);
    color: var(--text);
    font-weight: var(--weight-semibold);
  }

  .tab-count {
    font-size: var(--size-xs);
    font-variant-numeric: tabular-nums;
    padding: 0 var(--space-1-5);
    border-radius: var(--radius-pill);
    background: var(--surface-badge);
    color: var(--text-muted);
  }

  .phone-scope-btn {
    margin-left: auto;
  }

  .task-scroll {
    flex: 1;
    overflow-y: auto;
    padding: var(--space-2) 0;
  }

  .task-section {
    margin-bottom: var(--space-3);
  }

  .section-label {
    padding: var(--space-1-5) var(--space-4) var(--space-1);
    font-size: var(--size-xs);
    font-weight: var(--weight-semibold);
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--text-muted);
    line-height: var(--leading);
  }

  .section-overdue {
    color: var(--danger);
  }

  .task-list {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .task-item {
    position: relative;
    border-bottom: 1px solid var(--border-subtle);
  }

  .task-row {
    display: flex;
    align-items: flex-start;
    gap: var(--space-1-5);
    padding: var(--space-2) var(--space-3);
    transition: background var(--dur-fast) var(--ease-out);
  }

  .task-item:hover .task-row {
    background: var(--surface-sunken);
  }

  .task-item.active .task-row {
    background: var(--surface-active);
  }

  /* Lamp Marks Here: single 3px inset rail on the active row. */
  .task-item.active .task-row::before {
    content: '';
    position: absolute;
    left: var(--space-1);
    top: var(--space-2);
    bottom: var(--space-2);
    width: 3px;
    border-radius: var(--radius-sm);
    background: var(--accent-mark);
  }

  .task-check-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    min-width: var(--hit-target-desktop);
    min-height: var(--hit-target-desktop);
    padding: 0;
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--text-secondary);
    cursor: pointer;
  }

  .phone .task-check-btn {
    min-width: var(--touch-target);
    min-height: var(--touch-target);
  }

  .task-check-btn.locked {
    cursor: not-allowed;
    color: var(--text-muted);
  }

  .task-check-box {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--space-4);
    height: var(--space-4);
    border: 1.5px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-panel);
    color: var(--text-inverse);
  }

  .task-check-box.checked {
    border-color: var(--accent-action);
    background: var(--accent-action);
    color: var(--text-inverse);
  }

  .note-due-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    min-width: var(--hit-target-desktop);
    min-height: var(--hit-target-desktop);
    color: var(--text-muted);
  }

  .task-content {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
    gap: var(--space-0-5);
  }

  .task-body-btn {
    display: flex;
    flex-direction: column;
    gap: var(--space-0-5);
    width: 100%;
    min-width: 0;
    padding: var(--space-0-5) 0 0;
    border: none;
    background: none;
    text-align: left;
    cursor: pointer;
  }

  .task-text {
    font-size: var(--size);
    color: var(--text);
    line-height: var(--leading);
    overflow-wrap: anywhere;
  }

  .task-item.done .task-text {
    text-decoration: line-through;
    color: var(--text-muted);
  }

  .task-meta {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-1-5);
    font-size: var(--size-xs);
    color: var(--text-muted);
    line-height: var(--leading);
  }

  .task-item.active .task-meta {
    color: var(--text-secondary);
  }

  .task-source {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .task-account {
    padding: 0 var(--space-1-5);
    border-radius: var(--radius-sm);
    background: var(--surface-badge);
    color: var(--text-muted);
    font-size: var(--size-xs);
    white-space: nowrap;
  }

  .task-trailing {
    display: flex;
    align-items: center;
    flex-shrink: 0;
    margin-top: calc(-1 * var(--space-0-5));
  }

  .task-due-btn {
    display: inline-flex;
    align-items: center;
    justify-content: flex-start;
    min-height: var(--hit-target-desktop);
    padding: 0 var(--space-1-5) 0 0;
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--text-muted);
    font-size: var(--size-xs);
    white-space: nowrap;
    cursor: pointer;
  }

  .phone .task-due-btn {
    min-height: var(--touch-target);
  }

  .task-due-btn:hover {
    background: var(--surface-hover);
  }

  .task-due-btn[data-due='overdue'],
  .note-due-pill[data-due='overdue'] {
    color: var(--danger);
    font-weight: var(--weight-semibold);
  }

  .task-due-btn[data-due='today'],
  .note-due-pill[data-due='today'] {
    color: var(--accent-action);
    font-weight: var(--weight-semibold);
  }

  .note-due-pill {
    font-size: var(--size-xs);
    white-space: nowrap;
    padding: var(--space-1) var(--space-1-5);
  }

  .task-copy-btn {
    min-height: var(--hit-target-desktop);
    padding: var(--space-1) var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-panel);
    color: var(--accent-action);
    font-size: var(--size-xs);
    white-space: nowrap;
    cursor: pointer;
  }

  .task-copy-btn:hover {
    background: var(--surface-hover);
  }

  .view-notices {
    list-style: none;
    margin: var(--space-2) var(--space-3);
    padding: 0;
    color: var(--text-muted);
    font-size: var(--size-sm);
  }

  .view-errors {
    margin: var(--space-3);
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--danger-wash);
    color: var(--danger);
    font-size: var(--size-sm);
  }

  .view-errors ul {
    margin: var(--space-1) 0;
    padding-left: var(--space-4);
  }

  .view-errors-head {
    margin: 0;
    font-weight: var(--weight-semibold);
  }

  .view-errors-hint {
    margin: var(--space-1) 0 0;
    color: var(--text-muted);
  }

  .view-error-line {
    font-variant-numeric: tabular-nums;
    font-weight: var(--weight-semibold);
  }

  .empty-state {
    display: flex;
    align-items: center;
    justify-content: center;
    padding: var(--space-8) var(--space-4);
    color: var(--text-muted);
    font-size: var(--size);
    text-align: center;
  }

  .popover-menu {
    display: flex;
    flex-direction: column;
    min-width: 180px;
    padding: var(--space-1);
    gap: var(--space-0-5);
  }

  .popover-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    width: 100%;
    min-height: var(--hit-target-desktop);
    padding: var(--space-1-5) var(--space-2);
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--text);
    font-size: var(--size-sm);
    text-align: left;
    cursor: pointer;
  }

  .popover-item:hover {
    background: var(--surface-hover);
  }

  .preset-date {
    color: var(--text-muted);
    font-size: var(--size-xs);
    font-variant-numeric: tabular-nums;
  }

  .popover-sep {
    height: 1px;
    margin: var(--space-1) 0;
    background: var(--border-subtle);
  }

  .reschedule-pick {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    padding: var(--space-1) var(--space-2);
  }

  .reschedule-pick-label {
    font-size: var(--size-xs);
    color: var(--text-muted);
  }

  .reschedule-date-input {
    width: 100%;
    min-height: var(--hit-target-desktop);
    padding: var(--space-1) var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-panel);
    color: var(--text);
    font-size: var(--size-sm);
  }

  .reschedule-clear {
    color: var(--danger);
  }

  .clear-inner {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1-5);
  }

  /* Slate Ink Look (src/styles/looks/slate.css): active row inverts to ink
     background with paper text, no Lamp rail and no fade. */
  :global(:root[data-look='slate']) .task-row {
    transition: none;
  }

  :global(:root[data-look='slate']) .task-item.active .task-row {
    background: var(--text);
  }

  :global(:root[data-look='slate']) .task-item.active .task-row::before {
    display: none;
  }

  :global(:root[data-look='slate']) .task-item.active .task-text,
  :global(:root[data-look='slate']) .task-item.active .task-meta,
  :global(:root[data-look='slate']) .task-item.active .task-due-btn,
  :global(:root[data-look='slate']) .task-item.active .note-due-pill,
  :global(:root[data-look='slate']) .task-item.active .note-due-icon,
  :global(:root[data-look='slate']) .task-item.active .task-check-btn,
  :global(:root[data-look='slate']) .task-item.active .task-lock {
    color: var(--text-inverse);
  }

  :global(:root[data-look='slate']) .task-item.active .task-check-box.checked {
    border-color: var(--text-inverse);
  }

  :global(:root[data-look='slate']) .task-item.active .task-account {
    background: var(--text);
    color: var(--text-inverse);
    border: 1px solid var(--text-inverse);
  }

  :global(:root[data-look='slate']) .filter-tab.active {
    background: var(--text);
    color: var(--text-inverse);
  }
</style>
