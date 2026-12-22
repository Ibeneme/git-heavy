# Changelog

## Unreleased

### Added

- Works as a hook for the pre-commit framework
- `--staged` checks what is about to be committed, for use in a pre-commit hook
- `--max github` checks for files above the 100 MB limit that GitHub enforces
- `--deleted` lists only files that are not in HEAD
- `--exclude` skips files and folders
- `--sort` orders by stored size, biggest version or number of versions
- `--by type` and `--by folder` add files up
- `--json` prints results for scripts
- A `BIGGEST` column, which is the size that `--max` checks
- `--option=value` works as well as `--option value`

### Fixed

- Uses far less memory in repositories with a very long history, and runs faster
- A shallow clone is pointed out, because its older history is missing
- `--max` accepts sizes in TB
- The summary says "1 file" instead of "1 files"

## 0.1.0

First version.
