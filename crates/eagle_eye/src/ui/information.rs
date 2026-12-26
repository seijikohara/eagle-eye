//! The System Information window.

use gpui::{
    Action, AnyWindowHandle, App, ClipboardItem, Context, Div, FocusHandle, FontWeight, Global,
    IntoElement, KeyBinding, Pixels, Render, Role, ScrollHandle, Size, Stateful, Subscription,
    Task, TitlebarOptions, Window, WindowBounds, WindowOptions, div, point, prelude::*, px, size,
};

use crate::{
    actions,
    information::{Fact, Group, Information, Readings, Section},
    theme::{ActiveTheme as _, NUMERAL_FONT, Theme, follow_appearance, tabular_digits},
    ui::{
        components::{Button, PANEL_PADDING, window_root},
        text_input::Copy,
    },
    window_frame::fit,
};

const TITLE: &str = "System Information";
/// The key context of the window, in addition to the context of every window.
const KEY_CONTEXT: &str = "SystemInformation";

/// At this size, the window shows every fact about a MacBook with one external
/// display. With its title bar, it also fits a display of 1440 x 900 points.
pub const PREFERRED_SIZE: Size<Pixels> = size(px(880.), px(736.));
const MIN_SIZE: Size<Pixels> = size(px(400.), px(320.));
/// A narrower window shows the sections in one column.
const MIN_WIDTH_FOR_COLUMNS: Pixels = px(760.);
const LABEL_WIDTH: Pixels = px(130.);
/// GPUI aligns the lower edges of two texts. This space below the smaller text
/// puts both on the same baseline.
const DETAIL_BASELINE: Pixels = px(0.5);
/// The distance that an arrow key scrolls.
const SCROLL_STEP: Pixels = px(40.);

/// Reads the facts. Tests and images use synthetic facts.
pub type Read = fn(&App) -> Task<Readings>;

/// Scrolls the content of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Action)]
#[action(namespace = system_information, no_json)]
enum Scroll {
    LineUp,
    LineDown,
    PageUp,
    PageDown,
    Top,
    Bottom,
}

/// Binds the keys of the window. The keys that scroll are the usual keys of a
/// document that the user cannot edit.
pub fn init(cx: &mut App) {
    let window = Some(KEY_CONTEXT);
    // Space must reach a button that has the keyboard focus.
    let outside_controls = Some("SystemInformation && !Button");
    cx.bind_keys([
        KeyBinding::new("cmd-c", Copy, window),
        KeyBinding::new("up", Scroll::LineUp, window),
        KeyBinding::new("down", Scroll::LineDown, window),
        KeyBinding::new("pageup", Scroll::PageUp, window),
        KeyBinding::new("pagedown", Scroll::PageDown, window),
        KeyBinding::new("shift-space", Scroll::PageUp, outside_controls),
        KeyBinding::new("space", Scroll::PageDown, outside_controls),
        KeyBinding::new("home", Scroll::Top, window),
        KeyBinding::new("end", Scroll::Bottom, window),
        KeyBinding::new("cmd-up", Scroll::Top, window),
        KeyBinding::new("cmd-down", Scroll::Bottom, window),
    ]);
}

/// Prevents a second window while the first one opens.
#[derive(Default)]
struct Opening(Option<Task<()>>);

impl Global for Opening {}

/// Shows the window. If the window is already open, it moves to the front.
pub fn show(read: Read, cx: &mut App) {
    if let Some(window) = find(cx) {
        // The command can come from this window. GPUI cannot update the window
        // again before the command ends.
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, _| window.activate_window())
                .ok();
        });
        return;
    }
    let opening = &cx.default_global::<Opening>().0;
    if opening.as_ref().is_some_and(|task| !task.is_ready()) {
        return;
    }
    let window = cx.open_window(window_options(cx), move |window, cx| {
        cx.new(|cx| InformationWindow::new(read, window, cx))
    });
    let opening = cx.spawn(async move |_| {
        if let Err(error) = window.await {
            log::error!("Cannot open the window {TITLE:?}: {error:#}");
        }
    });
    cx.default_global::<Opening>().0 = Some(opening);
}

fn find(cx: &App) -> Option<AnyWindowHandle> {
    cx.windows()
        .into_iter()
        .find(|window| window.downcast::<InformationWindow>().is_some())
}

/// The window opens on the display of the active window.
fn window_options(cx: &App) -> WindowOptions {
    let display = cx.active_display().or_else(|| cx.primary_display());
    let size = display.as_ref().map_or(PREFERRED_SIZE, |display| {
        fit(PREFERRED_SIZE, display.visible_bounds().size)
    });
    let display_id = display.map(|display| display.id());
    WindowOptions {
        window_bounds: Some(WindowBounds::centered(display_id, size, cx)),
        display_id,
        window_min_size: Some(MIN_SIZE),
        titlebar: Some(TitlebarOptions {
            title: Some(TITLE.into()),
            ..TitlebarOptions::default()
        }),
        ..WindowOptions::default()
    }
}

/// The root view of the window.
///
/// It never uses the monitor, so it causes no work between two readings, and
/// the measurement stops when the main window closes.
#[derive(Debug)]
pub struct InformationWindow {
    read: Read,
    /// `None` until the first reading ends.
    information: Option<Information>,
    reading: Task<()>,
    scroll_handle: ScrollHandle,
    focus_handle: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl InformationWindow {
    pub fn new(read: Read, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        // The commands of the window need the keyboard focus.
        focus_handle.focus(window, cx);
        let subscriptions = [
            follow_appearance(window, cx),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.reload(cx);
                }
            }),
        ];
        let mut this = Self {
            read,
            information: None,
            reading: Task::ready(()),
            scroll_handle: ScrollHandle::new(),
            focus_handle,
            _subscriptions: subscriptions,
        };
        this.reload(cx);
        this
    }

    /// Reads the facts again. A new window also becomes active, so a request
    /// during a reading needs no second one.
    fn reload(&mut self, cx: &mut Context<Self>) {
        if !self.reading.is_ready() {
            return;
        }
        let readings = (self.read)(cx);
        self.reading = cx.spawn(async move |this, cx| {
            let information = Some(Information::new(&readings.await));
            this.update(cx, |this, cx| {
                if this.information != information {
                    this.information = information;
                    cx.notify();
                }
            })
            .ok();
        });
    }

    fn scroll(&mut self, scroll: &Scroll, _: &mut Window, cx: &mut Context<Self>) {
        let handle = &self.scroll_handle;
        let page = handle.bounds().size.height - SCROLL_STEP;
        let (offset, limit) = (handle.offset().y, -handle.max_offset().y);
        let offset = match scroll {
            Scroll::LineUp => offset + SCROLL_STEP,
            Scroll::LineDown => offset - SCROLL_STEP,
            Scroll::PageUp => offset + page,
            Scroll::PageDown => offset - page,
            Scroll::Top => px(0.),
            Scroll::Bottom => limit,
        };
        handle.set_offset(point(px(0.), offset.max(limit).min(px(0.))));
        cx.notify();
    }
}

impl Render for InformationWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let has_columns = window.viewport_size().width >= MIN_WIDTH_FOR_COLUMNS;
        let content = div()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::scroll))
            .size_full()
            .flex()
            .flex_col();
        window_root(theme).child(match &self.information {
            Some(information) => content
                .on_action(cx.listener(|this, _: &Copy, _, cx| {
                    if let Some(information) = &this.information {
                        cx.write_to_clipboard(ClipboardItem::new_string(information.to_string()));
                    }
                }))
                .child(render_header(information, theme))
                .child(
                    div()
                        .id("facts")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll_handle)
                        .child(render_columns(&information.columns, has_columns, theme)),
                ),
            None => content,
        })
    }
}

fn render_header(information: &Information, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_4()
        .px(PANEL_PADDING)
        .py_2p5()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .id("title")
                        .role(Role::Heading)
                        .aria_label(information.title.clone())
                        .font_family(NUMERAL_FONT)
                        .text_size(px(24.))
                        .child(information.title.clone()),
                )
                .child(
                    div()
                        .id("summary")
                        .role(Role::Label)
                        .aria_label(information.summary.clone())
                        .text_color(theme.text_muted)
                        .child(information.summary.clone()),
                ),
        )
        .child(Button::new("copy", "Copy").on_click(actions::dispatch(Copy)))
}

fn render_columns(columns: &[Vec<Section>; 2], has_columns: bool, theme: &Theme) -> Div {
    let [left, right] = columns;
    let column = |sections: &[Section]| {
        div()
            .flex_1()
            .min_w_0()
            .border_color(theme.border)
            .children(sections.iter().enumerate().map(|(index, section)| {
                render_section(section, theme).when(index > 0, |this| this.border_t_1())
            }))
    };
    div().flex().min_h_full().map(|this| {
        if has_columns {
            this.child(column(left).border_r_1()).child(column(right))
        } else {
            this.flex_col()
                .child(column(left).border_b_1())
                .child(column(right))
        }
    })
}

fn render_section(section: &Section, theme: &Theme) -> Stateful<Div> {
    div()
        .id(section.title)
        .role(Role::List)
        .aria_label(section.title)
        .flex()
        .flex_col()
        .gap_1p5()
        .px(PANEL_PADDING)
        .py_3()
        .border_color(theme.border)
        .child(div().font_weight(FontWeight::SEMIBOLD).child(section.title))
        .children(
            section
                .groups
                .iter()
                .enumerate()
                .map(|(index, group)| render_group(index, group, theme)),
        )
}

fn render_group(index: usize, group: &Group, theme: &Theme) -> Stateful<Div> {
    let facts = group.facts.iter().enumerate();
    div()
        .id(("group", index))
        .flex()
        .flex_col()
        .gap_1()
        .when(index > 0, |this| this.pt_1())
        .when_some(group.name.clone(), |this, name| {
            this.role(Role::Group).aria_label(name.clone()).child(name)
        })
        .children(facts.map(|(index, fact)| render_fact(index, fact, theme)))
}

fn render_fact(index: usize, fact: &Fact, theme: &Theme) -> Stateful<Div> {
    div()
        .id(("fact", index))
        .role(Role::ListItem)
        .aria_label(fact.to_string())
        .flex()
        .gap_3()
        .child(
            div()
                .flex_none()
                .w(LABEL_WIDTH)
                .text_color(theme.text_muted)
                .child(fact.label.clone()),
        )
        .child(
            // The detail moves to the next line if the first line is too short.
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap_x_2()
                .font_features(tabular_digits())
                .child(div().max_w_full().child(fact.value.clone()))
                .children(fact.detail.clone().map(|detail| {
                    div()
                        .max_w_full()
                        .pb(DETAIL_BASELINE)
                        .text_size(px(11.))
                        .text_color(theme.text_muted)
                        .child(detail)
                })),
        )
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gpui::{EmptyView, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext, WindowHandle};

    use super::*;
    use crate::{
        actions::{
            About, CloseWindow, Minimize, StepBack, StepForward, SystemInformation, TogglePause,
            ToggleSettings, Zoom,
        },
        fixtures,
    };

    /// Counts the readings.
    #[derive(Default)]
    struct ReadingCount(Cell<usize>);

    impl Global for ReadingCount {}

    fn read(cx: &App) -> Task<Readings> {
        let count = &cx.global::<ReadingCount>().0;
        count.set(count.get() + 1);
        Task::ready(fixtures::readings())
    }

    fn reading_count(cx: &mut TestAppContext) -> usize {
        cx.update(|cx| cx.global::<ReadingCount>().0.get())
    }

    fn init(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_global(Theme::dark());
            cx.set_global(ReadingCount::default());
            actions::init(cx);
            cx.on_action(|_: &SystemInformation, cx| show(read, cx));
        });
    }

    fn open(cx: &mut TestAppContext) -> WindowHandle<InformationWindow> {
        init(cx);
        cx.update(|cx| cx.dispatch_action(&SystemInformation));
        cx.run_until_parked();
        windows(cx)[0]
    }

    fn windows(cx: &TestAppContext) -> Vec<WindowHandle<InformationWindow>> {
        let windows = cx.windows();
        windows
            .iter()
            .filter_map(|window| window.downcast())
            .collect()
    }

    fn is_available(
        action: &dyn Action,
        window: WindowHandle<InformationWindow>,
        cx: &mut TestAppContext,
    ) -> bool {
        window
            .update(cx, |_, window, cx| window.is_action_available(action, cx))
            .unwrap()
    }

    fn activate(window: AnyWindowHandle, cx: &mut TestAppContext) {
        window
            .update(cx, |_, window, _| window.activate_window())
            .unwrap();
        cx.run_until_parked();
    }

    fn clipboard(cx: &TestAppContext) -> Option<String> {
        cx.read_from_clipboard()?.text()
    }

    #[gpui::test]
    fn the_command_opens_a_single_window(cx: &mut TestAppContext) {
        init(cx);
        // The second request arrives before the window exists.
        cx.update(|cx| {
            cx.dispatch_action(&SystemInformation);
            cx.dispatch_action(&SystemInformation);
        });
        cx.run_until_parked();
        let window = windows(cx)[0];
        cx.simulate_keystrokes(window.into(), "cmd-i");
        assert_eq!(windows(cx), [window]);

        cx.simulate_keystrokes(window.into(), "cmd-w");
        assert_eq!(windows(cx), []);
        let other = cx.add_window(|_, _| EmptyView);
        cx.simulate_keystrokes(other.into(), "cmd-i");
        assert_eq!(windows(cx).len(), 1);
    }

    #[gpui::test]
    fn the_command_moves_the_window_to_the_front(cx: &mut TestAppContext) {
        let information = open(cx);
        let other = cx.add_window(|_, _| EmptyView);
        activate(other.into(), cx);
        assert_eq!(cx.update(|cx| cx.active_window()), Some(other.into()));
        cx.simulate_keystrokes(other.into(), "cmd-i");
        assert_eq!(cx.update(|cx| cx.active_window()), Some(information.into()));
    }

    #[gpui::test]
    fn a_window_that_becomes_active_reads_the_facts_again(cx: &mut TestAppContext) {
        let window = open(cx);
        let count = reading_count(cx);
        let other = cx.add_window(|_, _| EmptyView);
        activate(other.into(), cx);
        assert_eq!(reading_count(cx), count);
        activate(window.into(), cx);
        assert_eq!(reading_count(cx), count + 1);
    }

    #[gpui::test]
    fn the_window_copies_every_fact(cx: &mut TestAppContext) {
        let window = open(cx);
        let expected = Information::new(&fixtures::readings()).to_string();
        cx.simulate_keystrokes(window.into(), "cmd-c");
        assert_eq!(clipboard(cx).as_ref(), Some(&expected));

        cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
        // The button is the only control. GPUI reports the click when the key
        // goes up.
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.simulate_keystrokes("tab space");
        cx.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse("space").unwrap(),
        });
        assert_eq!(clipboard(&cx), Some(expected));
    }

    #[gpui::test]
    fn the_menus_offer_only_commands_that_have_an_effect(cx: &mut TestAppContext) {
        let window = open(cx);
        let effective: [&dyn Action; 6] = [
            &About,
            &CloseWindow,
            &Copy,
            &Minimize,
            &SystemInformation,
            &Zoom,
        ];
        for action in effective {
            assert!(is_available(action, window, cx), "{}", action.name());
        }
        // These commands belong to the main window.
        let ineffective: [&dyn Action; 4] =
            [&StepBack, &StepForward, &TogglePause, &ToggleSettings];
        for action in ineffective {
            assert!(!is_available(action, window, cx), "{}", action.name());
        }
    }

    #[gpui::test]
    fn there_is_nothing_to_copy_before_the_first_reading(cx: &mut TestAppContext) {
        init(cx);
        let window = cx.add_window(|window, cx| {
            InformationWindow::new(|cx| cx.background_spawn(std::future::pending()), window, cx)
        });
        cx.run_until_parked();
        assert!(!is_available(&Copy, window, cx));
        assert!(is_available(&CloseWindow, window, cx));
    }

    #[gpui::test]
    fn the_keys_of_a_document_scroll(cx: &mut TestAppContext) {
        let window = open(cx);
        cx.simulate_window_resize(window.into(), MIN_SIZE);
        cx.run_until_parked();
        let mut offset_after = |keys: &str| {
            cx.simulate_keystrokes(window.into(), keys);
            window
                .read_with(cx, |this, _| {
                    let handle = &this.scroll_handle;
                    (-handle.offset().y, handle.max_offset().y)
                })
                .unwrap()
        };
        let (top, limit) = offset_after("up");
        assert_eq!(top, px(0.));
        assert!(limit > MIN_SIZE.height);
        assert_eq!(offset_after("down").0, SCROLL_STEP);
        assert_eq!(offset_after("down up").0, SCROLL_STEP);
        let page = offset_after("pagedown").0;
        assert!(page > SCROLL_STEP * 2.);
        assert_eq!(offset_after("shift-space").0, SCROLL_STEP);
        assert_eq!(offset_after("space").0, page);
        assert_eq!(offset_after("end").0, limit);
        assert_eq!(offset_after("pagedown").0, limit);
        assert_eq!(offset_after("home").0, px(0.));
        assert_eq!(offset_after("cmd-down").0, limit);
        assert_eq!(offset_after("cmd-up").0, px(0.));
    }

    #[gpui::test]
    fn a_wide_window_needs_less_scrolling(cx: &mut TestAppContext) {
        let window = open(cx);
        let hidden_height = |width| {
            cx.simulate_window_resize(window.into(), size(width, PREFERRED_SIZE.height));
            cx.run_until_parked();
            window
                .read_with(cx, |this, _| this.scroll_handle.max_offset().y)
                .unwrap()
        };
        let two_columns = hidden_height(MIN_WIDTH_FOR_COLUMNS);
        let one_column = hidden_height(MIN_WIDTH_FOR_COLUMNS - px(1.));
        assert!(one_column > two_columns + PREFERRED_SIZE.height / 2.);
    }
}
