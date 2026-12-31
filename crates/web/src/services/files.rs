//! Files that the browser holds. Their bytes come into memory only where
//! somebody reads them.

use roc_gui_workers::files::{FileData, Part};
use std::sync::Arc;
use web_sys::{Blob, BlobPropertyBag};

struct Held(Blob);

#[cfg(target_feature = "atomics")]
compile_error!("a file of the browser belongs to the thread that got it");

// SAFETY: without atomics, a module has one thread.
unsafe impl Send for Held {}
// SAFETY: as above.
unsafe impl Sync for Held {}

pub fn file(name: String, mime: String, blob: Blob) -> FileData {
    let size = blob.size() as u64;
    FileData::elsewhere(name, mime, size, Arc::new(Held(blob)))
}

/// The bytes of a part, as the browser holds them.
pub fn blob(part: &Part) -> Result<Blob, String> {
    let held = part
        .data
        .body()
        .and_then(|body| body.downcast_ref::<Held>())
        .ok_or("the page holds a file that is not the browser's")?;
    let options = (part.start as f64, (part.start + part.len) as f64);
    held.0
        .slice_with_f64_and_f64(options.0, options.1)
        .map_err(crate::app::sentence)
}

/// A file that this module made.
pub fn made(bytes: &[u8]) -> Result<Blob, String> {
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    Blob::new_with_u8_array_sequence_and_options(&parts, &BlobPropertyBag::new())
        .map_err(crate::app::sentence)
}
