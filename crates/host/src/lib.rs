//! The native host. Roc links this library into the application, so the C
//! `main` is here.

mod abi;
mod access_panel;
#[cfg(feature = "capture")]
mod capture;
mod desk;
mod drive;
#[cfg_attr(not(feature = "film"), path = "no_film.rs")]
mod film;
mod hosted;
mod jobs;
mod observing;
mod pace;
#[cfg(feature = "film")]
mod pointer;
#[allow(clippy::all, dead_code, unused_imports, non_snake_case, unsafe_op_in_unsafe_fn)]
#[rustfmt::skip]
mod roc_platform_abi;
mod run;
mod servers;
mod world;

use roc_gui_workers::job;

/// A specification's expectation did not hold.
pub const EXIT_FAILED: i32 = 1;
/// The arguments, the steps or the recording's name can't be used.
pub const EXIT_USAGE: i32 = 2;
/// The application or the host stopped on a defect.
pub const EXIT_FAULT: i32 = 70;

/// Tell a developer something that does not end the program.
fn report(kind: &'static str, text: &str) {
    // A job must not lose its thread while it has a lock.
    job::whole(|| {
        observing::log(kind, text);
        eprintln!("[{kind}] {text}");
    });
}

/// End the process on a crash in the application.
fn stop(reason: &str) -> ! {
    roc_gui_wire::session::crashed(Some(abi::allocations()));
    observing::log("crash", reason);
    eprintln!("{reason}");
    run::save();
    run::end_jobs();
    observing::stop("crashed")
}

/// Roc's linked executable starts here. The arguments are read through
/// `std::env` instead.
#[unsafe(no_mangle)]
extern "C" fn main(_argc: i32, _argv: *const *const std::ffi::c_char) -> i32 {
    roc_gui_workers::net::survive_broken_pipes();
    run::main()
}
