//! Scheduled scans: when to run them, what they found, and how to say so.
//!
//! A scheduled run only ever *scans*. It changes nothing; the person opens Tidy to clean.
//! Nothing here touches the network: sending the report is the `tidy-notify` crate's job.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use crate::issues::Issue;
use crate::plan::ScanResult;
use crate::platform;
use crate::safety::Policy;
use crate::scan::{scan, CancelToken, NullSink, ScanError, ScanOptions};
use crate::settings::Settings;
use crate::targets::Target;

/// The argument that makes the app do a scheduled scan instead of opening a window.
pub const SCAN_ARG: &str = "--scheduled-scan";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Frequency {
    #[default]
    Off,
    Daily,
    /// Mondays.
    Weekly,
    /// The first of the month.
    Monthly,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Encryption {
    /// Encrypted from the start (usually port 465).
    #[default]
    Tls,
    /// Starts plain and must switch to encryption (usually port 587).
    StartTls,
    /// Whichever of the two above suits the port. Always encrypted.
    Auto,
    /// Nothing is encrypted. Only ever used because the person chose it.
    None,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    #[default]
    Plain,
    /// Formatted, with a plain copy for mail readers that want one.
    Html,
}

/// Where to send reports. The password is *not* here: it lives in the system keychain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EmailSettings {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub encryption: Encryption,
    pub username: String,
    pub from: String,
    pub to: String,
    pub format: Format,
}

impl Default for EmailSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            host: String::new(),
            port: 465,
            encryption: Encryption::Tls,
            username: String::new(),
            from: String::new(),
            to: String::new(),
            format: Format::Plain,
        }
    }
}

impl EmailSettings {
    /// Trims what was typed, and uses the user name as the sender if none is given.
    pub fn normalize(&mut self) {
        for s in [
            &mut self.host,
            &mut self.username,
            &mut self.from,
            &mut self.to,
        ] {
            *s = s.trim().to_string();
        }
        if self.from.is_empty() && self.username.contains('@') {
            self.from = self.username.clone();
        }
    }

    /// Whether to give the server a user name and password. Only an unencrypted server,
    /// typically one on the local network, may be used without them.
    pub fn signs_in(&self) -> bool {
        self.encryption != Encryption::None || !self.username.is_empty()
    }

    /// What still needs filling in before mail can be sent.
    pub fn missing(&self) -> Option<&'static str> {
        if self.host.is_empty() {
            Some("the mail server")
        } else if self.port == 0 {
            Some("the port")
        } else if self.signs_in() && self.username.is_empty() {
            Some("the user name")
        } else if !self.from.contains('@') {
            Some("the address to send from")
        } else if !self.to.contains('@') {
            Some("the address to send to")
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScheduleSettings {
    pub frequency: Frequency,
    /// Local time of day, 0 to 23.
    pub hour: u8,
    /// Send email if at least this much could be cleaned, or there is a problem to report.
    pub email_min_bytes: u64,
    pub email: EmailSettings,
}

impl Default for ScheduleSettings {
    fn default() -> Self {
        Self {
            frequency: Frequency::Off,
            hour: 12,
            email_min_bytes: 100 * 1024 * 1024,
            email: EmailSettings::default(),
        }
    }
}

impl ScheduleSettings {
    pub fn normalize(&mut self) {
        self.hour = self.hour.min(23);
        self.email.normalize();
    }
}

/// The program a schedule should run: this one.
pub fn this_program() -> io::Result<PathBuf> {
    // Inside an AppImage the executable is in a temporary mount; the AppImage itself is
    // what will still be there next week.
    match std::env::var_os("APPIMAGE") {
        Some(p) => Ok(PathBuf::from(p)),
        None => std::env::current_exe(),
    }
}

/// Makes the operating system's scheduler match `settings`, for the current user only.
pub fn apply(settings: &ScheduleSettings, program: &Path) -> io::Result<()> {
    match settings.frequency {
        Frequency::Off => platform::remove_schedule(),
        every => platform::install_schedule(program, every, settings.hour.min(23)),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub label: String,
    pub bytes: u64,
    pub items: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum EmailStatus {
    #[default]
    NotSent,
    Sent,
    Failed {
        reason: String,
    },
}

/// What one scheduled scan found. Holds category totals and program names, never file names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanSummary {
    /// RFC 3339, UTC.
    pub ts: String,
    pub total_bytes: u64,
    /// Largest first.
    pub found: Vec<Found>,
    /// Problems besides space that could be freed.
    #[serde(default)]
    pub issues: Vec<Issue>,
    #[serde(default)]
    pub email: EmailStatus,
}

/// Totals a scan, leaving out anything the person has excluded.
pub fn summarize(result: &ScanResult, settings: &Settings) -> ScanSummary {
    let mut found: Vec<Found> = result
        .categories
        .iter()
        .map(|c| {
            let items = c.items.iter().filter(|i| !settings.is_excluded(&i.path));
            Found {
                label: c.label.clone(),
                bytes: items.clone().map(|i| i.bytes).sum(),
                items: items.count() as u64,
            }
        })
        .filter(|f| f.items > 0)
        .collect();
    found.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.label.cmp(&b.label)));
    ScanSummary {
        ts: OffsetDateTime::now_utc()
            .format(&Rfc3339)
            .unwrap_or_else(|_| "unknown".into()),
        total_bytes: found.iter().map(|f| f.bytes).sum(),
        found,
        issues: Vec::new(),
        email: EmailStatus::NotSent,
    }
}

/// Runs the read-only scan a schedule asks for.
pub fn run_scan(
    targets: &[Target],
    policy: &Policy,
    settings: &Settings,
) -> Result<ScanSummary, ScanError> {
    let options = ScanOptions {
        include_advanced: settings.show_advanced,
        ages: settings.age_policy(),
        detect_in_use: settings.detect_in_use,
    };
    let result = scan(targets, policy, &options, &NullSink, &CancelToken::new())?;
    Ok(summarize(&result, settings))
}

fn human(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

const FOOTER: &str = "You get this email because scheduled reports are turned on in Tidy.";
const NEXT_STEP: &str = "Nothing has been changed. Open Tidy to review and clean up.";
const ALL_CLEAR: &str = "There is nothing to clean up.";

impl ScanSummary {
    /// Whether any problem is more than a harmless one.
    pub fn needs_attention(&self) -> bool {
        self.issues.iter().any(|i| !i.minor)
    }

    fn date(&self) -> &str {
        self.ts.get(..10).unwrap_or(&self.ts)
    }
}

fn subject(s: &ScanSummary) -> String {
    let problems = match s.issues.iter().filter(|i| !i.minor).count() {
        0 => None,
        1 => Some("1 problem to look at".to_string()),
        n => Some(format!("{n} problems to look at")),
    };
    let space = format!("{} you could clean up", human(s.total_bytes));
    match problems {
        None => format!("Tidy found {space}"),
        Some(p) if s.found.is_empty() => format!("Tidy found {p}"),
        Some(p) => format!("Tidy found {space} and {p}"),
    }
}

fn items(n: u64) -> String {
    format!("{n} {}", if n == 1 { "item" } else { "items" })
}

/// The subject and plain text body of the report.
pub fn report_text(s: &ScanSummary) -> (String, String) {
    let mut body = format!("Tidy scanned your computer on {} (UTC).\n\n", s.date());
    if s.found.is_empty() {
        body.push_str(ALL_CLEAR);
        body.push('\n');
    } else {
        body.push_str(&format!(
            "You could free up to {}:\n\n",
            human(s.total_bytes)
        ));
        for f in &s.found {
            body.push_str(&format!(
                "  {}: {} ({})\n",
                f.label,
                human(f.bytes),
                items(f.items)
            ));
        }
    }
    if !s.issues.is_empty() {
        body.push_str("\nProblems found:\n");
        for i in &s.issues {
            body.push_str(&format!("\n* {}\n", i.title));
            for d in &i.details {
                body.push_str(&format!("    - {d}\n"));
            }
            body.push_str(&format!("  {}\n", i.advice));
        }
    }
    if !s.found.is_empty() || !s.issues.is_empty() {
        body.push_str(&format!("\n{NEXT_STEP}\n"));
    }
    body.push_str(&format!("\n{FOOTER}\n"));
    (subject(s), body)
}

/// Makes text safe to put in HTML. Program names come from other software.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The same report as an HTML page. Styles are inline because mail readers drop the rest,
/// and nothing is loaded from anywhere.
pub fn report_html(s: &ScanSummary) -> String {
    const CELL: &str = "padding:6px 12px 6px 0;border-bottom:1px solid #ddd";
    let mut body = format!(
        "<!DOCTYPE html><html><body style=\"font-family:Segoe UI,Helvetica,Arial,sans-serif;color:#222;line-height:1.5\">\
         <p>Tidy scanned your computer on {} (UTC).</p>",
        escape(s.date())
    );
    if s.found.is_empty() {
        body.push_str(&format!("<p>{ALL_CLEAR}</p>"));
    } else {
        body.push_str(&format!(
            "<h2 style=\"font-size:18px\">You could free up to {}</h2><table style=\"border-collapse:collapse\">",
            human(s.total_bytes)
        ));
        for f in &s.found {
            body.push_str(&format!(
                "<tr><td style=\"{CELL}\">{}</td><td style=\"{CELL};text-align:right\"><b>{}</b></td><td style=\"{CELL};color:#666\">{}</td></tr>",
                escape(&f.label),
                human(f.bytes),
                items(f.items)
            ));
        }
        body.push_str("</table>");
    }
    if !s.issues.is_empty() {
        body.push_str("<h2 style=\"font-size:18px\">Problems found</h2>");
        for i in &s.issues {
            body.push_str(&format!(
                "<p style=\"margin-bottom:0\"><b>{}</b></p>",
                escape(&i.title)
            ));
            if !i.details.is_empty() {
                body.push_str("<ul style=\"margin:4px 0\">");
                for d in &i.details {
                    body.push_str(&format!("<li>{}</li>", escape(d)));
                }
                body.push_str("</ul>");
            }
            body.push_str(&format!(
                "<p style=\"margin-top:0;color:#666\">{}</p>",
                escape(&i.advice)
            ));
        }
    }
    if !s.found.is_empty() || !s.issues.is_empty() {
        body.push_str(&format!("<p>{NEXT_STEP}</p>"));
    }
    body.push_str(&format!(
        "<p style=\"color:#888;font-size:12px\">{FOOTER}</p></body></html>"
    ));
    body
}

/// Where the latest scheduled scan is remembered, so the app can show it.
#[derive(Debug, Clone)]
pub struct LastScan {
    path: PathBuf,
}

impl LastScan {
    pub fn open(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn open_default() -> Option<Self> {
        crate::datadir::current().map(|d| Self::open(d.join("last-scan.json")))
    }

    pub fn load(&self) -> Option<ScanSummary> {
        serde_json::from_str(&fs::read_to_string(&self.path).ok()?).ok()
    }

    pub fn save(&self, s: &ScanSummary) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(s)?)?;
        fs::rename(tmp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{DeleteMode, Risk};
    use crate::testutil::write_file;

    fn scan_fixture(dir: &Path, settings: &Settings) -> ScanSummary {
        let target = |id: &str, label: &str| {
            Target::new(id, label, "d", Risk::Safe, DeleteMode::PermanentCache)
                .with_roots([dir.join(id)])
        };
        let targets = [
            target("small", "Small things"),
            target("big", "Big things"),
            target("empty", "Nothing here"),
        ];
        run_scan(&targets, &Policy::empty(), settings).unwrap()
    }

    #[test]
    fn a_scheduled_scan_totals_categories_and_changes_nothing() {
        let t = tempfile::tempdir().unwrap();
        write_file(&t.path().join("small/a"), 10);
        write_file(&t.path().join("big/b"), 3000);
        write_file(&t.path().join("big/c"), 1000);
        let s = scan_fixture(t.path(), &Settings::new());
        assert_eq!(s.total_bytes, 4010);
        let labels: Vec<_> = s
            .found
            .iter()
            .map(|f| (f.label.as_str(), f.items))
            .collect();
        assert_eq!(labels, [("Big things", 2), ("Small things", 1)]);
        assert!(t.path().join("big/b").exists());
    }

    #[test]
    fn excluded_folders_are_not_reported() {
        let t = tempfile::tempdir().unwrap();
        write_file(&t.path().join("big/keep/b"), 3000);
        write_file(&t.path().join("small/a"), 10);
        let mut settings = Settings::new();
        settings.exclusions = vec![t.path().join("big").into()];
        // The scanner reports canonical paths on some systems.
        settings
            .exclusions
            .push(fs::canonicalize(t.path().join("big")).unwrap().into());
        assert_eq!(scan_fixture(t.path(), &settings).total_bytes, 10);
    }

    #[test]
    fn the_report_names_categories_and_sizes_but_no_files() {
        let t = tempfile::tempdir().unwrap();
        write_file(
            &t.path().join("big/secret-project-name.log"),
            5 * 1024 * 1024,
        );
        let (subject, body) = report_text(&scan_fixture(t.path(), &Settings::new()));
        assert_eq!(subject, "Tidy found 5.0 MiB you could clean up");
        assert!(body.contains("Big things: 5.0 MiB (1 item)"));
        assert!(body.contains("Nothing has been changed"));
        assert!(!body.contains("secret-project-name"));
    }

    fn with_problem(minor: bool) -> ScanSummary {
        let t = tempfile::tempdir().unwrap();
        let mut s = scan_fixture(t.path(), &Settings::new());
        s.issues = vec![Issue {
            title: "1 uninstalled program left a folder behind".into(),
            details: vec!["<script>Evil & Co</script>".into()],
            advice: "Review it.".into(),
            minor,
        }];
        s
    }

    #[test]
    fn problems_appear_in_the_report_and_its_subject() {
        let s = with_problem(false);
        assert!(s.needs_attention());
        let (subject, body) = report_text(&s);
        assert_eq!(subject, "Tidy found 1 problem to look at");
        assert!(body.contains("* 1 uninstalled program left a folder behind"));
        assert!(body.contains("Evil & Co"));
        assert!(body.contains("Review it."));
        assert!(!with_problem(true).needs_attention());
    }

    #[test]
    fn the_html_report_has_the_same_content_with_names_made_safe() {
        let html = report_html(&with_problem(false));
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains("1 uninstalled program left a folder behind"));
        assert!(html.contains("&lt;script&gt;Evil &amp; Co&lt;/script&gt;"));
        assert!(!html.contains("<script"));
    }

    #[test]
    fn schedules_are_off_and_email_is_off_by_default() {
        let s = ScheduleSettings::default();
        assert_eq!(s.frequency, Frequency::Off);
        assert!(!s.email.enabled);
    }

    #[test]
    fn email_settings_say_what_is_missing() {
        let mut e = EmailSettings {
            host: " smtp.example.com ".into(),
            username: "me@example.com".into(),
            ..Default::default()
        };
        e.normalize();
        assert_eq!(e.host, "smtp.example.com");
        assert_eq!(e.from, "me@example.com", "defaults to the user name");
        assert_eq!(e.missing(), Some("the address to send to"));
        e.to = "you@example.com".into();
        assert_eq!(e.missing(), None);
    }

    #[test]
    fn the_last_scan_round_trips() {
        let t = tempfile::tempdir().unwrap();
        let store = LastScan::open(t.path().join("x/last-scan.json"));
        assert!(store.load().is_none());
        let mut s = scan_fixture(t.path(), &Settings::new());
        s.email = EmailStatus::Failed {
            reason: "no network".into(),
        };
        store.save(&s).unwrap();
        assert_eq!(store.load(), Some(s));
    }
}
