<div align="center">

<img src="docs/images/icon.png" alt="" width="112">

# Eagle Eye

**All resources and processes of your Mac on one screen**

[![CI](https://github.com/seijikohara/eagle-eye/actions/workflows/ci.yml/badge.svg?branch=develop)](https://github.com/seijikohara/eagle-eye/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/seijikohara/eagle-eye?label=release)](https://github.com/seijikohara/eagle-eye/releases/latest)
[![License](https://img.shields.io/github/license/seijikohara/eagle-eye)](LICENSE)

[Install](#install) | [User guide](docs/guide.md) | [Contribute](CONTRIBUTING.md)

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/dashboard-dark.png">
  <img src="docs/images/dashboard-light.png" alt="The window with a chart for each resource and the list of processes">
</picture>

Eagle Eye is a system monitor for Macs with Apple silicon.
It is a native app, written in Rust. [GPUI](https://gpui.rs) draws the window on the GPU.

- **One screen:** The CPU, GPU, memory, network, disk, and energy use are visible at the same time as the processes. A larger window shows more of them.
- **One hour of history:** Click a chart to see the whole window as it was at that moment. You can also save the history as a CSV file.
- **Details of each process:** The list shows the CPU, memory, GPU, network, disk, and power of each process, with small charts.
- **Alerts:** The title bar shows a warning when the Mac is busy, hot, or low on memory, disk space, or battery. You select the alerts and their limits.
- **System information:** A separate window describes the Mac, its processor, its displays, its storage, and macOS.
- **Low overhead:** With the default settings, the app needs about 2% of one CPU core.

## Install

| Requirement | Value |
| --- | --- |
| Mac | Apple silicon. Eagle Eye does not support an Intel processor. |
| macOS | 13 or later. Development and tests use macOS 26, and earlier versions are untested. |

### Install with Homebrew

1. Run the command:

   ```sh
   brew install --cask seijikohara/tap/eagle-eye
   ```

2. [Approve the app](#approve-the-app).

| Task | Command |
| --- | --- |
| Update the app | `brew upgrade --cask eagle-eye` |
| Remove the app | `brew uninstall --cask eagle-eye` |
| Remove the app and your settings | `brew uninstall --zap --cask eagle-eye` |
| Install the nightly build | `brew install --cask seijikohara/tap/eagle-eye@nightly` |
| Update the nightly build | `brew upgrade --cask eagle-eye@nightly` |

- **Release:** The cask contains a new release within one day.
- **Nightly build:** The build contains the latest commit of the `develop` branch. `brew upgrade` skips the build unless you name the cask, because the build has no version.
- **One cask:** You can install only one of the two casks at the same time.

### Install without Homebrew

1. Download a build:

   | Build | Content | Download |
   | --- | --- | --- |
   | Release | The latest release, from the `main` branch | [`EagleEye-arm64.zip`](https://github.com/seijikohara/eagle-eye/releases/latest/download/EagleEye-arm64.zip) |
   | Nightly | The latest commit of the `develop` branch | [`EagleEye-nightly-arm64.zip`](https://github.com/seijikohara/eagle-eye/releases/download/nightly/EagleEye-nightly-arm64.zip) |

2. Open the archive.
3. Move **Eagle Eye** to the **Applications** folder.
4. [Approve the app](#approve-the-app).

> [!NOTE]
> Eagle Eye does not update itself. To update the app, repeat the steps.

### Approve the app

macOS blocks the first start of Eagle Eye, because Apple has not notarized the app.

- **Reason:** The notarization needs a paid Apple Developer account, which the project does not have.
- **Repetition:** macOS asks again after each update, because macOS cannot recognize two builds as the same app.

> [!IMPORTANT]
> Approve the app only if you trust the repository.

1. Open **Eagle Eye**. macOS shows a warning.
2. In the warning, select **Done**, not **Move to Trash**.
3. Open **System Settings** > **Privacy & Security**.
4. Under **Security**, select **Open Anyway** next to the message about Eagle Eye. The button disappears about one hour after step 1.
5. Enter your login password.

Apple describes the steps in [Safely open apps on your Mac](https://support.apple.com/en-us/102445).

### Verify the download

GitHub signs a record of the origin of each build.
Before you open the archive, run the command to make sure that the repository produced your download:

```sh
gh attestation verify EagleEye-arm64.zip --repo seijikohara/eagle-eye
```

- **Nightly build:** Use the name of the nightly archive, `EagleEye-nightly-arm64.zip`.
- **Error:** If the command reports an error, delete the archive, and download the archive again.

## First steps

| Goal | Action |
| --- | --- |
| Compare all resources at one moment | Point to a chart |
| Go back in time | Click a chart. To return to live data, press <kbd>⌘L</kbd>. |
| Save the history as a CSV file | Select **File** > **Export the history…** |
| Find a process | Press <kbd>⌘F</kbd>, and enter a name, a user, or a PID |
| Find the process that uses a resource most | Click the name of the panel |
| See which process started another one | Press <kbd>⌘T</kbd> |
| Change the update interval, the charts, or the alerts | Press <kbd>⌘,</kbd> |
| See the configuration of the Mac and the version of macOS | Press <kbd>⌘I</kbd> |

The [user guide](docs/guide.md) explains the panels, the alerts, the settings, and all keyboard shortcuts.

![All charts mark the moment below the pointer](docs/images/crosshair-dark.png)

## Limits

- **Processes of other users:** macOS hides their CPU, memory, network, and disk use. Eagle Eye shows a dash instead, because it runs without administrator rights.
- **Network use of a process:** The network column does not contain traffic inside the Mac. The total in the network panel also contains the traffic of the system and of other users, so it can be higher than the sum of the column.
- **Neural Engine:** macOS reports the power of the Neural Engine, but not its load. Eagle Eye shows the power in the energy panel. It shows no percentage, because every percentage would be a guess.
- **Undocumented interfaces:** macOS has no public interface for the network use of a process, the power, and the temperature. Eagle Eye reads these values from undocumented interfaces. A macOS update can remove them. Eagle Eye then hides the affected values.

## Performance

A system monitor must not load the system that it measures.
Eagle Eye reads kernel counters directly. It starts no helper commands for its measurements.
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
To prepare a frame for a new sample takes 1.6 ms of CPU time (median, about 450 processes).
A window of 3840 x 2130 points needs 3.2 ms.

The results for a visible window come from version 2026.12.25-1.
Newer versions need less time for a frame in this window.

## Prior art

Four terminal monitors influenced Eagle Eye:

| Project | Idea |
| --- | --- |
| [btop](https://github.com/aristocratos/btop) | All resources and the processes on one screen, and a process tree |
| [bottom](https://github.com/ClementTsang/bottom) | Charts with an adjustable time range |
| [Glances](https://github.com/nicolargo/glances) | Status colors and a log of alerts |
| [zenith](https://github.com/bvaisvil/zenith) | A history that you can scroll, also for the processes |

## License

- **Eagle Eye:** [MIT license](LICENSE)
- **Dependencies:** The app contains the licenses in `Contents/Resources/ThirdPartyLicenses.txt`.
