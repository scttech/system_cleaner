<script lang="ts">
  import { app, acceptDisclaimer, fail } from "./store.svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import icon from "../assets/icon.svg";
  let agreed = $state(false);
  let d = $derived(app.disclaimer);
  async function accept() {
    try {
      await acceptDisclaimer();
    } catch (e) {
      fail(e);
    }
  }
</script>

{#if d}
  <div class="gate">
    <img src={icon} alt="" width="96" height="96" />
    <h1>Welcome to Tidy</h1>
    <p>Tidy frees up disk space by clearing out files your computer no longer needs, such as temporary files and caches.</p>
    <ol class="steps">
      <li><strong>Scan.</strong> Tidy looks for files it can clear. Scanning changes nothing.</li>
      <li><strong>Review.</strong> You see what was found and choose what goes. Only the items marked Safe are ticked for you.</li>
      <li><strong>Clean.</strong> Tidy asks you to confirm first. Caches and temporary files are deleted for good, because programs make new ones. Many other items go to your Trash or Recycle Bin, so you can get them back.</li>
    </ol>
    <section class="card" aria-labelledby="dc-title">
      <h2 id="dc-title" style="margin-top:0">{d.title}</h2>
      {#each d.paragraphs as p}<p>{p}</p>{/each}
      <label class="row" style="margin-top:1rem; align-items:flex-start">
        <input type="checkbox" bind:checked={agreed} />
        <span>{d.checkbox}</span>
      </label>
      <div class="row" style="margin-top:1rem">
        <button class="btn primary" disabled={!agreed} onclick={accept}>Continue</button>
        <button class="btn" onclick={() => getCurrentWindow().close()}>Quit</button>
      </div>
    </section>
    {#if app.error}<p class="error" role="alert">{app.error}</p>{/if}
  </div>
{/if}
