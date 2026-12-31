//! The page for a person who can't see the canvas: one element for each that
//! the view has in sight, transparent and laid over it.
//!
//! The mirror follows `News`, so it writes only what changed. What assistive
//! technology does to an element goes to `AppView::ask`. A key pressed on one
//! goes to GPUI's own text area, which hears every key of the page.
//!
//! The browser's focus is on the element that the view's focus is on, but
//! for text. There it stays on GPUI's text area, where an input method and a
//! screen reader find the text and the caret. That element is given the
//! field's name and its place.

use crate::app::sentence;
use gpui::{App, ApplicationHandle, Bounds, Context, Pixels, Window, WindowHandle};
use roc_gui_view::assist::{Ask, Spoken};
use roc_gui_view::{AppView, Typing};
use roc_gui_wire::tree::{Key, ROOT};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use web_sys::{
    CompositionEvent, Document, Element, Event, HtmlElement, KeyboardEvent, KeyboardEventInit,
};

/// The ids of the elements that `index.html` styles.
pub const MIRROR: &str = "roc-gui-mirror";
const TYPING: &str = "roc-gui-typing";

/// How an element's role is written, and what holds it.
#[derive(Clone, Copy, PartialEq)]
enum Form {
    /// One element that holds its children.
    Plain,
    /// The element stands between its two children.
    Between,
    /// A button, and beside it a panel for the children while it is open.
    Opener(&'static str),
    /// The first child, and a panel for the others.
    Beside,
    /// The element is alone in another, where something can stand beside it.
    Boxed,
}

/// The elements of one node.
struct Held {
    form: Form,
    /// What the element around it holds.
    outer: Element,
    /// What is spoken of. It is `outer` when nothing else is there.
    face: Element,
    /// What holds the children, or the panel that does.
    body: Element,
    panel: Option<Element>,
    close: Option<Element>,
    children: Vec<Key>,
    told: Spoken,
}

impl Held {
    /// The element that holds the child at `at`, and what it goes before.
    fn home(&self, at: usize) -> (&Element, Option<&Element>) {
        match (self.form, &self.panel) {
            (Form::Between, _) if at == 0 => (&self.body, Some(&self.face)),
            (Form::Beside, panel) if at == 0 => (&self.body, panel.as_ref()),
            (_, Some(panel)) => (panel, None),
            _ => (&self.body, None),
        }
    }
}

/// Which element has the browser's focus.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Focus {
    /// No control: the mirror itself.
    Rest,
    Face(Key),
    Typing(Key),
}

pub struct Mirror {
    document: Document,
    root: HtmlElement,
    /// GPUI's text area. It has been there since the window opened.
    typing: OnceCell<HtmlElement>,
    held: RefCell<HashMap<Key, Held>>,
    focus: Cell<Focus>,
    /// The field that is typed into, and where its caret was.
    typed: Cell<Option<(Key, Bounds<Pixels>)>>,
    /// Focus moves because the mirror moves it.
    moving: Cell<bool>,
    /// How often the page was changed, which must follow what changed.
    writes: Cell<u64>,
    app: OnceCell<ApplicationHandle>,
    window: Rc<Cell<Option<WindowHandle<AppView>>>>,
}

fn complain(reason: &str) {
    let reason = format!("roc-gui: the page's accessible elements are not up to date: {reason}");
    web_sys::console::error_1(&reason.into());
}

fn html(element: Element) -> HtmlElement {
    element.unchecked_into()
}

fn px(side: Pixels) -> f32 {
    side.into()
}

/// The element and role that a node is mirrored as.
fn shape(spoken: &Spoken) -> (Form, &'static str, Option<&'static str>) {
    match spoken.role {
        "window" => (Form::Plain, "div", Some("main")),
        "scroll" => (Form::Plain, "div", Some("group")),
        "split" => (Form::Between, "div", Some("separator")),
        "list" => (Form::Plain, "div", Some("list")),
        "popover" => (Form::Beside, "div", None),
        "dialog" => (Form::Plain, "div", Some("dialog")),
        "button" => (Form::Plain, "button", None),
        "checkbox" => (Form::Plain, "button", Some("checkbox")),
        "switch" => (Form::Plain, "button", Some("switch")),
        "textbox" if spoken.many => (Form::Boxed, "textarea", None),
        "textbox" => (Form::Boxed, "input", None),
        "slider" => (Form::Plain, "input", None),
        "select" => (Form::Opener("listbox"), "button", Some("combobox")),
        "option" => (Form::Plain, "div", Some("option")),
        "tabs" => (Form::Plain, "div", Some("tablist")),
        "tab" => (Form::Boxed, "div", Some("tab")),
        "menu" => (Form::Opener("menu"), "button", None),
        "menuitem" => (Form::Plain, "div", Some("menuitem")),
        "image" => (Form::Plain, "div", Some("img")),
        "canvas" => (Form::Plain, "div", Some("graphics-document")),
        "shape" => (Form::Plain, "div", Some("graphics-object")),
        // A group is one once it has a name, and text speaks for itself.
        _ => (Form::Plain, "div", None),
    }
}

/// Do something once the browser is done with what it does now.
fn later(act: impl FnOnce() + 'static) -> Result<(), JsValue> {
    let window = web_sys::window().ok_or("this module runs only in a page")?;
    let act = Closure::once_into_js(act);
    window.set_timeout_with_callback(act.unchecked_ref())?;
    Ok(())
}

fn hear(
    on: &web_sys::EventTarget,
    name: &str,
    act: impl FnMut(Event) + 'static,
) -> Result<(), JsValue> {
    // The mirror lasts as long as the page.
    let heard = Closure::<dyn FnMut(Event)>::new(act).into_js_value();
    on.add_event_listener_with_callback(name, heard.unchecked_ref())
}

/// The value of a form element.
fn value_of(element: &Element) -> Option<String> {
    let value = js_sys::Reflect::get(element, &"value".into()).ok()?;
    value.as_string()
}

fn node_of(element: &Element, mark: char) -> Option<Key> {
    element.id().strip_prefix(mark)?.parse().ok()
}

impl Mirror {
    pub fn new(window: Rc<Cell<Option<WindowHandle<AppView>>>>) -> Result<Rc<Self>, JsValue> {
        let document = web_sys::window()
            .and_then(|window| window.document())
            .ok_or("this module runs only in a page")?;
        let root = html(document.create_element("div")?);
        root.set_id(MIRROR);
        root.set_tab_index(-1);
        document
            .body()
            .ok_or("the page has no body")?
            .append_child(&root)?;
        let top = Held {
            form: Form::Plain,
            outer: root.clone().into(),
            face: root.clone().into(),
            body: root.clone().into(),
            panel: None,
            close: None,
            children: Vec::new(),
            told: Spoken::default(),
        };
        Ok(Rc::new(Self {
            document,
            root,
            typing: OnceCell::new(),
            held: RefCell::new(HashMap::from([(ROOT, top)])),
            focus: Cell::new(Focus::Rest),
            typed: Cell::default(),
            moving: Cell::new(false),
            writes: Cell::new(0),
            app: OnceCell::new(),
            window,
        }))
    }

    /// Hear what assistive technology does. `app` must be running.
    pub fn listen(self: &Rc<Self>, app: ApplicationHandle) -> Result<(), JsValue> {
        let _ = self.app.set(app);
        for (name, act) in [
            ("click", Self::clicked as fn(&Rc<Self>, &Element, &Event)),
            ("focusin", Self::focused),
            ("input", Self::written),
            ("keydown", Self::pressed),
            ("keyup", Self::pressed),
        ] {
            let this = self.clone();
            hear(&self.root, name, move |event| {
                let at = event.target().and_then(|at| at.dyn_into::<Element>().ok());
                if let Some(at) = at {
                    act(&this, &at, &event);
                }
            })?;
        }
        Ok(())
    }

    /// How often the mirror changed the page.
    pub fn writes(&self) -> u64 {
        self.writes.get()
    }

    /// Bring the page up to what the view shows now.
    pub fn follow(self: &Rc<Self>, view: &AppView, window: &Window, cx: &App) {
        if let Err(error) = self
            .take_in(view, window)
            .and_then(|()| self.follow_typing(view, window, cx))
        {
            complain(&sentence(error));
        }
    }

    fn take_in(self: &Rc<Self>, view: &AppView, window: &Window) -> Result<(), JsValue> {
        let news = view.news(window);
        if !news.is_empty() {
            for &key in &news.removed {
                self.forget(key);
            }
            for &key in &news.spoken {
                if self.held.borrow().contains_key(&key) {
                    self.say(key, view)?;
                    self.closer(key)?;
                }
            }
            for &key in &news.inside {
                if self.held.borrow().contains_key(&key) {
                    self.fill(key, view, window)?;
                }
            }
            for &key in &news.placed {
                self.place(key, view)?;
            }
        }
        self.follow_focus(view, window)
    }

    fn wrote(&self) {
        self.writes.set(self.writes.get() + 1);
    }

    fn set(&self, on: &Element, name: &str, value: Option<&str>) -> Result<(), JsValue> {
        self.wrote();
        match value {
            Some(value) => on.set_attribute(name, value),
            None => on.remove_attribute(name),
        }
    }

    fn element(&self, tag: &str) -> Result<Element, JsValue> {
        self.wrote();
        self.document.create_element(tag)
    }

    /// Forget a node and all that is mirrored below it.
    fn forget(&self, key: Key) {
        let mut pending = vec![key];
        let mut outermost = true;
        while let Some(key) = pending.pop() {
            let Some(held) = self.held.borrow_mut().remove(&key) else {
                continue;
            };
            if std::mem::take(&mut outermost) {
                self.wrote();
                held.outer.remove();
            }
            pending.extend(held.children);
        }
    }

    /// Have the children of `key` that are in sight, and no others.
    fn fill(&self, key: Key, view: &AppView, window: &Window) -> Result<(), JsValue> {
        let now = view.in_sight(key, window);
        let (before, rows) = match self.held.borrow_mut().get_mut(&key) {
            Some(held) => (
                std::mem::replace(&mut held.children, now.clone()),
                held.told.role == "list",
            ),
            None => return Ok(()),
        };
        // Children at both ends that stay as they are need no look.
        let same = |(a, b): &(&Key, &Key)| a == b && self.held.borrow().contains_key(a);
        let head = before.iter().zip(&now).take_while(same).count();
        let (old, new) = (&before[head..], &now[head..]);
        let tail = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take_while(same)
            .count();
        let (old, new) = (&old[..old.len() - tail], &new[..new.len() - tail]);
        let kept: std::collections::HashSet<_> = new.iter().collect();
        for gone in old.iter().filter(|key| !kept.contains(key)) {
            self.forget(*gone);
        }
        self.panel(key)?;
        if rows {
            // Rows that stay may be at another place in the list.
            for &row in now[..head].iter().chain(&now[now.len() - tail..]) {
                self.say(row, view)?;
            }
        }
        // From the last to the first, so that each knows what it goes before.
        for at in (head..now.len() - tail).rev() {
            let child = now[at];
            if !self.held.borrow().contains_key(&child) {
                self.build(child, view, window)?;
            }
            let next = now.get(at + 1).copied();
            let held = self.held.borrow();
            let (Some(own), Some(around)) = (held.get(&child), held.get(&key)) else {
                continue;
            };
            let (home, end) = around.home(at);
            // Only the divider of a split has a place of its own in the body.
            let next = next.filter(|_| around.form != Form::Between || at > 0);
            let before = next
                .and_then(|next| held.get(&next))
                .map(|next| &next.outer)
                .filter(|next| next.parent_element().as_ref() == Some(home))
                .or(end);
            if own.outer.parent_element().as_ref() != Some(home)
                || own.outer.next_element_sibling().as_ref() != before
            {
                self.wrote();
                home.insert_before(&own.outer, before.map(AsRef::as_ref))?;
            }
        }
        Ok(())
    }

    /// Make a panel for what is open, or take away that of what closed.
    fn panel(&self, key: Key) -> Result<(), JsValue> {
        let mut held = self.held.borrow_mut();
        let Some(held) = held.get_mut(&key) else {
            return Ok(());
        };
        let role = match held.form {
            Form::Opener(role) => (held.told.expanded == Some(true)).then_some(role),
            Form::Beside => (held.children.len() > 1).then_some("dialog"),
            _ => return Ok(()),
        };
        if role.is_some() == held.panel.is_some() {
            return Ok(());
        }
        let Some(role) = role else {
            if let Some(panel) = held.panel.take() {
                self.wrote();
                panel.remove();
            }
            return Ok(());
        };
        let panel = self.element("div")?;
        let name = &held.told.name;
        if role != "dialog" || !name.is_empty() {
            self.set(&panel, "role", Some(role))?;
        }
        if !name.is_empty() {
            self.set(&panel, "aria-label", Some(name))?;
        }
        self.wrote();
        held.body.append_child(&panel)?;
        held.panel = Some(panel);
        Ok(())
    }

    /// Mirror a node and all that is in sight below it.
    fn build(&self, key: Key, view: &AppView, window: &Window) -> Result<(), JsValue> {
        let Some(spoken) = view.spoken(key) else {
            return Ok(());
        };
        let (form, tag, role) = shape(&spoken);
        let face = self.element(tag)?;
        face.set_id(&format!("n{key}"));
        if let Some(role) = role {
            self.set(&face, "role", Some(role))?;
        }
        if spoken.role == "slider" {
            self.set(&face, "type", Some("range"))?;
        }
        if spoken.role == "scroll" {
            self.set(&face, "aria-roledescription", Some("scroll area"))?;
        }
        if spoken.role == "dialog" {
            self.set(&face, "aria-modal", Some("true"))?;
        }
        if let Form::Opener(role) = form {
            self.set(&face, "aria-haspopup", Some(role))?;
        }
        if spoken.focusable || matches!(spoken.role, "tab" | "option" | "menuitem" | "dialog") {
            self.set(&face, "tabindex", Some("-1"))?;
        }
        let alone = matches!(form, Form::Plain | Form::Beside);
        let outer = if alone && spoken.row.is_none() {
            face.clone()
        } else {
            let outer = self.element("div")?;
            outer.append_child(&face)?;
            outer
        };
        if spoken.row.is_some() {
            self.set(&outer, "role", Some("listitem"))?;
        }
        let held = Held {
            form,
            body: if alone { face.clone() } else { outer.clone() },
            outer,
            face,
            panel: None,
            close: None,
            children: Vec::new(),
            told: Spoken::default(),
        };
        self.held.borrow_mut().insert(key, held);
        self.say(key, view)?;
        self.closer(key)?;
        self.place(key, view)?;
        self.fill(key, view, window)
    }

    /// Write what is spoken of a node, where it is not what was said before.
    fn say(&self, key: Key, view: &AppView) -> Result<(), JsValue> {
        let Some(now) = view.spoken(key) else {
            return Ok(());
        };
        let mut held = self.held.borrow_mut();
        let Some(held) = held.get_mut(&key) else {
            return Ok(());
        };
        let before = std::mem::replace(&mut held.told, now.clone());
        let fresh = before.role.is_empty();
        let face = &held.face;
        let state = |name, now: Option<bool>, before: Option<bool>| {
            if now == before {
                return Ok(());
            }
            let word = now.map(|on| if on { "true" } else { "false" });
            self.set(face, name, word)
        };
        state("aria-checked", now.checked, before.checked)?;
        state("aria-pressed", now.pressed, before.pressed)?;
        state("aria-selected", now.selected, before.selected)?;
        state("aria-expanded", now.expanded, before.expanded)?;
        let off = |enabled: bool| (!enabled).then_some(true);
        // It stays in reach, so that a person learns that it is there.
        state(
            "aria-disabled",
            off(now.enabled),
            off(before.enabled || fresh),
        )?;
        let on = |set: bool| set.then_some("");
        if now.read_only != before.read_only {
            self.set(face, "readonly", on(now.read_only))?;
        }
        if now.name != before.name {
            self.name(held, &now)?;
        }
        let face = &held.face;
        match now.role {
            "textbox" => {
                if now.placeholder != before.placeholder {
                    self.set(face, "placeholder", Some(&now.placeholder))?;
                }
                if now.value != before.value {
                    self.show(face, now.value.as_deref())?;
                }
            }
            "slider" if now.range != before.range => {
                let [value, min, max, step] = now.range.unwrap_or_default();
                for (name, number) in [("min", min), ("max", max), ("step", step)] {
                    self.set(face, name, Some(&number.to_string()))?;
                }
                self.show(face, Some(&value.to_string()))?;
            }
            "split" if now.range != before.range => {
                let [value, min, max, _] = now.range.unwrap_or_default();
                self.set(face, "aria-valuenow", Some(&value.to_string()))?;
                self.set(face, "aria-valuemin", Some(&min.to_string()))?;
                let max = (max < f64::MAX).then(|| max.to_string());
                self.set(face, "aria-valuemax", max.as_deref())?;
            }
            "select" if (&now.value, &now.placeholder) != (&before.value, &before.placeholder) => {
                let value = now.value.as_deref().filter(|value| !value.is_empty());
                self.wrote();
                face.set_text_content(value.or(Some(&now.placeholder)));
            }
            _ => {}
        }
        if now.row != before.row
            && let Some((at, count)) = now.row
        {
            self.set(&held.outer, "aria-posinset", Some(&at.to_string()))?;
            self.set(&held.outer, "aria-setsize", Some(&count.to_string()))?;
        }
        Ok(())
    }

    fn name(&self, held: &mut Held, now: &Spoken) -> Result<(), JsValue> {
        let named = (!now.name.is_empty()).then_some(now.name.as_str());
        match now.role {
            "text" | "button" | "checkbox" | "switch" | "tab" | "option" | "menuitem" | "menu" => {
                self.wrote();
                held.face.set_text_content(named);
            }
            // A group that has no name says nothing to a person.
            "group" | "popover" => {
                self.set(&held.face, "role", named.map(|_| "group"))?;
                self.set(&held.face, "aria-label", named)?;
            }
            _ => self.set(&held.face, "aria-label", named)?,
        }
        if let Some(panel) = &held.panel {
            self.set(panel, "aria-label", named)?;
            if now.role == "popover" {
                self.set(panel, "role", named.map(|_| "dialog"))?;
            }
        }
        Ok(())
    }

    /// A tab that a person can close has a button for that beside it.
    fn closer(&self, key: Key) -> Result<(), JsValue> {
        let mut held = self.held.borrow_mut();
        let Some(held) = held.get_mut(&key) else {
            return Ok(());
        };
        if !held.told.closable {
            if let Some(close) = held.close.take() {
                self.wrote();
                close.remove();
            }
            return Ok(());
        }
        let close = match &held.close {
            Some(close) => close.clone(),
            None => {
                let close = self.element("button")?;
                close.set_id(&format!("x{key}"));
                self.set(&close, "tabindex", Some("-1"))?;
                held.outer.append_child(&close)?;
                held.close.insert(close).clone()
            }
        };
        let name = format!("Close {}", held.told.name);
        if close.text_content().as_ref() != Some(&name) {
            self.wrote();
            close.set_text_content(Some(&name));
        }
        Ok(())
    }

    /// Show a value in an element that a person could change.
    fn show(&self, face: &Element, value: Option<&str>) -> Result<(), JsValue> {
        self.wrote();
        js_sys::Reflect::set(face, &"value".into(), &value.unwrap_or_default().into())?;
        Ok(())
    }

    /// Lay the element over what the canvas shows of it.
    fn place(&self, key: Key, view: &AppView) -> Result<(), JsValue> {
        let held = self.held.borrow();
        let (Some(held), Some(place)) = (held.get(&key), view.place(key)) else {
            return Ok(());
        };
        let (at, size) = (place.bounds.origin, place.bounds.size);
        let style = format!(
            "left:{}px;top:{}px;width:{}px;height:{}px",
            px(at.x),
            px(at.y),
            px(size.width),
            px(size.height)
        );
        self.set(&held.face, "style", Some(&style))
    }

    /// Put the browser's focus where the view's is.
    fn follow_focus(self: &Rc<Self>, view: &AppView, window: &Window) -> Result<(), JsValue> {
        let typing = self.typing()?;
        let now = {
            let held = self.held.borrow();
            let known = |key: Option<Key>| key.filter(|key| held.contains_key(key));
            match known(view.focus_point(window)).or_else(|| known(view.focused(window))) {
                Some(key) => match &held[&key].told {
                    told if told.role == "textbox" && told.enabled && !told.read_only => {
                        Focus::Typing(key)
                    }
                    _ => Focus::Face(key),
                },
                None => Focus::Rest,
            }
        };
        let before = self.focus.replace(now);
        if before != now {
            self.lend(before, None)?;
            self.lend(now, Some(TYPING))?;
        }
        if let Focus::Typing(key) = now {
            self.describe(&typing, key)?;
        } else if typing.get_attribute("aria-hidden").is_none() {
            self.set(&typing, "aria-hidden", Some("true"))?;
        }
        let target = {
            let held = self.held.borrow();
            match now {
                Focus::Rest => self.root.clone(),
                Focus::Typing(_) => typing,
                Focus::Face(key) => html(held[&key].face.clone()),
            }
        };
        if self.document.active_element().as_ref() == Some(&target) {
            return Ok(());
        }
        let options = web_sys::FocusOptions::new();
        options.set_prevent_scroll(true);
        self.moving.set(true);
        let moved = target.focus_with_options(&options);
        self.moving.set(false);
        moved
    }

    /// GPUI's text area. GPUI gives it the browser's focus at each press.
    fn typing(self: &Rc<Self>) -> Result<HtmlElement, JsValue> {
        if let Some(typing) = self.typing.get() {
            return Ok(typing.clone());
        }
        let found = self.document.query_selector("body > textarea")?;
        let typing = html(found.ok_or("GPUI made no text area")?);
        if let Some(canvas) = self.document.query_selector("body > canvas")? {
            canvas.set_attribute("aria-hidden", "true")?;
        }
        typing.set_id(TYPING);
        typing.set_tab_index(-1);
        let this = self.clone();
        hear(&typing, "focus", move |_| {
            if !this.moving.get() {
                // GPUI is still busy with the press.
                let this = this.clone();
                let _ = later(move || {
                    this.with_view(|view, window, _| this.follow_focus(view, window));
                });
            }
        })?;
        Ok(self.typing.get_or_init(|| typing).clone())
    }

    /// Have GPUI's text area stand for a text field, or give the place back.
    fn lend(&self, focus: Focus, to: Option<&str>) -> Result<(), JsValue> {
        let held = self.held.borrow();
        if let Focus::Typing(key) = focus
            && let Some(field) = held.get(&key)
        {
            self.set(&field.outer, "aria-owns", to)?;
            self.set(&field.face, "hidden", to.map(|_| ""))?;
        }
        Ok(())
    }

    /// Keep GPUI's text area at the caret and with the field's text.
    fn follow_typing(
        self: &Rc<Self>,
        view: &AppView,
        window: &Window,
        cx: &App,
    ) -> Result<(), JsValue> {
        let (Focus::Typing(key), Some(area)) = (self.focus.get(), self.typing.get()) else {
            self.typed.set(None);
            return Ok(());
        };
        let Some(Typing { caret, composing }) = view.typing(window, cx) else {
            return Ok(());
        };
        let before = self.typed.replace(Some((key, caret)));
        // An input method opens its window where the browser says that the
        // caret of the focused element is, and GPUI leaves the element in the
        // corner of the page.
        if before.is_none_or(|(_, before)| before != caret) {
            self.wrote();
            let style = area.style();
            for (name, side) in [
                ("left", caret.origin.x),
                ("top", caret.origin.y),
                ("height", caret.size.height),
                ("line-height", caret.size.height),
            ] {
                style.set_property(name, &format!("{}px", px(side)))?;
            }
        }
        // GPUI gives the area the text around the caret after a key or a
        // press, and not when the program or assistive technology moved the
        // focus or changed the text. The end of a composition has it look
        // again, and does nothing else when nothing is composed.
        let known = self.held.borrow().get(&key).is_some_and(|held| {
            let text = held.told.value.as_deref().unwrap_or_default();
            let there = value_of(area).unwrap_or_default();
            text.contains(&there) && there.is_empty() == text.is_empty()
        });
        let same = known && before.is_some_and(|(before, _)| before == key);
        if !same && !composing {
            let (this, area) = (self.clone(), area.clone());
            // GPUI is still busy with the frame.
            later(move || {
                let mut composing = false;
                this.with_view(|view, window, cx| {
                    composing = view
                        .typing(window, cx)
                        .is_some_and(|typing| typing.composing);
                    Ok(())
                });
                if !composing && let Ok(end) = CompositionEvent::new("compositionend") {
                    let _ = area.dispatch_event(&end);
                }
            })?;
        }
        Ok(())
    }

    /// Name the text area as the field that it types into. Nothing is written
    /// that is so already, because an input method may be composing in it.
    fn describe(&self, typing: &HtmlElement, key: Key) -> Result<(), JsValue> {
        let held = self.held.borrow();
        let told = &held[&key].told;
        for (name, value) in [
            ("aria-label", told.name.as_str()),
            ("aria-placeholder", told.placeholder.as_str()),
            ("aria-hidden", ""),
        ] {
            let value = (!value.is_empty()).then_some(value);
            if typing.get_attribute(name).as_deref() != value {
                self.set(typing, name, value)?;
            }
        }
        Ok(())
    }

    /// Do something with the view, unless GPUI is busy or gone.
    fn with_view(
        &self,
        act: impl FnOnce(&mut AppView, &mut Window, &mut Context<AppView>) -> Result<(), JsValue>,
    ) {
        let (Some(app), Some(window)) = (self.app.get(), self.window.get()) else {
            return;
        };
        let done = app.try_update(|cx| window.update(cx, act));
        let failed = match done {
            Ok(Ok(Err(error))) => sentence(error),
            Ok(Err(error)) => error.to_string(),
            Err(error) => error.to_string(),
            Ok(Ok(Ok(()))) => return,
        };
        complain(&failed);
    }

    fn ask(&self, key: Key, ask: Ask) {
        self.with_view(|view, window, cx| {
            view.ask(key, ask, window, cx);
            Ok(())
        });
    }

    fn clicked(self: &Rc<Self>, at: &Element, event: &Event) {
        event.prevent_default();
        if let Some(tab) = node_of(at, 'x') {
            self.ask(tab, Ask::Close);
        } else if let Some(key) = node_of(at, 'n') {
            self.ask(key, Ask::Click);
        }
    }

    /// Whether the view's focus is on this element already.
    fn rests_on(&self, key: Key) -> bool {
        matches!(self.focus.get(), Focus::Face(at) | Focus::Typing(at) if at == key)
    }

    fn focused(self: &Rc<Self>, at: &Element, _: &Event) {
        if self.moving.get() {
            return;
        }
        if let Some(key) = node_of(at, 'n').filter(|&key| !self.rests_on(key)) {
            self.ask(key, Ask::Focus);
            self.with_view(|view, window, _| self.follow_focus(view, window));
        }
    }

    /// Assistive technology wrote a value. The element shows the program's
    /// until the program has another.
    fn written(self: &Rc<Self>, at: &Element, _: &Event) {
        let Some(key) = node_of(at, 'n') else {
            return;
        };
        let written = value_of(at);
        let told = self
            .held
            .borrow()
            .get(&key)
            .and_then(|held| held.told.value.clone());
        let _ = self.show(at, told.as_deref());
        if let Some(written) = written {
            self.ask(key, Ask::Set(written));
        }
    }

    /// Give the key to GPUI, and let the browser act on it only if GPUI
    /// doesn't.
    fn pressed(self: &Rc<Self>, at: &Element, event: &Event) {
        let (Some(typing), Some(event)) = (self.typing.get(), event.dyn_ref::<KeyboardEvent>())
        else {
            return;
        };
        if let Some(key) = node_of(at, 'n').filter(|&key| !self.rests_on(key)) {
            self.ask(key, Ask::Focus);
        }
        let same = KeyboardEventInit::new();
        same.set_key(&event.key());
        same.set_code(&event.code());
        same.set_location(event.location());
        same.set_repeat(event.repeat());
        same.set_ctrl_key(event.ctrl_key());
        same.set_alt_key(event.alt_key());
        same.set_shift_key(event.shift_key());
        same.set_meta_key(event.meta_key());
        same.set_modifier_caps_lock(event.get_modifier_state("CapsLock"));
        same.set_cancelable(true);
        let Ok(same) = KeyboardEvent::new_with_keyboard_event_init_dict(&event.type_(), &same)
        else {
            return;
        };
        let taken = typing.dispatch_event(&same).is_ok_and(|goes_on| !goes_on);
        // A browser would click a button when the space bar comes up.
        if taken || (event.type_() == "keyup" && event.key() == " ") {
            event.prevent_default();
        }
    }
}
