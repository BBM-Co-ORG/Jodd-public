<script lang="ts">
  // The phone list screen's ✦ (S23 FE, 2026-12-10): tapping a folder lands on
  // its list, and its AI actions were only on the Folders screen (a
  // long-press on the folder). This sheet presents FolderAiMenu — the same
  // folder actions, with the same gates — for the folder the list shows.
  // Desktop and tablet present the same menu as NoteList's header popover.
  import Modal from './Modal.svelte';
  import FolderAiMenu from './FolderAiMenu.svelte';
  import { viewName } from '../viewName';

  let {
    accountId,
    path,
    onclose,
  }: {
    accountId: string;
    /** The folder the list shows: a real label, never a sentinel. */
    path: string;
    onclose: () => void;
  } = $props();

  const title = $derived(viewName(null, path, ''));

  type SheetModal = { requestClose(): Promise<boolean> };
  let modal: SheetModal | undefined = $state();

  // Close first, then open (AiActionsSheet): the sheet's history entry is
  // popped and the dialog's queued behind that back (phoneNav).
  function run(action: () => void) {
    void modal?.requestClose();
    action();
  }
</script>

<Modal bind:this={modal} phone="sheet" {title} {onclose}>
  <div class="sheet-menu" role="menu" aria-label="AI for {title}">
    <FolderAiMenu {accountId} {path} {run} iconSize={20} />
  </div>
</Modal>
