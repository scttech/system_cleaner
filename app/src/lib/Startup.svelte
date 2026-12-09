<script lang="ts">
  import { fail } from "./store.svelte";
  import { api } from "./api";
  import type { StartupEntry } from "./types";
  import Modal from "./Modal.svelte";

  let entries = $state<StartupEntry[] | null>(null);
  let pending = $state<{ entry: StartupEntry; enable: boolean } | null>(null);
  let message = $state("");

  async function load() {
    try {
      entries = await api.listStartup();
    } catch (e) {
      entries = [];
      fail(e);
    }
  }
  $effect(() => {
    load();
  });
  async function apply() {
    if (!pending) return;
    const { entry, enable } = pending;
    pending = null;
    try {
      await api.setStartup(entry.id, enable);
      message = `${entry.name} will ${enable ? "now" : "no longer"} start when you sign in. You can undo this from History.`;
    } catch (e) {
      fail(e);
    }
    await load();
  }
  let on = $derived(entries?.filter((e) => e.enabled).length ?? 0);
</script>

<h1>Startup</h1>
<p class="muted">Programs that start by themselves when you sign in. Turning one off only stops it launching at sign-in: the program stays installed and you can turn it back on at any time. Tidy never deletes startup entries.</p>

{#if message}<p class="notice" role="status">{message}</p>{/if}

{#if entries === null}
  <p>Loading…</p>
{:else if entries.length === 0}
  <p>No startup entries were found.</p>
{:else}
  <p class="small muted">{entries.length} entries, {on} turned on.</p>
  <table>
    <thead><tr><th scope="col">Program</th><th scope="col">Starts</th></tr></thead>
    <tbody>
      {#each entries as e (e.id)}
        <tr>
          <td>
            <strong>{e.name}</strong>
            {#if e.scope === "machine"}<span class="badge neutral">All users</span>{/if}
            <div class="mono muted">{e.command || "(unknown)"}</div>
            {#if !e.can_toggle}<div class="small muted">Applies to every user, so changing it needs administrator rights. Tidy leaves it alone.</div>{/if}
          </td>
          <td>
            <button
              class="switch"
              role="switch"
              aria-checked={e.enabled}
              aria-label="{e.name} starts at sign-in"
              disabled={!e.can_toggle}
              onclick={() => (pending = { entry: e, enable: !e.enabled })}
            ></button>
          </td>
        </tr>
      {/each}
    </tbody>
  </table>
{/if}

<Modal open={pending !== null} title={pending?.enable ? "Turn on at sign-in?" : "Turn off at sign-in?"} onclose={() => (pending = null)}>
  {#if pending}
    <p><strong>{pending.entry.name}</strong> will {pending.enable ? "start" : "no longer start"} automatically when you sign in.</p>
    <p class="small muted">This is reversible and is recorded in History.</p>
  {/if}
  {#snippet actions()}
    <button class="btn" onclick={() => (pending = null)}>Cancel</button>
    <button class="btn primary" onclick={apply}>{pending?.enable ? "Turn on" : "Turn off"}</button>
  {/snippet}
</Modal>
