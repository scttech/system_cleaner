<script lang="ts">
  import { app, init, applyTheme, dismissCrash, updates } from "./lib/store.svelte";
  import type { View } from "./lib/store.svelte";
  import Disclaimer from "./lib/Disclaimer.svelte";
  import DataMissing from "./lib/DataMissing.svelte";
  import Dashboard from "./lib/Dashboard.svelte";
  import Review from "./lib/Review.svelte";
  import DiskSpace from "./lib/DiskSpace.svelte";
  import Shortcuts from "./lib/Shortcuts.svelte";
  import Duplicates from "./lib/Duplicates.svelte";
  import OldFiles from "./lib/OldFiles.svelte";
  import Startup from "./lib/Startup.svelte";
  import Privacy from "./lib/Privacy.svelte";
  import SystemCleanup from "./lib/SystemCleanup.svelte";
  import History from "./lib/History.svelte";
  import Settings from "./lib/Settings.svelte";
  import About from "./lib/About.svelte";
  import icon from "./assets/icon.svg";

  const NAV: [View, string][] = [
    ["dashboard", "Dashboard"],
    ["review", "Review"],
    ["disk", "Disk space"],
    ["duplicates", "Duplicates"],
    ["old", "Old files"],
    ["privacy", "Privacy"],
    ["shortcuts", "Shortcuts"],
    ["startup", "Startup"],
    ["system", "System cleanup"],
    ["history", "History"],
    ["settings", "Settings"],
    ["about", "About"],
  ];
  /** Screens that only make sense on some systems, or once turned on. */
  function shown(v: View): boolean {
    // Shortcut files are a Windows thing.
    if (v === "shortcuts") return app.info?.os === "windows";
    // Needs administrator rights, so it is hidden until asked for. Nothing to do on macOS.
    if (v === "system") return !!app.settings?.system_cleanup && app.info?.os !== "macos";
    return true;
  }

  $effect(() => {
    init();
  });
  $effect(() => applyTheme(app.settings?.theme));
</script>

{#if !app.ready}
  <p style="padding:2rem">Loading…</p>
{:else if app.data?.problem}
  <DataMissing />
{:else if app.disclaimer && !app.disclaimer.accepted}
  <Disclaimer />
{:else}
  <a class="skip" href="#main">Skip to main content</a>
  <div class="shell">
    <nav class="side" aria-label="Main">
      <div class="brand"><img src={icon} alt="" width="36" height="36" />Tidy</div>
      {#each NAV.filter(([v]) => shown(v)) as [v, label]}
        <button aria-current={app.view === v ? "page" : undefined} onclick={() => { app.view = v; app.notice = ""; }}>{label}</button>
      {/each}
    </nav>
    <main id="main" tabindex="-1">
      <div class="inner">
        {#if app.crash}
          <div class="notice" role="status">
            <p><strong>Tidy closed unexpectedly or hit an error last time.</strong> A report was saved on this computer only; nothing was sent anywhere. If you were cleaning, check History to see what was done.</p>
            <details>
              <summary>Details</summary>
              <p class="small">{app.crash.report.time} · version {app.crash.report.version} · {app.crash.report.os}</p>
              <p class="small">{app.crash.report.message}{app.crash.report.location ? ` (${app.crash.report.location})` : ""}</p>
              <p class="small muted">After you dismiss this, the report is kept at {app.crash.file}</p>
            </details>
            <button class="link" onclick={dismissCrash}>Dismiss</button>
          </div>
        {/if}
        {#if updates.available && app.view !== "about"}
          <div class="notice" role="status">
            Tidy {updates.available.version} is available.
            <button class="link" onclick={() => (app.view = "about")}>See what's new</button>
          </div>
        {/if}
        {#if app.error}
          <div class="error" role="alert">
            {app.error} <button class="link" onclick={() => (app.error = "")}>Dismiss</button>
          </div>
        {/if}
        {#if app.notice}<div class="notice" role="status">{app.notice}</div>{/if}
        {#if app.view === "dashboard"}<Dashboard />
        {:else if app.view === "review"}<Review />
        {:else if app.view === "disk"}<DiskSpace />
        {:else if app.view === "shortcuts"}<Shortcuts />
        {:else if app.view === "duplicates"}<Duplicates />
        {:else if app.view === "old"}<OldFiles />
        {:else if app.view === "startup"}<Startup />
        {:else if app.view === "privacy"}<Privacy />
        {:else if app.view === "system"}<SystemCleanup />
        {:else if app.view === "history"}<History />
        {:else if app.view === "settings"}<Settings />
        {:else}<About />{/if}
      </div>
    </main>
  </div>
{/if}
