<script lang="ts">
  // The battery offer (spec 2026-12-14 §7.2), shown once, the first time a
  // running AI dialog closes on Android while Jodd is not exempt from battery
  // optimization (`runWentToBackground`). Mounted app-wide in AiJobsHost.
  import { invoke } from '@tauri-apps/api/core';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import { BATTERY_OFFER_DECLINE, BATTERY_OFFER_OPEN, BATTERY_OFFER_TEXT } from '../jobs/batteryOffer';

  let { onClose }: { onClose: () => void } = $props();

  function openSettings() {
    onClose();
    invoke('ai_jobs_open_battery_settings').catch((e) => console.warn('opening the battery settings failed', e));
  }
</script>

<ConfirmDialog
  title="Battery"
  message={BATTERY_OFFER_TEXT}
  confirmLabel={BATTERY_OFFER_OPEN}
  cancelLabel={BATTERY_OFFER_DECLINE}
  onConfirm={openSettings}
  onCancel={onClose}
/>
