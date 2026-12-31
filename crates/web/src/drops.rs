//! Files that a person drops on the page or pastes into it.
//!
//! A browser gives a page files and no paths, and GPUI gives a view paths. So
//! the view gets a path that only numbers a file, and the file waits here
//! until the view asks the host to open it.

use crate::app::sentence;
use crate::edges::Edges;
use crate::services::received;
use gpui::{
    AppContext, ApplicationHandle, ExternalPaths, FileDropEvent, PlatformInput, WindowHandle,
    point, px,
};
use js_sys::{Array, Object, Reflect};
use roc_gui_services::page_files::Filter;
use roc_gui_view::{AppView, Files, Given};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

/// The files of the last drop or paste. A folder is `null`, because a page
/// can't hold one.
#[derive(Default)]
pub struct Drops(RefCell<Vec<JsValue>>);

type Opened = Rc<Cell<Option<WindowHandle<AppView>>>>;

impl Drops {
    fn hold(&self, files: &Array) -> Vec<PathBuf> {
        let files = files.to_vec();
        let paths = (0..files.len()).map(|at| at.to_string().into()).collect();
        self.0.replace(files);
        paths
    }

    /// Open what the view asks for.
    pub fn receive(&self, files: &Files, may: bool) -> Result<Given, String> {
        let filter = Filter::parse(&files.filters)?;
        let held = self.0.take();
        let chosen = files.paths.iter().map(|path| {
            let at = path.to_str().and_then(|path| path.parse::<usize>().ok());
            let file = at.and_then(|at| held.get(at)).filter(|_| may);
            file.and_then(|file| file.dyn_ref::<web_sys::File>().cloned())
        });
        let (handles, record) = received(chosen, &filter);
        Ok(Given {
            record,
            handles: Box::new(move || handles.give()),
        })
    }

    /// Hear of files that come to the page, and pass them on as a desktop does.
    pub fn listen(
        self: Rc<Self>,
        edges: &Edges,
        application: ApplicationHandle,
        opened: Opened,
    ) -> Result<(), String> {
        let send = {
            let (application, opened) = (application.clone(), opened.clone());
            Rc::new(move |events: Vec<FileDropEvent>| {
                let Some(window) = opened.get() else { return };
                let sent = application.try_update(|cx| {
                    // The view is not borrowed meanwhile, because its handlers
                    // borrow it.
                    cx.update_window(window.into(), |_, window, cx| {
                        for event in events {
                            window.dispatch_event(PlatformInput::FileDrop(event), cx);
                        }
                    })
                });
                if !matches!(sent, Ok(Ok(()))) {
                    crate::log("files are over the page, and the window does not take them");
                }
            })
        };
        let told = Object::new();
        let tell =
            |name: &str, act: JsValue| Reflect::set(&told, &name.into(), &act).map_err(sentence);
        let entered = |x, y, paths: Vec<PathBuf>| FileDropEvent::Entered {
            position: point(px(x), px(y)),
            paths: ExternalPaths(paths.into()),
        };
        let over = {
            let send = send.clone();
            Closure::<dyn Fn(f32, f32, bool)>::new(move |x, y, is_first: bool| {
                let position = point(px(x), px(y));
                // What is held over the page says no more than that it is files.
                let first = is_first.then(|| entered(x, y, vec!["0".into()]));
                let pending = FileDropEvent::Pending { position };
                send(first.into_iter().chain([pending]).collect());
            })
        };
        tell("over", over.into_js_value())?;
        let out = {
            let send = send.clone();
            Closure::<dyn Fn()>::new(move || send(vec![FileDropEvent::Exited]))
        };
        tell("out", out.into_js_value())?;
        let dropped = {
            let drops = self.clone();
            Closure::<dyn Fn(f32, f32, Array)>::new(move |x, y, files: Array| {
                let position = point(px(x), px(y));
                let paths = drops.hold(&files);
                send(vec![
                    FileDropEvent::Exited,
                    entered(x, y, paths),
                    FileDropEvent::Submit { position },
                ]);
            })
        };
        tell("dropped", dropped.into_js_value())?;
        let pasted = Closure::<dyn Fn(Array) -> bool>::new(move |files: Array| {
            let Some(window) = opened.get() else {
                return false;
            };
            let paths = self.hold(&files);
            let taken = application.try_update(|cx| {
                window.update(cx, |view, window, cx| view.paste(paths, window, cx))
            });
            matches!(taken, Ok(Ok(true)))
        });
        tell("pasted", pasted.into_js_value())?;
        edges.hear_files(&told);
        Ok(())
    }
}
