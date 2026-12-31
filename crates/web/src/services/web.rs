//! Requests to web servers, with the browser's `fetch`.
//!
//! A server on another origin than the page's decides with CORS headers
//! whether the page may read its answers.

use super::files;
use crate::app::sentence;
use crate::edges::Edges;
use crate::later::{self, Alarm};
use js_sys::Reflect;
use roc_gui_services::access::Access;
use roc_gui_services::http::request::{Body, Request};
use roc_gui_services::http::{Failure, RECEIVING, Response, progress};
use roc_gui_wire::batch::Call;
use roc_gui_workers::service::{Outbox, Service};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{AbortController, Blob};

type Open = Rc<RefCell<HashMap<u64, Sent>>>;

pub struct Web {
    access: Rc<Access>,
    edges: Edges,
    outbox: Arc<Outbox>,
    open: Open,
}

struct Sent {
    abort: AbortController,
    _timeout: Option<Alarm>,
}

impl Web {
    pub fn new(access: Rc<Access>, edges: Edges, outbox: Arc<Outbox>) -> Self {
        Self {
            access,
            edges,
            outbox,
            open: Rc::default(),
        }
    }
}

/// Why there is no answer. A browser hides from a page whether a server was
/// not found, took no connection, had a bad certificate or let no other origin
/// read its answer. All of these are one failure of the browser's.
fn failure(answer: &JsValue) -> Option<Failure> {
    let get = |name: &str| Reflect::get(answer, &name.into()).unwrap_or_default();
    if let Some(name) = get("refused").as_string() {
        return Some(Failure::RefusedHeader(name));
    }
    if let Some(code) = get("failed").as_f64() {
        return Some(Failure::Other {
            code: code as i64,
            domain: "browser",
        });
    }
    [
        ("tooLarge", Failure::TooLarge),
        ("notGranted", Failure::NotGranted),
        ("offline", Failure::Offline),
        ("lost", Failure::ConnectionLost),
    ]
    .into_iter()
    .find_map(|(name, failure)| get(name).is_truthy().then_some(failure))
}

fn response(answer: &JsValue, name: String) -> Result<Response, Failure> {
    if let Some(failure) = failure(answer) {
        return Err(failure);
    }
    let get = |name: &str| Reflect::get(answer, &name.into()).unwrap_or_default();
    let status = get("status").as_f64().unwrap_or_default();
    let words = js_sys::Array::from(&get("headers"));
    let words: Vec<String> = words.iter().filter_map(|word| word.as_string()).collect();
    let (pairs, _) = words.as_chunks::<2>();
    let headers: Vec<_> = pairs.iter().cloned().map(Into::into).collect();
    let mime = headers.iter().find(|(name, _)| name == "content-type");
    let mime = mime.map_or_else(String::new, |(_, mime)| mime.clone());
    let body: Blob = get("body").unchecked_into();
    Ok(Response {
        status: status as u16,
        headers,
        body: files::file(name, mime, body).of_the_application(),
    })
}

impl Service for Web {
    fn request(&self, id: u64, call: Call) -> Result<(), String> {
        let request = match Request::decode(&call)? {
            Ok(request) if self.access.origin(&request.target.origin) => request,
            Ok(_) => {
                self.outbox.send(Failure::NotGranted.answer(id));
                return Ok(());
            }
            Err(failure) => {
                self.outbox.send(failure.answer(id));
                return Ok(());
            }
        };
        let mut headers: Vec<String> = Vec::new();
        for (name, value) in &request.headers {
            headers.extend([name.clone(), value.clone()]);
        }
        let body = match &request.body {
            Body::None => JsValue::UNDEFINED,
            Body::Text(text) => text.into(),
            Body::File(part) => {
                let blob = files::blob(part)?;
                match request.mime() {
                    // The browser sends the blob's own as the header.
                    Some(mime) => blob
                        .slice_with_f64_and_f64_and_content_type(0., blob.size(), &mime)
                        .map_err(sentence)?
                        .into(),
                    None => blob.into(),
                }
            }
        };
        let abort = AbortController::new().map_err(sentence)?;
        let (open, outbox) = (self.open.clone(), self.outbox.clone());
        let timeout = request.timeout.map(|timeout| {
            let (open, outbox) = (open.clone(), outbox.clone());
            later::after(timeout.as_millis() as f64, move || {
                if let Some(sent) = open.borrow_mut().remove(&id) {
                    sent.abort.abort();
                    outbox.send(Failure::Timeout.answer(id));
                }
            })
        });
        let every = f64::from(call.progress_ms);
        let last = Cell::new(f64::NEG_INFINITY);
        let news = self.outbox.clone();
        let told =
            Closure::<dyn Fn(f64, Option<f64>)>::new(move |done: f64, total: Option<f64>| {
                let now = later::now();
                if every > 0. && now - last.get() >= every {
                    last.set(now);
                    let total = total.map(|total| total as u64);
                    news.send(progress(id, RECEIVING, done as u64, total));
                }
            });
        let answer = self.edges.fetch(
            &request.method,
            request.target.url.as_str(),
            headers,
            &body,
            request.max_bytes as f64,
            &abort.signal(),
            told.as_ref().unchecked_ref(),
        );
        self.open.borrow_mut().insert(
            id,
            Sent {
                abort,
                _timeout: timeout,
            },
        );
        spawn_local(async move {
            let answer = JsFuture::from(answer).await;
            drop(told);
            // Nobody waits for one that was cancelled or timed out.
            if open.borrow_mut().remove(&id).is_none() {
                return;
            }
            let answer = answer.map_err(|_| Failure::ConnectionLost);
            let answer = answer.and_then(|answer| response(&answer, request.name()));
            outbox.send(match answer {
                Ok(response) => response.answer(id),
                Err(failure) => failure.answer(id),
            });
        });
        Ok(())
    }

    fn cancel(&self, id: u64) {
        if let Some(sent) = self.open.borrow_mut().remove(&id) {
            sent.abort.abort();
        }
    }
}
