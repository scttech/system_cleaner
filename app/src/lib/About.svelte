<script lang="ts">
  import { app } from "./store.svelte";
  import Updates from "./Updates.svelte";
  let d = $derived(app.disclaimer);
</script>

<h1>About Tidy</h1>
<section class="card">
  <p><strong>Tidy</strong> {app.info?.version} · {app.info?.license} license · {app.info?.os}</p>
  <p class="muted">A cautious system cleanup utility. It previews before it acts, sends items to the Trash where possible (caches and temporary files are deleted permanently), keeps an audit log, and collects no data. It uses the internet only to look for updates, when you ask it to, and to send the email report you set up yourself.</p>
  <p>{app.info?.short_disclaimer}</p>
</section>
<Updates />
{#if d}
  <section class="card">
    <h2 style="margin-top:0">{d.title}</h2>
    {#each d.paragraphs as p}<p class="small">{p}</p>{/each}
  </section>
{/if}
