//! The element that wraps each drawn node. It records where the node was laid
//! out, paints the focus ring, and hears the pointer for the application.

use crate::part::Shared;
use crate::semantics::Place;
use gpui::{
    AnyElement, App, BorderStyle, Bounds, Element, ElementId, FocusHandle, GlobalElementId, Hsla,
    InspectorElementId, LayoutId, Pixels, Window, px, quad, transparent_black,
};
use roc_gui_wire::tree::Key;
use std::rc::Rc;

/// The ring around a control that has keyboard focus.
pub struct Ring {
    pub focus: FocusHandle,
    pub color: Hsla,
    pub radius: Pixels,
}

pub struct Frame {
    pub key: Key,
    pub shared: Rc<Shared>,
    pub ring: Option<Ring>,
    pub child: AnyElement,
}

impl Element for Frame {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.shared
            .places
            .borrow_mut()
            .insert(self.key, Place { bounds });
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
        if let Some(ring) = &self.ring
            && ring.focus.is_focused(window)
            && self.shared.shows_focus(window)
        {
            window.paint_quad(quad(
                bounds.dilate(px(3.)),
                ring.radius + px(3.),
                transparent_black(),
                px(2.),
                ring.color,
                BorderStyle::Solid,
            ));
        }
    }
}
