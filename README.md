<img src="docs/images/icon.png" alt="" width="96">

# Eagle Eye

Eagle Eye is a system monitor for macOS.
It shows the CPU, memory, GPU, network, disk, and energy use of a Mac in one window.
[GPUI](https://gpui.rs) draws the window on the GPU.

This document is for Mac users who want to install the app, and for Rust developers who want to change it.

![The CPU view, with the load of each core and the busiest processes](docs/images/cpu-dark.png)

## What the window shows

The focused resource is large and in color.
The other resources stay gray in the sidebar until they need attention.

| Resource | Main chart | Additional readings |
| --- | --- | --- |
| CPU | User and system load | Load of each core, load average, uptime |
| Memory | App, wired, and compressed memory | Memory pressure, cached files, swap |
| GPU | Load | Renderer and tiler load, GPU memory, power |
| Network | Received and sent data | The four busiest interfaces, totals since startup |
| Disk | Read and written data | Free space of each volume, operations |
| Energy | Power of the CPU, GPU, and Neural Engine | Chip temperature, battery |

The process table below the chart follows the focus.
For example, the memory view sorts the processes by memory.

![The memory view, with the process tree and the details of a process](docs/images/memory-dark.png)

### Go back in time

Eagle Eye records the last 3,600 samples, which is one hour at the default interval.
Click the chart to see the whole window as it was at that moment.
Recording continues while the window shows the past.

Past samples contain only the busiest processes, because a full list for each sample would need more memory.

![The energy view, paused at an earlier moment](docs/images/energy-light.png)

### Alerts

Eagle Eye logs an alert for each of these conditions:

- The CPU or the GPU stays busy for 15 seconds.
- The memory pressure rises.
- A volume is almost full.
- The Mac slows down because of heat.
- The battery is low.

## Install the nightly build

A nightly build contains the latest commit of the `main` branch.
You need a Mac with Apple silicon and macOS 13 or later.
Development and tests use macOS 26. Earlier versions are untested.

1. Download [`EagleEye-nightly-arm64.zip`](https://github.com/seijikohara/eagle-eye/releases/download/nightly/EagleEye-nightly-arm64.zip).
2. Open the archive, and move **Eagle Eye** to the **Applications** folder.
3. Open **Eagle Eye**. macOS blocks the first start, because Apple did not notarize the build.
4. Open **System Settings**, and select **Privacy & Security**.
5. Next to the message about Eagle Eye, select **Open Anyway**.

GitHub signs a record of the origin of each build.
To make sure that this repository produced your download, run this command before you open the archive:

```sh
gh attestation verify EagleEye-nightly-arm64.zip --repo seijikohara/eagle-eye
```

If the command reports an error, delete the archive and download it again.

## Keyboard shortcuts

| Keys | Action |
| --- | --- |
| <kbd>⌘1</kbd> to <kbd>⌘6</kbd> | Focus a resource |
| <kbd>Space</kbd> | Pause, or return to live data |
| <kbd>←</kbd> <kbd>→</kbd> | Show the previous or the next sample |
| <kbd>⌘L</kbd> | Return to live data |
| <kbd>⌘+</kbd> <kbd>⌘−</kbd> | Show a shorter or a longer time range |
| <kbd>⌘F</kbd> | Filter the processes by name, user, or PID |
| <kbd>⌘T</kbd> | Show child processes below their parent |
| <kbd>↑</kbd> <kbd>↓</kbd> | Select a process |
| <kbd>⌥→</kbd> <kbd>⌥←</kbd> | Show or hide the children of the process |
| <kbd>⌘⌫</kbd> | Quit the process |
| <kbd>⌥⌘⌫</kbd> | Force the process to quit |
| <kbd>⇧⌘A</kbd> | Show the alerts |
| <kbd>Esc</kbd> | Clear the filter, then the selection, then the pause |

## Limits

- **Processes of other users:** macOS hides their CPU, memory, and disk use. Eagle Eye shows a dash instead, because it runs without administrator rights.
- **Network use of a process:** macOS offers no public interface for this value. The network view shows only totals.
- **Power and temperature:** Eagle Eye reads these values from undocumented macOS interfaces. A macOS update can remove them. Eagle Eye then hides the affected values.

## Performance

A system monitor must not load the system that it measures.
Eagle Eye reads kernel counters directly and never starts a helper command.
It draws a frame only for a new sample or an input, and it stops drawing while the window is hidden.

These results come from a MacBook Pro with an M2 Pro chip and about 750 processes:

| Measurement | Result |
| --- | --- |
| CPU use with a hidden window, at one sample per second | 0.6% to 1.6% of one core |
| CPU time to prepare one frame | 1.8 ms to 2.9 ms (median) |
| Memory footprint after one minute | 29 MB |

To measure the frames on your Mac, run this command:

```sh
cargo run --release --example frame_cost --features fixtures
```

## Build from source

You need [rustup](https://rustup.rs) and the Xcode Command Line Tools.
`rust-toolchain.toml` selects the Rust version.

| Task | Command |
| --- | --- |
| Run the app | `cargo run --release` |
| Build `target/bundle/Eagle Eye.app` | `script/bundle` |
| Run the tests | `cargo test --workspace` |
| Run the linter | `cargo clippy --workspace --all-targets --all-features` |
| Render the images in this document | `cargo run --release --example screenshots --features fixtures -- docs/images` |

If the build fails with `xcrun: error: invalid active developer path`, run `xcode-select --install`.

### Source code

| Path | Content |
| --- | --- |
| `crates/eagle_eye` | The app: state, history, alerts, and views |
| `crates/eagle_eye_metrics` | The library that samples the system. It does not depend on GPUI. |
| `script/bundle` | Creates and signs the app bundle |
| `.github/workflows/ci.yml` | Checks each pull request and each commit on `main` |
| `.github/workflows/nightly.yml` | Publishes the nightly build |

The nightly workflow runs once a day and skips days without a new commit.
To publish a build immediately, run `gh workflow run nightly.yml`.
GitHub disables the schedule after 60 days without activity in the repository.
To enable it again, run `gh workflow enable nightly.yml`.

## Prior art

Four terminal monitors influenced Eagle Eye:

| Project | Idea |
| --- | --- |
| [btop](https://github.com/aristocratos/btop) | A process tree, and one key for each resource |
| [bottom](https://github.com/ClementTsang/bottom) | Charts with an adjustable time range |
| [Glances](https://github.com/nicolargo/glances) | Status colors and a log of alerts |
| [zenith](https://github.com/bvaisvil/zenith) | A history that you can scroll |

## License

Eagle Eye uses the [MIT license](LICENSE).
The app bundle contains the licenses of all dependencies in `Contents/Resources/ThirdPartyLicenses.txt`.
