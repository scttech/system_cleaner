<script lang="ts">
  import { SvelteSet } from "svelte/reactivity";
  import { app, dupes, dupePicked, dupeKey, dupeSavings, findDupes, removeDupes, suggestDupes, reveal, revealLabel } from "./store.svelte";
  import { api, pickFolders } from "./api";
  import { dateText, humanBytes, pathText } from "./format";
  import Modal from "./Modal.svelte";
  import RunProgress from "./RunProgress.svelte";
  import ReportView from "./ReportView.svelte";
  import FilePreview from "./FilePreview.svelte";
  import { GROUP_SORTS, listGroups, type GroupSort } from "./listing";

  const SIZES = [
    { label: "100 KB", v: 100 * 1024 },
    { label: "1 MB", v: 1024 * 1024 },
    { label: "10 MB", v: 10 * 1024 * 1024 },
    { label: "100 MB", v: 100 * 1024 * 1024 },
  ];
  let confirm = $state(false);
  let showReport = $state(false);
  let busy = $derived(app.run !== null);
  let sav = $derived(dupeSavings());
  let result = $derived(dupes.result);
  const GROUPS = 100;
  let query = $state("");
  let sort = $state<GroupSort>("space");
  /** The groups to show, as their real indices. */
  let listed = $derived(listGroups(result?.groups ?? [], query, sort));
  let onScreen = $derived(listed.slice(0, GROUPS));
  /** Ticked files in groups that are not on screen. They are still moved, so say so. */
  let hidden = $derived.by(() => {
    const visible = new Set(onScreen);
    return [...dupePicked].filter((k) => !visible.has(Number(k.split(":")[0]))).length;
  });

  async function add() {
    const picked = await pickFolders(true);
    for (const p of picked) if (!dupes.roots.includes(p)) dupes.roots.push(p);
  }
  /** The last unticked copy in a group cannot be ticked: one copy always stays. */
  function lastLeft(g: number, f: number): boolean {
    const files = result?.groups[g].files ?? [];
    const ticked = files.filter((_, i) => dupePicked.has(dupeKey(g, i))).length;
    return !dupePicked.has(dupeKey(g, f)) && ticked >= files.length - 1;
  }
  function toggle(g: number, f: number, on: boolean) {
    const k = dupeKey(g, f);
    if (on) dupePicked.add(k);
    else dupePicked.delete(k);
  }
  async function go(dry: boolean) {
    confirm = false;
    showReport = true;
    await removeDupes(dry);
  }
  /** Groups that are expanded, by content hash: their previews are loaded. */
  const opened = new SvelteSet<string>();
  function setOpen(hash: string, open: boolean) {
    if (open) opened.add(hash);
    else opened.delete(hash);
  }
  async function search() {
    showReport = false;
    opened.clear();
    await findDupes();
  }
</script>

<h1>Duplicate files</h1>
<p class="muted">Finds files with identical contents. Tidy never chooses for you: you pick which copies to remove, at least one copy of every file always stays, and removed copies go to the Trash.</p>

<p class="muted small">App data, <span class="mono">node_modules</span> and folders starting with a dot are skipped, because programs keep copies there on purpose. To search one anyway, add it as its own folder.</p>

<fieldset disabled={busy}>
  <legend>Where to look</legend>
  {#if dupes.roots.length === 0}<p class="muted">No folders chosen yet.</p>{/if}
  <ul>
    {#each dupes.roots as r, i}
      <li class="row"><span class="mono grow">{r}</span><button class="link" onclick={() => dupes.roots.splice(i, 1)}>Remove</button></li>
    {/each}
  </ul>
  <div class="row">
    <button class="btn" onclick={add}>Add folder…</button>
    <label>Ignore files smaller than
      <select bind:value={dupes.minSize}>{#each SIZES as s}<option value={s.v}>{s.label}</option>{/each}</select>
    </label>
    <button class="btn primary" onclick={search} disabled={dupes.roots.length === 0}>Search</button>
  </div>
</fieldset>

<RunProgress />

{#if showReport && dupes.report && !busy}
  <ReportView report={dupes.report} />
  <button class="btn" onclick={search}>Search again</button>
{:else if result && !busy}
  {#if result.groups.length === 0}
    <section class="card"><h2 style="margin-top:0">No duplicates found</h2><p class="muted">{result.files_examined.toLocaleString()} files examined.</p></section>
  {:else}
    <section class="card">
      <div class="row between">
        <div><strong>{result.groups.length.toLocaleString()} groups</strong> of identical files. Up to <strong>{humanBytes(result.groups.reduce((s, g) => s + g.bytes_each * (g.files.length - 1), 0))}</strong> could be reclaimed.</div>
      </div>
      <div class="row" style="margin-top:.6rem">
        <span class="muted small">Suggest which copies to remove, keeping the:</span>
        <button class="btn" onclick={() => suggestDupes("oldest")}>Oldest</button>
        <button class="btn" onclick={() => suggestDupes("newest")}>Newest</button>
        <button class="btn" onclick={() => suggestDupes("shortest")}>Shortest path</button>
        <button class="btn" onclick={() => dupePicked.clear()}>Clear</button>
      </div>
      <p class="small muted">Suggestions only tick boxes for you to review; nothing is removed until you confirm.</p>
    </section>

    <div class="row" role="search">
      <input class="grow" type="search" bind:value={query} placeholder="Search file names and folders" aria-label="Search file names and folders" />
      <label>Sort
        <select bind:value={sort}>{#each Object.entries(GROUP_SORTS) as [v, label]}<option value={v}>{label}</option>{/each}</select>
      </label>
    </div>
    {#if query.trim()}
      <p class="small muted" aria-live="polite">{listed.length === 0 ? "Nothing matches your search." : `${listed.length.toLocaleString()} groups match.`}</p>
    {/if}

    {#each onScreen as gi (result.groups[gi].hash)}
      {@const g = result.groups[gi]}
      <details class="cat" open={opened.has(g.hash)} ontoggle={(e) => setOpen(g.hash, e.currentTarget.open)}>
        <summary>
          <span class="grow"><strong>{g.files.length} copies</strong> of a {humanBytes(g.bytes_each)} file</span>
          <span class="muted small">{humanBytes(g.bytes_each * (g.files.length - 1))} reclaimable</span>
        </summary>
        <div class="items">
          <FilePreview group={gi} open={opened.has(g.hash)} />
          {#each g.files as f, fi}
            <div class="item">
              <label class="item grow">
                <input type="checkbox" checked={dupePicked.has(dupeKey(gi, fi))} disabled={lastLeft(gi, fi)} onchange={(e) => toggle(gi, fi, e.currentTarget.checked)} />
                <span class="mono">{pathText(f.path)}</span>
                <span class="small muted">{dateText(f.modified_unix)}</span>
              </label>
              <button class="link small" aria-label="{revealLabel()}: {pathText(f.path)}" onclick={() => reveal(() => api.revealDupe(gi, fi))}>{revealLabel()}</button>
            </div>
          {/each}
          <p class="small muted">Tick the copies to remove. The last unticked copy is locked so one always stays.</p>
        </div>
      </details>
    {/each}
    {#if listed.length > GROUPS}<p class="muted small">Showing the first {GROUPS} of {listed.length.toLocaleString()} groups. Search to narrow them down.</p>{/if}

    <div class="sticky">
      <span aria-live="polite">
        {sav.files} files selected, {humanBytes(sav.bytes)}
        {#if hidden > 0}<span class="muted small">({hidden.toLocaleString()} not shown)</span>{/if}
      </span>
      <button class="btn primary" disabled={sav.files === 0} onclick={() => (confirm = true)}>Move to Trash…</button>
    </div>
  {/if}
{/if}

<Modal open={confirm} title="Move the selected duplicates to the Trash?" onclose={() => (confirm = false)}>
  <p><strong>{sav.files} files</strong> ({humanBytes(sav.bytes)}) will be moved to the Trash / Recycle Bin. One copy of each stays where it is.</p>
  {#if hidden > 0}<p class="warn small">This includes {hidden.toLocaleString()} ticked files that are not shown on screen right now.</p>{/if}
  <p class="small muted">Before moving each file Tidy checks again that the file you keep still exists and is identical, and that the file being removed has not changed.</p>
  {#snippet actions()}
    <button class="btn" onclick={() => (confirm = false)}>Cancel</button>
    <button class="btn" onclick={() => go(true)}>Preview only</button>
    <button class="btn danger" onclick={() => go(false)}>Move to Trash</button>
  {/snippet}
</Modal>
