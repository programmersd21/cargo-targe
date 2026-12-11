// the shapes we save and hand around. no logic in here, thank god.

// serde, so snapshots survive being written to disk and read back
use serde::{Deserialize, Serialize};

// bump this if old snapshots would choke on the new format
pub const SCHEMA_VERSION: u32 = 1;

// one whole snapshot of a build. basically the answer to "what did i have"
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    // so we can refuse files from another schema instead of reading garbage
    pub schema_version: u32,
    // just to warn you when rustc changed, not to block the diff
    pub rustc: String,
    // dev, release, or whatever custom name you passed
    pub profile: String,
    // none means host build, some means you passed --target
    pub target_triple: Option<String>,
    // sum of the package sizes below, each inode counted once
    pub total: u64,
    // true when we could not read something and the numbers are missing a bit
    pub partial: bool,
    // the rows themselves, one per package
    pub packages: Vec<PackageData>,
}

// one row in the table. a name, a size, and whatever metadata told us
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PackageData {
    // the folder name under build/, or "incremental" or "unknown"
    pub name: String,
    // allocated bytes, st_blocks * 512
    pub size: u64,
    // optional in json, empty when there is no version context for this package
    #[serde(default)]
    pub versions: Vec<String>,
    // same deal for features
    #[serde(default)]
    pub features: Vec<String>,
}

// where a file came from. three options, that is it
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attribution {
    // a unit under build/<package>/<hash>/, carrying the folder name
    Unit(String),
    // sitting in incremental/, not anyone's package
    Incremental,
    // could not place it, so it goes in the unknown row
    Unknown,
}

// what we know about one file before deciding who gets charged for it
#[derive(Debug, Clone)]
pub struct FileEntry {
    // size in bytes
    pub size: u64,
    // yep, the device id
    pub dev: u64,
    // and the inode. together they keep hardlinks from double counting
    pub ino: u64,
    // unit, incremental or unknown, used to break ties on hardlinks
    pub attribution: Attribution,
}
