//! What a frame costs, measured by the element that holds the application.
//!
//! GPUI asks an element for its layout, places it and paints it, and for this
//! one each call does that for the whole application. GPUI solves the layout
//! between the first two and presents the frame after the last. No element of
//! ours is on the stack then, so neither is measured.

use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, Window,
};
use roc_gui_observe::{Drawing, Stages};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::panic::Location;
use std::rc::Rc;

/// Counts the elements that each frame makes. It always counts, so that a
/// specification can bound the work of a frame without recording it.
#[derive(Clone, Default)]
pub struct Made(Rc<Counts>);

#[derive(Default)]
struct Counts {
    frame: RefCell<BTreeMap<&'static str, usize>>,
    most: Cell<usize>,
    views: Cell<usize>,
    most_views: Cell<usize>,
    parts: Cell<usize>,
    most_parts: Cell<usize>,
}

impl Made {
    /// A new frame starts from nothing.
    pub fn begin(&self) {
        self.0.frame.borrow_mut().clear();
        self.0.views.set(0);
        self.0.parts.set(0);
    }

    pub fn add(&self, tag: &'static str) {
        let mut frame = self.0.frame.borrow_mut();
        *frame.entry(tag).or_default() += 1;
        self.0.most.set(self.0.most.get().max(frame.values().sum()));
    }

    /// A part of the view draws in this frame, instead of being replayed.
    pub fn add_view(&self) {
        self.0.views.set(self.0.views.get() + 1);
        self.0
            .most_views
            .set(self.0.most_views.get().max(self.0.views.get()));
    }

    /// A view of this frame places a part inside it. The part may be replayed,
    /// which is cheap, but the time still grows with how many there are.
    pub fn add_part(&self) {
        self.0.parts.set(self.0.parts.get() + 1);
        self.0
            .most_parts
            .set(self.0.most_parts.get().max(self.0.parts.get()));
    }

    /// The most parts that one frame placed since the last `forget`, drawn or
    /// replayed.
    pub fn most_parts(&self) -> usize {
        self.0.most_parts.get()
    }

    /// The most views that one frame drew since the last `forget`: the
    /// application's own and its parts.
    pub fn most_views(&self) -> usize {
        self.0.most_views.get()
    }

    /// The most elements that one frame made since the last `forget`.
    pub fn most(&self) -> usize {
        self.0.most.get()
    }

    pub fn forget(&self) {
        self.0.most.set(0);
        self.0.most_views.set(0);
        self.0.most_parts.set(0);
    }
}

/// Holds the application's element tree and records its frame.
pub struct Observed {
    child: AnyElement,
    drawing: Option<Drawing>,
    stages: Stages,
    made: Made,
}

impl Observed {
    /// `drawing` began before `child` was made.
    pub fn new(child: impl IntoElement, drawing: Option<Drawing>, made: &Made, began: u64) -> Self {
        let build_ns = drawing.as_ref().map_or(0, |drawing| drawing.now() - began);
        Self {
            child: child.into_any_element(),
            drawing,
            stages: Stages {
                build_ns,
                ..Stages::default()
            },
            made: made.clone(),
        }
    }

    /// Do a stage of the frame, and time it when the frame is recorded.
    fn timed<T>(
        &mut self,
        stage: fn(&mut Stages) -> &mut u64,
        work: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let now = |this: &Self| this.drawing.as_ref().map(Drawing::now);
        let began = now(self);
        let result = work(self);
        if let (Some(began), Some(ended)) = (began, now(self)) {
            *stage(&mut self.stages) = ended - began;
        }
        result
    }
}

impl Element for Observed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let layout = self.timed(
            |stages| &mut stages.layout_request_ns,
            |this| this.child.request_layout(window, cx),
        );
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.timed(
            |stages| &mut stages.prepaint_ns,
            |this| this.child.prepaint(window, cx),
        );
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.timed(
            |stages| &mut stages.paint_ns,
            |this| this.child.paint(window, cx),
        );
        // A frame that is dropped before this records nothing.
        if let Some(drawing) = self.drawing.take() {
            let frame = self.made.0.frame.borrow();
            let drawn = (self.made.0.views.get(), self.made.0.parts.get());
            let made = frame.iter().map(|(&tag, &count)| (tag, count));
            drawing.end(self.stages, drawn, made);
        }
    }
}
