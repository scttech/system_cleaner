//! Plain-text rendering of scan results. Pure functions, so they are unit-tested.

use std::fmt::Write;

use tidy_core::plan::{Risk, ScanCategory, ScanResult};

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

    let safe: u64 = cats
        .iter()
        .filter(|c| c.risk == Risk::Safe)
        .map(|c| c.total_bytes())
        .sum();
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "Reclaimable: {} total, {} of it Safe (pre-selected)",
        human_bytes(result.total_bytes()),
        human_bytes(safe)
    );

    let skipped: u64 = cats.iter().map(|c| c.skipped_entries).sum();
    let refused: u64 = cats.iter().map(|c| c.refused_items).sum();
    if skipped > 0 || refused > 0 {
        let _ = writeln!(
            out,
            "Left out of the totals: {skipped} unreadable or special entries, {refused} items refused by the safety layer"
        );
    }
    for s in &result.skipped_targets {
        let _ = writeln!(out, "Not scanned: {} ({})", s.label, s.reason);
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
        assert!(text.contains("Reclaimable: 5.0 KiB total, 4.0 KiB of it Safe"));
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
    fn empty_result_renders_cleanly() {
        let text = render_scan(&ScanResult::default(), false);
        assert!(text.contains("Reclaimable: 0 B total, 0 B of it Safe"));
    }
}
