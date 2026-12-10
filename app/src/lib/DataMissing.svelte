<script lang="ts">
  import { app, init, changeDataLocation } from "./store.svelte";
  import { api } from "./api";
  import { getCurrentWindow } from "@tauri-apps/api/window";
</script>

<div class="gate">
  <h1>Tidy can't reach its records</h1>
  <section class="card">
    <p role="alert">{app.data?.problem}</p>
    <p>If the folder is on a removable or network drive, reconnect it and choose <strong>Try again</strong>.</p>
    <p class="small muted">The default folder may have older settings. Check your excluded folders in Settings before cleaning.</p>
    <div class="row">
      <button class="btn primary" onclick={init}>Try again</button>
      <button class="btn" onclick={() => changeDataLocation(api.useDefaultData)}>Use the default folder</button>
      <button class="btn" onclick={() => getCurrentWindow().close()}>Quit</button>
    </div>
  </section>
  {#if app.error}<p class="error" role="alert">{app.error}</p>{/if}
</div>
