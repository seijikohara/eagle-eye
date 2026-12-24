//! Commands, key bindings, and menus.

use gpui::{
    Action, App, ClickEvent, KeyBinding, Menu, MenuItem, OsAction, SystemMenuType, Window, actions,
};

use crate::{
    monitor::{Monitor, UpdateInterval},
    resource::Resource,
    ui::text_input,
};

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
        /// Opens the website of the project.
        OpenWebsite,
        /// Shows the CPU in the center.
        FocusCpu,
        /// Shows the memory in the center.
        FocusMemory,
        /// Shows the GPU in the center.
        FocusGpu,
        /// Shows the network in the center.
        FocusNetwork,
        /// Shows the disk in the center.
        FocusDisk,
        /// Shows the energy use in the center.
        FocusEnergy,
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
        /// Takes a sample every second.
        UpdateEverySecond,
        /// Takes a sample every two seconds.
        UpdateEveryTwoSeconds,
        /// Takes a sample every five seconds.
        UpdateEveryFiveSeconds,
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
        /// Clears the filter, then the selection, then the pause.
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
        KeyBinding::new("cmd-w", CloseWindow, window),
        KeyBinding::new("cmd-m", Minimize, window),
        KeyBinding::new("cmd-1", FocusCpu, window),
        KeyBinding::new("cmd-2", FocusMemory, window),
        KeyBinding::new("cmd-3", FocusGpu, window),
        KeyBinding::new("cmd-4", FocusNetwork, window),
        KeyBinding::new("cmd-5", FocusDisk, window),
        KeyBinding::new("cmd-6", FocusEnergy, window),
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

/// The state that determines the check marks in the menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuState {
    focus: Resource,
    interval: UpdateInterval,
    is_paused: bool,
    is_shortest_range: bool,
    is_longest_range: bool,
}

impl MenuState {
    pub fn new(monitor: &Monitor) -> Self {
        let range = monitor.range();
        Self {
            focus: monitor.focus(),
            interval: monitor.interval(),
            is_paused: monitor.pinned_time().is_some(),
            is_shortest_range: range.shorter() == range,
            is_longest_range: range.longer() == range,
        }
    }

    /// Creates the menu bar.
    pub fn menus(self) -> Vec<Menu> {
        let focus = |resource: Resource| {
            let name = resource.label();
            let item = match resource {
                Resource::Cpu => MenuItem::action(name, FocusCpu),
                Resource::Memory => MenuItem::action(name, FocusMemory),
                Resource::Gpu => MenuItem::action(name, FocusGpu),
                Resource::Network => MenuItem::action(name, FocusNetwork),
                Resource::Disk => MenuItem::action(name, FocusDisk),
                Resource::Energy => MenuItem::action(name, FocusEnergy),
            };
            item.checked(resource == self.focus)
        };
        let interval = |interval: UpdateInterval| {
            let name = interval.label();
            let item = match interval {
                UpdateInterval::OneSecond => MenuItem::action(name, UpdateEverySecond),
                UpdateInterval::TwoSeconds => MenuItem::action(name, UpdateEveryTwoSeconds),
                UpdateInterval::FiveSeconds => MenuItem::action(name, UpdateEveryFiveSeconds),
            };
            item.checked(interval == self.interval)
        };
        let view = Resource::ALL.into_iter().map(focus).chain([
            MenuItem::separator(),
            MenuItem::action("Pause", TogglePause).checked(self.is_paused),
            MenuItem::action("Return to Live", ReturnToLive).disabled(!self.is_paused),
            MenuItem::action("Previous Sample", StepBack),
            MenuItem::action("Next Sample", StepForward).disabled(!self.is_paused),
            MenuItem::separator(),
            MenuItem::action("Shorter Time Range", ShorterRange).disabled(self.is_shortest_range),
            MenuItem::action("Longer Time Range", LongerRange).disabled(self.is_longest_range),
            MenuItem::submenu(
                Menu::new("Update Interval").items(UpdateInterval::ALL.map(interval)),
            ),
            MenuItem::separator(),
            MenuItem::action("Show Alerts", ToggleAlerts),
        ]);
        vec![
            Menu::new("Eagle Eye").items([
                MenuItem::action("About Eagle Eye", About),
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
                MenuItem::separator(),
                MenuItem::action("Quit Process…", QuitProcess),
                MenuItem::action("Force Quit Process…", ForceQuitProcess),
            ]),
            Menu::new("Window").items([
                MenuItem::action("Minimize", Minimize),
                MenuItem::action("Zoom", Zoom),
                MenuItem::action("Close", CloseWindow),
            ]),
            Menu::new("Help").items([MenuItem::action("Eagle Eye on GitHub", OpenWebsite)]),
        ]
    }
}
