<script lang="ts">
  import { app, fail } from "./store.svelte";
  import { api } from "./api";
  import type { SystemOutcome, SystemTask } from "./types";
  import Modal from "./Modal.svelte";

  let tasks = $state<SystemTask[] | null>(null);
  let asking = $state<SystemTask | null>(null);
  let running = $state("");
  let results = $state<Record<string, string>>({});
  let windows = $derived(app.info?.os === "windows");

  $effect(() => {
    api.systemTasks().then(
      (t) => (tasks = t),
      (e) => {
        tasks = [];
        fail(e);
      },
    );
  });

  function describe(task: SystemTask, o: SystemOutcome): string {
    switch (o.status) {
      case "finished": {
        const done = task.interactive ? "Closed." : "Done.";
        return o.restart_needed ? `${done} Restart your computer to finish.` : done;
      }
      case "declined":
        return "Permission was not given, so nothing was changed.";
      case "failed":
        return `The system tool reported a problem (code ${o.code}).`;
      default:
        return "";
    }
  }

  async function go(task: SystemTask) {
    asking = null;
    running = task.id;
    results[task.id] = "";
    try {
      results[task.id] = describe(task, await api.runSystemTask(task.id));
    } catch (e) {
      fail(e);
    }
    running = "";
  }
</script>

<h1>System cleanup</h1>
<p class="muted">These clean up system files, using tools that come with your computer. Each one needs administrator permission, and <strong>none of them can be undone</strong>.</p>

{#if tasks === null}
  <p>Looking…</p>
{:else if tasks.length === 0}
  <section class="card"><p>There are no system cleanups for this computer.</p></section>
{:else}
  {#each tasks as t (t.id)}
    <section class="card">
      <h2 style="margin-top:0">{t.name}</h2>
      <p>{t.description}</p>
      <p class="small warn">{t.warning}</p>
      <div class="row">
        <button class="btn" disabled={running !== ""} onclick={() => (asking = t)}>Run…</button>
        <span class="small" role="status">
          {#if running === t.id}Running. Leave Tidy open until it finishes.{:else}{results[t.id] ?? ""}{/if}
        </span>
      </div>
    </section>
  {/each}
{/if}

<Modal open={asking !== null} title={`Run ${asking?.name ?? ""} as administrator?`} onclose={() => (asking = null)}>
  <p><strong>{asking?.warning}</strong> This cannot be undone.</p>
  {#if windows}
    <p>Windows will ask for permission. The prompt should show <strong>Microsoft Windows</strong> as the publisher. If it shows anything else, choose <strong>No</strong>.</p>
  {:else}
    <p>Your system will ask for an administrator password.</p>
  {/if}
  {#snippet actions()}
    <button class="btn" onclick={() => (asking = null)}>Cancel</button>
    <button class="btn danger" onclick={() => asking && go(asking)}>Continue</button>
  {/snippet}
</Modal>
