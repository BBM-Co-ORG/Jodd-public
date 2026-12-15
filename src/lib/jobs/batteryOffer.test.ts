import { readFileSync } from 'node:fs';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

import {
  BATTERY_OFFER_DECLINE,
  BATTERY_OFFER_OPEN,
  BATTERY_OFFER_TEXT,
  batteryOfferOpen,
  resetBatteryOfferForTest,
  runWentToBackground,
  shouldOfferBattery,
  type BatteryOfferDeps,
} from './batteryOffer';

function memoryStorage(): Storage {
  const m = new Map<string, string>();
  return {
    get length() {
      return m.size;
    },
    clear: () => m.clear(),
    getItem: (k) => m.get(k) ?? null,
    key: (i) => [...m.keys()][i] ?? null,
    removeItem: (k) => void m.delete(k),
    setItem: (k, v) => void m.set(k, String(v)),
  };
}

function deps(over: Partial<BatteryOfferDeps> = {}): BatteryOfferDeps & { asked: number; exemptChecks: number } {
  const d = {
    asked: 0,
    exemptChecks: 0,
    platform: async () => 'android',
    batteryExempt: async () => {
      d.exemptChecks++;
      return false;
    },
    requestNotifications: async () => {
      d.asked++;
    },
    storage: memoryStorage(),
    ...over,
  };
  return d;
}

beforeEach(() => {
  resetBatteryOfferForTest();
});

describe('the battery offer', () => {
  it('offered_once_when_not_exempt', async () => {
    const d = deps();
    expect(await shouldOfferBattery(d)).toBe(true);
    await runWentToBackground(d);
    expect(get(batteryOfferOpen)).toBe(true);
    expect(d.storage.getItem('jodd.batteryOffer.shown')).toBe('1');
    batteryOfferOpen.set(false);
    // A second dialog closing while running, this session or the next: never again.
    await runWentToBackground(d);
    resetBatteryOfferForTest();
    await runWentToBackground(d);
    expect(get(batteryOfferOpen)).toBe(false);
    expect(await shouldOfferBattery(d)).toBe(false);
  });

  it('never_on_desktop', async () => {
    const d = deps({ platform: async () => 'macos' });
    expect(await shouldOfferBattery(d)).toBe(false);
    await runWentToBackground(d);
    expect(get(batteryOfferOpen)).toBe(false);
    expect(d.exemptChecks).toBe(0);
    expect(d.asked, 'no notification prompt off Android').toBe(0);
  });

  it('never_when_exempt', async () => {
    const d = deps({ batteryExempt: async () => true });
    expect(await shouldOfferBattery(d)).toBe(false);
    await runWentToBackground(d);
    expect(get(batteryOfferOpen)).toBe(false);
    expect(d.storage.getItem('jodd.batteryOffer.shown')).toBeNull();
  });

  it('a failed exemption check offers nothing', async () => {
    const d = deps({
      batteryExempt: async () => {
        throw new Error('plugin');
      },
    });
    expect(await shouldOfferBattery(d)).toBe(false);
  });

  it('the copy is exact', () => {
    expect(BATTERY_OFFER_TEXT).toBe(
      'Jodd may pause this run while the screen is off. To keep it going, let Jodd use the battery without restrictions.',
    );
    expect(BATTERY_OFFER_OPEN).toBe('Open battery settings');
    expect(BATTERY_OFFER_DECLINE).toBe('Not now');
    const view = readFileSync('src/lib/components/BatteryOffer.svelte', 'utf8');
    for (const name of ['BATTERY_OFFER_TEXT', 'BATTERY_OFFER_OPEN', 'BATTERY_OFFER_DECLINE', 'ai_jobs_open_battery_settings']) {
      expect(view).toContain(name);
    }
  });
});

describe('notifications', () => {
  it('asked once, the first time a run goes to the background', async () => {
    const d = deps();
    await runWentToBackground(d);
    await runWentToBackground(d);
    resetBatteryOfferForTest();
    await runWentToBackground(d);
    expect(d.asked).toBe(1);
  });

  it('a failed request does not use up the ask', async () => {
    let fail = true;
    const d = deps({
      requestNotifications: async () => {
        d.asked++;
        if (fail) throw new Error('plugin');
      },
    });
    await runWentToBackground(d);
    expect(d.storage.getItem('jodd.notifications.asked')).toBeNull();
    fail = false;
    resetBatteryOfferForTest();
    await runWentToBackground(d);
    expect(d.asked).toBe(2);
    expect(d.storage.getItem('jodd.notifications.asked')).toBe('1');
  });

  it('notifications_are_asked_on_the_first_background_run_never_at_launch', () => {
    const app = readFileSync('src/App.svelte', 'utf8');
    expect(app).not.toContain('ai_jobs_request_notifications');
    expect(app).not.toContain('runWentToBackground');
    const offer = readFileSync('src/lib/jobs/batteryOffer.ts', 'utf8');
    expect(offer).toContain("invoke('ai_jobs_request_notifications')");
    // Every place a running dialog lets go of its job asks through the one path.
    for (const file of ['src/lib/components/LessonExtractModal.svelte', 'src/lib/components/StudioModal.svelte']) {
      const src = readFileSync(file, 'utf8');
      const toasts = src.split('showToast(STILL_WORKING').length - 1;
      expect(toasts, `${file}: the "Still working" toast lives in one helper`).toBe(1);
      expect(src).toMatch(/function stillWorkingNotice\(offer = true\)[^}]*showToast\(STILL_WORKING, 4000\);\s*if \(offer\) void runWentToBackground\(\)/);
    }
  });

  it('Studio asks only when it closes, never on a new request while open', () => {
    const src = readFileSync('src/lib/components/StudioModal.svelte', 'utf8');
    // The request effect: a new request lets go of the run without the offer; null is a close.
    expect(src).toMatch(/if \(req === openedFor\) return;[\s\S]{0,200}releaseRun\(req === null\);/);
    expect(src).toMatch(/function releaseRun\(offer = true\)[^}]*stillWorkingNotice\(offer\)/);
    expect(src).toMatch(/function onModalClose\(\) \{\s*releaseRun\(\);/);
    expect(src).toMatch(/onDestroy\(\(\) => \{[\s\S]{0,300}releaseRun\(\);/);
    // Recorded after the dialog moved on: the offer only if it closed.
    expect(src).toContain('stillWorkingNotice(disposed || get(studioRequest) === null)');
  });
});
