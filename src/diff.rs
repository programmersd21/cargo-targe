// comparing two snapshots. pure functions, so the tests are boring and fast

// name lookup
use std::collections::HashMap;

// json output for the diff
use serde::Serialize;

// the shapes we compare
use crate::model::{PackageData, Snapshot};

// derive debug and equality for tests
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
// one line of the diff table
pub struct DiffRow {
    // package name, or 'incremental' / 'unknown'
    pub package: String,
    // bytes before
    pub before: u64,
    // bytes after
    pub after: u64,
    // signed change, i128 so negative rows are fine
    pub change: i128,
    // proven reason, or an empty string when we cannot tell
    pub why: String,
}

// the whole diff, totals plus rows
#[derive(Debug, Clone, Serialize)]
// totals and rows together
pub struct DiffResult {
    // total before
    pub total_before: u64,
    // total after
    pub total_after: u64,
    // signed total change
    pub total_change: i128,
    // rows, biggest change first
    pub rows: Vec<DiffRow>,
}

// union the package names, then work out each row and reason
pub fn diff(before: &Snapshot, after: &Snapshot) -> DiffResult {
    // baseline packages by name
    let old: HashMap<&str, &PackageData> = before
        .packages
        .iter()
        .map(|pkg| (pkg.name.as_str(), pkg))
        .collect();
    // current packages by name
    let new: HashMap<&str, &PackageData> = after
        .packages
        .iter()
        .map(|pkg| (pkg.name.as_str(), pkg))
        .collect();
    // union of both sets, so removed packages show up too
    let mut names: Vec<&str> = old.keys().chain(new.keys()).copied().collect();
    // sorted so the name order is deterministic
    names.sort_unstable();
    // drop the duplicates from the union
    names.dedup();

    // one row per name
    let mut rows: Vec<DiffRow> = names
        .into_iter()
        // closure, one name at a time
        .map(|name| {
            // missing on the left means zero bytes
            let before_size = old.get(name).map_or(0, |pkg| pkg.size);
            // missing on the right means zero bytes
            let after_size = new.get(name).map_or(0, |pkg| pkg.size);
            // fill the row
            DiffRow {
                // package
                package: name.to_string(),
                // before
                before: before_size,
                // after
                after: after_size,
                // after minus before, as a signed number
                change: after_size as i128 - before_size as i128,
                // only proven reasons, never vibes
                why: why(name, old.get(name).copied(), new.get(name).copied()),
            }
        })
        // collect the rows
        .collect();

    // sort biggest change first, by absolute value so shrinkage shows up too
    rows.sort_by(|a, b| {
        b.change
            .unsigned_abs()
            .cmp(&a.change.unsigned_abs())
            // ties go by name, so the table does not jitter
            .then_with(|| a.package.cmp(&b.package))
    });

    // bundle it up
    DiffResult {
        // baseline total
        total_before: before.total,
        // current total
        total_after: after.total,
        // signed difference of the two totals
        total_change: after.total as i128 - before.total as i128,
        // sorted rows
        rows,
    }
}

// only say why when metadata actually proves it. blank beats a guess
fn why(name: &str, before: Option<&PackageData>, after: Option<&PackageData>) -> String {
    // these two rows are not cargo packages, so no metadata reason applies
    if name == "incremental" || name == "unknown" {
        // blank
        return String::new();
    }
    // four cases: appeared, vanished, neither, both
    match (before, after) {
        // showed up on this build
        (None, Some(_)) => "new".to_string(),
        // gone from this build
        (Some(_), None) => "removed".to_string(),
        // cannot happen, names came from the union
        (None, None) => String::new(),
        // both sides have it, so compare context
        (Some(old), Some(new)) => {
            // collect the reasons we can prove
            let mut parts = Vec::new();
            // version list changed, meaning a version was added or swapped
            if old.versions != new.versions {
                // spell an empty list as 'none'
                let from = if old.versions.is_empty() {
                    // nothing before
                    "none".to_string()
                } else {
                    // join them nicely
                    old.versions.join(", ")
                };
                // same for the after side
                let to = if new.versions.is_empty() {
                    // nothing after
                    "none".to_string()
                } else {
                    // join them nicely
                    new.versions.join(", ")
                };
                // record the version change
                parts.push(format!("versions: {from} -> {to}"));
            }
            // features turned on in after that were not on in before
            let added: Vec<&str> = new
                .features
                .iter()
                // only the new ones
                .filter(|f| !old.features.contains(f))
                // borrow the strings
                .map(String::as_str)
                .collect();
            // features that disappeared
            let removed: Vec<&str> = old
                .features
                .iter()
                // only the gone ones
                .filter(|f| !new.features.contains(f))
                // borrow the strings
                .map(String::as_str)
                .collect();
            // only mention features if something actually moved
            if !added.is_empty() || !removed.is_empty() {
                // bits of the feature note
                let mut changes = Vec::new();
                // added features get a plus
                if !added.is_empty() {
                    // e.g. +full, visit-mut
                    changes.push(format!("+{}", added.join(", ")));
                }
                // removed features get a minus
                if !removed.is_empty() {
                    // e.g. -full
                    changes.push(format!("-{}", removed.join(", ")));
                }
                // join added and removed with a comma
                parts.push(format!("features: {}", changes.join(", ")));
            }
            // versions and features together, or blank
            parts.join("; ")
        }
    }
}

// tests for diffing, no snapshots on disk
#[cfg(test)]
mod tests {
    // pull the diff in
    use super::*;
    // schema constant
    use crate::model::SCHEMA_VERSION;

    // make a package row for tests
    fn pkg(name: &str, size: u64, versions: &[&str], features: &[&str]) -> PackageData {
        // fill in the five fields
        PackageData {
            // name
            name: name.to_string(),
            // size
            size,
            // versions, from slices so calls stay short
            versions: versions.iter().map(|s| s.to_string()).collect(),
            // features, same deal
            features: features.iter().map(|s| s.to_string()).collect(),
        }
    }

    // make a snapshot for tests
    fn snapshot(total: u64, packages: Vec<PackageData>) -> Snapshot {
        // boring defaults except the bits the test cares about
        Snapshot {
            // current schema
            schema_version: SCHEMA_VERSION,
            // fixed string
            rustc: "rustc 1.100.1".to_string(),
            // dev profile
            profile: "dev".to_string(),
            // host build
            target_triple: None,
            // caller's total
            total,
            // complete data
            partial: false,
            // caller's rows
            packages,
        }
    }

    // additions and removals both appear, with the right sign
    #[test]
    fn added_and_removed_packages() {
        // one old package
        let before = snapshot(100, vec![pkg("old", 100, &[], &[])]);
        // one new package
        let after = snapshot(200, vec![pkg("new", 200, &[], &[])]);
        // run it
        let result = diff(&before, &after);
        // total grew by 100
        assert_eq!(result.total_change, 100);
        // two rows
        assert_eq!(result.rows.len(), 2);
        // new is biggest, so first
        assert_eq!(result.rows[0].package, "new");
        // zero before
        assert_eq!(result.rows[0].before, 0);
        // 200 after
        assert_eq!(result.rows[0].after, 200);
        // reason is literally 'new'
        assert_eq!(result.rows[0].why, "new");
        // old is second
        assert_eq!(result.rows[1].package, "old");
        // negative change
        assert_eq!(result.rows[1].change, -100);
        // reason is 'removed'
        assert_eq!(result.rows[1].why, "removed");
    }

    // size changed but context did not, so why stays empty
    #[test]
    fn changed_size_without_context_leaves_why_empty() {
        // same version
        let before = snapshot(100, vec![pkg("syn", 100, &["2.0.1"], &[])]);
        // same version, bigger
        let after = snapshot(150, vec![pkg("syn", 150, &["2.0.1"], &[])]);
        // run it
        let result = diff(&before, &after);
        // grew by 50
        assert_eq!(result.rows[0].change, 50);
        // no guess
        assert_eq!(result.rows[0].why, "");
    }

    // feature and version context is reported only when it actually changed
    #[test]
    fn reports_provable_feature_and_version_changes() {
        // two packages before
        let before = snapshot(
            100,
            vec![
                // tokio with no features
                pkg("tokio", 40, &["1.0.0"], &[]),
                // syn on 2.x
                pkg("syn", 60, &["2.0.1"], &[]),
            ],
        );
        // tokio gains full, syn gains a second version
        let after = snapshot(
            200,
            vec![
                // full turned on
                pkg("tokio", 90, &["1.0.0"], &["full"]),
                // both 2.x and 3.x now
                pkg("syn", 110, &["2.0.1", "3.0.0"], &[]),
            ],
        );
        // run it
        let result = diff(&before, &after);
        // find tokio
        let tokio = result.rows.iter().find(|r| r.package == "tokio").unwrap();
        // plus full
        assert_eq!(tokio.why, "features: +full");
        // find syn
        let syn = result.rows.iter().find(|r| r.package == "syn").unwrap();
        // version change spelled out
        assert_eq!(syn.why, "versions: 2.0.1 -> 2.0.1, 3.0.0");
    }

    // empty baseline should still produce a row
    #[test]
    fn zero_baseline() {
        // nothing yet
        let before = snapshot(0, vec![]);
        // one package now
        let after = snapshot(64, vec![pkg("syn", 64, &[], &[])]);
        // run it
        let result = diff(&before, &after);
        // all of it is growth
        assert_eq!(result.total_change, 64);
        // one row
        assert_eq!(result.rows.len(), 1);
        // called new
        assert_eq!(result.rows[0].why, "new");
    }

    // identical snapshots give zeroes and no reasons
    #[test]
    fn unchanged_snapshots() {
        // reuse the same snapshot twice
        let same = snapshot(64, vec![pkg("syn", 64, &[], &[])]);
        // run it
        let result = diff(&same, &same);
        // no total change
        assert_eq!(result.total_change, 0);
        // no row change
        assert_eq!(result.rows[0].change, 0);
        // no reason
        assert_eq!(result.rows[0].why, "");
    }
}
