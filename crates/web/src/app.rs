//! The application's module, through the JavaScript that copies bytes between
//! the two memories. `web/app.mjs` is the other side.

use roc_gui_wire::session::Program;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    /// `App` of `web/app.mjs`. A method throws a sentence when the
    /// application stops on a defect.
    #[derive(Clone)]
    pub type App;

    #[wasm_bindgen(method, catch)]
    pub fn version(this: &App) -> Result<u32, JsValue>;
    #[wasm_bindgen(method, catch)]
    pub fn declarations(this: &App) -> Result<Vec<u8>, JsValue>;
    #[wasm_bindgen(method, catch)]
    pub fn grants(this: &App) -> Result<String, JsValue>;
    #[wasm_bindgen(method, catch, js_name = grantTable)]
    pub fn grant_table(this: &App) -> Result<Vec<u8>, JsValue>;
    /// The tokens of eight bytes each of handles that the program let go of.
    #[wasm_bindgen(method, catch)]
    pub fn freed(this: &App) -> Result<Vec<u8>, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn mount(this: &App, boot: &[u8]) -> Result<Vec<u8>, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn event(this: &App, node: u32, handler: u32, payload: &[u8]) -> Result<Vec<u8>, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn handles(
        this: &App,
        node: u32,
        handler: u32,
        input: &[u8],
        count: u32,
    ) -> Result<Vec<u8>, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn collect(this: &App, id: u64, input: &[u8], count: u32) -> Result<(), JsValue>;
    #[wasm_bindgen(method, catch)]
    fn settle(this: &App) -> Result<Vec<u8>, JsValue>;
}

/// The sentence in something thrown.
pub fn sentence(thrown: JsValue) -> String {
    thrown.as_string().unwrap_or_else(|| {
        js_sys::Object::from(thrown)
            .to_string()
            .as_string()
            .unwrap_or_default()
    })
}

/// The mounted program.
pub struct Module {
    app: App,
    fault: Option<String>,
}

impl Module {
    pub fn new(app: App) -> Self {
        Self { app, fault: None }
    }

    /// A trapped module answers nothing and is never entered again.
    fn call<T: Default>(&mut self, call: impl FnOnce(&App) -> Result<T, JsValue>) -> T {
        if self.fault.is_some() {
            return T::default();
        }
        call(&self.app).unwrap_or_else(|thrown| {
            self.fault = Some(sentence(thrown));
            T::default()
        })
    }
}

/// Handle tokens and then the record, as `app_handles` reads them.
fn joined(record: &[u8], handles: &[u64]) -> Vec<u8> {
    let mut input = Vec::with_capacity(size_of_val(handles) + record.len());
    for token in handles {
        input.extend_from_slice(&token.to_le_bytes());
    }
    input.extend_from_slice(record);
    input
}

impl Program for Module {
    fn mount(&mut self, boot: &[u8]) -> Vec<u8> {
        self.call(|app| app.mount(boot))
    }

    fn event(&mut self, node: u32, handler: u32, payload: &[u8]) -> Vec<u8> {
        self.call(|app| app.event(node, handler, payload))
    }

    fn handles(&mut self, node: u32, handler: u32, record: &[u8], handles: &[u64]) -> Vec<u8> {
        let input = joined(record, handles);
        self.call(|app| app.handles(node, handler, &input, handles.len() as u32))
    }

    fn collect(&mut self, id: u64, record: &[u8], handles: &[u64]) {
        let input = joined(record, handles);
        self.call(|app| app.collect(id, &input, handles.len() as u32));
    }

    fn settle(&mut self) -> Vec<u8> {
        self.call(App::settle)
    }

    fn fault(&self) -> Option<String> {
        self.fault.clone()
    }
}
