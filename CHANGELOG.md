# changelog

## 0.1.0

- save and diff snapshots of package sizes under cargo's 1.100 layout, reading both `build_directory` and `target_directory` from `cargo metadata`.
- count allocated size (`blocks * 512`) once per `(dev, ino)`, skip symlinks, give shared inodes to units, and show unplaceable files in `unknown`.
- show proven `why` reasons from metadata versions and features; leave the cell blank otherwise.
- `--max-growth` with exit code 3 for ci, and refuse to check partial data.
- colour output with 16-colour ansi via `anstream` and `anstyle`, cargo-style help via `clap_cargo::style::CLAP_STYLING`, `--color auto|always|never`, width-aware columns, ASCII bars and a delayed spinner.
- `--json` pure json on stdout, warnings and progress on stderr.
- snapshots carry `schema_version`, rustc version, profile and target triple; diff refuses profile or triple mismatches and warns on rustc differences.
