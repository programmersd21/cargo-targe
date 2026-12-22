# contributing

thanks for poking around. i made this to answer one question: which packages grew between two builds? patches that help with that are welcome.

if an ai is helping you write them, point it at [AI_POLICY.md](AI_POLICY.md) first. that is where i keep the rules for comments, prose, tests and what never goes into this repo. if you change a rule there, update this file too so the two stay in sync.

before you start, check these:

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

i keep all the cargo 1.100 layout guesses in `src/layout.rs`. if a build suddenly reports zero, that is the first file i open. the pure logic (attribution, diffing, size parsing, rendering) lives in plain functions with unit tests, so you can test changes without touching disk. `tests/cli.rs` builds a tiny offline workspace and runs the real binary.

please do not add deleting behaviour. this tool never removes files, and i want to keep it that way. snapshots are just json, so changing the schema means bumping `SCHEMA_VERSION` and handling old files cleanly.

when you report a bug, include the command you ran, what it printed, your cargo and rustc versions, and whether `CARGO_BUILD_BUILD_DIR` is set. that saves me a lot of guessing.
