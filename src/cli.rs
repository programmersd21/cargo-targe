// command line parsing, plus one hack to make cargo happy

// std
use std::path::PathBuf;

// clap does the heavy lifting
use clap::{Parser, Subcommand};

// our colour switch
use crate::style::ColorMode;

// the four commands, right at the top of --help
const EXAMPLES: &str = "\
examples:
  cargo targe                                  # size by package, right now
  cargo targe save base.json                   # remember this state
  cargo targe diff base.json                   # what changed since then
  cargo targe diff base.json --max-growth 50m  # exit 3 if it grew more than this";

// derive all the parsing, no hand written match on argv
#[derive(Debug, Parser)]
#[command(
    name = "cargo-targe",
    version,
    about = "i show you where your cargo target directory grows",
    before_help = EXAMPLES,
    styles = clap_cargo::style::CLAP_STYLING
)]
// the whole command line. every flag is global so it works before or after save/diff
pub struct Cli {
    // no subcommand means 'just show me the sizes'
    #[command(subcommand)]
    pub command: Option<Commands>,

    // shortcut for --profile release
    #[arg(long, global = true, help = "use the release profile")]
    pub release: bool,
    // explicit profile wins over --release
    #[arg(long, global = true, help = "profile name, i default to dev")]
    pub profile: Option<String>,
    // target triple, when building for something other than the host
    #[arg(long, global = true, help = "target triple, if you built for one")]
    pub target: Option<String>,
    // json instead of the table
    #[arg(long, global = true, help = "print json instead of a table")]
    pub json: bool,
    // only show the top n rows
    #[arg(long, global = true, help = "only show the top n rows")]
    pub top: Option<usize>,
    // colour override, auto by default
    #[arg(long, global = true, value_enum, default_value_t = ColorMode::Auto, help = "colour output: auto, always or never")]
    pub color: ColorMode,
}

// the two things this tool actually does
#[derive(Debug, Subcommand)]
pub enum Commands {
    // write a snapshot for later
    #[command(about = "i'll save current artifact sizes to a snapshot")]
    // where to write it
    Save { file: PathBuf },
    // compare now against a saved snapshot
    #[command(about = "i'll compare current sizes with a saved snapshot")]
    Diff {
        // the snapshot to compare with
        file: PathBuf,
        // exit 3 if growth beats this. handy in ci
        #[arg(long, help = "exit 3 if it grew more than this")]
        max_growth: Option<String>,
    },
}

// just the profile decision, pulled out so tests can poke at it
impl Cli {
    // --profile beats --release beats dev, in that order
    pub fn profile_name(&self) -> String {
        // explicit name, no guessing
        if let Some(profile) = &self.profile {
            // take it as given
            profile.clone()
        // otherwise --release means release
        } else if self.release {
            // yep, that one
            "release".to_string()
        // default dev builds live in debug, handled in layout.rs
        } else {
            "dev".to_string()
        }
    }
}

// cargo passes "targe" as the first argument, so drop it before clap sees it
// cargo passes "targe" as the first argument, so drop it before clap sees it
pub fn args() -> Vec<String> {
    // argv[0] stays, parse_from expects it there
    let mut args: Vec<String> = std::env::args().collect();
    // only drop it from position 1, not from anywhere else
    if args.get(1).map(String::as_str) == Some("targe") {
        // bye, extra word
        args.remove(1);
    }
    // off to clap
    args
}

// small checks so flag precedence does not quietly drift
#[cfg(test)]
mod tests {
    // pull the parser in
    use super::*;

    // --release should pick release
    #[test]
    fn release_selects_release_profile() {
        // parse like cargo would invoke us
        let cli = Cli::parse_from(["cargo-targe", "--release"]);
        // yep, release
        assert_eq!(cli.profile_name(), "release");
    }

    // an explicit --profile should win, even with --release
    #[test]
    fn explicit_profile_wins_over_release() {
        // both flags on purpose
        let cli = Cli::parse_from(["cargo-targe", "--release", "--profile", "custom"]);
        // custom wins
        assert_eq!(cli.profile_name(), "custom");
    }

    // global flags still work after the subcommand
    #[test]
    fn global_flags_work_after_subcommands() {
        // diff plus a size limit plus json
        let cli = Cli::parse_from([
            "cargo-targe",
            "diff",
            "base.json",
            "--max-growth",
            "50m",
            "--json",
        ]);
        // json survived the subcommand
        assert!(cli.json);
        // and so did --max-growth
        assert!(matches!(
            cli.command,
            Some(Commands::Diff {
                max_growth: Some(_),
                ..
            })
        ));
    }
}
