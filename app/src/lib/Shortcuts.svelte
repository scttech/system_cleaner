<script lang="ts">
  import { SvelteSet } from "svelte/reactivity";
  import { shortcuts, findShortcuts, removeShortcuts, reveal, revealLabel } from "./store.svelte";
  import { api } from "./api";
  import { pathText } from "./format";
  import type { ShortcutLocation } from "./types";
  import Modal from "./Modal.svelte";
  import ReportView from "./ReportView.svelte";

  const PLACES: Record<ShortcutLocation, string> = {
    Desktop: "Desktop",
    StartMenu: "Start Menu",
    Recent: "Recent files list",
  };
  const picked = new SvelteSet<number>();
  let confirm = $state(false);

  let broken = $derived(shortcuts.result?.broken ?? []);
  let removable = $derived(broken.map((_, i) => i).filter((i) => broken[i].removable));
  let groups = $derived(
    (Object.keys(PLACES) as ShortcutLocation[])
      .map((place) => ({ place, items: broken.map((_, i) => i).filter((i) => broken[i].location === place) }))
      .filter((g) => g.items.length > 0),
  );

  async function find() {
    picked.clear();
    await findShortcuts();
  }
  function toggle(i: number, on: boolean) {
    if (on) picked.add(i);
    else picked.delete(i);
  }
  function setGroup(items: number[], on: boolean) {
    for (const i of items) if (broken[i].removable) toggle(i, on);
  }
  async function go(dry: boolean) {
    confirm = false;
    await removeShortcuts([...picked], dry);
    // A real run refreshes the list, so the old positions no longer apply.
    if (!dry) picked.clear();
  }
</script>

<h1>Broken shortcuts</h1>
<p class="muted">Shortcuts that point to something that is no longer there, usually left behind by uninstalled programs. Removing them tidies up your Desktop and menus; it will not free much space or make your PC faster.</p>

<div class="row" style="margin:1rem 0">
  <button class="btn primary" onclick={find} disabled={shortcuts.busy}>
    {shortcuts.busy ? "Working…" : shortcuts.result ? "Check again" : "Find broken shortcuts"}
  </button>
</div>

{#if shortcuts.report}
  <ReportView report={shortcuts.report} />
{/if}

{#if shortcuts.result}
  {#if broken.length === 0}
    <section class="card"><p>No broken shortcuts found ({shortcuts.result.checked.toLocaleString()} checked).</p></section>
  {:else}
    <p aria-live="polite"><strong>{broken.length}</strong> of {shortcuts.result.checked.toLocaleString()} shortcuts are broken. Tick the ones to remove.</p>
    {#each groups as g (g.place)}
      <section class="card">
        <div class="row between">
          <h2 style="margin:0">{PLACES[g.place]} ({g.items.length})</h2>
          <div class="row">
            <button class="link" onclick={() => setGroup(g.items, true)} aria-label="Select all in {PLACES[g.place]}">Select all</button>
            <button class="link" onclick={() => setGroup(g.items, false)} aria-label="Clear {PLACES[g.place]}">Clear</button>
          </div>
        </div>
        {#if g.place === "Recent"}<p class="small muted">This is your history of recently opened files. Windows trims it by itself.</p>{/if}
        {#each g.items as i (i)}
          <label class="item">
            <input type="checkbox" checked={picked.has(i)} disabled={!broken[i].removable} onchange={(e) => toggle(i, e.currentTarget.checked)} />
            <span class="grow">
              <span class="mono">{pathText(broken[i].shortcut)}</span><br />
              <span class="small muted">Points to {broken[i].target}</span>
              {#if !broken[i].removable}<br /><span class="small muted">Tidy can't remove this one: it is shared by all users, or runs at startup.</span>
                <br /><button class="link small" aria-label="{revealLabel()}: {pathText(broken[i].shortcut)}" onclick={(e) => { e.preventDefault(); reveal(() => api.revealShortcut(i)); }}>{revealLabel()}</button>
                <span class="small muted">Delete it there; Windows asks for administrator permission if needed.</span>{/if}
            </span>
          </label>
        {/each}
      </section>
    {/each}

    <div class="sticky">
      <span aria-live="polite">{picked.size} of {removable.length} selected</span>
      <button class="btn primary" disabled={picked.size === 0 || shortcuts.busy} onclick={() => (confirm = true)}>Remove selected…</button>
    </div>
  {/if}
{/if}

<Modal open={confirm} title="Remove the selected shortcuts?" onclose={() => (confirm = false)}>
  <p><strong>{picked.size} shortcut{picked.size === 1 ? "" : "s"}</strong> will be moved to the Recycle Bin, so you can restore them. The programs or files they pointed to are not affected.</p>
  {#snippet actions()}
    <button class="btn" onclick={() => (confirm = false)}>Cancel</button>
    <button class="btn" onclick={() => go(true)}>Preview only</button>
    <button class="btn danger" onclick={() => go(false)}>Move to Recycle Bin</button>
  {/snippet}
</Modal>
