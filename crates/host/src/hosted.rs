//! The hosted functions that a worker job calls.
//!
//! Every symbol must exist for the application to link. Each function turns
//! Roc's lists into bytes and back, and `roc-gui-workers` does the work.
//!
//! A job that is being stopped never returns from `in_job`, so nothing that
//! needs a drop may be alive around it.

use crate::abi::{Bytes, list, take};
use crate::run;
use roc_gui_services::outside::ForJobs;
use roc_gui_services::{folders, sqlite};
use roc_gui_workers::calls::{Call, in_job};
use roc_gui_workers::handles::boxed;
use roc_gui_workers::handles::token::Token;
use roc_gui_workers::job::{self, Failure, Stopped};
use std::sync::Arc;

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

registered! {
    roc_grant_register_cmd
    roc_grant_register_http
    roc_grant_register_sqlite
    roc_grant_register_tcp
    roc_grant_register_workers
}

/// Functions whose body answers without a wait, or with one.
macro_rules! hosted {
    ($($name:ident($call:ident $(, $arg:ident: $ty:ty)*) -> $answer:ty $body:block)*) => {$(
        #[unsafe(no_mangle)]
        extern "C" fn $name($($arg: $ty),*) -> $answer {
            in_job(|$call: &Call<'_>| -> Result<$answer, Stopped> { Ok($body) })
                .unwrap_or_else(|| outside_a_job(stringify!($name)))
        }
    )*};
}

/// Functions that this host has no service for.
#[cfg(not(unix))]
macro_rules! missing {
    ($($name:ident($($arg:ty),*) -> $answer:ty;)*) => {$(
        #[unsafe(no_mangle)]
        extern "C" fn $name($(_: $arg),*) -> $answer {
            job::whole(|| {
                roc_gui_observe::notice(concat!("this host has no service for ", stringify!($name)));
            });
            job::fail(Failure::Unavailable);
            outside_a_job(stringify!($name))
        }
    )*};
}

/// Functions that start what this host never grants. An application that lists
/// the grant does not start, so a job that calls one lacks it.
#[cfg(not(unix))]
macro_rules! never_granted {
    ($($name:ident)*) => {$(
        #[unsafe(no_mangle)]
        extern "C" fn $name(_: Bytes) -> Bytes {
            // The answer of a service to an application without its grant.
            in_job(|_| Ok(list(&[253]))).unwrap_or_else(|| outside_a_job(stringify!($name)))
        }
    )*};
}

fn outside_a_job(name: &str) -> ! {
    eprintln!("roc-gui: {name} was called outside a worker job");
    std::process::exit(crate::EXIT_FAULT)
}

hosted! {
    roc_wait_sleep(call, ms: u64) -> u8 { call.sleep(ms)? }
    // Time alone ends the wait, so how often the caller has looked changes
    // nothing.
    roc_wait_look_again(call, ms: u64, _looks: u64) -> u8 { call.sleep(ms)? }
    roc_job_clock_now(call) -> Bytes { list(&call.clock_now()) }
    roc_job_clock_monotonic(call) -> Bytes { list(&call.clock_monotonic()) }
    roc_job_random_bytes(call, count: u64) -> Bytes { list(&call.random(count)) }
    roc_progress_report(call, done: u64, total: u64, is_known: u8) -> u8 {
        call.report(done, (is_known == 1).then_some(total))
    }
    roc_stream_emit(call, update: Bytes) -> u8 { call.emit(take(update))? }
    roc_task_read(call, file: u64, start: u64, len: u64) -> u8 {
        call.ask_read(file, start, len)
    }
    roc_task_digest(
        call,
        file: u64,
        start: u64,
        len: u64,
        before: u64,
        total: u64,
        reports: u8
    ) -> u8 {
        let report = (reports != 0).then(|| (before, (reports == 2).then_some(total)));
        call.ask_digest(file, start, len, report)
    }
    roc_task_append_file(call, builder: u64, file: u64, start: u64, len: u64) -> u8 {
        call.ask_append(builder, file, start, len)
    }
    roc_task_read_bytes(call) -> Bytes { list(&call.take_read()) }
    roc_task_mime(call, file: u64) -> Bytes { list(&call.mime(file)) }
    roc_task_open(call, handle: u64, name: Bytes, mime: Bytes) -> u8 {
        u8::from(!call.open(handle, take(name), take(mime)))
    }
    roc_task_append(call, builder: u64, bytes: Bytes) -> u8 {
        let bytes = take(bytes);
        call.append(builder, &bytes)
    }
    roc_task_finish(call, builder: u64) -> u8 { call.finish(builder) }
}

/// End the job for a failure that the call has no answer for.
fn or_fail<T>(name: &str, result: Option<Result<T, Failure>>) -> T {
    match result {
        Some(Ok(value)) => value,
        Some(Err(failure)) => {
            job::fail(failure);
            outside_a_job(name)
        }
        None => outside_a_job(name),
    }
}

#[unsafe(no_mangle)]
extern "C" fn roc_wait_read() -> u8 {
    or_fail("roc_wait_read", in_job(|call| call.wait_read()))
}

#[unsafe(no_mangle)]
extern "C" fn roc_task_size(file: u64) -> u64 {
    let size = in_job(|call| Ok(call.size(file).ok_or(Failure::Internal)));
    or_fail("roc_task_size", size)
}

#[unsafe(no_mangle)]
extern "C" fn roc_task_mint() -> *mut u64 {
    let minted = in_job(|call| Ok(call.mint().map(boxed).ok_or(Failure::ResourceLimit)));
    or_fail("roc_task_mint", minted)
}

// The system calls behind these are written for Unix.
#[cfg(unix)]
hosted! {
    roc_tcp_boxed(_call, token: u64) -> *mut u64 { boxed(Token(token)) }
    roc_tcp_close(call, connection: u64) -> u8 { call.tcp_close(connection) }
    roc_wait_tcp_read(call, connection: u64, most: u64) -> Bytes {
        list(&call.tcp_read(connection, most)?)
    }
    roc_wait_tcp_line(call, connection: u64) -> Bytes { list(&call.tcp_line(connection)?) }
    roc_wait_tcp_write(call, connection: u64, bytes: Bytes) -> Bytes {
        let bytes = take(bytes);
        list(&call.tcp_write(connection, &bytes)?)
    }
    roc_cmd_boxed(_call, token: u64) -> *mut u64 { boxed(Token(token)) }
    roc_cmd_close_input(call, program: u64) -> u8 { call.cmd_close_input(program) }
    roc_cmd_kill(call, program: u64) -> u8 { call.cmd_kill(program) }
    roc_wait_cmd_read(call, program: u64, stream: u8) -> Bytes {
        list(&call.cmd_read(program, stream)?)
    }
    roc_wait_cmd_line(call, program: u64) -> Bytes { list(&call.cmd_line(program)?) }
    roc_wait_cmd_write(call, program: u64, bytes: Bytes) -> Bytes {
        let bytes = take(bytes);
        list(&call.cmd_write(program, &bytes)?)
    }
    roc_wait_cmd_wait(call, program: u64) -> Bytes { list(&call.cmd_wait(program)?) }
}

/// Functions that take a request, which can be malformed.
#[cfg(unix)]
macro_rules! asked {
    ($($name:ident = $method:ident;)*) => {$(
        #[unsafe(no_mangle)]
        extern "C" fn $name(request: Bytes) -> Bytes {
            let answer = in_job(|call| {
                let request = take(request);
                Ok(match call.$method(&request)? {
                    Ok(answer) => Ok(list(&answer)),
                    Err(sentence) => {
                        roc_gui_observe::notice(&sentence);
                        Err(Failure::Contract)
                    }
                })
            });
            or_fail(stringify!($name), answer)
        }
    )*};
}

#[cfg(unix)]
asked! {
    roc_wait_tcp_connect = tcp_connect;
    roc_cmd_spawn = cmd_spawn;
    roc_wait_cmd_output = cmd_output;
}

#[cfg(not(unix))]
never_granted! {
    roc_cmd_spawn
    roc_wait_cmd_output
    roc_wait_tcp_connect
}

#[cfg(not(unix))]
missing! {
    roc_cmd_boxed(u64) -> *mut u64;
    roc_cmd_close_input(u64) -> u8;
    roc_cmd_kill(u64) -> u8;
    roc_tcp_boxed(u64) -> *mut u64;
    roc_tcp_close(u64) -> u8;
    roc_wait_cmd_line(u64) -> Bytes;
    roc_wait_cmd_read(u64, u8) -> Bytes;
    roc_wait_cmd_wait(u64) -> Bytes;
    roc_wait_cmd_write(u64, Bytes) -> Bytes;
    roc_wait_tcp_line(u64) -> Bytes;
    roc_wait_tcp_read(u64, u64) -> Bytes;
    roc_wait_tcp_write(u64, Bytes) -> Bytes;
}

/// What the application's databases and stored files are, once it has started.
/// Jobs only run then.
fn outside() -> &'static Arc<ForJobs> {
    run::for_jobs().expect("no job runs before the services have started")
}

hosted! {
    roc_folder_boxed(_call, token: u64) -> *mut u64 { boxed(Token(token)) }
    roc_wait_folder_open(call, folder: u64, request: Bytes) -> Bytes {
        let request = take(request);
        list(&folders::open(call, folder, &request)?)
    }
    roc_wait_folder_entries(call, folder: u64, hidden: u8) -> Bytes {
        list(&folders::entries(call, folder, hidden == 1)?)
    }
    roc_wait_folder_more(call, listing: u64, number: u64) -> Bytes {
        list(&folders::more(call, listing, number)?)
    }
    roc_sqlite_boxed(_call, token: u64) -> *mut u64 { boxed(Token(token)) }
    roc_task_store(call, file: u64, start: u64, len: u64, key: Bytes) -> u8 {
        outside().keeper.job_store(call, file, start, len, take(key))
    }
    roc_task_stored(call, key: Bytes) -> u8 { outside().keeper.job_stored(call, take(key)) }
    roc_task_remove_stored(call, key: Bytes) -> u8 {
        outside().keeper.job_remove(call, take(key))
    }
    roc_task_asset(call, name: Bytes) -> u8 { outside().keeper.job_asset(call, take(name)) }
    roc_wait_stored(call) -> u8 { outside().keeper.job_wait(call)? }
}

#[unsafe(no_mangle)]
extern "C" fn roc_task_answer_stored(file: u64) -> u8 {
    let answer = in_job(|call| {
        let answer = outside().keeper.job_answer(call, file);
        Ok(answer.ok_or(Failure::Contract))
    });
    or_fail("roc_task_answer_stored", answer)
}

#[unsafe(no_mangle)]
extern "C" fn roc_sqlite_open(request: Bytes) -> Bytes {
    let answer = in_job(|call| {
        let request = take(request);
        let answer = outside().databases.open(call, &request)?;
        Ok(answer.map(|answer| list(&answer)).ok_or(Failure::Contract))
    });
    or_fail("roc_sqlite_open", answer)
}

#[unsafe(no_mangle)]
extern "C" fn roc_sqlite_run(token: u64, request: Bytes) -> Bytes {
    let answer = in_job(|call| {
        let answer = sqlite::run(call, token, take(request))?;
        Ok(answer.map(|answer| list(&answer)).ok_or(Failure::Contract))
    });
    or_fail("roc_sqlite_run", answer)
}
