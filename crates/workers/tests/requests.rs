//! Requests of a page, answered by jobs. The program's code is written in Rust
//! here, and calls the host as Roc's does.

use roc_gui_handles::token::Token;
use roc_gui_observe::Recorder;
use roc_gui_wire::batch::{Call, Effect};
use roc_gui_wire::reader::{Reader, put_str};
use roc_gui_workers::calls::{self, in_job};
use roc_gui_workers::counters::COUNTERS;
use roc_gui_workers::grants::Grants;
use roc_gui_workers::handles;
use roc_gui_workers::pool::Pool;
use roc_gui_workers::requests::{Entries, Facts, KINDS, Workers};
use roc_gui_workers::service::{Answer, Outbox, Services};
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

const TASK: u16 = 8;
const STREAM: u16 = 184;
const KEEP: u16 = 185;

/// How often a state was prepared.
static PREPARED: AtomicU32 = AtomicU32::new(0);

/// How many floods came to their end.
static FLOODED: AtomicU32 = AtomicU32::new(0);

/// Handles belong to the process, so one test runs at a time.
fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What it holds lives as long as any job of it.
struct Program(#[expect(dead_code)] Arc<()>);

/// What a job answers when it has no handles for the page.
fn plain(output: &[u8]) -> Vec<u8> {
    [&0_u32.to_le_bytes(), output].concat()
}

impl Entries for Program {
    fn work(&self, payload: &[u8], handles: &[Token]) -> Vec<u8> {
        let mut reader = Reader::new(payload);
        let task = reader.string().unwrap();
        let input = &payload[4 + task.len()..];
        match task {
            "echo" => plain(input),
            "sleep" => {
                in_job(|call| call.sleep(60_000));
                unreachable!("nobody waits for a minute");
            }
            "crash" => {
                calls::crash("no page 7");
                unreachable!("the job has ended");
            }
            "count" => {
                for n in 0..100_u8 {
                    assert_eq!(in_job(|call| call.emit(vec![n])), Some(0));
                }
                plain(b"")
            }
            // More than the page may leave unread.
            "flood" => {
                for n in 0..1_000_u32 {
                    let emitted = in_job(|call| call.emit(n.to_le_bytes().to_vec()));
                    assert_eq!(emitted, Some(0));
                }
                FLOODED.fetch_add(1, Ordering::Relaxed);
                plain(b"")
            }
            "progress" => {
                for done in 1..=5 {
                    in_job(|call| Ok(call.report(done, Some(5))));
                    in_job(|call| call.sleep(5));
                }
                plain(b"")
            }
            "write" => {
                let file = in_job(|call| Ok(call.mint())).unwrap().unwrap();
                in_job(|call| Ok(call.open(file.0, b"a.txt".to_vec(), b"text/plain".to_vec())));
                assert_eq!(in_job(|call| Ok(call.append(file.0, input))), Some(0));
                assert_eq!(in_job(|call| Ok(call.finish(file.0))), Some(0));
                let mut output = 1_u32.to_le_bytes().to_vec();
                output.extend(file.0.to_le_bytes());
                output
            }
            "read" => {
                let size = in_job(|call| Ok(call.size(handles[0].0))).unwrap().unwrap();
                in_job(|call| Ok(call.ask_read(handles[0].0, 0, size)));
                assert_eq!(in_job(|call| call.wait_read()), Some(Ok(0)));
                plain(&in_job(|call| Ok(call.take_read())).unwrap())
            }
            other => unreachable!("no task {other}"),
        }
    }

    fn prepare(&self, payload: &[u8], _: &[Token]) -> (bool, *mut c_void) {
        PREPARED.fetch_add(1, Ordering::Relaxed);
        // A preparation must answer the same whenever it runs.
        assert_eq!(in_job(|call| call.sleep(1)), Some(254));
        let bytes = roc_gui_workers::job::alloc(1, 1).unwrap();
        // SAFETY: the room is ours.
        unsafe { bytes.write(*payload.last().unwrap()) };
        (false, bytes.as_ptr().cast())
    }

    unsafe fn ask(
        &self,
        state: *mut c_void,
        payload: &[u8],
        _: &[Token],
    ) -> (*mut c_void, Vec<u8>) {
        // SAFETY: `prepare` made the state.
        let kept = unsafe { state.cast::<u8>().read() };
        (state, plain(&[kept, *payload.last().unwrap()]))
    }
}

struct Page {
    services: Services,
    workers: Rc<Workers>,
    woken: Receiver<()>,
    next: u64,
    program: Weak<()>,
}

struct Ask<'a> {
    kind: u16,
    task: &'a str,
    input: &'a [u8],
    handles: Vec<u64>,
    timeout_ms: u32,
    progress_ms: u32,
    finish_on_quit: bool,
    /// The form of the preparation, and what follows it.
    preparation: Vec<u8>,
}

impl Default for Ask<'_> {
    fn default() -> Self {
        Self {
            kind: TASK,
            task: "echo",
            input: b"",
            handles: Vec::new(),
            timeout_ms: 0,
            progress_ms: 0,
            finish_on_quit: false,
            preparation: vec![0],
        }
    }
}

impl Page {
    fn open() -> Self {
        let (wake, woken) = channel();
        let outbox = Outbox::new(move || {
            let _ = wake.send(());
        });
        let mut services = Services::new(outbox.clone());
        let facts = Facts::Fixed {
            now_ms: 0,
            seed: [7; 16],
            tcp: true,
            servers: Vec::new(),
            programs: true,
        };
        let held = Arc::new(());
        let program = Arc::downgrade(&held);
        let workers = Rc::new(Workers::new(
            Arc::new(Pool::start(2).unwrap()),
            Box::new(Program(held)),
            Grants::default(),
            facts,
            outbox,
            Recorder::off(),
        ));
        services.add(&KINDS, workers.clone());
        Self {
            services,
            workers,
            woken,
            next: 1,
            program,
        }
    }

    fn try_ask(&mut self, ask: Ask<'_>) -> Result<u64, String> {
        let mut body = Vec::new();
        if ask.kind == STREAM {
            body.push(0);
        }
        put_str(&mut body, ask.task);
        body.extend((ask.input.len() as u32).to_le_bytes());
        body.extend(ask.input);
        let whole = ask.handles.len() - usize::from(ask.preparation[0] == 2);
        body.extend((whole as u32).to_le_bytes());
        // Each is a whole file of nine bytes.
        for _ in 0..whole {
            body.extend(0_u64.to_le_bytes());
            body.extend(9_u64.to_le_bytes());
        }
        body.extend(ask.timeout_ms.to_le_bytes());
        body.extend(0_u32.to_le_bytes());
        body.extend([1 + u8::from(ask.finish_on_quit), 1]);
        body.extend(ask.preparation);
        self.send(ask.kind, body, ask.handles, ask.progress_ms)
    }

    fn send(
        &mut self,
        kind: u16,
        body: Vec<u8>,
        handles: Vec<u64>,
        progress_ms: u32,
    ) -> Result<u64, String> {
        let id = self.next;
        self.next += 1;
        let call = Call {
            kind,
            body,
            handles,
            progress_ms,
        };
        self.services.perform(Effect::Request { id, call })?;
        Ok(id)
    }

    fn ask(&mut self, ask: Ask<'_>) -> u64 {
        self.try_ask(ask).unwrap()
    }

    /// Everything that the page is told until the last answer to `id`.
    fn answers(&mut self, id: u64) -> Vec<Answer> {
        let mut all = Vec::new();
        loop {
            self.woken
                .recv_timeout(Duration::from_secs(20))
                .expect("an answer comes");
            all.extend(self.services.take());
            if all.iter().any(|answer| answer.id == id && answer.last) {
                all.retain(|answer| answer.id == id);
                return all;
            }
        }
    }

    fn answer(&mut self, ask: Ask<'_>) -> (u16, Vec<u8>, Vec<u64>) {
        let id = self.ask(ask);
        let answer = self.answers(id).pop().unwrap();
        let (tag, mut body) = (answer.tag, answer.body.clone());
        if tag == 10 {
            // What the page learns of each file comes first.
            let files = Reader::new(&body).u32().unwrap();
            assert_eq!(files as usize, answer.handles.tokens().len());
            if files == 0 {
                body.drain(..4);
            }
        }
        (tag, body, answer.into_record().2)
    }

    /// Nothing of the page or of a job is left.
    fn close(self) {
        assert_eq!(self.services.open(), 0);
        self.workers.close();
        handles::publish_page();
        assert_eq!(handles::settle(Duration::from_secs(5)), []);
        let program = self.program.clone();
        drop(self);
        assert!(program.upgrade().is_none(), "a job was never given up");
    }
}

#[test]
fn a_task_answers_crashes_and_times_out() {
    let _turn = turn();
    let mut page = Page::open();
    let echo = page.answer(Ask {
        input: b"hello",
        ..Ask::default()
    });
    assert_eq!((echo.0, &echo.1[..]), (10, &b"hello"[..]));
    let crash = page.answer(Ask {
        task: "crash",
        ..Ask::default()
    });
    assert_eq!((crash.0, crash.1), (11, vec![4]));
    let late = page.answer(Ask {
        task: "sleep",
        timeout_ms: 20,
        ..Ask::default()
    });
    assert_eq!((late.0, late.1), (7, vec![]));
    page.close();
}

#[test]
fn a_cancelled_task_answers_nothing() {
    let _turn = turn();
    let mut page = Page::open();
    let id = page.ask(Ask {
        task: "sleep",
        ..Ask::default()
    });
    page.services.perform(Effect::Cancel { id }).unwrap();
    // The answer to a later request is the first to come.
    let later = page.ask(Ask::default());
    assert_eq!(page.answers(later).len(), 1);
    page.close();
}

#[test]
fn a_stream_gives_every_update_in_order() {
    let _turn = turn();
    let mut page = Page::open();
    let id = page.ask(Ask {
        kind: STREAM,
        task: "count",
        ..Ask::default()
    });
    let answers = page.answers(id);
    let (last, updates) = answers.split_last().unwrap();
    assert_eq!(last.tag, 10);
    let mut seen: Vec<u8> = Vec::new();
    for update in updates {
        assert_eq!(update.tag, 192);
        let mut reader = Reader::new(&update.body);
        for _ in 0..reader.u32().unwrap() {
            let length = reader.u32().unwrap() as usize;
            seen.extend(reader.raw(length).unwrap());
        }
    }
    assert_eq!(seen, (0..100).collect::<Vec<u8>>());
    page.close();
}

#[test]
fn progress_comes_before_the_result() {
    let _turn = turn();
    let mut page = Page::open();
    let id = page.ask(Ask {
        task: "progress",
        progress_ms: 16,
        ..Ask::default()
    });
    let answers = page.answers(id);
    assert!(answers.len() > 1);
    let (last, reports) = answers.split_last().unwrap();
    assert_eq!(last.tag, 10);
    assert!(
        reports
            .iter()
            .all(|report| report.tag == 26 && !report.last)
    );
    page.close();
}

#[test]
fn a_file_goes_from_one_task_to_the_page_and_to_another() {
    let _turn = turn();
    let mut page = Page::open();
    let (tag, _, files) = page.answer(Ask {
        task: "write",
        input: b"some text",
        ..Ask::default()
    });
    assert_eq!((tag, files.len()), (10, 1));
    // The page's code holds a box for the handle and drops it at the end.
    let held = handles::boxed(Token(files[0]));
    let read = page.answer(Ask {
        task: "read",
        handles: files.clone(),
        ..Ask::default()
    });
    assert_eq!((read.0, &read.1[..]), (10, &b"some text"[..]));
    handles::drop_box(held.addr() - 8);
    handles::publish_page();
    let gone = page.answer(Ask {
        task: "read",
        handles: files,
        ..Ask::default()
    });
    assert_eq!((gone.0, gone.1), (11, vec![24]));
    page.close();
}

#[test]
fn a_prepared_state_answers_many_questions() {
    let _turn = turn();
    let mut page = Page::open();
    let before = PREPARED.load(Ordering::Relaxed);
    let mut preparation = vec![1];
    put_str(&mut preparation, "index");
    preparation.extend(1_u32.to_le_bytes());
    preparation.extend(0_u32.to_le_bytes());
    for question in 1..=3 {
        let answer = page.answer(Ask {
            input: &[9, question],
            preparation: preparation.clone(),
            ..Ask::default()
        });
        assert_eq!((answer.0, answer.1), (10, vec![9, question]));
    }
    assert_eq!(PREPARED.load(Ordering::Relaxed) - before, 1);
    // Another input makes another state.
    let other = page.answer(Ask {
        input: &[8, 1],
        preparation,
        ..Ask::default()
    });
    assert_eq!(other.1, [8, 1]);
    assert_eq!(PREPARED.load(Ordering::Relaxed) - before, 2);
    page.close();
}

#[test]
fn a_kept_input_prepares_once_and_goes_with_its_handle() {
    let _turn = turn();
    let mut page = Page::open();
    let before = PREPARED.load(Ordering::Relaxed);
    let mut body = 4_u32.to_le_bytes().to_vec();
    body.extend(1_u32.to_le_bytes());
    body.push(6);
    body.extend(0_u32.to_le_bytes());
    let id = page.send(KEEP, body, Vec::new(), 0).unwrap();
    let kept = page.answers(id).pop().unwrap();
    assert_eq!(kept.tag, 193);
    let token = kept.into_record().2[0];
    let held = handles::boxed(Token(token));
    let mut preparation = vec![2];
    put_str(&mut preparation, "index");
    for question in 1..=2 {
        let answer = page.answer(Ask {
            input: &[question],
            handles: vec![token],
            preparation: preparation.clone(),
            ..Ask::default()
        });
        assert_eq!(answer.1, [6, question]);
    }
    assert_eq!(PREPARED.load(Ordering::Relaxed) - before, 1);
    handles::drop_box(held.addr() - 8);
    page.close();
}

#[test]
fn a_malformed_request_is_an_error_with_a_sentence() {
    let _turn = turn();
    let mut page = Page::open();
    for body in [vec![], vec![1, 0, 0, 0], vec![255; 40]] {
        let error = page.send(TASK, body, Vec::new(), 0).unwrap_err();
        assert!(!error.is_empty());
    }
    let unknown = page.try_ask(Ask {
        preparation: vec![9],
        ..Ask::default()
    });
    assert_eq!(unknown.unwrap_err(), "unknown form 9 of a preparation");
    let gone = page.send(77, Vec::new(), Vec::new(), 0).unwrap_err();
    assert_eq!(gone, "this host has no service for requests of kind 77");
    page.workers.close();
}

/// A session that refused a batch has ended for good. The host then closes the
/// services, whatever their state is.
#[test]
fn a_page_that_was_stopped_leaves_no_job_and_no_handle() {
    let _turn = turn();
    let mut page = Page::open();
    // Two jobs wait, and more than two threads could run are asked for.
    for _ in 0..5 {
        page.ask(Ask {
            task: "sleep",
            ..Ask::default()
        });
    }
    // The page never takes this answer, which has a file.
    page.ask(Ask {
        task: "write",
        input: b"some text",
        ..Ask::default()
    });
    page.woken
        .recv_timeout(Duration::from_secs(20))
        .expect("an answer comes");
    assert!(!handles::open().is_empty());
    let call = Call {
        kind: TASK,
        body: Vec::new(),
        handles: Vec::new(),
        progress_ms: 0,
    };
    let held = Effect::Wait { ticket: 1, call };
    page.services.perform(held).unwrap();
    page.services.close();
    assert_eq!(page.services.open(), 0);
    page.close();
}

fn until(condition: impl Fn() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "it never happened"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Do `test` elsewhere, and fail when it takes far too long.
fn in_time(test: impl FnOnce() + Send + 'static) {
    let (done, waits) = channel();
    let test = std::thread::spawn(move || {
        test();
        let _ = done.send(());
    });
    if let Err(RecvTimeoutError::Timeout) = waits.recv_timeout(Duration::from_secs(20)) {
        panic!("it never ends");
    }
    test.join().unwrap();
}

#[test]
fn a_stream_that_must_finish_does_so_without_a_reader() {
    let _turn = turn();
    in_time(|| {
        let mut page = Page::open();
        let before = FLOODED.load(Ordering::Relaxed);
        let flood = |finish_on_quit| Ask {
            kind: STREAM,
            task: "flood",
            finish_on_quit,
            ..Ask::default()
        };
        let parked = COUNTERS.parked.get();
        page.ask(flood(true));
        page.ask(flood(false));
        // The page is there and may read, so both wait for it.
        until(|| COUNTERS.parked.get() == parked + 2);
        assert_eq!(page.workers.must_finish(), 1);
        page.workers.close();
        assert_eq!(page.workers.must_finish(), 0);
        assert_eq!(FLOODED.load(Ordering::Relaxed) - before, 1);
        page.services.close();
        page.close();
    });
}

/// The page lives on while such jobs finish, until the person quits without
/// them.
#[test]
fn quitting_waits_for_the_jobs_that_must_finish_until_it_must_not() {
    let _turn = turn();
    let mut page = Page::open();
    let sleep = |finish_on_quit| Ask {
        task: "sleep",
        finish_on_quit,
        ..Ask::default()
    };
    page.ask(sleep(true));
    page.ask(sleep(false));
    page.workers.stop_others();
    // The page can ask for the next one, and gets its answer.
    let next = page.answer(Ask {
        input: b"saved",
        finish_on_quit: true,
        ..Ask::default()
    });
    assert_eq!(next.1, b"saved");
    until(|| page.workers.must_finish() == 1);
    page.workers.stop_all();
    page.workers.close();
    assert_eq!(page.workers.must_finish(), 0);
    page.services.close();
    page.close();
}

/// A job that waits for its reader hears from its updates, which it holds.
#[test]
fn a_stream_stopped_while_it_waits_for_its_reader_is_given_up() {
    let _turn = turn();
    for timeout_ms in [0, 50] {
        let mut page = Page::open();
        let parked = COUNTERS.parked.get();
        let id = page.ask(Ask {
            kind: STREAM,
            task: "flood",
            timeout_ms,
            ..Ask::default()
        });
        until(|| COUNTERS.parked.get() == parked + 1);
        if timeout_ms == 0 {
            page.services.perform(Effect::Cancel { id }).unwrap();
        } else {
            until(|| !page.workers.busy());
            page.services.close();
        }
        page.close();
    }
}
