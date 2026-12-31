//! Programs that a job runs.
//!
//! Each runs in a process group of its own, which is killed when the job gives
//! the program up. Its pipes and its end are waited for in the reactor. The
//! protocol of the answers is in `platform/Cmd.roc`.

use crate::blocking;
use crate::calls::{Call, NOT_IN_A_TASK, coded, done, numbered};
use crate::files::{FileData, Part};
use crate::handles::table::KindTable;
use crate::handles::token::Token;
use crate::handles::{self, exclusive, slot::Destroy};
use crate::incoming::{Incoming, MOST_LINE, PIECE, wait_for_some};
use crate::job::Stopped;
use crate::lock;
use crate::reactor::{Ready, wait_for};
use crate::requests::Facts;
use roc_gui_wire::reader::Reader;
use std::io::{self, PipeReader, PipeWriter, Read, Write};
#[cfg(target_os = "linux")]
use std::os::fd::OwnedFd;
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::{Arc, LazyLock, Mutex};

/// Programs of the process, and of one job.
const MOST: u32 = 256;
const MOST_IN_A_JOB: u32 = 16;

/// The most bytes that `output!` holds of each stream.
const MOST_OUTPUT: usize = 16 << 20;

const PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

/// Variables of the application that a program gets too.
const PASSED_ON: [&str; 4] = ["HOME", "USER", "LOGNAME", "TMPDIR"];

const CLOSED: u8 = 48;

static PROGRAMS: LazyLock<Arc<KindTable<Handle>>> =
    LazyLock::new(|| handles::register(exclusive(83, MOST, MOST_IN_A_JOB)));

pub(crate) fn register() {
    LazyLock::force(&PROGRAMS);
}

/// The slot is taken before the program starts.
struct Handle(Arc<Mutex<Option<Arc<Program>>>>);

impl Destroy for Handle {
    fn destroy(self: Box<Self>) {
        lock(&self.0).take();
    }
}

struct Program {
    child: Mutex<Child>,
    id: libc::pid_t,
    /// Ready to read once the program has ended.
    #[cfg(target_os = "linux")]
    end: OwnedFd,
    input: Mutex<Option<Arc<PipeWriter>>>,
    output: Mutex<Stream>,
    errors: Mutex<Stream>,
}

#[derive(Default)]
struct Stream {
    pipe: Option<Arc<PipeReader>>,
    incoming: Incoming,
}

impl Drop for Program {
    fn drop(&mut self) {
        self.kill();
        // It has just been killed, so this does not take long.
        let _ = lock(&self.child).wait();
    }
}

/// How a program ended, in the numbers of `wait`.
type End = [u8; 2];

impl Program {
    /// Nobody else has waited for the program, so its number and that of its
    /// group are still its own.
    fn kill(&self) {
        // SAFETY: it only sends a signal.
        unsafe { libc::killpg(self.id, libc::SIGKILL) };
    }

    /// How the program ended, if it has. It stays there to be waited for.
    fn end(&self) -> io::Result<Option<End>> {
        // SAFETY: the kernel fills the zeroed record.
        let (status, info) = unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            let how = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
            let id = self.id as libc::id_t;
            (libc::waitid(libc::P_PID, id, &raw mut info, how), info)
        };
        if status != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `waitid` fills these fields.
        let (id, code) = unsafe { (info.si_pid(), info.si_status()) };
        if id == 0 {
            return Ok(None);
        }
        let how = u8::from(info.si_code != libc::CLD_EXITED);
        Ok(Some([how, code as u8]))
    }

    #[cfg(target_os = "linux")]
    fn wait(&self) -> Result<io::Result<End>, Stopped> {
        loop {
            match self.end() {
                Ok(Some(end)) => return Ok(Ok(end)),
                Ok(None) => {}
                Err(error) => return Ok(Err(error)),
            }
            if let Err(error) = wait_for(&[(self.end.as_fd(), Ready::Read)], None)? {
                return Ok(Err(error));
            }
        }
    }

    /// The reactor can't wait for a program here, so this looks again and
    /// again.
    #[cfg(not(target_os = "linux"))]
    fn wait(&self) -> Result<io::Result<End>, Stopped> {
        loop {
            match self.end() {
                Ok(Some(end)) => return Ok(Ok(end)),
                Ok(None) => crate::job::sleep(std::time::Duration::from_millis(10))?,
                Err(error) => return Ok(Err(error)),
            }
        }
    }

    fn stream(&self, stream: u8) -> &Mutex<Stream> {
        if stream == 0 {
            &self.output
        } else {
            &self.errors
        }
    }
}

/// Read once what is there. Zero is the end, and `None` nothing yet.
fn try_read(pipe: &PipeReader, bytes: &mut [u8]) -> io::Result<Option<usize>> {
    loop {
        match (&*pipe).read(bytes) {
            Ok(count) => return Ok(Some(count)),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(None),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

/// Wait for more bytes. Answers what to tell the program when none come.
fn more(stream: &Mutex<Stream>) -> Result<Option<Vec<u8>>, Stopped> {
    let Some(pipe) = lock(stream).pipe.clone() else {
        return Ok(Some(vec![CLOSED]));
    };
    let mut bytes = vec![0; PIECE];
    loop {
        match try_read(&pipe, &mut bytes) {
            Ok(Some(0)) => {
                lock(stream).pipe = None;
                return Ok(Some(vec![CLOSED]));
            }
            Ok(Some(count)) => {
                lock(stream).incoming.push(&bytes[..count]);
                return Ok(None);
            }
            Ok(None) => {}
            Err(error) => return Ok(Some(failure(&error))),
        }
        if let Err(error) = wait_for(&[(pipe.as_fd(), Ready::Read)], None)? {
            return Ok(Some(failure(&error)));
        }
    }
}

fn failure(error: &io::Error) -> Vec<u8> {
    coded(167, 1, error.raw_os_error().unwrap_or(0))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Errors {
    Pipe,
    Discard,
    Merge,
}

enum Argument {
    Text(String),
    File(Arc<FileData>),
}

/// What to start, in the application's words.
struct Order {
    program: String,
    folder: Option<String>,
    errors: Errors,
    arguments: Vec<Argument>,
    environment: Vec<(String, String)>,
}

/// A request that can't be done, as an answer, or one that is malformed, as a
/// sentence.
enum Bad {
    Answer(Vec<u8>),
    Malformed(String),
}

impl From<String> for Bad {
    fn from(sentence: String) -> Self {
        Self::Malformed(sentence)
    }
}

impl Order {
    fn decode(bytes: &[u8], file: impl Fn(u64, u64, u64) -> Option<Part>) -> Result<Self, Bad> {
        let mut reader = Reader::new(bytes);
        let program = reader.str()?;
        let folder = match reader.u8()? {
            0 => None,
            1 => Some(reader.str()?),
            form => return Err(Bad::Malformed(format!("unknown form {form} of a folder"))),
        };
        let errors = match reader.u8()? {
            0 => Errors::Pipe,
            1 => Errors::Discard,
            2 => Errors::Merge,
            rule => return Err(Bad::Malformed(format!("unknown rule {rule} for errors"))),
        };
        let mut arguments = Vec::new();
        let mut refused = None;
        for index in 0..u64::from(reader.u32()?) {
            match reader.u8()? {
                0 => {
                    let text = reader.str()?;
                    if text.contains('\0') {
                        refused.get_or_insert(numbered(162, index));
                    }
                    arguments.push(Argument::Text(text));
                }
                1 => {
                    let (token, start, len) = (reader.u64()?, reader.u64()?, reader.u64()?);
                    let whole = file(token, start, len)
                        .filter(|part| part.start == 0 && part.len == part.data.size);
                    match whole {
                        Some(part) => arguments.push(Argument::File(part.data)),
                        None => {
                            refused.get_or_insert(numbered(163, index));
                        }
                    }
                }
                form => {
                    return Err(Bad::Malformed(format!(
                        "unknown form {form} of an argument"
                    )));
                }
            }
        }
        let mut environment = Vec::new();
        for _ in 0..reader.u32()? {
            let (name, value) = (reader.str()?, reader.str()?);
            // The loader runs code that such a variable names.
            let is_loaders = name.starts_with("DYLD_") || name.starts_with("LD_");
            let is_name = !name.is_empty() && !name.contains(['=', '\0']) && !is_loaders;
            if !is_name || value.contains('\0') {
                refused.get_or_insert(vec![164]);
            }
            environment.push((name, value));
        }
        if !reader.done() {
            return Err(Bad::Malformed("a program has bytes after its end".into()));
        }
        if let Some(folder) = &folder
            && (!folder.starts_with('/') || folder.contains('\0'))
        {
            refused.get_or_insert(vec![164]);
        }
        match refused {
            Some(answer) => Err(Bad::Answer(answer)),
            None => Ok(Self {
                program,
                folder,
                errors,
                arguments,
                environment,
            }),
        }
    }

    /// Start the program. This blocks until it runs. The error is an answer.
    fn start(self, has_input: bool) -> Result<Program, Vec<u8>> {
        let folder = self.folder.as_deref().unwrap_or("/");
        if !Path::new(folder).is_dir() {
            return Err(vec![164]);
        }
        let mut command = Command::new(&self.program);
        command.current_dir(folder).env_clear().env("PATH", PATH);
        for name in PASSED_ON {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        command.envs(self.environment);
        for (index, argument) in self.arguments.into_iter().enumerate() {
            match argument {
                Argument::Text(text) => command.arg(text),
                Argument::File(file) => {
                    let path = file.path();
                    command.arg(path.ok_or_else(|| numbered(163, index as u64))?)
                }
            };
        }
        let started = run(command, self.errors, has_input);
        started.map_err(|error| match error.raw_os_error() {
            Some(libc::ENOENT | libc::ENOTDIR) => vec![160],
            Some(libc::EACCES | libc::ENOEXEC | libc::EISDIR) => vec![161],
            _ => failure(&error),
        })
    }
}

fn run(mut command: Command, errors: Errors, has_input: bool) -> io::Result<Program> {
    let (output, output_end) = io::pipe()?;
    let (error_pipe, error_end) = match errors {
        Errors::Pipe => {
            let (errors, end) = io::pipe()?;
            (Some(errors), Stdio::from(end))
        }
        Errors::Discard => (None, Stdio::null()),
        Errors::Merge => (None, Stdio::from(output_end.try_clone()?)),
    };
    let (input, input_end) = if has_input {
        let (end, input) = io::pipe()?;
        (Some(input), Stdio::from(end))
    } else {
        (None, Stdio::null())
    };
    command
        .stdin(input_end)
        .stdout(output_end)
        .stderr(error_end)
        .process_group(0);
    #[cfg(target_os = "macos")]
    close_at_start(&mut command)?;
    #[cfg(target_os = "linux")]
    // SAFETY: the child makes one system call. The program must not get files
    // of the application that lack the mark to close them.
    unsafe {
        command.pre_exec(|| {
            libc::syscall(
                libc::SYS_close_range,
                3_u32,
                u32::MAX,
                libc::CLOSE_RANGE_CLOEXEC,
            );
            Ok(())
        });
    }
    let mut child = command.spawn()?;
    // Its ends of the pipes must be the only ones.
    drop(command);
    let id = child.id() as libc::pid_t;
    let made = || {
        for pipe in [
            Some(output.as_raw_fd()),
            error_pipe.as_ref().map(AsRawFd::as_raw_fd),
            input.as_ref().map(AsRawFd::as_raw_fd),
        ]
        .into_iter()
        .flatten()
        {
            // SAFETY: the pipe is open.
            let status = unsafe {
                let flags = libc::fcntl(pipe, libc::F_GETFL);
                libc::fcntl(pipe, libc::F_SETFL, flags | libc::O_NONBLOCK)
            };
            if status == -1 {
                return Err(io::Error::last_os_error());
            }
        }
        end_of(id)
    };
    let end = made().inspect_err(|_| {
        let _ = child.kill();
        let _ = child.wait();
    });
    #[cfg(target_os = "linux")]
    let end = end?;
    #[cfg(not(target_os = "linux"))]
    end?;
    let stream = |pipe| {
        Mutex::new(Stream {
            pipe,
            incoming: Incoming::default(),
        })
    };
    Ok(Program {
        child: Mutex::new(child),
        id,
        #[cfg(target_os = "linux")]
        end,
        input: Mutex::new(input.map(Arc::new)),
        output: stream(Some(Arc::new(output))),
        errors: stream(error_pipe.map(Arc::new)),
    })
}

/// The program must not get files of the application that lack the mark to
/// close them. No call here marks them all, and a pipe lacks the mark for a
/// moment after it is made, so the child marks each file that it has.
#[cfg(target_os = "macos")]
fn close_at_start(command: &mut Command) -> io::Result<()> {
    /// Room for files that other threads open before the child is there.
    const MORE: usize = 1024;
    const EACH: usize = size_of::<libc::proc_fdinfo>();
    // SAFETY: without a buffer the call only answers how many bytes it needs.
    let needs = unsafe {
        let own = libc::getpid();
        libc::proc_pidinfo(own, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0)
    };
    if needs <= 0 {
        return Err(io::Error::last_os_error());
    }
    let none = libc::proc_fdinfo {
        proc_fd: 0,
        proc_fdtype: 0,
    };
    let mut files = vec![none; needs as usize / EACH + MORE];
    // SAFETY: the child makes system calls alone, and writes to room that was
    // there before it.
    unsafe {
        command.pre_exec(move || {
            let room = size_of_val(&files[..]) as libc::c_int;
            let into = files.as_mut_ptr().cast();
            let own = libc::getpid();
            let filled = libc::proc_pidinfo(own, libc::PROC_PIDLISTFDS, 0, into, room);
            if filled <= 0 {
                return Err(io::Error::last_os_error());
            }
            if filled == room {
                // There may be more, which the program would get.
                return Err(io::Error::from_raw_os_error(libc::EMFILE));
            }
            for file in &files[..filled as usize / EACH] {
                if file.proc_fd > libc::STDERR_FILENO
                    && libc::fcntl(file.proc_fd, libc::F_SETFD, libc::FD_CLOEXEC) == -1
                {
                    return Err(io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    Ok(())
}

/// A file that is ready to read when the program has ended.
#[cfg(target_os = "linux")]
fn end_of(id: libc::pid_t) -> io::Result<OwnedFd> {
    use std::os::fd::FromRawFd;
    // SAFETY: the call takes two numbers and gives a new file, which nobody
    // else has.
    unsafe {
        let file = libc::syscall(libc::SYS_pidfd_open, id, 0);
        if file < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(OwnedFd::from_raw_fd(file as i32))
    }
}

#[cfg(not(target_os = "linux"))]
fn end_of(_: libc::pid_t) -> io::Result<()> {
    Ok(())
}

impl Call<'_> {
    /// Take a slot and start a program in it. The error is an answer.
    fn start(
        &self,
        bytes: &[u8],
        has_input: bool,
    ) -> Result<Result<(Token, Arc<Program>), Bad>, Stopped> {
        let answer = |tag| Ok(Err(Bad::Answer(vec![tag])));
        if self.is_preparing() {
            return answer(NOT_IN_A_TASK);
        }
        let order = Order::decode(bytes, |token, start, len| self.part(token, start, len));
        let grants = &self.attempt.central.grants;
        // The grant comes first, also for an order that can't be done.
        let program = Reader::new(bytes).str().unwrap_or_default();
        if !matches!(order, Err(Bad::Malformed(_))) && !grants.runs(&program) {
            return answer(253);
        }
        let order = match order {
            Ok(order) => order,
            Err(bad) => return Ok(Err(bad)),
        };
        if matches!(
            self.attempt.central.facts,
            Facts::Fixed {
                programs: false,
                ..
            }
        ) {
            return Ok(Err(Bad::Answer(vec![167, 0, 0, 0, 0, 0])));
        }
        let slot = Arc::new(Mutex::new(None));
        let token = match self.attempt.mint(&PROGRAMS, Handle(slot.clone()))? {
            Ok(token) => token,
            Err(limit) => return Ok(Err(Bad::Answer(numbered(165, limit.into())))),
        };
        Ok(match blocking::run(move || order.start(has_input))? {
            Ok(program) => {
                let program = Arc::new(program);
                *lock(&slot) = Some(program.clone());
                Ok((token, program))
            }
            Err(answer) => {
                self.drop_handle(token);
                Err(Bad::Answer(answer))
            }
        })
    }

    /// Start a program. The outer error is a sentence about a malformed
    /// request.
    pub fn cmd_spawn(&self, bytes: &[u8]) -> Result<Result<Vec<u8>, String>, Stopped> {
        Ok(match self.start(bytes, true)? {
            Ok((token, _)) => Ok(done(&token.0.to_le_bytes())),
            Err(Bad::Answer(answer)) => Ok(answer),
            Err(Bad::Malformed(sentence)) => Err(sentence),
        })
    }

    /// Run a program to its end.
    pub fn cmd_output(&self, bytes: &[u8]) -> Result<Result<Vec<u8>, String>, Stopped> {
        let (token, program) = match self.start(bytes, false)? {
            Ok(started) => started,
            Err(Bad::Answer(answer)) => return Ok(Ok(answer)),
            Err(Bad::Malformed(sentence)) => return Ok(Err(sentence)),
        };
        let answer = collect(&program)?;
        drop(program);
        self.drop_handle(token);
        Ok(Ok(answer))
    }

    fn program(&self, token: u64) -> Option<Arc<Program>> {
        if self
            .attempt
            .central
            .grants
            .withdrawn
            .programs
            .load(Ordering::Relaxed)
        {
            return None;
        }
        PROGRAMS
            .with(Token(token), &self.owned(), |handle| {
                lock(&handle.0).clone()
            })
            .ok()
            .flatten()
    }

    /// `stream` is 0 for the output and 1 for the errors.
    pub fn cmd_read(&self, token: u64, stream: u8) -> Result<Vec<u8>, Stopped> {
        if self.is_preparing() {
            return Ok(vec![NOT_IN_A_TASK]);
        }
        let Some(program) = self.program(token) else {
            return Ok(vec![CLOSED]);
        };
        let stream = program.stream(stream);
        wait_for_some(|| lock(stream).incoming.answer_some(PIECE), || more(stream))
    }

    pub fn cmd_line(&self, token: u64) -> Result<Vec<u8>, Stopped> {
        if self.is_preparing() {
            return Ok(vec![NOT_IN_A_TASK]);
        }
        let Some(program) = self.program(token) else {
            return Ok(vec![CLOSED]);
        };
        let output = &program.output;
        let answer = wait_for_some(|| lock(output).incoming.answer_line(166), || more(output))?;
        if answer != [CLOSED] {
            return Ok(answer);
        }
        // A last line needs no end.
        let rest = lock(output).incoming.take(usize::MAX);
        Ok(match rest.len() {
            0 => answer,
            1..=MOST_LINE => done(&rest),
            _ => numbered(166, MOST_LINE as u64),
        })
    }

    pub fn cmd_write(&self, token: u64, bytes: &[u8]) -> Result<Vec<u8>, Stopped> {
        if self.is_preparing() {
            return Ok(vec![NOT_IN_A_TASK]);
        }
        let Some(program) = self.program(token) else {
            return Ok(vec![CLOSED]);
        };
        let Some(input) = lock(&program.input).clone() else {
            return Ok(vec![CLOSED]);
        };
        let mut left = bytes;
        while !left.is_empty() {
            match (&*input).write(left) {
                Ok(count) => left = &left[count..],
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if let Err(error) = wait_for(&[(input.as_fd(), Ready::Write)], None)? {
                        return Ok(failure(&error));
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {
                    return Ok(vec![CLOSED]);
                }
                Err(error) => return Ok(failure(&error)),
            }
        }
        Ok(done(&[]))
    }

    pub fn cmd_wait(&self, token: u64) -> Result<Vec<u8>, Stopped> {
        if self.is_preparing() {
            return Ok(vec![NOT_IN_A_TASK]);
        }
        let Some(program) = self.program(token) else {
            return Ok(failure(&io::Error::from_raw_os_error(libc::ECHILD)));
        };
        Ok(match program.wait()? {
            Ok(end) => done(&end),
            Err(error) => failure(&error),
        })
    }

    pub fn cmd_close_input(&self, token: u64) -> u8 {
        if self.is_preparing() {
            return NOT_IN_A_TASK;
        }
        if let Some(program) = self.program(token) {
            lock(&program.input).take();
        }
        0
    }

    pub fn cmd_kill(&self, token: u64) -> u8 {
        if self.is_preparing() {
            return NOT_IN_A_TASK;
        }
        if let Some(program) = self.program(token) {
            program.kill();
            lock(&program.input).take();
        }
        0
    }
}

/// Everything that a program writes, and how it ended.
fn collect(program: &Program) -> Result<Vec<u8>, Stopped> {
    let mut all = [Vec::new(), Vec::new()];
    let mut pipes = [&program.output, &program.errors].map(|stream| lock(stream).pipe.take());
    let mut bytes = vec![0; PIECE];
    while pipes.iter().any(Option::is_some) {
        let mut moved = false;
        for (pipe, all) in pipes.iter_mut().zip(&mut all) {
            let Some(open) = pipe else { continue };
            match try_read(open, &mut bytes) {
                Ok(None) => {}
                Ok(Some(0)) => *pipe = None,
                Ok(Some(count)) => {
                    moved = true;
                    if all.len() + count > MOST_OUTPUT {
                        return Ok(numbered(166, MOST_OUTPUT as u64));
                    }
                    all.extend_from_slice(&bytes[..count]);
                }
                Err(error) => return Ok(failure(&error)),
            }
        }
        if moved {
            // A program that never stops writing must not keep the thread.
            crate::job::give_way()?;
            continue;
        }
        let sources: Vec<_> = pipes
            .iter()
            .flatten()
            .map(|pipe| (pipe.as_fd(), Ready::Read))
            .collect();
        if !sources.is_empty()
            && let Err(error) = wait_for(&sources, None)?
        {
            return Ok(failure(&error));
        }
    }
    let end = match program.wait()? {
        Ok(end) => end,
        Err(error) => return Ok(failure(&error)),
    };
    let [output, errors] = all;
    let mut answer = done(&end);
    answer.extend_from_slice(&(output.len() as u64).to_le_bytes());
    answer.extend(output);
    answer.extend(errors);
    Ok(answer)
}
