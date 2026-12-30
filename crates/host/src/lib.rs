//! The native host. Roc links this library into the application, so the C
//! `main` is here.

mod abi;
#[cfg(feature = "capture")]
mod capture;
mod hosted;
#[allow(clippy::all, dead_code, unused_imports, non_snake_case, unsafe_op_in_unsafe_fn)]
#[rustfmt::skip]
mod roc_platform_abi;
mod run;

/// A specification's expectation did not hold.
pub const EXIT_FAILED: i32 = 1;
/// The arguments or the steps can't be used.
pub const EXIT_USAGE: i32 = 2;
/// The application or the host stopped on a defect.
pub const EXIT_FAULT: i32 = 70;

/// Tell a developer something that does not end the program.
fn report(text: &str) {
    eprintln!("{text}");
}

/// End the process on a defect.
fn stop(reason: &str) -> ! {
    eprintln!("{reason}");
    std::process::exit(EXIT_FAULT)
}

/// Roc's linked executable starts here. The arguments are read through
/// `std::env` instead.
#[unsafe(no_mangle)]
extern "C" fn main(_argc: i32, _argv: *const *const std::ffi::c_char) -> i32 {
    run::main()
}
