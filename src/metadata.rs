// asking cargo where it put things, and what the graph looked like

// std collections, paths and processes
use std::collections::{BTreeSet, HashMap};
// std paths and processes
use std::path::PathBuf;
use std::process::Command;

// error context and the metadata crate
use anyhow::{Context, Result, bail};
// the metadata crate
use cargo_metadata::{Metadata, MetadataCommand};

// the context type we fill in
use crate::attribute::PackageContext;

// the answers from cargo that the rest of the tool needs
pub struct CargoInfo {
    // where intermediate units live, can differ from target_dir
    pub build_dir: PathBuf,
    // where final binaries and libraries live
    pub target_dir: PathBuf,
    // rustc --version, only to warn on mismatched snapshots
    pub rustc: String,
    // versions and features per package name, for the why column
    pub context: PackageContext,
}

// one cargo metadata call, plus a rustc version check
pub fn load() -> Result<CargoInfo> {
    // no --no-deps, we want the resolved graph too
    let meta = MetadataCommand::new()
        .exec()
        // keep the command in the error if it fails
        .context("i could not run cargo metadata")?;
    // camino path to a plain std path
    let target_dir = meta.target_directory.as_std_path().to_path_buf();
    // cargo_metadata 0.23 exposes build_directory as an option because older cargo omits it.
    // older cargo had no build_directory, so fall back to target_directory
    let build_dir = meta
        .build_directory
        .as_ref()
        .map(|path| path.as_std_path().to_path_buf())
        .unwrap_or_else(|| target_dir.clone());
    // one shell-out, just for the version string
    let rustc = rustc_version()?;
    // versions and enabled features, as context only
    let context = package_context(&meta);
    // bundle it all up
    Ok(CargoInfo {
        // build directory
        build_dir,
        // target directory
        target_dir,
        // compiler string
        rustc,
        // package context
        context,
    })
}

// first line of rustc --version. the rest is hashes we do not need
fn rustc_version() -> Result<String> {
    // follow RUSTC so cargo and our version check agree on the compiler
    let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let output = Command::new(compiler)
        .arg("--version")
        .output()
        .context("i could not run rustc --version")?;
    // nonzero status means no version to compare
    if !output.status.success() {
        // say what failed
        bail!(
            "i could not get a rustc version, it failed with {}",
            output.status
        );
    }
    // rustc prints utf8, but do not assume it forever
    let text = String::from_utf8(output.stdout)
        .context("rustc --version printed invalid utf8, so i cannot read it")?;
    // first line is enough, like 'rustc 1.100.1 ...'
    let first = text.lines().next().unwrap_or_default().trim().to_string();
    // an empty version is useless as a comparison
    if first.is_empty() {
        // complain instead of silently storing nothing
        bail!("rustc --version printed nothing, so i have no version to record");
    }
    // hand it back
    Ok(first)
}

// metadata describes the current graph, not old units still on disk
fn package_context(meta: &Metadata) -> PackageContext {
    // package name -> sorted set of versions, so two versions show up as two
    let mut versions: HashMap<String, BTreeSet<String>> = HashMap::new();
    // package name -> sorted set of enabled features
    let mut features: HashMap<String, BTreeSet<String>> = HashMap::new();
    // package id to name, so we can read resolve nodes later
    let names: HashMap<_, _> = meta
        .packages
        .iter()
        // id in, name out
        .map(|pkg| (&pkg.id, pkg.name.to_string()))
        // collect the lookup map
        .collect();

    // every package in the graph gets its version recorded
    for pkg in &meta.packages {
        // group by name, insert into the set
        versions
            .entry(pkg.name.to_string())
            .or_default()
            .insert(pkg.version.to_string());
    }
    // resolve is optional in metadata, so guard it
    if let Some(resolve) = &meta.resolve {
        // each node has the features enabled on that package
        for node in &resolve.nodes {
            // skip ids we somehow do not have a name for
            if let Some(name) = names.get(&node.id) {
                // union the features, sorted by BTreeSet
                features
                    .entry(name.clone())
                    .or_default()
                    .extend(node.features.iter().map(|f| f.to_string()));
            }
        }
    }

    // final map, keyed by folder-friendly names
    let mut context = PackageContext::new();
    // one entry per package name that had a version
    for (name, versions) in versions {
        // no features node means no enabled features
        let features = features.remove(&name).unwrap_or_default();
        // (versions, features), both sorted
        let value = (
            // versions as a vec for serde
            versions.into_iter().collect::<Vec<_>>(),
            // features as a vec for serde
            features.into_iter().collect::<Vec<_>>(),
        );
        // hyphenated cargo package name, matching build/<pkg>/
        context.insert(name.clone(), value.clone());
        // underscored crate name too, in case the folder uses that spelling
        context.insert(name.replace('-', "_"), value);
    }
    // off you go
    context
}
