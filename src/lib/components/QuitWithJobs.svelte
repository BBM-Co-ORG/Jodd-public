<script lang="ts">
  // Closing or quitting with AI jobs left (spec 2026-12-14 §7.1). The backend
  // holds the close or quit and sends `quit-requested` with how many jobs
  // wait or run (jobs/quit.rs); this asks and answers `answer_quit`. Desktop
  // only in practice: nothing sends the event on Android. Mounted app-wide
  // in AiJobsHost.
  //
  // "Finish, then quit" hides the window and quits when the jobs finish;
  // "Stop and quit" stops them and quits; Cancel (and every close path of the
  // dialog) leaves Jodd as it was.
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import Modal from './Modal.svelte';
  import { plural } from '../errorText';

  type Choice = 'finish_then_quit' | 'stop_and_quit' | 'cancel';

  // How many jobs are left while the question is up; null while it is not.
  let running = $state<number | null>(null);

  onMount(() => {
    let stop: (() => void) | undefined;
    let gone = false;
    listen<{ running: number }>('quit-requested', (e) => {
      running = e.payload.running;
    })
      .then((un) => {
        if (gone) un();
        else stop = un;
      })
      .catch((e) => console.warn('listening for quit-requested failed', e));
    return () => {
      gone = true;
      stop?.();
    };
  });

  function answer(choice: Choice) {
    if (running === null) return;
    // Closed in the same step as the click; the backend acts on the answer.
    running = null;
    invoke('answer_quit', { choice }).catch((e) => console.warn('answering the quit question failed', e));
  }
</script>

{#if running !== null}
  <Modal size="sm" phone="alert" title="Quit Jodd?" onclose={() => answer('cancel')}>
    <p class="quit-message">{plural(running, 'AI job')} still running.</p>
    {#snippet footer()}
      <div class="quit-actions">
        <button type="button" class="quit-btn primary" data-autofocus onclick={() => answer('finish_then_quit')}>
          Finish, then quit
        </button>
        <button type="button" class="quit-btn" onclick={() => answer('stop_and_quit')}>Stop and quit</button>
        <button type="button" class="quit-btn" onclick={() => answer('cancel')}>Cancel</button>
      </div>
    {/snippet}
  </Modal>
{/if}

<style>
  .quit-message {
    margin: 0;
    font-size: var(--size);
    color: var(--text-secondary);
    line-height: var(--leading);
  }

  .quit-actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: var(--space-2);
    width: 100%;
  }

  .quit-btn {
    padding: var(--space-1) var(--space-3);
    font: inherit;
    font-size: var(--size-sm);
    line-height: var(--leading);
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--surface-panel);
    color: var(--text);
    cursor: pointer;
  }

  .quit-btn:hover {
    background: var(--surface-hover);
  }

  .quit-btn.primary {
    background: var(--accent-action);
    color: var(--text-inverse);
    border-color: var(--accent-action);
  }

  .quit-btn.primary:hover {
    background: var(--accent-hover);
  }

  /* Touch-sized where Modal marks the dialog for touch (Android), as
     ConfirmDialog's buttons are. */
  :global(dialog.touch) .quit-btn {
    min-height: var(--touch-target);
    min-width: var(--touch-target);
  }
</style>
