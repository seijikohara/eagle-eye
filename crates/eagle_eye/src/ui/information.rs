//! The System Information window.

use gpui_kit::{
    Action, AnyWindowHandle, App, ClipboardItem, Context, Div, FocusHandle, FontWeight, Global,
    IntoElement, KeyBinding, Pixels, Render, Role, ScrollHandle, Size, Stateful, Subscription,
    Task, TitlebarOptions, Window, WindowBounds, WindowOptions, canvas,
    component::{
        ActiveTheme as _, Sizable as _, Theme, button::Button, input::Copy,
        scroll::ScrollableElement as _,
    },
    div, fill, linear_color_stop, linear_gradient, point,
    prelude::*,
    px, size,
};

use crate::{
    actions,
    information::{Fact, Group, Information, Readings, Section},
    theme::{CAPTION, NUMERAL_FONT, follow_appearance, tabular_digits},
    ui::components::{self, PANEL_PADDING, controls, window_root},
    window_frame::fit,
};

const TITLE: &str = "System Information";
/// The key context of the window, in addition to the context of every window.
const KEY_CONTEXT: &str = "SystemInformation";

/// At this size, the window shows every fact about a MacBook with one external
/// display and a dock. Further displays and drives can need scrolling. With its
/// title bar, the window also fits a display of 1440 x 900 points.
pub const PREFERRED_SIZE: Size<Pixels> = size(px(880.), px(760.));
const MIN_SIZE: Size<Pixels> = size(px(400.), px(320.));
/// A narrower window shows the sections in one column.
const MIN_WIDTH_FOR_COLUMNS: Pixels = px(760.);
const LABEL_WIDTH: Pixels = px(130.);
/// The space above and below the content of a section.
const SECTION_PADDING: Pixels = px(12.);
/// GPUI aligns the lower edges of two texts. This space below the smaller text
/// puts both on the same baseline.
const DETAIL_BASELINE: Pixels = px(0.5);
/// The height of the area at the lower edge where hidden content fades out.
const FADE_HEIGHT: Pixels = px(40.);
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

/// The window that opened last.
///
/// The root view of a window belongs to GPUI Kit, so the type of the root view
/// does not identify the window.
struct LastWindow(AnyWindowHandle);

impl Global for LastWindow {}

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
    let window = gpui_kit::open_window(window_options(cx), cx, move |window, cx| {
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
    let window = cx.try_global::<LastWindow>()?.0;
    cx.windows().contains(&window).then_some(window)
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

/// The content of the window.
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
        cx.set_global(LastWindow(window.window_handle()));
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
                    // The scrollbar covers the facts, so it does not scroll with them.
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(
                            div()
                                .id("facts")
                                .size_full()
                                .overflow_y_scroll()
                                .track_scroll(&self.scroll_handle)
                                .child(render_columns(&information.columns, has_columns, theme)),
                        )
                        .vertical_scrollbar(&self.scroll_handle),
                )
                .child(render_fade(self.scroll_handle.clone(), theme)),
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
                        .text_color(theme.muted_foreground)
                        .child(information.summary.clone()),
                ),
        )
        .child(
            controls().child(
                Button::new("copy")
                    .outline()
                    .small()
                    .label("Copy")
                    .on_click(actions::dispatch(Copy)),
            ),
        )
}

/// Fades out the lower edge of the window while the facts continue below it.
///
/// GPUI Kit has no fading edge, and its scrollbar is visible only during scrolling.
fn render_fade(scroll_handle: ScrollHandle, theme: &Theme) -> impl IntoElement {
    let background = theme.background;
    canvas(
        |_, _, _| (),
        // The facts have their size only after the layout, so the check cannot
        // run earlier.
        move |bounds, (), window, _| {
            if has_facts_below(&scroll_handle) {
                let gradient = linear_gradient(
                    0.,
                    linear_color_stop(background, 0.),
                    linear_color_stop(background.opacity(0.), 1.),
                );
                window.paint_quad(fill(bounds, gradient));
            }
        },
    )
    .absolute()
    .bottom_0()
    .left_0()
    .w_full()
    .h(FADE_HEIGHT)
}

/// Returns whether the lower edge hides more than the space below the last fact.
fn has_facts_below(scroll_handle: &ScrollHandle) -> bool {
    scroll_handle.max_offset().y + scroll_handle.offset().y > SECTION_PADDING
}

fn render_columns(columns: &[Vec<Section>; 2], has_columns: bool, theme: &Theme) -> Div {
    let [left, right] = columns;
    let column = |sections: &[Section]| {
        div()
            // A single column must not divide the free space of a high window
            // between the two lists.
            .map(|this| {
                if has_columns {
                    this.flex_1()
                } else {
                    this.flex_none()
                }
            })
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
        .debug_selector(|| section.title.to_owned())
        .role(Role::List)
        .aria_label(section.title)
        .flex()
        .flex_col()
        .gap_1p5()
        .px(PANEL_PADDING)
        .py(SECTION_PADDING)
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
    let facts = facts.map(|(index, fact)| {
        let label = fact.label.clone().into();
        (label, render_value(index, fact, theme))
    });
    div()
        .id(("group", index))
        .flex()
        .flex_col()
        .gap_1()
        .when(index > 0, |this| this.pt_1())
        .when_some(group.name.clone(), |this, name| {
            this.role(Role::Group).aria_label(name.clone()).child(name)
        })
        .child(components::facts(LABEL_WIDTH, facts))
}

/// Shows the value of a fact. Screen readers also announce its label.
///
/// The detail moves to the next line if the first line is too short.
fn render_value(index: usize, fact: &Fact, theme: &Theme) -> Stateful<Div> {
    div()
        .id(("fact", index))
        .role(Role::ListItem)
        .aria_label(fact.to_string())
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
                .text_size(CAPTION)
                .text_color(theme.muted_foreground)
                .child(detail)
        }))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gpui_kit::{
        EmptyView, Entity, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext, WindowHandle,
        base::Root,
    };

    use super::*;
    use crate::{
        actions::{
            About, CloseWindow, Minimize, StepBack, StepForward, SystemInformation, TogglePause,
            Zoom,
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
            crate::init(cx);
            cx.set_global(ReadingCount::default());
            cx.on_action(|_: &SystemInformation, cx| show(read, cx));
        });
    }

    fn open(cx: &mut TestAppContext) -> WindowHandle<Root> {
        init(cx);
        cx.update(|cx| cx.dispatch_action(&SystemInformation));
        cx.run_until_parked();
        windows(cx)[0]
    }

    fn windows(cx: &TestAppContext) -> Vec<WindowHandle<Root>> {
        let windows = cx.windows();
        windows
            .iter()
            .filter_map(|window| window.downcast())
            .collect()
    }

    fn content(window: WindowHandle<Root>, cx: &TestAppContext) -> Entity<InformationWindow> {
        let content = window.read_with(cx, |root, _| root.view().clone());
        content.unwrap().downcast().unwrap()
    }

    fn is_available(
        action: &dyn Action,
        window: WindowHandle<Root>,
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

    #[gpui_kit::test]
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

    #[gpui_kit::test]
    fn the_command_moves_the_window_to_the_front(cx: &mut TestAppContext) {
        let information = open(cx);
        let other = cx.add_window(|_, _| EmptyView);
        activate(other.into(), cx);
        assert_eq!(cx.update(|cx| cx.active_window()), Some(other.into()));
        cx.simulate_keystrokes(other.into(), "cmd-i");
        assert_eq!(cx.update(|cx| cx.active_window()), Some(information.into()));
    }

    #[gpui_kit::test]
    fn a_window_that_becomes_active_reads_the_facts_again(cx: &mut TestAppContext) {
        let window = open(cx);
        let count = reading_count(cx);
        let other = cx.add_window(|_, _| EmptyView);
        activate(other.into(), cx);
        assert_eq!(reading_count(cx), count);
        activate(window.into(), cx);
        assert_eq!(reading_count(cx), count + 1);
    }

    #[gpui_kit::test]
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

    #[gpui_kit::test]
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
        let ineffective: [&dyn Action; 3] = [&StepBack, &StepForward, &TogglePause];
        for action in ineffective {
            assert!(!is_available(action, window, cx), "{}", action.name());
        }
    }

    #[gpui_kit::test]
    fn there_is_nothing_to_copy_before_the_first_reading(cx: &mut TestAppContext) {
        init(cx);
        let window = cx.add_window(|window, cx| {
            let content = cx.new(|cx| {
                InformationWindow::new(|cx| cx.background_spawn(std::future::pending()), window, cx)
            });
            Root::new(content, window, cx)
        });
        cx.run_until_parked();
        cx.write_to_clipboard(ClipboardItem::new_string("earlier text".to_owned()));
        cx.simulate_keystrokes(window.into(), "cmd-c");
        assert_eq!(clipboard(cx).as_deref(), Some("earlier text"));
        assert!(is_available(&CloseWindow, window, cx));
    }

    #[gpui_kit::test]
    fn the_keys_of_a_document_scroll(cx: &mut TestAppContext) {
        let window = open(cx);
        cx.simulate_window_resize(window.into(), MIN_SIZE);
        cx.run_until_parked();
        let mut offset_after = |keys: &str| {
            cx.simulate_keystrokes(window.into(), keys);
            content(window, cx).read_with(cx, |this, _| {
                let handle = &this.scroll_handle;
                (-handle.offset().y, handle.max_offset().y)
            })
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

    #[gpui_kit::test]
    fn a_wide_window_needs_less_scrolling(cx: &mut TestAppContext) {
        let window = open(cx);
        let hidden_height = |width| {
            cx.simulate_window_resize(window.into(), size(width, PREFERRED_SIZE.height));
            cx.run_until_parked();
            content(window, cx).read_with(cx, |this, _| this.scroll_handle.max_offset().y)
        };
        let two_columns = hidden_height(MIN_WIDTH_FOR_COLUMNS);
        let one_column = hidden_height(MIN_WIDTH_FOR_COLUMNS - px(1.));
        assert!(one_column > two_columns + PREFERRED_SIZE.height / 2.);
    }

    #[gpui_kit::test]
    fn a_single_column_has_no_gap_in_a_high_window(cx: &mut TestAppContext) {
        let window = open(cx);
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.simulate_resize(size(px(600.), px(2_000.)));
        cx.run_until_parked();
        let above = cx.debug_bounds("Displays").unwrap();
        let below = cx.debug_bounds("macOS").unwrap();
        assert!(below.top() - above.bottom() <= px(1.));
    }

    #[gpui_kit::test]
    fn the_lower_edge_fades_only_above_hidden_facts(cx: &mut TestAppContext) {
        let window = open(cx);
        let mut fades = |height, keys| {
            cx.simulate_window_resize(window.into(), size(MIN_SIZE.width, height));
            cx.simulate_keystrokes(window.into(), keys);
            cx.run_until_parked();
            content(window, cx).read_with(cx, |this, _| has_facts_below(&this.scroll_handle))
        };
        assert!(fades(MIN_SIZE.height, "home"));
        assert!(!fades(MIN_SIZE.height, "end"));
        assert!(fades(MIN_SIZE.height, "end up"));
        assert!(!fades(px(4_000.), "home"));
    }
}
