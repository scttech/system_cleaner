<script lang="ts">
  import { onMount } from "svelte";
  import { app } from "./store.svelte";
  import { api } from "./api";
  import type { Encryption, ScheduleSettings } from "./types";

  const SIZES = [
    { label: "Always", bytes: 0 },
    { label: "At least 100 MiB", bytes: 100 * 1024 ** 2 },
    { label: "At least 500 MiB", bytes: 500 * 1024 ** 2 },
    { label: "At least 1 GiB", bytes: 1024 ** 3 },
    { label: "At least 5 GiB", bytes: 5 * 1024 ** 3 },
  ];
  const hourText = (h: number) => new Date(2000, 0, 1, h).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });

  // Edited here and only applied on Save, so a half-typed server is never used.
  let draft = $state<ScheduleSettings>($state.snapshot(app.settings!.schedule));
  let password = $state("");
  let hasPassword = $state(false);
  let working = $state<"save" | "test" | null>(null);
  let result = $state<{ ok: boolean; text: string } | null>(null);

  async function refresh() {
    hasPassword = (await api.scheduleStatus()).has_password;
  }
  onMount(() => void refresh().catch(() => {}));

  async function attempt(what: "save" | "test", action: () => Promise<string>) {
    working = what;
    result = null;
    try {
      result = { ok: true, text: await action() };
    } catch (e) {
      result = { ok: false, text: String(e) };
    } finally {
      working = null;
    }
  }

  const save = () =>
    attempt("save", async () => {
      await api.saveSchedule($state.snapshot(draft), password || null);
      password = "";
      app.settings = await api.getSettings();
      draft = $state.snapshot(app.settings.schedule);
      await refresh();
      return draft.frequency === "off" ? "Saved. No scans are scheduled." : "Saved. Your scans are scheduled.";
    });

  const test = () =>
    attempt("test", async () => {
      await api.sendTestEmail($state.snapshot(draft.email), password || null);
      return `A test email was sent to ${draft.email.to}.`;
    });

  const forget = () =>
    attempt("save", async () => {
      await api.forgetEmailPassword();
      app.settings = await api.getSettings();
      draft = $state.snapshot(app.settings.schedule);
      await refresh();
      return "The password was removed and email reports are off.";
    });

  const USUAL_PORT: Record<Encryption, number> = { none: 25, tls: 465, start_tls: 587, auto: 587 };
  function setEncryption(v: Encryption) {
    // Follow the usual port unless a different one was typed. Auto works with either
    // encrypted port, so it keeps one of those.
    const port = draft.email.port;
    const usual = Object.values(USUAL_PORT).includes(port);
    if (usual && !(v === "auto" && port !== 25)) draft.email.port = USUAL_PORT[v];
    draft.email.encryption = v;
  }
</script>

<fieldset>
  <legend>Scheduled scans</legend>
  <p class="small muted">Tidy can scan on its own, even when it is closed. A scheduled scan only looks: it never removes anything.</p>
  <label class="row">Scan:
    <select bind:value={draft.frequency}>
      <option value="off">Never</option>
      <option value="daily">Every day</option>
      <option value="weekly">Every Monday</option>
      <option value="monthly">On the 1st of each month</option>
    </select>
    {#if draft.frequency !== "off"}
      at
      <select aria-label="Time of day" bind:value={draft.hour}>
        {#each Array(24) as _, h}<option value={h}>{hourText(h)}</option>{/each}
      </select>
    {/if}
  </label>
  {#if draft.frequency !== "off"}
    <p class="small muted">Your computer needs to be on and you need to be signed in at that time.</p>
  {/if}

  <label class="row"><input type="checkbox" bind:checked={draft.email.enabled} /> Email me what each scheduled scan finds</label>

  {#if draft.email.enabled}
    <p class="small muted">The email lists what could be cleaned up and any problems found, naming programs but never files. It is sent through your own mail account. Gmail and many other providers need an "app password" here, not your normal one.</p>
    <div class="fields">
      <label>Mail server <input type="text" bind:value={draft.email.host} placeholder="smtp.gmail.com" autocomplete="off" spellcheck="false" /></label>
      <label>Encryption
        <select value={draft.email.encryption} onchange={(e) => setEncryption(e.currentTarget.value as Encryption)}>
          <option value="none">None</option>
          <option value="tls">SSL/TLS</option>
          <option value="start_tls">STARTTLS</option>
          <option value="auto">Auto</option>
        </select>
      </label>
      <label>Port <input type="number" min="1" max="65535" bind:value={draft.email.port} /></label>
      <label>User name <input type="text" bind:value={draft.email.username} placeholder={draft.email.encryption === "none" ? "Leave empty if not needed" : "you@example.com"} autocomplete="off" spellcheck="false" /></label>
      <label>Password <input type="password" bind:value={password} placeholder={hasPassword ? "Saved (type to replace)" : ""} autocomplete="new-password" /></label>
      <label>Send to <input type="email" bind:value={draft.email.to} placeholder="you@example.com" /></label>
      <label>Send from <input type="email" bind:value={draft.email.from} placeholder="Same as user name" /></label>
      <label>Format
        <select bind:value={draft.email.format}>
          <option value="plain">Plain text</option>
          <option value="html">HTML</option>
        </select>
      </label>
      <label>When to send
        <select bind:value={draft.email_min_bytes}>
          {#each SIZES as s}<option value={s.bytes}>{s.label}</option>{/each}
        </select>
      </label>
    </div>
    {#if draft.email.encryption === "none"}
      <p class="small warn" role="alert">Without encryption, anyone on the network between you and the mail server can read your password and the report. Only use this for a server you trust on your own network.</p>
    {/if}
    <p class="small muted">"When to send" is about space to free up. A problem, such as a broken shortcut, is always reported.</p>
    <p class="small muted">The password is kept in your system's keychain, not in a Tidy file.</p>
  {/if}

  <div class="row">
    <button class="btn primary" onclick={save} disabled={working !== null}>{working === "save" ? "Saving…" : "Save schedule"}</button>
    {#if draft.email.enabled}
      <button class="btn" onclick={test} disabled={working !== null}>{working === "test" ? "Sending…" : "Send test email"}</button>
    {/if}
    {#if hasPassword}
      <button class="link" onclick={forget} disabled={working !== null}>Remove saved password</button>
    {/if}
  </div>
  {#if result}<p class="small" class:warn={!result.ok} role="status">{result.text}</p>{/if}
</fieldset>

<style>
  .fields {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(15rem, 1fr));
    gap: 0.6rem;
    margin: 0.6rem 0;
  }
  .fields label {
    display: flex;
    flex-direction: column;
    gap: 0.2rem;
    font-size: 0.9rem;
  }
</style>
