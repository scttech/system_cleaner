//! How much has been cleaned up, worked out from the audit log.
//!
//! Permanent deletions and moves to the Trash are counted apart: only the former has
//! certainly freed space. Only completed removals count.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::audit::{AuditAction, AuditOutcome, AuditRecord};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Totals {
    pub deleted_items: u64,
    /// Space freed.
    pub deleted_bytes: u64,
    pub trashed_items: u64,
    /// Moved to the Trash: freed only once the Trash is emptied.
    pub trashed_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Month {
    /// `YYYY-MM`, in UTC.
    pub month: String,
    pub totals: Totals,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    /// When the first counted removal happened (RFC 3339).
    pub since: Option<String>,
    pub all_time: Totals,
    /// Newest first. Months with nothing removed are left out.
    pub months: Vec<Month>,
}

impl Totals {
    fn add(&mut self, action: AuditAction, bytes: u64) {
        let (items, total) = match action {
            AuditAction::Delete => (&mut self.deleted_items, &mut self.deleted_bytes),
            _ => (&mut self.trashed_items, &mut self.trashed_bytes),
        };
        *items += 1;
        *total = total.saturating_add(bytes);
    }
}

pub fn summarize(records: &[AuditRecord]) -> Summary {
    let mut summary = Summary::default();
    let mut months: BTreeMap<&str, Totals> = BTreeMap::new();
    for r in records {
        let removal = matches!(r.action, AuditAction::Delete | AuditAction::Trash);
        if !removal || r.outcome != AuditOutcome::Done {
            continue;
        }
        summary.all_time.add(r.action, r.bytes);
        if let Some(month) = r.ts.get(..7) {
            months.entry(month).or_default().add(r.action, r.bytes);
        }
        if !summary.since.as_ref().is_some_and(|s| *s <= r.ts) {
            summary.since = Some(r.ts.clone());
        }
    }
    summary.months = months
        .into_iter()
        .rev()
        .map(|(month, totals)| Month {
            month: month.to_string(),
            totals,
        })
        .collect();
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(ts: &str, action: AuditAction, bytes: u64, outcome: AuditOutcome) -> AuditRecord {
        AuditRecord {
            ts: ts.into(),
            action,
            path: "x".into(),
            path_raw: None,
            bytes,
            mode: None,
            outcome,
            error: None,
        }
    }

    #[test]
    fn deletions_and_trash_are_counted_apart_by_month() {
        use AuditAction::{Delete, Trash};
        use AuditOutcome::Done;
        let s = summarize(&[
            rec("2026-11-30T23:00:00Z", Delete, 100, Done),
            rec("2026-12-01T00:00:00Z", Delete, 20, Done),
            rec("2026-12-02T00:00:00Z", Trash, 3, Done),
        ]);
        assert_eq!(
            s.all_time,
            Totals {
                deleted_items: 2,
                deleted_bytes: 120,
                trashed_items: 1,
                trashed_bytes: 3,
            }
        );
        let months: Vec<_> = s
            .months
            .iter()
            .map(|m| {
                (
                    m.month.as_str(),
                    m.totals.deleted_bytes,
                    m.totals.trashed_bytes,
                )
            })
            .collect();
        assert_eq!(months, [("2026-12", 20, 3), ("2026-11", 100, 0)]);
        assert_eq!(s.since.as_deref(), Some("2026-11-30T23:00:00Z"));
    }

    #[test]
    fn only_completed_removals_count() {
        use AuditOutcome::{Done, Error, Refused, Skipped};
        let ts = "2026-12-01T00:00:00Z";
        let s = summarize(&[
            rec(ts, AuditAction::Delete, 1, Skipped),
            rec(ts, AuditAction::Delete, 1, Refused),
            rec(ts, AuditAction::Trash, 1, Error),
            rec(ts, AuditAction::Disable, 1, Done),
            rec(ts, AuditAction::RegistryDelete, 1, Done),
        ]);
        assert_eq!(s, Summary::default());
    }
}
