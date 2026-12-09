<script lang="ts">
  import type { Snippet } from "svelte";
  let { open, title, onclose, children, actions }: {
    open: boolean;
    title: string;
    onclose: () => void;
    children: Snippet;
    actions: Snippet;
  } = $props();
  let dlg: HTMLDialogElement;
  $effect(() => {
    if (open && !dlg.open) dlg.showModal();
    else if (!open && dlg.open) dlg.close();
  });
</script>

<dialog bind:this={dlg} {onclose} aria-labelledby="modal-title">
  <h2 id="modal-title" style="margin-top:0">{title}</h2>
  {@render children()}
  <div class="actions">{@render actions()}</div>
</dialog>
