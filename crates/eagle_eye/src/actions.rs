//! Commands, key bindings, and menus.

use gpui_kit::{
    Action, App, ClickEvent, KeyBinding, Menu, MenuItem, NoAction, OsAction, SystemMenuType,
    Window, actions, component::input,
};

use crate::{monitor::Monitor, process_list::Column, ui::information};

/// The key context of every window.
pub const WINDOW_CONTEXT: &str = "EagleEye";
/// The key context that GPUI Kit gives to the button of a popover.
pub const POPOVER_BUTTON_CONTEXT: &str = "Popover";

/// The website of the project.
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

actions!(
    eagle_eye,
    [
        /// Shows the version of the app.
        About,
        /// Shows the window with facts about the hardware and macOS.
        SystemInformation,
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
        /// Saves the recorded values of the whole Mac in a file.
        ExportHistory,
        /// Saves the recorded values of the selected process in a file.
        ExportProcessHistory,
        /// Opens the website of the project.
        OpenWebsite,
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
        /// Returns the settings of the visible section to their default values.
        /// The general section also contains the borders.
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
    ]
);

/// Sorts the processes by a column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Action)]
#[action(namespace = eagle_eye, no_json)]
pub struct SortBy(pub Column);

/// Registers the commands that work without a window.
pub fn init(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &OpenWebsite, cx| cx.open_url(REPOSITORY));

    let window = Some(WINDOW_CONTEXT);
    // A text field, a button, or a group of options with the keyboard focus takes some
    // keys itself. A group of options takes only the arrow keys without a modifier, and
    // Space.
    let outside_text = Some("EagleEye && !Input");
    let outside_choices = Some("EagleEye && !Input && !Choices");
    let outside_controls = Some("EagleEye && !Input && !Button && !Choices");
    let text_field = Some("EagleEye > Input");
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-i", SystemInformation, None),
        KeyBinding::new("cmd-,", ToggleSettings, None),
        KeyBinding::new("cmd-w", CloseWindow, window),
        KeyBinding::new("cmd-m", Minimize, window),
        KeyBinding::new("cmd-1", SortBy(Column::Cpu), window),
        KeyBinding::new("cmd-2", SortBy(Column::Memory), window),
        KeyBinding::new("cmd-3", SortBy(Column::Gpu), window),
        KeyBinding::new("cmd-4", SortBy(Column::Network), window),
        KeyBinding::new("cmd-5", SortBy(Column::Disk), window),
        KeyBinding::new("cmd-6", SortBy(Column::Power), window),
        KeyBinding::new("space", TogglePause, outside_controls),
        KeyBinding::new("cmd-l", ReturnToLive, window),
        KeyBinding::new("left", StepBack, outside_choices),
        KeyBinding::new("right", StepForward, outside_choices),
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
        // The text field of GPUI Kit takes the following keys. The filter has a single
        // line, so the arrow keys move the selection in the list.
        KeyBinding::new("down", SelectNext, text_field),
        KeyBinding::new("up", SelectPrevious, text_field),
        KeyBinding::new("cmd-f", FindProcess, text_field),
        // GPUI Kit also performs the actions of the two keys below while the keys repeat.
        // The title bar handles the keys, and ignores the repetitions.
        KeyBinding::new("enter", NoAction, Some(POPOVER_BUTTON_CONTEXT)),
        KeyBinding::new("space", NoAction, Some(POPOVER_BUTTON_CONTEXT)),
    ]);
    // The window with the facts uses some of the keys above for scrolling, so its
    // key bindings come later.
    information::init(cx);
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
    sort: Column,
    is_paused: bool,
}

impl MenuState {
    pub fn new(monitor: &Monitor, sort: Column) -> Self {
        Self {
            sort,
            is_paused: monitor.pinned_time().is_some(),
        }
    }

    /// Creates the menu bar. macOS dims the items of commands that have no
    /// handler in the active window.
    pub fn menus(self) -> Vec<Menu> {
        let sort = |column: Column| {
            let name = match column {
                Column::Cpu => "CPU",
                Column::Gpu => "GPU",
                _ => column.label(),
            };
            MenuItem::action(name, SortBy(column)).checked(column == self.sort)
        };
        let view = [
            MenuItem::action("Pause", TogglePause).checked(self.is_paused),
            MenuItem::action("Return to Live", ReturnToLive),
            MenuItem::action("Previous Sample", StepBack),
            MenuItem::action("Next Sample", StepForward),
            MenuItem::separator(),
            MenuItem::action("Shorter Time Range", ShorterRange),
            MenuItem::action("Longer Time Range", LongerRange),
            MenuItem::separator(),
            MenuItem::action("Show Alerts", ToggleAlerts),
        ];
        vec![
            Menu::new("Eagle Eye").items([
                MenuItem::action("About Eagle Eye", About),
                MenuItem::separator(),
                MenuItem::action("System Information", SystemInformation),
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
            Menu::new("File").items([
                MenuItem::action("Export the history…", ExportHistory),
                MenuItem::action("Export the process history…", ExportProcessHistory),
            ]),
            Menu::new("Edit").items([
                MenuItem::os_action("Undo", input::Undo, OsAction::Undo),
                MenuItem::os_action("Redo", input::Redo, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action("Cut", input::Cut, OsAction::Cut),
                MenuItem::os_action("Copy", input::Copy, OsAction::Copy),
                MenuItem::os_action("Paste", input::Paste, OsAction::Paste),
                MenuItem::os_action("Select All", input::SelectAll, OsAction::SelectAll),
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
                MenuItem::action("Reset Window Size and Position", ResetWindow),
                MenuItem::action("Reset Panel Sizes", ResetPanels),
                MenuItem::separator(),
                MenuItem::action("Close", CloseWindow),
            ]),
            Menu::new("Help").items([MenuItem::action("Eagle Eye on GitHub", OpenWebsite)]),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns the names of the items with a check mark.
    fn checked(items: &[MenuItem]) -> Vec<&str> {
        items
            .iter()
            .filter_map(|item| match item {
                MenuItem::Action {
                    name,
                    checked: true,
                    ..
                } => Some(name.as_ref()),
                _ => None,
            })
            .collect()
    }

    fn menu(name: &str, menus: Vec<Menu>) -> Menu {
        let menu = menus.into_iter().find(|menu| menu.name == name);
        menu.unwrap_or_else(|| panic!("no menu with the name {name:?}"))
    }

    #[test]
    fn the_sort_menu_marks_the_sorted_column() {
        let names = ["CPU", "Memory", "GPU", "Network", "Disk", "Power"];
        for (sort, name) in Column::MEASUREMENTS.into_iter().zip(names) {
            let state = MenuState {
                sort,
                is_paused: false,
            };
            let submenus = menu("Process", state.menus())
                .items
                .into_iter()
                .filter_map(|item| match item {
                    MenuItem::Submenu(menu) => Some(menu),
                    _ => None,
                });
            let sort_by = menu("Sort By", submenus.collect());
            assert_eq!(checked(&sort_by.items), [name]);
        }
    }

    #[test]
    fn the_file_menu_exports_the_history() {
        let state = MenuState {
            sort: Column::Cpu,
            is_paused: false,
        };
        let file = menu("File", state.menus());
        let commands: Vec<_> = file
            .items
            .iter()
            .map(|item| match item {
                MenuItem::Action { name, action, .. } => (name.as_ref(), action.name()),
                _ => panic!("an item without a command"),
            })
            .collect();
        assert_eq!(
            commands,
            [
                ("Export the history…", ExportHistory.name()),
                ("Export the process history…", ExportProcessHistory.name()),
            ]
        );
    }

    #[test]
    fn the_view_menu_marks_a_paused_window() {
        let marks = |is_paused| {
            let sort = Column::Cpu;
            let view = menu("View", MenuState { sort, is_paused }.menus());
            checked(&view.items).contains(&"Pause")
        };
        assert!(marks(true));
        assert!(!marks(false));
    }
}
