<img src="docs/images/icon.png" alt="" width="96">

# Eagle Eye

Eagle Eye is a system monitor for macOS.
It shows the CPU, GPU, memory, network, disk, energy use, and all processes of a Mac on one screen.
[GPUI](https://gpui.rs) draws the window on the GPU.

This document is for Mac users who want to install the app, and for Rust developers who want to change it.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/dashboard-dark.png">
  <img src="docs/images/dashboard-light.png" alt="The window with a chart for each resource and the list of processes">
</picture>

## Install

You need a Mac with Apple silicon and macOS 13 or later.
Eagle Eye does not support Macs with an Intel processor.
Development and tests use macOS 26. Earlier versions are untested.

Only nightly builds exist.
Each one contains the latest commit of the `main` branch.

### Install with Homebrew

1. Run this command:

   ```sh
   brew install --cask seijikohara/tap/eagle-eye@nightly
   ```

2. [Approve the app](#approve-the-app).

A nightly build has no version number, so `brew upgrade` skips it.
To install the latest build, name the cask:

```sh
brew upgrade --cask eagle-eye@nightly
```

To remove the app, run `brew uninstall --cask eagle-eye@nightly`.
With the option `--zap`, Homebrew also removes your settings.

### Install without Homebrew

1. Download [`EagleEye-nightly-arm64.zip`](https://github.com/seijikohara/eagle-eye/releases/download/nightly/EagleEye-nightly-arm64.zip).
2. Open the archive, and move **Eagle Eye** to the **Applications** folder.
3. [Approve the app](#approve-the-app).

GitHub signs a record of the origin of each build.
To make sure that this repository produced your download, run this command before you open the archive:

```sh
gh attestation verify EagleEye-nightly-arm64.zip --repo seijikohara/eagle-eye
```

If the command reports an error, delete the archive and download it again.

### Approve the app

Apple has not notarized Eagle Eye, so macOS blocks the first start.
Notarization needs a paid Apple Developer account, which this project does not have.
Approve the app only if you trust this repository:

1. Open **Eagle Eye**, and close the warning.
2. Open **System Settings**, and select **Privacy & Security**.
3. Scroll down to **Security**, and select **Open Anyway** next to the message about Eagle Eye. The button disappears about one hour after step 1.
4. Enter your login password.

macOS asks again after each update, because it cannot recognize two builds as the same app.
[Apple describes these steps](https://support.apple.com/en-us/102445) in more detail.

## Read the window

Each resource has a panel with its current value, its history, and its most important readings.

| Panel | Chart | Additional readings |
| --- | --- | --- |
| CPU | User and system load, load of each core | Load average, uptime |
| GPU | Load | Renderer and tiler load, GPU memory, power |
| Energy | Power of the CPU, GPU, and Neural Engine | Power of the whole Mac, chip temperature, battery |
| Memory | App, wired, and compressed memory | Memory pressure, cached files, swap |
| Network | Received and sent data | The busiest interfaces, totals since startup |
| Disk | Read and written data | Free space of each volume, operations |

The last line names the process that uses the resource most.
A small panel shows fewer readings.

### Compare all resources at one moment

Point to a chart.
Every chart then marks the same moment and shows its value.
The chart below the pointer also shows the parts of the value and the busiest process.

![All charts mark the moment below the pointer](docs/images/crosshair-dark.png)

### Go back in time

Eagle Eye records the last hour.
Click a chart to see the whole window as it was at that moment, including the processes.
Recording continues while the window shows the past.
To return to live data, press <kbd>⌘L</kbd>.

Past samples contain only the busiest processes, because a full list for each sample would need more memory.
A small chart in the process list has a gap where a process was not among the busiest.

![The window at an earlier moment](docs/images/history-light.png)

### Find a process

- To sort the processes, click a column or the name of a panel.
- To filter them by name, user, or PID, press <kbd>⌘F</kbd>.
- To see which process started another one, press <kbd>⌘T</kbd>.
- To see the details of a process, click it. To close the details, click the process again or press <kbd>Esc</kbd>.

The small charts show how the use of each process changed during the latest 60 samples.
With the default update interval, a chart covers one minute.
Each chart has its own scale, so compare the numbers to find the busiest process.
The memory charts share one scale, because the memory use of a process changes slowly.

The details contain the path and the parent of the process, and buttons that quit it.
A process has the icon of its app. Processes without an app share one symbol.

![The process tree and the details of the selected process](docs/images/process-dark.png)

### Alerts

The bell in the title bar becomes a colored warning sign while one of these conditions exists:

- The CPU or the GPU stays busy for 15 seconds.
- The memory pressure rises.
- A volume is almost full.
- The Mac slows down because of heat.
- The battery is low.

Click the button to see the last alerts.
Click an alert to see the window as it was when the condition began.

## Adjust the window

Eagle Eye keeps your settings, the size of each panel, and the size and position of the window.
Only one instance of the app runs at a time. A second start shows the window of the first one.

To open the settings, press <kbd>⌘,</kbd> or click the last button in the title bar:

| Setting | Values | Effect |
| --- | --- | --- |
| Update interval | 0.5 s, **1 s**, 2 s, 5 s | The time between two samples |
| Chart motion | **Off**, 30 fps, 60 fps | The charts move with each sample, or continuously with up to this frame rate |
| Chart lines | **Straight**, Curved | The shape of the line between two samples |

Bold values are the defaults. They need the least energy at one sample per second.
[Performance](#performance) shows the cost of the other values.

Drag a border to change the size of the panels next to it.

| Reset | Command |
| --- | --- |
| One border | Double-click the border |
| All borders | **Window** > **Reset Panel Sizes** |
| The window | **Window** > **Reset Window Size and Position** |
| All settings and borders | **Restore defaults** in the settings |

## Keyboard shortcuts

| Keys | Action |
| --- | --- |
| <kbd>⌘1</kbd> to <kbd>⌘6</kbd> | Sort the processes by CPU, memory, GPU, network, disk, or power |
| <kbd>Space</kbd> | Pause, or return to live data |
| <kbd>←</kbd> <kbd>→</kbd> | Show the previous or the next sample |
| <kbd>⌘L</kbd> | Return to live data |
| <kbd>⌘+</kbd> <kbd>⌘−</kbd> | Show a shorter or a longer time range |
| <kbd>⌘F</kbd> | Filter the processes |
| <kbd>⌘T</kbd> | Show child processes below their parent |
| <kbd>↑</kbd> <kbd>↓</kbd> | Select a process |
| <kbd>⌥→</kbd> <kbd>⌥←</kbd> | Show or hide the children of the process |
| <kbd>⌘⌫</kbd> | Quit the process |
| <kbd>⌥⌘⌫</kbd> | Force the process to quit |
| <kbd>⇧⌘A</kbd> | Show the alerts |
| <kbd>⌘,</kbd> | Show the settings |
| <kbd>Esc</kbd> | Close the alerts or the settings, then clear the filter, the selection, and the pause |

## Limits

- **Processes of other users:** macOS hides their CPU, memory, network, and disk use. Eagle Eye shows a dash instead, because it runs without administrator rights.
- **Network use of a process:** The network column does not contain traffic inside the Mac. The total in the network panel also contains the traffic of the system and of other users, so it can be higher than the sum of the column.
- **Undocumented interfaces:** macOS has no public interface for the network use of a process, the power, and the temperature. Eagle Eye reads these values from undocumented interfaces. A macOS update can remove them. Eagle Eye then hides the affected values.

## Performance

A system monitor must not load the system that it measures.
Eagle Eye reads kernel counters directly and never starts a helper command.
It draws a frame only for a new sample, an input, or a chart that moves. It draws nothing while the window is hidden.

These results come from a MacBook Pro with an M2 Pro chip and about 730 processes.
The window had 1440 x 900 points on a display without Retina resolution.

| Settings | CPU use of one core |
| --- | --- |
| Defaults, hidden window | 1.1% to 1.6% |
| Defaults, visible window | 1.9% to 2.3% |
| Update interval of 5 s | 0.5% |
| Update interval of 0.5 s | 4.3% |
| Chart motion of 30 fps or 60 fps | 6.0% to 6.9% |
| Chart motion of 60 fps with curved lines | 7.6% |

The two frame rates cost the same in this window, because a chart moves only when the change is visible.
A larger window or a shorter time range needs more frames.

The memory footprint is 50 MB to 70 MB after two minutes. One hour of history adds about 20 MB.
A larger window needs more memory. A window of 2560 x 1570 points needs about 95 MB.
To prepare a frame for a new sample takes 1.7 ms to 1.9 ms of CPU time (median).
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

A build on your own Mac needs no approval.
If the build fails with `xcrun: error: invalid active developer path`, run `xcode-select --install`.

### Source code

| Path | Content |
| --- | --- |
| `crates/eagle_eye` | The app: state, history, alerts, settings, and views |
| `crates/eagle_eye_metrics` | The library that samples the system. It does not depend on GPUI. |
| `script/bundle` | Creates and signs the app bundle |
| `.github/workflows/ci.yml` | Checks each pull request and each commit on `main` |
| `.github/workflows/nightly.yml` | Publishes the nightly build |

The Homebrew cask is in the repository [`seijikohara/homebrew-tap`](https://github.com/seijikohara/homebrew-tap).

The nightly workflow runs once a day and skips days without a new commit.
To publish a build immediately, run `gh workflow run nightly.yml`.
GitHub disables the schedule after 60 days without activity in the repository.
To enable it again, run `gh workflow enable nightly.yml`.

## Prior art

Four terminal monitors influenced Eagle Eye:

| Project | Idea |
| --- | --- |
| [btop](https://github.com/aristocratos/btop) | All resources and the processes on one screen, and a process tree |
| [bottom](https://github.com/ClementTsang/bottom) | Charts with an adjustable time range |
| [Glances](https://github.com/nicolargo/glances) | Status colors and a log of alerts |
| [zenith](https://github.com/bvaisvil/zenith) | A history that you can scroll, also for the processes |

## License

Eagle Eye uses the [MIT license](LICENSE).
The app bundle contains the licenses of all dependencies in `Contents/Resources/ThirdPartyLicenses.txt`.
