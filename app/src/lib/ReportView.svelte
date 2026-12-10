<script lang="ts">
  import type { CleanReport, Outcome } from "./types";
  import { humanBytes, outcomeReason, pathText, shortenPath } from "./format";
  let { report }: { report: CleanReport } = $props();

  let counts = $derived.by(() => {
    const c: Partial<Record<Outcome["status"], number>> = {};
    for (const i of report.items) c[i.outcome.status] = (c[i.outcome.status] ?? 0) + 1;
    return c;
  });
  let freed = $derived(report.items.reduce((s, i) => s + i.freed, 0));
  let would = $derived(report.items.filter((i) => i.outcome.status === "would_clean").reduce((s, i) => s + i.bytes, 0));
  let left = $derived(report.items.filter((i) => i.outcome.status !== "done" && i.outcome.status !== "would_clean"));
  const names: Record<Exclude<Outcome["status"], "done" | "would_clean">, string> = {
    skipped_in_use: "in use by another program",
    gone: "already gone",
    no_longer_eligible: "no longer qualified",
    refused_by_safety: "refused by the safety checks",
    error: "failed",
  };
  // Always says why: the category, plus the detail when the core gave one.
  function why(o: Outcome): string {
    if (o.status === "done" || o.status === "would_clean") return "";
    const detail = outcomeReason(o);
    return detail ? `${names[o.status]}: ${detail}` : names[o.status];
  }
</script>

<section class="card" aria-live="polite">
  {#if report.dry_run}
    <h2 style="margin-top:0">Preview complete: nothing was changed</h2>
    <p>{counts.would_clean ?? 0} of {report.items.length} items would be removed, freeing {humanBytes(would)}.</p>
  {:else}
    <h2 style="margin-top:0">{report.cancelled ? "Stopped early" : "Done"}</h2>
    <p>
      Removed {counts.done ?? 0} of {report.items.length} items, freeing <strong>{humanBytes(freed)}</strong>.
    </p>
  {/if}
  {#if left.length}
    <p class="muted">
      Left alone:
      {Object.entries(names)
        .filter(([k]) => counts[k as keyof typeof names])
        .map(([k, label]) => `${counts[k as keyof typeof names]} ${label}`)
        .join(", ")}.
    </p>
    <details>
      <summary>Why were some items left alone?</summary>
      <ul class="small">
        {#each left.slice(0, 50) as i}
          <li><span class="mono">{shortenPath(pathText(i.path), 80)}</span> — {why(i.outcome)}</li>
        {/each}
      </ul>
      {#if left.length > 50}<p class="small muted">…and {left.length - 50} more.</p>{/if}
    </details>
  {/if}
  {#if report.cancelled}<p class="notice">The run was cancelled before it finished.</p>{/if}
</section>
