# Contributing

Bug reports, ideas and pull requests are welcome.

## Set up

You need git and [Rust 1.85 or newer](https://rustup.rs).

```sh
git clone https://github.com/Ibeneme/git-heavy
cd git-heavy
cargo run -- --repo /path/to/a/repository
```

## Before you open a pull request

```sh
cargo fmt && cargo clippy --all-targets -- -D warnings && cargo test
```

- Add a test for what you changed. `tests/cli.rs` runs the real program against temporary repositories.
- Keep it to one change per pull request.
- Please don't add dependencies. Having none is a feature.
- Add a line to `CHANGELOG.md` if people will notice the change.
