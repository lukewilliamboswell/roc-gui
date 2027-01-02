//! What JavaScript does for the services. `web/edges.mjs` and `web/jobs.mjs`
//! are the other side.

use js_sys::{Function, Object, Promise, Uint8Array};
use wasm_bindgen::prelude::*;
use web_sys::{AbortSignal, Blob};

#[wasm_bindgen]
extern "C" {
    /// `Edges` of `web/edges.mjs`.
    #[derive(Clone)]
    pub type Edges;

    #[wasm_bindgen(method, catch)]
    pub fn kept(this: &Edges, key: &str) -> Result<Option<String>, JsValue>;
    #[wasm_bindgen(method, catch)]
    pub fn keep(this: &Edges, key: &str, value: Option<&str>) -> Result<(), JsValue>;
    #[wasm_bindgen(method, js_name = copyText)]
    pub fn copy_text(this: &Edges, text: &str) -> Promise;
    #[wasm_bindgen(method, js_name = copyPicture)]
    pub fn copy_picture(this: &Edges, png: &Blob) -> Promise;
    #[wasm_bindgen(method)]
    pub fn open(this: &Edges, url: &str);
    #[wasm_bindgen(method)]
    pub fn pick(this: &Edges, multiple: bool, accept: &str) -> Promise;
    /// `None` when the application ships no such file.
    #[wasm_bindgen(method)]
    pub fn asset(this: &Edges, path: &str) -> Option<Promise>;
    #[wasm_bindgen(method, js_name = hearFiles)]
    pub fn hear_files(this: &Edges, told: &Object);
    #[wasm_bindgen(method)]
    pub fn restrict(this: &Edges, origins: Vec<String>);
    #[wasm_bindgen(method)]
    #[allow(clippy::too_many_arguments)]
    pub fn fetch(
        this: &Edges,
        method: &str,
        url: &str,
        headers: Vec<String>,
        body: &JsValue,
        most: f64,
        signal: &AbortSignal,
        told: &Function,
    ) -> Promise;
    #[wasm_bindgen(method, catch)]
    pub fn region(this: &Edges) -> Result<Vec<String>, JsValue>;
    #[wasm_bindgen(method)]
    pub fn zone(this: &Edges) -> String;
    #[wasm_bindgen(method)]
    pub fn offset(this: &Edges, ms: f64) -> f64;

    /// `Jobs` of `web/jobs.mjs`.
    #[derive(Clone)]
    pub type Jobs;

    #[wasm_bindgen(method, getter)]
    pub fn queued(this: &Jobs) -> u32;
    #[wasm_bindgen(method)]
    pub fn start(
        this: &Jobs,
        id: f64,
        task: &str,
        order: Uint8Array,
        files: Vec<Blob>,
        told: &Object,
    );
    #[wasm_bindgen(method)]
    pub fn took(this: &Jobs, id: f64, updates: u32, bytes: u32);
    #[wasm_bindgen(method)]
    pub fn stop(this: &Jobs, id: f64);
    #[wasm_bindgen(method)]
    pub fn close(this: &Jobs);
}
