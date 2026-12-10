<script lang="ts">
  import { app, scanNow, totalSelected } from "./store.svelte";
  import { api } from "./api";
  import { humanBytes, RISK_LABEL, REBUILD_LABEL } from "./format";
  import type { Insights } from "./types";
  import RunProgress from "./RunProgress.svelte";
  import LastScheduledScan from "./LastScheduledScan.svelte";

  let scanning = $derived(app.run?.kind === "scan");
  let cats = $derived((app.scan?.categories ?? []).filter((c) => c.items.length > 0).sort((a, b) => sum(b) - sum(a)));
  let total = $derived(cats.reduce((s, c) => s + sum(c), 0));
  let safeTotal = $derived(cats.filter((c) => c.risk === "safe").reduce((s, c) => s + sum(c), 0));
  function sum(c: { items: { bytes: number }[] }) {
    return c.items.reduce((s, i) => s + i.bytes, 0);
  }

  let insights = $state<Insights | null>(null);
  let loadingInsights = $state(false);
  async function showInsights() {
    loadingInsights = true;
    try {
      insights = await api.insights();
    } catch (e) {
      app.error = String(e);
    } finally {
      loadingInsights = false;
    }
  }
</script>

<h1>Dashboard</h1>
<p class="muted">Find files you can safely clear out. Scanning only looks; nothing is changed until you review and confirm.</p>

{#if !app.run}
  <div class="row" style="margin:1rem 0">
    <button class="btn primary big" onclick={scanNow} disabled={scanning}>
      {app.scan ? "Scan again" : "Scan my system"}
    </button>
  </div>
{/if}
<RunProgress />
<LastScheduledScan />

{#if app.scan && !app.run}
  <section class="card">
    {#if cats.length === 0}
      <h2 style="margin-top:0">Nothing to clean up</h2>
      <p>No cache or temporary files met the age and safety rules.</p>
    {:else}
      <div class="row between">
        <div>
          <div class="size">{humanBytes(total)}</div>
          <div class="muted">can be reclaimed; {humanBytes(safeTotal)} is pre-selected as Safe</div>
        </div>
        <button class="btn primary big" onclick={() => (app.view = "review")}>Review and clean</button>
      </div>
      <p class="small muted">Currently selected: {totalSelected().count.toLocaleString()} items ({humanBytes(totalSelected().bytes)}).</p>
    {/if}
  </section>

  <div class="cards">
    {#each cats as c (c.target_id)}
      <article class="card">
        <div class="row between">
          <h3>{c.label}</h3>
          <span class="badge {c.risk}">{RISK_LABEL[c.risk]}</span>
        </div>
        <div class="size">{humanBytes(sum(c))}</div>
        <div class="muted small">{c.items.length.toLocaleString()} item{c.items.length === 1 ? "" : "s"}</div>
        {#if c.impact && c.impact.rebuild !== "none"}
          <p class="small muted">{REBUILD_LABEL[c.impact.rebuild]}</p>
        {/if}
        {#if c.impact?.warning}<p class="warn small">{c.impact.warning}</p>{/if}
        {#if c.in_use_files > 0}
          <p class="small muted">{c.in_use_files} file{c.in_use_files === 1 ? "" : "s"} ({humanBytes(c.in_use_bytes)}) skipped because a program is using them.</p>
        {/if}
      </article>
    {/each}
  </div>

  {#if app.scan.skipped_targets.length}
    <details style="margin-top:1rem">
      <summary class="muted small">{app.scan.skipped_targets.length} categories were not scanned</summary>
      <ul class="small">
        {#each app.scan.skipped_targets as t}<li><strong>{t.label}</strong>: {t.reason}</li>{/each}
      </ul>
    </details>
  {/if}
{/if}

<h2>System insights</h2>
<p class="muted small">Read-only facts. Tidy does not "optimize" memory or the registry for speed.</p>
{#if !insights}
  <button class="btn" onclick={showInsights} disabled={loadingInsights}>{loadingInsights ? "Checking…" : "Show insights"}</button>
{:else}
  {#if insights.memory}
    <section class="card">
      <h3>Memory</h3>
      <p>{humanBytes(insights.memory.total_bytes - insights.memory.available_bytes)} of {humanBytes(insights.memory.total_bytes)} in use ({insights.memory.used_percent}%), {insights.memory.process_count} processes.</p>
      <p class="muted">{insights.memory.verdict}</p>
      <table>
        <thead><tr><th>Program</th><th>Memory</th><th>Processes</th></tr></thead>
        <tbody>
          {#each insights.memory.top.slice(0, 5) as p}<tr><td>{p.name}</td><td>{humanBytes(p.bytes)}</td><td>{p.processes}</td></tr>{/each}
        </tbody>
      </table>
    </section>
  {/if}
  {#if insights.registry}
    <section class="card">
      <h3>Registry</h3>
      <p>{insights.registry.dangling.length} of {insights.registry.entries_checked} entries point to files that no longer exist.</p>
      <p class="muted small">{insights.registry.note}</p>
    </section>
  {/if}
  {#if insights.shortcuts}
    <section class="card">
      <h3>Shortcuts</h3>
      <p>{insights.shortcuts.broken.length} of {insights.shortcuts.checked} shortcuts point to files that no longer exist.</p>
      <p class="muted small">{insights.shortcuts.note}</p>
    </section>
  {/if}
{/if}
