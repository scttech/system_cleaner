<script lang="ts">
  import { SvelteSet } from "svelte/reactivity";
  import { app, fail } from "./store.svelte";
  import { api } from "./api";
  import { humanBytes } from "./format";
  import type { CleanReport, PrivacyItem } from "./types";
  import Modal from "./Modal.svelte";
  import ReportView from "./ReportView.svelte";

  const KINDS = { cookies: "Cookies", history: "Browsing history" };

  let items = $state<PrivacyItem[] | null>(null);
  let report = $state<CleanReport | null>(null);
  let busy = $state(false);
  let confirm = $state(false);
  const picked = new SvelteSet<string>();
  // Browsers that are running with no window, which Tidy can stop.
  let background = $state<string[]>([]);
  let stopping = $state<{ id: string; name: string } | null>(null);

  let browsers = $derived([...new Set(items?.map((i) => i.browser_name) ?? [])]);
  let chosen = $derived(items?.filter((i) => picked.has(i.id) && !i.running) ?? []);
  let bin = $derived(app.info?.os === "windows" ? "Recycle Bin" : "Trash");

  async function load() {
    try {
      items = await api.findPrivacy();
      background = await api.backgroundBrowsers().catch(() => []);
    } catch (e) {
      items = [];
      fail(e);
    }
    for (const id of picked) if (!items.some((i) => i.id === id && !i.running)) picked.delete(id);
  }
  $effect(() => {
    load();
  });

  function toggle(id: string, on: boolean) {
    if (on) picked.add(id);
    else picked.delete(id);
  }
  async function stop() {
    const target = stopping;
    stopping = null;
    if (!target) return;
    busy = true;
    try {
      await api.stopBrowser(target.id);
    } catch (e) {
      fail(e);
    }
    await load();
    busy = false;
  }
  async function go(dry: boolean) {
    confirm = false;
    busy = true;
    report = null;
    try {
      report = await api.clearPrivacy(chosen.map((i) => i.id), dry);
      if (!dry) picked.clear();
    } catch (e) {
      fail(e);
    }
    await load();
    busy = false;
  }
</script>

<h1>Privacy</h1>
<p class="muted">Clear the cookies and browsing history your browsers keep. Nothing is selected until you tick it. Saved passwords, bookmarks and autofill are never touched.</p>

<div class="row" style="margin:1rem 0">
  <button class="btn" onclick={load} disabled={busy}>Check again</button>
</div>

{#if report}
  <ReportView {report} />
  {#if !report.dry_run}<p class="notice">What was cleared is in the {bin}. Empty it to remove it for good.</p>{/if}
{/if}

{#if items === null}
  <p>Looking…</p>
{:else if items.length === 0}
  <section class="card"><p>No browser cookies or history were found.</p></section>
{:else}
  {#each browsers as name (name)}
    {@const mine = items.filter((i) => i.browser_name === name)}
    <section class="card">
      <h2 style="margin-top:0">{name}</h2>
      {#if mine[0].running}
        <p class="small warn">{name} is open. Close it, then press Check again.{mine[0].browser === "edge" ? " Edge can keep running with no window after you close it (background mode). End “Microsoft Edge” in Task Manager, or turn off “Continue running background extensions and apps when Microsoft Edge is closed” and “Startup boost” in Edge’s settings, under System and performance." : ""}</p>
        {#if background.includes(mine[0].browser)}
          <p class="small">{name} has no window open, so nothing can be lost. <button class="link" disabled={busy} onclick={() => (stopping = { id: mine[0].browser, name })}>Stop {name}…</button></p>
        {/if}
      {/if}
      {#each mine as i (i.id)}
        <label class="item">
          <input type="checkbox" checked={picked.has(i.id)} disabled={i.running || busy} onchange={(e) => toggle(i.id, e.currentTarget.checked)} />
          <span class="grow">{KINDS[i.kind]} <span class="muted small">profile {i.profile}</span></span>
          <span class="muted small">{humanBytes(i.bytes)}</span>
        </label>
      {/each}
      {#if mine[0].browser === "firefox"}
        <p class="small muted">Firefox keeps its history in the same file as your bookmarks, so Tidy leaves it alone. Clear it from Firefox's own History menu.</p>
      {/if}
    </section>
  {/each}

  <div class="sticky">
    <span aria-live="polite">{chosen.length} selected</span>
    <button class="btn primary" disabled={chosen.length === 0 || busy} onclick={() => (confirm = true)}>Clear selected…</button>
  </div>
{/if}

<Modal open={stopping !== null} title="Stop {stopping?.name}?" onclose={() => (stopping = null)}>
  <p>{stopping?.name} is running in the background with no window open. Tidy will end it so its cookie and history files are free to clear. You will not lose any open tabs. It starts again the next time you open it.</p>
  {#snippet actions()}
    <button class="btn" onclick={() => (stopping = null)}>Cancel</button>
    <button class="btn danger" onclick={stop}>Stop {stopping?.name}</button>
  {/snippet}
</Modal>

<Modal open={confirm} title="Clear the selected data?" onclose={() => (confirm = false)}>
  <ul>
    {#each chosen as i (i.id)}<li>{i.browser_name}: {KINDS[i.kind].toLowerCase()} <span class="muted small">(profile {i.profile})</span></li>{/each}
  </ul>
  {#if chosen.some((i) => i.kind === "cookies")}<p>Without cookies, <strong>you will be signed out of websites</strong> in that browser.</p>{/if}
  {#if chosen.some((i) => i.kind === "history")}<p>Clearing history also clears the list of downloads and the address bar's suggestions. The downloaded files stay.</p>{/if}
  <p class="small muted">It is moved to the {bin}, so you can restore it until you empty that. If the browser syncs to an account, it may bring the data back.</p>
  {#snippet actions()}
    <button class="btn" onclick={() => (confirm = false)}>Cancel</button>
    <button class="btn" onclick={() => go(true)}>Preview only</button>
    <button class="btn danger" onclick={() => go(false)}>Move to {bin}</button>
  {/snippet}
</Modal>
