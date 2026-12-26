//! Stateless building blocks that several views use.

use gpui::{
    AnyView, App, ClickEvent, Div, ElementId, Hsla, MouseButton, Pixels, PromptButton, PromptLevel,
    Role, SharedString, Stateful, Toggled, Window, canvas, div, prelude::*, px, relative, svg,
};

use crate::{
    actions::{
        About, CloseWindow, FocusNextControl, FocusPreviousControl, Minimize, WINDOW_CONTEXT, Zoom,
    },
    assets::Icon,
    theme::{ActiveTheme as _, NUMERAL_FONT, Theme, tabular_digits},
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

/// The height of buttons and text fields.
pub const CONTROL_HEIGHT: Pixels = px(24.);

/// The horizontal space between the content and the edge of a panel.
pub const PANEL_PADDING: Pixels = px(16.);

/// The height of the area for the title at the top of a panel. The titles of
/// panels side by side are on one line, because each is in the center of its
/// area.
pub const TITLE_BAND_HEIGHT: Pixels = px(48.);

/// Prevents a button from passing the Space key to the key bindings of the
/// window.
pub const BUTTON_CONTEXT: &str = "Button";

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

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
        .on_action(|_: &FocusNextControl, window, cx| window.focus_next(cx))
        .on_action(|_: &FocusPreviousControl, window, cx| window.focus_prev(cx))
        .size_full()
        .bg(theme.panel)
        .text_color(theme.text)
        .text_size(px(12.5))
        .line_height(relative(1.35))
}

fn show_version(window: &mut Window, cx: &mut App) {
    let title = format!("Eagle Eye {VERSION}");
    let answers = [PromptButton::ok("OK")];
    // The dialog has a single button, so the answer carries no information.
    drop(window.prompt(PromptLevel::Info, &title, BUILD, &answers, cx));
}

/// Draws an icon in one color.
pub fn icon(icon: Icon, color: Hsla) -> impl IntoElement {
    svg()
        .path(icon.path())
        .size(px(14.))
        .flex_none()
        .text_color(color)
}

/// Creates the base of a control that reacts to clicks, Return, and Space.
///
/// Every control has a name for screen readers and a visible focus ring.
pub fn control(
    id: impl Into<ElementId>,
    role: Role,
    label: impl Into<SharedString>,
    theme: &Theme,
) -> Stateful<Div> {
    let focus_ring = theme.focus_ring;
    div()
        .id(id)
        .role(role)
        .aria_label(label)
        .key_context(BUTTON_CONTEXT)
        .tab_index(0)
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(move |style| style.border_color(focus_ring))
        // In the title bar, the event would also move the window.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// A button with an icon, a text, or both.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    icon: Option<(Icon, Option<Hsla>)>,
    shows_label: bool,
    toggled: Option<bool>,
    is_destructive: bool,
    on_click: Option<ClickHandler>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            shows_label: true,
            toggled: None,
            is_destructive: false,
            on_click: None,
        }
    }

    /// Creates a button that shows only an icon. A tooltip shows the label.
    pub fn icon_only(id: impl Into<ElementId>, label: impl Into<SharedString>, icon: Icon) -> Self {
        Self {
            shows_label: false,
            ..Self::new(id, label).icon(icon)
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some((icon, None));
        self
    }

    pub fn icon_color(mut self, color: Hsla) -> Self {
        if let Some((_, icon_color)) = &mut self.icon {
            *icon_color = Some(color);
        }
        self
    }

    /// Turns the button into an on/off control.
    pub fn toggled(mut self, toggled: bool) -> Self {
        self.toggled = Some(toggled);
        self
    }

    pub fn destructive(mut self) -> Self {
        self.is_destructive = true;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let is_on = self.toggled == Some(true);
        let text_color = if self.is_destructive {
            theme.critical
        } else if is_on || self.shows_label {
            theme.text
        } else {
            theme.text_muted
        };
        let (background, hover) = (theme.control, theme.hover);
        let hint = (!self.shows_label).then(|| self.label.clone());
        control(self.id, Role::Button, self.label.clone(), theme)
            .when_some(self.toggled, |this, toggled| {
                this.aria_toggled(Toggled::from(toggled))
            })
            .flex()
            .items_center()
            .justify_center()
            .gap_1p5()
            .h(CONTROL_HEIGHT)
            .min_w(CONTROL_HEIGHT)
            .when(self.shows_label, |this| this.px_2p5())
            .rounded(px(6.))
            .text_color(text_color)
            .when(self.shows_label || is_on, |this| this.bg(background))
            .when(!self.shows_label && !is_on, |this| {
                this.hover(move |style| style.bg(hover))
            })
            .active(|style| style.opacity(0.7))
            .when_some(self.icon, |this, (name, color)| {
                this.child(icon(name, color.unwrap_or(text_color)))
            })
            .when(self.shows_label, |this| this.child(self.label))
            .when_some(hint, |this, hint| this.tooltip(tooltip(hint)))
            .when_some(self.on_click, |this, handler| this.on_click(handler))
    }
}

/// Creates a row of options. Exactly one option is selected.
pub fn radio_group<T: Copy + PartialEq + 'static>(
    label: &'static str,
    options: &[T],
    selected: T,
    option_label: fn(T) -> &'static str,
    theme: &Theme,
    on_select: impl Fn(T, &mut App) + Clone + 'static,
) -> Stateful<Div> {
    let (selection, hover) = (theme.control, theme.hover);
    div()
        .id(label)
        .role(Role::RadioGroup)
        .aria_label(label)
        .flex()
        .gap_0p5()
        .children(options.iter().map(|&option| {
            let is_selected = option == selected;
            let label = option_label(option);
            let on_select = on_select.clone();
            control(label, Role::RadioButton, label, theme)
                .aria_toggled(Toggled::from(is_selected))
                .flex()
                .items_center()
                .h(CONTROL_HEIGHT)
                .px_2()
                .rounded(px(6.))
                .text_color(if is_selected {
                    theme.text
                } else {
                    theme.text_muted
                })
                .map(|this| {
                    if is_selected {
                        this.bg(selection)
                    } else {
                        this.hover(move |style| style.bg(hover))
                    }
                })
                .on_click(move |_, _, cx| on_select(option, cx))
                .child(label)
        }))
}

/// Creates a line with a label and its value. A long value ends with an
/// ellipsis.
pub fn fact_row(
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    label_width: Pixels,
    theme: &Theme,
) -> Div {
    div()
        .flex()
        .gap_2()
        .child(
            div()
                .flex_none()
                .w(label_width)
                .text_color(theme.text_muted)
                .child(label.into()),
        )
        .child(
            div()
                .flex_1()
                .truncate()
                .font_features(tabular_digits())
                .child(value.into()),
        )
}

/// Returns the content for the `tooltip` method of an element, which shows
/// `text` next to the pointer.
pub fn tooltip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |_, cx| cx.new(|_| Tooltip(text.clone())).into()
}

/// A short explanation next to the pointer.
struct Tooltip(SharedString);

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        floating(cx.theme())
            .px_2()
            .py_1()
            .text_size(px(11.))
            .child(self.0.clone())
    }
}

/// Creates a surface that appears above other content.
pub fn floating(theme: &Theme) -> Div {
    div()
        .bg(theme.floating)
        .border_1()
        .border_color(theme.border)
        .rounded(px(7.))
        .shadow(vec![gpui::BoxShadow {
            color: theme.shadow,
            offset: gpui::point(px(0.), px(4.)),
            blur_radius: px(14.),
            spread_radius: px(0.),
            inset: false,
        }])
        .text_color(theme.text)
}

/// A reading in large numerals with a smaller unit.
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
        let unit_color = cx.theme().text_muted;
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
