// every guess about cargo 1.100's artifact layout is quarantined here.
// cargo calls this layout internal, which is a polite way of saying "we may move it".
// if a build suddenly reports zero, start in this file and nowhere else.

// std paths
use std::path::{Path, PathBuf};

// anyhow for the hard stop
use anyhow::{Result, bail};

// our attribution enum
use crate::model::Attribution;

// dev becomes debug, everything else keeps its name
pub fn profile_folder(profile: &str) -> &str {
    // dev -> debug. whatever, that is the folder
    // the one special name, else pass through
    if profile == "dev" { "debug" } else { profile }
}

// find the profile folder, or none if that profile was not built
pub fn profile_dir(root: &Path, triple: Option<&str>, profile: &str) -> Option<PathBuf> {
    // find the profile folder, with the triple in front if we were given one.
    // returns none rather than making folders, because making folders is not our job
    // build from the root we were handed
    let mut path = root.to_path_buf();
    // target triples get their own folder in front
    if let Some(triple) = triple {
        // seperate dirs per target triple, when asked for
        path.push(triple);
    }
    path.push(profile_folder(profile));
    // exists check. ok, thrilling
    path.is_dir().then_some(path)
}

// is there at least one recognisable 1.100 unit under this profile?
fn has_units(dir: &Path) -> bool {
    // units live under build/<pkg>/<hash>/
    let build = dir.join("build");
    // no build folder means no units
    let Ok(pkgs) = std::fs::read_dir(&build) else {
        // give up quietly, the caller will decide what to do
        return false;
    };
    // one package folder at a time
    for pkg in pkgs.flatten() {
        let Ok(hashes) = std::fs::read_dir(pkg.path()) else {
            // unreadable package folder, try the next one
            continue;
        };
        // one hash folder at a time
        for hash in hashes.flatten() {
            let Ok(contents) = std::fs::read_dir(hash.path()) else {
                // unreadable hash folder, try the next one
                continue;
            };
            // if any child classifies as a unit, we are good
            if contents
                .flatten()
                .any(|file| matches!(classify(dir, &file.path()), Attribution::Unit(_)))
            {
                // found one
                return true;
            }
        }
    }
    // nothing we recognise
    false
}

// cargo before 1.100 dumped intermediates in <profile>/deps/.
// only stop when that is all we have; deps/ next to real units is just leftovers.
pub fn reject_old_layout(dir: &Path) -> Result<()> {
    // just one dir check, we are not detectives
    let deps = dir.join("deps");
    // old layout only, so none of the 1.100 guesses will work
    if deps.is_dir() && !has_units(dir) {
        // nope. hard stop, with the path so nobody has to guess which tree we looked at
        bail!(
            "i found the old cargo layout at {} (deps/); only the cargo 1.100 layout is supported, so build with cargo 1.100",
            deps.display()
        );
    }
    // either no deps folder, or real units sit next to it
    Ok(())
}

// turn a path under the profile into a package name, or shrug.
// units look like build/<pkg>/<hash>/..., where hash is hex-ish (at least 8 chars).
// anything that fails that sniff test goes to unknown on purpose, so it stays
// visible in the table instead of quietly vanishing.
pub fn classify(profile: &Path, path: &Path) -> Attribution {
    // strip the profile prefix. if it does not fit, unknown, bye
    // if the path is not under this profile, we have no idea
    let Some(relative) = path.strip_prefix(profile).ok() else {
        // bail out with unknown
        return Attribution::Unknown;
    };
    // walk down one folder at a time
    let mut parts = relative.components();
    // first folder decides what kind of thing this is
    match parts.next().and_then(|c| c.as_os_str().to_str()) {
        Some("build") => {
            // need build/<pkg>/<hash>/<something>, so grab pkg first
            let Some(pkg) = parts.next().and_then(|c| c.as_os_str().to_str()) else {
                // a stray file directly in build/, no package to blame
                // give up on this one
                return Attribution::Unknown;
            };
            // then the hash folder
            let Some(hash) = parts.next().and_then(|c| c.as_os_str().to_str()) else {
                // no hash, no unit
                // give up on this one too
                return Attribution::Unknown;
            };
            // cargo uses 16 hex chars. asking for 8+ leaves some room to move
            let is_hash = hash.len() >= 8 && hash.chars().all(|c| c.is_ascii_hexdigit());
            // empty pkg, fake hash, or nothing under the hash -> dont trust it
            if pkg.is_empty() || !is_hash || parts.next().is_none() {
                // not a unit after all
                return Attribution::Unknown;
            }
            // yep, a unit. the package name comes straight from the folder
            Attribution::Unit(pkg.to_string())
        }
        // incremental is its own row, not anyone's package
        Some("incremental") => Attribution::Incremental,
        // finals, lock files, mystery junk
        _ => Attribution::Unknown,
    }
}

// small checks on the layout rules
#[cfg(test)]
mod tests {
    // little guardrails so we notice before cargo does
    use super::*;

    #[test]
    // the one weird name, plus two boring ones
    fn maps_dev_to_debug() {
        // the one weird name, plus two boring ones
        // dev is the weird one
        assert_eq!(profile_folder("dev"), "debug");
        // release is normal
        assert_eq!(profile_folder("release"), "release");
        // custom is normal
        assert_eq!(profile_folder("custom"), "custom");
    }

    #[test]
    // paths nicked from a real build, plus a couple that should not count
    fn classifies_units_and_incremental() {
        // paths nicked from a real build, plus a couple that should not count
        // sample dir, nothing on disk
        let profile = Path::new("/tmp/target/debug");
        // hyphenated folder, 16 hex chars -> unit
        assert_eq!(
            classify(
                profile,
                Path::new("/tmp/target/debug/build/hyph-enated/28f90a8fdbcfff40/out/libx.rlib")
            ),
            Attribution::Unit("hyph-enated".to_string())
        );
        // incremental gets its own bucket
        assert_eq!(
            classify(
                profile,
                Path::new("/tmp/target/debug/incremental/foo-1234/s-abc/dep-graph.bin")
            ),
            Attribution::Incremental
        );
        // loose file at the profile root, no idea whose
        assert_eq!(
            classify(profile, Path::new("/tmp/target/debug/libfoo.rlib")),
            Attribution::Unknown
        );
        // hash too short, dont trust it
        assert_eq!(
            classify(
                profile,
                Path::new("/tmp/target/debug/build/foo/short/out/x")
            ),
            Attribution::Unknown
        );
    }
}
