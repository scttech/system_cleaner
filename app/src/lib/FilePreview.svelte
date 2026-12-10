<script lang="ts">
  import { api } from "./api";
  import type { Preview } from "./types";

  /** `group` is the duplicate group's index. Nothing is read until `open` is true. */
  let { group, open }: { group: number; open: boolean } = $props();
  let preview = $state<Preview | null>(null);
  let broken = $state(false);

  $effect(() => {
    if (open && !preview) {
      api
        .previewDupe(group)
        .then((p) => (preview = p))
        .catch((e) => (preview = { kind: "unavailable", reason: String(e) }));
    }
  });
</script>

{#if open}
  <figure>
    {#if !preview}
      <p class="small muted">Loading preview…</p>
    {:else if preview.kind === "image" && !broken}
      <img src="data:{preview.mime};base64,{preview.base64}" alt="Preview of the file in this group" onerror={() => (broken = true)} />
    {:else if preview.kind === "text"}
      <!-- svelte-ignore a11y_no_noninteractive_tabindex (so keyboard users can scroll it) -->
      <pre tabindex="0" aria-label="Start of the file">{preview.text}</pre>
      {#if preview.truncated}<p class="small muted">Only the beginning of the file is shown.</p>{/if}
    {:else}
      <p class="small muted">{preview.kind === "unavailable" ? preview.reason : "This image could not be displayed."}</p>
    {/if}
  </figure>
{/if}

<style>
  figure { margin: .4rem 0 .6rem; }
  img { max-width: 100%; max-height: 220px; border: 1px solid var(--border); border-radius: 6px; }
  pre {
    max-height: 180px; overflow: auto; margin: 0; padding: .5rem .7rem; font-size: .8rem; white-space: pre-wrap; word-break: break-all;
    background: var(--bg); border: 1px solid var(--border); border-radius: 6px;
  }
</style>
