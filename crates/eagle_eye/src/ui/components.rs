//! Stateless building blocks that several views use.

use gpui_kit::{
    AnyView, App, Div, ElementId, Hsla, MouseButton, Pixels, PromptButton, PromptLevel, Role,
    SharedString, Stateful, Window, canvas,
    component::{
        ActiveTheme as _, Theme,
        description_list::{DescriptionItem, DescriptionList},
        tooltip::Tooltip,
    },
    div,
    prelude::*,
    px, relative,
};

use crate::{
    actions::{About, CloseWindow, Minimize, WINDOW_CONTEXT, Zoom},
    theme::{BODY, NUMERAL_FONT},
    ui::text::TextFormat,
};

/// The version of the app. `script/bundle` passes the version of a published
/// build to the compiler.
pub const VERSION: &str = match option_env!("EAGLE_EYE_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

/// Identifies the build. `script/bundle` passes the value to the compiler.
const BUILD: Option<&str> = option_env!("EAGLE_EYE_BUILD");

/// The largest width of a tooltip. The command line of a process can be long.
const TOOLTIP_WIDTH: Pixels = px(480.);

/// The horizontal space between the content and the edge of a panel.
pub const PANEL_PADDING: Pixels = px(16.);

/// The height of the area for the title at the top of a panel. The titles of
/// panels side by side are on one line, because each is in the center of its
/// area.
pub const TITLE_BAND_HEIGHT: Pixels = px(48.);

/// The key context of buttons. Without it, the key bindings of the window would
/// take the Space key.
pub const BUTTON_CONTEXT: &str = "Button";

/// The key context of a group of options. Without it, the key bindings of the
/// window would take the arrow keys.
pub const CHOICES_CONTEXT: &str = "Choices";

/// Creates the root element of a window, with the commands and the text style
/// that every window has.
///
/// The commands work only if this element or an element inside it has the
/// keyboard focus.
pub fn window_root(theme: &Theme) -> Div {
    div()
        .key_context(WINDOW_CONTEXT)
        .on_action(|_: &About, window, cx| show_version(window, cx))
        .on_action(|_: &CloseWindow, window, _| window.remove_window())
        .on_action(|_: &Minimize, window, _| window.minimize_window())
        .on_action(|_: &Zoom, window, _| window.zoom_window())
        .size_full()
        .bg(theme.background)
        .text_color(theme.foreground)
        .text_size(BODY)
        .line_height(relative(1.35))
}

/// Shows the dialog of macOS. It is modal for the window and follows the system.
fn show_version(window: &mut Window, cx: &mut App) {
    let title = format!("Eagle Eye {VERSION}");
    let answers = [PromptButton::ok("OK")];
    // The dialog has a single button, so the answer carries no information.
    drop(window.prompt(PromptLevel::Info, &title, BUILD, &answers, cx));
}

/// Creates the base of a control that reacts to clicks, Return, and Space.
///
/// Every control has a name for screen readers and a visible focus ring. A button
/// of GPUI Kit centers its content. A column header is above its values instead, and
/// an alert has several lines.
pub fn control(
    id: impl Into<ElementId>,
    role: Role,
    label: impl Into<SharedString>,
    theme: &Theme,
) -> Stateful<Div> {
    let focus_ring = theme.ring;
    div()
        .id(id)
        .role(role)
        .aria_label(label)
        .key_context(BUTTON_CONTEXT)
        .tab_index(0)
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .focus_visible(move |style| style.border_color(focus_ring))
        // In the title bar, the event would also move the window.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// Creates the area for buttons and switches of GPUI Kit.
///
/// The area keeps the Space key for its controls. A press inside the area does not
/// reach the element behind it. In the title bar, that element moves the window.
pub fn controls() -> Div {
    div()
        .key_context(BUTTON_CONTEXT)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
}

/// Creates an empty element that VoiceOver reads as `text`.
///
/// GPUI creates no accessibility node for a text that a view draws directly. The
/// view places the element above such a text, but only while VoiceOver runs.
pub fn drawn_text(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
    div().id(id).role(Role::Label).aria_value(text)
}

/// Creates a list of facts. Each fact has a label and an element with its value.
///
/// VoiceOver does not read the label on its own. The name of the value must contain
/// the label.
pub fn facts<V: IntoElement>(
    label_width: Pixels,
    facts: impl IntoIterator<Item = (SharedString, V)>,
) -> DescriptionList {
    let facts = facts.into_iter().map(|(label, value)| {
        // GPUI Kit has its own text size for labels.
        let label = div().text_size(BODY).child(label).into_any_element();
        DescriptionItem::new(label).value(value.into_any_element())
    });
    DescriptionList::horizontal()
        .columns(1)
        .bordered(false)
        .label_width(label_width)
        .children(facts)
}

/// Returns the content for the `tooltip` method of an element, which shows
/// `text` next to the pointer. A long text continues on the next lines.
pub fn tooltip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |window, cx| {
        Tooltip::new(text.clone())
            .max_w(TOOLTIP_WIDTH)
            .build(window, cx)
    }
}

/// A reading in large numerals with a smaller unit on the same baseline.
///
/// GPUI Kit has no text with two sizes on one baseline.
#[derive(IntoElement)]
pub struct Reading {
    pub text: String,
    pub size: Pixels,
    pub color: Hsla,
}

impl RenderOnce for Reading {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (number, unit) = split_unit(&self.text);
        let format = TextFormat::new(window).size((self.size * 0.42).max(px(10.)));
        let gap = if unit.is_empty() { 0. } else { 0.08 };
        let unit = format.shape(unit.to_owned(), window);
        let number = format
            .family(NUMERAL_FONT)
            .size(self.size)
            .shape(number.to_owned(), window);
        let unit_left = number.width() + self.size * gap;
        let width = unit_left + unit.width();
        let unit_color = cx.theme().muted_foreground;
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let (left, center) = (bounds.left(), bounds.center().y);
                number.paint(left, center, self.color, window);
                // Both texts are on the same baseline.
                let center = center + number.baseline() - unit.baseline();
                unit.paint(left + unit_left, center, unit_color, window);
            },
        )
        .flex_none()
        .w(width)
        .h(self.size)
    }
}

/// Splits "9.88 MB/s" into "9.88" and "MB/s".
fn split_unit(text: &str) -> (&str, &str) {
    let end = text
        .find(|character: char| !character.is_ascii_digit() && character != '.')
        .filter(|&end| end > 0)
        .unwrap_or(text.len());
    (&text[..end], text[end..].trim_start())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_numbers_from_units() {
        assert_eq!(split_unit("34%"), ("34", "%"));
        assert_eq!(split_unit("9.88 MB/s"), ("9.88", "MB/s"));
        assert_eq!(split_unit("–"), ("–", ""));
    }
}
