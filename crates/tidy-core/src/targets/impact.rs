//! What a user should expect after cleaning each built-in target. Kept in one place so the
//! wording is consistent and reviewable. Targets that already carry an impact (the
//! developer caches) keep theirs.

use crate::plan::{Impact, RebuildCost};

const IRREVERSIBLE: &str = "Emptying is permanent: these items cannot be restored afterwards.";

/// Default impact for a built-in target id, if it has one.
pub(crate) fn lookup(id: &str) -> Option<Impact> {
    use RebuildCost::{Low, Moderate, None};
    let (rebuild, note) = if id.contains(".browser.") {
        (Low, "Pages and images are downloaded again as you browse, so sites load a little slower at first. Close the browser first; files it is using are skipped. You stay signed in.")
    } else {
        match id {
            "win.temp" | "linux.tmp" => (None, "Programs recreate temporary files when they need them. Files in use are skipped."),
            "win.thumbnails" => (Low, "Explorer rebuilds thumbnails and icons as you open folders; folders with many pictures may take a moment to redraw."),
            "win.crash-dumps" => (None, "Only matters if you are debugging a crash or sending the dump to a developer."),
            "win.wer" => (None, "Only matters if you want to look at past error reports."),
            "win.update-cache" | "win.delivery-optimization" => (Low, "Windows downloads update files again if it needs them."),
            "win.recycle-bin" | "linux.trash" | "mac.trash" => (None, IRREVERSIBLE),
            "linux.cache" | "mac.caches" => (Low, "Programs rebuild their caches as needed; the first launch of an app afterwards may be slower."),
            "mac.logs" => (None, "Only matters if you are looking into a past problem."),
            "mac.xcode-derived-data" => (Moderate, "Xcode rebuilds from scratch: the next build of each project is a full build, which can take minutes, or much longer for large projects."),
            _ => return Option::None,
        }
    };
    Some(Impact {
        rebuild,
        note: note.to_string(),
        warning: Option::None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browsers_and_known_targets_have_impacts() {
        for id in [
            "win.browser.chrome",
            "mac.browser.firefox",
            "linux.browser.brave",
            "win.temp",
            "win.recycle-bin",
            "mac.xcode-derived-data",
        ] {
            assert!(lookup(id).is_some(), "{id}");
        }
        assert!(lookup("nonsense").is_none());
    }

    #[test]
    fn emptying_a_bin_warns_it_is_permanent() {
        for id in ["win.recycle-bin", "linux.trash", "mac.trash"] {
            assert!(lookup(id).unwrap().note.contains("permanent"), "{id}");
        }
    }

    #[test]
    fn xcode_is_a_moderate_rebuild() {
        assert_eq!(
            lookup("mac.xcode-derived-data").unwrap().rebuild,
            RebuildCost::Moderate
        );
    }
}
