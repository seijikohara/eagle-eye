# Contribute to Eagle Eye

The document is for Rust developers who want to change Eagle Eye.

- **Language:** Eagle Eye is a native app, written in Rust.
- **User interface:** [GPUI](https://gpui.rs) draws the window on the GPU.
- **Components:** The buttons, the text field, the settings, and the title bar are components of [GPUI Kit](https://gpui-kit.com).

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

- **Approval:** A build on your own Mac needs no approval.
- **Missing tools:** If the build fails with `xcrun: error: invalid active developer path`, run `xcode-select --install`.

## Measure the performance

A change must not make the monitor a load for the Mac.
The example `frame_cost` measures the preparation of the frames for a Mac with about 450 processes.

1. Run the command before your change:

   ```sh
   cargo run --release --example frame_cost --features fixtures
   ```

2. Run the command again after your change.
3. Compare the results.

The [README](README.md#performance) contains the results of the whole app.

## Source code

| Path | Content |
| --- | --- |
| `crates/eagle_eye` | The app: state, history, export, alerts, settings, and views |
| `crates/eagle_eye/assets/theme.json` | The colors of the components, for the light and the dark appearance |
| `crates/eagle_eye/src/theme.rs` | The text sizes, and the colors of the parts that the app draws itself |
| `crates/eagle_eye/src/assets.rs` | The names of the icons |
| `crates/eagle_eye/src/ui/components.rs` | The elements that several views use |
| `crates/eagle_eye/src/ui` | The views. A comment above each own component states why GPUI Kit cannot replace it. |
| `crates/eagle_eye_metrics` | The library that samples the system. The library does not depend on GPUI. |
| `script/bundle` | Creates and signs the app bundle |
| `.github/workflows/ci.yml` | Checks each pull request and each commit on `develop` |
| `.github/workflows/build.yml` | Tests a commit and builds the app bundle for `nightly.yml` and `release.yml` |
| `.github/workflows/nightly.yml` | Replaces the nightly build |
| `.github/workflows/release.yml` | Publishes a release |

## Components and dependencies

- **Components:** Build the window with the components of [GPUI Kit](https://gpui-kit.com). Create an own element only if GPUI Kit has no component with the function, and describe the reason in a comment.
- **Versions:** Keep each crate at its latest version. The command `cargo update --dry-run --verbose` lists the crates with a newer version.
- **Older versions:** If another crate needs an older version, write the reason above the entry in `Cargo.toml`.
- **Unused crates:** Remove each crate and each feature that the code does not use.

## Sign the app with your own certificate

By default, `script/bundle` creates an ad hoc signature, so macOS cannot recognize two builds as the same app.

A certificate from your own keychain gives your builds the same identity on your own Mac:

1. Open **Keychain Access**, and select **Keychain Access** > **Certificate Assistant** > **Create a Certificate**.
2. Enter a name, such as `Eagle Eye Development`.
3. Select the identity type **Self Signed Root**.
4. Select the certificate type **Code Signing**.
5. Run the script with the name of the certificate:

   ```sh
   CODESIGN_IDENTITY="Eagle Eye Development" script/bundle
   ```

> [!CAUTION]
> Never add a certificate or its private key to the repository.

## Branches

| Branch | Content | Effect of each new commit |
| --- | --- | --- |
| `develop` | The latest state. `develop` is the default branch. | A workflow replaces the prerelease `nightly`. |
| `main` | The released state | A workflow publishes a release with a new tag. |

To submit a change:

1. Create a branch from `develop`.
2. Write the commit messages in the format of [Conventional Commits](https://www.conventionalcommits.org).
3. Open a pull request to `develop`.
4. After the check succeeds, merge the pull request with **Squash and merge** or **Rebase and merge**.

## Publish a release

1. Open a pull request from `develop` to `main`:

   ```sh
   gh pr create --base main --head develop --title "Release" --body ""
   ```

2. After the check succeeds, merge the pull request with **Create a merge commit**.

The release workflow then tests the commit, builds the app, and creates the tag and the release.

- **Format of the tag:** `vYYYY.MM.DD-N`, for example `v2026.12.28-1`
- **Date:** The date in Japan at the start of the workflow
- **Number:** `N` counts the releases of the date and starts at 1.

| Situation | Action |
| --- | --- |
| You want to build the same commit again. | Run `gh workflow run release.yml --ref main`. The release gets the next number. |
| You want to update the cask before the daily update of the [Homebrew tap](https://github.com/seijikohara/homebrew-tap). | Run `gh workflow run update.yml --repo seijikohara/homebrew-tap`. |
| The release workflow fails. | Correct the cause, and run the workflow again. A failed workflow publishes no release. |
| The nightly workflow fails. | Correct the cause, and run the workflow again. The previous nightly build stays available. |

## Protected branches and tags

[Rulesets](https://github.com/seijikohara/eagle-eye/rules) protect the branches and the release tags.
The rules apply to everyone, including administrators.

| Ruleset | Target | Rules |
| --- | --- | --- |
| `develop` | `develop` | No deletion and no force push. A change needs a pull request, a successful check, and a linear history. |
| `main` | `main` | No deletion and no force push. A change needs a pull request, a successful check, and a merge commit. |
| `release tags` | `v*` | Nobody can move or delete a tag. |

The tag `nightly` has no protection, because each nightly build moves the tag.

## Write the documents

The [document standard](https://github.com/seijikohara/homebrew-tap/blob/main/docs/document-standard.md) applies to all apps of the Homebrew tap.
The most important rules:

- **Sentences:** Write one fact in each sentence, in the active voice, with at most 25 words.
- **Nouns:** Repeat the noun instead of a demonstrative such as `this` or `those`.
- **Facts:** State measured values and conditions. Do not state an opinion or a guess.
- **Form:** Prefer a list or a table to a long explanation.
- **README:** Describe what the app does for its user. Technical elements belong in `CONTRIBUTING.md`.
