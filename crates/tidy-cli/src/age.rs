//! Parsing and formatting of minimum-age settings, e.g. `12h`, `3d`, `0`.

use std::time::Duration;

use anyhow::{bail, Context, Result};
use tidy_core::scan::AgePolicy;

/// Parses `0`, or a number followed by a unit: `s`, `m`, `h`, `d`, `w`.
pub fn parse_age(text: &str) -> Result<Duration> {
    let t = text.trim();
    if t == "0" {
        return Ok(Duration::ZERO);
    }
    let split = t.find(|c: char| !c.is_ascii_digit()).with_context(|| {
        format!("'{text}' needs a unit (s, m, h, d or w), for example 12h or 3d")
    })?;
    let (num, unit) = t.split_at(split);
    let n: u64 = num
        .parse()
        .with_context(|| format!("'{text}' is not a valid age, for example 12h or 3d"))?;
    let secs_per_unit: u64 = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86_400,
        "w" => 604_800,
        other => bail!("unknown age unit '{other}' in '{text}' (use s, m, h, d or w)"),
    };
    let secs = n
        .checked_mul(secs_per_unit)
        .with_context(|| format!("'{text}' is too large"))?;
    Ok(Duration::from_secs(secs))
}

/// The largest whole unit that divides the age evenly: `2d`, `36h`, `90m`, `none`.
pub fn format_age(age: Option<Duration>) -> String {
    let Some(age) = age else {
        return "none".into();
    };
    let s = age.as_secs();
    if s == 0 {
        return "none".into();
    }
    for (unit, size) in [("w", 604_800), ("d", 86_400), ("h", 3600), ("m", 60)] {
        if s % size == 0 {
            return format!("{}{unit}", s / size);
        }
    }
    format!("{s}s")
}

/// Builds the policy from `--min-age` and repeated `--min-age-for ID=AGE` flags. Unknown
/// target ids are an error, so a typo cannot silently leave a target at its default.
pub fn build_policy(
    all: Option<&str>,
    per_target: &[String],
    known_ids: &[&str],
) -> Result<AgePolicy> {
    let mut policy = AgePolicy {
        all: all.map(parse_age).transpose()?,
        ..Default::default()
    };
    for entry in per_target {
        let (id, age) = entry.split_once('=').with_context(|| {
            format!("'{entry}' should look like TARGET=AGE, for example win.temp=0")
        })?;
        if !known_ids.contains(&id) {
            bail!("unknown target '{id}' (run `tidy targets` to list them)");
        }
        policy.per_target.insert(id.to_string(), parse_age(age)?);
    }
    Ok(policy)
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: u64 = 3600;

    #[test]
    fn parses_units() {
        assert_eq!(parse_age("0").unwrap(), Duration::ZERO);
        assert_eq!(parse_age("90s").unwrap(), Duration::from_secs(90));
        assert_eq!(parse_age("15m").unwrap(), Duration::from_secs(900));
        assert_eq!(parse_age("12h").unwrap(), Duration::from_secs(12 * H));
        assert_eq!(parse_age("3d").unwrap(), Duration::from_secs(72 * H));
        assert_eq!(parse_age("2w").unwrap(), Duration::from_secs(336 * H));
        assert_eq!(parse_age(" 1d ").unwrap(), Duration::from_secs(24 * H));
        assert_eq!(parse_age("0d").unwrap(), Duration::ZERO);
    }

    #[test]
    fn rejects_bad_input_with_helpful_messages() {
        assert!(parse_age("").is_err());
        assert!(parse_age("5")
            .unwrap_err()
            .to_string()
            .contains("needs a unit"));
        assert!(parse_age("d").is_err());
        assert!(parse_age("-1d").is_err());
        assert!(parse_age("1.5d").is_err());
        assert!(parse_age("3x")
            .unwrap_err()
            .to_string()
            .contains("unknown age unit"));
        assert!(parse_age("99999999999999999d").is_err());
    }

    #[test]
    fn formats_ages() {
        assert_eq!(format_age(None), "none");
        assert_eq!(format_age(Some(Duration::ZERO)), "none");
        assert_eq!(format_age(Some(Duration::from_secs(86_400))), "1d");
        assert_eq!(format_age(Some(Duration::from_secs(7 * 86_400))), "1w");
        assert_eq!(format_age(Some(Duration::from_secs(36 * H))), "36h");
        assert_eq!(format_age(Some(Duration::from_secs(90 * 60))), "90m");
        assert_eq!(format_age(Some(Duration::from_secs(61))), "61s");
    }

    #[test]
    fn format_round_trips_through_parse() {
        for secs in [60, 3600, 86_400, 36 * H, 604_800] {
            let d = Duration::from_secs(secs);
            assert_eq!(parse_age(&format_age(Some(d))).unwrap(), d);
        }
    }

    #[test]
    fn builds_policy_from_flags() {
        let ids = ["win.temp", "win.wer"];
        let p = build_policy(
            Some("2d"),
            &["win.temp=0".to_string(), "win.wer=1w".to_string()],
            &ids,
        )
        .unwrap();
        assert_eq!(p.all, Some(Duration::from_secs(2 * 86_400)));
        assert_eq!(p.per_target["win.temp"], Duration::ZERO);
        assert_eq!(p.per_target["win.wer"], Duration::from_secs(604_800));
        assert_eq!(build_policy(None, &[], &ids).unwrap(), AgePolicy::default());
    }

    #[test]
    fn unknown_targets_and_malformed_entries_are_errors() {
        let ids = ["win.temp"];
        let err = build_policy(None, &["win.tmp=0".to_string()], &ids).unwrap_err();
        assert!(err.to_string().contains("unknown target 'win.tmp'"));
        assert!(build_policy(None, &["win.temp".to_string()], &ids).is_err());
        assert!(build_policy(None, &["win.temp=soon".to_string()], &ids).is_err());
        assert!(build_policy(Some("bogus"), &[], &ids).is_err());
    }
}
