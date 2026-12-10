# cargo-targe

![demo](assets/demo.png)

i made this because my `target/` kept getting bigger and `du` just told me the number without telling me why. so this saves a snapshot, i change something, build again, and it shows me which packages grew. that's the whole thing. i like the one thing.

and just so we're clear up front: it never deletes anything. not a file, not a folder, not a cache. i'll say that again further down, because i'd want to hear it twice.

## a real example

i saved a snapshot, rebuilt my own project, and ran `cargo targe diff base.json --top 5` on a 100-column terminal with colour off:

```
cargo targe · dev                                                  38.8 MiB -> 194.6 MiB  +155.8 MiB

  package           size     change  why
  incremental   47.3 MiB  +45.9 MiB
  cargo-targe   41.6 MiB  +41.6 MiB  new
  clap_builder  23.6 MiB  +23.6 MiB  new
  syn           11.6 MiB  -19.0 MiB  versions: 1.0.109, 2.0.119 -> 3.0.10; features: +full, -quote
  serde_core    13.0 MiB  +13.0 MiB  new
  ... and 34 more
```

with colour and a wider terminal, the bars show up: growth is red, shrinkage is green, package names are bold, headers are green and bold like cargo's, secondary text is dim, and the bars are cyan. only the 16 standard ansi colours, no background fills. `+` and `-` are always there, so colour is never the only signal.

`why` is only filled in when the data actually proves a reason. an empty cell means "i don't know", not "i guessed". and yes, `unknown` is a real row when i can't place a file. it stays visible instead of disappearing.

## install

```
cargo install --path .
```

that puts `cargo-targe` on your path, where cargo already knows how to find it. it builds on rust 1.88 or newer (edition 2024, obviously), but the folders it reads are cargo 1.100's layout. if your cargo is older and all you've got is a `target/debug/deps/` folder full of artifacts, this stops and tells you so instead of printing a confident table of garbage.

## usage

```
cargo targe                                  # size by package, right now
cargo targe save base.json                   # remember this state
cargo targe diff base.json                   # what changed since then
cargo targe diff base.json --max-growth 50m  # exit 3 if it grew more than this
```

shared flags on all of them: `--release`, `--profile <name>`, `--target <triple>`, `--json`, `--top <n>`, `--color auto|always|never`. `--release` is just a shortcut for the release profile, and `--profile dev` looks in `debug` because dev builds live in a folder called `debug`, which is its own seperate little joke. `--top 5` keeps the five biggest rows (or the five biggest changes in a diff) and leaves the total alone.

bars are sized against the largest visible row. when the terminal gets narrow, i drop the bars first, then `why`, and i never wrap a row. if the locale probably can't show block characters, i draw `#` bars instead.

`--color auto` turns colour off when stdout isn't a terminal, when `NO_COLOR` is non-empty, or when `TERM=dumb`. `--color always` or `--color never` wins over all of that. `--json` is pure json on stdout with no ansi at all; warnings and the spinner go to stderr. the spinner only shows up if a scan takes more than a second and only on a terminal.

`--max-growth` takes things like `50m`, `1.21 GiB`, `200k`. exit codes: 0 for fine, 1 for something broke, 2 for bad usage, 3 for "that grew more than you said it could". handy in ci, assuming the numbers are trustworthy (see the next bit).

### the numbers

i count allocated size with `blocks * 512` and count each `(dev, ino)` once, so my totals line up with `du`. cargo and rustc love hardlinks, like, really love them, and counting each one twice made my numbers look insane. symlinks aren't followed.

units come from `<build-dir>/[<triple>/]<profile>/build/<package>/<hash>/`, `incremental/` comes from the same profile folder, and if a file is shared between a unit and `incremental/`, the unit gets it. everything else that i can't place goes into `unknown`. versions and features come from `cargo metadata`, which describes the graph right now, not every old unit still sitting on disk, so i treat it as context only.

snapshots have a `schema_version`, the rustc version, the profile and the target triple. i refuse to diff snapshots whose profile or triple don't match, and i warn when rustc differs. if a file can't be read, i warn on stderr and mark the totals `(partial)`. with `--max-growth`, partial data is an error, because ci should not pass on numbers we both know are wrong.

### a fair comparison

old units pile up when you keep building in the same directory, so a diff against a snapshot from that same directory can make growth look bigger than it really is. i build each side into a fresh directory and set both `CARGO_TARGET_DIR` and `CARGO_BUILD_BUILD_DIR` to it before running `cargo build` and `cargo targe`. i get both paths from `cargo metadata`, so they don't have to be the same folder.

## where it's bad or unfinished

- linux and macos only. no windows yet, sorry.
- only cargo 1.100's layout. cargo calls it internal, so it can move and i'll have to chase it. all the layout guesses live in `src/layout.rs`, which is where i go first when a build starts reporting zero.
- if a profile has files but no units i recognise, i stop with a message instead of reporting zero. zero would be a lie.
- no config file, no plugins, no tui, no deleting. i kept it to the commands on this page on purpose.
- `why` can be blank even when a package grew. that's me being honest, not broken.

oh and, again: i don't delete your stuff. that's `cargo-sweep`, `cargo-sift` and `cargo-mark-sweep`. `cargo-heft` shows you what's in `target/` right now, and `cargo-bloat` looks inside the final binary. different questions, better tools for those. i just do the before-and-after part.

## how to help

use it, then tell me when it says something dumb. include the command you ran and what it printed, that's usually enough for me to figure it out. `cargo test` runs the tests, `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` are the checks i run before calling it done. patches are welcome too.

licensed under MIT, see [LICENSE-MIT](LICENSE-MIT).
