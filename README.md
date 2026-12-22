# git-heavy

**Finds the files that make a git repository big, including ones you already deleted.**

[![CI](https://github.com/Ibeneme/git-heavy/actions/workflows/ci.yml/badge.svg)](https://github.com/Ibeneme/git-heavy/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

```console
$ git heavy
    STORED  SHARE     BIGGEST  VERSIONS  FILE
  879.2 KB    94%    878.9 KB         1  demo.mp4  (deleted)
   58.6 KB     6%     58.6 KB         1  logo.png
      52 B     0%        10 B         2  app.js

937.9 KB stored for 3 files. 879.2 KB of it is for files that are not in HEAD.
```

Deleting a video from your project does not shrink the repository. Git keeps every version, and everyone who clones it downloads them all. `git-heavy` shows where the space went.

- **Counts every version** of every file.
- **Marks deleted files** that still take up space.
- **Stops new ones** in CI with `--max`.

## Install

You need [Rust 1.85 or newer](https://rustup.rs), and git. It is one small program with no other crates.

```sh
cargo install --locked --git https://github.com/Ibeneme/git-heavy
```

Git picks it up as a command, so `git heavy` works anywhere. For help, use `git heavy -h`.

## Usage

```sh
git heavy                             # the 15 heaviest files
git heavy -n 50                       # show more
git heavy --sort versions             # the files that change most
git heavy --by type                   # add files up by extension
git heavy --by folder                 # add files up by top folder
git heavy --deleted                   # only files that are not in HEAD
git heavy --exclude docs/video        # skip a file or folder
git heavy --json                      # for scripts, with sizes in bytes
git heavy --max 5MB                   # exit with code 1 above 5 MB
git heavy --max github                # find files that GitHub will refuse
git heavy --max 5MB origin/main..HEAD # only what this branch adds
```

### Before a commit

A large file is easy to remove until it is committed. Save this as `.git/hooks/pre-commit` and make it executable:

```sh
#!/bin/sh
exec git heavy --staged --max 5MB
```

With [pre-commit](https://pre-commit.com), add this to `.pre-commit-config.yaml` instead, and run `pre-commit autoupdate` to pin a version:

```yaml
- repo: https://github.com/Ibeneme/git-heavy
  rev: main
  hooks:
    - id: git-heavy
      args: [--max, 5MB]
```

### In GitHub Actions

```yaml
- uses: actions/checkout@v7
  with:
    fetch-depth: 0
- run: cargo install --locked --git https://github.com/Ibeneme/git-heavy
- run: git heavy --max 5MB
```

Exit codes: `0` fine, `1` a file is bigger than `--max`, `2` something went wrong.

`STORED` is the compressed size inside `.git`. `BIGGEST` is the full size of the largest version, which is what `--max` checks.

## Making a repository smaller

`git-heavy` only reports. To remove files from history, use [git-filter-repo](https://github.com/newren/git-filter-repo). It rewrites history, so make a backup and tell everyone who has a copy first.

## Limits

A shallow clone only has recent history, so older files are missing from the report. `git-heavy` says so when it finds one. In GitHub Actions, set `fetch-depth: 0`.

A renamed file is listed under one of its names for each version. Files that are identical are counted once.

## Related tools

- [git-grump](https://github.com/Ibeneme/git-grump) grades your commit messages, and grumbles about the bad ones
- [envowed](https://github.com/Ibeneme/envowed) finds undocumented environment variables
- [casetrap](https://github.com/Ibeneme/casetrap) finds file name case mistakes that break on Linux
- [git-stray](https://github.com/Ibeneme/git-stray) finds work that exists only on your computer
- [localegap](https://github.com/Ibeneme/localegap) finds missing translations
- [mdsnag](https://github.com/Ibeneme/mdsnag) finds broken links in Markdown

## Contributing

Bug reports and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) explains how to get started.

## License

[MIT](LICENSE)
