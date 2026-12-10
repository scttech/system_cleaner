<script lang="ts">
  import { fail } from "./store.svelte";
  import { api } from "./api";
  import type { Change, UndoReply } from "./types";
  import Modal from "./Modal.svelte";
  import CleanupSummary from "./CleanupSummary.svelte";

  let changes = $state<Change[] | null>(null);
  let target = $state<Change | null>(null);
  let preview = $state<UndoReply | null>(null);
  let outcome = $state<UndoReply | null>(null);

  async function load() {
    try {
      changes = (await api.history()).slice().reverse();
    } catch (e) {
      changes = [];
      fail(e);
    }
  }
  $effect(() => {
    load();
  });
  async function ask(c: Change) {
    outcome = null;
    target = c;
    try {
      preview = await api.undo(c.id, true);
    } catch (e) {
      preview = null;
      fail(e);
    }
  }
  async function confirmUndo() {
    if (!target) return;
    const id = target.id;
    target = null;
    try {
      outcome = await api.undo(id, false);
    } catch (e) {
      fail(e);
    }
    await load();
  }
  function when(ts: string) {
    const d = new Date(ts);
    return isNaN(+d) ? ts : d.toLocaleString();
  }
</script>

<h1>History</h1>

<CleanupSummary />

<h2>Changes you can undo</h2>
<p class="muted">Undo only works if nothing has changed the item since; otherwise it is left alone and you are told why. Cleaned files that went to the Trash can be restored from the Trash itself.</p>

{#if outcome}
  <section class="notice" role="status">
    {#if outcome.ok}
      <strong>Undone.</strong>
      {#each outcome.summary?.lines ?? [] as l}<div class="small">{l}</div>{/each}
    {:else}
      <strong>Not undone:</strong> {outcome.message}
    {/if}
  </section>
{/if}

{#if changes === null}
  <p>Loading…</p>
{:else if changes.length === 0}
  <p>No reversible changes yet.</p>
{:else}
  <table>
    <thead><tr><th scope="col">Change</th><th scope="col">When</th><th scope="col"><span class="sr-only">Action</span></th></tr></thead>
    <tbody>
      {#each changes as c (c.id)}
        <tr>
          <td>{c.description}</td>
          <td class="small muted">{when(c.ts)}</td>
          <td>{#if c.undone_at}<span class="badge neutral">Undone</span>{:else}<button class="btn" onclick={() => ask(c)}>Undo…</button>{/if}</td>
        </tr>
      {/each}
    </tbody>
  </table>
{/if}

<Modal open={target !== null} title="Undo this change?" onclose={() => (target = null)}>
  {#if target}
    <p><strong>{target.description}</strong></p>
    {#if preview?.ok}
      {#each preview.summary?.lines ?? [] as l}<p class="small">{l}</p>{/each}
    {:else if preview}
      <p class="warn">This cannot be undone right now: {preview.message}</p>
    {/if}
  {/if}
  {#snippet actions()}
    <button class="btn" onclick={() => (target = null)}>Cancel</button>
    <button class="btn primary" disabled={!preview?.ok} onclick={confirmUndo}>Undo</button>
  {/snippet}
</Modal>
