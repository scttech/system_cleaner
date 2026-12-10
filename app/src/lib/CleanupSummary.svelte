<script lang="ts">
  import { fail } from "./store.svelte";
  import { api } from "./api";
  import { dateText, humanBytes } from "./format";
  import type { Summary } from "./types";

  let summary = $state<Summary | null>(null);

  $effect(() => {
    api
      .cleanupSummary()
      .then((s) => (summary = s))
      .catch(fail);
  });

  let largest = $derived(Math.max(1, ...(summary?.months ?? []).map((m) => m.totals.deleted_bytes)));

  function monthName(month: string): string {
    const [y, m] = month.split("-").map(Number);
    return new Date(y, m - 1, 1).toLocaleDateString(undefined, { year: "numeric", month: "long" });
  }
  function count(n: number): string {
    return `${n.toLocaleString()} item${n === 1 ? "" : "s"}`;
  }
</script>

{#if summary}
  <h2>Cleanup summary</h2>
  {#if !summary.since}
    <p class="muted">Nothing has been cleaned up yet. Once you clean something, the totals appear here.</p>
  {:else}
    <p class="small muted">Since {dateText(Date.parse(summary.since) / 1000)}.</p>
    <div class="cards">
      <section class="card">
        <div class="size">{humanBytes(summary.all_time.deleted_bytes)}</div>
        <div>freed</div>
        <div class="small muted">{count(summary.all_time.deleted_items)} deleted permanently</div>
      </section>
      <section class="card">
        <div class="size">{humanBytes(summary.all_time.trashed_bytes)}</div>
        <div>moved to the Trash</div>
        <div class="small muted">{count(summary.all_time.trashed_items)}; frees space once the Trash is emptied</div>
      </section>
    </div>
    <table style="margin-top:.8rem">
      <thead><tr><th scope="col">Month</th><th scope="col">Freed</th><th scope="col">Moved to Trash</th></tr></thead>
      <tbody>
        {#each summary.months as m (m.month)}
          <tr>
            <td>{monthName(m.month)}</td>
            <td>
              <span class="bar" aria-hidden="true"><span style="width:{(m.totals.deleted_bytes / largest) * 100}%"></span></span>
              {humanBytes(m.totals.deleted_bytes)}
            </td>
            <td>{humanBytes(m.totals.trashed_bytes)}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
{/if}

<style>
  .bar { display: inline-block; width: 10rem; height: .6rem; background: var(--border); border-radius: 4px; overflow: hidden; margin-right: .5rem; }
  .bar span { display: block; height: 100%; background: var(--accent); }
</style>
