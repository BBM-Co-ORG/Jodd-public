import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';

// jsdom does no layout, so the overflow itself cannot be observed here: this
// pins the two declarations that stop it. Without them, Ask Jodd's folder box
// (a flex item in the wrapping scope row) grows to its longest folder path and
// runs past the phone's screen edge — seen on the S23 FE 2026-12-10, and
// measured in headless Chrome at 360 px: 551 px wide before, 344 px after.
function folderScopeRule(): string {
  const css = readFileSync('src/lib/components/FolderScopeSelect.svelte', 'utf8');
  const m = css.match(/\n\s*\.folder-scope\s*\{([^}]*)\}/);
  if (!m) throw new Error('.folder-scope rule not found');
  return m[1];
}

describe('FolderScopeSelect width', () => {
  it('lets the label shrink below its longest option (min-width: 0)', () => {
    expect(folderScopeRule()).toMatch(/(^|[\s;])min-width:\s*0\s*;/);
  });

  it('caps the label at its row (max-width: 100%)', () => {
    expect(folderScopeRule()).toMatch(/(^|[\s;])max-width:\s*100%\s*;/);
  });
});
