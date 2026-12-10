<script lang="ts">
  import { app, cancelRun } from "./store.svelte";
  import { humanBytes, shortenPath } from "./format";

  const titles: Record<string, string> = {
    scan: "Scanning your system",
    clean: "Cleaning",
    "dupes-find": "Looking for duplicate files",
    "dupes-remove": "Moving duplicates to the Trash",
    usage: "Measuring disk space",
    "old-find": "Looking for old files",
    "old-remove": "Moving files to the Trash",
  };
  const phases: Record<string, string> = {
    "dupes:size": "Reading folders",
    "dupes:partial": "Comparing file edges",
    "dupes:full": "Verifying contents",
  };
  let run = $derived(app.run);
</script>

{#if run}
  <section class="card" aria-live="polite">
    <h2 style="margin-top:0">{titles[run.kind]}…</h2>
    <progress aria-label="Working"></progress>
    <p>
      {#if run.kind === "clean" || run.kind === "dupes-remove" || run.kind === "old-remove"}
        {run.filesSeen} items processed, {humanBytes(run.bytes)} freed so far.
      {:else if run.kind === "usage"}
        {run.filesSeen.toLocaleString()} files measured, {humanBytes(run.bytes)} so far.
      {:else if run.kind === "scan"}
        {run.filesSeen.toLocaleString()} files checked, {humanBytes(run.bytes)} found{run.phase ? ` (${run.phase})` : ""}.
      {:else if run.kind === "old-find"}
        {run.filesSeen.toLocaleString()} old files found, {humanBytes(run.bytes)} so far.
      {:else}
        {phases[run.phase] ?? "Working"}: {run.filesSeen.toLocaleString()} files.
      {/if}
    </p>
    <p class="mono muted">{shortenPath(run.currentPath, 90)}</p>
    <button class="btn" onclick={cancelRun} disabled={run.cancelling}>
      {run.cancelling ? "Cancelling…" : "Cancel"}
    </button>
  </section>
{/if}
