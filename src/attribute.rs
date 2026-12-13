// deciding who gets charged for which byte. pure, so the tests stay fast

// std collections
use std::collections::HashMap;

// our own shapes
use crate::model::{Attribution, FileEntry, PackageData};

// name -> (versions, features), straight from cargo metadata
pub type PackageContext = HashMap<String, (Vec<String>, Vec<String>)>;

// lower rank wins a hardlink fight. units beat incremental, incremental beats guesses
fn rank(attribution: &Attribution) -> u8 {
    // three cases, three numbers
    match attribution {
        // units get first dibs on a shared inode
        Attribution::Unit(_) => 0,
        // incremental comes second
        Attribution::Incremental => 1,
        // everything else comes last
        Attribution::Unknown => 2,
    }
}

// the table label for each attribution
fn label(attribution: &Attribution) -> &str {
    // same three cases, now as strings
    match attribution {
        // folder name from build/<pkg>/<hash>/
        Attribution::Unit(pkg) => pkg,
        // its own row
        Attribution::Incremental => "incremental",
        // and the catch-all row
        Attribution::Unknown => "unknown",
    }
}

// take every file we found, collapse duplicate inodes, sum by package
pub fn attribute(
    // one entry per file
    entries: Vec<FileEntry>,
    // cargo metadata context, used only for why
    context: &PackageContext,
    // size addition can overflow on absurd targets, so this can fail
) -> anyhow::Result<Vec<PackageData>> {
    // inode key -> (rank, owner, size). size is allocated bytes
    let mut owners: HashMap<(u64, u64), (u8, String, u64)> = HashMap::new();
    // one pass over the files. hardlinks made my totals look insane otherwise
    for entry in entries {
        // (dev, ino) is the identity of a file around here
        let key = (entry.dev, entry.ino);
        // first claim, or a better claim takes over. equal rank goes by name so order cannot change the answer
        let replace = match owners.get(&key) {
            // nobody owns this inode yet, so sure
            None => true,
            // stronger rank wins, and equal ranks settle alphabetically
            Some((current, owner, _)) => {
                // rank of the newcomer
                let candidate = rank(&entry.attribution);
                // beats on rank, or ties on rank and comes earlier by name
                candidate < *current
                    || (candidate == *current && label(&entry.attribution) < owner.as_str())
            }
        };
        // rotate the owner if we won
        if replace {
            // stash the winner along with its rank
            owners.insert(
                key,
                // rank, owner name, size. a tuple because a struct felt like overkill
                (
                    // lower is better
                    rank(&entry.attribution),
                    // the row this file lands in
                    label(&entry.attribution).to_string(),
                    // allocated bytes, already counted once
                    entry.size,
                ),
            );
        }
    }

    // sum up each owner's files
    let mut totals: HashMap<String, u64> = HashMap::new();
    // yep, another loop
    for (_, (_, package, size)) in owners {
        // grab the running total for this owner, starting at zero
        let total = totals.entry(package.clone()).or_insert(0_u64);
        // checked_add so a huge target errors instead of wrapping around
        *total = total.checked_add(size).ok_or_else(|| {
            // errors carry the package name, so you know who blew up
            anyhow::anyhow!("artifact size for {package:?} exceeds what i can add up")
        })?;
    }

    // turn the raw totals into rows we can print
    let mut packages: Vec<PackageData> = totals
        .into_iter()
        // named closure, really just attaching metadata context
        .map(|(name, size)| {
            // incremental and unknown are not cargo packages, so no versions or features
            let (versions, features) = if name == "incremental" || name == "unknown" {
                // empty context for the two pseudo packages
                (Vec::new(), Vec::new())
            } else {
                // look up versions and features, or empty if metadata does not know this name
                context.get(&name).cloned().unwrap_or_default()
            };
            // build the row
            PackageData {
                // folder name
                name,
                // summed size
                size,
                // versions from metadata
                versions,
                // features from metadata
                features,
            }
        })
        // collect into a vec
        .collect();
    // alphabetical, so the table does not jitter between runs
    packages.sort_by(|a, b| a.name.cmp(&b.name));
    // hand it back
    Ok(packages)
}

// little tests for the inode logic, no disk needed
#[cfg(test)]
mod tests {
    // pull the helpers in
    use super::*;

    // build a fake file entry for tests
    fn entry(dev: u64, ino: u64, size: u64, attribution: Attribution) -> FileEntry {
        // just fills the four fields
        FileEntry {
            // size
            size,
            // device
            dev,
            // inode
            ino,
            // attribution
            attribution,
        }
    }

    // same inode twice should still count once
    #[test]
    fn counts_each_inode_once() {
        // two copies of one file plus one other file
        let entries = vec![
            entry(1, 10, 4096, Attribution::Unit("syn".into())),
            entry(1, 10, 4096, Attribution::Unit("syn".into())),
            entry(1, 11, 8192, Attribution::Unit("syn".into())),
        ];
        // run the attribution
        let packages = attribute(entries, &PackageContext::new()).unwrap();
        // one package
        assert_eq!(packages.len(), 1);
        // 4096 + 8192, not three times 4096 plus 8192
        assert_eq!(packages[0].size, 12288);
    }

    // when a unit and incremental share an inode, the unit wins
    #[test]
    fn gives_shared_inodes_to_units() {
        // incremental first on purpose, to prove rank beats order
        let entries = vec![
            entry(1, 10, 4096, Attribution::Incremental),
            entry(1, 10, 4096, Attribution::Unit("syn".into())),
            entry(1, 11, 4096, Attribution::Unknown),
        ];
        // run it
        let packages = attribute(entries, &PackageContext::new()).unwrap();
        // syn and unknown, incremental lost its file
        assert_eq!(packages.len(), 2);
        // first row is syn
        assert_eq!(packages[0].name, "syn");
        // and it got the 4096 bytes
        assert_eq!(packages[0].size, 4096);
        // second row is unknown
        assert_eq!(packages[1].name, "unknown");
        // with its own 4096 bytes
        assert_eq!(packages[1].size, 4096);
        // incremental vanished, as it should
        assert!(!packages.iter().any(|p| p.name == "incremental"));
    }

    // stray files must show up, not disappear
    #[test]
    fn puts_unplaceable_files_in_unknown() {
        // one unplaceable file
        let entries = vec![entry(1, 20, 512, Attribution::Unknown)];
        // run it
        let packages = attribute(entries, &PackageContext::new()).unwrap();
        // one row
        assert_eq!(packages.len(), 1);
        // called unknown
        assert_eq!(packages[0].name, "unknown");
        // with its size intact
        assert_eq!(packages[0].size, 512);
    }

    // two units sharing one inode should pick the same owner in any order
    #[test]
    fn shared_inodes_between_units_are_deterministic() {
        // same inode, two unit names
        let alpha = entry(1, 10, 4096, Attribution::Unit("alpha".into()));
        let zeta = entry(1, 10, 4096, Attribution::Unit("zeta".into()));
        // first order
        let forward = attribute(vec![alpha.clone(), zeta.clone()], &PackageContext::new()).unwrap();
        // second order
        let backward = attribute(vec![zeta, alpha], &PackageContext::new()).unwrap();
        // same answer either way
        assert_eq!(forward, backward);
        // alphabetical winner
        assert_eq!(forward[0].name, "alpha");
    }
}
