//! Tests of the window as a whole.

use std::{
    cell::Cell,
    collections::BTreeMap,
    fs,
    io::{self, Write as _},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use eagle_eye_metrics::Snapshot;
use gpui_kit::{
    AppContext as _, Context, ElementId, Entity, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, KeyUpEvent, Keystroke, Modifiers, MouseButton,
    MouseDownEvent, MouseExitEvent, MouseUpEvent, Pixels, Point, Render, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, Window, WindowHandle,
    base::Root,
    component::ActiveTheme as _,
    point, px, size,
    test::{TestEventExt as _, TestWindowExt as _},
};

use super::{
    Workspace,
    components::{PANEL_PADDING, TITLE_BAND_HEIGHT, VERSION, window_root},
    export_dialog::replace,
    layout::{Arrangement, Divider, Layout, TITLE_BAR_HEIGHT},
    title_bar::{LOGIN_ITEM_NAME, Popover, SettingsSection},
};
use crate::{
    actions::{self, MenuState},
    alerts::Condition,
    facts::{facts, host_summary, leaders},
    fixtures, format,
    history::{Millis, system_time},
    login_item::{LoginItem as _, Status, fake::FakeLoginItem},
    monitor::Monitor,
    process_list::Column,
    resource::{Resource, TimeRange},
    settings::{
        AlertSettings, BatteryThreshold, BusyTime, ChartMotion, CpuThreshold, GpuThreshold,
        LineShape, Settings, UpdateInterval, VolumeThreshold,
    },
    theme::DrawingColors as _,
    window_frame::{MIN_SIZE, PREFERRED_SIZE},
};

const SECONDS: u64 = 600;
/// The repetitions of a key that a test holds. After an odd number, a button that
/// reacts to each of them returns to its first state.
const REPEATS: usize = 3;

fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    cx.update(|cx| {
        crate::init(cx);
        cx.set_reduce_motion(true);
    });
    let mut workspace = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let monitor = cx.new(|_| {
            Monitor::with_recording(fixtures::host(), (0..SECONDS).map(fixtures::snapshot))
        });
        let content = cx.new(|cx| Workspace::new(monitor, window, cx));
        workspace = Some(content.clone());
        Root::new(content, window, cx)
    });
    let workspace = workspace.unwrap();
    cx.simulate_resize(PREFERRED_SIZE);
    cx.run_until_parked();
    (workspace, cx)
}

fn sort_column(workspace: &Entity<Workspace>, cx: &VisualTestContext) -> Column {
    workspace.read_with(cx, |workspace, cx| {
        workspace.process_table.read(cx).sort_column()
    })
}

fn pinned_time(workspace: &Entity<Workspace>, cx: &VisualTestContext) -> Option<Millis> {
    workspace.read_with(cx, |workspace, cx| workspace.monitor.read(cx).pinned_time())
}

fn latest_time(workspace: &Entity<Workspace>, cx: &VisualTestContext) -> Millis {
    workspace.read_with(cx, |workspace, cx| {
        let monitor = workspace.monitor.read(cx);
        monitor.history().latest_time().unwrap()
    })
}

fn names(workspace: &Entity<Workspace>, cx: &VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        let table = workspace.process_table.read(cx);
        table
            .rows
            .iter()
            .map(|row| row.process.identity.name.clone())
            .collect()
    })
}

fn selected_pid(workspace: &Entity<Workspace>, cx: &VisualTestContext) -> Option<i32> {
    workspace.read_with(cx, |workspace, cx| {
        workspace.process_table.read(cx).selected.map(|id| id.pid())
    })
}

fn popover(workspace: &Entity<Workspace>, cx: &VisualTestContext) -> Option<Popover> {
    workspace.read_with(cx, |workspace, cx| workspace.title_bar.read(cx).popover)
}

/// Presses the Tab key until `is_focused` returns true.
fn tab_until(cx: &mut VisualTestContext, is_focused: impl Fn(&mut Window) -> Option<bool>) {
    let mut presses = 0;
    while cx.update(|window, cx| {
        window.render_frame(cx);
        is_focused(window) != Some(true)
    }) {
        cx.simulate_keystrokes("tab");
        presses += 1;
        assert!(presses < 60, "the Tab key does not reach the control");
    }
}

/// Moves the keyboard focus to a control that the window contains only once.
fn tab_to(control: &'static str, cx: &mut VisualTestContext) {
    tab_until(cx, |window| window.find(control).focused());
}

/// Holds a key down for some repetitions, and releases it.
fn hold(key: &str, cx: &mut VisualTestContext) {
    for repetition in 0..=REPEATS {
        cx.update(|window, cx| window.key_down(key, repetition > 0, cx));
    }
    cx.update(|window, cx| window.key_up(key, cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn number_keys_sort_the_processes(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    assert_eq!(names(&workspace, cx)[0], "clang");
    for (key, column) in (1..).zip(Column::MEASUREMENTS) {
        cx.simulate_keystrokes(&format!("cmd-{key}"));
        assert_eq!(sort_column(&workspace, cx), column);
    }
    cx.simulate_keystrokes("cmd-2");
    assert_eq!(names(&workspace, cx)[0], "Photos");
}

#[gpui_kit::test]
fn the_check_marks_of_the_menus_follow_the_window(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let menu_state = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        workspace.read_with(cx, |workspace, _| workspace.menu_state)
    };
    let expected = |column, cx: &VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            Some(MenuState::new(workspace.monitor.read(cx), column))
        })
    };
    let live = menu_state(cx);
    assert_eq!(live, expected(Column::Cpu, cx));
    cx.simulate_keystrokes("cmd-2");
    let sorted = menu_state(cx);
    assert_eq!(sorted, expected(Column::Memory, cx));
    cx.simulate_keystrokes("space");
    let paused = menu_state(cx);
    assert_eq!(paused, expected(Column::Memory, cx));
    assert!(live != sorted && sorted != paused);
}

#[gpui_kit::test]
fn a_click_on_a_panel_name_sorts_the_processes(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    // The memory panel is the first panel below the top row.
    let top = TITLE_BAR_HEIGHT + Layout::new(PREFERRED_SIZE, Arrangement::default()).top_height();
    cx.simulate_click(point(px(30.), top + px(24.)), Modifiers::default());
    assert_eq!(sort_column(&workspace, cx), Column::Memory);
}

/// Returns a point in the chart of the CPU panel.
fn cpu_chart(x: f32) -> Point<Pixels> {
    point(px(x), px(150.))
}

#[gpui_kit::test]
fn a_click_on_the_chart_pins_the_moment(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let latest = latest_time(&workspace, cx);
    cx.simulate_click(cpu_chart(300.), Modifiers::default());
    let pinned = pinned_time(&workspace, cx).unwrap();
    // The pointer is near the middle of a chart that shows five minutes.
    assert!((latest - pinned - 150_000).abs() < 25_000, "{pinned}");

    cx.simulate_mouse_down(cpu_chart(300.), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(cpu_chart(100.), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(cpu_chart(100.), MouseButton::Left, Modifiers::default());
    assert!(pinned_time(&workspace, cx).unwrap() < pinned - 60_000);
}

#[gpui_kit::test]
fn every_chart_marks_the_moment_below_the_pointer(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let mark = |cx: &VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            let timeline = workspace.panels[0].read(cx).timeline.read(cx);
            timeline.crosshair.read(cx).mark()
        })
    };
    cx.simulate_mouse_move(cpu_chart(300.), None, Modifiers::default());
    assert_eq!(mark(cx).unwrap().source, Resource::Cpu);

    let top = TITLE_BAR_HEIGHT + Layout::new(PREFERRED_SIZE, Arrangement::default()).top_height();
    let mut marks = Vec::new();
    for step in 0..40_u8 {
        let x = px(200.) + px(0.1) * f32::from(step);
        cx.simulate_mouse_move(point(x, top + px(90.)), None, Modifiers::default());
        marks.push(mark(cx).unwrap());
    }
    assert!(marks.iter().all(|mark| mark.source == Resource::Memory));
    // A movement above the same sample keeps the mark. In this chart, two
    // samples are more than one pixel apart.
    marks.dedup();
    assert!((2..=5).contains(&marks.len()), "{marks:?}");

    // The title bar contains no chart.
    cx.simulate_mouse_move(point(px(400.), px(10.)), None, Modifiers::default());
    assert_eq!(mark(cx), None);
}

#[gpui_kit::test]
fn the_mark_disappears_with_the_pointer(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let has_mark = |cx: &VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            let timeline = workspace.panels[0].read(cx).timeline.read(cx);
            timeline.crosshair.read(cx).mark().is_some()
        })
    };
    let outside = point(px(-20.), px(150.));
    // A fast pointer leaves the window without a movement outside the chart.
    cx.simulate_mouse_move(cpu_chart(300.), None, Modifiers::default());
    assert!(has_mark(cx));
    cx.simulate_event(MouseExitEvent {
        position: outside,
        ..MouseExitEvent::default()
    });
    assert!(!has_mark(cx));

    // A drag continues outside the window until the button is up.
    cx.simulate_mouse_down(cpu_chart(300.), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(outside, MouseButton::Left, Modifiers::default());
    cx.simulate_event(MouseExitEvent {
        position: outside,
        pressed_button: Some(MouseButton::Left),
        ..MouseExitEvent::default()
    });
    assert!(has_mark(cx));
    cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::default());
    assert!(!has_mark(cx));
}

#[gpui_kit::test]
fn arrow_keys_move_the_pinned_moment(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let latest = latest_time(&workspace, cx);
    cx.simulate_keystrokes("left left left right");
    assert_eq!(pinned_time(&workspace, cx), Some(latest - 2_000));
    cx.simulate_keystrokes("space");
    assert_eq!(pinned_time(&workspace, cx), None);
    cx.simulate_keystrokes("space");
    assert_eq!(pinned_time(&workspace, cx), Some(latest));
}

#[gpui_kit::test]
fn the_filter_receives_keys_that_are_also_commands(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("safari web");
    cx.simulate_keystrokes("left right");
    assert_eq!(pinned_time(&workspace, cx), None);
    assert_eq!(
        names(&workspace, cx),
        ["Safari Web Content", "Safari Web Content"]
    );
}

#[gpui_kit::test]
fn the_arrow_keys_select_a_process_from_the_filter(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("rustc");
    let pids = workspace.read_with(cx, |workspace, cx| {
        let rows = &workspace.process_table.read(cx).rows;
        [0, 1].map(|index: usize| Some(rows[index].process.identity.id.pid()))
    });
    cx.simulate_keystrokes("down");
    assert_eq!(selected_pid(&workspace, cx), pids[0]);
    cx.simulate_keystrokes("down");
    assert_eq!(selected_pid(&workspace, cx), pids[1]);
    cx.simulate_keystrokes("up");
    assert_eq!(selected_pid(&workspace, cx), pids[0]);

    // The filter still has the keyboard focus. The command selects its text.
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("photos");
    assert_eq!(names(&workspace, cx), ["Photos"]);
    assert_eq!(pinned_time(&workspace, cx), None);
}

#[gpui_kit::test]
fn the_edit_commands_work_in_the_filter(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("rustc");
    cx.simulate_keystrokes("cmd-a cmd-x");
    assert!(names(&workspace, cx).len() > 2);
    cx.simulate_keystrokes("cmd-v");
    assert_eq!(names(&workspace, cx), ["rustc", "rustc"]);
    cx.simulate_keystrokes("cmd-z");
    assert!(names(&workspace, cx).len() > 2);
}

#[gpui_kit::test]
fn the_scrollbar_of_the_list_disappears_after_the_scrolling(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    let requests_frames = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.simulate_next_frame(cx) > 0
        })
    };
    let rows = cx.debug_bounds("process-rows").unwrap();
    cx.simulate_event(ScrollEvent {
        position: rows.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-120.))),
        ..ScrollEvent::default()
    });
    let was_active = requests_frames(cx);
    // The list needs no new frames after the scrollbar disappeared.
    for _ in 0..10 {
        cx.executor().advance_clock(Duration::from_secs(1));
        requests_frames(cx);
    }
    assert!(was_active);
    assert!(!requests_frames(cx));
}

/// A cursor that blinks would draw the list of processes twice per second.
#[gpui_kit::test]
fn a_focused_filter_needs_no_new_frames(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("rustc");
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let filter = workspace.read_with(cx, |workspace, cx| {
        workspace.process_table.read(cx).filter.clone()
    });
    let changes = Rc::new(Cell::new(0));
    let _observation = cx.update(|_, cx| {
        let changes = changes.clone();
        cx.observe(&filter, move |_, _| changes.set(changes.get() + 1))
    });
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert_eq!(changes.get(), 0);
}

#[gpui_kit::test]
fn space_activates_a_focused_button(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    assert_eq!(names(&workspace, cx)[0], "clang");
    // The button that shows the tree is the first control of the table.
    cx.simulate_keystrokes("tab space");
    // GPUI reports the click when the key goes up.
    cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("space").unwrap(),
    });
    assert_eq!(names(&workspace, cx)[0], "swift-build");
    assert_eq!(pinned_time(&workspace, cx), None, "Space must not pause");
}

/// Checks that a live window reacts to its keys.
fn assert_keys_work(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    assert_eq!(pinned_time(workspace, cx), None);
    cx.simulate_keystrokes("space");
    assert!(pinned_time(workspace, cx).is_some(), "Space must pause");
    cx.simulate_keystrokes("space cmd-f");
    let all = names(workspace, cx).len();
    cx.simulate_input("rustc");
    assert_eq!(names(workspace, cx).len(), 2, "⌘F must focus the filter");
    cx.simulate_keystrokes("escape");
    assert_eq!(names(workspace, cx).len(), all);
}

/// Records a sample without the selected process.
fn end_selected_process(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let pid = selected_pid(workspace, cx).unwrap();
    let mut snapshot = fixtures::snapshot(SECONDS);
    (snapshot.processes).retain(|process| process.identity.id.pid() != pid);
    let monitor = workspace.read_with(cx, |workspace, _| workspace.monitor.clone());
    monitor.update(cx, |monitor, cx| monitor.record(snapshot, cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_keys_work_after_the_pause_button_disappeared(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    tab_to("pause", cx);
    cx.update(|window, cx| window.press("space", cx));
    cx.run_until_parked();
    assert!(pinned_time(&workspace, cx).is_some());
    cx.simulate_keystrokes("escape");
    assert_keys_work(&workspace, cx);
    cx.simulate_keystrokes("cmd-w");
    assert!(cx.windows().is_empty());
}

#[gpui_kit::test]
fn the_keys_work_after_escape_closed_the_details(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("down");
    tab_to("quit-process", cx);
    cx.simulate_keystrokes("escape");
    assert_eq!(selected_pid(&workspace, cx), None);
    assert_keys_work(&workspace, cx);
}

#[gpui_kit::test]
fn the_keys_work_after_the_selected_process_ended(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("down");
    let selected = selected_pid(&workspace, cx);
    tab_to("quit-process", cx);
    end_selected_process(&workspace, cx);
    assert_eq!(selected_pid(&workspace, cx), selected);
    cx.simulate_keystrokes("cmd-backspace alt-cmd-backspace");
    assert!(!cx.has_pending_prompt(), "another process must not end");
    assert_keys_work(&workspace, cx);
    assert_eq!(selected_pid(&workspace, cx), selected);
    cx.simulate_keystrokes("escape");
    assert_eq!(selected_pid(&workspace, cx), None);
}

#[gpui_kit::test]
fn the_keys_work_after_the_process_ended_during_its_dialog(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("down");
    let selected = selected_pid(&workspace, cx);
    tab_to("quit-process", cx);
    cx.update(|window, cx| window.press("enter", cx));
    assert!(cx.has_pending_prompt());
    // The dialog of macOS is active instead of the window.
    cx.deactivate_window();
    end_selected_process(&workspace, cx);
    cx.simulate_prompt_answer("Cancel");
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert_keys_work(&workspace, cx);
    assert_eq!(selected_pid(&workspace, cx), selected);
}

#[gpui_kit::test]
fn the_keys_work_after_a_popover_when_its_origin_disappeared(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("down");
    tab_to("quit-process", cx);
    cx.simulate_keystrokes("cmd-,");
    tab_to("restore-defaults", cx);
    end_selected_process(&workspace, cx);
    assert_eq!(popover(&workspace, cx), Some(Popover::Settings));
    cx.simulate_keystrokes("escape");
    assert_eq!(popover(&workspace, cx), None);
    assert_keys_work(&workspace, cx);
}

#[gpui_kit::test]
fn escape_undoes_one_choice_at_a_time(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("space down cmd-f");
    cx.simulate_input("rustc");
    assert_eq!(names(&workspace, cx).len(), 2);

    cx.simulate_keystrokes("escape");
    assert!(names(&workspace, cx).len() > 2);
    assert!(selected_pid(&workspace, cx).is_some());

    cx.simulate_keystrokes("escape");
    assert_eq!(selected_pid(&workspace, cx), None);
    assert!(pinned_time(&workspace, cx).is_some());

    cx.simulate_keystrokes("escape");
    assert_eq!(pinned_time(&workspace, cx), None);
}

#[gpui_kit::test]
fn the_settings_button_opens_and_closes_the_settings(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    click("settings-button", cx);
    assert_eq!(popover(&workspace, cx), Some(Popover::Settings));
    click("settings-button", cx);
    assert_eq!(popover(&workspace, cx), None);

    cx.simulate_keystrokes("cmd-, shift-cmd-a");
    assert_eq!(popover(&workspace, cx), Some(Popover::Alerts));
    cx.simulate_keystrokes("escape");
    assert_eq!(popover(&workspace, cx), None);

    cx.simulate_keystrokes("cmd-,");
    cx.simulate_click(point(px(300.), px(700.)), Modifiers::default());
    assert_eq!(popover(&workspace, cx), None);
}

#[gpui_kit::test]
fn a_held_key_opens_or_closes_a_popover_once(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let buttons = [
        ("alerts", Popover::Alerts),
        ("settings-button", Popover::Settings),
    ];
    for (button, name) in buttons {
        for key in ["space", "enter"] {
            tab_to(button, cx);
            hold(key, cx);
            assert_eq!(popover(&workspace, cx), Some(name), "{key} on {button}");
            hold(key, cx);
            assert_eq!(popover(&workspace, cx), None, "{key} on {button}");
        }
    }
    assert_eq!(pinned_time(&workspace, cx), None);
}

#[gpui_kit::test]
fn the_commands_work_while_a_popover_is_visible(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    click("settings-button", cx);
    cx.simulate_keystrokes("space");
    assert!(pinned_time(&workspace, cx).is_some());
    cx.simulate_keystrokes("cmd-2");
    assert_eq!(sort_column(&workspace, cx), Column::Memory);
}

#[gpui_kit::test]
fn the_arrow_keys_move_the_time_after_a_click_on_an_option(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.update(|window, cx| window.within("time-ranges").click(0usize, cx));
    cx.run_until_parked();
    let monitor = workspace.read_with(cx, |workspace, _| workspace.monitor.clone());
    let state = |cx: &VisualTestContext| {
        monitor.read_with(cx, |monitor, _| (monitor.range(), monitor.pinned_time()))
    };
    assert_eq!(state(cx), (TimeRange::ALL[0], None));
    cx.simulate_keystrokes("left");
    let (range, pinned) = state(cx);
    assert_eq!(range, TimeRange::ALL[0]);
    assert!(pinned.is_some());
}

#[gpui_kit::test]
fn the_arrow_keys_reach_every_option_from_the_keyboard(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let monitor = workspace.read_with(cx, |workspace, _| workspace.monitor.clone());
    let selected = TimeRange::ALL
        .iter()
        .position(|&range| monitor.read_with(cx, |monitor, _| monitor.range()) == range)
        .unwrap();
    tab_until(cx, |window| {
        window.within("time-ranges").find(selected).focused()
    });
    cx.update(|window, cx| {
        window.press("right", cx);
        window.press("space", cx);
    });
    cx.run_until_parked();
    monitor.read_with(cx, |monitor, _| {
        assert_eq!(monitor.range(), TimeRange::ALL[selected + 1]);
        assert_eq!(
            monitor.pinned_time(),
            None,
            "the keys belong to the options"
        );
    });
}

#[gpui_kit::test]
fn the_process_commands_work_while_an_option_has_the_focus(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let monitor = workspace.read_with(cx, |workspace, _| workspace.monitor.clone());
    let range = |cx: &VisualTestContext| monitor.read_with(cx, |monitor, _| monitor.range());
    let selected = range(cx);
    let index = TimeRange::ALL
        .iter()
        .position(|&range| range == selected)
        .unwrap();
    cx.simulate_keystrokes("cmd-t down");
    let all = names(&workspace, cx);
    tab_until(cx, |window| {
        window.within("time-ranges").find(index).focused()
    });

    cx.simulate_keystrokes("alt-left");
    assert_eq!(names(&workspace, cx).len(), all.len() - 3);
    cx.simulate_keystrokes("alt-right");
    assert_eq!(names(&workspace, cx), all);
    assert_eq!(range(cx), selected);

    let name = &all[0];
    for (keys, title) in [
        ("cmd-backspace", format!("Quit “{name}”?")),
        ("alt-cmd-backspace", format!("Force quit “{name}”?")),
    ] {
        cx.simulate_keystrokes(keys);
        let prompt = cx.pending_prompt();
        assert_eq!(prompt.map(|(title, _)| title), Some(title), "{keys}");
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
    }
}

/// The window of a test panics when an element starts to move it.
#[gpui_kit::test]
fn a_drag_on_a_control_of_the_title_bar_does_not_move_the_window(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    let controls = ["pause", "alerts", "settings-button"].map(ElementId::from);
    for control in controls.into_iter().chain([ElementId::from(0usize)]) {
        let start = cx.update(|window, cx| {
            window.render_frame(cx);
            window.within("title-bar").find(control).bounds().center()
        });
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        for distance in [4., 12., 40.] {
            let position = start + point(px(0.), px(distance));
            cx.simulate_mouse_move(position, MouseButton::Left, Modifiers::default());
        }
        let end = start + point(px(0.), px(40.));
        cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
        cx.simulate_keystrokes("escape");
    }
}

/// GPUI does not repeat the accessibility nodes of a view that it does not draw again.
#[gpui_kit::test]
fn voiceover_keeps_the_parts_that_did_not_change(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("down");
    let process = names(&workspace, cx).remove(0);
    let parts = [
        "Settings",
        "CPU history",
        "Filter processes",
        "Selected process",
        &process,
    ];
    cx.simulate_accessibility_activation();
    let changes: [fn(&mut Workspace, &mut Context<Workspace>); 3] = [
        |workspace, cx| workspace.title_bar.update(cx, |_, cx| cx.notify()),
        |workspace, cx| workspace.toolbar.update(cx, |_, cx| cx.notify()),
        |workspace, cx| workspace.panels[0].update(cx, |_, cx| cx.notify()),
    ];
    for change in changes {
        workspace.update(cx, change);
        let tree = accessibility_tree(cx).to_string();
        for part in parts {
            assert!(tree.contains(part), "the tree does not contain {part}");
        }
    }
}

/// Draws a frame, and returns its accessibility tree.
fn accessibility_tree(cx: &mut VisualTestContext) -> serde_json::Value {
    cx.simulate_accessibility_activation();
    let tree = cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.debug_a11y_tree_json().unwrap()
    });
    serde_json::from_str(&tree).unwrap()
}

/// Returns the names, the values, and the descriptions that VoiceOver reads.
///
/// VoiceOver reads the value of a text. It does not read the value of a group.
fn spoken(cx: &mut VisualTestContext) -> Vec<String> {
    let tree = accessibility_tree(cx);
    let nodes = tree["nodes"].as_object().unwrap().values();
    nodes
        .map(|node| &node["aria"])
        .flat_map(|aria| {
            let value = aria["value"].as_str().filter(|_| aria["role"] == "Label");
            [aria["label"].as_str(), value, aria["description"].as_str()]
        })
        .flatten()
        .map(str::to_owned)
        .collect()
}

fn expect_spoken(texts: &[&str], cx: &mut VisualTestContext) {
    let spoken = spoken(cx);
    for text in texts {
        assert!(
            spoken.iter().any(|spoken| spoken == text),
            "VoiceOver does not read {text:?}: {spoken:#?}"
        );
    }
}

#[gpui_kit::test]
fn voiceover_reads_the_texts_of_the_window(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let host = fixtures::host();
    let count = workspace.read_with(cx, |workspace, cx| {
        workspace.process_table.read(cx).count(cx)
    });
    expect_spoken(&[&host.chip, &host_summary(&host), &count], cx);

    cx.simulate_mouse_move(cpu_chart(300.), None, Modifiers::default());
    expect_spoken(&["User", "System"], cx);
    cx.simulate_click(cpu_chart(300.), Modifiers::default());
    let time = system_time(pinned_time(&workspace, cx).unwrap());
    expect_spoken(&[&format!("Paused at {}", format::clock(time))], cx);

    cx.simulate_keystrokes("cmd-f x y z");
    expect_spoken(
        &[
            "No process matches “xyz”",
            "Press Escape to clear the filter.",
        ],
        cx,
    );
}

#[gpui_kit::test]
fn voiceover_reads_the_texts_of_the_popovers(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("cmd-,");
    expect_spoken(
        &[
            "A short interval shows changes sooner.",
            "More frames, shorter intervals, and curves use more energy.",
            "macOS starts Eagle Eye when you log in.",
        ],
        cx,
    );
    click_section(SettingsSection::Alerts, cx);
    expect_spoken(
        &["A high CPU or GPU load must last for the busy time before an alert starts."],
        cx,
    );
    // A switch without an explanation has the only node with the name.
    let name = Condition::MemoryPressure.label();
    let names = spoken(cx).into_iter().filter(|text| text == name);
    assert_eq!(names.count(), 1);

    workspace.update(cx, |workspace, cx| {
        workspace.title_bar.update(cx, |title_bar, cx| {
            title_bar.popover = Some(Popover::Alerts);
            cx.notify();
        });
    });
    expect_spoken(
        &[
            "No alerts",
            "Eagle Eye found no unusual condition since its start.",
        ],
        cx,
    );
}

/// Returns the latest sample that the window shows.
fn shown_snapshot(workspace: &Entity<Workspace>, cx: &VisualTestContext) -> Arc<Snapshot> {
    workspace.read_with(cx, |workspace, cx| {
        let snapshot = workspace.monitor.read(cx).snapshot();
        snapshot.unwrap().clone()
    })
}

#[gpui_kit::test]
fn voiceover_reads_the_values_of_the_visible_rows(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let tree = accessibility_tree(cx);
    let nodes = tree["nodes"].as_object().unwrap().values();
    let described: BTreeMap<_, _> = nodes
        .filter_map(|node| {
            let description = node["aria"]["description"].as_str()?;
            let index = node["aria"]["row_index"].as_u64()? as usize;
            Some((index, description))
        })
        .collect();
    workspace.read_with(cx, |workspace, cx| {
        let table = workspace.process_table.read(cx);
        assert!(!described.is_empty() && described.len() < table.rows.len());
        for (index, description) in described {
            let cells: Vec<_> = table
                .columns
                .iter()
                .filter(|placement| placement.column != Column::Name)
                .map(|placement| {
                    let column = placement.column;
                    let value = table.cell(column, &table.rows[index], cx).text;
                    // The header of the column contains the percent sign of its values.
                    let (name, unit) = match column.label().strip_suffix(" %") {
                        Some(name) => (name, "%"),
                        None => (column.label(), ""),
                    };
                    format!("{name} {value}{unit}")
                })
                .collect();
            assert_eq!(description, cells.join(", "));
        }
    });
}

#[gpui_kit::test]
fn voiceover_reads_the_drawn_readings(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let snapshot = shown_snapshot(&workspace, cx);
    let resource = Resource::Cpu;
    let facts = facts(resource, &snapshot, &fixtures::host());
    let leaders = leaders(resource, &snapshot, 1);
    let user = resource.parts()[0];
    let expected = [
        format!("{}: {}", facts[0].label, facts[0].value),
        "Top processes".to_owned(),
        format!("{}: {}", leaders[0].name, leaders[0].value),
        format!("User: {}", resource.part_value(user, &snapshot)),
    ];
    expect_spoken(&expected.each_ref().map(String::as_str), cx);

    // The smallest panels have a single line for the busiest process.
    cx.simulate_resize(MIN_SIZE);
    cx.run_until_parked();
    let leader = format!("Top, {}: {}", leaders[0].name, leaders[0].value);
    expect_spoken(&[&leader], cx);
}

#[gpui_kit::test]
fn voiceover_reads_the_axes_of_each_chart(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let snapshot = shown_snapshot(&workspace, cx);
    let tree = accessibility_tree(cx);
    let nodes = tree["nodes"].as_object().unwrap();
    for (resource, range) in [
        (
            Resource::Cpu,
            "Time range: 5 min. Up to 100%. Cores: Performance, Efficiency",
        ),
        // This chart has no space for a time axis.
        (Resource::Energy, "Up to 20 W"),
        (
            Resource::Network,
            "Time range: 5 min. Received up to 10.0 MB/s, Sent up to 2.50 MB/s",
        ),
    ] {
        let name = format!("{} history", resource.label());
        let mut charts = nodes.values().filter(|node| node["aria"]["label"] == name);
        let chart = &charts.next().unwrap()["aria"];
        assert!(charts.next().is_none());
        assert_eq!(chart["description"], range);
        let panel = format!("{}: {}", resource.label(), resource.headline(&snapshot));
        expect_spoken(&[&panel], cx);
    }
}

/// VoiceOver treats a text with a new ID as another text, and loses its place.
#[gpui_kit::test]
fn voiceover_keeps_the_details_while_their_values_change(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("down");
    let process = names(&workspace, cx).remove(0);
    let pid = selected_pid(&workspace, cx).unwrap();
    expect_spoken(&[&process, &format!("PID: {pid}")], cx);

    let details = |cx: &mut VisualTestContext| {
        let tree = accessibility_tree(cx);
        let nodes = tree["nodes"].as_object().unwrap().values();
        let nodes = nodes.filter(|node| {
            let view = node["view"].as_str();
            view.is_some_and(|view| view.ends_with("Inspector"))
        });
        let texts = nodes.map(|node| (node["accesskit_id"].to_string(), node["aria"].to_string()));
        texts.collect::<BTreeMap<_, _>>()
    };
    let before = details(cx);
    let monitor = workspace.read_with(cx, |workspace, _| workspace.monitor.clone());
    monitor.update(cx, |monitor, cx| {
        monitor.record(fixtures::snapshot(SECONDS + 20), cx);
    });
    cx.run_until_parked();
    let after = details(cx);
    assert_ne!(before, after);
    assert!(before.keys().eq(after.keys()));
}

/// A new frame of the title bar costs energy every second.
#[gpui_kit::test]
fn a_sample_does_not_draw_the_title_bar_again(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let title_bar = workspace.read_with(cx, |workspace, _| workspace.title_bar.clone());
    let changes = Rc::new(Cell::new(0));
    let _observation = cx.update(|_, cx| {
        let changes = changes.clone();
        cx.observe(&title_bar, move |_, _| changes.set(changes.get() + 1))
    });
    let monitor = workspace.read_with(cx, |workspace, _| workspace.monitor.clone());
    for second in SECONDS..SECONDS + 3 {
        monitor.update(cx, |monitor, cx| {
            monitor.record(fixtures::snapshot(second), cx);
        });
        cx.run_until_parked();
    }
    assert_eq!(changes.get(), 0);
    cx.simulate_keystrokes("space");
    assert_eq!(changes.get(), 1);
}

#[gpui_kit::test]
fn the_charts_move_between_two_samples_until_the_pause(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let requests_frames = |cx: &mut VisualTestContext| {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx) > 0)
    };
    // The tab bar measures its tabs one time after the first frame.
    requests_frames(cx);
    assert!(!requests_frames(cx));

    let monitor = workspace.read_with(cx, |workspace, _| workspace.monitor.clone());
    monitor.update(cx, |monitor, cx| {
        let settings = Settings {
            motion: ChartMotion::UpTo60Frames,
            ..Settings::default()
        };
        monitor.change_settings(settings, cx);
    });
    assert!(requests_frames(cx));
    assert!(requests_frames(cx));

    cx.simulate_keystrokes("space");
    requests_frames(cx);
    assert!(!requests_frames(cx));
    cx.simulate_keystrokes("space");
    assert!(requests_frames(cx));
}

#[gpui_kit::test]
fn a_border_moves_with_the_pointer(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let panels = |cx: &VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            workspace.monitor.read(cx).settings().panels
        })
    };
    let border = Layout::new(PREFERRED_SIZE, panels(cx))
        .divider(Divider::CpuAndGpu)
        .center();
    let target = border - point(px(120.), px(30.));
    cx.simulate_mouse_down(border, MouseButton::Left, Modifiers::default());
    // GPUI starts the drag after a short distance.
    for share in [0.1, 0.5, 1.] {
        let position = border + (target - border) * share;
        cx.simulate_mouse_move(position, MouseButton::Left, Modifiers::default());
    }
    cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::default());
    let cpu = Layout::new(PREFERRED_SIZE, panels(cx)).panel(Resource::Cpu);
    assert!((cpu.width - target.x).abs() < px(0.1));

    // A double click returns the border to its default position.
    let event = |click_count| MouseDownEvent {
        position: target,
        button: MouseButton::Left,
        click_count,
        ..MouseDownEvent::default()
    };
    cx.simulate_event(event(2));
    cx.simulate_event(MouseUpEvent {
        position: target,
        button: MouseButton::Left,
        click_count: 2,
        ..MouseUpEvent::default()
    });
    assert_eq!(panels(cx), Arrangement::default());
}

/// Settings without a default value in either section.
fn changed_settings() -> Settings {
    Settings {
        interval: UpdateInterval::FiveSeconds,
        motion: ChartMotion::UpTo60Frames,
        lines: LineShape::Curved,
        alerts: AlertSettings {
            switches: [false; Condition::ALL.len()],
            cpu: CpuThreshold::Low,
            gpu: GpuThreshold::Low,
            busy_time: BusyTime::FiveSeconds,
            volume: VolumeThreshold::FivePercent,
            battery: BatteryThreshold::FifteenPercent,
        },
        panels: Arrangement::default().with(Divider::TopRow, Some(0.5)),
    }
}

#[gpui_kit::test]
fn the_reset_of_the_panels_keeps_the_settings(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let monitor = workspace.read_with(cx, |workspace, _| workspace.monitor.clone());
    let changed = changed_settings();
    monitor.update(cx, |monitor, cx| monitor.change_settings(changed, cx));
    cx.dispatch_action(actions::ResetPanels);
    let expected = Settings {
        panels: Arrangement::default(),
        ..changed
    };
    assert_eq!(
        monitor.read_with(cx, |monitor, _| monitor.settings()),
        expected
    );
}

#[gpui_kit::test]
fn the_reset_restores_only_the_visible_section(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let monitor = workspace.read_with(cx, |workspace, _| workspace.monitor.clone());
    let settings = |cx: &VisualTestContext| monitor.read_with(cx, |monitor, _| monitor.settings());
    let changed = changed_settings();
    let item = show_login_item(FakeLoginItem::new(Status::On), &workspace, cx);

    monitor.update(cx, |monitor, cx| monitor.change_settings(changed, cx));
    click_section(SettingsSection::Alerts, cx);
    cx.dispatch_action(actions::RestoreDefaults);
    let expected = Settings {
        alerts: AlertSettings::default(),
        ..changed
    };
    assert_eq!(settings(cx), expected);
    assert_eq!(item.status(), Status::On);

    monitor.update(cx, |monitor, cx| monitor.change_settings(changed, cx));
    click_section(SettingsSection::General, cx);
    cx.dispatch_action(actions::RestoreDefaults);
    let expected = Settings {
        alerts: changed.alerts,
        ..Settings::default()
    };
    assert_eq!(settings(cx), expected);
    assert_eq!(item.status(), Status::Off);
}

#[gpui_kit::test]
fn a_click_changes_a_setting(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("cmd-,");
    click_option("Update interval", "0.5 s", cx);
    let settings = workspace.read_with(cx, |workspace, cx| workspace.monitor.read(cx).settings());
    assert_eq!(settings.interval, UpdateInterval::HalfSecond);
}

/// Clicks an option of a setting.
fn click_option(setting: &'static str, option: &'static str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.within(setting).click(option, cx);
    });
    cx.run_until_parked();
}

/// Clicks a control that the window contains only once.
fn click(control: &'static str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(control, cx);
    });
    cx.run_until_parked();
}

/// Shows a section of the settings.
fn click_section(section: SettingsSection, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.within("Section").click(section as usize, cx);
    });
    cx.run_until_parked();
}

/// Shows the settings of the alerts.
fn show_alert_settings(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("cmd-,");
    click_section(SettingsSection::Alerts, cx);
    let section = workspace.read_with(cx, |workspace, cx| workspace.title_bar.read(cx).section);
    assert_eq!(section, SettingsSection::Alerts);
}

#[gpui_kit::test]
fn a_click_changes_the_settings_of_the_alerts(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    show_alert_settings(&workspace, cx);
    let alerts = |cx: &VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            workspace.monitor.read(cx).settings().alerts
        })
    };
    for condition in Condition::ALL {
        assert!(alerts(cx).is_on(condition));
        click(condition.label(), cx);
        assert!(!alerts(cx).is_on(condition), "{condition:?}");
        click(condition.label(), cx);
        assert!(alerts(cx).is_on(condition), "{condition:?}");
    }
    assert_eq!(alerts(cx), AlertSettings::default());

    for (setting, option) in [
        ("CPU threshold", "70%"),
        ("GPU threshold", "70%"),
        ("Busy time", "5 s"),
        ("Available space", "5%"),
        ("Remaining charge", "15%"),
    ] {
        click_option(setting, option, cx);
    }
    let expected = AlertSettings {
        cpu: CpuThreshold::Low,
        gpu: GpuThreshold::Low,
        busy_time: BusyTime::FiveSeconds,
        volume: VolumeThreshold::FivePercent,
        battery: BatteryThreshold::FifteenPercent,
        ..AlertSettings::default()
    };
    assert_eq!(alerts(cx), expected);

    cx.dispatch_action(actions::RestoreDefaults);
    assert_eq!(alerts(cx), AlertSettings::default());
}

#[gpui_kit::test]
fn the_settings_fit_into_the_smallest_window(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_resize(MIN_SIZE);
    show_alert_settings(&workspace, cx);
    let settings = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.find("settings").bounds()
        })
    };
    let alerts = settings(cx);
    assert!(alerts.bottom() < MIN_SIZE.height, "{alerts:?}");
    click_section(SettingsSection::General, cx);
    let general = settings(cx);
    assert!(general.bottom() < MIN_SIZE.height, "{general:?}");
}

/// Replaces the login item of the app, and shows the settings.
fn show_login_item(
    item: FakeLoginItem,
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Rc<FakeLoginItem> {
    let item = Rc::new(item);
    workspace.update(cx, |workspace, cx| {
        let item = item.clone();
        workspace
            .title_bar
            .update(cx, |title_bar, _| title_bar.login_item = item);
    });
    cx.simulate_keystrokes("cmd-,");
    item
}

fn login_status(workspace: &Entity<Workspace>, cx: &VisualTestContext) -> Status {
    workspace.read_with(cx, |workspace, cx| {
        workspace.title_bar.read(cx).login_status
    })
}

#[gpui_kit::test]
fn a_click_changes_the_login_item(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let item = show_login_item(FakeLoginItem::default(), &workspace, cx);

    click(LOGIN_ITEM_NAME, cx);
    assert_eq!(login_status(&workspace, cx), Status::On);

    click(LOGIN_ITEM_NAME, cx);
    assert_eq!(login_status(&workspace, cx), Status::Off);
    assert_eq!(*item.calls.borrow(), ["register", "unregister"]);
}

#[gpui_kit::test]
fn the_settings_show_why_the_login_item_did_not_change(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let item = FakeLoginItem {
        error: Some("Operation not permitted"),
        ..FakeLoginItem::default()
    };
    show_login_item(item, &workspace, cx);
    let error = |cx: &VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            workspace.title_bar.read(cx).login_error.clone()
        })
    };

    click(LOGIN_ITEM_NAME, cx);
    assert_eq!(error(cx).as_deref(), Some("Operation not permitted"));
    assert_eq!(login_status(&workspace, cx), Status::Off);

    cx.simulate_keystrokes("cmd-, cmd-,");
    assert_eq!(error(cx), None);
}

#[gpui_kit::test]
fn the_settings_follow_the_system_settings(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let item = show_login_item(FakeLoginItem::new(Status::On), &workspace, cx);
    assert_eq!(login_status(&workspace, cx), Status::On);

    cx.deactivate_window();
    item.status.set(Status::Blocked);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert_eq!(login_status(&workspace, cx), Status::Blocked);
}

#[gpui_kit::test]
fn the_reset_removes_the_login_item(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let item = show_login_item(FakeLoginItem::new(Status::On), &workspace, cx);

    cx.dispatch_action(actions::ResetPanels);
    assert_eq!(item.status(), Status::On);

    cx.dispatch_action(actions::RestoreDefaults);
    assert_eq!(item.status(), Status::Off);
    assert_eq!(login_status(&workspace, cx), Status::Off);
}

#[gpui_kit::test]
fn a_second_click_removes_the_selection(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    // The first row is below the toolbar and the header of the table.
    let layout = Layout::new(PREFERRED_SIZE, Arrangement::default());
    let row = point(
        layout.column_width() + px(60.),
        TITLE_BAR_HEIGHT + layout.top_height() + TITLE_BAND_HEIGHT + px(24. + 12.),
    );
    cx.simulate_click(row, Modifiers::default());
    assert!(selected_pid(&workspace, cx).is_some());
    cx.simulate_click(row, Modifiers::default());
    assert_eq!(selected_pid(&workspace, cx), None);
}

#[gpui_kit::test]
fn the_details_have_a_chart_for_each_measurement(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("down");
    let columns: Vec<Column> = workspace.read_with(cx, |workspace, cx| {
        let table = workspace.process_table.read(cx);
        let recent_use = &table.inspector.read(cx).recent_use;
        recent_use.iter().map(|&(column, _)| column).collect()
    });
    assert_eq!(columns, Column::MEASUREMENTS);
}

#[gpui_kit::test]
fn the_details_have_a_close_button(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("down");
    assert!(selected_pid(&workspace, cx).is_some());
    // The button is in the upper right corner of the details.
    let top = TITLE_BAR_HEIGHT + Layout::new(PREFERRED_SIZE, Arrangement::default()).top_height();
    let button = point(PREFERRED_SIZE.width - px(28.), top + TITLE_BAND_HEIGHT / 2.);
    cx.simulate_click(button, Modifiers::default());
    assert_eq!(selected_pid(&workspace, cx), None);
    cx.update(|window, cx| assert!(workspace.focus_handle(cx).is_focused(window)));
}

#[gpui_kit::test]
fn a_click_on_the_details_leaves_the_filter(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("down cmd-f");
    let is_table_focused = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| workspace.focus_handle(cx).is_focused(window))
    };
    assert!(!is_table_focused(cx));
    let corner = point(PREFERRED_SIZE.width, PREFERRED_SIZE.height);
    cx.simulate_click(corner - point(px(20.), px(20.)), Modifiers::default());
    assert!(is_table_focused(cx));
    assert!(selected_pid(&workspace, cx).is_some());
}

#[gpui_kit::test]
fn the_selection_follows_the_process(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("down down");
    let selected = selected_pid(&workspace, cx);
    assert!(selected.is_some());
    cx.simulate_keystrokes("cmd-2");
    assert_eq!(selected_pid(&workspace, cx), selected);
}

#[gpui_kit::test]
fn the_tree_hides_and_shows_children(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("cmd-t down");
    let all = names(&workspace, cx);
    assert_eq!(all[..2], ["swift-build", "clang"]);
    cx.simulate_keystrokes("alt-left");
    assert_eq!(names(&workspace, cx).len(), all.len() - 3);
    cx.simulate_keystrokes("alt-right");
    assert_eq!(names(&workspace, cx), all);
}

#[gpui_kit::test]
fn ending_a_process_needs_a_confirmation(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    cx.simulate_keystrokes("cmd-backspace");
    assert!(!cx.has_pending_prompt(), "nothing is selected");

    cx.simulate_keystrokes("down cmd-backspace");
    let (title, _) = cx.pending_prompt().unwrap();
    assert_eq!(title, "Quit “clang”?");
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());

    // The recorded process does not exist, so the attempt fails.
    cx.simulate_keystrokes("alt-cmd-backspace");
    cx.simulate_prompt_answer("Force Quit");
    cx.run_until_parked();
    let (title, _) = cx.pending_prompt().unwrap();
    assert_eq!(title, "“clang” did not quit");
}

#[gpui_kit::test]
fn the_filter_can_hide_the_process_that_ends(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("down cmd-f");
    cx.simulate_input("rustc");
    assert!(!names(&workspace, cx).contains(&"clang".to_owned()));
    cx.dispatch_action(actions::QuitProcess);
    let (title, _) = cx.pending_prompt().unwrap();
    assert_eq!(title, "Quit “clang”?");
}

#[gpui_kit::test]
fn nobody_can_end_the_kernel(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let kernel = fixtures::process(0, 0, "kernel_task", None);
    workspace.update(cx, |workspace, cx| {
        workspace.monitor.update(cx, |monitor, cx| {
            let mut snapshot = fixtures::snapshot(SECONDS);
            snapshot.processes = vec![kernel];
            monitor.record(snapshot, cx);
        });
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("down");
    assert_eq!(selected_pid(&workspace, cx), Some(0));
    cx.simulate_keystrokes("cmd-backspace alt-cmd-backspace");
    assert!(!cx.has_pending_prompt());
}

#[gpui_kit::test]
fn zoom_commands_change_the_time_range(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let range = |cx: &VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| workspace.monitor.read(cx).range())
    };
    cx.simulate_keystrokes("cmd--");
    assert_eq!(range(cx), TimeRange::FifteenMinutes);
    cx.simulate_keystrokes("cmd-= cmd-= cmd-=");
    assert_eq!(range(cx), TimeRange::OneMinute);
}

#[gpui_kit::test]
fn the_path_appears_only_in_a_wide_window(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let has_path = |width: f32, cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            let table = workspace.process_table.read(cx);
            table.visible_columns(px(width)).contains(&Column::Path)
        })
    };
    assert!(!has_path(860., cx));
    assert!(has_path(1_600., cx));
}

#[gpui_kit::test]
fn the_preferred_window_shows_a_chart_for_each_measurement(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_resize(PREFERRED_SIZE);
    cx.run_until_parked();
    for column in Column::MEASUREMENTS {
        assert!(column_width(&workspace, column, cx).is_some(), "{column:?}");
    }
    workspace.read_with(cx, |workspace, cx| {
        assert!(workspace.process_table.read(cx).shows_charts);
    });
    // The name needs the space more than the charts do.
    cx.simulate_resize(MIN_SIZE);
    cx.simulate_keystrokes("down");
    workspace.read_with(cx, |workspace, cx| {
        assert!(!workspace.process_table.read(cx).shows_charts);
    });
}

#[gpui_kit::test]
fn the_smallest_window_accepts_every_command(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_resize(MIN_SIZE);
    cx.simulate_keystrokes("cmd-5 down shift-cmd-a space");
    assert_eq!(sort_column(&workspace, cx), Column::Disk);
    assert!(selected_pid(&workspace, cx).is_some());
    assert!(pinned_time(&workspace, cx).is_some());
}

#[gpui_kit::test]
fn the_names_stay_readable_next_to_the_details(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_resize(MIN_SIZE);
    cx.simulate_keystrokes("down");
    for (key, column) in (1..).zip(Column::MEASUREMENTS) {
        cx.simulate_keystrokes(&format!("cmd-{key}"));
        let name = column_width(&workspace, Column::Name, cx).unwrap();
        assert!(name > px(60.), "{column:?}: {name:?}");
    }
}

#[gpui_kit::test]
fn the_columns_fill_the_table(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    for size in [MIN_SIZE, PREFERRED_SIZE, size(px(3_840.), px(2_130.))] {
        cx.simulate_resize(size);
        cx.run_until_parked();
        let rows = cx.debug_bounds("process-rows").unwrap();
        let columns = workspace.read_with(cx, |workspace, cx| {
            let columns = &workspace.process_table.read(cx).columns;
            columns
                .iter()
                .fold(px(0.), |sum, placement| sum + placement.width)
        });
        let difference = rows.size.width - PANEL_PADDING * 2. - columns;
        // GPUI rounds the width of the table to device pixels.
        assert!(difference.abs() < px(0.5), "{size:?}: {difference:?}");
    }
}

/// Returns the width of `column` in the process table if it is visible.
fn column_width(
    workspace: &Entity<Workspace>,
    column: Column,
    cx: &VisualTestContext,
) -> Option<Pixels> {
    workspace.read_with(cx, |workspace, cx| {
        let columns = &workspace.process_table.read(cx).columns;
        let placement = columns.iter().find(|placement| placement.column == column);
        placement.map(|placement| placement.width)
    })
}

#[gpui_kit::test]
fn the_about_command_shows_the_version(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    cx.dispatch_action(actions::About);
    let (title, _) = cx.pending_prompt().unwrap();
    assert_eq!(title, format!("Eagle Eye {VERSION}"));
}

/// A window without the views of the main window.
struct OtherWindow {
    focus_handle: FocusHandle,
}

impl OtherWindow {
    fn open(cx: &mut TestAppContext) -> WindowHandle<Self> {
        let window = cx.add_window(|window, cx| {
            let focus_handle = cx.focus_handle();
            focus_handle.focus(window, cx);
            Self { focus_handle }
        });
        cx.run_until_parked();
        window
    }
}

impl Render for OtherWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window_root(cx.theme()).track_focus(&self.focus_handle)
    }
}

#[gpui_kit::test]
fn every_window_has_the_window_commands(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    let main = cx.windows()[0];
    let other = OtherWindow::open(cx);
    other
        .update(cx, |_, window, cx| {
            assert!(window.is_action_available(&actions::About, cx));
            assert!(window.is_action_available(&actions::CloseWindow, cx));
            assert!(window.is_action_available(&actions::Minimize, cx));
            assert!(window.is_action_available(&actions::Zoom, cx));
            assert!(!window.is_action_available(&actions::SortBy(Column::Cpu), cx));
        })
        .unwrap();

    cx.cx.simulate_keystrokes(other.into(), "cmd-w");
    assert_eq!(cx.windows(), [main]);
}

#[gpui_kit::test]
fn another_window_shows_the_settings_in_the_main_window(cx: &mut TestAppContext) {
    cx.update(crate::handle_commands_of_every_window);
    let (workspace, cx) = open(cx);
    let main = cx.windows()[0];
    let other = OtherWindow::open(cx);
    // The second command must not hide the settings.
    for _ in 0..2 {
        cx.update_window(other.into(), |_, window, _| window.activate_window())
            .unwrap();
        cx.run_until_parked();
        cx.cx.simulate_keystrokes(other.into(), "cmd-,");
        assert_eq!(cx.cx.update(|cx| cx.active_window()), Some(main));
        workspace.read_with(cx, |workspace, cx| {
            assert_eq!(
                workspace.title_bar.read(cx).popover,
                Some(Popover::Settings)
            );
        });
    }
}

/// Returns whether the menu item of a command is available. macOS dims an item
/// without a handler.
fn is_available(action: &dyn gpui_kit::Action, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| window.is_action_available(action, cx))
}

#[gpui_kit::test]
fn only_a_paused_window_can_return_to_live_data(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    assert!(!is_available(&actions::ReturnToLive, cx));
    cx.simulate_keystrokes("space");
    assert!(is_available(&actions::ReturnToLive, cx));
    cx.simulate_keystrokes("cmd-l");
    assert!(!is_available(&actions::ReturnToLive, cx));
}

#[gpui_kit::test]
fn the_time_range_changes_only_up_to_its_limits(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    for (range, can_be_shorter, can_be_longer) in [
        (TimeRange::ALL[0], false, true),
        (TimeRange::ALL[1], true, true),
        (TimeRange::ALL[TimeRange::ALL.len() - 1], true, false),
    ] {
        workspace.update(cx, |workspace, cx| {
            let monitor = &workspace.monitor;
            monitor.update(cx, |monitor, cx| monitor.set_range(range, cx));
        });
        let can_change = (
            is_available(&actions::ShorterRange, cx),
            is_available(&actions::LongerRange, cx),
        );
        assert_eq!(can_change, (can_be_shorter, can_be_longer), "{range:?}");
    }
}

#[gpui_kit::test]
fn a_window_that_fills_the_screen_cannot_be_reset(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    assert!(is_available(&actions::ResetWindow, cx));
    cx.update(|window, _| window.toggle_fullscreen());
    assert!(!is_available(&actions::ResetWindow, cx));
    cx.update(|window, _| window.toggle_fullscreen());
    assert!(is_available(&actions::ResetWindow, cx));
}

/// macOS plays the alert sound if a key belongs to a dimmed menu item.
#[gpui_kit::test]
fn keys_without_a_modifier_always_have_a_handler(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    for is_paused in [false, true] {
        assert!(is_available(&actions::TogglePause, cx), "{is_paused}");
        assert!(is_available(&actions::StepBack, cx), "{is_paused}");
        assert!(is_available(&actions::StepForward, cx), "{is_paused}");
        cx.simulate_keystrokes("space");
    }
}

#[gpui_kit::test]
fn a_value_that_looks_like_zero_is_faint(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    workspace.read_with(cx, |workspace, cx| {
        let table = workspace.process_table.read(cx);
        let color = |cpu| {
            let mut row = table.rows[0].clone();
            row.process.usage.as_mut().unwrap().cpu_percent = cpu;
            table.cell(Column::Cpu, &row, cx).color
        };
        assert_eq!(color(0.), cx.theme().faint());
        assert_eq!(color(0.04), cx.theme().faint());
        assert_eq!(color(0.06), cx.theme().foreground);
    });

    cx.simulate_keystrokes("down");
    workspace.read_with(cx, |workspace, cx| {
        let table = workspace.process_table.read(cx);
        let mut row = table.rows[0].clone();
        row.process.usage = None;
        let cell = table.cell(Column::Cpu, &row, cx);
        assert_eq!(
            cell.color,
            cx.theme().muted_foreground,
            "the row is selected"
        );
    });
}

#[gpui_kit::test]
fn the_areas_below_the_top_row_share_the_title_line(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    cx.simulate_keystrokes("down");
    for (width, height) in [
        (960., 640.),
        (1_440., 900.),
        (1_920., 1_050.),
        (2_560., 1_410.),
        (3_840., 2_130.),
    ] {
        let window = size(px(width), px(height));
        cx.simulate_resize(window);
        cx.run_until_parked();
        let top_height = Layout::new(window, Arrangement::default()).top_height();
        let title_line = TITLE_BAR_HEIGHT + top_height + TITLE_BAND_HEIGHT / 2.;
        for title in [
            "Memory-title",
            "process-table-title",
            "process-details-title",
        ] {
            let center = cx.debug_bounds(title).unwrap().center().y;
            assert!((center - title_line).abs() < px(1.), "{title}: {center}");
        }
    }
}

#[gpui_kit::test]
fn the_filter_stays_inside_a_narrow_table(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    cx.simulate_resize(MIN_SIZE);
    cx.simulate_keystrokes("down");
    let rows = cx.debug_bounds("process-rows").unwrap();
    let filter = cx.debug_bounds("process-filter").unwrap();
    let difference = rows.right() - PANEL_PADDING - filter.right();
    assert!(difference.abs() < px(1.), "{filter:?}");
}

#[gpui_kit::test]
fn every_chart_stays_readable_in_the_smallest_panels(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let monitor = workspace.read_with(cx, |workspace, _| workspace.monitor.clone());
    let smallest = Divider::ALL
        .into_iter()
        .fold(Arrangement::default(), |panels, divider| {
            panels.with(divider, Some(0.))
        });
    monitor.update(cx, |monitor, cx| {
        let settings = Settings {
            panels: smallest,
            ..Settings::default()
        };
        monitor.change_settings(settings, cx);
    });
    for size in [MIN_SIZE, PREFERRED_SIZE] {
        cx.simulate_resize(size);
        cx.run_until_parked();
        for (index, resource) in Resource::ALL.into_iter().enumerate() {
            let height = workspace.read_with(cx, |workspace, cx| {
                let readings = &workspace.panels[index].read(cx).readings;
                readings.read(cx).chart_space.size.height
            });
            assert!(height >= px(16.), "{resource:?} at {size:?}: {height}");
        }
    }
}

#[gpui_kit::test]
fn every_chart_is_wider_than_high(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    for size in [
        MIN_SIZE,
        PREFERRED_SIZE,
        size(px(1_920.), px(1_050.)),
        size(px(2_560.), px(1_410.)),
        size(px(3_840.), px(2_130.)),
    ] {
        cx.simulate_resize(size);
        cx.run_until_parked();
        for index in 0..Resource::ALL.len() {
            let chart = workspace.read_with(cx, |workspace, cx| {
                let readings = &workspace.panels[index].read(cx).readings;
                readings.read(cx).chart_space.size
            });
            let resource = Resource::ALL[index];
            assert!(
                chart.width > chart.height * 1.25,
                "{resource:?} at {size:?}: {chart:?}"
            );
        }
    }
}

/// A folder that exists only during a test.
struct TemporaryFolder(PathBuf);

impl TemporaryFolder {
    fn new(name: &str) -> Self {
        let name = format!("eagle-eye-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir(&folder).unwrap();
        Self(folder)
    }

    fn file(&self) -> PathBuf {
        self.0.join("history.csv")
    }

    /// Returns the names of all files, including the hidden ones.
    fn names(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.0).unwrap();
        entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }
}

impl Drop for TemporaryFolder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

#[gpui_kit::test]
fn the_export_saves_the_recorded_samples(cx: &mut TestAppContext) {
    let folder = TemporaryFolder::new("export");
    let (workspace, cx) = open(cx);
    // A pause does not limit the export.
    cx.simulate_keystrokes("space left");
    cx.dispatch_action(actions::ExportHistory);
    assert!(!is_available(&actions::ExportHistory, cx), "one dialog");

    // The file contains the samples until the command.
    workspace.update(cx, |workspace, cx| {
        workspace.monitor.update(cx, |monitor, cx| {
            monitor.record(fixtures::snapshot(SECONDS), cx);
        });
    });
    cx.simulate_new_path_selection(|_| Some(folder.file()));
    cx.run_until_parked();
    let csv = fs::read_to_string(folder.file()).unwrap();
    assert_eq!(csv.lines().count(), SECONDS as usize + 1);
    assert!(csv.starts_with("time,cpu_percent,"));
    assert!(!cx.has_pending_prompt());
    assert!(is_available(&actions::ExportHistory, cx));
}

#[gpui_kit::test]
fn the_export_of_a_process_needs_a_selection(cx: &mut TestAppContext) {
    let folder = TemporaryFolder::new("process-export");
    let (_, cx) = open(cx);
    assert!(!is_available(&actions::ExportProcessHistory, cx));
    cx.simulate_keystrokes("down");
    assert!(is_available(&actions::ExportProcessHistory, cx));

    cx.dispatch_action(actions::ExportProcessHistory);
    cx.simulate_new_path_selection(|_| Some(folder.file()));
    cx.run_until_parked();
    let csv = fs::read_to_string(folder.file()).unwrap();
    assert_eq!(csv.lines().count(), SECONDS as usize + 1);
    assert!(csv.starts_with("time,cpu_percent_of_one_core,"));
}

#[gpui_kit::test]
fn a_cancelled_export_saves_nothing(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    cx.dispatch_action(actions::ExportHistory);
    cx.simulate_new_path_selection(|_| None);
    assert!(is_available(&actions::ExportHistory, cx));
    assert!(!cx.has_pending_prompt());
}

#[gpui_kit::test]
fn a_failed_export_shows_the_reason(cx: &mut TestAppContext) {
    let folder = TemporaryFolder::new("failed-export");
    let (_, cx) = open(cx);
    cx.dispatch_action(actions::ExportHistory);
    cx.simulate_new_path_selection(|_| Some(folder.0.join("missing").join("history.csv")));
    cx.run_until_parked();
    let (title, detail) = cx.pending_prompt().unwrap();
    assert_eq!(title, "Eagle Eye did not save the history");
    assert!(detail.contains("No such file or directory"), "{detail}");
    assert!(is_available(&actions::ExportHistory, cx));
}

#[test]
fn a_failed_export_keeps_the_existing_file() {
    let folder = TemporaryFolder::new("interrupted-export");
    fs::write(folder.file(), "earlier").unwrap();
    let result = replace(&folder.file(), |target| {
        target.write_all(b"incomplete")?;
        Err(io::ErrorKind::StorageFull.into())
    });
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::StorageFull);
    assert_eq!(fs::read_to_string(folder.file()).unwrap(), "earlier");
    assert_eq!(folder.names(), ["history.csv"]);
}

#[test]
fn an_export_that_cannot_replace_the_target_leaves_no_file() {
    let folder = TemporaryFolder::new("blocked-export");
    // A file cannot replace a folder.
    fs::create_dir(folder.file()).unwrap();
    replace(&folder.file(), |target| target.write_all(b"new")).unwrap_err();
    assert!(folder.file().is_dir());
    assert_eq!(folder.names(), ["history.csv"]);
}

#[test]
fn an_export_replaces_the_existing_file() {
    let folder = TemporaryFolder::new("repeated-export");
    fs::write(folder.file(), "an earlier and longer text").unwrap();
    replace(&folder.file(), |target| target.write_all(b"new")).unwrap();
    assert_eq!(fs::read_to_string(folder.file()).unwrap(), "new");
    assert_eq!(folder.names(), ["history.csv"]);
}

#[gpui_kit::test]
fn an_empty_history_cannot_be_exported(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let monitor = cx.new(|_| Monitor::with_recording(fixtures::host(), []));
    workspace.update(cx, |workspace, cx| {
        workspace.monitor = monitor;
        cx.notify();
    });
    assert!(!is_available(&actions::ExportHistory, cx));
}
