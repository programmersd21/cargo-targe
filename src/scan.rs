// disk access lives here and nowhere else. everything after this is pure

// std filesystem bits, including st_blocks
use std::fs;
// std filesystem and st_blocks
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

// errors with paths attached
use anyhow::{Result, bail};

// layout rules and file shapes
use crate::layout;
// our file shapes
use crate::model::{Attribution, FileEntry};

// what came off disk, plus how much we trust it
pub struct ScanOutcome {
    // one entry per distinct inode
    pub entries: Vec<FileEntry>,
    // human readable complaints about things we could not read
    pub warnings: Vec<String>,
    // true when warnings mean the total is missing something
    pub partial: bool,
}

// find the profile folders and walk them without following symlinks
pub fn scan(
    // from cargo metadata
    build_dir: &Path,
    target_dir: &Path,
    triple: Option<&str>,
    profile: &str,
) -> Result<ScanOutcome> {
    // may be none if that profile was not built
    let build_profile = layout::profile_dir(build_dir, triple, profile);
    // usually the same folder as build_profile
    let target_profile = layout::profile_dir(target_dir, triple, profile);

    // old deps/ layout gets a hard stop before we count anything
    for dir in [&build_profile, &target_profile].into_iter().flatten() {
        layout::reject_old_layout(dir)?;
    }

    // cargo normally keeps build and target directories together, so walk the same tree once.
    // cargo normally keeps build and target together, so walk the same tree once
    let mut dirs: Vec<PathBuf> = Vec::new();
    // whichever of the two profile dirs actually exists
    for dir in [build_profile, target_profile].into_iter().flatten() {
        // no duplicate walks when both paths are the same
        if !dirs.contains(&dir) {
            // add it once
            dirs.push(dir);
        }
    }
    // nothing built for this profile yet, do not invent a zero
    if dirs.is_empty() {
        bail!(
            "i could not find a {} profile under build {} or target {}; run a build first",
            profile,
            build_dir.display(),
            target_dir.display()
        );
    }

    // files, complaints, and the partial flag all filled by walk
    let mut entries = Vec::new();
    let mut warnings = Vec::new();
    let mut partial = false;
    // one tree at a time
    for dir in &dirs {
        // root and starting dir are the same here
        walk(dir, dir, &mut entries, &mut warnings, &mut partial);
    }

    // a profile with files but zero units means our layout guesses are wrong
    let has_units = entries
        .iter()
        .any(|entry| matches!(entry.attribution, Attribution::Unit(_)));
    // stop loudly instead of printing a table of zeroes
    if !entries.is_empty() && !has_units {
        bail!(
            "i found files under {} but no cargo 1.100 units i recognise, so i am stopping instead of telling you zero",
            dirs[0].display()
        );
    }

    // wrap it up
    Ok(ScanOutcome {
        // the files we found
        entries,
        // warnings to print on stderr
        warnings,
        // whether those warnings make the total partial
        partial,
    })
}

// iterative walk with an explicit stack, so deep trees do not blow the stack
fn walk(
    // profile root, used to classify paths
    root: &Path,
    // dir we start from
    dir: &Path,
    // where files accumulate
    entries: &mut Vec<FileEntry>,
    // where complaints accumulate
    warnings: &mut Vec<String>,
    // flipped to true if anything gets skipped
    partial: &mut bool,
) {
    // stack of dirs left to visit
    let mut pending = vec![dir.to_path_buf()];
    // pop one, push its subdirs, repeat until empty
    while let Some(current) = pending.pop() {
        // an unreadable dir makes the totals partial, not a hard failure
        let read = match fs::read_dir(&current) {
            // got the entries
            Ok(read) => read,
            // warn with the path and keep going with what we can read
            Err(err) => {
                // complaint carries the dir that failed
                warnings.push(format!("i could not read {}: {err}", current.display()));
                // numbers are missing a bit now
                *partial = true;
                // try the next dir on the stack
                continue;
            }
        };
        // each entry in this dir
        for item in read {
            let item = match item {
                // got one
                Ok(item) => item,
                // read_dir can fail midway, that only makes the result partial
                Err(err) => {
                    // mention the dir and the error
                    warnings.push(format!(
                        "i could not read an entry in {}: {err}",
                        current.display()
                    ));
                    // warning means the numbers are incomplete
                    *partial = true;
                    // skip this entry and keep going
                    continue;
                }
            };
            // full path, for errors and classification
            let path = item.path();
            let file_type = match item.file_type() {
                // got the type without following links
                Ok(file_type) => file_type,
                // if even that fails, warn and move on
                Err(err) => {
                    // path in the message, always
                    warnings.push(format!("i could not inspect {}: {err}", path.display()));
                    // partial total
                    *partial = true;
                    // next entry
                    continue;
                }
            };
            // symlinks are skipped, never followed
            if file_type.is_symlink() {
                // otherwise we could walk in circles forever
                continue;
            }
            // subdir goes on the stack for later
            if file_type.is_dir() {
                // no recursion here
                pending.push(path);
                // done with this entry
                continue;
            }
            // sockets, fifos and friends have no size worth charging
            if !file_type.is_file() {
                // skip
                continue;
            }
            let meta = match fs::symlink_metadata(&path) {
                // symlink_metadata again, so a last-second symlink swap cannot fool us
                Ok(meta) => meta,
                // stat failed, so we cannot know the size
                Err(err) => {
                    // warn with the path
                    warnings.push(format!("i could not stat {}: {err}", path.display()));
                    // totals are partial
                    *partial = true;
                    // move on
                    continue;
                }
            };
            // let layout.rs decide whose row this belongs to
            let attribution = layout::classify(root, &path);
            // record it for attribute.rs to dedupe
            entries.push(FileEntry {
                // allocated size, st_blocks is always 512-byte units on linux and macos
                size: meta.blocks() * 512,
                // device id, half of the inode key
                dev: meta.dev(),
                // inode number, the other half
                ino: meta.ino(),
                // unit, incremental or unknown
                attribution,
            });
        }
    }
    // got through the stack
}
