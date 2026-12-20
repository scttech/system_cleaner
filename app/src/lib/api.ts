// The only file that talks to the backend. Everything else renders state.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import type * as T from "./types";

export const api = {
  appInfo: () => invoke<T.AppInfo>("app_info"),
  getDisclaimer: () => invoke<T.DisclaimerInfo>("get_disclaimer"),
  acceptDisclaimer: () => invoke<void>("accept_disclaimer"),
  pendingCrash: () => invoke<T.CrashNotice | null>("pending_crash"),
  dismissCrash: () => invoke<void>("dismiss_crash"),
  dataLocation: () => invoke<T.DataLocation>("data_location"),
  moveData: (folder: string | null) => invoke<void>("move_data", { folder }),
  useDefaultData: () => invoke<void>("use_default_data"),
  getSettings: () => invoke<T.Settings>("get_settings"),
  saveSettings: (settings: T.Settings) => invoke<void>("save_settings", { settings }),
  restoreAdvancedDefaults: () => invoke<void>("restore_advanced_defaults"),
  scheduleStatus: () => invoke<T.ScheduleStatus>("schedule_status"),
  saveSchedule: (schedule: T.ScheduleSettings, password: string | null) =>
    invoke<void>("save_schedule", { schedule, password }),
  sendTestEmail: (email: T.EmailSettings, password: string | null) =>
    invoke<void>("send_test_email", { email, password }),
  forgetEmailPassword: () => invoke<void>("forget_email_password"),
  updateSupport: () => invoke<T.UpdateSupport>("update_support"),
  checkUpdate: () => invoke<T.AvailableUpdate | null>("check_update"),
  installUpdate: () => invoke<void>("install_update"),
  openDownloadPage: () => invoke<void>("open_download_page"),
  listTargets: () => invoke<T.TargetInfo[]>("list_targets"),
  cancel: (opId: string) => invoke<void>("cancel", { opId }),
  startScan: () => invoke<string>("start_scan"),
  getScan: () => invoke<T.ScanResult | null>("get_scan"),
  planSummary: (selection: T.CategorySelection[]) => invoke<T.PlanSummary>("plan_summary", { selection }),
  startClean: (selection: T.CategorySelection[], dryRun: boolean) =>
    invoke<string>("start_clean", { selection, dryRun }),
  getReport: () => invoke<T.CleanReport | null>("get_report"),
  startFindDupes: (roots: string[], minSize: number) => invoke<string>("start_find_dupes", { roots, minSize }),
  getDupes: () => invoke<T.DupeResult | null>("get_dupes"),
  suggestDupes: (strategy: "oldest" | "newest" | "shortest") =>
    invoke<T.GroupSelection[]>("suggest_dupes", { strategy }),
  startRemoveDupes: (selection: T.GroupSelection[], dryRun: boolean) =>
    invoke<string>("start_remove_dupes", { selection, dryRun }),
  startFindOld: (roots: string[], minSize: number, minAgeDays: number) =>
    invoke<string>("start_find_old", { roots, minSize, minAgeDays }),
  getOld: () => invoke<T.OldResult | null>("get_old"),
  startRemoveOld: (indices: number[], dryRun: boolean) =>
    invoke<string>("start_remove_old", { indices, dryRun }),
  revealOld: (file: number) => invoke<void>("reveal_old", { file }),
  previewDupe: (group: number) => invoke<T.Preview>("preview_dupe", { group }),
  revealDupe: (group: number, file: number) => invoke<void>("reveal_dupe", { group, file }),
  revealUsage: (id: number) => invoke<void>("reveal_usage", { id }),
  usagePlaces: () => invoke<string[]>("usage_places"),
  startUsage: (root: string) => invoke<string>("start_usage", { root }),
  usageView: (id: number) => invoke<T.UsageView | null>("usage_view", { id }),
  usageLargest: () => invoke<T.LargeFile[]>("usage_largest"),
  usageExplain: () => invoke<T.Explanation | null>("usage_explain"),
  findShortcuts: () => invoke<T.ShortcutReport>("find_shortcuts"),
  backgroundBrowsers: () => invoke<string[]>("background_browsers"),
  stopBrowser: (browser: string) => invoke<number>("stop_browser", { browser }),
  revealShortcut: (index: number) => invoke<void>("reveal_shortcut", { index }),
  removeShortcuts: (indices: number[], dryRun: boolean) =>
    invoke<T.CleanReport>("remove_shortcuts", { indices, dryRun }),
  startupPrograms: () => invoke<T.ProgramReport>("startup_programs"),
  openInstalledApps: () => invoke<void>("open_installed_apps"),
  revealLeftover: (name: string) => invoke<void>("reveal_leftover", { name }),
  systemTasks: () => invoke<T.SystemTask[]>("system_tasks"),
  runSystemTask: (id: string) => invoke<T.SystemOutcome>("run_system_task", { id }),
  findPrivacy: () => invoke<T.PrivacyItem[]>("find_privacy"),
  clearPrivacy: (ids: string[], dryRun: boolean) =>
    invoke<T.CleanReport>("clear_privacy", { ids, dryRun }),
  removeLeftover: (name: string) => invoke<T.CleanReport>("remove_leftover", { name }),
  removeStartup: (id: string) => invoke<void>("remove_startup", { id }),
  listStartup: () => invoke<T.StartupEntry[]>("list_startup"),
  setStartup: (id: string, enabled: boolean) => invoke<void>("set_startup", { id, enabled }),
  cleanupSummary: () => invoke<T.Summary>("cleanup_summary"),
  history: () => invoke<T.Change[]>("history"),
  undo: (id: string, dryRun: boolean) => invoke<T.UndoReply>("undo_change", { id, dryRun }),
  insights: () => invoke<T.Insights>("get_insights"),
};

/** Opens the system folder picker. Returns the chosen folders (empty if cancelled). */
export async function pickFolders(multiple: boolean): Promise<string[]> {
  const r = await open({ directory: true, multiple });
  return r == null ? [] : Array.isArray(r) ? r : [r];
}

/**
 * Starts a background operation and follows it to the end. Listeners are attached *before*
 * the operation starts, so a fast one cannot finish unseen.
 */
export async function runOp(
  start: () => Promise<string>,
  onProgress: (p: T.Progress) => void,
  onStarted?: (opId: string) => void,
): Promise<T.Finished> {
  let opId: string | null = null;
  const early: T.Progress[] = [];
  const earlyDone: T.Finished[] = [];
  let resolve!: (f: T.Finished) => void;
  const done = new Promise<T.Finished>((r) => (resolve = r));
  const offProgress = await listen<T.Progress>("progress", (e) => {
    if (opId === null) early.push(e.payload);
    else if (e.payload.op_id === opId) onProgress(e.payload);
  });
  const offDone = await listen<T.Finished>("finished", (e) => {
    if (opId === null) earlyDone.push(e.payload);
    else if (e.payload.op_id === opId) resolve(e.payload);
  });
  try {
    opId = await start();
    onStarted?.(opId);
    early.filter((p) => p.op_id === opId).forEach(onProgress);
    const already = earlyDone.find((f) => f.op_id === opId);
    if (already) resolve(already);
    return await done;
  } finally {
    offProgress();
    offDone();
  }
}
