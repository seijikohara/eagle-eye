# Use Eagle Eye

The guide is for people who installed Eagle Eye.
For the installation, read the [README](../README.md#install).

- [Read the window](#read-the-window)
- [See the configuration of the Mac](#see-the-configuration-of-the-mac)
- [Adjust the window](#adjust-the-window)
- [Keyboard shortcuts](#keyboard-shortcuts)

## Read the window

Each resource has a panel with its current value, its history, and its most important readings.

| Panel | Chart | Additional readings |
| --- | --- | --- |
| CPU | User and system load, load of each core | Load average, uptime |
| GPU | Load | Renderer and tiler load, GPU memory, power |
| Energy | Power of the CPU, GPU, and Neural Engine | Power of the whole Mac, chip temperature, battery |
| Memory | App, wired, and compressed memory | Memory pressure, cached files, swap |
| Network | Received data above the line, sent data below it | The busiest interfaces, totals since startup |
| Disk | Read data above the line, written data below it | Free space of each volume, operations, totals since startup |

The size of a panel determines the visible parts:

- **Large panel:** The panel lists up to ten processes that use the resource most.
- **Small panel:** The panel names only the busiest process, or no process if the name does not fit.
- **Low panel:** The panel hides its legend or the load of each core, so that the chart stays readable.

The values have the following scales:

- **Network and disk charts:** Each direction has a separate scale. A low rate stays visible next to a high rate.
- **CPU use of a process:** The value relates to one core, so the value can be higher than 100%.
- **CPU use in the panel:** The value relates to all cores.

### Compare all resources at one moment

Point to a chart.

- **All charts:** Every chart marks the same moment and shows its value.
- **Chart below the pointer:** The chart also shows the parts of the value and the busiest process.

![All charts mark the moment below the pointer](images/crosshair-dark.png)

### Go back in time

Eagle Eye records the last hour.

1. Click a chart. The whole window shows the selected moment, including the processes.
2. To return to live data, press <kbd>⌘L</kbd>.

- **Recording:** The recording continues while the window shows the past.
- **Processes:** Past samples contain only the busiest processes, because a full list for each sample would need more memory.
- **Gaps:** A small chart in the process list has a gap where a process was not among the busiest.

![The window at an earlier moment](images/history-light.png)

### Export the history

The export saves the recorded samples of the last hour in a CSV file.
Each sample has one line, and the oldest sample is first.

| Content of the file | Command |
| --- | --- |
| Measured values of all panels | **File** > **Export the history…** |
| Values of the selected process | **File** > **Export the process history…** |

- **Time:** The first column contains the local time in the ISO 8601 format, with the offset from UTC.
- **Units:** The name of each column contains the unit, such as `power_cpu_watts`.
- **Missing values:** Most fields are empty if macOS did not report the value. Some fields contain 0, as the [table of the missing values](#missing-values-in-the-file) shows.
- **Existing file:** The export replaces an existing file only after the export saved all samples. After a failure, the existing file stays unchanged.
- **Processes:** The fields of a process are empty if the process was not among the busiest at the time of the sample.

> [!WARNING]
> The columns for the free space contain the mount points of your volumes. Check the names before you share the file.

#### Missing values in the file

The table shows the content of a field if macOS did not report the value.
The mark `*` stands for the rest of a column name.

| File | Columns | Content |
| --- | --- | --- |
| All panels | `cpu_*`, `load_average_*` | 0 |
| All panels | `memory_*` except `memory_pressure`, `swap_*` | 0 |
| All panels | `network_*` | 0 |
| All panels | `disk_*_per_second` | 0 |
| All panels | `disk_*_since_startup_bytes` | The last reported value, or 0 before the first one |
| All panels | `gpu_percent`, `memory_pressure` | Empty |
| All panels | `gpu_renderer_percent`, `gpu_tiler_percent`, `gpu_memory_*` | Empty if `gpu_percent` is empty, otherwise 0 |
| All panels | `interface_*`, `volume_*` | Empty |
| All panels | `power_cpu_watts`, `power_gpu_watts`, `power_neural_engine_watts` | Empty, or 0 if macOS reported the energy counters without the component |
| All panels | `power_chip_watts` | Empty, or the sum of the reported components |
| All panels | `power_whole_mac_watts`, `chip_temperature_celsius`, `thermal_pressure` | Empty |
| All panels | `battery_is_charging`, `battery_is_plugged_in` | Empty if `battery_charge_percent` is empty, otherwise `false` |
| All panels | Other `battery_*` | Empty |
| Selected process | `gpu_percent` | 0 |
| Selected process | `neural_engine_memory_bytes` | Empty, or 0 before macOS 15 |
| Selected process | All other columns | Empty |

### Find a process

| Goal | Action |
| --- | --- |
| Sort the processes | Click a column or the name of a panel. |
| Filter the processes by name, user, or PID | Press <kbd>⌘F</kbd>. |
| Clear the filter | Click the button in the text field, or press <kbd>Esc</kbd>. |
| Select a process of the filtered list | Press <kbd>↑</kbd> or <kbd>↓</kbd> in the text field. |
| See which process started another one | Press <kbd>⌘T</kbd>. |
| See the details of a process | Click the process. |
| Close the details | Click the process again, or press <kbd>Esc</kbd>. |

A process has the icon of its app. Processes without an app share one symbol.

![The process tree and the details of the selected process](images/process-dark.png)

#### Small charts in the list

The small charts show the use of each process during the latest 60 samples.

- **Time:** With the default update interval, a chart covers one minute.
- **Scale:** Each chart has its own scale. To find the busiest process, compare the numbers.
- **Memory:** The memory charts share one scale, because the memory use of a process changes slowly.
- **Low use:** A process has no chart if the highest bar would be lower than 1.5 points.

#### Details of a process

- **Charts:** The details contain a larger chart for each resource. A chart has a gap where Eagle Eye has no reading for the process.
- **Facts:** The details name the parent, the user, and the start time of the process.
- **Command:** The details show the command line, or the path of the process if macOS does not report the command line.
- **Environment variables:** The command ends before the first argument of the form `NAME=value`, because Eagle Eye never shows environment variables.
- **Buttons:** **Quit…** and **Force quit…** end the process after a confirmation.

### Check the use of the Neural Engine

The Neural Engine runs machine learning models.

- **Power:** The energy panel shows the power of the Neural Engine. A value above zero means that an app uses the Neural Engine.
- **Load:** Eagle Eye shows no percentage, because macOS does not report the load of the Neural Engine.
- **Memory:** The details of a process show the **Neural Engine memory** if the process has any. A process can keep the memory while the Neural Engine is idle.

### Check the alerts

The bell in the title bar becomes a colored warning sign while an alert is active.

| Alert | Condition |
| --- | --- |
| CPU load, GPU load | The CPU or the GPU stays busy for the selected time. |
| Memory pressure | The memory pressure rises. |
| Volume space | A volume is almost full. Read-only volumes raise no alert. |
| Heat | The Mac slows down because of heat. |
| Battery charge | The battery is low, and no power adapter is connected. |

1. Click the button in the title bar to see the last alerts.
2. Click an alert to see the window at the start of the condition.

To turn off an alert or to change its limit, open the [settings of the alerts](#change-the-alerts).

## See the configuration of the Mac

To open the system information, press <kbd>⌘I</kbd> or select **Eagle Eye** > **System Information**.

| Section | Content |
| --- | --- |
| Mac | Model, chip, memory, Neural Engine |
| Processor | Cores and caches of each core type |
| Graphics | GPU cores, Metal version, GPU family |
| Displays | Resolution, refresh rate, and size of each display |
| macOS | Version and build, kernel, architecture, page size, start time, uptime, Rosetta, low power mode, language, region, time zone |
| Storage | Drives, and the volumes with their file systems |
| Battery | Capacity, health, charge cycles |
| Network | Network interfaces and their state |

- **Missing rows:** A row is missing if macOS does not report the value.
- **Update:** The window reads the values when it opens, and again when it becomes the active window.
- **Scrolling:** The keys <kbd>↑</kbd>, <kbd>↓</kbd>, and <kbd>Space</kbd> scroll the window.
- **Copy:** To copy all values as text, press <kbd>⌘C</kbd> or click **Copy**.
- **Bug reports:** You can add the text to a bug report. The text contains no serial number, no network address, and no user name.

> [!WARNING]
> The text contains the names of your volumes. Remove the names if they are private.

![The system information](images/information-dark.png)

## Adjust the window

- **Saved state:** Eagle Eye keeps your settings, the size of each panel, and the size and position of the window.
- **One instance:** Only one instance of the app runs at a time. A second start shows the window of the first instance.
- **End:** The app quits when you close the main window.

### Change the general settings

1. Press <kbd>⌘,</kbd>, or click the last button in the title bar.
2. Select the section **General**.
3. Change a setting:

   | Setting | Values | Effect |
   | --- | --- | --- |
   | Update interval | 0.5 s, **1 s**, 2 s, 5 s | The time between two samples |
   | Chart motion | **Off**, 30 fps, 60 fps | The charts move with each sample, or continuously with up to the selected frame rate |
   | Chart lines | **Straight**, Curved | The shape of the line between two samples |
   | Start at login | **Off**, On | macOS starts Eagle Eye when you log in |

- **Defaults:** Bold values are the defaults. At one sample per second, the default values need the least energy.
- **Cost:** The section [Performance](../README.md#performance) of the README shows the cost of the other values.

### Start Eagle Eye at login

While **Start at login** is on, the System Settings list Eagle Eye in the login items.
If you remove Eagle Eye from the login items, the setting changes to **Off**.

> [!IMPORTANT]
> macOS asks for a new [approval](../README.md#approve-the-app) after each update. Start the app once after an update and approve the app, so that Eagle Eye can start at the next login.

### Change the alerts

The section **Alerts** of the settings contains a switch for each alert. All alerts are on by default.

Four alerts also have a limit. Bold values are the defaults.

| Setting | Values | Effect |
| --- | --- | --- |
| CPU threshold | 70%, **85%**, 95% | The CPU is busy at or above the load |
| GPU threshold | 70%, 85%, **95%** | The GPU is busy at or above the load |
| Busy time | 5 s, **15 s**, 30 s, 1 min | The CPU or the GPU raises an alert after the time |
| Available space | 5%, **10%**, 20% | A volume raises an alert at or below the free share |
| Remaining charge | 15%, **20%**, 30% | The battery raises an alert at or below the charge, without a power adapter |

- **Start:** A change applies to the next sample.
- **Active alerts:** An active alert ends if you turn it off, or if the value is within the changed limit.
- **Past alerts:** The list keeps the alerts that ended.
- **Critical alerts:** The limits of a critical alert are fixed: a CPU load of 97%, 3% of free space, and a charge of 10%.

### Change the size of the panels

Drag a border to change the size of the panels next to it.

### Restore the defaults

| Reset | Command |
| --- | --- |
| One border | Double-click the border |
| All borders | **Window** > **Reset Panel Sizes** |
| The window | **Window** > **Reset Window Size and Position** |
| The settings in **General**, and all borders | **Restore defaults** in the section **General** |
| The settings in **Alerts** | **Restore defaults** in the section **Alerts** |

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
| <kbd>⌘I</kbd> | Show the system information |
| <kbd>⌘,</kbd> | Show the settings |
| <kbd>Esc</kbd> | Close the alerts or the settings, then clear the filter, the selection, and the pause |
| <kbd>⌘Z</kbd> <kbd>⇧⌘Z</kbd> | Undo or repeat a change of the filter |

### Use the controls without a pointer

1. Press <kbd>Tab</kbd> to go to the next control, or <kbd>⇧Tab</kbd> to go to the previous one.
2. Use the control:

   | Control | Keys |
   | --- | --- |
   | Button, switch | <kbd>Space</kbd> or <kbd>Return</kbd> |
   | Time range, sections of the settings | <kbd>←</kbd> or <kbd>→</kbd>, then <kbd>Space</kbd> |
   | Values of a setting | <kbd>←</kbd> or <kbd>→</kbd> |

The arrow keys change the options only while the options have the keyboard focus.
A click on an option does not move the keyboard focus, so the arrow keys then still show the previous or the next sample.
