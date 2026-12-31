//! A single-line search field.
//!
//! The implementation follows the `input` example of GPUI. It supports input
//! methods, such as Japanese and Chinese.

use std::ops::Range;

use gpui_kit::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId,
    InspectorElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PaintQuad, Pixels, Point, Role, ShapedLine, SharedString, Style, TextAlign,
    TextRun, UTF16Selection, UnderlineStyle, Window, actions,
    component::{ActiveTheme as _, Icon, Sizable as _},
    div, fill, point,
    prelude::*,
    px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::assets::IconName;

const CONTROL_HEIGHT: Pixels = px(24.);

const KEY_CONTEXT: &str = "TextInput";
const CARET_WIDTH: Pixels = px(1.5);

actions!(
    text_input,
    [
        /// Deletes the selection or the character before the insertion point.
        Backspace,
        /// Deletes the selection or the character after the insertion point.
        Delete,
        /// Moves the insertion point one character to the left.
        Left,
        /// Moves the insertion point one character to the right.
        Right,
        /// Extends the selection one character to the left.
        SelectLeft,
        /// Extends the selection one character to the right.
        SelectRight,
        /// Selects the whole text.
        SelectAll,
        /// Moves the insertion point to the start.
        Home,
        /// Moves the insertion point to the end.
        End,
        /// Inserts text from the clipboard.
        Paste,
        /// Moves the selection to the clipboard.
        Cut,
        /// Copies the selection to the clipboard.
        Copy,
    ]
);

/// Registers the key bindings of all text fields.
pub fn init(cx: &mut App) {
    let context = Some(KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, context),
        KeyBinding::new("delete", Delete, context),
        KeyBinding::new("left", Left, context),
        KeyBinding::new("right", Right, context),
        KeyBinding::new("shift-left", SelectLeft, context),
        KeyBinding::new("shift-right", SelectRight, context),
        KeyBinding::new("cmd-left", Home, context),
        KeyBinding::new("cmd-right", End, context),
        KeyBinding::new("home", Home, context),
        KeyBinding::new("end", End, context),
        KeyBinding::new("cmd-a", SelectAll, context),
        KeyBinding::new("cmd-v", Paste, context),
        KeyBinding::new("cmd-x", Cut, context),
        KeyBinding::new("cmd-c", Copy, context),
    ]);
}

/// Announces that the text changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextChanged;

/// The state of a text field.
#[derive(Debug)]
pub struct TextInput {
    focus_handle: FocusHandle,
    label: SharedString,
    placeholder: SharedString,
    content: SharedString,
    /// The selection in UTF-8 bytes.
    selected_range: Range<usize>,
    selection_reversed: bool,
    /// Text that an input method has not confirmed yet.
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
}

impl EventEmitter<TextChanged> for TextInput {}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TextInput {
    /// Creates an empty text field. Screen readers announce `label`.
    pub fn new(
        label: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            focus_handle: cx.focus_handle().tab_stop(true),
            label: label.into(),
            placeholder: placeholder.into(),
            content: SharedString::default(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            is_selecting: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    /// Removes the text.
    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        self.replace(0..self.content.len(), "", window, cx);
    }

    /// Selects the text, so typing replaces it.
    pub fn select_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx);
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        let offset = if self.selected_range.is_empty() {
            self.previous_boundary(self.cursor_offset())
        } else {
            self.selected_range.start
        };
        self.move_to(offset, window, cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        let offset = if self.selected_range.is_empty() {
            self.next_boundary(self.cursor_offset())
        } else {
            self.selected_range.end
        };
        self.move_to(offset, window, cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.previous_boundary(self.cursor_offset()), window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.next_boundary(self.cursor_offset()), window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text.replace(['\r', '\n'], " "), window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        self.copy_selection(cx);
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if self.copy_selection(cx) {
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    fn copy_selection(&self, cx: &mut Context<Self>) -> bool {
        let selection = &self.content[self.selected_range.clone()];
        if selection.is_empty() {
            return false;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(selection.to_owned()));
        true
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_selecting = true;
        let offset = self.offset_at(event.position);
        if event.click_count == 2 {
            self.select_all(window, cx);
        } else if event.modifiers.shift {
            self.select_to(offset, window, cx);
        } else {
            self.move_to(offset, window, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting && event.dragging() {
            self.select_to(self.offset_at(event.position), window, cx);
        }
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn offset_at(&self, position: Point<Pixels>) -> usize {
        match (&self.last_bounds, &self.last_layout) {
            (Some(bounds), Some(line)) if !self.content.is_empty() => {
                line.closest_index_for_x(position.x - bounds.left())
            }
            _ => 0,
        }
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(index, _)| (index < offset).then_some(index))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(index, _)| (index > offset).then_some(index))
            .unwrap_or(self.content.len())
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        self.content
            .char_indices()
            .find_map(|(index, character)| {
                if utf16_offset >= offset {
                    return Some(index);
                }
                utf16_offset += character.len_utf16();
                None
            })
            .unwrap_or(self.content.len())
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        self.content
            .char_indices()
            .take_while(|&(index, _)| index < offset)
            .map(|(_, character)| character.len_utf16())
            .sum()
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }

    /// Returns the range that new text replaces: the given range, the marked
    /// text, or the selection.
    fn replaced_range(&self, range_utf16: Option<Range<usize>>) -> Range<usize> {
        range_utf16
            .map(|range| self.range_from_utf16(&range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone())
    }

    fn replace(
        &mut self,
        range: Range<usize>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_changed = self.content[range.clone()] != *new_text;
        let mut content = self.content.to_string();
        content.replace_range(range.clone(), new_text);
        self.content = content.into();
        let end = range.start + new_text.len();
        self.selected_range = end..end;
        self.selection_reversed = false;
        window.notify_text_input_changed(&self.focus_handle);
        if has_changed {
            cx.emit(TextChanged);
        }
        cx.notify();
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.replaced_range(range_utf16);
        self.marked_range = None;
        self.replace(range, new_text, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.replaced_range(range_utf16);
        let start = range.start;
        self.replace(range, new_text, window, cx);
        self.marked_range = (!new_text.is_empty()).then(|| start..start + new_text.len());
        if let Some(selected) = new_selected_range_utf16 {
            // The input method counts from the start of the inserted text.
            let start_utf16 = self.offset_to_utf16(start);
            let length_utf16 = new_text.encode_utf16().count();
            self.selected_range = self.range_from_utf16(
                &(start_utf16 + selected.start.min(length_utf16)
                    ..start_utf16 + selected.end.min(length_utf16)),
            );
        }
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self
            .last_layout
            .as_ref()
            .filter(|layout| layout.text == self.content)?;
        let range = self.range_from_utf16(&range_utf16);
        let left = |index| bounds.left() + layout.x_for_index(index);
        Some(Bounds::from_corners(
            point(left(range.start), bounds.top()),
            point(left(range.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let position = self.last_bounds?.localize(&point)?;
        let layout = self
            .last_layout
            .as_ref()
            .filter(|layout| layout.text == self.content)?;
        Some(self.offset_to_utf16(layout.closest_index_for_x(position.x)))
    }
}

impl Render for TextInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, focus_ring) = (theme.muted_foreground, theme.ring);
        div()
            .id("text-input")
            .role(Role::SearchInput)
            .aria_label(self.label.clone())
            .aria_value(self.content.clone())
            .aria_placeholder(self.placeholder.clone())
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(|this, _: &SelectLeft, window, cx| {
                this.select_to(this.previous_boundary(this.cursor_offset()), window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectRight, window, cx| {
                this.select_to(this.next_boundary(this.cursor_offset()), window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectAll, window, cx| this.select_all(window, cx)))
            .on_action(cx.listener(|this, _: &Home, window, cx| this.move_to(0, window, cx)))
            .on_action(cx.listener(|this, _: &End, window, cx| {
                this.move_to(this.content.len(), window, cx);
            }))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .flex()
            .items_center()
            .gap_1p5()
            .w_full()
            .h(CONTROL_HEIGHT)
            .px_2()
            .rounded(px(6.))
            .bg(theme.list_active)
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .focus(move |style| style.border_color(focus_ring))
            .child(Icon::new(IconName::Search).small().text_color(muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(TextLine { input: cx.entity() }),
            )
            .when(!self.content.is_empty(), |this| {
                this.child(
                    div()
                        .id("clear")
                        .role(Role::Button)
                        .aria_label("Clear the text")
                        .cursor(CursorStyle::Arrow)
                        .child(Icon::new(IconName::X).small().text_color(muted))
                        .on_click(cx.listener(|this, _, window, cx| this.clear(window, cx))),
                )
            })
    }
}

/// Draws the text, the selection, and the insertion point.
struct TextLine {
    input: Entity<TextInput>,
}

struct TextLinePrepaint {
    line: ShapedLine,
    highlight: PaintQuad,
}

impl Element for TextLine {
    type RequestLayoutState = ();
    type PrepaintState = TextLinePrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> TextLinePrepaint {
        let theme = cx.theme();
        let (placeholder_color, caret_color) = (theme.muted_foreground, theme.ring);
        let input = self.input.read(cx);
        let style = window.text_style();
        let (text, color) = if input.content.is_empty() {
            (input.placeholder.clone(), placeholder_color)
        } else {
            (input.content.clone(), style.color)
        };
        let run = |len: usize, underline: Option<UnderlineStyle>| TextRun {
            len,
            font: style.font(),
            color,
            background_color: None,
            underline,
            strikethrough: None,
        };
        let marked = input.marked_range.clone().unwrap_or(text.len()..text.len());
        let underline = UnderlineStyle {
            color: Some(color),
            thickness: px(1.),
            wavy: false,
        };
        let runs: Vec<_> = [
            run(marked.start, None),
            run(marked.len(), Some(underline)),
            run(text.len() - marked.end, None),
        ]
        .into_iter()
        .filter(|run| run.len > 0)
        .collect();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(text, font_size, &runs, None);

        let left = |index| bounds.left() + line.x_for_index(index);
        let selected = &input.selected_range;
        let highlight = if selected.is_empty() {
            let caret = Bounds::new(
                point(left(input.cursor_offset()), bounds.top()),
                size(CARET_WIDTH, bounds.size.height),
            );
            fill(caret, caret_color)
        } else {
            let selection = Bounds::from_corners(
                point(left(selected.start), bounds.top()),
                point(left(selected.end), bounds.bottom()),
            );
            fill(selection, caret_color.opacity(0.3))
        };
        TextLinePrepaint { line, highlight }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut TextLinePrepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        if focus_handle.is_focused(window) {
            window.paint_quad(prepaint.highlight.clone());
        }
        let line = prepaint.line.clone();
        if let Err(error) = line.paint(
            bounds.origin,
            window.line_height(),
            TextAlign::Left,
            None,
            window,
            cx,
        ) {
            log::error!("Failed to draw the text field: {error:#}");
        }
        self.input.update(cx, |input, _| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, VisualTestContext};

    fn open(cx: &mut TestAppContext) -> (Entity<TextInput>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
        });
        let (input, cx) =
            cx.add_window_view(|_, cx| TextInput::new("Filter", "Filter processes", cx));
        input.update_in(cx, |input, window, cx| {
            input.focus_handle.focus(window, cx);
        });
        (input, cx)
    }

    #[gpui_kit::test]
    fn edits_whole_characters(cx: &mut TestAppContext) {
        let (input, cx) = open(cx);
        cx.simulate_input("ab日本");
        cx.simulate_keystrokes("backspace left backspace");
        input.read_with(cx, |input, _| assert_eq!(input.text(), "a日"));
    }

    #[gpui_kit::test]
    fn typing_replaces_the_selection(cx: &mut TestAppContext) {
        let (input, cx) = open(cx);
        cx.simulate_input("safari");
        cx.simulate_keystrokes("shift-left shift-left");
        cx.simulate_input("x");
        input.read_with(cx, |input, _| assert_eq!(input.text(), "safax"));
        cx.simulate_keystrokes("cmd-a delete");
        input.read_with(cx, |input, _| assert_eq!(input.text(), ""));
    }

    #[gpui_kit::test]
    fn moves_text_through_the_clipboard(cx: &mut TestAppContext) {
        let (input, cx) = open(cx);
        cx.simulate_input("rustc");
        cx.simulate_keystrokes("cmd-a cmd-x cmd-v cmd-v");
        input.read_with(cx, |input, _| assert_eq!(input.text(), "rustcrustc"));
    }

    #[gpui_kit::test]
    fn an_input_method_replaces_its_unconfirmed_text(cx: &mut TestAppContext) {
        let (input, cx) = open(cx);
        input.update_in(cx, |input, window, cx| {
            input.replace_and_mark_text_in_range(None, "に", None, window, cx);
            input.replace_and_mark_text_in_range(None, "にほん", None, window, cx);
            assert_eq!(input.marked_text_range(window, cx), Some(0..3));
            input.replace_text_in_range(None, "日本", window, cx);
            assert_eq!(input.text(), "日本");
            assert_eq!(input.marked_text_range(window, cx), None);
        });
    }
}
