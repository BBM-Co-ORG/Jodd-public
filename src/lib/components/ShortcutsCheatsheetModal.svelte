<script lang="ts">
  // Keyboard shortcuts cheatsheet modal: markup and styles only.
  // Split out of NoteEditor.svelte.
  import Modal from './Modal.svelte';

  interface Props {
    modKey: string;
    altKey: string;
    isMacos: boolean;
    onclose: () => void;
  }

  let { modKey, altKey, isMacos, onclose }: Props = $props();
</script>

<Modal size="md" title="Keyboard shortcuts" {onclose}>
  <table class="cheat-table">
    <tbody>
      <tr><th colspan="2">Formatting</th></tr>
      <tr><td>Undo</td><td><kbd>{modKey}</kbd>+<kbd>Z</kbd></td></tr>
      <tr><td>Redo</td><td><kbd>{modKey}</kbd>+<kbd>Shift</kbd>+<kbd>Z</kbd>{#if !isMacos}{' or '}<kbd>Ctrl</kbd>+<kbd>Y</kbd>{/if}</td></tr>
      <tr><td>Bold</td><td><kbd>{modKey}</kbd>+<kbd>B</kbd></td></tr>
      <tr><td>Italic</td><td><kbd>{modKey}</kbd>+<kbd>I</kbd></td></tr>
      <tr><td>Underline</td><td><kbd>{modKey}</kbd>+<kbd>U</kbd></td></tr>
      <tr><td>Strikethrough</td><td><kbd>{modKey}</kbd>+<kbd>Shift</kbd>+<kbd>X</kbd></td></tr>
      <tr><td>Link</td><td><kbd>{modKey}</kbd>+<kbd>Shift</kbd>+<kbd>K</kbd></td></tr>
      <tr><td>Heading 1 / 2 / 3</td><td><kbd>{modKey}</kbd>+<kbd>{altKey}</kbd>+<kbd>1</kbd>/<kbd>2</kbd>/<kbd>3</kbd></td></tr>
      <tr><td>Bullet list</td><td><kbd>{modKey}</kbd>+<kbd>Shift</kbd>+<kbd>8</kbd></td></tr>
      <tr><td>Numbered list</td><td><kbd>{modKey}</kbd>+<kbd>Shift</kbd>+<kbd>7</kbd></td></tr>
      <tr><td>Checklist</td><td><kbd>{modKey}</kbd>+<kbd>Shift</kbd>+<kbd>9</kbd></td></tr>
      <tr><td>Blockquote</td><td><kbd>{modKey}</kbd>+<kbd>Shift</kbd>+<kbd>.</kbd></td></tr>
      <tr><td>Inline code</td><td><kbd>{modKey}</kbd>+<kbd>E</kbd></td></tr>
      <tr><td>Code block</td><td><kbd>{modKey}</kbd>+<kbd>Shift</kbd>+<kbd>C</kbd></td></tr>
      <tr><th colspan="2">Typing shortcuts (live keystrokes only)</th></tr>
      <tr><td>Heading 1 / 2 / 3</td><td><kbd>#</kbd> / <kbd>##</kbd> / <kbd>###</kbd> + space</td></tr>
      <tr><td>Blockquote</td><td><kbd>&gt;</kbd> + space</td></tr>
      <tr><td>Bullet list</td><td><kbd>-</kbd> or <kbd>*</kbd> + space</td></tr>
      <tr><td>Numbered list</td><td><kbd>1.</kbd> + space</td></tr>
      <tr><th colspan="2">Editor</th></tr>
      <tr><td>Indent / outdent line</td><td><kbd>Tab</kbd> / <kbd>Shift</kbd>+<kbd>Tab</kbd></td></tr>
      <tr><td>Leave the note (keyboard)</td><td><kbd>Esc</kbd>, then <kbd>Tab</kbd></td></tr>
      <tr><td>Link to another note</td><td>type <kbd>[[</kbd></td></tr>
      <tr><td>Find / replace in note</td><td><kbd>{modKey}</kbd>+<kbd>F</kbd></td></tr>
      <tr><td>Open link at cursor</td><td><kbd>{modKey}</kbd>+<kbd>Enter</kbd></td></tr>
      <tr><td>Continue / exit checklist</td><td><kbd>Enter</kbd> on a checklist line</td></tr>
      <tr><td>Make a note with AI</td><td><kbd>{modKey}</kbd>+<kbd>Shift</kbd>+<kbd>L</kbd></td></tr>
      <tr><td>Ask Jodd</td><td><kbd>{modKey}</kbd>+<kbd>Shift</kbd>+<kbd>J</kbd></td></tr>
      <tr><td>Command palette</td><td><kbd>{modKey}</kbd>+<kbd>K</kbd> or <kbd>{modKey}</kbd>+<kbd>P</kbd></td></tr>
      <tr><td>Toggle sidebar</td><td><kbd>{modKey}</kbd>+<kbd>\</kbd></td></tr>
    </tbody>
  </table>
  <p class="cheat-note">
    Typing shortcuts fire only as you type — never on paste — so quoted email lines
    (<kbd>&gt;</kbd>) and pasted code (<kbd>#</kbd>) stay literal.
    Press <kbd>Backspace</kbd> right after a trigger to revert it.
    Inside a code block, paste always preserves the literal text.
  </p>
</Modal>

<style>
  .cheat-table {
    width: 100%;
    border-collapse: collapse;
    font-size: var(--size);
    color: var(--text);
  }
  .cheat-table th {
    text-align: left;
    padding: 12px 0 4px;
    font-size: var(--size-xs);
    font-weight: var(--weight-semibold);
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--text-muted);
    border-bottom: 1px solid var(--border-subtle);
  }
  .cheat-table td {
    padding: 4px 0;
    vertical-align: top;
  }
  .cheat-table td:last-child {
    text-align: right;
    white-space: nowrap;
    color: var(--text-secondary);
  }
  .cheat-table kbd {
    display: inline-block;
    padding: 1px 6px;
    border: 1px solid var(--border);
    border-bottom-width: 2px;
    border-radius: var(--radius-sm);
    background: var(--surface-list);
    font-family: var(--font-mono);
    font-size: var(--size-xs);
    color: var(--text);
  }
  /* A plain note under the table, set apart by tone and a hairline: not a
     coloured side stripe, which reads as an alert and is not one. */
  .cheat-note {
    margin: 14px 0 0;
    padding: 10px 12px;
    background: var(--surface-list);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-sm);
    font-size: var(--size-sm);
    line-height: 1.5;
    color: var(--text-muted);
  }
  .cheat-note kbd {
    padding: 0 4px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-panel);
    font-family: var(--font-mono);
    font-size: var(--size-xs);
  }
</style>
