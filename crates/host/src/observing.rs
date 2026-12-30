//! This process's recording. Faults and crashes reach it from anywhere, so
//! that a run which stops on a defect still leaves a readable capture.

use roc_gui_observe::{self as observe, Absent, Full, Log, Recorder};
use roc_gui_view::steps::Spec;
use std::path::Path;
use std::sync::OnceLock;

static RECORDER: OnceLock<Recorder> = OnceLock::new();

/// The recorder of this run, which is off unless `start` was called.
pub fn recorder() -> Recorder {
    RECORDER.get().cloned().unwrap_or_default()
}

/// How a run is driven, for its recording.
pub struct Run<'a> {
    pub headless: bool,
    pub stepped: bool,
    pub spec: Option<&'a Spec>,
}

/// Record this run to a new file at `path`.
pub fn start(path: &Path, run: &Run<'_>) -> Result<(), String> {
    let mut metadata = observe::identity();
    metadata.push(("protocol", roc_gui_wire::VERSION.to_string()));
    for (key, known) in [
        ("host_commit", option_env!("ROC_GUI_HOST_COMMIT")),
        ("host_dirty", option_env!("ROC_GUI_HOST_DIRTY")),
    ] {
        metadata.extend(known.map(|value| (key, value.to_owned())));
    }
    metadata.push((
        "display",
        if run.headless { "headless" } else { "window" }.into(),
    ));
    metadata.push((
        "driven_by",
        if run.stepped { "steps" } else { "a person" }.into(),
    ));
    if let Some(spec) = run.spec {
        metadata.push(("spec", spec.name.clone()));
        metadata.push(("spec_digest", spec.digest.clone()));
        metadata.extend(spec.size.map(|size| ("spec_size", size.to_string())));
    }
    let mut absent = vec![
        Absent {
            family: "layout_solve",
            status: "unavailable",
            reason: "GPUI solves layout where no element of ours is on the stack",
        },
        Absent {
            family: "presentation",
            status: "unavailable",
            reason: "GPUI and the display present a frame after it is painted",
        },
    ];
    if !run.stepped {
        absent.extend(["spec_steps", "spec_work"].map(|family| Absent {
            family,
            status: "not_recorded",
            reason: "a person drove this run",
        }));
    }
    // A run of steps is judged by its counts, so it waits rather than lose one.
    let full = if run.stepped { Full::Wait } else { Full::Omit };
    let recorder = observe::record_file(path, full, metadata, absent)?;
    let _ = RECORDER.set(recorder);
    Ok(())
}

/// Say something to the developer, and keep that it was said.
pub fn log(kind: &'static str, text: &str) {
    let recorder = recorder();
    if let Some(at_ns) = recorder.now() {
        recorder.write(|| Log {
            id: recorder.id(),
            at_ns,
            kind,
            bytes: text.len() as u64,
        });
    }
}

/// End the recording. Answers whether it was written.
pub fn finish(state: &'static str) -> bool {
    match recorder().finish(state) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("roc-gui: {error}");
            false
        }
    }
}

/// Stop the process on a defect.
pub fn stop(state: &'static str) -> ! {
    crate::drive::stopped();
    finish(state);
    std::process::exit(crate::EXIT_FAULT)
}
