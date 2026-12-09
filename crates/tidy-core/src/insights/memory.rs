//! Memory pressure and the programs using the most memory.
//!
//! "N processes are slowing down your PC" is not a measurement. A PC slows down from memory
//! pressure (little available RAM, so it swaps) or from CPU saturation; having many idle
//! processes does not. This report shows the real numbers.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sysinfo::{ProcessesToUpdate, System};

/// A plain snapshot, separated from `sysinfo` so the analysis is unit-testable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub total_bytes: u64,
    pub available_bytes: u64,
    /// `(name, resident memory)` for every process.
    pub processes: Vec<(String, u64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pressure {
    /// Plenty of memory free; closing programs will not make the PC faster.
    Low,
    Moderate,
    /// Little memory free; the system is likely swapping.
    High,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramMemory {
    pub name: String,
    /// Number of processes with this name (a browser is dozens).
    pub processes: usize,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryReport {
    pub total_bytes: u64,
    pub available_bytes: u64,
    /// Percentage of memory in use, 0-100.
    pub used_percent: u8,
    pub process_count: usize,
    pub pressure: Pressure,
    /// What the numbers mean, in plain English.
    pub verdict: String,
    /// Programs using the most memory, grouped by name, largest first.
    pub top: Vec<ProgramMemory>,
}

/// How many programs to list.
const TOP_N: usize = 10;

/// Analyses a snapshot. Pure.
pub fn analyze(s: &Snapshot) -> MemoryReport {
    let used = s.total_bytes.saturating_sub(s.available_bytes);
    let used_percent = if s.total_bytes == 0 {
        0
    } else {
        // Rounded to the nearest whole percent, capped at 100.
        ((used as u128 * 100 + s.total_bytes as u128 / 2) / s.total_bytes as u128).min(100) as u8
    };
    let free_percent = 100 - used_percent;
    let pressure = match free_percent {
        25.. => Pressure::Low,
        10..=24 => Pressure::Moderate,
        _ => Pressure::High,
    };
    let verdict = match pressure {
        Pressure::Low => format!(
            "Memory is not under pressure ({free_percent}% free). Closing programs would not make this PC faster, and many idle processes are normal."
        ),
        Pressure::Moderate => format!(
            "Memory use is moderate ({free_percent}% free). Closing the largest programs below would help only if the PC feels slow."
        ),
        Pressure::High => format!(
            "Memory is tight ({free_percent}% free), so the system is likely swapping to disk. Closing the largest programs below would genuinely help."
        ),
    };

    let mut groups: BTreeMap<&str, (usize, u64)> = BTreeMap::new();
    for (name, bytes) in &s.processes {
        let e = groups.entry(name.as_str()).or_default();
        e.0 += 1;
        e.1 += bytes;
    }
    let mut top: Vec<ProgramMemory> = groups
        .into_iter()
        .map(|(name, (processes, bytes))| ProgramMemory {
            name: name.to_string(),
            processes,
            bytes,
        })
        .collect();
    top.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    top.truncate(TOP_N);

    MemoryReport {
        total_bytes: s.total_bytes,
        available_bytes: s.available_bytes,
        used_percent,
        process_count: s.processes.len(),
        pressure,
        verdict,
        top,
    }
}

/// Reads the current memory state. Read-only. `None` if the OS refuses to report it.
pub fn snapshot() -> Option<Snapshot> {
    let mut sys = System::new().ok()?;
    sys.refresh_memory();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    Some(Snapshot {
        total_bytes: sys.total_memory(),
        available_bytes: sys.available_memory(),
        processes: sys
            .processes()
            .values()
            .map(|p| (p.name().to_string_lossy().into_owned(), p.memory()))
            .collect(),
    })
}

/// Convenience: snapshot and analyze.
pub fn report() -> Option<MemoryReport> {
    snapshot().map(|s| analyze(&s))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn snap(total: u64, available: u64, procs: &[(&str, u64)]) -> Snapshot {
        Snapshot {
            total_bytes: total,
            available_bytes: available,
            processes: procs.iter().map(|(n, b)| (n.to_string(), *b)).collect(),
        }
    }

    #[test]
    fn plenty_of_free_memory_is_low_pressure_and_says_closing_programs_wont_help() {
        let r = analyze(&snap(16 * GIB, 10 * GIB, &[("a", 1)]));
        assert_eq!(r.pressure, Pressure::Low);
        assert_eq!(r.used_percent, 38);
        assert!(r.verdict.contains("not under pressure"));
        assert!(r.verdict.contains("would not make this PC faster"));
    }

    #[test]
    fn pressure_thresholds() {
        let at = |free_pct: u64| analyze(&snap(100, free_pct, &[])).pressure;
        assert_eq!(at(100), Pressure::Low);
        assert_eq!(at(25), Pressure::Low);
        assert_eq!(at(24), Pressure::Moderate);
        assert_eq!(at(10), Pressure::Moderate);
        assert_eq!(at(9), Pressure::High);
        assert_eq!(at(0), Pressure::High);
    }

    #[test]
    fn tight_memory_recommends_closing_the_biggest_programs() {
        let r = analyze(&snap(16 * GIB, GIB, &[]));
        assert_eq!(r.pressure, Pressure::High);
        assert!(r.verdict.contains("swapping"));
    }

    #[test]
    fn programs_are_grouped_by_name_summed_and_sorted_largest_first() {
        let r = analyze(&snap(
            16 * GIB,
            8 * GIB,
            &[
                ("chrome.exe", 300),
                ("code.exe", 500),
                ("chrome.exe", 400),
                ("chrome.exe", 100),
                ("tiny.exe", 1),
            ],
        ));
        assert_eq!(r.process_count, 5);
        assert_eq!(r.top[0].name, "chrome.exe");
        assert_eq!(r.top[0].processes, 3);
        assert_eq!(r.top[0].bytes, 800);
        assert_eq!(r.top[1].name, "code.exe");
        assert_eq!(r.top.last().unwrap().name, "tiny.exe");
    }

    #[test]
    fn only_the_top_ten_programs_are_listed() {
        let procs: Vec<(String, u64)> = (0..25).map(|n| (format!("p{n:02}"), n)).collect();
        let s = Snapshot {
            total_bytes: GIB,
            available_bytes: GIB / 2,
            processes: procs,
        };
        let r = analyze(&s);
        assert_eq!(r.top.len(), 10);
        assert_eq!(r.process_count, 25);
        assert_eq!(r.top[0].name, "p24");
    }

    #[test]
    fn degenerate_inputs_do_not_panic_or_overflow() {
        let r = analyze(&snap(0, 0, &[]));
        assert_eq!(r.used_percent, 0);
        let r = analyze(&snap(10, 50, &[])); // available > total
        assert_eq!(r.used_percent, 0);
        let r = analyze(&snap(u64::MAX, 0, &[]));
        assert_eq!(r.used_percent, 100);
    }

    #[test]
    fn the_live_snapshot_is_plausible() {
        let Some(r) = report() else {
            eprintln!("skipped: the OS did not report memory");
            return;
        };
        assert!(r.total_bytes > 0);
        assert!(r.process_count > 0);
        assert!(r.used_percent <= 100);
    }

    #[test]
    fn report_serializes_to_json() {
        let r = analyze(&snap(GIB, GIB / 2, &[("a", 5)]));
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["pressure"], "low");
        assert_eq!(v["top"][0]["name"], "a");
    }
}
