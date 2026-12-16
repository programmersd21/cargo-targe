// the entry point. everything else is a module so it can be tested without a terminal

// pure logic modules
// pure logic modules

// std filesystem, terminal and thread bits
mod attribute;
mod cli;
mod diff;
mod layout;
mod metadata;
mod model;
mod output;
mod scan;
mod size;
mod style;

// std filesystem bits
use std::fs;
// terminal detection, flushing and paths

// error handling and clap
use std::io::{IsTerminal, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

// error types and messages with paths
use anyhow::{Context, Result, anyhow, bail};
// clap derive
use clap::Parser;

// the parsed command line
use crate::cli::{Cli, Commands};
// snapshot shapes
use crate::model::{SCHEMA_VERSION, Snapshot};
// colours and stream rules
use crate::style::ColorMode;

// clap handles usage errors with exit code 2; everything else lands here
fn main() {
    // clap reads the global colour choice while rendering --help, so set it early
    let args = cli::args();
    // explicit --color wins, anstream handles detection otherwise
    anstream::ColorChoice::write_global(style::early_choice(&args));
    // run() returns the exit code we want
    let code = match run(args) {
        // 0 or 3, usually
        Ok(code) => code,
        // something broke
        Err(err) => {
            // red bold prefix, plain when colour is off
            let prefix = style::paint(
                style::render_color(ColorMode::Auto, std::io::stderr().is_terminal()),
                style::ERROR,
                "error:",
            );
            // print the whole error chain so the path that failed is visible
            anstream::eprintln!("{prefix} {err:#}");
            // first-run hint when there is simply no build yet
            if err.to_string().contains("run a build first") {
                // tell them the two commands to run next
                anstream::eprintln!("  try `cargo build`, then `cargo targe save base.json`");
            }
            // exit 1
            1
        }
    };
    // do not return from main, exit with the code we chose
    std::process::exit(code);
}

// gather everything, then dispatch to the command
fn run(args: Vec<String>) -> Result<i32> {
    // clap exits 2 on bad usage before we get here
    let cli = Cli::parse_from(args);
    // explicit --color wins over NO_COLOR, TERM=dumb and non-terminal streams
    let choice = style::stream_choice(cli.color);
    // anstream strips ansi codes for pipes and dumb terminals
    anstream::ColorChoice::write_global(choice);
    // pure renderer needs to know whether ansi is welcome
    let color = style::render_color(cli.color, std::io::stdout().is_terminal());
    // ascii bars when the locale probably cannot show block glyphs
    let ascii = style::render_ascii(false);
    // fit the terminal, or 80 columns when we cannot tell
    let config = style::RenderConfig {
        // ansi on or off
        color,
        // block or ascii bars
        ascii,
        // terminal width
        width: style::terminal_width(),
    };
    // build_dir, target_dir, rustc and metadata context
    let info = metadata::load()?;
    // dev, release, or whatever --profile said
    let profile = cli.profile_name();
    // only spin on a terminal, and never with NO_COLOR or TERM=dumb
    let spinner_enabled =
        std::io::stderr().is_terminal() && !style::no_color() && !style::dumb_term();
    // start the spinner thread, it waits a full second before drawing anything
    let (stop, handle) = start_spinner(spinner_enabled);
    // walk disk, with both roots from cargo metadata
    let outcome = scan::scan(
        &info.build_dir,
        &info.target_dir,
        cli.target.as_deref(),
        &profile,
    );
    // stop the spinner before printing anything else
    finish_spinner(stop, handle);
    // an error here is a real failure, not a partial result
    let outcome = outcome?;
    // warn on stderr, then mark the totals partial in the snapshot
    for warning in &outcome.warnings {
        // yellow warning prefix, plain when colour is off
        let prefix = style::paint(color, style::WARN, "warning:");
        // one warning per unreadable thing
        anstream::eprintln!("{prefix} {warning}");
    }

    // pure attribution, can still fail on absurd sizes
    let packages = attribute::attribute(outcome.entries, &info.context)?;
    // checked sum so the total cannot wrap around
    let total = packages.iter().try_fold(0_u64, |total, pkg| {
        // running total
        total
            // checked addition, no silent overflow
            .checked_add(pkg.size)
            // tell the user the total blew up
            .ok_or_else(|| anyhow!("total artifact size exceeds what i can add up"))
    })?;
    // one snapshot object for all three commands
    let snapshot = Snapshot {
        // current schema
        schema_version: SCHEMA_VERSION,
        // compiler string for the diff warning
        rustc: info.rustc.clone(),
        // profile name
        profile: profile.clone(),
        // target triple, or none for host
        target_triple: cli.target.clone(),
        // deduped total
        total,
        // partial flag from the scan
        partial: outcome.partial,
        // per package rows
        packages,
    };

    // no subcommand, save, or diff
    match cli.command {
        // just show the current sizes
        None => {
            // --json, pure json on stdout with no ansi
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&snapshot)?);
            // human table
            } else {
                anstream::print!("{}", output::plain_text(&snapshot, cli.top, config));
            }
            // all good
            Ok(0)
        }
        // write the snapshot to disk
        Some(Commands::Save { file }) => {
            // pretty json plus a trailing newline
            let json = serde_json::to_string_pretty(&snapshot)?;
            // atomic replace, so a crash never leaves a half snapshot
            write_snapshot(&file, &format!("{json}\n"))?;
            // all good
            Ok(0)
        }
        // compare against a saved snapshot
        Some(Commands::Diff { file, max_growth }) => {
            // read and parse, with the path in any error
            let baseline = load_snapshot(&file)?;
            // refuse schemas we do not know
            if baseline.schema_version != SCHEMA_VERSION {
                // say which schema we found and which we wanted
                bail!(
                    "snapshot {} uses schema version {}, but i only understand {}",
                    file.display(),
                    baseline.schema_version,
                    SCHEMA_VERSION
                );
            }
            // check for duplicate names or a total that does not add up
            validate_snapshot(&baseline, &file)?;
            // a diff across profiles or triples is meaningless
            if baseline.profile != snapshot.profile
                || baseline.target_triple != snapshot.target_triple
            {
                // include both sides so the mismatch is obvious
                bail!(
                    "i cannot diff snapshot {} (profile {}, target {:?}) against what is here now (profile {}, target {:?}); build and save with the same profile and target",
                    file.display(),
                    baseline.profile,
                    baseline.target_triple,
                    snapshot.profile,
                    snapshot.target_triple
                );
            }
            // different rustc is a warning, not a refusal
            let rustc_differs = baseline.rustc != snapshot.rustc;
            // stderr, plus a note in the text output later
            if rustc_differs {
                // yellow warning prefix, plain when colour is off
                let prefix = style::paint(color, style::WARN, "warning:");
                // compare the two compiler strings
                anstream::eprintln!(
                    "{prefix} rustc differs between snapshot ({}) and what is here now ({}), so take the diff with a grain of salt",
                    baseline.rustc,
                    snapshot.rustc
                );
            }
            // parse --max-growth if it was passed
            let limit = match &max_growth {
                // 50m, 1.21 GiB, 200k, whatever
                Some(text) => Some(
                    size::parse_size(text)
                        // bad size string, say what it was
                        .ok_or_else(|| anyhow!("i cannot parse {text:?} as a size for --max-growth, try something like 50m"))?,
                ),
                // no limit asked for
                None => None,
            };
            // either side can be partial
            let partial = snapshot.partial || baseline.partial;
            // ci should not pass on numbers we know are incomplete
            if limit.is_some() && partial {
                // straight refusal, no table
                bail!(
                    "i cannot check --max-growth on partial data, because i am missing files; fix the unreadable paths first"
                );
            }

            // pure diff, no disk
            let result = diff::diff(&baseline, &snapshot);
            // --json for diff, pure json on stdout
            if cli.json {
                println!("{}", output::diff_json(&result, cli.top, partial)?);
            // human table
            } else {
                anstream::print!(
                    "{}",
                    output::diff_text(&result, &profile, cli.top, partial, rustc_differs, config)
                );
            }
            // exit 3 only when growth beats the limit
            if let Some(limit) = limit
                // strictly greater, so hitting the exact limit passes
                && result.total_change > limit as i128
            {
                // that grew more than you said it could
                return Ok(3);
            }
            // fine
            Ok(0)
        }
    }
}

// spin on stderr only when a scan takes over a second, and only on a terminal
fn start_spinner(enabled: bool) -> (Arc<AtomicBool>, Option<JoinHandle<()>>) {
    // flag the thread watches to know when to stop
    let stop = Arc::new(AtomicBool::new(false));
    // no animation when stdout/stderr is a pipe or colour is off
    if !enabled {
        // nothing to draw
        return (stop, None);
    }
    // clone the stop flag for the thread
    let flag = Arc::clone(&stop);
    // one tiny background thread, no extra dependencies
    let handle = thread::spawn(move || {
        // wait a full second so fast scans never flicker
        thread::sleep(Duration::from_secs(1));
        // four frames, low effort
        let frames = ['|', '/', '-', '\\'];
        // frame index
        let mut index = 0;
        // keep going until the scan finishes
        while !flag.load(Ordering::Relaxed) {
            // draw one frame, overwriting the last one
            anstream::eprint!("\r{} scanning...", frames[index % frames.len()]);
            // make sure it appears before the next sleep
            let _ = std::io::stderr().flush();
            // next frame
            index += 1;
            // gentle pace
            thread::sleep(Duration::from_millis(120));
        }
        // clear the line so the table starts clean
        anstream::eprint!("\r\r");
        // flush the clear
        let _ = std::io::stderr().flush();
    });
    // hand back the stop flag and thread
    (stop, Some(handle))
}

// tell the spinner thread to stop and wait for it to clear its line
fn finish_spinner(stop: Arc<AtomicBool>, handle: Option<JoinHandle<()>>) {
    // signal the thread to stop
    stop.store(true, Ordering::Relaxed);
    // join if we actually started one
    if let Some(handle) = handle {
        // wait for the clear line to be written before printing the table
        let _ = handle.join();
    }
}

// read a snapshot json file, keeping the path in errors
fn load_snapshot(path: &Path) -> Result<Snapshot> {
    // read the file
    let text = fs::read_to_string(path)
        .with_context(|| format!("i could not read snapshot {}", path.display()))?;
    // parse it, with the path again
    serde_json::from_str(&text)
        .with_context(|| format!("i could not parse snapshot {}", path.display()))
}

// refuse hand-edited or corrupted snapshots we cannot trust
fn validate_snapshot(snapshot: &Snapshot, path: &Path) -> Result<()> {
    // catch duplicate package names
    let mut names = std::collections::HashSet::new();
    // sum with checked_add too
    let total = snapshot.packages.iter().try_fold(0_u64, |total, package| {
        // a duplicate name would make the diff ambiguous
        if !names.insert(package.name.as_str()) {
            // mention the file and the name
            bail!(
                "snapshot {} has duplicate package {:?}, so i cannot tell which one is which",
                path.display(),
                package.name
            );
        }
        // checked so a huge number cannot wrap
        total.checked_add(package.size).ok_or_else(|| {
            // mention which file
            anyhow!(
                "snapshot {} has package sizes that exceed what i can add up",
                path.display()
            )
        })
    })?;
    // recorded total must equal the sum of the rows
    if total != snapshot.total {
        // otherwise someone edited the json halfway
        bail!(
            "snapshot {} has an inconsistent total ({} bytes recorded, {} bytes in packages); i do not trust it",
            path.display(),
            snapshot.total,
            total
        );
    }
    // looks consistent
    Ok(())
}

// write snapshots atomically through a unique temp file
fn write_snapshot(path: &Path, contents: &str) -> Result<()> {
    // only need write_all here
    use std::io::Write;
    // create the temp file next to the destination so rename is on one filesystem
    let parent = path
        .parent()
        // bare filename has an empty parent
        .filter(|p| !p.as_os_str().is_empty())
        // current dir instead
        .unwrap_or(Path::new("."));
    // bare filename is required
    let name = path
        .file_name()
        // path ends in a slash or something equally unhelpful
        .ok_or_else(|| {
            anyhow!(
                "snapshot path {} has no file name, so i do not know where to write it",
                path.display()
            )
        })?;
    // filled in once we find a free name
    let mut temp = None;
    // 100 tries is plenty for one pid
    for attempt in 0..100_u32 {
        // hidden dotfile, pid and attempt number keep it unique
        let candidate = parent.join(format!(
            ".{}.{}.{}.tmp",
            name.to_string_lossy(),
            std::process::id(),
            attempt
        ));
        // create_new avoids clobbering anything
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            // got a free temp file
            Ok(file) => {
                // remember its path and handle
                temp = Some((candidate, file));
                // stop trying
                break;
            }
            // name taken, try the next attempt
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            // real error, do not keep guessing
            Err(err) => {
                // attach the directory that failed
                return Err(err).with_context(|| {
                    format!(
                        "i could not create a temporary snapshot file in {}",
                        parent.display()
                    )
                });
            }
        }
    }
    // none means we burned through all 100 attempts
    let (temp_path, mut file) = temp.ok_or_else(|| {
        // tell the user where
        anyhow!(
            "i could not find a unique temporary snapshot name in {}",
            parent.display()
        )
    })?;
    // do the write, sync and rename in one closure so cleanup is easy
    let result = (|| -> Result<()> {
        // write the json
        file.write_all(contents.as_bytes()).with_context(|| {
            format!(
                "i could not write the temporary snapshot {}",
                temp_path.display()
            )
        })?;
        // flush to disk before renaming
        file.sync_all().with_context(|| {
            format!(
                "i could not sync the temporary snapshot {}",
                temp_path.display()
            )
        })?;
        // atomic replace of the final snapshot
        fs::rename(&temp_path, path)
            .with_context(|| format!("i could not replace snapshot {}", path.display()))?;
        // done
        Ok(())
    })();
    // if anything failed, do not leave the temp file lying around
    if result.is_err() {
        // best effort cleanup, ignore errors
        let _ = fs::remove_file(&temp_path);
    }
    // success or the original error
    result
}
