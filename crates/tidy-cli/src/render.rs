//! Plain-text rendering of scan results. Pure functions, so they are unit-tested.

use std::fmt::Write;

use tidy_core::insights::memory::MemoryReport;
use tidy_core::insights::registry::{RefKind, RegistryReport};
use tidy_core::plan::{CleanReport, Impact, Outcome, RebuildCost, Risk, ScanCategory, ScanResult};
use tidy_core::targets::Target;

use crate::age::format_age;

/// Binary units, labelled honestly (KiB/MiB/GiB).
pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// Greedy word wrap. Every line after the first is indented by `indent` spaces.
pub fn wrap(text: &str, width: usize, indent: usize) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let pad = if lines.is_empty() { 0 } else { indent };
        if !line.is_empty() && pad + line.chars().count() + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    let pad = " ".repeat(indent);
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            if i == 0 {
                l.clone()
            } else {
                format!("{pad}{l}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn rebuild_label(cost: RebuildCost) -> &'static str {
    match cost {
        RebuildCost::None => "none",
        RebuildCost::Low => "low",
        RebuildCost::Moderate => "moderate",
        RebuildCost::High => "high",
    }
}

fn impact_line(impact: &Impact) -> String {
    wrap(
        &format!(
            "Rebuild: {}. {}",
            rebuild_label(impact.rebuild),
            impact.note
        ),
        88,
        6,
    )
}

fn risk_label(risk: Risk) -> &'static str {
    match risk {
        Risk::Safe => "safe",
        Risk::Review => "review",
        Risk::Advanced => "advanced",
    }
}

/// Renders a per-category summary, largest first. With `show_items`, lists the largest
/// items under each category.
pub fn render_scan(result: &ScanResult, show_items: bool) -> String {
    let mut cats: Vec<&ScanCategory> = result.categories.iter().collect();
    cats.sort_by(|a, b| {
        b.total_bytes()
            .cmp(&a.total_bytes())
            .then(a.label.cmp(&b.label))
    });

    let width = cats
        .iter()
        .map(|c| c.label.chars().count())
        .max()
        .unwrap_or(0)
        .max(8);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{:<width$}  {:>10}  {:>7}  RISK",
        "CATEGORY", "SIZE", "ITEMS"
    );
    for c in &cats {
        let _ = writeln!(
            out,
            "{:<width$}  {:>10}  {:>7}  {}",
            c.label,
            human_bytes(c.total_bytes()),
            c.items.len(),
            risk_label(c.risk)
        );
        // Always warn about costly rebuilds; show every note when listing details.
        if let Some(warning) = c.impact.as_ref().and_then(|i| i.warning.as_ref()) {
            let _ = writeln!(out, "    ! {}", wrap(&format!("WARNING: {warning}"), 94, 6));
        }
        if let Some(impact) = &c.impact {
            if show_items || impact.rebuild >= RebuildCost::Moderate {
                let _ = writeln!(out, "    > {}", impact_line(impact));
            }
        }
        if show_items {
            let mut items: Vec<_> = c.items.iter().collect();
            items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.path.cmp(&b.path)));
            for item in items.iter().take(10) {
                let _ = writeln!(
                    out,
                    "    {:>10}  {}",
                    human_bytes(item.bytes),
                    item.path.display()
                );
            }
            if items.len() > 10 {
                let _ = writeln!(out, "    ... and {} more", items.len() - 10);
            }
        }
    }

    let sum = |risk: Risk| -> u64 {
        cats.iter()
            .filter(|c| c.risk == risk)
            .map(|c| c.total_bytes())
            .sum()
    };
    let _ = writeln!(out);
    let mut footer = format!(
        "Reclaimable: {} total | {} pre-selected (Safe) | {} to review",
        human_bytes(result.total_bytes()),
        human_bytes(sum(Risk::Safe)),
        human_bytes(sum(Risk::Review)),
    );
    if sum(Risk::Advanced) > 0 {
        footer.push_str(&format!(" | {} advanced", human_bytes(sum(Risk::Advanced))));
    }
    let _ = writeln!(out, "{footer}");

    let skipped: u64 = cats.iter().map(|c| c.skipped_entries).sum();
    let refused: u64 = cats.iter().map(|c| c.refused_items).sum();
    if skipped > 0 || refused > 0 {
        let _ = writeln!(
            out,
            "Left out of the totals: {skipped} unreadable or special entries, {refused} items refused by the safety layer"
        );
    }
    let in_use_files: u64 = cats.iter().map(|c| c.in_use_files).sum();
    let in_use_bytes: u64 = cats.iter().map(|c| c.in_use_bytes).sum();
    if in_use_files > 0 {
        let _ = writeln!(
            out,
            "Skipped because another program is using them: {in_use_files} files ({})",
            human_bytes(in_use_bytes)
        );
    }
    for s in &result.skipped_targets {
        let _ = writeln!(out, "Not scanned: {} ({})", s.label, s.reason);
    }
    out
}

/// Renders the outcome of a clean (or dry-run) with counts by reason and the first few
/// problems spelled out.
pub fn render_clean(report: &CleanReport) -> String {
    let mut out = String::new();
    let (mut in_use, mut changed, mut refused, mut gone, mut errors) = (0, 0, 0, 0, 0);
    for i in &report.items {
        match i.outcome {
            Outcome::SkippedInUse => in_use += 1,
            Outcome::NoLongerEligible { .. } => changed += 1,
            Outcome::RefusedBySafety { .. } => refused += 1,
            Outcome::Gone => gone += 1,
            Outcome::Error { .. } => errors += 1,
            Outcome::Done | Outcome::WouldClean => {}
        }
    }
    if report.dry_run {
        let would = report
            .items
            .iter()
            .filter(|i| i.outcome == Outcome::WouldClean)
            .count();
        let _ = writeln!(
            out,
            "DRY RUN: nothing was changed. {would} of {} items would be removed, freeing {}.",
            report.items.len(),
            human_bytes(report.would_free_bytes())
        );
    } else {
        let _ = writeln!(
            out,
            "Removed {} of {} items, freeing {}.",
            report.done_count(),
            report.items.len(),
            human_bytes(report.freed_bytes())
        );
    }
    let mut left = Vec::new();
    for (n, what) in [
        (in_use, "in use by another program"),
        (changed, "no longer qualify"),
        (refused, "refused by the safety layer"),
        (gone, "already gone"),
        (errors, "failed"),
    ] {
        if n > 0 {
            left.push(format!("{n} {what}"));
        }
    }
    if !left.is_empty() {
        let _ = writeln!(
            out,
            "Left alone: {} ({}).",
            left.join(", "),
            human_bytes(report.skipped_bytes())
        );
    }
    let problems: Vec<_> = report
        .items
        .iter()
        .filter_map(|i| match &i.outcome {
            Outcome::NoLongerEligible { reason } => Some((&i.path, reason.as_str())),
            Outcome::RefusedBySafety { reason } => Some((&i.path, reason.as_str())),
            Outcome::Error { message } => Some((&i.path, message.as_str())),
            _ => None,
        })
        .collect();
    for (path, why) in problems.iter().take(10) {
        let _ = writeln!(out, "  {}: {why}", path.display());
    }
    if problems.len() > 10 {
        let _ = writeln!(out, "  ... and {} more", problems.len() - 10);
    }
    if report.cancelled {
        let _ = writeln!(out, "The run was cancelled before it finished.");
    }
    out
}

/// Renders duplicate groups, largest first, listing at most `top` groups.
pub fn render_dupes(result: &tidy_core::dupes::DupeResult, top: usize) -> String {
    let mut out = String::new();
    if result.groups.is_empty() {
        let _ = writeln!(
            out,
            "No duplicates found ({} files examined).",
            result.files_examined
        );
    } else {
        let _ = writeln!(
            out,
            "{} groups of identical files; {} could be reclaimed by keeping one copy of each.",
            result.groups.len(),
            human_bytes(result.reclaimable_bytes())
        );
        for (n, g) in result.groups.iter().take(top).enumerate() {
            let _ = writeln!(
                out,
                "\n#{} - {} copies x {} (reclaimable {})",
                n + 1,
                g.files.len(),
                human_bytes(g.bytes_each),
                human_bytes(g.reclaimable_bytes())
            );
            for f in &g.files {
                let _ = writeln!(out, "    {}", f.path.0.display());
            }
        }
        if result.groups.len() > top {
            let _ = writeln!(
                out,
                "\n... and {} more groups (use --top or --json).",
                result.groups.len() - top
            );
        }
    }
    let _ = writeln!(
        out,
        "\nExamined {} files; {} entries could not be read or were skipped; {} hard links ignored (they share storage).",
        result.files_examined, result.skipped_entries, result.hardlinks_skipped
    );
    out
}

/// Renders the read-only insights: memory pressure and stale registry references.
pub fn render_insights(
    memory: Option<&MemoryReport>,
    registry: Option<&RegistryReport>,
    shortcuts: Option<&tidy_core::insights::shortcuts::ShortcutReport>,
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "MEMORY AND PROGRAMS (read-only)");
    match memory {
        None => {
            let _ = writeln!(out, "  Memory information is not available on this system.");
        }
        Some(m) => {
            let _ = writeln!(
                out,
                "  {} in use of {} ({}% used), {} processes running.",
                human_bytes(m.total_bytes.saturating_sub(m.available_bytes)),
                human_bytes(m.total_bytes),
                m.used_percent,
                m.process_count
            );
            let _ = writeln!(out, "  {}", wrap(&m.verdict, 94, 2));
            let _ = writeln!(
                out,
                "  Largest programs (all of a program's processes added together):"
            );
            for p in &m.top {
                let _ = writeln!(
                    out,
                    "    {:>10}  {} ({} process{})",
                    human_bytes(p.bytes),
                    p.name,
                    p.processes,
                    if p.processes == 1 { "" } else { "es" }
                );
            }
            let _ = writeln!(
                out,
                "  Tidy does not stop programs or \"free RAM\": Windows, macOS and Linux already reuse memory on demand."
            );
        }
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "REGISTRY (read-only, Windows only)");
    match registry {
        None => {
            let _ = writeln!(out, "  Not applicable on this system.");
        }
        Some(r) => {
            let count = |k: RefKind| r.dangling.iter().filter(|d| d.kind == k).count();
            let _ = writeln!(
                out,
                "  Checked {} entries; {} point to files or folders that no longer exist ({} uninstall entries, {} App Paths, {} startup commands).",
                r.entries_checked,
                r.dangling.len(),
                count(RefKind::Uninstall),
                count(RefKind::AppPath),
                count(RefKind::Startup)
            );
            let _ = writeln!(out, "  {}", wrap(&r.note, 94, 2));
            for d in r.dangling.iter().take(10) {
                let _ = writeln!(out, "    {} -> {}", d.name, d.points_to);
            }
            if r.dangling.len() > 10 {
                let _ = writeln!(out, "    ... and {} more", r.dangling.len() - 10);
            }
        }
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "SHORTCUTS (read-only, Windows only)");
    match shortcuts {
        None => {
            let _ = writeln!(out, "  Not applicable on this system.");
        }
        Some(s) => {
            use tidy_core::insights::shortcuts::Location;
            let _ = writeln!(
                out,
                "  Checked {} shortcuts; {} point to files that no longer exist ({} on the Desktop, {} in the Start Menu, {} in the Recent list). {} could not be judged and were left out.",
                s.checked,
                s.broken.len(),
                s.count(Location::Desktop),
                s.count(Location::StartMenu),
                s.count(Location::Recent),
                s.not_judged
            );
            let _ = writeln!(out, "  {}", wrap(&s.note, 94, 2));
            for b in s
                .broken
                .iter()
                .filter(|b| b.location != Location::Recent)
                .take(10)
            {
                let _ = writeln!(out, "    {} -> {}", b.shortcut.0.display(), b.target);
            }
        }
    }
    out
}

/// Renders startup entries as a table. Disabled entries are marked, machine-wide ones noted.
pub fn render_startup(
    entries: &[tidy_core::startup::StartupEntry],
    programs: &tidy_core::insights::programs::ProgramReport,
) -> String {
    use tidy_core::startup::Scope;
    let mut out = String::new();
    if entries.is_empty() {
        let _ = writeln!(out, "No startup entries found.");
        return out;
    }
    let on = entries.iter().filter(|e| e.enabled).count();
    let _ = writeln!(
        out,
        "{} startup entries: {on} enabled, {} disabled.\n",
        entries.len(),
        entries.len() - on
    );
    for e in entries {
        let note = match (e.scope, e.can_toggle) {
            (Scope::Machine, false) => "  (all users; read-only here)",
            (Scope::Machine, true) => "  (all users)",
            _ => "",
        };
        let _ = writeln!(
            out,
            "[{}] {}{note}\n      id: {}\n      runs: {}",
            if e.enabled { "on " } else { "off" },
            e.name,
            e.id,
            if e.command.is_empty() {
                "(unknown)"
            } else {
                &e.command
            }
        );
        if let Some(name) = programs.by_entry.get(&e.id) {
            let _ = writeln!(out, "      installed as: {name}");
        }
        let gone = if tidy_core::startup::starts_nothing(&e.command) {
            "it has no command, so it starts nothing"
        } else {
            "the program it starts is no longer there"
        };
        if programs.removable.contains(&e.id) {
            let _ = writeln!(out, "      {gone} (`tidy startup remove` can remove it)");
        } else if programs.missing.contains(&e.id) {
            let _ = writeln!(out, "      {gone}");
        }
    }
    if !programs.several_versions.is_empty() {
        let _ = writeln!(out, "\nInstalled in more than one version:");
        for group in &programs.several_versions {
            for (i, p) in group.iter().enumerate() {
                let newest = if i == 0 { "  (newest)" } else { "" };
                let gone = if p.files_missing {
                    "  (files are missing)"
                } else {
                    ""
                };
                let _ = writeln!(out, "  {} [{}]{newest}{gone}", p.name, p.version);
            }
            let _ = writeln!(out);
        }
    }
    if !programs.leftovers.is_empty() {
        let _ = writeln!(out, "\nLeft behind by uninstalled programs:");
        for l in &programs.leftovers {
            let _ = writeln!(
                out,
                "  {} ({})\n    {}",
                l.name,
                human_bytes(l.bytes),
                l.folder
            );
            if let Some(data) = &l.data_folder {
                let _ = writeln!(out, "    settings and data, which you may want: {data}");
            }
        }
        let _ = writeln!(out, "Preview removing them with `tidy leftovers clean`.");
    }
    let _ = writeln!(
        out,
        "\nDisable with `tidy startup disable <id>`; undo with `tidy startup enable <id>`. Only entries whose program is gone can be removed."
    );
    out
}

/// Renders the target list: id, risk, default minimum age, label.
pub fn render_targets(targets: &[Target]) -> String {
    let id_w = targets.iter().map(|t| t.id.len()).max().unwrap_or(0).max(2);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{:<id_w$}  {:<8}  {:>7}  LABEL",
        "ID", "RISK", "MIN AGE"
    );
    for t in targets {
        let note = if t.needs_elevation {
            " (needs admin)"
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "{:<id_w$}  {:<8}  {:>7}  {}{note}",
            t.id,
            risk_label(t.risk),
            format_age(t.min_age),
            t.label
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tidy_core::plan::{DeleteMode, ScanItem, SkippedTarget};

    fn cat(label: &str, risk: Risk, sizes: &[u64]) -> ScanCategory {
        ScanCategory {
            target_id: label.to_lowercase(),
            label: label.into(),
            description: String::new(),
            risk,
            mode: DeleteMode::Trash,
            impact: None,
            items: sizes
                .iter()
                .enumerate()
                .map(|(i, &bytes)| ScanItem {
                    path: format!("/p/{label}/{i}").into(),
                    bytes,
                    modified_unix: None,
                })
                .collect(),
            skipped_entries: 0,
            refused_items: 0,
            in_use_files: 0,
            in_use_bytes: 0,
        }
    }

    #[test]
    fn human_bytes_formats_units() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(1023), "1023 B");
        assert_eq!(human_bytes(1024), "1.0 KiB");
        assert_eq!(human_bytes(1536), "1.5 KiB");
        assert_eq!(human_bytes(5 * 1024 * 1024), "5.0 MiB");
        assert_eq!(human_bytes(3 * 1024 * 1024 * 1024), "3.0 GiB");
        assert_eq!(human_bytes(u64::MAX), "16777216.0 TiB");
    }

    #[test]
    fn summary_sorts_by_size_and_totals_safe_separately() {
        let r = ScanResult {
            categories: vec![
                cat("Logs", Risk::Review, &[1024]),
                cat("Cache", Risk::Safe, &[2048, 2048]),
            ],
            ..Default::default()
        };
        let text = render_scan(&r, false);
        let cache = text.find("Cache").unwrap();
        let logs = text.find("Logs").unwrap();
        assert!(cache < logs, "largest category first:\n{text}");
        assert!(text.contains(
            "Reclaimable: 5.0 KiB total | 4.0 KiB pre-selected (Safe) | 1.0 KiB to review"
        ));
        assert!(!text.contains("Left out"));
        assert!(!text.contains("/p/"));
    }

    #[test]
    fn items_are_listed_largest_first_and_capped() {
        let sizes: Vec<u64> = (1..=12).collect();
        let r = ScanResult {
            categories: vec![cat("Big", Risk::Safe, &sizes)],
            ..Default::default()
        };
        let text = render_scan(&r, true);
        assert!(text.contains("... and 2 more"));
        let first = text.find("/p/Big/11").unwrap(); // 12 bytes
        let second = text.find("/p/Big/10").unwrap();
        assert!(first < second);
        assert!(!text.contains("/p/Big/0"));
    }

    #[test]
    fn reports_skips_refusals_and_unscanned_targets() {
        let mut c = cat("Temp", Risk::Safe, &[10]);
        c.skipped_entries = 3;
        c.refused_items = 2;
        let r = ScanResult {
            categories: vec![c],
            skipped_targets: vec![SkippedTarget {
                target_id: "x".into(),
                label: "Update cache".into(),
                reason: "needs administrator rights".into(),
            }],
        };
        let text = render_scan(&r, false);
        assert!(text.contains("3 unreadable or special entries, 2 items refused"));
        assert!(text.contains("Not scanned: Update cache (needs administrator rights)"));
    }

    #[test]
    fn reports_files_skipped_for_being_in_use() {
        let mut c = cat("Temp", Risk::Safe, &[10]);
        c.in_use_files = 4;
        c.in_use_bytes = 2048;
        let r = ScanResult {
            categories: vec![c],
            ..Default::default()
        };
        let text = render_scan(&r, false);
        assert!(text.contains("Skipped because another program is using them: 4 files (2.0 KiB)"));
        assert!(!render_scan(&ScanResult::default(), false).contains("another program"));
    }

    #[test]
    fn targets_table_lists_ids_ages_and_elevation() {
        use tidy_core::plan::DeleteMode;
        let a = Target::new(
            "win.temp",
            "Temporary files",
            "d",
            Risk::Safe,
            DeleteMode::PermanentCache,
        )
        .with_min_age(std::time::Duration::from_secs(86_400));
        let b = Target::new(
            "win.wu",
            "Updates",
            "d",
            Risk::Advanced,
            DeleteMode::PermanentCache,
        )
        .needs_elevation();
        let text = render_targets(&[a, b]);
        assert!(text.contains("win.temp"));
        let temp_line = text.lines().find(|l| l.contains("win.temp")).unwrap();
        assert!(temp_line.contains("1d") && temp_line.contains("safe"));
        let wu_line = text.lines().find(|l| l.contains("win.wu")).unwrap();
        assert!(wu_line.contains("none") && wu_line.contains("(needs admin)"));
    }

    #[test]
    fn costly_rebuilds_are_always_explained_cheap_ones_only_in_detail_mode() {
        let mut high = cat("Gradle", Risk::Review, &[100]);
        high.impact = Some(Impact {
            rebuild: RebuildCost::High,
            note: "Gradle downloads everything again.".into(),
            warning: None,
        });
        let mut low = cat("Thumbs", Risk::Safe, &[50]);
        low.impact = Some(Impact {
            rebuild: RebuildCost::Low,
            note: "Thumbnails are redrawn.".into(),
            warning: None,
        });
        let r = ScanResult {
            categories: vec![high, low],
            ..Default::default()
        };
        let brief = render_scan(&r, false);
        assert!(brief.contains("Rebuild: high. Gradle downloads everything again."));
        assert!(!brief.contains("Thumbnails are redrawn"));
        let detail = render_scan(&r, true);
        assert!(detail.contains("Rebuild: low. Thumbnails are redrawn."));
    }

    #[test]
    fn warnings_are_always_shown_even_in_the_brief_view() {
        let mut c = cat("Maven", Risk::Review, &[100]);
        c.impact = Some(Impact {
            rebuild: RebuildCost::Low,
            note: "A quiet note.".into(),
            warning: Some("This is not only a cache; some artifacts may be gone for good.".into()),
        });
        let r = ScanResult {
            categories: vec![c],
            ..Default::default()
        };
        let brief = render_scan(&r, false);
        assert!(brief.contains("! WARNING: This is not only a cache"));
        assert!(
            !brief.contains("A quiet note"),
            "ordinary notes stay hidden when brief"
        );
        // A category without a warning shows none.
        let plain = ScanResult {
            categories: vec![cat("Plain", Risk::Safe, &[1])],
            ..Default::default()
        };
        assert!(!render_scan(&plain, true).contains("WARNING"));
    }

    #[test]
    fn wrap_breaks_on_words_and_indents_continuation_lines() {
        let text = "one two three four five six seven eight nine ten";
        let out = wrap(text, 20, 4);
        for (i, line) in out.lines().enumerate() {
            let limit = 20;
            assert!(line.chars().count() <= limit, "line {i} too long: {line:?}");
            if i > 0 {
                assert!(line.starts_with("    "), "{line:?}");
            }
        }
        assert_eq!(out.split_whitespace().collect::<Vec<_>>().join(" "), text);
        assert_eq!(wrap("", 20, 4), "");
        assert_eq!(
            wrap("supercalifragilisticexpialidocious", 10, 2),
            "supercalifragilisticexpialidocious"
        );
    }

    fn report_item(
        path: &str,
        bytes: u64,
        freed: u64,
        outcome: Outcome,
    ) -> tidy_core::plan::ItemReport {
        tidy_core::plan::ItemReport {
            target_id: "t".into(),
            path: path.into(),
            bytes,
            freed,
            outcome,
        }
    }

    #[test]
    fn dry_run_report_says_nothing_changed() {
        let r = CleanReport {
            items: vec![
                report_item("/a", 2048, 0, Outcome::WouldClean),
                report_item("/b", 1024, 0, Outcome::SkippedInUse),
            ],
            dry_run: true,
            cancelled: false,
        };
        let text = render_clean(&r);
        assert!(text.contains(
            "DRY RUN: nothing was changed. 1 of 2 items would be removed, freeing 2.0 KiB."
        ));
        assert!(text.contains("Left alone: 1 in use by another program (1.0 KiB)."));
    }

    #[test]
    fn real_report_counts_freed_and_explains_each_kind_of_skip() {
        let r = CleanReport {
            items: vec![
                report_item("/done", 100, 100, Outcome::Done),
                report_item(
                    "/new",
                    10,
                    0,
                    Outcome::NoLongerEligible {
                        reason: "too new".into(),
                    },
                ),
                report_item(
                    "/etc",
                    0,
                    0,
                    Outcome::RefusedBySafety {
                        reason: "path is protected".into(),
                    },
                ),
                report_item("/gone", 5, 0, Outcome::Gone),
                report_item(
                    "/bad",
                    7,
                    3,
                    Outcome::Error {
                        message: "disk error".into(),
                    },
                ),
            ],
            dry_run: false,
            cancelled: true,
        };
        let text = render_clean(&r);
        assert!(
            text.contains("Removed 1 of 5 items, freeing 103 B."),
            "{text}"
        );
        for needle in [
            "1 no longer qualify",
            "1 refused by the safety layer",
            "1 already gone",
            "1 failed",
            "/new: too new",
            "/etc: path is protected",
            "/bad: disk error",
            "cancelled",
        ] {
            assert!(text.contains(needle), "missing {needle:?} in:\n{text}");
        }
    }

    #[test]
    fn problem_list_is_capped() {
        let items = (0..14)
            .map(|n| {
                report_item(
                    &format!("/p{n}"),
                    1,
                    0,
                    Outcome::Error {
                        message: "x".into(),
                    },
                )
            })
            .collect();
        let text = render_clean(&CleanReport {
            items,
            ..Default::default()
        });
        assert!(text.contains("... and 4 more"));
    }

    #[test]
    fn insights_render_all_sections_and_state_what_tidy_will_not_do() {
        use tidy_core::insights::memory::{analyze, Snapshot};
        use tidy_core::insights::registry::{DanglingRef, RegistryReport};
        let m = analyze(&Snapshot {
            total_bytes: 16 * 1024 * 1024 * 1024,
            available_bytes: 8 * 1024 * 1024 * 1024,
            processes: vec![
                ("chrome.exe".into(), 1024),
                ("chrome.exe".into(), 1024),
                ("a.exe".into(), 10),
            ],
        });
        let reg = RegistryReport {
            entries_checked: 100,
            dangling: vec![DanglingRef {
                kind: RefKind::Uninstall,
                location: "HKCU\\X".into(),
                name: "Old App".into(),
                points_to: "C:\\Gone".into(),
            }],
            approx_bytes: 512,
            note: "Harmless.".into(),
        };
        let text = render_insights(Some(&m), Some(&reg), None);
        for needle in [
            "MEMORY AND PROGRAMS",
            "(3 processes running)"
                .trim_start_matches('(')
                .trim_end_matches(')'),
            "chrome.exe (2 processes)",
            "a.exe (1 process)",
            "does not stop programs",
            "REGISTRY (read-only",
            "Checked 100 entries; 1 point to files",
            "1 uninstall entries",
            "Old App -> C:\\Gone",
        ] {
            assert!(text.contains(needle), "missing {needle:?} in:\n{text}");
        }
        let na = render_insights(None, None, None);
        assert!(na.contains("not available") && na.contains("Not applicable"));
    }

    #[test]
    fn empty_result_renders_cleanly() {
        let text = render_scan(&ScanResult::default(), false);
        assert!(text.contains("Reclaimable: 0 B total | 0 B pre-selected (Safe) | 0 B to review"));
    }
}
