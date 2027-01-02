//! Text that a person edits, on one line or many.
//!
//! The editor holds the text as it is on screen, the selection and the way
//! back. Each edit goes to the program, and `AppView` then gives the editor
//! the text that the program wants. The two differ only when the program
//! changed the edit or refused it.
//!
//! The parts that speak to an input method follow GPUI's `examples/input.rs`
//! at 941d56ef9da5 (Apache-2.0).

use crate::frame::{Phase, Press, Reach, no_identity};
use crate::part::Shared;
use gpui::{
    App, Bounds, ClipboardItem, ClipboardKind, Context, CursorStyle, DispatchPhase, Element,
    ElementId, ElementInputHandler, Entity, EntityInputHandler, FocusHandle, Font, GlobalElementId,
    Hitbox, HitboxBehavior, Hsla, InspectorElementId, Keystroke, LayoutId, Pixels, Point,
    ScrollEvent, SharedString, Style, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window,
    WrappedLine, fill, point, px, relative, size,
};
use roc_gui_wire::tree::Key;
use std::ops::Range;
use std::rc::Rc;
use unicode_segmentation::UnicodeSegmentation;

/// One change of the text, and the selection on both sides of it.
#[derive(Clone, Debug)]
struct Change {
    at: usize,
    old: String,
    new: String,
    before: Range<usize>,
    after: Range<usize>,
}

/// What a line looks like, apart from its text.
#[derive(Clone, PartialEq)]
struct Look {
    font: Font,
    size: Pixels,
    color: Hsla,
    width: Option<Pixels>,
}

struct Line {
    /// Where the line starts in the text.
    start: usize,
    /// How many rows are above it.
    row: usize,
    shaped: Rc<WrappedLine>,
    /// Whether it underlines what an input method is composing.
    composed: bool,
}

struct Laid {
    look: Look,
    /// The text that was laid out: the editor's or its placeholder.
    text: String,
    lines: Vec<Line>,
    rows: usize,
    height: Pixels,
}

/// What of an editor a still picture shows.
#[derive(Clone, Debug)]
pub struct Held {
    selection: Range<usize>,
    reversed: bool,
    scroll: (f32, f32),
}

/// The editor as it was before an input method began to compose.
struct Before {
    text: String,
    selection: Range<usize>,
}

pub struct Editor {
    key: Key,
    shared: Rc<Shared>,
    pub focus: FocusHandle,
    pub many: bool,
    pub enabled: bool,
    pub read_only: bool,
    pub placeholder: SharedString,
    text: String,
    selection: Range<usize>,
    /// Whether the caret is at the start of the selection.
    reversed: bool,
    /// What an input method is still composing.
    marked: Option<Range<usize>>,
    /// What to go back to while it does. All that it composes is one change.
    before: Option<Before>,
    undo: Vec<Change>,
    redo: Vec<Change>,
    laid: Option<Laid>,
    bounds: Bounds<Pixels>,
    scroll: Point<Pixels>,
    /// Bring the caret into view at the next layout.
    follow: bool,
    /// Where the caret wants to be across lines while it moves up and down.
    column: Option<Pixels>,
}

impl Editor {
    pub fn new(key: Key, shared: Rc<Shared>, focus: FocusHandle, many: bool, text: &str) -> Self {
        Self {
            key,
            shared,
            focus,
            many,
            enabled: true,
            read_only: false,
            placeholder: SharedString::default(),
            text: text.to_owned(),
            selection: text.len()..text.len(),
            reversed: false,
            marked: None,
            before: None,
            undo: Vec::new(),
            redo: Vec::new(),
            laid: None,
            bounds: Bounds::default(),
            scroll: Point::default(),
            follow: false,
            column: None,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn selected(&self) -> &str {
        &self.text[self.selection.clone()]
    }

    pub fn is_composing(&self) -> bool {
        self.marked.is_some()
    }

    pub fn hold(&self) -> Held {
        Held {
            selection: self.selection.clone(),
            reversed: self.reversed,
            scroll: (self.scroll.x.into(), self.scroll.y.into()),
        }
    }

    pub fn resume(&mut self, held: &Held) {
        self.selection = held.selection.clone();
        self.reversed = held.reversed;
        self.scroll = point(px(held.scroll.0), px(held.scroll.1));
    }

    /// Show the text that the program wants. The caret keeps its place in the
    /// part that did not change.
    pub fn show(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        // The program has not heard of what is being composed, and may be
        // telling of something else.
        if self.text == text || self.before.as_ref().is_some_and(|old| old.text == text) {
            return;
        }
        self.finish_composing();
        let (head, old_end, new_end) = difference(&self.text, text);
        let place = |at: usize| {
            if at <= head {
                at
            } else if at >= old_end {
                at - old_end + new_end
            } else {
                new_end
            }
        };
        let after = place(self.selection.start)..place(self.selection.end);
        if !self.amend(head..old_end, &text[head..new_end], &after) {
            self.change(head..old_end, &text[head..new_end], after);
        }
        self.follow = false;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    /// Take what the program made of the last edit as part of that edit. An
    /// undo that went back to what the person typed would have the program
    /// change it again, and never get further. Answers whether it was so.
    fn amend(&mut self, range: Range<usize>, new: &str, after: &Range<usize>) -> bool {
        let Some(last) = self.undo.last_mut() else {
            return false;
        };
        let typed = last.at..last.at + last.new.len();
        if range.start < typed.start || range.end > typed.end {
            return false;
        }
        last.new
            .replace_range(range.start - last.at..range.end - last.at, new);
        last.after = after.clone();
        if last.new == last.old {
            self.undo.pop();
        }
        // What was undone belongs to a text that is no more.
        self.redo.clear();
        self.text.replace_range(range, new);
        self.selection = after.clone();
        self.reversed = false;
        true
    }

    pub fn select_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.select(0..self.text.len(), false, window, cx);
    }

    fn select(
        &mut self,
        range: Range<usize>,
        reversed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selection = range;
        self.reversed = reversed;
        self.follow = true;
        self.column = None;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn caret(&self) -> usize {
        if self.reversed {
            self.selection.start
        } else {
            self.selection.end
        }
    }

    /// Where the caret is in the window, or the nearest place in sight.
    pub fn caret_place(&self) -> Bounds<Pixels> {
        let height = self.laid.as_ref().map_or(px(0.), |laid| laid.height);
        let at = self.spot(self.caret()) - self.scroll;
        let most = self.bounds.size;
        let at = point(
            at.x.clamp(px(0.), most.width),
            at.y.clamp(px(0.), (most.height - height).max(px(0.))),
        );
        Bounds::new(self.bounds.origin + at, size(CARET, height))
    }

    /// Move the caret, and the end of the selection with it when `extend`.
    fn go(&mut self, to: usize, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        let fixed = if extend {
            if self.reversed {
                self.selection.end
            } else {
                self.selection.start
            }
        } else {
            to
        };
        self.select(fixed.min(to)..fixed.max(to), to < fixed, window, cx);
    }

    /// Replace a range and record how to go back.
    fn change(&mut self, range: Range<usize>, new: &str, after: Range<usize>) {
        let change = Change {
            at: range.start,
            old: self.text[range.clone()].to_owned(),
            new: new.to_owned(),
            before: self.selection.clone(),
            after: after.clone(),
        };
        self.text.replace_range(range, new);
        self.selection = after;
        self.reversed = false;
        self.column = None;
        self.follow = true;
        self.redo.clear();
        // Letters typed one after another are undone together, by the word.
        if let Some(last) = self.undo.last_mut()
            && change.old.is_empty()
            && last.at + last.new.len() == change.at
            && last.after == change.before
            && !last.new.is_empty()
            && !change.new.contains(char::is_whitespace)
            && change.new.graphemes(true).count() == 1
        {
            last.new.push_str(&change.new);
            last.after = change.after;
            return;
        }
        self.undo.push(change);
        const MOST: usize = 1000;
        if self.undo.len() > MOST {
            self.undo.remove(0);
        }
    }

    /// End what an input method composes, and record it as one change.
    fn finish_composing(&mut self) {
        self.marked = None;
        let Some(before) = self.before.take() else {
            return;
        };
        let text = std::mem::replace(&mut self.text, before.text);
        let after = std::mem::replace(&mut self.selection, before.selection);
        if self.text == text {
            self.selection = after;
        } else {
            let (start, old_end, new_end) = difference(&self.text, &text);
            self.change(start..old_end, &text[start..new_end], after);
        }
    }

    fn step_history(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_composing();
        let from = if back { &mut self.undo } else { &mut self.redo };
        let Some(change) = from.pop() else {
            return;
        };
        let (gone, put, selection) = if back {
            (&change.new, &change.old, &change.before)
        } else {
            (&change.old, &change.new, &change.after)
        };
        self.text
            .replace_range(change.at..change.at + gone.len(), put);
        self.selection = selection.clone();
        self.reversed = false;
        self.column = None;
        self.follow = true;
        if back {
            self.redo.push(change);
        } else {
            self.undo.push(change);
        }
        self.edited(window, cx);
    }

    /// Type `new` over `range`.
    fn insert(
        &mut self,
        range: Range<usize>,
        new: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.enabled || self.read_only {
            return;
        }
        let new = if self.many {
            new.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            new.replace("\r\n", " ").replace(['\n', '\r'], " ")
        };
        if new.is_empty() && range.is_empty() {
            return;
        }
        let end = range.start + new.len();
        if self.before.is_some() {
            self.text.replace_range(range, &new);
            self.selection = end..end;
            self.finish_composing();
        } else {
            self.change(range, &new, end..end);
        }
        self.edited(window, cx);
    }

    /// Tell the program, once whatever holds the editor now lets go of it.
    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        cx.notify();
        let (key, shared) = (self.key, self.shared.clone());
        window.defer(cx, move |window, cx| {
            let _ = shared
                .app
                .update(cx, |view, cx| view.edited(key, window, cx));
        });
    }

    /// Take `text` instead of all there is.
    pub fn replace(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        // What an input method composes belongs to the person.
        if self.marked.is_none() {
            self.insert(0..self.text.len(), text, window, cx);
        }
    }

    fn before(&self, at: usize, word: bool) -> usize {
        let head = &self.text[..at];
        if word {
            return head
                .split_word_bound_indices()
                .rfind(|(_, word)| !word.trim().is_empty())
                .map_or(0, |(start, _)| start);
        }
        head.grapheme_indices(true)
            .next_back()
            .map_or(0, |(start, _)| start)
    }

    fn after(&self, at: usize, word: bool) -> usize {
        let tail = &self.text[at..];
        if word {
            return tail
                .split_word_bound_indices()
                .find(|(_, word)| !word.trim().is_empty())
                .map_or(self.text.len(), |(start, word)| at + start + word.len());
        }
        tail.graphemes(true)
            .next()
            .map_or(at, |first| at + first.len())
    }

    /// The visual row of `at`, and its place across.
    fn spot(&self, at: usize) -> Point<Pixels> {
        let Some(laid) = &self.laid else {
            return Point::default();
        };
        let line = laid
            .lines
            .iter()
            .rfind(|line| line.start <= at)
            .unwrap_or(&laid.lines[0]);
        let inside = line
            .shaped
            .position_for_index(at - line.start, laid.height)
            .unwrap_or_default();
        point(inside.x, inside.y + laid.height * line.row as f32)
    }

    /// The text position nearest to a point of the laid out text.
    fn at(&self, spot: Point<Pixels>) -> usize {
        let Some(laid) = &self.laid else {
            return 0;
        };
        if self.text.is_empty() || spot.y < px(0.) {
            return 0;
        }
        let row = (spot.y / laid.height) as usize;
        if row >= laid.rows {
            return self.text.len();
        }
        let line = laid
            .lines
            .iter()
            .rfind(|line| line.row <= row)
            .unwrap_or(&laid.lines[0]);
        let inside = point(spot.x.max(px(0.)), spot.y - laid.height * line.row as f32);
        let (Ok(at) | Err(at)) = line.shaped.closest_index_for_position(inside, laid.height);
        // A turn can have changed the text since it was laid out.
        self.text
            .floor_char_boundary(line.start + at.min(line.shaped.len()))
    }

    /// Where the caret is after moving up or down by `rows`.
    fn vertical(&mut self, rows: f32) -> (usize, Pixels) {
        let spot = self.spot(self.caret());
        let height = self.laid.as_ref().map_or(px(1.), |laid| laid.height);
        let column = self.column.unwrap_or(spot.x);
        // The middle of the row, so that rounding can't pick its neighbor.
        let to = point(column, spot.y + height * (rows + 0.5));
        (self.at(to), column)
    }

    fn row_ends(&self) -> (usize, usize) {
        let spot = self.spot(self.caret());
        let height = self.laid.as_ref().map_or(px(1.), |laid| laid.height);
        let y = spot.y + height / 2.;
        (self.at(point(px(0.), y)), self.at(point(px(1e6), y)))
    }

    fn copy(&self, cx: &mut App) {
        if !self.selection.is_empty() {
            let item = ClipboardItem::new_string(self.selected().to_owned());
            cx.write_clipboard(ClipboardKind::Standard, item);
        }
    }

    /// Act on a key that edits or moves. Answers whether it was one.
    pub fn key(&mut self, stroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // An input method has the first say while it composes.
        if self.marked.is_some() {
            return false;
        }
        let command = self.shared.host.primary_is_command();
        let held = stroke.modifiers;
        let (primary, other, word) = if command {
            (held.platform, held.control, held.alt)
        } else {
            (held.control, held.platform, held.control)
        };
        if other || held.function {
            return false;
        }
        let shift = held.shift;
        let caret = self.caret();
        let erase = |editor: &mut Self, to: usize, window: &mut Window, cx: &mut Context<Self>| {
            let range = if editor.selection.is_empty() {
                caret.min(to)..caret.max(to)
            } else {
                editor.selection.clone()
            };
            editor.insert(range, "", window, cx);
        };
        if primary && !(held.alt && !command) {
            match stroke.key.as_str() {
                "a" => self.select_all(window, cx),
                "c" => self.copy(cx),
                "x" => {
                    if self.enabled && !self.read_only {
                        self.copy(cx);
                        let range = self.selection.clone();
                        self.insert(range, "", window, cx);
                    }
                }
                // A browser gives a page the clipboard only with its own event,
                // which comes when nobody takes the key.
                "v" if cfg!(target_family = "wasm") => return false,
                "v" => {
                    let text = cx
                        .read_clipboard(ClipboardKind::Standard)
                        .and_then(|item| item.text());
                    if let Some(text) = text {
                        let range = self.selection.clone();
                        self.insert(range, &text, window, cx);
                    }
                }
                "z" if self.enabled && !self.read_only => self.step_history(!shift, window, cx),
                "y" if !command && self.enabled && !self.read_only => {
                    self.step_history(false, window, cx)
                }
                "home" | "up" if command || stroke.key == "home" => self.go(0, shift, window, cx),
                "end" | "down" if command || stroke.key == "end" => {
                    self.go(self.text.len(), shift, window, cx)
                }
                "left" if command => {
                    let start = self.row_ends().0;
                    self.go(start, shift, window, cx)
                }
                "right" if command => {
                    let end = self.row_ends().1;
                    self.go(end, shift, window, cx)
                }
                "left" => self.go(self.before(caret, true), shift, window, cx),
                "right" => self.go(self.after(caret, true), shift, window, cx),
                "backspace" => erase(self, self.before(caret, true), window, cx),
                "delete" => erase(self, self.after(caret, true), window, cx),
                _ => return false,
            }
            return true;
        }
        if held.alt && !command {
            return false;
        }
        let page = {
            let height = self.laid.as_ref().map_or(px(1.), |laid| laid.height);
            (self.bounds.size.height / height).floor().max(1.)
        };
        let mut vertical = |editor: &mut Self, rows: f32| {
            let (to, column) = editor.vertical(rows);
            editor.go(to, shift, window, cx);
            editor.column = Some(column);
        };
        match stroke.key.as_str() {
            "up" if self.many => vertical(self, -1.),
            "down" if self.many => vertical(self, 1.),
            "pageup" if self.many => vertical(self, -page),
            "pagedown" if self.many => vertical(self, page),
            "left" if !shift && !self.selection.is_empty() && !word => {
                self.go(self.selection.start, false, window, cx)
            }
            "right" if !shift && !self.selection.is_empty() && !word => {
                self.go(self.selection.end, false, window, cx)
            }
            "left" => self.go(self.before(caret, word), shift, window, cx),
            "right" => self.go(self.after(caret, word), shift, window, cx),
            "home" => {
                let start = self.row_ends().0;
                self.go(start, shift, window, cx)
            }
            "end" => {
                let end = self.row_ends().1;
                self.go(end, shift, window, cx)
            }
            "backspace" => erase(self, self.before(caret, word), window, cx),
            "delete" => erase(self, self.after(caret, word), window, cx),
            "enter" if self.many => {
                let range = self.selection.clone();
                self.insert(range, "\n", window, cx)
            }
            "enter" => {
                let (key, shared) = (self.key, self.shared.clone());
                window.defer(cx, move |window, cx| {
                    shared.say(
                        key,
                        "submit",
                        crate::view::Say::Word(String::new()),
                        window,
                        cx,
                    )
                });
            }
            _ => return false,
        }
        true
    }

    /// Select with the pointer: by letter, by word at two clicks, and by line
    /// at three.
    pub fn press(&mut self, press: Press, window: &mut Window, cx: &mut Context<Self>) {
        let spot = press.at - self.bounds.origin + self.scroll;
        match press.phase {
            Phase::Down if press.clicks == 2 => {
                let at = self.at(spot);
                let word = self
                    .text
                    .split_word_bound_indices()
                    .find(|(start, word)| at < start + word.len())
                    .map(|(start, word)| start..start + word.len())
                    .unwrap_or(at..at);
                self.select(word, false, window, cx);
            }
            Phase::Down if press.clicks > 2 => {
                let at = self.at(spot);
                let start = self.text[..at].rfind('\n').map_or(0, |end| end + 1);
                let end = self.text[at..]
                    .find('\n')
                    .map_or(self.text.len(), |end| at + end);
                self.select(start..end, false, window, cx);
            }
            Phase::Down => {
                let at = self.at(spot);
                self.go(at, press.modifiers.shift, window, cx);
            }
            Phase::Move if press.clicks == 1 => {
                let at = self.at(spot);
                if at != self.caret() {
                    self.go(at, true, window, cx);
                }
            }
            _ => {}
        }
    }

    /// Lay the text out, keeping the lines that are as they were.
    fn lay_out(&mut self, look: Look, height: Pixels, window: &mut Window) {
        let shown = if self.text.is_empty() {
            self.placeholder.to_string()
        } else {
            self.text.clone()
        };
        let old = self
            .laid
            .take()
            .filter(|laid| laid.look == look && laid.height == height);
        if let Some(laid) = &old
            && laid.text == shown
            && self.marked.is_none()
            && !laid.lines.iter().any(|line| line.composed)
        {
            self.laid = old;
            return;
        }
        let known = old.map(|laid| laid.lines).unwrap_or_default();
        let count = shown.split('\n').count();
        let marked = self.marked.clone();
        let (mut start, mut row) = (0, 0);
        let mut lines = Vec::with_capacity(count);
        for (index, text) in shown.split('\n').enumerate() {
            let composed = marked
                .as_ref()
                .is_some_and(|marked| marked.start <= start + text.len() && marked.end >= start);
            // Lines before a change keep their index, and lines after it keep
            // their distance from the end.
            let same = [Some(index), (known.len() + index).checked_sub(count)]
                .into_iter()
                .flatten()
                .filter_map(|index| known.get(index))
                .find(|line| line.shaped.text.as_ref() == text && !composed && !line.composed)
                .map(|line| line.shaped.clone());
            let shaped = same.unwrap_or_else(|| {
                let runs = runs(text, start, &look, marked.as_ref());
                let mut shaped = window
                    .text_system()
                    .shape_text(SharedString::from(text), look.size, &runs, look.width, None)
                    .unwrap_or_default();
                Rc::new(if shaped.is_empty() {
                    WrappedLine::default()
                } else {
                    shaped.remove(0)
                })
            });
            let rows = shaped.row_count().max(1);
            lines.push(Line {
                start,
                row,
                shaped,
                composed,
            });
            start += text.len() + 1;
            row += rows;
        }
        self.laid = Some(Laid {
            look,
            text: shown,
            lines,
            rows: row,
            height,
        });
    }

    fn extent(&self) -> (Pixels, Pixels) {
        let Some(laid) = &self.laid else {
            return (px(0.), px(0.));
        };
        let width = laid
            .lines
            .iter()
            .map(|line| line.shaped.width())
            .fold(px(0.), Pixels::max);
        (width, laid.height * laid.rows as f32)
    }

    pub fn reach(&self) -> Reach {
        Reach {
            offset: self.scroll.y,
            most: (self.extent().1 - self.bounds.size.height).max(px(0.)),
            view: self.bounds.size.height,
        }
    }

    pub fn scroll_to(&mut self, offset: Pixels, cx: &mut Context<Self>) {
        let most = self.reach().most;
        self.scroll.y = offset.clamp(px(0.), most);
        self.follow = false;
        cx.notify();
    }

    /// Keep the scroll inside the text, and the caret in view after it moved.
    fn settle(&mut self, bounds: Bounds<Pixels>) {
        self.bounds = bounds;
        let (width, height) = self.extent();
        let row = self.laid.as_ref().map_or(px(0.), |laid| laid.height);
        if std::mem::take(&mut self.follow) {
            let caret = self.spot(self.caret());
            let keep = |offset: Pixels, from: Pixels, to: Pixels, view: Pixels| {
                offset.max(to - view).min(from)
            };
            self.scroll.x = keep(self.scroll.x, caret.x, caret.x + CARET, bounds.size.width);
            self.scroll.y = keep(self.scroll.y, caret.y, caret.y + row, bounds.size.height);
        }
        let most = |text: Pixels, view: Pixels| (text - view).max(px(0.));
        self.scroll.x = self
            .scroll
            .x
            .clamp(px(0.), most(width + CARET, bounds.size.width));
        self.scroll.y = self
            .scroll
            .y
            .clamp(px(0.), most(height, bounds.size.height));
        if self.many {
            self.scroll.x = px(0.);
        }
    }

    fn to_utf16(&self, at: usize) -> usize {
        self.text[..at].encode_utf16().count()
    }

    fn at_utf16(&self, at: usize) -> usize {
        let mut units = 0;
        for (index, letter) in self.text.char_indices() {
            if units >= at {
                return index;
            }
            units += letter.len_utf16();
        }
        self.text.len()
    }

    fn range_at_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.at_utf16(range.start)..self.at_utf16(range.end)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.to_utf16(range.start)..self.to_utf16(range.end)
    }

    /// The boxes behind a range, one to a row.
    fn boxes(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        let Some(laid) = &self.laid else {
            return Vec::new();
        };
        let (from, to) = (self.spot(range.start), self.spot(range.end));
        let rows = ((to.y - from.y) / laid.height).round() as usize;
        (0..=rows)
            .map(|row| {
                let y = from.y + laid.height * row as f32;
                let left = if row == 0 { from.x } else { px(0.) };
                let right = if row == rows {
                    to.x
                } else {
                    // A row that goes on shows a little more than its text.
                    let end = self.at(point(px(1e6), y + laid.height / 2.));
                    let spot = self.spot(end);
                    if spot.y == y {
                        spot.x + px(4.)
                    } else {
                        self.bounds.size.width
                    }
                };
                Bounds::new(
                    point(left, y),
                    size((right - left).max(px(0.)), laid.height),
                )
            })
            .collect()
    }
}

const CARET: Pixels = px(1.5);

/// Where `new` starts to differ from `old`, and where that ends in each.
fn difference(old: &str, new: &str) -> (usize, usize, usize) {
    let same = |pairs: &mut dyn Iterator<Item = (char, char)>| {
        pairs
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum::<usize>()
    };
    let head = same(&mut old.chars().zip(new.chars()));
    let tail = same(&mut old[head..].chars().rev().zip(new[head..].chars().rev()));
    (head, old.len() - tail, new.len() - tail)
}

fn runs(text: &str, start: usize, look: &Look, marked: Option<&Range<usize>>) -> Vec<TextRun> {
    let run = |len: usize, underlined: bool| TextRun {
        len,
        font: look.font.clone(),
        color: look.color,
        background_color: None,
        underline: underlined.then_some(UnderlineStyle {
            color: Some(look.color),
            thickness: px(1.),
            wavy: false,
        }),
        strikethrough: None,
    };
    let inside = |at: usize| at.clamp(start, start + text.len()) - start;
    let (from, to) = marked.map_or((0, 0), |marked| (inside(marked.start), inside(marked.end)));
    [
        run(from, false),
        run(to - from, true),
        run(text.len() - to, false),
    ]
    .into_iter()
    .filter(|run| run.len > 0)
    .collect()
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_at_utf16(&range);
        adjusted.replace(self.range_to_utf16(&range));
        Some(self.text[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selection),
            reversed: self.reversed,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked
            .as_ref()
            .map(|marked| self.range_to_utf16(marked))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_some() {
            self.finish_composing();
            self.edited(window, cx);
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|range| self.range_at_utf16(&range))
            .or(self.marked.clone())
            .unwrap_or(self.selection.clone());
        self.marked = None;
        self.insert(range, text, window, cx);
        if self.before.is_some() {
            // There was nothing to insert.
            self.finish_composing();
            self.edited(window, cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.enabled || self.read_only {
            return;
        }
        let range = range
            .map(|range| self.range_at_utf16(&range))
            .or(self.marked.clone())
            .unwrap_or(self.selection.clone());
        let start = range.start;
        let end = start + text.len();
        if self.before.is_none() {
            self.before = Some(Before {
                text: self.text.clone(),
                selection: self.selection.clone(),
            });
        }
        self.text.replace_range(range, text);
        self.selection = end..end;
        self.reversed = false;
        self.column = None;
        self.follow = true;
        self.marked = (!text.is_empty()).then_some(start..end);
        if let Some(selected) = selected {
            let base = self.to_utf16(start);
            let most = text.encode_utf16().count();
            self.selection = self
                .range_at_utf16(&(base + selected.start.min(most)..base + selected.end.min(most)));
        }
        if self.marked.is_none() {
            self.finish_composing();
            self.edited(window, cx);
            return;
        }
        // The program hears of it when the person has settled on a text.
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_at_utf16(&range);
        let mut first = *self.boxes(range).first()?;
        first.origin += bounds.origin - self.scroll;
        Some(first)
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let at = self.at(at - self.bounds.origin + self.scroll);
        Some(self.to_utf16(at))
    }
}

/// The text of an editor. It measures itself unless it `fills` a height that
/// is known.
pub struct EditorText {
    pub editor: Entity<Editor>,
    pub fills: bool,
    pub faint: Hsla,
    pub accent: Hsla,
}

impl EditorText {
    fn look(&self, width: Option<Pixels>, window: &Window, cx: &App) -> Look {
        let style = window.text_style();
        let editor = self.editor.read(cx);
        Look {
            font: style.font(),
            size: style.font_size.to_pixels(window.rem_size()),
            color: if editor.text.is_empty() {
                self.faint
            } else {
                style.color
            },
            width: width.filter(|_| editor.many),
        }
    }
}

/// How many rows a text area shows at least.
const LEAST_ROWS: usize = 3;

impl Element for EditorText {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    no_identity!();

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let height = window.line_height();
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.min_size.width = px(0.).into();
        if !self.editor.read(cx).many {
            style.size.height = height.into();
            return (window.request_layout(style, [], cx), ());
        }
        if self.fills {
            style.size.height = relative(1.).into();
            style.min_size.height = px(0.).into();
            return (window.request_layout(style, [], cx), ());
        }
        let editor = self.editor.clone();
        let look = self.look(None, window, cx);
        let layout = window.request_measured_layout(style, move |known, room, window, cx| {
            let width = known.width.unwrap_or(match room.width {
                gpui::AvailableSpace::Definite(width) => width,
                _ => px(200.),
            });
            let look = Look {
                width: Some(width),
                ..look.clone()
            };
            let rows = editor.update(cx, |editor, _| {
                editor.lay_out(look, height, window);
                editor.laid.as_ref().map_or(1, |laid| laid.rows)
            });
            size(width, height * rows.max(LEAST_ROWS) as f32)
        });
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        let height = window.line_height();
        let look = self.look(Some(bounds.size.width), window, cx);
        self.editor.update(cx, |editor, _| {
            editor.lay_out(look, height, window);
            editor.settle(bounds);
        });
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let editor = self.editor.read(cx);
        let focus = editor.focus.clone();
        if editor.enabled {
            window.set_cursor_style(CursorStyle::IBeam, hitbox);
            if !editor.read_only {
                let handler = ElementInputHandler::new(bounds, self.editor.clone());
                window.handle_input(&focus, handler, cx);
            }
        }
        let editor = self.editor.read(cx);
        let origin = bounds.origin - editor.scroll;
        let focused = focus.is_focused(window);
        let marks = if editor.selection.is_empty() || !focused {
            Vec::new()
        } else {
            editor.boxes(editor.selection.clone())
        };
        // The caret stands still, so that an idle window draws nothing.
        let caret = (focused && editor.selection.is_empty() && !editor.read_only)
            .then(|| editor.spot(editor.caret()));
        let Some(laid) = &editor.laid else {
            return;
        };
        let height = laid.height;
        let visible = laid
            .lines
            .iter()
            .filter(|line| {
                let top = origin.y + height * line.row as f32;
                let rows = line.shaped.row_count().max(1);
                top < bounds.bottom() && top + height * rows as f32 > bounds.top()
            })
            .map(|line| (line.row, line.shaped.clone()))
            .collect::<Vec<_>>();
        let accent = self.accent;
        let mask = gpui::ContentMask { bounds };
        window.with_content_mask(Some(mask), |window| {
            for mut mark in marks {
                mark.origin += origin;
                window.paint_quad(fill(mark, accent.opacity(0.3)));
            }
            for (row, line) in visible {
                let at = origin + point(px(0.), height * row as f32);
                // It fails only for a glyph that can't be drawn.
                let _ = line.paint(at, height, TextAlign::Left, None, window, cx);
            }
            if let Some(caret) = caret {
                let caret = Bounds::new(origin + caret, size(CARET, height));
                window.paint_quad(fill(caret, accent));
            }
        });
        let editor = self.editor.clone();
        let hitbox = hitbox.clone();
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                return;
            }
            let delta = event.delta.pixel_delta(height, bounds.size);
            editor.update(cx, |editor, cx| {
                let reach = editor.reach();
                let to = (reach.offset - delta.y).clamp(px(0.), reach.most);
                // At its end the wheel goes on to what is around the editor.
                if to != reach.offset {
                    editor.scroll_to(to, cx);
                    cx.stop_propagation();
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{AppView, Host};
    use gpui::{AppContext, TestAppContext};
    use roc_gui_wire::batch::Effect;
    use roc_gui_wire::build::Commands;
    use roc_gui_wire::session::{Program, Session};
    use std::cell::RefCell;

    /// A field whose program keeps what it hears.
    struct Field(Rc<RefCell<Vec<String>>>);

    impl Program for Field {
        fn mount(&mut self, _: &[u8]) -> Vec<u8> {
            let mut out = Commands::new();
            out.element(1, 0, 0, "gui-text-field")
                .attr(1, "value", Some("ab"))
                .listen_with(1, 7, "input", 1, roc_gui_wire::event::policy::EDITED);
            [&[0], out.bytes()].concat()
        }

        fn event(&mut self, _: u32, _: u32, text: &[u8]) -> Vec<u8> {
            let text = String::from_utf8(text.to_vec()).unwrap();
            self.0.borrow_mut().push(text);
            Vec::new()
        }

        fn handles(&mut self, _: u32, _: u32, _: &[u8], _: &[u64]) -> Vec<u8> {
            unreachable!()
        }

        fn collect(&mut self, _: u64, _: &[u8], _: &[u64]) {
            unreachable!()
        }

        fn settle(&mut self) -> Vec<u8> {
            unreachable!()
        }
    }

    struct Strict;

    impl Host for Strict {
        fn perform(&self, effect: Effect, _: &mut App) {
            panic!("the view passed on {effect:?}");
        }

        fn fault(&self, reason: &str, _: &mut App) {
            panic!("{reason}");
        }

        fn primary_is_command(&self) -> bool {
            false
        }
    }

    /// GPUI gives a platform's input method this same handler.
    #[test]
    fn an_input_method_composes_before_the_program_hears() {
        let heard = Rc::new(RefCell::new(Vec::new()));
        let session = Session::mount(Box::new(Field(heard.clone())), &[]).unwrap();
        let session = Rc::new(RefCell::new(session));
        let mut cx = TestAppContext::builder()
            .with_text_system(gpui_platform::current_text_system())
            .with_renderer_factory(gpui_platform::current_headless_renderer)
            .build();
        let window = cx
            .open_headless_window(size(px(400.), px(300.)), |window, cx| {
                cx.new(|cx| AppView::new(session, Rc::new(Strict), window, cx))
            })
            .unwrap();
        let mut step = |act: &dyn Fn(&mut Editor, &mut Window, &mut Context<Editor>)| {
            cx.update_window(window.into(), |_, window, cx| window.draw(cx))
                .unwrap();
            let editor = window
                .update(&mut cx, |view, _, _| {
                    view.shared.editors.borrow().values().next().cloned()
                })
                .unwrap()
                .unwrap();
            cx.update_window(window.into(), |_, window, cx| {
                editor.update(cx, |editor, cx| act(editor, window, cx))
            })
            .unwrap();
            cx.run_until_parked();
        };
        step(&|editor, window, cx| editor.go(1, false, window, cx));
        for text in ["に", "にほ"] {
            step(&|editor, window, cx| {
                editor.replace_and_mark_text_in_range(None, text, None, window, cx);
                assert_eq!(editor.marked_text_range(window, cx).unwrap().start, 1);
            });
        }
        assert!(heard.borrow().is_empty());
        step(&|editor, window, cx| editor.replace_text_in_range(None, "日本", window, cx));
        assert_eq!(*heard.borrow(), ["a日本b"]);
        // Offsets are in UTF-16, where the rocket takes two.
        step(&|editor, window, cx| {
            editor.replace_text_in_range(Some(1..3), "🚀", window, cx);
            let caret = editor.selected_text_range(false, window, cx).unwrap();
            assert_eq!((editor.text(), caret.range), ("a🚀b", 3..3));
        });
        // All that was composed is undone at once.
        step(&|editor, window, cx| editor.step_history(true, window, cx));
        step(&|editor, window, cx| {
            assert_eq!(editor.text(), "a日本b");
            editor.step_history(true, window, cx);
        });
        step(&|editor, _, _| assert_eq!(editor.text(), "ab"));
        // The program has not heard of it, and may tell of something else.
        step(&|editor, window, cx| {
            editor.replace_and_mark_text_in_range(None, "に", None, window, cx);
            editor.show("ab", window, cx);
            assert!(editor.is_composing());
            assert!(editor.text().contains('に'));
            editor.show("other", window, cx);
            assert!(!editor.is_composing());
            assert_eq!(editor.text(), "other");
        });
    }
}
