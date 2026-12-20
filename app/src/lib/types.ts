// Mirrors the JSON that tidy-core serializes. Paths are a plain string, or
// { raw: number[] } when the path is not valid Unicode.
export type RawPath = string | { raw: number[] };
export type Risk = "safe" | "review" | "advanced";
export type Rebuild = "none" | "low" | "moderate" | "high";

export interface Impact {
  rebuild: Rebuild;
  note: string;
  warning?: string | null;
}
export interface ScanItem {
  path: RawPath;
  bytes: number;
  modified_unix: number | null;
}
export interface ScanCategory {
  target_id: string;
  label: string;
  description: string;
  risk: Risk;
  mode: "permanent_cache" | "trash";
  impact?: Impact | null;
  items: ScanItem[];
  skipped_entries: number;
  refused_items: number;
  in_use_files: number;
  in_use_bytes: number;
}
export interface SkippedTarget {
  target_id: string;
  label: string;
  reason: string;
}
export interface ScanResult {
  categories: ScanCategory[];
  skipped_targets: SkippedTarget[];
}

export type Outcome =
  | { status: "done" | "would_clean" | "skipped_in_use" | "gone" }
  | { status: "no_longer_eligible" | "refused_by_safety"; reason: string }
  | { status: "error"; message: string };
export interface ItemReport {
  target_id: string;
  path: RawPath;
  bytes: number;
  freed: number;
  outcome: Outcome;
}
export interface CleanReport {
  items: ItemReport[];
  dry_run: boolean;
  cancelled: boolean;
}

export interface DupeFile {
  path: RawPath;
  modified_unix: number | null;
}
export interface DupeGroup {
  hash: string;
  bytes_each: number;
  files: DupeFile[];
}
export interface OldFile {
  path: RawPath;
  bytes: number;
  changed_unix: number;
}
export interface OldResult {
  files: OldFile[];
  skipped_entries: number;
}
export interface DupeResult {
  groups: DupeGroup[];
  files_examined: number;
  skipped_entries: number;
  hardlinks_skipped: number;
}
export interface GroupSelection {
  group: number;
  files: number[];
}
export interface CategorySelection {
  target_id: string;
  indices: number[];
}

export interface StartupEntry {
  id: string;
  name: string;
  command: string;
  source: string;
  scope: "user" | "machine";
  location: string;
  enabled: boolean;
  can_toggle: boolean;
}

export type Change = {
  id: string;
  ts: string;
  description: string;
  undone_at?: string | null;
} & (
  | { kind: "registry"; backup: RawPath; keys: string[] }
  | { kind: "startup"; entry_id: string; was_enabled: boolean; now_enabled: boolean }
  | { kind: "startup_removed"; entry_id: string }
);
export interface UndoReply {
  ok: boolean;
  message: string;
  summary: { dry_run: boolean; lines: string[]; complete: boolean } | null;
}

export type Theme = "system" | "light" | "dark";
export interface Settings {
  disclaimer: { version: number; accepted_at: string } | null;
  theme: Theme;
  show_advanced: boolean;
  min_age_all_secs: number | null;
  min_age_secs: Record<string, number>;
  exclusions: RawPath[];
  detect_in_use: boolean;
  advanced: AdvancedRules;
  schedule: ScheduleSettings;
  check_updates: boolean;
  system_cleanup: boolean;
}
export interface SystemTask {
  id: string;
  name: string;
  description: string;
  warning: string;
  interactive: boolean;
}
export type SystemOutcome =
  | { status: "would_run" }
  | { status: "finished"; restart_needed: boolean }
  | { status: "declined" }
  | { status: "failed"; code: number };
export interface InstalledVersion {
  name: string;
  version: string;
  files_missing: boolean;
}
export interface PrivacyItem {
  id: string;
  browser: "chrome" | "edge" | "brave" | "chromium" | "firefox";
  browser_name: string;
  profile: string;
  kind: "cookies" | "history";
  bytes: number;
  running: boolean;
}
export interface Leftover {
  name: string;
  folder: string;
  bytes: number;
  data_folder: string | null;
}
export interface ProgramReport {
  by_entry: Record<string, string>;
  several_versions: InstalledVersion[][];
  /** Ids of startup entries whose program is no longer there. */
  missing: string[];
  removable: string[];
  leftovers: Leftover[];
}
export interface UpdateSupport {
  problem: string | null;
  download_page: string;
}
export interface AvailableUpdate {
  version: string;
  notes: string | null;
}
export type Frequency = "off" | "daily" | "weekly" | "monthly";
export type Encryption = "none" | "tls" | "start_tls" | "auto";
export interface EmailSettings {
  enabled: boolean;
  host: string;
  port: number;
  encryption: Encryption;
  username: string;
  from: string;
  to: string;
  format: "plain" | "html";
}
export interface ScheduleSettings {
  frequency: Frequency;
  hour: number;
  email_min_bytes: number;
  email: EmailSettings;
}
export interface Issue {
  title: string;
  details: string[];
  advice: string;
  minor: boolean;
}
export interface ScanSummary {
  ts: string;
  total_bytes: number;
  found: { label: string; bytes: number; items: number }[];
  issues: Issue[];
  email: { status: "not_sent" } | { status: "sent" } | { status: "failed"; reason: string };
}
export interface ScheduleStatus {
  has_password: boolean;
  last_scan: ScanSummary | null;
}
export interface AdvancedRules {
  dupe_skip_folders: string[];
  dupe_search_dot_folders: boolean;
  dupe_search_repositories: boolean;
  dupe_ignore_types: string[];
  unticked: string[];
  trash_instead: string[];
  largest_files: number;
}
export interface TargetInfo {
  id: string;
  label: string;
  risk: Risk;
  default_age_secs: number | null;
  can_use_trash: boolean;
}
export interface AppInfo {
  version: string;
  license: string;
  short_disclaimer: string;
  os: string;
  audit_log: string;
  settings_file: string;
  change_journal: string;
}
export interface DataLocation {
  dir: string;
  is_default: boolean;
  problem: string | null;
}
export interface CrashNotice {
  report: { time: string; version: string; os: string; message: string; location: string | null };
  file: string;
}
export interface DisclaimerInfo {
  version: number;
  title: string;
  paragraphs: string[];
  checkbox: string;
  accepted: boolean;
}
export interface PlanSummary {
  items: number;
  bytes: number;
  permanent_items: number;
  trash_items: number;
  warnings: string[];
}
export interface Insights {
  memory: {
    total_bytes: number;
    available_bytes: number;
    used_percent: number;
    process_count: number;
    pressure: string;
    verdict: string;
    top: { name: string; bytes: number; processes: number }[];
  } | null;
  registry: {
    entries_checked: number;
    dangling: { kind: string; name: string; points_to: string }[];
    note: string;
  } | null;
  shortcuts: {
    checked: number;
    not_judged: number;
    broken: { shortcut: RawPath; target: string; location: string }[];
    note: string;
  } | null;
}

export interface UsageEntry {
  id: number;
  name: string;
  kind: "folder" | "file" | "small_files";
  bytes: number;
  files: number;
}
export interface Explanation {
  drive: { total: number; free: number; used: number; unseen: number } | null;
  findings: { id: number; path: string; bytes: number; title: string; advice: string; link: "system_cleanup" | "installed_apps" | null; commands: { run: string; does: string }[]; parts: { name: string; bytes: number }[] }[];
}
export interface UsageView {
  id: number;
  path: string;
  bytes: number;
  files: number;
  crumbs: UsageEntry[];
  entries: UsageEntry[];
  skipped: number;
}
export type Preview =
  | { kind: "image"; mime: string; base64: string }
  | { kind: "text"; text: string; truncated: boolean }
  | { kind: "unavailable"; reason: string };

export type ShortcutLocation = "Desktop" | "StartMenu" | "Recent";
export interface ShortcutReport {
  checked: number;
  not_judged: number;
  broken: { shortcut: RawPath; target: string; location: ShortcutLocation; removable: boolean }[];
  note: string;
}

export interface Totals {
  deleted_items: number;
  deleted_bytes: number;
  trashed_items: number;
  trashed_bytes: number;
}
export interface Summary {
  since: string | null;
  all_time: Totals;
  months: { month: string; totals: Totals }[];
}

export interface LargeFile {
  id: number;
  path: string;
  bytes: number;
  folder_id: number;
}

export interface Progress {
  op_id: string;
  phase: string;
  files_seen: number;
  bytes: number;
  current_path: string;
}
export interface Finished {
  op_id: string;
  ok: boolean;
  cancelled: boolean;
  error: string | null;
}
