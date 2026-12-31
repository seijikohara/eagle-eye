<div align="center">

<img src="docs/images/icon.png" alt="Icon of Eagle Eye" width="112">

# Eagle Eye

**All resources and processes of your Mac on one screen**

[![CI](https://github.com/seijikohara/eagle-eye/actions/workflows/ci.yml/badge.svg?branch=develop)](https://github.com/seijikohara/eagle-eye/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/seijikohara/eagle-eye?label=release)](https://github.com/seijikohara/eagle-eye/releases/latest)
[![License](https://img.shields.io/github/license/seijikohara/eagle-eye)](LICENSE)

[Install](#install) | [First steps](#first-steps) | [Performance](#performance) | [Limits](#limits) | [User guide](docs/guide.md) | [Contribute](CONTRIBUTING.md)

</div>

Eagle Eye is a system monitor for Macs with Apple silicon.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/dashboard-dark.png">
  <img src="docs/images/dashboard-light.png" alt="The window with a chart for each resource and the list of processes">
</picture>

- **One screen:** The CPU, GPU, memory, network, disk, and energy use are visible at the same time as the processes. A larger window shows more processes.
- **One hour of history:** Click a chart to see the whole window at an earlier moment. You can also save the history as a CSV file.
- **Details of each process:** The list shows the CPU, memory, GPU, network, disk, and power of each process, with small charts.
- **Alerts:** The title bar shows a warning when the Mac is busy, hot, or low on memory, disk space, or battery. You select the alerts and their limits.
- **System information:** A separate window describes the Mac, its processor, its displays, its storage, and macOS.
- **Own CPU use:** With the default settings, the app needs about 2% of one CPU core.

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
| Compare all resources at one moment | Point to a chart. |
| Go back in time | Click a chart. To return to live data, press <kbd>⌘L</kbd>. |
| Save the history as a CSV file | Select **File** > **Export the history…**. |
| Find a process | Press <kbd>⌘F</kbd>, and enter a name, a user, or a PID. |
| Find the process that uses a resource most | Click the name of the panel. |
| See which process started another one | Press <kbd>⌘T</kbd>. |
| Change the update interval, the charts, or the alerts | Press <kbd>⌘,</kbd>. |
| See the configuration of the Mac and the version of macOS | Press <kbd>⌘I</kbd>. |

The [user guide](docs/guide.md) explains the panels, the alerts, the settings, and the keyboard shortcuts.

![All charts mark the moment below the pointer](docs/images/crosshair-dark.png)

## Performance

Eagle Eye limits its own load on the Mac:

- **Measurements:** Eagle Eye reads the counters of macOS directly, and starts no helper commands for the measurements.
- **Drawing:** Eagle Eye draws a frame only for a new sample, an input, or a chart that moves.
- **Hidden window:** Eagle Eye draws nothing while the window is hidden.

| Settings | CPU use of one core |
| --- | --- |
| Defaults, hidden window | 1.1% to 1.6% |
| Defaults, visible window | 1.9% to 2.3% |
| Update interval of 5 s | 0.5% |
| Update interval of 0.5 s | 4.3% |
| Chart motion of 30 fps or 60 fps | 6.0% to 6.9% |
| Chart motion of 60 fps with curved lines | 7.6% |

- **Frame rates:** The two frame rates cost the same in the measured window, because a chart moves only when the change is visible.
- **More frames:** A larger window or a shorter time range needs more frames.

| Memory | Value |
| --- | --- |
| Footprint after two minutes | 50 MB to 70 MB |
| One hour of history | About 20 MB more |
| Footprint with a window of 2560 x 1570 points | About 95 MB |

| Window | CPU time to prepare a frame for a new sample |
| --- | --- |
| 1440 x 900 points | 1.9 ms |
| 3840 x 2130 points | 4.0 ms |

<details>
<summary>Conditions of the measurements</summary>

- **Mac:** MacBook Pro with an M2 Pro chip and about 730 processes
- **Window:** 1440 x 900 points on a display without Retina resolution, unless a table names another size
- **Visible window:** The results come from version 2026.12.25-1.
- **Time for a frame:** The values are medians with about 450 processes in the list, from December 31, 2026. Other programs used all cores of the CPU during the measurement.

</details>

## Limits

- **Processes of other users:** Eagle Eye shows a dash instead of the CPU, memory, network, disk, and power use. Only administrators can read the values, and Eagle Eye runs without administrator rights.
- **Network use of a process:** The network column does not contain traffic inside the Mac.
- **Sum of the network column:** The total in the network panel can be higher, because the total also contains the traffic of the system and of other users.
- **Neural Engine:** Eagle Eye shows the power of the Neural Engine, but no percentage, because macOS does not report the load.
- **Undocumented interfaces:** Eagle Eye reads the network use of a process, the power, and the temperature from undocumented interfaces, because public interfaces do not exist. A macOS update can remove an interface, and Eagle Eye then shows no value.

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
