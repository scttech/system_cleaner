<script lang="ts">
  import { app, updateSettings, restoreAdvancedDefaults } from "./store.svelte";
  import Modal from "./Modal.svelte";
  import type { AdvancedRules } from "./types";

  let rules = $derived(app.settings?.advanced);
  let safe = $derived(app.targets.filter((t) => t.risk === "safe"));
  let trashable = $derived(app.targets.filter((t) => t.can_use_trash));
  let folder = $state("");
  let type = $state("");
  let confirm = $state(false);

  function save(patch: Partial<AdvancedRules>) {
    if (rules) updateSettings({ advanced: { ...rules, ...patch } });
  }
  /** A copy of `list` with `id` present or absent. */
  function withId(list: string[], id: string, present: boolean): string[] {
    const rest = list.filter((x) => x !== id);
    return present ? [...rest, id] : rest;
  }
  function addFolder(e: SubmitEvent) {
    e.preventDefault();
    if (rules && folder.trim()) save({ dupe_skip_folders: [...rules.dupe_skip_folders, folder] });
    folder = "";
  }
  function addType(e: SubmitEvent) {
    e.preventDefault();
    if (rules && type.trim()) save({ dupe_ignore_types: [...rules.dupe_ignore_types, type] });
    type = "";
  }
</script>

{#if rules}
  <details class="card">
    <summary><strong>Advanced settings</strong></summary>
    <p class="small muted">Change how Tidy behaves. Protected system and document folders, keeping one copy of every duplicate, and the audit log cannot be turned off.</p>

    <fieldset>
      <legend>Duplicate finder</legend>
      <label class="row"><input type="checkbox" checked={rules.dupe_search_dot_folders} onchange={(e) => save({ dupe_search_dot_folders: e.currentTarget.checked })} /> Search folders whose name starts with a dot</label>
      <p class="small muted">Programs keep copies in these on purpose. Removing one can break the program.</p>
      <label class="row"><input type="checkbox" checked={rules.dupe_search_repositories} onchange={(e) => save({ dupe_search_repositories: e.currentTarget.checked })} /> Search inside git project folders</label>
      <p class="small muted">Projects keep build output and libraries in these, with copies on purpose. Off by default; a folder you choose to search is always searched.</p>

      <h3 class="sub">Also skip folders named</h3>
      <ul>
        {#each rules.dupe_skip_folders as f}
          <li class="row"><span class="mono grow">{f}</span><button class="link" aria-label="Remove {f}" onclick={() => save({ dupe_skip_folders: rules!.dupe_skip_folders.filter((x) => x !== f) })}>Remove</button></li>
        {/each}
      </ul>
      <form class="row" onsubmit={addFolder}>
        <input type="text" bind:value={folder} placeholder="e.g. Backups" aria-label="Folder name to skip" />
        <button class="btn" type="submit">Add</button>
      </form>

      <h3 class="sub">Ignore these file types</h3>
      <ul>
        {#each rules.dupe_ignore_types as t}
          <li class="row"><span class="mono grow">.{t}</span><button class="link" aria-label="Remove {t}" onclick={() => save({ dupe_ignore_types: rules!.dupe_ignore_types.filter((x) => x !== t) })}>Remove</button></li>
        {/each}
      </ul>
      <form class="row" onsubmit={addType}>
        <input type="text" bind:value={type} placeholder="e.g. dll" aria-label="File type to ignore" />
        <button class="btn" type="submit">Add</button>
      </form>
    </fieldset>

    <fieldset>
      <legend>Ticked for you after a scan</legend>
      <p class="small muted">Untick anything you would rather choose yourself. Only Safe categories can be ticked automatically.</p>
      {#each safe as t (t.id)}
        <label class="row"><input type="checkbox" checked={!rules.unticked.includes(t.id)} onchange={(e) => save({ unticked: withId(rules!.unticked, t.id, !e.currentTarget.checked) })} /> {t.label}</label>
      {/each}
    </fieldset>

    <fieldset>
      <legend>Move to the Trash instead of deleting</legend>
      <p class="small muted">You can get these back, but no space is freed until you empty the Trash or Recycle Bin. Changing this clears the current scan.</p>
      {#each trashable as t (t.id)}
        <label class="row"><input type="checkbox" checked={rules.trash_instead.includes(t.id)} onchange={(e) => save({ trash_instead: withId(rules!.trash_instead, t.id, e.currentTarget.checked) })} /> {t.label}</label>
      {/each}
    </fieldset>

    <fieldset>
      <legend>Disk space</legend>
      <label class="row">Number of largest files to list:
        <select value={String(rules.largest_files)} onchange={(e) => save({ largest_files: Number(e.currentTarget.value) })}>
          {#each [10, 25, 50] as n}<option value={String(n)}>{n}</option>{/each}
        </select>
      </label>
    </fieldset>

    {#if app.info?.os !== "macos"}
      <fieldset>
        <legend>System cleanup</legend>
        <label class="row"><input type="checkbox" checked={app.settings?.system_cleanup} onchange={(e) => updateSettings({ system_cleanup: e.currentTarget.checked })} /> Show cleanups that need administrator rights</label>
        <p class="small muted">Adds a System cleanup screen. It uses your system's own tools, asks before each one, and what they remove cannot be recovered. Everything else in Tidy still works without administrator rights.</p>
      </fieldset>
    {/if}

    <button class="btn" onclick={() => (confirm = true)}>Restore defaults</button>
  </details>
{/if}

<Modal open={confirm} title="Restore the default advanced settings?" onclose={() => (confirm = false)}>
  <p>Everything under Advanced settings goes back to how it started.</p>
  <p class="small muted">Your excluded folders and other settings stay as they are.</p>
  {#snippet actions()}
    <button class="btn" onclick={() => (confirm = false)}>Cancel</button>
    <button class="btn primary" onclick={() => { confirm = false; restoreAdvancedDefaults(); }}>Restore defaults</button>
  {/snippet}
</Modal>

<style>
  .sub { font-size: .95rem; margin-top: .8rem; }
</style>
