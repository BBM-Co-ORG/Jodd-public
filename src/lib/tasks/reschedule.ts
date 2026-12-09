// Pure local-date helpers for quick-rescheduling tasks in TaskPane
// (spec 2026-11-30 §4.2). All dates are calendar `YYYY-MM-DD` in the user's
// local timezone, never UTC, so "Today" and "Tomorrow" match the clock on
// the user's device.

export interface ReschedulePreset {
  id: 'today' | 'tomorrow' | 'next-week';
  label: string;
  date: string;
}

function pad2(n: number): string {
  return String(n).padStart(2, '0');
}

/** Format a local `Date` as `YYYY-MM-DD`. */
export function formatLocalIso(d: Date): string {
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
}

/** Parse a `YYYY-MM-DD` string into a local noon `Date` (DST-safe). */
function parseLocalIso(iso: string): Date {
  const [y, m, d] = iso.split('-').map(Number);
  return new Date(y, (m || 1) - 1, d || 1, 12, 0, 0, 0);
}

/** Today's calendar date in the device's local timezone (`YYYY-MM-DD`). */
export function localTodayIso(now: Date = new Date()): string {
  return formatLocalIso(now);
}

/** Add `days` calendar days to an ISO `YYYY-MM-DD` date. */
export function addDaysIso(iso: string, days: number): string {
  const d = parseLocalIso(iso);
  d.setDate(d.getDate() + days);
  return formatLocalIso(d);
}

/** Tomorrow relative to `todayIso` (`YYYY-MM-DD`). */
export function tomorrowIso(todayIso: string): string {
  return addDaysIso(todayIso, 1);
}

/**
 * Next Monday relative to `todayIso` (`YYYY-MM-DD`).
 * If `todayIso` is already Monday, returns the Monday 7 days later.
 */
export function nextMondayIso(todayIso: string): string {
  const d = parseLocalIso(todayIso);
  const dow = d.getDay(); // 0 = Sun, 1 = Mon, ..., 6 = Sat
  const delta = dow === 1 ? 7 : (8 - dow) % 7;
  d.setDate(d.getDate() + delta);
  return formatLocalIso(d);
}

/** Quick-reschedule presets shown in the task due-date popover. */
export function reschedulePresets(todayIso: string): ReschedulePreset[] {
  return [
    { id: 'today', label: 'Today', date: todayIso },
    { id: 'tomorrow', label: 'Tomorrow', date: tomorrowIso(todayIso) },
    { id: 'next-week', label: 'Next week', date: nextMondayIso(todayIso) },
  ];
}

/** Milliseconds until the next local midnight (+250ms buffer so the date has rolled). */
export function msUntilNextLocalMidnight(now: Date = new Date()): number {
  const next = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1, 0, 0, 0, 250);
  return Math.max(1_000, next.getTime() - now.getTime());
}
