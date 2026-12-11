<script lang="ts">
  import { onMount } from "svelte";
  import { app } from "./store.svelte";
  import { api } from "./api";
  import { humanBytes } from "./format";
  import type { ScanSummary } from "./types";

  let last = $state<ScanSummary | null>(null);
  onMount(async () => {
    try {
      last = (await api.scheduleStatus()).last_scan;
    } catch {
      // Only a reminder; the dashboard works without it.
    }
  });
</script>

<!-- A scan done just now is more useful than an older scheduled one. -->
{#if last && !app.scan && !app.run}
  <section class="card">
    <p style="margin:0">
      Your last scheduled scan, on {new Date(last.ts).toLocaleString()}, found
      <strong>{humanBytes(last.total_bytes)}</strong> to clean up. Scan again to review it.
    </p>
    {#if last.issues?.length}
      <p class="small" style="margin-bottom:0">It also found:</p>
      <ul class="small">
        {#each last.issues as i}
          <li>{i.title}{i.details.length ? `: ${i.details.join("; ")}` : ""}. <span class="muted">{i.advice}</span></li>
        {/each}
      </ul>
    {/if}
    {#if last.email.status === "failed"}
      <p class="warn small">The report could not be emailed: {last.email.reason}</p>
    {/if}
  </section>
{/if}
