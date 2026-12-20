//! Tauri adapter for Tidy. Every command is a thin wrapper over `tidy-core`: no scanning,
//! safety or cleanup logic lives here.
//!
//! The UI never sends file paths back. The adapter keeps the last scan and duplicate
//! results, and the UI refers to items by index, so a plan can only ever contain paths the
//! core itself found. Every plan still goes through the core executors and `safety::authorize`.

mod ops;
mod state;
mod update;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use tidy_core::advanced::{self, AdvancedRules};
use tidy_core::audit::AuditLog;
use tidy_core::clean::{ExecOptions, Executor, OsDisposer};
use tidy_core::crash::{self, CrashReport, CrashStore};
use tidy_core::datadir::DataDir;
use tidy_core::dupes::{self, DupeExecutor, DupeOptions, DupeResult};
use tidy_core::insights;
use tidy_core::journal::Change;
use tidy_core::leftover_clean;
use tidy_core::oldfiles::{self, OldOptions, OldResult, RemoveOptions};
use tidy_core::plan::{CleanPlan, CleanReport, DeleteMode, PlanItem, ScanResult, PLAN_VERSION};
use tidy_core::preview::{self, Preview};
use tidy_core::privacy;
use tidy_core::safety::Policy;
use tidy_core::scan::{scan, ScanOptions};
use tidy_core::schedule::{self, EmailSettings, LastScan, ScanSummary, ScheduleSettings};
use tidy_core::settings::{self, Settings};
use tidy_core::shortcut_clean::{self, ShortcutDirs};
use tidy_core::startup::{self, StartupEntry};
use tidy_core::summary::{self, Summary};
use tidy_core::system_clean;
use tidy_core::targets::{self, Locations};
use tidy_core::undo::{self, UndoFailure, UndoSummary};
use tidy_core::usage;
use tidy_notify::{Keychain, Passwords};

use state::Shared;

type Res<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

#[derive(Serialize)]
struct AppInfo {
    version: &'static str,
    license: &'static str,
    short_disclaimer: &'static str,
    os: &'static str,
    audit_log: String,
    settings_file: String,
    change_journal: String,
}

#[tauri::command]
fn app_info(s: State<'_, Shared>) -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        license: "MIT",
        short_disclaimer: settings::DISCLAIMER_SHORT,
        os: std::env::consts::OS,
        audit_log: AuditLog::default_path()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        settings_file: s.settings().path().display().to_string(),
        change_journal: s.journal().dir().display().to_string(),
    }
}

#[derive(Serialize)]
struct DisclaimerInfo {
    version: u32,
    title: &'static str,
    paragraphs: &'static [&'static str],
    checkbox: &'static str,
    accepted: bool,
}

#[tauri::command]
fn get_disclaimer(s: State<'_, Shared>) -> DisclaimerInfo {
    DisclaimerInfo {
        version: settings::DISCLAIMER_VERSION,
        title: settings::DISCLAIMER_TITLE,
        paragraphs: settings::DISCLAIMER_PARAGRAPHS,
        checkbox: settings::DISCLAIMER_CHECKBOX,
        accepted: s.settings().load().disclaimer_accepted(),
    }
}

#[tauri::command]
fn accept_disclaimer(s: State<'_, Shared>) -> Res<()> {
    let mut cur = s.settings().load();
    cur.accept_disclaimer();
    s.settings().save(&cur).map_err(err)
}

/// The crash report from an earlier run, if the person has not dismissed it yet.
#[tauri::command]
fn pending_crash() -> Option<CrashNotice> {
    let store = CrashStore::open_default()?;
    let report = store.pending()?;
    Some(CrashNotice {
        report,
        file: store.dismissed_path().display().to_string(),
    })
}

#[derive(Serialize)]
struct CrashNotice {
    report: CrashReport,
    /// Where the report will be after it is dismissed.
    file: String,
}

#[tauri::command]
fn dismiss_crash() -> Res<()> {
    match CrashStore::open_default() {
        Some(store) => store.dismiss().map_err(err),
        None => Ok(()),
    }
}

#[tauri::command]
fn get_settings(s: State<'_, Shared>) -> Settings {
    s.settings().load()
}

#[tauri::command]
fn save_settings(s: State<'_, Shared>, settings: Settings) -> Res<()> {
    // The disclaimer record is only ever written by `accept_disclaimer`, and the schedule
    // only by `save_schedule`, which also tells the operating system.
    let current = s.settings().load();
    let mut next = settings;
    next.disclaimer = current.disclaimer;
    next.schedule = current.schedule;
    next.advanced.normalize();
    s.settings().save(&next).map_err(err)?;
    forget_stale_scan(&s, &current.advanced, &next.advanced);
    Ok(())
}

#[tauri::command]
fn restore_advanced_defaults(s: State<'_, Shared>) -> Res<()> {
    let mut next = s.settings().load();
    let before = std::mem::take(&mut next.advanced);
    next.system_cleanup = false;
    s.settings().save(&next).map_err(err)?;
    forget_stale_scan(&s, &before, &next.advanced);
    Ok(())
}

/// A scan records how each category would be removed. If that has changed, the scan must
/// not be used: the confirmation could promise the Trash and then delete permanently.
fn forget_stale_scan(s: &Shared, before: &AdvancedRules, after: &AdvancedRules) {
    if before.trash_instead != after.trash_instead {
        *s.scan.lock().unwrap() = None;
    }
}

/// The built-in categories with the person's choices applied.
fn configured_targets(loc: &Locations, cfg: &Settings) -> Vec<targets::Target> {
    let mut all = targets::builtin(loc);
    cfg.advanced.apply_to_targets(&mut all);
    all
}

#[derive(Serialize)]
struct TargetInfo {
    id: String,
    label: String,
    risk: tidy_core::plan::Risk,
    default_age_secs: Option<u64>,
    can_use_trash: bool,
}

#[derive(Serialize)]
struct DataLocation {
    dir: String,
    is_default: bool,
    /// Why the chosen folder cannot be used right now, if it cannot.
    problem: Option<String>,
}

#[tauri::command]
fn data_location() -> Res<DataLocation> {
    let data = DataDir::system().map_err(err)?;
    let dir = data
        .configured()
        .unwrap_or_else(|_| data.default_dir().to_path_buf());
    Ok(DataLocation {
        is_default: dir == data.default_dir(),
        dir: dir.display().to_string(),
        problem: data.available().err().map(err),
    })
}

fn idle(s: &Shared) -> Res<()> {
    if s.busy() {
        return Err("Wait for the current operation to finish first.".into());
    }
    Ok(())
}

/// Moves Tidy's records into `folder`, or back to the default folder if there is none.
#[tauri::command]
fn move_data(s: State<'_, Shared>, folder: Option<String>) -> Res<()> {
    idle(&s)?;
    let data = DataDir::system().map_err(err)?;
    match folder {
        Some(folder) => {
            let loc = Locations::detect().ok_or("could not locate your user folders")?;
            let cleaned: Vec<PathBuf> = targets::builtin(&loc)
                .into_iter()
                .flat_map(|t| t.roots)
                .collect();
            data.move_into(
                &PathBuf::from(folder),
                &Policy::for_selected_roots(),
                &cleaned,
            )
            .map(|_| ())
            .map_err(err)
        }
        None => data.move_to_default().map_err(err),
    }
}

/// For when the chosen folder is gone: use the default one again without copying.
#[tauri::command]
fn use_default_data(s: State<'_, Shared>) -> Res<()> {
    idle(&s)?;
    DataDir::system().map_err(err)?.use_default().map_err(err)
}

#[tauri::command]
fn list_targets() -> Res<Vec<TargetInfo>> {
    let loc = Locations::detect().ok_or("could not locate your user folders")?;
    Ok(targets::builtin(&loc)
        .into_iter()
        .map(|t| TargetInfo {
            default_age_secs: t.min_age.map(|d| d.as_secs()),
            can_use_trash: advanced::can_use_trash(&t),
            id: t.id,
            label: t.label,
            risk: t.risk,
        })
        .collect())
}

#[tauri::command]
fn cancel(s: State<'_, Shared>, op_id: String) {
    s.cancel(&op_id);
}

// ---- Scan and clean ----------------------------------------------------------------

#[tauri::command]
fn start_scan(app: AppHandle, s: State<'_, Shared>) -> Res<String> {
    let loc = Locations::detect().ok_or("could not locate your user folders")?;
    let cfg = s.settings().load();
    let shared = s.inner().clone();
    Ok(ops::spawn(&app, s.inner(), move |sink, cancel| {
        let targets = configured_targets(&loc, &cfg);
        let options = ScanOptions {
            include_advanced: cfg.show_advanced,
            ages: cfg.age_policy(),
            detect_in_use: cfg.detect_in_use,
        };
        let result =
            scan(&targets, &Policy::for_current_os(), &options, sink, cancel).map_err(err)?;
        *shared.scan.lock().unwrap() = Some(result);
        Ok(())
    }))
}

#[tauri::command]
fn get_scan(s: State<'_, Shared>) -> Option<ScanResult> {
    s.scan.lock().unwrap().clone()
}

#[derive(Deserialize)]
struct CategorySelection {
    target_id: String,
    /// Indices into that category's `items`.
    indices: Vec<usize>,
}

/// A plan from indices into the stored scan. Anything out of range, repeated, or excluded
/// in Settings is dropped.
fn build_plan(s: &Shared, selection: &[CategorySelection]) -> Res<CleanPlan> {
    let cfg = s.settings().load();
    let guard = s.scan.lock().unwrap();
    let scan = guard
        .as_ref()
        .ok_or("there is no scan to clean; scan first")?;
    let mut items = Vec::new();
    for sel in selection {
        let Some(cat) = scan
            .categories
            .iter()
            .find(|c| c.target_id == sel.target_id)
        else {
            continue;
        };
        let mut seen = std::collections::HashSet::new();
        for &i in &sel.indices {
            let Some(item) = cat.items.get(i) else {
                continue;
            };
            if !seen.insert(i) || cfg.is_excluded(&item.path) {
                continue;
            }
            items.push(PlanItem {
                target_id: cat.target_id.clone(),
                path: item.path.clone(),
                bytes: item.bytes,
            });
        }
    }
    Ok(CleanPlan {
        version: PLAN_VERSION,
        items,
    })
}

#[derive(Serialize)]
struct PlanSummary {
    items: usize,
    bytes: u64,
    permanent_items: usize,
    trash_items: usize,
    /// Cautions for the categories involved, so the confirmation can show them.
    warnings: Vec<String>,
}

#[tauri::command]
fn plan_summary(s: State<'_, Shared>, selection: Vec<CategorySelection>) -> Res<PlanSummary> {
    let plan = build_plan(&s, &selection)?;
    let guard = s.scan.lock().unwrap();
    let scan = guard.as_ref().ok_or("there is no scan")?;
    let mut sum = PlanSummary {
        items: plan.items.len(),
        bytes: plan.total_bytes(),
        permanent_items: 0,
        trash_items: 0,
        warnings: Vec::new(),
    };
    for cat in &scan.categories {
        let n = plan
            .items
            .iter()
            .filter(|i| i.target_id == cat.target_id)
            .count();
        if n == 0 {
            continue;
        }
        match cat.mode {
            DeleteMode::PermanentCache => sum.permanent_items += n,
            DeleteMode::Trash => sum.trash_items += n,
        }
        if let Some(w) = cat.impact.as_ref().and_then(|i| i.warning.as_ref()) {
            sum.warnings.push(format!("{}: {w}", cat.label));
        }
    }
    Ok(sum)
}

#[tauri::command]
fn start_clean(
    app: AppHandle,
    s: State<'_, Shared>,
    selection: Vec<CategorySelection>,
    dry_run: bool,
) -> Res<String> {
    let plan = build_plan(&s, &selection)?;
    let loc = Locations::detect().ok_or("could not locate your user folders")?;
    let cfg = s.settings().load();
    let audit = AuditLog::open_default().map_err(err)?;
    let shared = s.inner().clone();
    Ok(ops::spawn(&app, s.inner(), move |sink, cancel| {
        let targets = configured_targets(&loc, &cfg);
        let policy = Policy::for_current_os();
        let report = Executor::new(&targets, &policy, &OsDisposer, &audit)
            .with_options(ExecOptions {
                dry_run,
                ages: cfg.age_policy(),
                detect_in_use: cfg.detect_in_use,
            })
            .run(&plan, sink, cancel);
        match report {
            Ok(r) => {
                *shared.report.lock().unwrap() = Some(r);
                Ok(())
            }
            Err(tidy_core::clean::ExecError::Audit { source, report }) => {
                *shared.report.lock().unwrap() = Some(*report);
                Err(format!(
                    "The run was stopped because the audit log could not be written: {source}"
                ))
            }
            Err(e) => Err(err(e)),
        }
    }))
}

#[tauri::command]
fn get_report(s: State<'_, Shared>) -> Option<CleanReport> {
    s.report.lock().unwrap().clone()
}

// ---- Duplicates --------------------------------------------------------------------

#[tauri::command]
fn start_find_dupes(
    app: AppHandle,
    s: State<'_, Shared>,
    roots: Vec<String>,
    min_size: u64,
) -> Res<String> {
    let roots: Vec<PathBuf> = roots.into_iter().map(PathBuf::from).collect();
    let mut options = DupeOptions::new(roots);
    options.min_size = min_size.max(1);
    s.settings().load().advanced.apply_to_dupes(&mut options);
    let shared = s.inner().clone();
    Ok(ops::spawn(&app, s.inner(), move |sink, cancel| {
        let result =
            dupes::find(&options, &Policy::for_selected_roots(), sink, cancel).map_err(err)?;
        let roots = options
            .roots
            .iter()
            .filter_map(|r| std::path::absolute(r).ok())
            .collect();
        *shared.dupes.lock().unwrap() = Some((result, roots));
        Ok(())
    }))
}

#[tauri::command]
fn get_dupes(s: State<'_, Shared>) -> Option<DupeResult> {
    s.dupes.lock().unwrap().as_ref().map(|(r, _)| r.clone())
}

#[derive(Serialize, Deserialize)]
struct GroupSelection {
    group: usize,
    /// Indices into that group's `files` to move to the Trash.
    files: Vec<usize>,
}

/// Which copies to tick if the person asks to keep the oldest, newest or shortest-path one in
/// every group. The decision is the core's (`suggest_keep`); the UI only shows it as ticks.
#[tauri::command]
fn suggest_dupes(s: State<'_, Shared>, strategy: String) -> Res<Vec<GroupSelection>> {
    use tidy_core::dupes::{suggest_keep, KeepStrategy};
    let strategy = match strategy.as_str() {
        "oldest" => KeepStrategy::Oldest,
        "newest" => KeepStrategy::Newest,
        "shortest" => KeepStrategy::ShortestPath,
        other => return Err(format!("unknown strategy '{other}'")),
    };
    let guard = s.dupes.lock().unwrap();
    let (result, _) = guard.as_ref().ok_or("there are no duplicate results")?;
    Ok(result
        .groups
        .iter()
        .enumerate()
        .map(|(group, g)| {
            let keep = suggest_keep(g, strategy);
            GroupSelection {
                group,
                files: (0..g.files.len()).filter(|i| *i != keep).collect(),
            }
        })
        .collect())
}

#[tauri::command]
fn start_remove_dupes(
    app: AppHandle,
    s: State<'_, Shared>,
    selection: Vec<GroupSelection>,
    dry_run: bool,
) -> Res<String> {
    let cfg = s.settings().load();
    let plan = {
        let guard = s.dupes.lock().unwrap();
        let (result, roots) = guard
            .as_ref()
            .ok_or("there are no duplicate results; search first")?;
        let mut remove = Vec::new();
        for sel in &selection {
            let group = result
                .groups
                .get(sel.group)
                .ok_or("that duplicate group no longer exists")?;
            for &i in &sel.files {
                let f = group.files.get(i).ok_or("that file is not in the group")?;
                if !cfg.is_excluded(&f.path.0) {
                    remove.push(f.path.0.clone());
                }
            }
        }
        dupes::plan_from_selection(result, roots, &remove).map_err(err)?
    };
    let audit = AuditLog::open_default().map_err(err)?;
    let shared = s.inner().clone();
    Ok(ops::spawn(&app, s.inner(), move |sink, cancel| {
        let policy = Policy::for_selected_roots();
        let report = DupeExecutor::new(&policy, &OsDisposer, &audit)
            .with_options(ExecOptions {
                dry_run,
                detect_in_use: cfg.detect_in_use,
                ..Default::default()
            })
            .run(&plan, sink, cancel);
        match report {
            Ok(r) => {
                *shared.report.lock().unwrap() = Some(r);
                Ok(())
            }
            Err(tidy_core::clean::ExecError::Audit { source, report }) => {
                *shared.report.lock().unwrap() = Some(*report);
                Err(format!(
                    "The run was stopped because the audit log could not be written: {source}"
                ))
            }
            Err(e) => Err(err(e)),
        }
    }))
}

// ---- Old files -----------------------------------------------------------------------

#[tauri::command]
fn start_find_old(
    app: AppHandle,
    s: State<'_, Shared>,
    roots: Vec<String>,
    min_size: u64,
    min_age_days: u64,
) -> String {
    let cfg = s.settings().load();
    let mut options = OldOptions::new(roots.into_iter().map(PathBuf::from).collect());
    options.min_size = min_size;
    options.min_age = std::time::Duration::from_secs(min_age_days.saturating_mul(86_400));
    options
        .skip_dir_names
        .extend(cfg.advanced.dupe_skip_folders.iter().cloned());
    let shared = s.inner().clone();
    *shared.old.lock().unwrap() = None;
    ops::spawn(&app, s.inner(), move |sink, cancel| {
        let mut result =
            oldfiles::find(&options, &Policy::for_selected_roots(), sink, cancel).map_err(err)?;
        result.files.retain(|f| !cfg.is_excluded(&f.path.0));
        *shared.old.lock().unwrap() = Some(result);
        Ok(())
    })
}

#[tauri::command]
fn get_old(s: State<'_, Shared>) -> Option<OldResult> {
    s.old.lock().unwrap().clone()
}

/// Moves the chosen files (positions in the last search) to the Trash.
#[tauri::command]
fn start_remove_old(
    app: AppHandle,
    s: State<'_, Shared>,
    indices: Vec<usize>,
    dry_run: bool,
) -> Res<String> {
    let cfg = s.settings().load();
    let result = s
        .old
        .lock()
        .unwrap()
        .clone()
        .ok_or("there are no results; search first")?;
    let chosen: Vec<PathBuf> = indices
        .iter()
        .filter_map(|&i| result.files.get(i))
        .filter(|f| !cfg.is_excluded(&f.path.0))
        .map(|f| f.path.0.clone())
        .collect();
    let audit = AuditLog::open_default().map_err(err)?;
    let shared = s.inner().clone();
    Ok(ops::spawn(&app, s.inner(), move |sink, cancel| {
        let report = oldfiles::remove(
            &result,
            &chosen,
            &Policy::for_selected_roots(),
            &OsDisposer,
            &audit,
            RemoveOptions {
                dry_run,
                detect_in_use: cfg.detect_in_use,
            },
            sink,
            cancel,
        );
        match report {
            Ok(r) => {
                *shared.report.lock().unwrap() = Some(r);
                Ok(())
            }
            Err(tidy_core::clean::ExecError::Audit { source, report }) => {
                *shared.report.lock().unwrap() = Some(*report);
                Err(format!(
                    "The run was stopped because the audit log could not be written: {source}"
                ))
            }
            Err(e) => Err(err(e)),
        }
    }))
}

#[tauri::command]
fn reveal_old(s: State<'_, Shared>, file: usize) -> Res<()> {
    let path = s
        .old
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|r| r.files.get(file))
        .map(|f| f.path.0.clone())
        .ok_or("that file is no longer in the results")?;
    reveal(&path)
}

// ---- Disk space (read-only) ----------------------------------------------------------

/// Quick choices for what to measure: the local drives (or `/`) and the home folder.
#[tauri::command]
fn usage_places() -> Res<Vec<String>> {
    let loc = Locations::detect().ok_or("could not locate your user folders")?;
    let mut places = loc.local_drives;
    if places.is_empty() {
        places.push(PathBuf::from("/"));
    }
    places.push(loc.home);
    Ok(places.iter().map(|p| p.display().to_string()).collect())
}

#[tauri::command]
fn start_usage(app: AppHandle, s: State<'_, Shared>, root: String) -> String {
    let shared = s.inner().clone();
    // Free the previous result before building another one.
    *shared.usage.lock().unwrap() = None;
    ops::spawn(&app, s.inner(), move |sink, cancel| {
        match usage::analyze(&PathBuf::from(root), sink, cancel) {
            Ok(u) => {
                *shared.usage.lock().unwrap() = Some(u);
                Ok(())
            }
            Err(usage::UsageError::Cancelled) => Ok(()),
            Err(e) => Err(err(e)),
        }
    })
}

#[tauri::command]
fn usage_view(s: State<'_, Shared>, id: usize) -> Option<usage::View> {
    s.usage.lock().unwrap().as_ref()?.view(id)
}

/// Plain-language notes on the big things in the last measurement.
#[tauri::command]
fn usage_explain(s: State<'_, Shared>) -> Option<usage::Explanation> {
    let me = std::env::var("USERNAME").unwrap_or_default();
    Some(s.usage.lock().unwrap().as_ref()?.explain(&me))
}

#[tauri::command]
fn usage_largest(s: State<'_, Shared>) -> Vec<usage::LargeFile> {
    let limit = s.settings().load().advanced.largest_files;
    s.usage
        .lock()
        .unwrap()
        .as_ref()
        .map(|u| u.largest_files(limit.min(usage::FILES_PER_FOLDER)))
        .unwrap_or_default()
}

/// A look at the contents of a duplicate group. Every copy is identical, so the first one
/// that is still there will do.
#[tauri::command]
async fn preview_dupe(s: State<'_, Shared>, group: usize) -> Res<Preview> {
    let paths: Vec<PathBuf> = s
        .dupes
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|(r, _)| r.groups.get(group))
        .map(|g| g.files.iter().map(|f| f.path.0.clone()).collect())
        .ok_or("that duplicate group no longer exists")?;
    tauri::async_runtime::spawn_blocking(move || {
        let path = paths.iter().find(|p| p.is_file()).unwrap_or(&paths[0]);
        preview::preview(path)
    })
    .await
    .map_err(err)
}

// ---- Show in the file manager ---------------------------------------------------------

/// Opens the folder holding `path` with it highlighted. Never opens or runs the item.
fn reveal(path: &std::path::Path) -> Res<()> {
    if std::fs::symlink_metadata(path).is_err() {
        return Err(format!("{} is no longer there.", path.display()));
    }
    tauri_plugin_opener::reveal_item_in_dir(path).map_err(err)
}

#[tauri::command]
fn reveal_dupe(s: State<'_, Shared>, group: usize, file: usize) -> Res<()> {
    let path = s
        .dupes
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|(r, _)| r.groups.get(group)?.files.get(file))
        .map(|f| f.path.0.clone())
        .ok_or("that file is no longer in the results")?;
    reveal(&path)
}

#[tauri::command]
fn reveal_usage(s: State<'_, Shared>, id: usize) -> Res<()> {
    let path = s
        .usage
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|u| u.path(id))
        .ok_or("that item is no longer in the results")?;
    reveal(&path)
}

// ---- Broken shortcuts ------------------------------------------------------------------

#[tauri::command]
async fn find_shortcuts(s: State<'_, Shared>) -> Res<insights::shortcuts::ShortcutReport> {
    let report = tauri::async_runtime::spawn_blocking(insights::shortcuts::report)
        .await
        .map_err(err)?
        .ok_or("broken shortcuts are only checked on Windows")?;
    *s.shortcuts.lock().unwrap() = Some(report.clone());
    Ok(report)
}

/// Opens the folder of one broken shortcut with it highlighted, so the user can delete it in
/// File Explorer, which asks Windows for administrator permission itself when a shared
/// folder needs it. Tidy never runs elevated. Only shortcuts in the last report qualify.
#[tauri::command]
fn reveal_shortcut(s: State<'_, Shared>, index: usize) -> Res<()> {
    let path = s
        .shortcuts
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|r| r.broken.get(index))
        .map(|b| b.shortcut.0.clone())
        .ok_or("that shortcut is no longer in the results")?;
    reveal(&path)
}

/// Moves the chosen shortcuts (positions in the last report) to the Recycle Bin.
#[tauri::command]
async fn remove_shortcuts(
    s: State<'_, Shared>,
    indices: Vec<usize>,
    dry_run: bool,
) -> Res<CleanReport> {
    let cfg = s.settings().load();
    let paths: Vec<PathBuf> = {
        let guard = s.shortcuts.lock().unwrap();
        let report = guard.as_ref().ok_or("look for broken shortcuts first")?;
        indices
            .iter()
            .filter_map(|&i| report.broken.get(i))
            .filter(|b| b.removable && !cfg.is_excluded(&b.shortcut.0))
            .map(|b| b.shortcut.0.clone())
            .collect()
    };
    let dirs = ShortcutDirs::system().ok_or("shortcuts are only cleaned on Windows")?;
    let audit = AuditLog::open_default().map_err(err)?;
    tauri::async_runtime::spawn_blocking(move || {
        shortcut_clean::remove(
            &paths,
            &dirs,
            &Policy::for_selected_roots(),
            &OsDisposer,
            &audit,
            dry_run,
            &tidy_core::scan::CancelToken::new(),
        )
        .map_err(err)
    })
    .await
    .map_err(err)?
}

// ---- Browser cookies and history -------------------------------------------------------

#[tauri::command]
async fn find_privacy() -> Res<Vec<privacy::Item>> {
    tauri::async_runtime::spawn_blocking(|| {
        privacy::find(&privacy::installed(), &privacy::running())
    })
    .await
    .map_err(err)
}

/// Ids of browsers that are running with no window, so Tidy could stop them.
#[tauri::command]
async fn background_browsers() -> Vec<String> {
    tauri::async_runtime::spawn_blocking(|| {
        privacy::background_only()
            .into_iter()
            .map(|b| b.id().to_string())
            .collect()
    })
    .await
    .unwrap_or_default()
}

/// Stops a browser that is only running in the background (no window), so its files can be
/// cleared. Core checks again that it has no window. Only the browser id comes from the UI.
#[tauri::command]
async fn stop_browser(browser: String) -> Res<usize> {
    let audit = AuditLog::open_default().map_err(err)?;
    tauri::async_runtime::spawn_blocking(move || {
        let b = privacy::Browser::from_id(&browser).ok_or("unknown browser")?;
        privacy::stop_browser(b, &audit).map_err(err)
    })
    .await
    .map_err(err)?
}

/// Moves the chosen cookies and history to the Recycle Bin. The files are looked up again
/// from the ids, and so is whether each browser is open.
#[tauri::command]
async fn clear_privacy(s: State<'_, Shared>, ids: Vec<String>, dry_run: bool) -> Res<CleanReport> {
    let cfg = s.settings().load();
    let audit = AuditLog::open_default().map_err(err)?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut policy = Policy::for_selected_roots();
        for e in &cfg.exclusions {
            policy.add_tree(&e.0);
        }
        privacy::clear(
            &ids,
            &privacy::find(&privacy::installed(), &privacy::running()),
            &policy,
            &OsDisposer,
            &audit,
            dry_run,
            &tidy_core::scan::CancelToken::new(),
        )
        .map_err(err)
    })
    .await
    .map_err(err)?
}

// ---- System cleanup ------------------------------------------------------------------

#[tauri::command]
fn system_tasks() -> Vec<system_clean::Task> {
    system_clean::available()
}

/// One at a time: two permission prompts at once would be easy to confuse.
static SYSTEM_TASK_RUNNING: AtomicBool = AtomicBool::new(false);

/// Runs one of the system's own cleanup tools as administrator. Only if the person has
/// turned this on, and only by id: the UI cannot supply a command.
#[tauri::command]
async fn run_system_task(s: State<'_, Shared>, id: String) -> Res<system_clean::Outcome> {
    if !s.settings().load().system_cleanup {
        return Err("Turn on system cleanup in Settings first.".into());
    }
    let audit = AuditLog::open_default().map_err(err)?;
    if SYSTEM_TASK_RUNNING.swap(true, Ordering::SeqCst) {
        return Err("Wait for the current system cleanup to finish first.".into());
    }
    let done = tauri::async_runtime::spawn_blocking(move || {
        system_clean::run(
            &id,
            &system_clean::available(),
            &system_clean::OsElevator,
            &audit,
            false,
        )
        .map_err(err)
    })
    .await;
    SYSTEM_TASK_RUNNING.store(false, Ordering::SeqCst);
    done.map_err(err)?
}

// ---- Scheduled scans -----------------------------------------------------------------

#[derive(Serialize)]
struct ScheduleStatus {
    has_password: bool,
    last_scan: Option<ScanSummary>,
}

#[tauri::command]
async fn schedule_status(s: State<'_, Shared>) -> Res<ScheduleStatus> {
    let email = s.settings().load().schedule.email;
    tauri::async_runtime::spawn_blocking(move || ScheduleStatus {
        has_password: !email.username.is_empty() && matches!(Keychain.get(&email), Ok(Some(_))),
        last_scan: LastScan::open_default().and_then(|l| l.load()),
    })
    .await
    .map_err(err)
}

/// Saves the schedule and registers it with the operating system. A password, if one was
/// typed, goes to the system keychain and is never sent back to the UI.
#[tauri::command]
async fn save_schedule(
    s: State<'_, Shared>,
    schedule: ScheduleSettings,
    password: Option<String>,
) -> Res<()> {
    let store = s.settings();
    tauri::async_runtime::spawn_blocking(move || {
        let mut cfg = store.load();
        let mut next = schedule;
        next.normalize();
        if next.email.enabled {
            if let Some(what) = next.email.missing() {
                return Err(format!("To send email, fill in {what}."));
            }
        }
        if next.email.signs_in() {
            if let Some(p) = password.filter(|p| !p.is_empty()) {
                Keychain.set(&next.email, &p).map_err(err)?;
            } else if next.email.enabled && Keychain.get(&next.email).map_err(err)?.is_none() {
                return Err("To send email, enter the password for your mail account.".into());
            }
        }
        // Nothing to tell the system if there was no schedule and there still is none.
        let off = schedule::Frequency::Off;
        if next.frequency != off || cfg.schedule.frequency != off {
            let program = schedule::this_program().map_err(err)?;
            schedule::apply(&next, &program).map_err(err)?;
        }
        cfg.schedule = next;
        store.save(&cfg).map_err(err)
    })
    .await
    .map_err(err)?
}

/// Sends a test message with what is on screen. Only runs when the person presses the button.
#[tauri::command]
async fn send_test_email(mut email: EmailSettings, password: Option<String>) -> Res<()> {
    email.normalize();
    tauri::async_runtime::spawn_blocking(move || {
        tidy_notify::send_test(&email, password.as_deref()).map_err(err)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
async fn forget_email_password(s: State<'_, Shared>) -> Res<()> {
    let store = s.settings();
    tauri::async_runtime::spawn_blocking(move || {
        let mut cfg = store.load();
        Keychain.forget(&cfg.schedule.email).map_err(err)?;
        cfg.schedule.email.enabled = false;
        store.save(&cfg).map_err(err)
    })
    .await
    .map_err(err)?
}

// ---- Startup, history, insights ------------------------------------------------------

#[tauri::command]
fn list_startup() -> Res<Vec<StartupEntry>> {
    startup::backend()
        .ok_or("startup entries are not supported on this system")?
        .list()
        .map_err(err)
}

/// Which installed program each startup entry belongs to, and programs installed twice.
#[tauri::command]
async fn startup_programs() -> Res<insights::programs::ProgramReport> {
    let entries = list_startup()?;
    tauri::async_runtime::spawn_blocking(move || insights::programs::report(&entries))
        .await
        .map_err(err)
}

/// Shows a folder an uninstalled program left behind. It is looked up again by name, so the
/// UI never says which path to open.
#[tauri::command]
async fn reveal_leftover(name: String) -> Res<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let installed = insights::programs::installed();
        let found = insights::leftovers::on_this_computer(&installed)
            .into_iter()
            .find(|l| l.name == name)
            .ok_or("that folder is no longer there")?;
        reveal(std::path::Path::new(&found.folder))
    })
    .await
    .map_err(err)?
}

/// Moves one leftover folder to the Recycle Bin. Like [`reveal_leftover`], it is looked up
/// by name.
#[tauri::command]
async fn remove_leftover(s: State<'_, Shared>, name: String) -> Res<CleanReport> {
    let cfg = s.settings().load();
    let audit = AuditLog::open_default().map_err(err)?;
    tauri::async_runtime::spawn_blocking(move || {
        let programs_dir = insights::leftovers::programs_dir()
            .ok_or("leftover folders are only cleaned on Windows")?;
        let installed = insights::programs::installed();
        let found = insights::leftovers::on_this_computer(&installed)
            .into_iter()
            .find(|l| l.name == name)
            .ok_or("that folder is no longer there")?;
        let folder = PathBuf::from(found.folder);
        if cfg.is_excluded(&folder) {
            return Err("You have excluded that folder in Settings.".into());
        }
        let mut policy = Policy::for_selected_roots();
        for e in &cfg.exclusions {
            policy.add_tree(&e.0);
        }
        leftover_clean::remove(
            &[folder],
            &programs_dir,
            &installed,
            &policy,
            &OsDisposer,
            &audit,
            false,
            &tidy_core::scan::CancelToken::new(),
        )
        .map_err(err)
    })
    .await
    .map_err(err)?
}

/// Opens the system's own list of installed programs. Tidy does not uninstall anything.
#[tauri::command]
fn open_installed_apps() -> Res<()> {
    if !cfg!(windows) {
        return Err("This is only available on Windows.".into());
    }
    tauri_plugin_opener::open_url("ms-settings:appsfeatures", None::<&str>).map_err(err)
}

/// Removes a startup entry whose program is gone. The core checks that again, and saves a
/// backup so History can undo it.
#[tauri::command]
fn remove_startup(s: State<'_, Shared>, id: String) -> Res<()> {
    let backend = startup::remover().ok_or("removing entries is only supported on Windows")?;
    let audit = AuditLog::open_default().map_err(err)?;
    startup::remove(backend.as_ref(), &OsDisposer, &audit, &s.journal(), &id)
        .map(|_| ())
        .map_err(err)
}

#[tauri::command]
fn set_startup(s: State<'_, Shared>, id: String, enabled: bool) -> Res<()> {
    let backend = startup::backend().ok_or("startup entries are not supported on this system")?;
    let audit = AuditLog::open_default().map_err(err)?;
    startup::apply(backend.as_ref(), &audit, &s.journal(), &id, enabled).map_err(err)
}

#[tauri::command]
async fn cleanup_summary() -> Res<Summary> {
    let audit = AuditLog::open_default().map_err(err)?;
    tauri::async_runtime::spawn_blocking(move || {
        audit
            .read_all()
            .map(|records| summary::summarize(&records))
            .map_err(err)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
fn history(s: State<'_, Shared>) -> Res<Vec<Change>> {
    s.journal().list().map_err(err)
}

#[derive(Serialize)]
struct UndoReply {
    /// False when the change was refused (already undone, or changed since).
    ok: bool,
    message: String,
    summary: Option<UndoSummary>,
}

#[tauri::command]
fn undo_change(s: State<'_, Shared>, id: String, dry_run: bool) -> Res<UndoReply> {
    let change = s.journal().get(&id).map_err(err)?;
    let audit = AuditLog::open_default().map_err(err)?;
    match undo::undo_change(&s.journal(), &audit, &change, dry_run) {
        Ok(summary) => Ok(UndoReply {
            ok: true,
            message: String::new(),
            summary: Some(summary),
        }),
        Err(UndoFailure::Refused(m)) => Ok(UndoReply {
            ok: false,
            message: m,
            summary: None,
        }),
        Err(e) => Err(err(e)),
    }
}

#[derive(Serialize)]
struct InsightsReply {
    memory: Option<insights::memory::MemoryReport>,
    registry: Option<insights::registry::RegistryReport>,
    shortcuts: Option<insights::shortcuts::ShortcutReport>,
}

#[tauri::command]
async fn get_insights() -> Res<InsightsReply> {
    tauri::async_runtime::spawn_blocking(|| InsightsReply {
        memory: insights::memory::report(),
        registry: insights::registry::report(),
        shortcuts: insights::shortcuts::report(),
    })
    .await
    .map_err(err)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // First, so that a failure during startup is recorded too.
    if let Some(store) = CrashStore::open_default() {
        crash::install_hook(store);
    }
    // Started by the system's scheduler: scan, maybe email, and leave without a window.
    if std::env::args().any(|a| a == schedule::SCAN_ARG) {
        if let Err(e) = tidy_notify::scheduled_scan(true) {
            tracing::error!("scheduled scan failed: {e}");
            std::process::exit(1);
        }
        return;
    }
    let shared = Shared::new().expect("could not locate the application data folder");
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(shared)
        .manage(update::Pending::default())
        .invoke_handler(tauri::generate_handler![
            app_info,
            get_disclaimer,
            accept_disclaimer,
            pending_crash,
            dismiss_crash,
            get_settings,
            save_settings,
            restore_advanced_defaults,
            system_tasks,
            run_system_task,
            list_targets,
            data_location,
            move_data,
            use_default_data,
            cancel,
            start_scan,
            get_scan,
            plan_summary,
            start_clean,
            get_report,
            start_find_dupes,
            get_dupes,
            suggest_dupes,
            start_remove_dupes,
            start_find_old,
            get_old,
            start_remove_old,
            reveal_old,
            usage_places,
            start_usage,
            usage_view,
            usage_largest,
            usage_explain,
            preview_dupe,
            reveal_dupe,
            reveal_usage,
            find_shortcuts,
            remove_shortcuts,
            reveal_shortcut,
            background_browsers,
            stop_browser,
            list_startup,
            set_startup,
            remove_startup,
            startup_programs,
            open_installed_apps,
            reveal_leftover,
            remove_leftover,
            find_privacy,
            clear_privacy,
            cleanup_summary,
            history,
            undo_change,
            get_insights,
            schedule_status,
            save_schedule,
            send_test_email,
            forget_email_password,
            update::update_support,
            update::check_update,
            update::install_update,
            update::open_download_page,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Tidy");
}
