// What happens the first time a running AI dialog closes on Android
// (spec 2026-12-14 §7.2): Jodd asks for the notification permission — never
// at launch — and, unless Jodd is already exempt from battery optimization,
// says once that the run may pause with the screen off and offers the
// system's battery page. Opening that page needs no permission; the direct
// prompt would need REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, which Jodd does not
// declare (Play Protect).
import { invoke } from '@tauri-apps/api/core';
import { writable } from 'svelte/store';

export const BATTERY_OFFER_TEXT =
  'Jodd may pause this run while the screen is off. To keep it going, let Jodd use the battery without restrictions.';
export const BATTERY_OFFER_OPEN = 'Open battery settings';
export const BATTERY_OFFER_DECLINE = 'Not now';

const SHOWN_KEY = 'jodd.batteryOffer.shown';
const ASKED_KEY = 'jodd.notifications.asked';

/** Whether the offer shows now (BatteryOffer.svelte, mounted in AiJobsHost). */
export const batteryOfferOpen = writable(false);

export interface BatteryOfferDeps {
  platform: () => Promise<string>;
  batteryExempt: () => Promise<boolean>;
  requestNotifications: () => Promise<void>;
  storage: Storage;
}

const appDeps = (): BatteryOfferDeps => ({
  platform: () => invoke<string>('platform_name'),
  batteryExempt: () => invoke<boolean>('ai_jobs_battery_exempt'),
  requestNotifications: () => invoke('ai_jobs_request_notifications'),
  storage: localStorage,
});

/** Called when a running dialog has just closed: true on Android, while Jodd
 *  is not exempt, if the offer was never shown. A failed check offers nothing. */
export async function shouldOfferBattery(deps: BatteryOfferDeps = appDeps()): Promise<boolean> {
  try {
    if (deps.storage.getItem(SHOWN_KEY)) return false;
    if ((await deps.platform()) !== 'android') return false;
    return !(await deps.batteryExempt());
  } catch (e) {
    console.warn('battery offer: check failed', e);
    return false;
  }
}

/** Once per session: only the first running dialog that closes asks anything. */
let handled = false;

/** A running dialog closed and its job runs on in the background. The first
 *  time: ask for notifications (once ever), then the battery offer (once ever). */
export async function runWentToBackground(deps: BatteryOfferDeps = appDeps()): Promise<void> {
  if (handled) return;
  handled = true;
  try {
    if ((await deps.platform()) !== 'android') return;
    if (!deps.storage.getItem(ASKED_KEY)) {
      // Marked only once Android answered: a plugin error must not use up
      // the one ask. Refusing does not stop the service; Android lists Jodd
      // in its Task Manager instead.
      try {
        await deps.requestNotifications();
        deps.storage.setItem(ASKED_KEY, '1');
      } catch (e) {
        console.warn('notification permission request failed', e);
      }
    }
  } catch (e) {
    console.warn('battery offer: platform check failed', e);
    return;
  }
  if (await shouldOfferBattery(deps)) {
    deps.storage.setItem(SHOWN_KEY, '1');
    batteryOfferOpen.set(true);
  }
}

/** Test seam: a new session. */
export function resetBatteryOfferForTest(): void {
  handled = false;
  batteryOfferOpen.set(false);
}
