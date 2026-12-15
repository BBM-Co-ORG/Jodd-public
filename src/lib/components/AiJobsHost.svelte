<script lang="ts">
  // The AI jobs page, mounted once for the whole app (App.svelte) like
  // OrganizeHost: the AI menu's popover or sheet closes on the same tap that
  // opens it, and the page must outlive both. The Android battery offer lives
  // here too: it shows after the dialog that started the run has closed. So
  // does the question asked when closing or quitting with jobs left.
  import AiJobsModal from './AiJobsModal.svelte';
  import BatteryOffer from './BatteryOffer.svelte';
  import QuitWithJobs from './QuitWithJobs.svelte';
  import { aiJobsOpen } from '../stores/aiJobs';
  import { batteryOfferOpen } from '../jobs/batteryOffer';
</script>

{#if $aiJobsOpen}
  <AiJobsModal onClose={() => aiJobsOpen.set(false)} />
{/if}
{#if $batteryOfferOpen}
  <BatteryOffer onClose={() => batteryOfferOpen.set(false)} />
{/if}
<QuitWithJobs />
