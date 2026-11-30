<script lang="ts">
  // Aa: the text-style sheet (Title / Heading / Subheading / Body).
  // Split out of NoteEditor.svelte.
  import Modal from './Modal.svelte';

  const TEXT_STYLES = [
    { label: 'Title', tag: 'h1' },
    { label: 'Heading', tag: 'h2' },
    { label: 'Subheading', tag: 'h3' },
    { label: 'Body', tag: 'div' },
  ] as const;

  interface Props {
    current: string;
    onpick: (tag: string) => void;
    onclose: () => void;
  }

  let { current, onpick, onclose }: Props = $props();
  let modal: Modal | undefined = $state();

  function pick(tag: string) {
    onpick(tag);
    void modal?.requestClose();
  }
</script>

<Modal bind:this={modal} size="sm" phone="sheet" title="Text style" {onclose}>
  <div class="text-styles">
    {#each TEXT_STYLES as s (s.tag)}
      <button
        type="button"
        class="text-style text-style-{s.tag}"
        aria-pressed={current === s.tag}
        onclick={() => pick(s.tag)}
      >{s.label}</button>
    {/each}
  </div>
</Modal>

<style>
  /* The text-style sheet (Aa on the format bar): one 48px row per style,
     each previewing the style it applies. */
  .text-styles {
    display: flex;
    flex-direction: column;
  }
  .text-style {
    min-height: var(--touch-target);
    padding: 0 var(--space-4);
    text-align: left;
    background: none;
    border: none;
    border-radius: var(--radius-sm);
    color: var(--text);
    font: inherit;
    cursor: pointer;
  }
  .text-style[aria-pressed='true'] {
    background: var(--surface-active);
  }
  .text-style-h1 { font-size: var(--size-xl); font-weight: var(--weight-bold); }
  .text-style-h2 { font-size: var(--size-lg); font-weight: var(--weight-bold); }
  .text-style-h3 { font-size: var(--size-md); font-weight: var(--weight-semibold); }
  .text-style-div { font-size: var(--size-md); }
</style>
