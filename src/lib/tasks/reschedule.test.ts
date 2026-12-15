import { describe, it, expect } from 'vitest';
import {
  addDaysIso,
  localTodayIso,
  msUntilNextLocalMidnight,
  nextMondayIso,
  reschedulePresets,
  tomorrowIso,
} from './reschedule';

describe('tasks/reschedule', () => {
  it('computes tomorrow across month and leap-year boundaries', () => {
    expect(tomorrowIso('2026-11-30')).toBe('2026-12-01');
    expect(tomorrowIso('2028-02-28')).toBe('2028-02-29');
    expect(tomorrowIso('2026-12-31')).toBe('2027-01-01');
  });

  it('computes next Monday for every day of the week (Monday advances +7d)', () => {
    // 2026-11-30 is Monday
    expect(nextMondayIso('2026-11-30')).toBe('2026-12-07');
    // Tuesday -> +6d
    expect(nextMondayIso('2026-12-01')).toBe('2026-12-07');
    // Sunday -> +1d
    expect(nextMondayIso('2026-11-29')).toBe('2026-11-30');
    // Friday -> +3d
    expect(nextMondayIso('2026-11-27')).toBe('2026-11-30');
  });

  it('builds Today / Tomorrow / Next week presets', () => {
    const presets = reschedulePresets('2026-11-30');
    expect(presets).toEqual([
      { id: 'today', label: 'Today', date: '2026-11-30' },
      { id: 'tomorrow', label: 'Tomorrow', date: '2026-12-01' },
      { id: 'next-week', label: 'Next week', date: '2026-12-07' },
    ]);
  });

  it('formats localTodayIso and msUntilNextLocalMidnight cleanly', () => {
    const dt = new Date(2026, 10, 30, 23, 59, 0, 0);
    expect(localTodayIso(dt)).toBe('2026-11-30');
    expect(addDaysIso('2026-11-30', 7)).toBe('2026-12-07');
    const ms = msUntilNextLocalMidnight(dt);
    expect(ms).toBeGreaterThanOrEqual(60_000);
    expect(ms).toBeLessThan(65_000);
  });
});
