<script lang="ts">
  import { fail } from "./store.svelte";
  import { api } from "./api";
  import { humanBytes } from "./format";
  import type { CleanReport, Leftover, ProgramReport, StartupEntry } from "./types";
  import Modal from "./Modal.svelte";
  import ReportView from "./ReportView.svelte";

  let entries = $state<StartupEntry[] | null>(null);
  let pending = $state<{ entry: StartupEntry; enable: boolean } | null>(null);
  let message = $state("");
  let programs = $state<ProgramReport>({ by_entry: {}, several_versions: [], missing: [], removable: [], leftovers: [] });
  /** The program the person wants to uninstall. */
  let uninstall = $state<string | null>(null);
  let copied = $state(false);

  function askToUninstall(name: string) {
    uninstall = name;
    copied = false;
  }
  async function startUninstall() {
    if (!uninstall) return;
    const name = uninstall;
    uninstall = null;
    try {
      await api.openInstalledApps();
    } catch (e) {
      fail(e);
    }
    message = `Windows Settings is opening. Search for "${name}" there and choose Uninstall.`;
  }
  async function copyName() {
    if (!uninstall) return;
    copied = await navigator.clipboard.writeText(uninstall).then(
      () => true,
      () => false,
    );
  }

  async function show(name: string) {
    try {
      await api.revealLeftover(name);
    } catch (e) {
      fail(e);
    }
  }

  /** The leftover folder the person is being asked about. */
  let removing = $state<Leftover | null>(null);
  let removed = $state<CleanReport | null>(null);
  async function remove() {
    if (!removing) return;
    const { name } = removing;
    removing = null;
    removed = null;
    try {
      removed = await api.removeLeftover(name);
    } catch (e) {
      fail(e);
    }
    await load();
  }

  /** The dead entry the person is being asked about. */
  let dropping = $state<StartupEntry | null>(null);
  async function drop() {
    if (!dropping) return;
    const { id, name } = dropping;
    dropping = null;
    try {
      await api.removeStartup(id);
      message = `${name} was removed from startup. You can undo this from History.`;
    } catch (e) {
      fail(e);
    }
    await load();
  }

  async function load() {
    try {
      entries = await api.listStartup();
      programs = await api.startupPrograms().catch(() => programs);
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
<p class="muted">Programs that start by themselves when you sign in. Turning one off only stops it launching at sign-in: the program stays installed and you can turn it back on at any time. An entry can be removed only if the program it starts no longer exists.</p>

{#if message}<p class="notice" role="status">{message}</p>{/if}

{#if programs.several_versions.length}
  <section class="card">
    <h2 style="margin-top:0">Installed in more than one version</h2>
    <p class="small muted">An older version left behind takes up space and may no longer get security fixes. Usually only the newest is needed, but check before removing one: some people keep both on purpose.</p>
    {#each programs.several_versions as group}
      <ul>
        {#each group as p, i}
          <li>
            {p.name} <span class="muted small">version {p.version}</span>
            {#if i === 0}<span class="badge neutral">Newest</span>{/if}
            {#if p.files_missing}<span class="warn small">its files are missing</span>{/if}
            · <button class="link small" aria-label="Uninstall {p.name} {p.version}" onclick={() => askToUninstall(p.name)}>Uninstall…</button>
          </li>
        {/each}
      </ul>
    {/each}
  </section>
{/if}

{#if removed}
  <ReportView report={removed} />
{/if}

{#if programs.leftovers.length}
  <section class="card">
    <h2 style="margin-top:0">Left behind by uninstalled programs</h2>
    <p class="small muted">These programs were uninstalled, but their uninstaller did not remove everything. You can move these folders to the Recycle Bin. Folders holding your settings and data are left where they are.</p>
    <ul>
      {#each programs.leftovers as l (l.folder)}
        <li>
          <strong>{l.name}</strong> <span class="muted small">{humanBytes(l.bytes)}</span>
          · <button class="link small" aria-label="Show the folder left by {l.name}" onclick={() => show(l.name)}>Show in Explorer</button>
          · <button class="link small" aria-label="Move the folder left by {l.name} to the Recycle Bin" onclick={() => (removing = l)}>Move to Recycle Bin…</button>
          <div class="mono muted">{l.folder}</div>
          {#if l.data_folder}
            <div class="small warn">Settings and data are still in <span class="mono">{l.data_folder}</span>. Keep it if you might use this program again.</div>
          {/if}
        </li>
      {/each}
    </ul>
  </section>
{/if}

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
            {#if programs.missing.includes(e.id)}
              <div class="small warn">
                {e.command.replace(/["\s]/g, "") ? "The program this starts is no longer there." : "This entry has no command, so it starts nothing."}
                {#if programs.removable.includes(e.id)}
                  <button class="link" aria-label="Remove {e.name} from startup" onclick={() => (dropping = e)}>Remove…</button>
                {/if}
              </div>
            {/if}
            {#if programs.by_entry[e.id]}
              {@const name = programs.by_entry[e.id]}
              <div class="small muted">
                Part of {name} ·
                <button class="link" aria-label="Uninstall {name}" onclick={() => askToUninstall(name)}>Uninstall…</button>
              </div>
            {/if}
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

<Modal open={dropping !== null} title="Remove this startup entry?" onclose={() => (dropping = null)}>
  {#if dropping}
    <p><strong>{dropping.name}</strong> will be removed from the list of things that start when you sign in. The program it points to no longer exists:</p>
    <p class="mono">{dropping.command}</p>
    <p class="small muted">A backup is saved, so you can undo this from History.</p>
  {/if}
  {#snippet actions()}
    <button class="btn" onclick={() => (dropping = null)}>Cancel</button>
    <button class="btn primary" onclick={drop}>Remove</button>
  {/snippet}
</Modal>

<Modal open={removing !== null} title="Move to the Recycle Bin?" onclose={() => (removing = null)}>
  {#if removing}
    <p>This folder left by <strong>{removing.name}</strong> ({humanBytes(removing.bytes)}) will be moved to the Recycle Bin:</p>
    <p class="mono">{removing.folder}</p>
    {#if removing.data_folder}<p class="small muted">Your settings and data in <span class="mono">{removing.data_folder}</span> stay where they are.</p>{/if}
  {/if}
  {#snippet actions()}
    <button class="btn" onclick={() => (removing = null)}>Cancel</button>
    <button class="btn primary" onclick={remove}>Move to Recycle Bin</button>
  {/snippet}
</Modal>

<Modal open={uninstall !== null} title="Uninstall this program?" onclose={() => (uninstall = null)}>
  <p>To remove it properly, use Windows' own uninstaller. Tidy will open <strong>Installed apps</strong>; search for this name there and choose <strong>Uninstall</strong>:</p>
  <p class="row"><span class="mono grow">{uninstall}</span><button class="link" onclick={copyName}>{copied ? "Copied" : "Copy name"}</button></p>
  <p class="small muted">If you only want it to stop starting by itself, cancel and turn it off instead.</p>
  {#snippet actions()}
    <button class="btn" onclick={() => (uninstall = null)}>Cancel</button>
    <button class="btn primary" onclick={startUninstall}>Open Installed apps</button>
  {/snippet}
</Modal>
