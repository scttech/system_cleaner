<script lang="ts">
  import { app, usage, fail, loadUsagePlaces, measureUsage, openUsageFolder, reveal, revealLabel } from "./store.svelte";
  import { api, pickFolders } from "./api";
  import { humanBytes } from "./format";
  import { squarify } from "./treemap";
  import RunProgress from "./RunProgress.svelte";
  import type { UsageEntry } from "./types";

  /** Blocks drawn before the rest are lumped into one. */
  const BLOCKS = 40;
  // Layout units; the map is then sized in percentages so it follows the window.
  const W = 900;
  const H = 420;

  let busy = $derived(app.run !== null);
  let view = $derived(usage.view);

  let blocks = $derived.by(() => {
    const entries = (view?.entries ?? []).filter((e) => e.bytes > 0);
    const shown: { entry: UsageEntry | null; name: string; bytes: number }[] = entries
      .slice(0, BLOCKS)
      .map((e) => ({ entry: e, name: e.name, bytes: e.bytes }));
    const rest = entries.slice(BLOCKS);
    if (rest.length) {
      shown.push({ entry: null, name: `${rest.length} more items`, bytes: rest.reduce((s, e) => s + e.bytes, 0) });
    }
    shown.sort((a, b) => b.bytes - a.bytes);
    const rects = squarify(shown.map((s) => s.bytes), W, H);
    return shown.map((s, i) => ({ ...s, rect: rects[i] }));
  });

  function share(bytes: number): number {
    return view && view.bytes > 0 ? (bytes / view.bytes) * 100 : 0;
  }
  async function openApps() {
    try {
      await api.openInstalledApps();
    } catch (e) {
      fail(e);
    }
  }
  let copied = $state("");
  async function copy(command: string) {
    copied = await navigator.clipboard.writeText(command).then(
      () => command,
      () => "",
    );
  }
  async function choose() {
    const [folder] = await pickFolders(false);
    if (folder) await measureUsage(folder);
  }

  $effect(() => {
    loadUsagePlaces();
  });
</script>

<h1>Disk space</h1>
<p class="muted">See what is taking up room. This screen only looks: it never changes or deletes anything.</p>

<div class="row" style="margin:1rem 0">
  {#each usage.places as p}
    <button class="btn" onclick={() => measureUsage(p)} disabled={busy}>{p}</button>
  {/each}
  <button class="btn primary" onclick={choose} disabled={busy}>Choose a folder…</button>
</div>

<RunProgress />

{#if view && !busy}
  {#if usage.explanation && (usage.explanation.drive || usage.explanation.findings.length)}
    {@const ex = usage.explanation}
    <section class="card">
      <h2 style="margin-top:0">What is using your space</h2>
      {#if ex.drive}
        <p>{humanBytes(ex.drive.used)} of {humanBytes(ex.drive.total)} is used, and {humanBytes(ex.drive.free)} is free. {humanBytes(ex.drive.unseen)} of the used space could not be seen (restore points and protected system folders).</p>
      {/if}
      <p class="small muted">Commands are for you to run in a terminal. Tidy does not run them, and what they remove does not go to the Recycle Bin.</p>
      {#each ex.findings as f (f.id)}
        <div style="margin:.7rem 0">
          <strong>{humanBytes(f.bytes)} · {f.title}</strong>
          <button class="link small" aria-label="{revealLabel()}: {f.title}" onclick={() => reveal(() => api.revealUsage(f.id))}>{revealLabel()}</button>
          <div class="small">{f.advice}</div>
          {#if f.link === "installed_apps"}
            <button class="link small" onclick={openApps}>Open installed apps in Windows Settings</button>
          {:else if f.link === "system_cleanup"}
            {#if app.settings?.system_cleanup}
              <button class="link small" onclick={() => (app.view = "system")}>Go to System cleanup</button>
            {:else}
              <button class="link small" onclick={() => (app.view = "settings")}>Turn on System cleanup in Settings, under Advanced</button>
            {/if}
          {/if}
          <div class="small muted mono">{f.path}</div>
          {#if f.parts.length}
            <details class="small">
              <summary>What's inside</summary>
              <ul>
                {#each f.parts as p (p.name)}<li>{humanBytes(p.bytes)} · <span class="mono">{p.name}</span></li>{/each}
              </ul>
            </details>
          {/if}
          {#each f.commands as c (c.run)}
            <div class="small">
              <code>{c.run}</code>
              <button class="link small" aria-label="Copy command: {c.run}" onclick={() => copy(c.run)}>{copied === c.run ? "Copied" : "Copy"}</button>
              <span class="muted">{c.does}</span>
            </div>
          {/each}
        </div>
      {/each}
    </section>
  {/if}

  <nav aria-label="Folder path" class="row crumbs">
    {#each view.crumbs as c, i}
      {#if i > 0}<span class="muted" aria-hidden="true">›</span>{/if}
      {#if c.id === view.id}
        <strong aria-current="page">{c.name}</strong>
      {:else}
        <button class="link" onclick={() => openUsageFolder(c.id)}>{c.name}</button>
      {/if}
    {/each}
  </nav>
  <div class="row between">
    <p><strong>{humanBytes(view.bytes)}</strong> in {view.files.toLocaleString()} files.</p>
    <button class="btn" onclick={() => reveal(() => api.revealUsage(view!.id))}>{revealLabel()}</button>
  </div>

  {#if blocks.length === 0}
    <section class="card"><p class="muted">This folder is empty.</p></section>
  {:else}
    <!-- The table below carries the same information for keyboard and screen reader users. -->
    <div class="treemap" aria-hidden="true">
      {#each blocks as b (b.entry?.id ?? "rest")}
        {@const style = `left:${(b.rect.x / W) * 100}%;top:${(b.rect.y / H) * 100}%;width:${(b.rect.w / W) * 100}%;height:${(b.rect.h / H) * 100}%`}
        {@const roomy = b.rect.w > 70 && b.rect.h > 36}
        {@const tip = `${b.name}: ${humanBytes(b.bytes)}`}
        {#if b.entry?.kind === "folder"}
          <button class="block folder" {style} title={tip} tabindex="-1" onclick={() => openUsageFolder(b.entry!.id)}>
            {#if roomy}<span class="name">{b.name}</span><span>{humanBytes(b.bytes)}</span>{/if}
          </button>
        {:else}
          <div class="block" {style} title={tip}>
            {#if roomy}<span class="name">{b.name}</span><span>{humanBytes(b.bytes)}</span>{/if}
          </div>
        {/if}
      {/each}
    </div>
    <p class="small muted">Bigger blocks take more space. Click a coloured block to look inside that folder.</p>

    <table>
      <thead><tr><th scope="col">Name</th><th scope="col">Size</th><th scope="col">Share</th><th scope="col">Files</th><th scope="col"><span class="sr-only">Actions</span></th></tr></thead>
      <tbody>
        {#each view.entries.slice(0, 100) as e (e.id)}
          <tr>
            <td class="wide">
              {#if e.kind === "folder"}
                <button class="link" onclick={() => openUsageFolder(e.id)}>📁 {e.name}</button>
              {:else}
                <span class:muted={e.kind === "small_files"}>{e.name}</span>
              {/if}
            </td>
            <td>{humanBytes(e.bytes)}</td>
            <td>
              <span class="bar" aria-hidden="true"><span style="width:{share(e.bytes)}%"></span></span>
              <span class="small">{share(e.bytes).toFixed(0)}%</span>
            </td>
            <td>{e.files.toLocaleString()}</td>
            <td class="act">
              {#if e.kind !== "small_files"}
                <button class="link small" aria-label="{revealLabel()}: {e.name}" onclick={() => reveal(() => api.revealUsage(e.id))}>{revealLabel()}</button>
              {/if}
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
    {#if view.entries.length > 100}<p class="small muted">Showing the 100 largest of {view.entries.length.toLocaleString()} items.</p>{/if}
  {/if}

  {#if usage.largest.length}
    <details style="margin-top:1.2rem">
      <summary>Largest files in {view.crumbs[0].name}</summary>
      <table>
        <thead><tr><th scope="col">File</th><th scope="col">Size</th><th scope="col"><span class="sr-only">Actions</span></th></tr></thead>
        <tbody>
          {#each usage.largest as f}
            <tr>
              <td class="wide"><button class="link mono" title="Show its folder" onclick={() => openUsageFolder(f.folder_id)}>{f.path}</button></td>
              <td>{humanBytes(f.bytes)}</td>
              <td class="act"><button class="link small" aria-label="{revealLabel()}: {f.path}" onclick={() => reveal(() => api.revealUsage(f.id))}>{revealLabel()}</button></td>
            </tr>
          {/each}
        </tbody>
      </table>
    </details>
  {/if}

  {#if view.skipped > 0}
    <p class="small muted">{view.skipped.toLocaleString()} links or folders that need more permission were not counted, so the total can be less than the space used on the drive.</p>
  {/if}
{/if}

<style>
  .crumbs { gap: .4rem; margin-top: .8rem; }
  .treemap { position: relative; width: 100%; height: 420px; margin-top: .4rem; }
  .block {
    position: absolute; display: flex; flex-direction: column; overflow: hidden; margin: 0; padding: .2rem .35rem;
    border: 1px solid var(--border); background: var(--panel); color: var(--text);
    font: inherit; font-size: .8rem; text-align: left; align-items: flex-start;
  }
  .block.folder { background: var(--accent-soft); border-color: var(--accent); cursor: pointer; }
  .block.folder:hover { outline: 2px solid var(--focus); z-index: 1; }
  .block .name { font-weight: 600; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; max-width: 100%; }
  td.wide { width: 100%; word-break: break-all; }
  td button.link { text-align: left; }
  td.act { white-space: nowrap; }
  .bar { display: inline-block; width: 6rem; height: .5rem; background: var(--border); border-radius: 4px; overflow: hidden; margin-right: .4rem; }
  .bar span { display: block; height: 100%; background: var(--accent); }
</style>
