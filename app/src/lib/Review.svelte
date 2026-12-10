<script lang="ts">
  import { SvelteSet } from "svelte/reactivity";
  import { app, currentSelection, runClean, selectedItems, totalSelected } from "./store.svelte";
  import { api } from "./api";
  import { dateText, humanBytes, pathText, RISK_LABEL, REBUILD_LABEL } from "./format";
  import type { PlanSummary, ScanCategory } from "./types";
  import Modal from "./Modal.svelte";
  import RunProgress from "./RunProgress.svelte";
  import ReportView from "./ReportView.svelte";
  import { ITEM_SORTS, listItems, type ItemSort } from "./listing";

  const PAGE = 200;
  let shown = $state<Record<string, number>>({});
  let confirm = $state<PlanSummary | null>(null);
  let result = $state(false);

  let query = $state("");
  let sort = $state<ItemSort>("largest");
  let searching = $derived(query.trim() !== "");

  let cats = $derived((app.scan?.categories ?? []).filter((c) => c.items.length > 0));
  /** For each category, the items to show, as their real indices. */
  let listed = $derived(new Map(cats.map((c) => [c.target_id, listItems(c.items, query, sort)])));
  let visible = $derived(cats.filter((c) => listed.get(c.target_id)!.length > 0));
  let sel = $derived(totalSelected());
  /** Ticked items the search is hiding. They are still cleaned, so say so. */
  let hidden = $derived(
    searching
      ? sel.count - cats.reduce((n, c) => n + listed.get(c.target_id)!.filter((i) => app.selection[c.target_id]?.has(i)).length, 0)
      : 0,
  );

  /** The category checkbox acts on what is shown: everything, or just the search matches. */
  function toggleAll(c: ScanCategory, on: boolean) {
    const s = (app.selection[c.target_id] ??= new SvelteSet());
    for (const i of listed.get(c.target_id)!) {
      if (on) s.add(i);
      else s.delete(i);
    }
  }
  function toggle(c: ScanCategory, i: number, on: boolean) {
    const s = (app.selection[c.target_id] ??= new SvelteSet());
    if (on) s.add(i);
    else s.delete(i);
  }
  function checkState(c: ScanCategory): "all" | "none" | "some" {
    const shownItems = listed.get(c.target_id)!;
    const n = shownItems.filter((i) => app.selection[c.target_id]?.has(i)).length;
    return n === 0 ? "none" : n === shownItems.length ? "all" : "some";
  }
  async function ask() {
    try {
      confirm = await api.planSummary(currentSelection());
    } catch (e) {
      app.error = String(e);
    }
  }
  async function go(dry: boolean) {
    confirm = null;
    result = false;
    await runClean(dry);
    result = true;
  }
  function indeterminate(node: HTMLInputElement, on: boolean) {
    node.indeterminate = on;
    return { update: (v: boolean) => (node.indeterminate = v) };
  }
</script>

<h1>Review</h1>
<p class="muted">Tick what you want to clear. Safe items are pre-selected; Review and Advanced items never are.</p>

<RunProgress />
{#if result && app.report && !app.run}
  <ReportView report={app.report} />
  <button class="btn" onclick={() => { result = false; app.view = "dashboard"; }}>Back to dashboard</button>
{:else if !app.run}
  {#if cats.length === 0}
    <p>There is nothing to review. Run a scan from the dashboard first.</p>
  {/if}
  {#if cats.length > 0}
    <div class="row" role="search">
      <input class="grow" type="search" bind:value={query} placeholder="Search file names and folders" aria-label="Search file names and folders" />
      <label>Sort
        <select bind:value={sort}>{#each Object.entries(ITEM_SORTS) as [v, label]}<option value={v}>{label}</option>{/each}</select>
      </label>
    </div>
    {#if searching}
      <p class="small muted" aria-live="polite">
        {visible.length === 0 ? "Nothing matches your search." : "Showing matches only. A category's checkbox now ticks just its matches."}
      </p>
    {/if}
  {/if}
  {#each visible as c (c.target_id)}
    {@const s = selectedItems(c)}
    {@const found = listed.get(c.target_id)!}
    <details class="cat">
      <summary>
        <input
          type="checkbox"
          aria-label={searching ? `Select all matches in ${c.label}` : `Select all in ${c.label}`}
          checked={checkState(c) === "all"}
          use:indeterminate={checkState(c) === "some"}
          onclick={(e) => e.stopPropagation()}
          onchange={(e) => toggleAll(c, e.currentTarget.checked)}
        />
        <span class="grow"><strong>{c.label}</strong> <span class="muted small">— {searching ? `${found.length.toLocaleString()} of ${c.items.length.toLocaleString()} items match` : `${c.items.length.toLocaleString()} items`}</span></span>
        <span class="badge {c.risk}">{RISK_LABEL[c.risk]}</span>
        <span class="muted small">{humanBytes(s.bytes)} selected</span>
      </summary>
      <div class="items">
        <p class="muted small">{c.description}</p>
        {#if c.impact}
          <p class="small"><strong>{REBUILD_LABEL[c.impact.rebuild]}.</strong> {c.impact.note}</p>
          {#if c.impact.warning}<p class="warn small"><strong>Warning:</strong> {c.impact.warning}</p>{/if}
        {/if}
        <p class="small muted">{c.mode === "trash" ? "Items are moved to the Trash / Recycle Bin." : "Items are cache files and are deleted permanently."}</p>
        {#each found.slice(0, shown[c.target_id] ?? PAGE) as i (i)}
          <label class="item">
            <input type="checkbox" checked={app.selection[c.target_id]?.has(i) ?? false} onchange={(e) => toggle(c, i, e.currentTarget.checked)} />
            <span class="mono">{pathText(c.items[i].path)}</span>
            <span class="small muted">{dateText(c.items[i].modified_unix)}</span>
            <span class="small">{humanBytes(c.items[i].bytes)}</span>
          </label>
        {/each}
        {#if found.length > (shown[c.target_id] ?? PAGE)}
          <button class="link" onclick={() => (shown[c.target_id] = (shown[c.target_id] ?? PAGE) + PAGE)}>
            Show more ({found.length - (shown[c.target_id] ?? PAGE)} remaining)
          </button>
        {/if}
      </div>
    </details>
  {/each}

  <div class="sticky">
    <span aria-live="polite">
      {sel.count.toLocaleString()} items selected, {humanBytes(sel.bytes)}
      {#if hidden > 0}<span class="muted small">({hidden.toLocaleString()} hidden by your search)</span>{/if}
    </span>
    <button class="btn primary" disabled={sel.count === 0} onclick={ask}>Clean selected…</button>
  </div>
{/if}

<Modal open={confirm !== null} title="Clean the selected items?" onclose={() => (confirm = null)}>
  {#if confirm}
    <p><strong>{confirm.items.toLocaleString()} items</strong> ({humanBytes(confirm.bytes)}) will be removed.</p>
    {#if hidden > 0}<p class="warn small">This includes {hidden.toLocaleString()} ticked items that your search is hiding.</p>{/if}
    <ul>
      {#if confirm.trash_items}<li>{confirm.trash_items.toLocaleString()} will be moved to the Trash / Recycle Bin, so you can restore them.</li>{/if}
      {#if confirm.permanent_items}<li>{confirm.permanent_items.toLocaleString()} are cache files and will be <strong>deleted permanently</strong>; apps rebuild them as needed.</li>{/if}
    </ul>
    {#each confirm.warnings as w}<p class="warn small">{w}</p>{/each}
    <p class="small muted">Files in use by a program are skipped. Every action is written to the audit log. Tidy is provided "AS IS" with no warranty; you are responsible for what you choose to remove.</p>
  {/if}
  {#snippet actions()}
    <button class="btn" onclick={() => (confirm = null)}>Cancel</button>
    <button class="btn" onclick={() => go(true)}>Preview only</button>
    <button class="btn danger" onclick={() => go(false)}>Clean now</button>
  {/snippet}
</Modal>
