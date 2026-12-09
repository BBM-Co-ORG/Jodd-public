// @vitest-environment jsdom
import { describe, it, expect, vi } from 'vitest';
import { extractOutline, scrollToOutlineHeading } from './outline';

describe('outline helper', () => {
  it('extracts H1–H3 in document order and skips empty headings', () => {
    const root = document.createElement('div');
    root.innerHTML = '<h1>Title</h1><h2>  Section A </h2><h2>   </h2><h3>Sub</h3><h4>Ignored</h4>';
    expect(extractOutline(root)).toEqual([
      { level: 1, text: 'Title', index: 0 },
      { level: 2, text: 'Section A', index: 1 },
      { level: 3, text: 'Sub', index: 3 },
    ]);
  });

  it('returns [] for null or heading-free bodies', () => {
    expect(extractOutline(null)).toEqual([]);
    const root = document.createElement('div');
    root.innerHTML = '<p>Plain text</p>';
    expect(extractOutline(root)).toEqual([]);
  });

  it('scrollToOutlineHeading scrolls target into view', () => {
    const root = document.createElement('div');
    root.innerHTML = '<h1>First</h1><h2>Second</h2>';
    const h2 = root.querySelector('h2')!;
    const spy = vi.fn();
    h2.scrollIntoView = spy;
    expect(scrollToOutlineHeading(root, 1)).toBe(true);
    expect(spy).toHaveBeenCalledOnce();
    expect(scrollToOutlineHeading(root, 99)).toBe(false);
  });
});
