//! Commands, key bindings, and menus.

use gpui::{
    Action, App, ClickEvent, KeyBinding, Menu, MenuItem, OsAction, SystemMenuType, Window, actions,
};

use crate::{monitor::Monitor, process_list::Column, ui::text_input};

/// The key context of the window.
pub const WINDOW_CONTEXT: &str = "EagleEye";

/// The website of the project.
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

actions!(
    eagle_eye,
    [
        /// Shows the version of the app.
        About,
        /// Closes the app.
        Quit,
        /// Hides all windows of the app.
        Hide,
        /// Hides the windows of all other apps.
        HideOthers,
        /// Shows the windows of all apps.
        ShowAll,
        /// Closes the window.
        CloseWindow,
        /// Moves the window to the Dock.
        Minimize,
        /// Resizes the window to fit the screen.
        Zoom,
        /// Moves the window to the center of its display with the default size.
        ResetWindow,
        /// Opens the website of the project.
        OpenWebsite,
        /// Sorts the processes by CPU use.
        SortByCpu,
        /// Sorts the processes by memory use.
        SortByMemory,
        /// Sorts the processes by GPU use.
        SortByGpu,
        /// Sorts the processes by network traffic.
        SortByNetwork,
        /// Sorts the processes by disk use.
        SortByDisk,
        /// Sorts the processes by power use.
        SortByPower,
        /// Pauses the window, or returns to live data.
        TogglePause,
        /// Returns to live data.
        ReturnToLive,
        /// Shows the previous sample.
        StepBack,
        /// Shows the next sample.
        StepForward,
        /// Shows a longer time range.
        LongerRange,
        /// Shows a shorter time range.
        ShorterRange,
        /// Shows or hides the settings.
        ToggleSettings,
        /// Returns all borders between the panels to their default positions.
        ResetPanels,
        /// Returns all settings and borders to their default values.
        RestoreDefaults,
        /// Shows or hides the list of alerts.
        ToggleAlerts,
        /// Moves the keyboard focus to the process filter.
        FindProcess,
        /// Shows processes below their parent, or as a list.
        ToggleTree,
        /// Selects the next process.
        SelectNext,
        /// Selects the previous process.
        SelectPrevious,
        /// Shows the children of the selected process.
        ExpandProcess,
        /// Hides the children of the selected process.
        CollapseProcess,
        /// Asks the selected process to quit.
        QuitProcess,
        /// Stops the selected process immediately.
        ForceQuitProcess,
        /// Closes a list, then clears the filter, the selection, and the pause.
        Cancel,
        /// Moves the keyboard focus to the next control.
        FocusNextControl,
        /// Moves the keyboard focus to the previous control.
        FocusPreviousControl,
    ]
);

/// Registers the commands that work without a window.
pub fn init(cx: &mut App) {
    text_input::init(cx);

    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &OpenWebsite, cx| cx.open_url(REPOSITORY));

    let window = Some(WINDOW_CONTEXT);
    // Letters, Space, and arrows must reach a text field or a button that has
    // the keyboard focus.
    let outside_text = Some("EagleEye && !TextInput");
    let outside_controls = Some("EagleEye && !TextInput && !Button");
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-,", ToggleSettings, window),
        KeyBinding::new("cmd-w", CloseWindow, window),
        KeyBinding::new("cmd-m", Minimize, window),
        KeyBinding::new("cmd-1", SortByCpu, window),
        KeyBinding::new("cmd-2", SortByMemory, window),
        KeyBinding::new("cmd-3", SortByGpu, window),
        KeyBinding::new("cmd-4", SortByNetwork, window),
        KeyBinding::new("cmd-5", SortByDisk, window),
        KeyBinding::new("cmd-6", SortByPower, window),
        KeyBinding::new("space", TogglePause, outside_controls),
        KeyBinding::new("cmd-l", ReturnToLive, window),
        KeyBinding::new("left", StepBack, outside_text),
        KeyBinding::new("right", StepForward, outside_text),
        KeyBinding::new("cmd-=", ShorterRange, window),
        // The key that types a plus sign needs Shift on most keyboards.
        KeyBinding::new("cmd-+", ShorterRange, window),
        KeyBinding::new("cmd--", LongerRange, window),
        KeyBinding::new("shift-cmd-a", ToggleAlerts, window),
        KeyBinding::new("cmd-f", FindProcess, window),
        KeyBinding::new("cmd-t", ToggleTree, window),
        KeyBinding::new("down", SelectNext, window),
        KeyBinding::new("up", SelectPrevious, window),
        KeyBinding::new("alt-right", ExpandProcess, outside_text),
        KeyBinding::new("alt-left", CollapseProcess, outside_text),
        KeyBinding::new("cmd-backspace", QuitProcess, outside_text),
        KeyBinding::new("alt-cmd-backspace", ForceQuitProcess, outside_text),
        KeyBinding::new("escape", Cancel, window),
        KeyBinding::new("tab", FocusNextControl, window),
        KeyBinding::new("shift-tab", FocusPreviousControl, window),
    ]);
}

/// Returns a click handler that runs `action`. Buttons, menus, and keys
/// therefore share one implementation.
pub fn dispatch(
    action: impl Action + Clone,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx)
}

/// Returns the command that sorts the processes by `column`, or `None` for a
/// column that does not measure resource use.
pub fn sort_by(column: Column) -> Option<Box<dyn Action>> {
    match column {
        Column::Cpu => Some(Box::new(SortByCpu)),
        Column::Memory => Some(Box::new(SortByMemory)),
        Column::Gpu => Some(Box::new(SortByGpu)),
        Column::Network => Some(Box::new(SortByNetwork)),
        Column::Disk => Some(Box::new(SortByDisk)),
        Column::Power => Some(Box::new(SortByPower)),
        Column::Name | Column::Pid | Column::User | Column::Path => None,
    }
}

/// The state that determines the check marks in the menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuState {
    sort: Column,
    is_paused: bool,
    is_shortest_range: bool,
    is_longest_range: bool,
    is_fullscreen: bool,
}

impl MenuState {
    pub fn new(monitor: &Monitor, sort: Column, is_fullscreen: bool) -> Self {
        let range = monitor.range();
        Self {
            sort,
            is_paused: monitor.pinned_time().is_some(),
            is_shortest_range: range.shorter() == range,
            is_longest_range: range.longer() == range,
            is_fullscreen,
        }
    }

    /// Creates the menu bar.
    pub fn menus(self) -> Vec<Menu> {
        let sort = |column: Column| {
            let name = match column {
                Column::Cpu => "CPU",
                Column::Gpu => "GPU",
                _ => column.label(),
            };
            let item = match column {
                Column::Cpu => MenuItem::action(name, SortByCpu),
                Column::Memory => MenuItem::action(name, SortByMemory),
                Column::Gpu => MenuItem::action(name, SortByGpu),
                Column::Network => MenuItem::action(name, SortByNetwork),
                Column::Disk => MenuItem::action(name, SortByDisk),
                _ => MenuItem::action(name, SortByPower),
            };
            item.checked(column == self.sort)
        };
        let view = [
            MenuItem::action("Pause", TogglePause).checked(self.is_paused),
            MenuItem::action("Return to Live", ReturnToLive).disabled(!self.is_paused),
            MenuItem::action("Previous Sample", StepBack),
            MenuItem::action("Next Sample", StepForward).disabled(!self.is_paused),
            MenuItem::separator(),
            MenuItem::action("Shorter Time Range", ShorterRange).disabled(self.is_shortest_range),
            MenuItem::action("Longer Time Range", LongerRange).disabled(self.is_longest_range),
            MenuItem::separator(),
            MenuItem::action("Show Alerts", ToggleAlerts),
        ];
        vec![
            Menu::new("Eagle Eye").items([
                MenuItem::action("About Eagle Eye", About),
                MenuItem::separator(),
                MenuItem::action("Settings…", ToggleSettings),
                MenuItem::separator(),
                MenuItem::os_submenu("Services", SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action("Hide Eagle Eye", Hide),
                MenuItem::action("Hide Others", HideOthers),
                MenuItem::action("Show All", ShowAll),
                MenuItem::separator(),
                MenuItem::action("Quit Eagle Eye", Quit),
            ]),
            Menu::new("Edit").items([
                MenuItem::os_action("Cut", text_input::Cut, OsAction::Cut),
                MenuItem::os_action("Copy", text_input::Copy, OsAction::Copy),
                MenuItem::os_action("Paste", text_input::Paste, OsAction::Paste),
                MenuItem::os_action("Select All", text_input::SelectAll, OsAction::SelectAll),
            ]),
            Menu::new("View").items(view),
            Menu::new("Process").items([
                MenuItem::action("Find…", FindProcess),
                MenuItem::action("Show as Tree", ToggleTree),
                MenuItem::submenu(Menu::new("Sort By").items(Column::MEASUREMENTS.map(sort))),
                MenuItem::separator(),
                MenuItem::action("Quit Process…", QuitProcess),
                MenuItem::action("Force Quit Process…", ForceQuitProcess),
            ]),
            Menu::new("Window").items([
                MenuItem::action("Minimize", Minimize),
                MenuItem::action("Zoom", Zoom),
                MenuItem::action("Reset Window Size and Position", ResetWindow)
                    .disabled(self.is_fullscreen),
                MenuItem::action("Reset Panel Sizes", ResetPanels),
                MenuItem::separator(),
                MenuItem::action("Close", CloseWindow),
            ]),
            Menu::new("Help").items([MenuItem::action("Eagle Eye on GitHub", OpenWebsite)]),
        ]
    }
}
