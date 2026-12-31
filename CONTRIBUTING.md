# Contribute to Eagle Eye

This document is for Rust developers who want to change Eagle Eye.

## Build from source

You need [rustup](https://rustup.rs) and the Xcode Command Line Tools.
`rust-toolchain.toml` selects the Rust version.

| Task | Command |
| --- | --- |
| Run the app | `cargo run --release` |
| Build `target/bundle/Eagle Eye.app` | `script/bundle` |
| Run the tests | `cargo test --workspace` |
| Run the linter | `cargo clippy --workspace --all-targets --all-features` |
| Render the images of the documentation | `cargo run --release --example screenshots --features fixtures -- docs/images` |

A build on your own Mac needs no approval.
If the build fails with `xcrun: error: invalid active developer path`, run `xcode-select --install`.

## Measure the performance

A change must not make the monitor a load for the Mac.
To measure the preparation of the frames for a Mac with about 450 processes, run this command before and after your change:

```sh
cargo run --release --example frame_cost --features fixtures
```

The [README](README.md#performance) contains the results of the whole app.

## Source code

| Path | Content |
| --- | --- |
| `crates/eagle_eye` | The app: state, history, export, alerts, settings, and views |
| `crates/eagle_eye_metrics` | The library that samples the system. It does not depend on GPUI. |
| `script/bundle` | Creates and signs the app bundle |
| `.github/workflows/ci.yml` | Checks each pull request and each commit on `develop` |
| `.github/workflows/build.yml` | Tests a commit and builds the app bundle for the next two workflows |
| `.github/workflows/nightly.yml` | Replaces the nightly build |
| `.github/workflows/release.yml` | Publishes a release |

## Branches

| Branch | Content | A new commit publishes |
| --- | --- | --- |
| `develop` | The latest state. This is the default branch. | The prerelease `nightly`, which replaces the previous one |
| `main` | The released state | A release with a new tag |

To submit a change:

1. Create a branch from `develop`.
2. Use [Conventional Commits](https://www.conventionalcommits.org) for the commit messages.
3. Open a pull request to `develop`.
4. Merge the pull request with **Squash and merge** or **Rebase and merge** after the check succeeds.

## Publish a release

1. Open a pull request from `develop` to `main`:

   ```sh
   gh pr create --base main --head develop --title "Release" --body ""
   ```

2. Merge the pull request with **Create a merge commit** after the check succeeds.

The release workflow then tests the commit, builds the app, and creates the tag and the release.
The tag has the format `vYYYY.MM.DD-N`, for example `v2026.12.25-1`.
The date is the date in Japan. `N` counts the releases of that day and starts at 1.

To build the same commit again, run `gh workflow run release.yml --ref main`.
The new release gets the next number.

The [Homebrew tap](https://github.com/seijikohara/homebrew-tap) looks for a new release once a day.
To update the cask immediately, run `gh workflow run update.yml --repo seijikohara/homebrew-tap`.

If the release workflow fails, no release appears. Correct the cause, and run the workflow again.
If the nightly workflow fails, the previous nightly build stays available.

## Protected branches and tags

[Rulesets](https://github.com/seijikohara/eagle-eye/rules) protect the branches and the release tags.
They apply to everyone, including administrators.

| Ruleset | Target | Rules |
| --- | --- | --- |
| `develop` | `develop` | No deletion and no force push. Changes need a pull request, a successful check, and a linear history. |
| `main` | `main` | No deletion and no force push. Changes need a pull request, a successful check, and a merge commit. |
| `release tags` | `v*` | A tag cannot move, and nobody can delete it. |

The tag `nightly` has no protection, because it moves with each nightly build.
