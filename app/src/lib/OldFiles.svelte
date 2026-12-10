<script lang="ts">
  import { app, old, oldPicked, findOld, removeOld, reveal, revealLabel } from "./store.svelte";
  import { api, pickFolders } from "./api";
  import { dateText, humanBytes, pathText } from "./format";
  import Modal from "./Modal.svelte";
  import RunProgress from "./RunProgress.svelte";
  import ReportView from "./ReportView.svelte";
  import { OLD_SORTS, listOld, type OldSort } from "./listing";

  const SIZES = [
    { label: "10 MB", v: 10 * 1024 * 1024 },
    { label: "50 MB", v: 50 * 1024 * 1024 },
    { label: "100 MB", v: 100 * 1024 * 1024 },
    { label: "500 MB", v: 500 * 1024 * 1024 },
    { label: "1 GB", v: 1024 * 1024 * 1024 },
  ];
  const AGES = [
    { label: "6 months", days: 182 },
    { label: "1 year", days: 365 },
    { label: "2 years", days: 730 },
    { label: "5 years", days: 1825 },
  ];
  const SHOWN = 300;
  let query = $state("");
  let sort = $state<OldSort>("largest");
  let confirm = $state(false);
  let busy = $derived(app.run !== null);
  let files = $derived(old.result?.files ?? []);
  let listed = $derived(listOld(files, query, sort));
  let onScreen = $derived(listed.slice(0, SHOWN));
  let total = $derived(files.reduce((s, f) => s + f.bytes, 0));
  let pickedBytes = $derived([...oldPicked].reduce((s, i) => s + (files[i]?.bytes ?? 0), 0));
  /** Ticked files that are not on screen. They are still moved, so say so. */
  let hidden = $derived.by(() => {
    const visible = new Set(onScreen);
    return [...oldPicked].filter((i) => !visible.has(i)).length;
  });

  async function add() {
    const picked = await pickFolders(true);
    for (const p of picked) if (!old.roots.includes(p)) old.roots.push(p);
  }
  function toggle(i: number, on: boolean) {
    if (on) oldPicked.add(i);
    else oldPicked.delete(i);
  }
  async function go(dry: boolean) {
    confirm = false;
    await removeOld(dry);
  }
</script>

<h1>Old files</h1>
<p class="muted">Finds large files that have not changed in a long time. Old does not mean unwanted, so nothing is ticked for you, and files you remove go to the Trash.</p>
<p class="muted small">A file counts as old if it has not been modified or newly saved here in that time. You may still open it often. App data, <span class="mono">node_modules</span> and folders starting with a dot are skipped.</p>

<fieldset disabled={busy}>
  <legend>Where to look</legend>
  {#if old.roots.length === 0}<p class="muted">No folders chosen yet. Downloads is a good place to start.</p>{/if}
  <ul>
    {#each old.roots as r, i}
      <li class="row"><span class="mono grow">{r}</span><button class="link" onclick={() => old.roots.splice(i, 1)}>Remove</button></li>
    {/each}
  </ul>
  <div class="row">
    <button class="btn" onclick={add}>Add folder…</button>
    <label>At least
      <select bind:value={old.minSize}>{#each SIZES as s}<option value={s.v}>{s.label}</option>{/each}</select>
    </label>
    <label>Unchanged for
      <select bind:value={old.minAgeDays}>{#each AGES as a}<option value={a.days}>{a.label}</option>{/each}</select>
    </label>
    <button class="btn primary" onclick={findOld} disabled={old.roots.length === 0}>Search</button>
  </div>
</fieldset>

<RunProgress />

{#if old.report && !busy}
  <ReportView report={old.report} />
  <div class="row">
    {#if old.report.dry_run}
      <button class="btn" onclick={() => (old.report = null)}>Back to the list</button>
    {:else}
      <button class="btn" onclick={findOld}>Search again</button>
    {/if}
  </div>
{:else if old.result && !busy}
  {#if files.length === 0}
    <section class="card"><h2 style="margin-top:0">No old files found</h2><p class="muted">Nothing that large has been left unchanged that long.</p></section>
  {:else}
    <p><strong>{files.length.toLocaleString()} files</strong>, {humanBytes(total)} in all.</p>
    <div class="row" role="search">
      <input class="grow" type="search" bind:value={query} placeholder="Search file names and folders" aria-label="Search file names and folders" />
      <label>Sort
        <select bind:value={sort}>{#each Object.entries(OLD_SORTS) as [v, label]}<option value={v}>{label}</option>{/each}</select>
      </label>
    </div>
    {#if query.trim()}
      <p class="small muted" aria-live="polite">{listed.length === 0 ? "Nothing matches your search." : `${listed.length.toLocaleString()} files match.`}</p>
    {/if}

    <section class="card">
      {#each onScreen as i (i)}
        {@const f = files[i]}
        <div class="item">
          <label class="item grow">
            <input type="checkbox" checked={oldPicked.has(i)} onchange={(e) => toggle(i, e.currentTarget.checked)} />
            <span class="mono">{pathText(f.path)}</span>
            <span class="small muted">{dateText(f.changed_unix)}</span>
            <strong class="small">{humanBytes(f.bytes)}</strong>
          </label>
          <button class="link small" aria-label="{revealLabel()}: {pathText(f.path)}" onclick={() => reveal(() => api.revealOld(i))}>{revealLabel()}</button>
        </div>
      {/each}
    </section>
    {#if listed.length > SHOWN}<p class="muted small">Showing the first {SHOWN} of {listed.length.toLocaleString()} files. Search to narrow them down.</p>{/if}

    <div class="sticky">
      <span aria-live="polite">
        {oldPicked.size} files selected, {humanBytes(pickedBytes)}
        {#if hidden > 0}<span class="muted small">({hidden.toLocaleString()} not shown)</span>{/if}
      </span>
      <button class="btn primary" disabled={oldPicked.size === 0} onclick={() => (confirm = true)}>Move to Trash…</button>
    </div>
  {/if}
{/if}

<Modal open={confirm} title="Move the selected files to the Trash?" onclose={() => (confirm = false)}>
  <p><strong>{oldPicked.size} files</strong> ({humanBytes(pickedBytes)}) will be moved to the Trash / Recycle Bin. These may be your only copies.</p>
  {#if hidden > 0}<p class="warn small">This includes {hidden.toLocaleString()} ticked files that are not shown on screen right now.</p>{/if}
  <p class="small muted">The space is freed when you empty the Trash. A file that has changed since the search is left alone.</p>
  {#snippet actions()}
    <button class="btn" onclick={() => (confirm = false)}>Cancel</button>
    <button class="btn" onclick={() => go(true)}>Preview only</button>
    <button class="btn danger" onclick={() => go(false)}>Move to Trash</button>
  {/snippet}
</Modal>
