// Application state. Holds what the backend sent and what the person has ticked; no rules.
import { SvelteSet } from "svelte/reactivity";
import { api, runOp } from "./api";
import type * as T from "./types";

export type View = "dashboard" | "review" | "disk" | "duplicates" | "old" | "privacy" | "shortcuts" | "startup" | "system" | "history" | "settings" | "about";

export interface RunState {
  kind: "scan" | "clean" | "dupes-find" | "dupes-remove" | "old-find" | "old-remove" | "usage";
  opId: string | null;
  phase: string;
  filesSeen: number;
  bytes: number;
  currentPath: string;
  cancelling: boolean;
}

export const app = $state({
  ready: false,
  view: "dashboard" as View,
  disclaimer: null as T.DisclaimerInfo | null,
  info: null as T.AppInfo | null,
  settings: null as T.Settings | null,
  targets: [] as T.TargetInfo[],
  scan: null as T.ScanResult | null,
  selection: {} as Record<string, SvelteSet<number>>,
  run: null as RunState | null,
  report: null as T.CleanReport | null,
  crash: null as T.CrashNotice | null,
  data: null as T.DataLocation | null,
  error: "" as string,
  notice: "" as string,
});

function begin(kind: RunState["kind"]): RunState {
  return { kind, opId: null, phase: "", filesSeen: 0, bytes: 0, currentPath: "", cancelling: false };
}

/** Runs a backend operation, mirroring its progress into `app.run`. Resolves when it ends. */
async function track(kind: RunState["kind"], start: () => Promise<string>): Promise<T.Finished> {
  app.run = begin(kind);
  try {
    return await runOp(
      start,
      (p) => {
        if (!app.run) return;
        app.run.phase = p.phase;
        app.run.filesSeen = p.files_seen;
        app.run.bytes = p.bytes;
        app.run.currentPath = p.current_path;
      },
      (id) => {
        if (app.run) app.run.opId = id;
      },
    );
  } finally {
    app.run = null;
  }
}

export async function cancelRun() {
  if (app.run?.opId) {
    app.run.cancelling = true;
    await api.cancel(app.run.opId);
  }
}

export function fail(e: unknown) {
  app.error = typeof e === "string" ? e : e instanceof Error ? e.message : String(e);
}

export async function init() {
  try {
    app.data = await api.dataLocation();
    [app.disclaimer, app.info, app.settings] = await Promise.all([
      api.getDisclaimer(),
      api.appInfo(),
      api.getSettings(),
    ]);
    app.targets = await api.listTargets().catch(() => []);
    app.crash = await api.pendingCrash().catch(() => null);
    app.scan = await api.getScan();
    if (app.scan) resetSelection();
    // Not awaited: the app should not wait for the network, and being offline is fine.
    void checkAtStartup().catch(() => {});
  } catch (e) {
    fail(e);
  } finally {
    app.ready = true;
  }
}

// ---- updates ----------------------------------------------------------------------------

export const updates = $state({
  support: null as T.UpdateSupport | null,
  available: null as T.AvailableUpdate | null,
  state: "idle" as "idle" | "checking" | "current" | "installing",
  error: "",
});

export async function checkForUpdate() {
  updates.error = "";
  updates.state = "checking";
  try {
    updates.available = await api.checkUpdate();
    updates.state = updates.available ? "idle" : "current";
  } catch (e) {
    updates.state = "idle";
    updates.error = String(e);
  }
}

export async function installUpdate() {
  updates.error = "";
  updates.state = "installing";
  try {
    await api.installUpdate();
  } catch (e) {
    updates.state = "idle";
    updates.error = String(e);
  }
}

/** The check at startup, if turned on. It says nothing unless there is something new. */
async function checkAtStartup() {
  updates.support = await api.updateSupport();
  if (updates.support.problem || !app.settings?.check_updates) return;
  updates.available = await api.checkUpdate();
}

export async function acceptDisclaimer() {
  await api.acceptDisclaimer();
  if (app.disclaimer) app.disclaimer.accepted = true;
  app.settings = await api.getSettings();
}

/** Runs a change to where the records live, then reloads everything that came from there. */
export async function changeDataLocation(change: () => Promise<void>) {
  app.error = "";
  app.notice = "";
  try {
    await change();
    await init();
    return true;
  } catch (e) {
    fail(e);
    return false;
  }
}

export async function dismissCrash() {
  app.crash = null;
  await api.dismissCrash().catch(fail);
}

export async function updateSettings(patch: Partial<T.Settings>) {
  if (!app.settings) return;
  const next = { ...app.settings, ...patch };
  try {
    await api.saveSettings(next);
    await reloadSettings();
  } catch (e) {
    fail(e);
  }
}

export async function restoreAdvancedDefaults() {
  try {
    await api.restoreAdvancedDefaults();
    await reloadSettings();
    app.notice = "Advanced settings are back to their defaults.";
  } catch (e) {
    fail(e);
  }
}

/** Reloads settings, and follows up on what a change means for the current scan. */
async function reloadSettings() {
  const before = app.settings?.advanced.unticked.join();
  app.settings = await api.getSettings();
  if (!app.scan) return;
  // The backend drops a scan that no longer matches the settings.
  app.scan = await api.getScan();
  if (!app.scan || app.settings.advanced.unticked.join() !== before) resetSelection();
}

// ---- scan and selection ---------------------------------------------------------------

/** Safe categories are pre-selected (unless turned off in Settings); the rest start unticked. */
export function resetSelection() {
  const sel: Record<string, SvelteSet<number>> = {};
  for (const c of app.scan?.categories ?? []) {
    const tick = c.risk === "safe" && !app.settings?.advanced.unticked.includes(c.target_id);
    sel[c.target_id] = new SvelteSet(tick ? c.items.map((_, i) => i) : []);
  }
  app.selection = sel;
}

export async function scanNow() {
  app.error = "";
  const fin = await track("scan", () => api.startScan());
  if (!fin.ok) return fail(fin.error ?? "The scan failed.");
  if (fin.cancelled) app.notice = "Scan cancelled.";
  app.scan = await api.getScan();
  resetSelection();
}

export function selectedItems(c: T.ScanCategory): { count: number; bytes: number } {
  const set = app.selection[c.target_id];
  let bytes = 0;
  set?.forEach((i) => (bytes += c.items[i]?.bytes ?? 0));
  return { count: set?.size ?? 0, bytes };
}

export function totalSelected(): { count: number; bytes: number } {
  let count = 0;
  let bytes = 0;
  for (const c of app.scan?.categories ?? []) {
    const s = selectedItems(c);
    count += s.count;
    bytes += s.bytes;
  }
  return { count, bytes };
}

export function currentSelection(): T.CategorySelection[] {
  return Object.entries(app.selection)
    .filter(([, set]) => set.size > 0)
    .map(([target_id, set]) => ({ target_id, indices: [...set].sort((a, b) => a - b) }));
}

export async function runClean(dryRun: boolean): Promise<T.CleanReport | null> {
  app.error = "";
  const sel = currentSelection();
  const fin = await track("clean", () => api.startClean(sel, dryRun));
  if (!fin.ok) {
    fail(fin.error ?? "The clean-up failed.");
  }
  app.report = await api.getReport();
  return app.report;
}

// ---- duplicates -----------------------------------------------------------------------

export const dupes = $state({
  roots: [] as string[],
  minSize: 1024 * 1024,
  result: null as T.DupeResult | null,
  searched: false,
  report: null as T.CleanReport | null,
});

/** Selection keys are `${group}:${file}`. */
export function dupeKey(g: number, f: number) {
  return `${g}:${f}`;
}
const picked = new SvelteSet<string>();
export const dupePicked = picked;

export async function findDupes() {
  app.error = "";
  picked.clear();
  dupes.report = null;
  const fin = await track("dupes-find", () => api.startFindDupes(dupes.roots, dupes.minSize));
  if (!fin.ok) return fail(fin.error ?? "The search failed.");
  dupes.result = await api.getDupes();
  dupes.searched = true;
}

export async function suggestDupes(strategy: "oldest" | "newest" | "shortest") {
  try {
    const sel = await api.suggestDupes(strategy);
    picked.clear();
    for (const g of sel) for (const f of g.files) picked.add(dupeKey(g.group, f));
  } catch (e) {
    fail(e);
  }
}

export function dupeSelection(): T.GroupSelection[] {
  const byGroup = new Map<number, number[]>();
  for (const k of picked) {
    const [g, f] = k.split(":").map(Number);
    byGroup.set(g, [...(byGroup.get(g) ?? []), f]);
  }
  return [...byGroup].map(([group, files]) => ({ group, files }));
}

export function dupeSavings(): { files: number; bytes: number } {
  let files = 0;
  let bytes = 0;
  for (const k of picked) {
    const g = dupes.result?.groups[Number(k.split(":")[0])];
    if (g) {
      files++;
      bytes += g.bytes_each;
    }
  }
  return { files, bytes };
}

export async function removeDupes(dryRun: boolean): Promise<T.CleanReport | null> {
  app.error = "";
  const sel = dupeSelection();
  const fin = await track("dupes-remove", () => api.startRemoveDupes(sel, dryRun));
  if (!fin.ok) fail(fin.error ?? "Removing duplicates failed.");
  dupes.report = await api.getReport();
  return dupes.report;
}

// ---- old files --------------------------------------------------------------------------

export const old = $state({
  roots: [] as string[],
  minSize: 100 * 1024 * 1024,
  minAgeDays: 365,
  result: null as T.OldResult | null,
  report: null as T.CleanReport | null,
});
/** Ticked files, as positions in `old.result.files`. Nothing is ever ticked for you. */
export const oldPicked = new SvelteSet<number>();

export async function findOld() {
  app.error = "";
  app.notice = "";
  oldPicked.clear();
  old.result = null;
  old.report = null;
  const fin = await track("old-find", () => api.startFindOld(old.roots, old.minSize, old.minAgeDays));
  if (fin.cancelled) {
    app.notice = "Search cancelled.";
    return;
  }
  if (!fin.ok) return fail(fin.error ?? "The search failed.");
  old.result = await api.getOld();
}

export async function removeOld(dryRun: boolean) {
  app.error = "";
  const chosen = [...oldPicked].sort((a, b) => a - b);
  const fin = await track("old-remove", () => api.startRemoveOld(chosen, dryRun));
  if (!fin.ok) fail(fin.error ?? "Moving the files failed.");
  old.report = await api.getReport();
}

// ---- disk space -------------------------------------------------------------------------

export const usage = $state({
  places: [] as string[],
  view: null as T.UsageView | null,
  largest: [] as T.LargeFile[],
  explanation: null as T.Explanation | null,
});

export async function loadUsagePlaces() {
  try {
    usage.places = await api.usagePlaces();
  } catch (e) {
    fail(e);
  }
}

export async function measureUsage(root: string) {
  app.error = "";
  app.notice = "";
  usage.view = null;
  usage.largest = [];
  usage.explanation = null;
  const fin = await track("usage", () => api.startUsage(root));
  if (!fin.ok) return fail(fin.error ?? "Measuring failed.");
  if (fin.cancelled) {
    app.notice = "Measuring cancelled.";
    return;
  }
  usage.view = await api.usageView(0);
  usage.largest = await api.usageLargest();
  usage.explanation = await api.usageExplain().catch(() => null);
}

export async function openUsageFolder(id: number) {
  const view = await api.usageView(id);
  if (view) usage.view = view;
}

// ---- broken shortcuts -------------------------------------------------------------------

export const shortcuts = $state({
  result: null as T.ShortcutReport | null,
  report: null as T.CleanReport | null,
  busy: false,
});

export async function findShortcuts() {
  app.error = "";
  shortcuts.report = null;
  shortcuts.busy = true;
  try {
    shortcuts.result = await api.findShortcuts();
  } catch (e) {
    fail(e);
  } finally {
    shortcuts.busy = false;
  }
}

export async function removeShortcuts(indices: number[], dryRun: boolean) {
  app.error = "";
  shortcuts.busy = true;
  try {
    shortcuts.report = await api.removeShortcuts(indices, dryRun);
    if (!dryRun) shortcuts.result = await api.findShortcuts();
  } catch (e) {
    fail(e);
  } finally {
    shortcuts.busy = false;
  }
}

/** What the system calls "show this file in its folder". */
export function revealLabel(): string {
  const os = app.info?.os;
  return os === "windows" ? "Show in Explorer" : os === "macos" ? "Show in Finder" : "Show in folder";
}

export async function reveal(show: () => Promise<void>) {
  app.error = "";
  try {
    await show();
  } catch (e) {
    fail(e);
  }
}

export function applyTheme(theme: T.Theme | undefined) {
  const root = document.documentElement;
  if (!theme || theme === "system") root.removeAttribute("data-theme");
  else root.dataset.theme = theme;
}
