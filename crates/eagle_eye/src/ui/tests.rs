//! Tests of the window as a whole.

use gpui::{
    AppContext as _, Entity, KeyUpEvent, Keystroke, Modifiers, MouseButton, TestAppContext,
    VisualTestContext, point, px, size,
};

use super::Workspace;
use crate::{
    actions, fixtures,
    history::Millis,
    monitor::Monitor,
    resource::{Resource, TimeRange},
    theme::Theme,
};

const SECONDS: u64 = 600;

fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    cx.update(|cx| {
        cx.set_global(Theme::dark());
        actions::init(cx);
    });
    let (workspace, cx) = cx.add_window_view(|window, cx| {
        let monitor = cx.new(|_| {
            Monitor::with_recording(fixtures::host(), (0..SECONDS).map(fixtures::snapshot))
        });
        Workspace::new(monitor, window, cx)
    });
    cx.simulate_resize(size(px(1_240.), px(840.)));
    cx.run_until_parked();
    (workspace, cx)
}

fn focus(workspace: &Entity<Workspace>, cx: &VisualTestContext) -> Resource {
    workspace.read_with(cx, |workspace, cx| workspace.monitor.read(cx).focus())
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
        workspace.process_table.read(cx).selected.map(|id| id.pid)
    })
}

#[gpui::test]
fn a_focus_change_also_sorts_the_processes(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    assert_eq!(names(&workspace, cx)[0], "clang");
    cx.simulate_keystrokes("cmd-2");
    assert_eq!(focus(&workspace, cx), Resource::Memory);
    assert_eq!(names(&workspace, cx)[0], "Final Cut Pro");

    // No column measures the network, so the order stays the same.
    cx.simulate_keystrokes("cmd-4");
    assert_eq!(focus(&workspace, cx), Resource::Network);
    assert_eq!(names(&workspace, cx)[0], "Final Cut Pro");
}

#[gpui::test]
fn a_click_on_the_sidebar_changes_the_focus(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_click(point(px(100.), px(180.)), Modifiers::default());
    assert_eq!(focus(&workspace, cx), Resource::Memory);
}

#[gpui::test]
fn a_click_on_the_chart_pins_the_moment(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    let latest = latest_time(&workspace, cx);
    cx.simulate_click(point(px(579.), px(220.)), Modifiers::default());
    let pinned = pinned_time(&workspace, cx).unwrap();
    // The pointer is in the middle of a chart that shows five minutes.
    assert!((latest - pinned - 150_000).abs() < 5_000, "{pinned}");

    cx.simulate_mouse_down(
        point(px(579.), px(220.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(
        point(px(300.), px(220.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_up(
        point(px(300.), px(220.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert!(pinned_time(&workspace, cx).unwrap() < pinned - 60_000);
}

#[gpui::test]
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

#[gpui::test]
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

#[gpui::test]
fn space_activates_a_focused_button(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    assert_eq!(names(&workspace, cx)[0], "clang");
    // The button that shows the tree is the first control of the table.
    cx.simulate_keystrokes("tab space");
    // GPUI reports the click when the key goes up.
    cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("space").unwrap(),
    });
    assert_eq!(names(&workspace, cx)[0], "Xcode");
    assert_eq!(pinned_time(&workspace, cx), None, "Space must not pause");
}

#[gpui::test]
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

#[gpui::test]
fn the_selection_follows_the_process(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("down down");
    let selected = selected_pid(&workspace, cx);
    assert!(selected.is_some());
    cx.simulate_keystrokes("cmd-2");
    assert_eq!(selected_pid(&workspace, cx), selected);
}

#[gpui::test]
fn the_tree_hides_and_shows_children(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_keystrokes("cmd-t down");
    let all = names(&workspace, cx);
    assert_eq!(all[..2], ["Xcode", "clang"]);
    cx.simulate_keystrokes("alt-left");
    assert_eq!(names(&workspace, cx).len(), all.len() - 3);
    cx.simulate_keystrokes("alt-right");
    assert_eq!(names(&workspace, cx), all);
}

#[gpui::test]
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

#[gpui::test]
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

#[gpui::test]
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

#[gpui::test]
fn the_smallest_window_shows_every_resource(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx);
    cx.simulate_resize(size(px(920.), px(640.)));
    for (key, resource) in (1..).zip(Resource::ALL) {
        cx.simulate_keystrokes(&format!("cmd-{key} down"));
        assert_eq!(focus(&workspace, cx), resource);
    }
}

#[gpui::test]
fn the_about_command_shows_the_version(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    cx.dispatch_action(actions::About);
    let (title, _) = cx.pending_prompt().unwrap();
    assert!(title.ends_with(env!("CARGO_PKG_VERSION")), "{title}");
}
