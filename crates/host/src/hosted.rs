//! The hosted functions that a worker job calls.
//!
//! Every symbol must exist for the application to link. A job runs only once
//! `roc-gui-workers` provides them, so until then no job starts and a call
//! here is a defect in the host.

use crate::abi::Bytes;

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

macro_rules! needs_a_job {
    ($($name:ident($($arg:ty),*) $(-> $answer:ty)?;)*) => {$(
        #[unsafe(no_mangle)]
        extern "C" fn $name($(_: $arg),*) $(-> $answer)? {
            outside_a_job(stringify!($name))
        }
    )*};
}

fn outside_a_job(name: &str) -> ! {
    eprintln!("roc-gui: {name} was called outside a worker job");
    std::process::exit(crate::EXIT_FAULT)
}

registered! {
    roc_grant_register_cmd
    roc_grant_register_http
    roc_grant_register_sqlite
    roc_grant_register_tcp
    roc_grant_register_workers
}

needs_a_job! {
    roc_cmd_boxed(u64) -> *mut u64;
    roc_cmd_close_input(u64) -> u8;
    roc_cmd_kill(u64) -> u8;
    roc_cmd_spawn(Bytes) -> Bytes;
    roc_folder_boxed(u64) -> *mut u64;
    roc_job_clock_monotonic() -> Bytes;
    roc_job_clock_now() -> Bytes;
    roc_job_random_bytes(u64) -> Bytes;
    roc_progress_report(u64, u64, u8) -> u8;
    roc_sqlite_boxed(u64) -> *mut u64;
    roc_sqlite_open(Bytes) -> Bytes;
    roc_sqlite_run(u64, Bytes) -> Bytes;
    roc_stream_emit(Bytes) -> u8;
    roc_task_answer_stored(u64) -> u8;
    roc_task_append(u64, Bytes) -> u8;
    roc_task_append_file(u64, u64, u64, u64) -> u8;
    roc_task_asset(Bytes) -> u8;
    roc_task_digest(u64, u64, u64, u64, u64, u8) -> u8;
    roc_task_finish(u64) -> u8;
    roc_task_mime(u64) -> Bytes;
    roc_task_mint() -> *mut u64;
    roc_task_open(u64, Bytes, Bytes) -> u8;
    roc_task_read(u64, u64, u64) -> u8;
    roc_task_read_bytes() -> Bytes;
    roc_task_remove_stored(Bytes) -> u8;
    roc_task_size(u64) -> u64;
    roc_task_store(u64, u64, u64, Bytes) -> u8;
    roc_task_stored(Bytes) -> u8;
    roc_tcp_boxed(u64) -> *mut u64;
    roc_tcp_close(u64) -> u8;
    roc_wait_cmd_line(u64) -> Bytes;
    roc_wait_cmd_output(Bytes) -> Bytes;
    roc_wait_cmd_read(u64, u8) -> Bytes;
    roc_wait_cmd_wait(u64) -> Bytes;
    roc_wait_cmd_write(u64, Bytes) -> Bytes;
    roc_wait_folder_entries(u64, u8) -> Bytes;
    roc_wait_folder_more(u64, u64) -> Bytes;
    roc_wait_folder_open(u64, Bytes) -> Bytes;
    roc_wait_look_again(u64, u64) -> u8;
    roc_wait_read() -> u8;
    roc_wait_sleep(u64) -> u8;
    roc_wait_stored() -> u8;
    roc_wait_tcp_connect(Bytes) -> Bytes;
    roc_wait_tcp_line(u64) -> Bytes;
    roc_wait_tcp_read(u64, u64) -> Bytes;
    roc_wait_tcp_write(u64, Bytes) -> Bytes;
}
