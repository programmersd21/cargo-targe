// end-to-end tests with a tiny real workspace, no fake binary output

// std filesystem, paths, processes
use std::fs;
// file mode tweaks for the unreadable-dir test
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

// keeps parallel test fixtures from stepping on each other
static COUNTER: AtomicU64 = AtomicU64::new(0);

// a throwaway cargo project with its own target dir
struct Fixture {
    // where the project lives
    dir: PathBuf,
}

// building and running the real binary in a fixture
impl Fixture {
    // write a tiny project and build it offline
    fn new() -> Self {
        // unique id for this fixture
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        // temp dir, per pid
        let dir =
            std::env::temp_dir().join(format!("cargo-targe-test-{}-{id}", std::process::id()));
        // src/ first, so create_dir_all makes the parent too
        fs::create_dir_all(dir.join("src")).unwrap();
        // no dependencies, so --offline works anywhere
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"fixture-pkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        // fixture build failed, show stderr
        .unwrap();
        // one empty library, enough for cargo to make unit dirs
        fs::write(dir.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
        // --offline keeps tests off the network
        let build = Command::new("cargo")
            .args(["build", "--offline"])
            .current_dir(&dir)
            .output()
            .unwrap();
        // if cargo could not build it, the test is useless
        assert!(
            build.status.success(),
            "fixture build failed: {}",
            String::from_utf8_lossy(&build.stderr)
        );
        // hand back the fixture
        Self { dir }
    }

    // run the real cargo-targe binary as cargo would
    fn run(&self, args: &[&str]) -> Output {
        // cargo sets this for integration tests
        Command::new(env!("CARGO_BIN_EXE_cargo-targe"))
            .args(args)
            .current_dir(&self.dir)
            .output()
            .unwrap()
    }

    // find the unit out/ folder we can drop a fake artifact into
    fn unit_out_dir(&self) -> PathBuf {
        // the 1.100 layout, one hash dir under here
        let build = self.dir.join("target/debug/build/fixture-pkg");
        // scan the hash dirs
        for pkg in fs::read_dir(&build).unwrap() {
            // read_dir can fail, fine to panic in a fixture
            let path = pkg.unwrap().path();
            // this is the one we want
            if path.join("out").is_dir() {
                // hand it back
                return path.join("out");
            }
        }
        // no unit built, say where we looked
        panic!("no unit out directory in {}", build.display());
    }

    // drop a file of a known size into a unit out dir
    fn write_file(path: &Path, size: usize) {
        // x bytes, allocated size is what the tool charges
        fs::write(path, vec![b'x'; size]).unwrap();
    }
}

// fixture cleanup, even if the test panics
impl Drop for Fixture {
    // delete the temp project
    fn drop(&mut self) {
        // best effort, ignore cleanup failures
        let _ = fs::remove_dir_all(&self.dir);
    }
}

// stdout as a string, for assertions
fn stdout(output: &Output) -> String {
    // lossy is fine for test output
    String::from_utf8_lossy(&output.stdout).into_owned()
}

// stderr as a string, for assertions
fn stderr(output: &Output) -> String {
    // same deal
    String::from_utf8_lossy(&output.stderr).into_owned()
}

// save, grow a unit by 2 MiB, then check both exit codes
#[test]
fn save_diff_and_growth_exit_code() {
    // fresh build
    let fixture = Fixture::new();
    // snapshot path inside the fixture
    let base = fixture.dir.join("base.json");
    // save the baseline
    let saved = fixture.run(&["targe", "save", base.to_str().unwrap()]);
    // save must succeed
    assert!(saved.status.success(), "{}", stderr(&saved));

    // fake artifact inside a real unit out dir
    let grown = fixture.unit_out_dir().join("extra.bin");
    // 2 MiB, enough to trip a 1m limit and stay under 10m
    Fixture::write_file(&grown, 2 * 1024 * 1024);

    // limit lower than the growth
    let over = fixture.run(&[
        "targe",
        "diff",
        base.to_str().unwrap(),
        "--max-growth",
        "1m",
    ]);
    // exit 3 means growth limit exceeded
    assert_eq!(over.status.code(), Some(3), "{}", stderr(&over));
    // and the table should show the 2 MiB jump
    assert!(stdout(&over).contains("+2.0 MiB"));

    // limit higher than the growth
    let under = fixture.run(&[
        "targe",
        "diff",
        base.to_str().unwrap(),
        "--max-growth",
        "10m",
    ]);
    // exit 0 means we stayed under
    assert_eq!(under.status.code(), Some(0), "{}", stderr(&under));
}

// dev snapshot against --release has to be refused
#[test]
fn refuses_to_diff_a_different_profile() {
    // fresh build
    let fixture = Fixture::new();
    // snapshot path
    let base = fixture.dir.join("base.json");
    // save a dev snapshot first
    assert!(
        fixture
            .run(&["targe", "save", base.to_str().unwrap()])
            .status
            .success()
    );
    // now diff it with the release profile
    let output = fixture.run(&["targe", "diff", base.to_str().unwrap(), "--release"]);
    // refusal is exit 1
    assert_eq!(output.status.code(), Some(1));
    // and the error mentions profiles
    assert!(stderr(&output).contains("profile"));
}

// old deps/ layout is rejected, not silently miscounted
#[test]
fn rejects_the_old_cargo_layout() {
    // fresh build
    let fixture = Fixture::new();
    // hide the new layout so only the old one is present
    fs::rename(
        fixture.dir.join("target/debug/build"),
        fixture.dir.join("target/debug/build-hidden"),
    )
    .unwrap();
    // fake the old cargo layout
    fs::create_dir_all(fixture.dir.join("target/debug/deps")).unwrap();
    // scan it
    let output = fixture.run(&["targe"]);
    // hard stop
    assert_eq!(output.status.code(), Some(1));
    // error explains the old layout
    assert!(stderr(&output).contains("old cargo layout"));
    // and points at deps
    assert!(stderr(&output).contains("deps"));
}

// missing arguments give clap's usage exit code
#[test]
fn bad_usage_exits_two() {
    // fresh build
    let fixture = Fixture::new();
    // diff with no file
    let output = fixture.run(&["targe", "diff"]);
    // exit 2
    assert_eq!(output.status.code(), Some(2));
}

// an unreadable subdir should warn and mark totals partial, not abort
#[test]
fn unreadable_dir_marks_totals_partial() {
    // fresh build
    let fixture = Fixture::new();
    // fingerprint dir under a real unit
    let locked = fixture.unit_out_dir().parent().unwrap().join("fingerprint");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    // scan with json so we can check the partial flag
    let output = fixture.run(&["targe", "--json"]);
    // restore permissions before assertions so cleanup works
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    // scanning should still succeed
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    // and warn on stderr
    assert!(stderr(&output).contains("warning:"));
    // totals are marked partial
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["partial"], true);
}

// old deps/ next to recognised 1.100 units should not stop the scan
#[test]
fn old_deps_dir_does_not_block_recognised_units() {
    // fresh build
    let fixture = Fixture::new();
    // old layout folder present too
    fs::create_dir_all(fixture.dir.join("target/debug/deps")).unwrap();
    // plus a recognisable new-layout unit
    let unit = fixture
        .dir
        .join("target/debug/build/fake-pkg/0123456789abcdef/out");
    fs::create_dir_all(&unit).unwrap();
    fs::write(unit.join("x.bin"), b"1234").unwrap();
    // scan it
    let output = fixture.run(&["targe"]);
    // should not bail on the old folder
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    // and the new unit should show up
    assert!(stdout(&output).contains("fake-pkg"));
}

// rustc version should follow RUSTC, like cargo does
#[test]
fn rustc_version_respects_rustc_env() {
    // fresh build
    let fixture = Fixture::new();
    // fake rustc that prints a version we can recognise
    let script = fixture.dir.join("fake-rustc");
    fs::write(
        &script,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then\n  echo 'rustc 9.9.9-test'\n  exit 0\nfi\nexec /usr/bin/rustc \"$@\"\n",
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let base = fixture.dir.join("base.json");
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-targe"))
        .args(["targe", "save", base.to_str().unwrap()])
        .current_dir(&fixture.dir)
        .env("RUSTC", &script)
        .output()
        .unwrap();
    // save should succeed
    assert!(output.status.success(), "{}", stderr(&output));
    // and record the version from our fake rustc
    let json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&base).unwrap()).unwrap();
    assert_eq!(json["rustc"], "rustc 9.9.9-test");
}
