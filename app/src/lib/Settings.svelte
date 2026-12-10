<script lang="ts">
  import { app, updateSettings, applyTheme, changeDataLocation } from "./store.svelte";
  import { api, pickFolders } from "./api";
  import Modal from "./Modal.svelte";
  import AdvancedSettings from "./AdvancedSettings.svelte";
  import ScheduleSettings from "./ScheduleSettings.svelte";
  import { ageText, pathText } from "./format";
  import type { Theme } from "./types";

  const AGES: { label: string; secs: number | null }[] = [
    { label: "Use each category's default", secs: null },
    { label: "No minimum", secs: 0 },
    { label: "1 hour", secs: 3600 },
    { label: "1 day", secs: 86400 },
    { label: "1 week", secs: 7 * 86400 },
  ];
  let s = $derived(app.settings);
  /** The move waiting for confirmation: a folder, or null for the default one. */
  let move = $state<{ folder: string | null } | null>(null);

  async function chooseDataFolder() {
    const [folder] = await pickFolders(false);
    if (folder) move = { folder };
  }
  async function confirmMove() {
    if (!move) return;
    const { folder } = move;
    move = null;
    if (await changeDataLocation(() => api.moveData(folder))) {
      app.notice = `Tidy now keeps its records in ${app.data?.dir}`;
    }
  }

  function setTheme(t: Theme) {
    applyTheme(t);
    updateSettings({ theme: t });
  }
  function setGlobalAge(v: string) {
    updateSettings({ min_age_all_secs: v === "" ? null : Number(v) });
  }
  function setTargetAge(id: string, v: string) {
    if (!s) return;
    const next = { ...s.min_age_secs };
    if (v === "") delete next[id];
    else next[id] = Number(v);
    updateSettings({ min_age_secs: next });
  }
  async function addExclusion() {
    if (!s) return;
    const picked = await pickFolders(true);
    if (picked.length) updateSettings({ exclusions: [...s.exclusions, ...picked] });
  }
  function removeExclusion(i: number) {
    if (s) updateSettings({ exclusions: s.exclusions.filter((_, n) => n !== i) });
  }
</script>

<h1>Settings</h1>
{#if s}
  <fieldset>
    <legend>Appearance</legend>
    {#each [["system", "Follow my system"], ["light", "Light"], ["dark", "Dark"]] as [v, label]}
      <label class="row"><input type="radio" name="theme" checked={s.theme === v} onchange={() => setTheme(v as Theme)} /> {label}</label>
    {/each}
  </fieldset>

  <fieldset>
    <legend>Safety</legend>
    <label class="row"><input type="checkbox" checked={s.detect_in_use} onchange={(e) => updateSettings({ detect_in_use: e.currentTarget.checked })} /> Skip files that another program is using (recommended)</label>
    <label class="row"><input type="checkbox" checked={s.show_advanced} onchange={(e) => updateSettings({ show_advanced: e.currentTarget.checked })} /> Also scan Advanced categories (system-level; most need administrator rights and are skipped)</label>
  </fieldset>

  <fieldset>
    <legend>How old files must be</legend>
    <p class="small muted">Recently changed files are left alone so running programs are not disturbed.</p>
    <label class="row">For all categories:
      <select value={s.min_age_all_secs === null ? "" : String(s.min_age_all_secs)} onchange={(e) => setGlobalAge(e.currentTarget.value)}>
        {#each AGES as a}<option value={a.secs === null ? "" : String(a.secs)}>{a.label}</option>{/each}
      </select>
    </label>
    <details style="margin-top:.6rem">
      <summary>Per category</summary>
      <table>
        <thead><tr><th scope="col">Category</th><th scope="col">Minimum age</th></tr></thead>
        <tbody>
          {#each app.targets as t (t.id)}
            <tr>
              <td>{t.label} <span class="muted small">(default {ageText(t.default_age_secs)})</span></td>
              <td>
                <select aria-label="Minimum age for {t.label}" value={s.min_age_secs[t.id] === undefined ? "" : String(s.min_age_secs[t.id])} onchange={(e) => setTargetAge(t.id, e.currentTarget.value)}>
                  {#each AGES as a}<option value={a.secs === null ? "" : String(a.secs)}>{a.label}</option>{/each}
                </select>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </details>
  </fieldset>

  <fieldset>
    <legend>Never touch these folders</legend>
    {#if s.exclusions.length === 0}<p class="muted small">No exclusions.</p>{/if}
    <ul>
      {#each s.exclusions as e, i}
        <li class="row"><span class="mono grow">{pathText(e)}</span><button class="link" onclick={() => removeExclusion(i)}>Remove</button></li>
      {/each}
    </ul>
    <button class="btn" onclick={addExclusion}>Add folder…</button>
  </fieldset>

  <ScheduleSettings />

  <AdvancedSettings />

  <fieldset>
    <legend>Where Tidy keeps its records</legend>
    <p class="small">Audit log of every action: <span class="mono">{app.info?.audit_log}</span></p>
    <p class="small">Undo journal: <span class="mono">{app.info?.change_journal}</span></p>
    <p class="small">Settings: <span class="mono">{app.info?.settings_file}</span></p>
    <div class="row">
      <button class="btn" onclick={chooseDataFolder} disabled={app.run !== null}>Move to another folder…</button>
      {#if app.data && !app.data.is_default}
        <button class="btn" onclick={() => (move = { folder: null })} disabled={app.run !== null}>Move back to the default</button>
      {/if}
    </div>
  </fieldset>
{/if}

<Modal open={move !== null} title="Move Tidy's records?" onclose={() => (move = null)}>
  {#if move?.folder}
    <p>Tidy will create a <strong>Tidy Data</strong> folder in <span class="mono">{move.folder}</span> and use it from now on.</p>
    <p class="small muted">Choose a drive that is always connected. Without it, Tidy will not clean anything.</p>
  {:else}
    <p>Tidy will use its default folder again.</p>
  {/if}
  <p class="small muted">Your records are copied. The old copies stay where they are.</p>
  {#snippet actions()}
    <button class="btn" onclick={() => (move = null)}>Cancel</button>
    <button class="btn primary" onclick={confirmMove}>Move</button>
  {/snippet}
</Modal>
