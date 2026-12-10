<script lang="ts">
  import { onMount } from "svelte";
  import { app, updates, checkForUpdate, installUpdate, updateSettings, fail } from "./store.svelte";
  import { api } from "./api";

  onMount(async () => {
    updates.support ??= await api.updateSupport().catch(() => null);
  });
  let working = $derived(updates.state === "checking" || updates.state === "installing");
</script>

<section class="card">
  <h2 style="margin-top:0">Updates</h2>
  {#if updates.support?.problem}
    <p>{updates.support.problem} New versions are at <span class="mono">{updates.support.download_page}</span></p>
    <button class="btn" onclick={() => api.openDownloadPage().catch(fail)}>Open the download page</button>
  {:else if updates.support}
    {#if updates.available}
      <p><strong>Tidy {updates.available.version} is available.</strong></p>
      {#if updates.available.notes}<pre class="notes small">{updates.available.notes}</pre>{/if}
      <p class="small muted">Tidy will close, install the update and open again. Your settings and history are kept.</p>
      <button class="btn primary" onclick={installUpdate} disabled={working || app.run !== null}>
        {updates.state === "installing" ? "Downloading…" : "Install and restart"}
      </button>
    {:else}
      <button class="btn" onclick={checkForUpdate} disabled={working}>
        {updates.state === "checking" ? "Checking…" : "Check for updates"}
      </button>
    {/if}
    {#if updates.state === "current"}<p class="small" role="status">You have the newest version.</p>{/if}
    {#if updates.error}<p class="warn small" role="alert">{updates.error}</p>{/if}
    {#if app.settings}
      <label class="row" style="margin-top:.8rem">
        <input type="checkbox" checked={app.settings.check_updates} onchange={(e) => updateSettings({ check_updates: e.currentTarget.checked })} />
        Check for updates when Tidy starts
      </label>
    {/if}
  {/if}
</section>

<style>
  .notes {
    white-space: pre-wrap;
    max-height: 14rem;
    overflow: auto;
    font-family: inherit;
  }
</style>
