<script lang="ts">
  import { app, init, applyTheme } from "./lib/store.svelte";
  import type { View } from "./lib/store.svelte";
  import Disclaimer from "./lib/Disclaimer.svelte";
  import Dashboard from "./lib/Dashboard.svelte";
  import Review from "./lib/Review.svelte";
  import Duplicates from "./lib/Duplicates.svelte";
  import Startup from "./lib/Startup.svelte";
  import History from "./lib/History.svelte";
  import Settings from "./lib/Settings.svelte";
  import About from "./lib/About.svelte";
  import icon from "./assets/icon.svg";

  const NAV: [View, string][] = [
    ["dashboard", "Dashboard"],
    ["review", "Review"],
    ["duplicates", "Duplicates"],
    ["startup", "Startup"],
    ["history", "History"],
    ["settings", "Settings"],
    ["about", "About"],
  ];
  $effect(() => {
    init();
  });
  $effect(() => applyTheme(app.settings?.theme));
</script>

{#if !app.ready}
  <p style="padding:2rem">Loading…</p>
{:else if app.disclaimer && !app.disclaimer.accepted}
  <Disclaimer />
{:else}
  <a class="skip" href="#main">Skip to main content</a>
  <div class="shell">
    <nav class="side" aria-label="Main">
      <div class="brand"><img src={icon} alt="" width="36" height="36" />Tidy</div>
      {#each NAV as [v, label]}
        <button aria-current={app.view === v ? "page" : undefined} onclick={() => { app.view = v; app.notice = ""; }}>{label}</button>
      {/each}
    </nav>
    <main id="main" tabindex="-1">
      <div class="inner">
        {#if app.error}
          <div class="error" role="alert">
            {app.error} <button class="link" onclick={() => (app.error = "")}>Dismiss</button>
          </div>
        {/if}
        {#if app.notice}<div class="notice" role="status">{app.notice}</div>{/if}
        {#if app.view === "dashboard"}<Dashboard />
        {:else if app.view === "review"}<Review />
        {:else if app.view === "duplicates"}<Duplicates />
        {:else if app.view === "startup"}<Startup />
        {:else if app.view === "history"}<History />
        {:else if app.view === "settings"}<Settings />
        {:else}<About />{/if}
      </div>
    </main>
  </div>
{/if}
