<script lang="ts">
  import type { CleanReport } from "./types";
  import { humanBytes, outcomeKind, outcomeReason, pathText, shortenPath } from "./format";
  let { report }: { report: CleanReport } = $props();

  let counts = $derived.by(() => {
    const c: Record<string, number> = {};
    for (const i of report.items) c[outcomeKind(i.outcome)] = (c[outcomeKind(i.outcome)] ?? 0) + 1;
    return c;
  });
  let freed = $derived(report.items.reduce((s, i) => s + i.freed, 0));
  let would = $derived(report.items.filter((i) => outcomeKind(i.outcome) === "WouldClean").reduce((s, i) => s + i.bytes, 0));
  let left = $derived(report.items.filter((i) => !["Done", "WouldClean"].includes(outcomeKind(i.outcome))));
  const names: Record<string, string> = {
    SkippedInUse: "in use by another program",
    Gone: "already gone",
    NoLongerEligible: "no longer qualified",
    RefusedBySafety: "refused by the safety checks",
    Error: "failed",
  };
</script>

<section class="card" aria-live="polite">
  {#if report.dry_run}
    <h2 style="margin-top:0">Preview complete: nothing was changed</h2>
    <p>{counts.WouldClean ?? 0} of {report.items.length} items would be removed, freeing {humanBytes(would)}.</p>
  {:else}
    <h2 style="margin-top:0">{report.cancelled ? "Stopped early" : "Done"}</h2>
    <p>
      Removed {counts.Done ?? 0} of {report.items.length} items, freeing <strong>{humanBytes(freed)}</strong>.
    </p>
  {/if}
  {#if left.length}
    <p class="muted">
      Left alone:
      {Object.entries(counts)
        .filter(([k]) => names[k])
        .map(([k, n]) => `${n} ${names[k]}`)
        .join(", ")}.
    </p>
    <details>
      <summary>Why were some items left alone?</summary>
      <ul class="small">
        {#each left.slice(0, 50) as i}
          <li><span class="mono">{shortenPath(pathText(i.path), 80)}</span> — {outcomeReason(i.outcome) ?? names[outcomeKind(i.outcome)]}</li>
        {/each}
      </ul>
      {#if left.length > 50}<p class="small muted">…and {left.length - 50} more.</p>{/if}
    </details>
  {/if}
  {#if report.cancelled}<p class="notice">The run was cancelled before it finished.</p>{/if}
</section>
