import { describe, it, expect } from 'vitest';
import { extractJobLabel, PASTED_TEXT_LABEL } from './jobLabel';

describe('extractJobLabel', () => {
  const pasted = [
    'My private meeting notes about the merger',
    'บันทึกการประชุมลับเกี่ยวกับการควบรวมกิจการ\nบรรทัดที่สอง',
    'x'.repeat(200) + ' secret tail',
  ];
  for (const text of pasted) {
    it(`never carries pasted text: ${text.slice(0, 12)}`, () => {
      const label = extractJobLabel({ ingesting: false, linkCount: 0, titleOverride: '', sourceNoteTitle: null });
      expect(label).toBe(PASTED_TEXT_LABEL);
      expect(label).not.toContain(text.split('\n')[0].slice(0, 10));
    });
  }
  it('names link jobs by count and keeps a typed title', () => {
    expect(extractJobLabel({ ingesting: true, linkCount: 3, titleOverride: '', sourceNoteTitle: null })).toBe('3 links');
    expect(extractJobLabel({ ingesting: false, linkCount: 0, titleOverride: 'Plan', sourceNoteTitle: null })).toBe('Plan');
  });
});
