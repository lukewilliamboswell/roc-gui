//! The hosted functions that a worker job calls.
//!
//! Every symbol must exist for the application to link. The page's instance of
//! the application never runs a job, so a call there is a defect.

use crate::abi::{Bytes, list, take};
use crate::jobs::{self, with};

/// Registration only records that the service may start. The sealed grants
/// say what it may reach.
macro_rules! registered {
    ($($name:ident)*) => {$(
        #[unsafe(no_mangle)]
        extern "C" fn $name() -> u8 {
            0
        }
    )*};
}

macro_rules! hosted {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $answer:ty $body:block)*) => {$(
        #[unsafe(no_mangle)]
        extern "C" fn $name($($arg: $ty),*) -> $answer {
            in_a_job(stringify!($name));
            $body
        }
    )*};
}

/// Functions that start what no page can be granted. An application that lists
/// the grant does not start, so a job that calls one lacks it.
macro_rules! never_granted {
    ($($name:ident)*) => {$(
        #[unsafe(no_mangle)]
        extern "C" fn $name(_: Bytes) -> Bytes {
            in_a_job(stringify!($name));
            list(&[NOT_GRANTED])
        }
    )*};
}

/// Functions for what a browser lends to no page.
macro_rules! missing {
    ($($name:ident($($arg:ty),*) -> $answer:ty;)*) => {$(
        #[unsafe(no_mangle)]
        extern "C" fn $name($(_: $arg),*) -> $answer {
            in_a_job(stringify!($name));
            jobs::unavailable(stringify!($name))
        }
    )*};
}

/// The answer of a service to an application without its grant.
const NOT_GRANTED: u8 = 253;

fn in_a_job(name: &str) {
    if !jobs::is_running() {
        crate::stop(&format!("{name} was called outside a worker job"));
    }
}

registered! {
    roc_grant_register_cmd
    roc_grant_register_http
    roc_grant_register_sqlite
    roc_grant_register_tcp
    roc_grant_register_workers
}

hosted! {
    roc_wait_sleep(ms: u64) -> u8 { jobs::sleep(ms) }
    // Time alone ends the wait, so how often the caller has looked changes
    // nothing.
    roc_wait_look_again(ms: u64, _looks: u64) -> u8 { jobs::sleep(ms) }
    roc_job_clock_now() -> Bytes { list(&jobs::clock_now()) }
    roc_job_clock_monotonic() -> Bytes { list(&jobs::clock_monotonic()) }
    roc_job_random_bytes(count: u64) -> Bytes { list(&jobs::random(count)) }
    roc_progress_report(done: u64, total: u64, is_known: u8) -> u8 {
        jobs::report(done, (is_known == 1).then_some(total))
    }
    roc_stream_emit(update: Bytes) -> u8 { jobs::emit(&take(update)) }
    roc_task_read(file: u64, start: u64, len: u64) -> u8 {
        with(|job| job.ask_read(file, start, len))
    }
    roc_task_digest(
        file: u64,
        start: u64,
        len: u64,
        before: u64,
        total: u64,
        reports: u8
    ) -> u8 {
        let report = (reports != 0).then(|| (before, (reports == 2).then_some(total)));
        with(|job| job.ask_digest(file, start, len, report))
    }
    roc_task_append_file(builder: u64, file: u64, start: u64, len: u64) -> u8 {
        with(|job| job.ask_append(builder, file, start, len))
    }
    roc_wait_read() -> u8 { jobs::wait_read() }
    roc_task_read_bytes() -> Bytes { list(&with(|job| job.take_read())) }
    roc_task_size(file: u64) -> u64 { with(|job| job.size(file)) }
    roc_task_mime(file: u64) -> Bytes { list(&with(|job| job.mime(file))) }
    roc_task_mint() -> *mut u64 { jobs::boxed(with(|job| job.mint())) }
    roc_task_open(handle: u64, name: Bytes, mime: Bytes) -> u8 {
        let (name, mime) = (take(name), take(mime));
        u8::from(!with(|job| job.open(handle, name, mime)))
    }
    roc_task_append(builder: u64, bytes: Bytes) -> u8 {
        let bytes = take(bytes);
        with(|job| job.append(builder, &bytes))
    }
    roc_task_asset(path: Bytes) -> u8 {
        let path = take(path);
        with(|job| job.ask_asset(path))
    }
    // The browser fetches an asset while this web worker stands still.
    roc_wait_stored() -> u8 { jobs::wait_asset() }
    roc_task_answer_stored(handle: u64) -> u8 { with(|job| job.take_asset(handle)) }
    roc_task_finish(builder: u64) -> u8 { with(|job| job.finish(builder)) }
}

never_granted! {
    roc_cmd_spawn
    roc_sqlite_open
    roc_wait_cmd_output
    roc_wait_tcp_connect
}

missing! {
    roc_cmd_boxed(u64) -> *mut u64;
    roc_cmd_close_input(u64) -> u8;
    roc_cmd_kill(u64) -> u8;
    roc_folder_boxed(u64) -> *mut u64;
    roc_sqlite_boxed(u64) -> *mut u64;
    roc_sqlite_run(u64, Bytes) -> Bytes;
    roc_task_remove_stored(Bytes) -> u8;
    roc_task_store(u64, u64, u64, Bytes) -> u8;
    roc_task_stored(Bytes) -> u8;
    roc_tcp_boxed(u64) -> *mut u64;
    roc_tcp_close(u64) -> u8;
    roc_wait_cmd_line(u64) -> Bytes;
    roc_wait_cmd_read(u64, u8) -> Bytes;
    roc_wait_cmd_wait(u64) -> Bytes;
    roc_wait_cmd_write(u64, Bytes) -> Bytes;
    roc_wait_folder_entries(u64, u8) -> Bytes;
    roc_wait_folder_more(u64, u64) -> Bytes;
    roc_wait_folder_open(u64, Bytes) -> Bytes;
    roc_wait_tcp_line(u64) -> Bytes;
    roc_wait_tcp_read(u64, u64) -> Bytes;
    roc_wait_tcp_write(u64, Bytes) -> Bytes;
}
