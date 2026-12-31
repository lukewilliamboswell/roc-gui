//! Worker jobs, each in a web worker of its own. `web/jobs.mjs` starts and
//! ends the web workers, and the application's own module runs the job there.

use super::files;
use crate::edges;
use crate::later::{self, Alarm};
use js_sys::{Object, Reflect, Uint8Array};
use roc_gui_services::http::{RECEIVING, progress};
use roc_gui_wire::batch::Call;
use roc_gui_wire::reader::{Reader, put_str};
use roc_gui_workers::files::{FILES, FileData, Held, Part};
use roc_gui_workers::handles::slot::{Destroy, Owner};
use roc_gui_workers::handles::table::{KindOps, KindTable};
use roc_gui_workers::handles::token::Token;
use roc_gui_workers::handles::{PageHandles, exclusive, register};
use roc_gui_workers::question::{
    FAULT, Failure, KEEP, KEPT, NOT_KEPT, Preparation, Question, REFUSED, RESULT, Record, STREAM,
    TIMEOUT, UNSENT, class, records,
};
use roc_gui_workers::service::{Answer, Outbox, Service};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};
use wasm_bindgen::prelude::*;
use web_sys::Blob;

const UPDATES: u16 = 192;

/// Jobs that may wait for a web worker.
const MOST_WAITING: u32 = 1024;

/// The page gets the updates of a stream at most once in this time, about one
/// frame.
const PAUSE: f64 = 16.;

/// An input that the page keeps for many questions.
struct Kept {
    bytes: Vec<u8>,
    files: Vec<Part>,
}

struct KeptHandle(Arc<Kept>);

impl Destroy for KeptHandle {
    fn destroy(self: Box<Self>) {}
}

static KEPT_INPUTS: LazyLock<Arc<KindTable<KeptHandle>>> =
    LazyLock::new(|| register(exclusive(88, 65_536, 1)));

pub struct Workers(Rc<Shared>);

struct Shared {
    jobs: edges::Jobs,
    outbox: Arc<Outbox>,
    open: RefCell<HashMap<u64, Job>>,
}

struct Job {
    files: Vec<Part>,
    finishes: bool,
    news: News,
    _timeout: Option<Alarm>,
}

/// What the page has not been told yet.
#[derive(Default)]
struct News {
    /// How long the page is left alone between two answers.
    every: f64,
    updates: Vec<Vec<u8>>,
    report: Option<(f64, f64)>,
    told: Option<f64>,
    planned: Option<Alarm>,
}

impl Workers {
    pub fn new(jobs: edges::Jobs, outbox: Arc<Outbox>) -> Self {
        // The kinds of handles exist before a token of them can come.
        LazyLock::force(&FILES);
        LazyLock::force(&KEPT_INPUTS);
        Self(Rc::new(Shared {
            jobs,
            outbox,
            open: RefCell::default(),
        }))
    }

    fn answer(&self, id: u64, tag: u16, body: Vec<u8>) {
        self.0.outbox.send(Answer::last(id, tag, body));
    }

    fn keep(&self, id: u64, call: &Call) -> Result<(), String> {
        let mut reader = Reader::new(&call.body);
        let most = reader.u32()?;
        let length = reader.u32()? as usize;
        let bytes = reader.raw(length)?.to_vec();
        let records = records(&mut reader, &call.handles)?;
        if !reader.done() {
            return Err("a kept input has bytes after its end".into());
        }
        let files = match parts(&call.handles, &records) {
            Ok(files) => files,
            Err(failure) => {
                self.answer(id, FAULT, vec![class(failure)]);
                return Ok(());
            }
        };
        let handle = KeptHandle(Arc::new(Kept { bytes, files }));
        let mut answer = Answer::last(id, KEPT, Vec::new());
        if KEPT_INPUTS.counts().resources >= most {
            answer = Answer::last(id, NOT_KEPT, vec![0]);
        } else if answer.handles.mint(&KEPT_INPUTS, handle).is_err() {
            answer = Answer::last(id, NOT_KEPT, vec![1]);
        }
        self.0.outbox.send(answer);
        Ok(())
    }
}

fn of_page(owner: Owner) -> bool {
    owner == Owner::Page
}

/// The files of a request. In a browser a program can hold nothing else.
fn parts(tokens: &[u64], records: &[Record]) -> Result<Vec<Part>, Failure> {
    let part = |(&token, record): (&u64, &Record)| {
        let Record::Part { start, len } = *record else {
            return Err(Failure::HandleUnavailable);
        };
        let part = FILES.with(Token(token), &of_page, |held| held.file()?.part(start, len));
        part.ok().flatten().ok_or(Failure::HandleUnavailable)
    };
    tokens.iter().zip(records).map(part).collect()
}

/// A preparation: its name with its input, and its files.
type Prepared = (Vec<u8>, Vec<Part>);

/// Split off what the state is made of. The outer error is a malformed
/// request.
#[allow(clippy::type_complexity)]
fn prepared<'a>(
    question: &Question<'a>,
    tokens: &mut &'a [u64],
    records: &mut &'a [Record],
) -> Result<Result<(Option<Prepared>, &'a [u8]), Failure>, String> {
    let named = |name: &str, bytes: &[u8]| {
        let mut out = Vec::new();
        put_str(&mut out, name);
        out.extend_from_slice(bytes);
        out
    };
    Ok(match question.preparation {
        Preparation::None | Preparation::Unsent(_) => Ok((None, question.input)),
        Preparation::With {
            name,
            input,
            handles,
        } => {
            let (first, rest) = question
                .input
                .split_at_checked(input)
                .ok_or("a preparation's input exceeds the request")?;
            if handles > records.len() {
                return Err("a preparation has more handles than its request".into());
            }
            let own;
            let own_records;
            (own, *tokens) = tokens.split_at(handles);
            (own_records, *records) = records.split_at(handles);
            parts(own, own_records).map(|files| (Some((named(name, first), files)), rest))
        }
        Preparation::Kept { name } => {
            let (&own, others) = tokens.split_first().ok_or("a kept input has no handle")?;
            *tokens = others;
            let kept = KEPT_INPUTS.with(Token(own), &of_page, |kept| kept.0.clone());
            match kept {
                Ok(kept) => Ok((
                    Some((named(name, &kept.bytes), kept.files.clone())),
                    question.input,
                )),
                Err(_) => Err(Failure::HandleUnavailable),
            }
        }
    })
}

/// The job as `crates/web/app/src/jobs.rs` reads it.
fn order(
    question: &Question<'_>,
    stream: bool,
    prepared: Option<Prepared>,
    rest: Vec<Part>,
    input: &[u8],
) -> (Vec<u8>, Vec<Part>) {
    let mut out = question.memory_mib.to_le_bytes().to_vec();
    out.push(u8::from(stream));
    let (first, own) = match prepared {
        Some((payload, files)) => (Some((payload, files.len())), files),
        None => (None, Vec::new()),
    };
    let files = [own, rest].concat();
    out.extend((files.len() as u32).to_le_bytes());
    for part in &files {
        out.extend(part.data.size.to_le_bytes());
        out.extend(part.start.to_le_bytes());
        out.extend(part.len.to_le_bytes());
        put_str(&mut out, &part.data.name);
        put_str(&mut out, &part.data.mime);
    }
    match first {
        None => out.push(0),
        Some((payload, count)) => {
            out.push(1);
            out.extend((count as u32).to_le_bytes());
            out.extend((payload.len() as u32).to_le_bytes());
            out.extend(payload);
        }
    }
    put_str(&mut out, question.task);
    out.extend_from_slice(input);
    (out, files)
}

impl Service for Workers {
    fn request(&self, id: u64, call: Call) -> Result<(), String> {
        let mut reader = Reader::new(&call.body);
        if call.kind == KEEP {
            return self.keep(id, &call);
        }
        let is_stream = call.kind == STREAM;
        if is_stream {
            let keep = reader.u8()?;
            if keep != 0 {
                return Err(format!("unknown rule {keep} for the updates of a stream"));
            }
        }
        let question = Question::decode(reader, &call.handles)?;
        if let Preparation::Unsent(why) = question.preparation {
            self.answer(id, UNSENT, vec![why]);
            return Ok(());
        }
        if self.0.jobs.queued() >= MOST_WAITING {
            self.answer(id, REFUSED, Vec::new());
            return Ok(());
        }
        let (mut tokens, mut records) = (&call.handles[..], &question.records[..]);
        let split = prepared(&question, &mut tokens, &mut records)?;
        let split = split.and_then(|(first, input)| Ok((first, input, parts(tokens, records)?)));
        let (first, input, rest) = match split {
            Ok(split) => split,
            Err(failure) => {
                self.answer(id, FAULT, vec![class(failure)]);
                return Ok(());
            }
        };
        let (order, parts) = order(&question, is_stream, first, rest, input);
        let blobs = parts.iter().map(files::blob).collect::<Result<_, _>>()?;
        let shared = &self.0;
        let timeout = (question.timeout_ms > 0).then(|| {
            let shared = shared.clone();
            later::after(question.timeout_ms.into(), move || {
                shared.jobs.stop(id as f64);
                shared.end(id, |_| Ok(Answer::last(id, TIMEOUT, Vec::new())));
            })
        });
        let told = shared.told(id)?;
        shared.open.borrow_mut().insert(
            id,
            Job {
                files: parts,
                finishes: question.finish_on_cancel,
                news: News {
                    every: if is_stream {
                        PAUSE
                    } else {
                        call.progress_ms.into()
                    },
                    ..News::default()
                },
                _timeout: timeout,
            },
        );
        shared.jobs.start(
            id as f64,
            question.task,
            Uint8Array::from(&order[..]),
            blobs,
            &told,
        );
        Ok(())
    }

    fn cancel(&self, id: u64) {
        // One that finishes is only not heard any more: its answer comes to
        // nobody.
        let mut open = self.0.open.borrow_mut();
        if open.get(&id).is_some_and(|job| !job.finishes) {
            let job = open.remove(&id);
            drop(open);
            drop(job);
            self.0.jobs.stop(id as f64);
        }
    }
}

impl Shared {
    /// What `web/jobs.mjs` calls for a job.
    fn told(self: &Rc<Self>, id: u64) -> Result<Object, String> {
        let told = Object::new();
        let set = |name: &str, act: JsValue| {
            Reflect::set(&told, &name.into(), &act).map_err(crate::app::sentence)
        };
        let shared = self.clone();
        let updated = Closure::<dyn Fn(Vec<u8>)>::new(move |update| {
            shared.news(id, |news| news.updates.push(update));
        });
        set("updated", updated.into_js_value())?;
        let shared = self.clone();
        let reported = Closure::<dyn Fn(f64, f64)>::new(move |done, total| {
            // One that nobody asked to report is not heard.
            shared.news(id, |news| {
                if news.every > 0. {
                    news.report = Some((done, total));
                }
            });
        });
        set("reported", reported.into_js_value())?;
        let shared = self.clone();
        let ended = Closure::<dyn Fn(u8, Vec<u8>)>::new(move |failure, output: Vec<u8>| {
            shared.end(id, |job| match failure {
                0 => result(id, &job.files, &output),
                failure => Err(failure),
            });
        });
        set("ended", ended.into_js_value())?;
        Ok(told)
    }

    /// Take in news of a job, and tell the page soon.
    fn news(self: &Rc<Self>, id: u64, add: impl FnOnce(&mut News)) {
        let mut open = self.open.borrow_mut();
        let Some(job) = open.get_mut(&id) else { return };
        let news = &mut job.news;
        add(news);
        if news.planned.is_some() || (news.updates.is_empty() && news.report.is_none()) {
            return;
        }
        let rest = news
            .told
            .map_or(0., |told| told + news.every - later::now());
        let shared = self.clone();
        news.planned = Some(later::after(rest, move || shared.tell(id)));
    }

    fn tell(&self, id: u64) {
        let mut open = self.open.borrow_mut();
        let Some(job) = open.get_mut(&id) else { return };
        job.news.planned = None;
        job.news.told = Some(later::now());
        let (updates, report) = (
            std::mem::take(&mut job.news.updates),
            job.news.report.take(),
        );
        drop(open);
        if !updates.is_empty() {
            let bytes: usize = updates.iter().map(Vec::len).sum();
            let mut body = (updates.len() as u32).to_le_bytes().to_vec();
            for update in &updates {
                body.extend((update.len() as u32).to_le_bytes());
                body.extend(update);
            }
            self.outbox.send(Answer {
                id,
                last: false,
                tag: UPDATES,
                body,
                handles: PageHandles::default(),
            });
            self.jobs
                .took(id as f64, updates.len() as u32, bytes as u32);
        }
        if let Some((done, total)) = report {
            let total = (total >= 0.).then_some(total as u64);
            // A job receives, as a download does.
            self.outbox
                .send(progress(id, RECEIVING, done as u64, total));
        }
    }

    /// The job has ended. The page hears of what came before the end first.
    fn end(&self, id: u64, answer: impl FnOnce(&Job) -> Result<Answer, u8>) {
        self.tell(id);
        let job = self.open.borrow_mut().remove(&id);
        if let Some(job) = job {
            let answer = answer(&job);
            let fault = |failure| Answer::last(id, FAULT, vec![failure]);
            self.outbox.send(answer.unwrap_or_else(fault));
        }
    }
}

/// The answer to the page from what the job returned, as
/// `crates/web/app/src/jobs.rs` writes it.
fn result(id: u64, sent: &[Part], output: &[u8]) -> Result<Answer, u8> {
    let read = || -> Result<_, String> {
        let mut reader = Reader::new(output);
        let mut files = Vec::new();
        for _ in 0..reader.u32()? {
            files.push(if reader.u8()? == 0 {
                let number = reader.u32()? as usize;
                let (start, len) = (reader.u64()?, reader.u64()?);
                let part = sent.get(number).and_then(|file| file.part(start, len));
                part.ok_or("a job answered with a file that it did not have")?
            } else {
                let (name, mime) = (reader.str()?, reader.str()?);
                let length = reader.u64()? as usize;
                let blob: Blob = files::made(reader.raw(length)?)?;
                let made: FileData = files::file(name, mime, blob).of_the_application();
                Part::whole(Arc::new(made))
            });
        }
        Ok((files, reader.rest().to_vec()))
    };
    let (files, rest) = read().map_err(|reason| {
        crate::log(&reason);
        class(Failure::Internal)
    })?;
    let mut answer = Answer::last(id, RESULT, (files.len() as u32).to_le_bytes().to_vec());
    for file in files {
        answer.body.extend(file.data.size.to_le_bytes());
        put_str(&mut answer.body, &file.data.name);
        put_str(&mut answer.body, &file.data.mime);
        let minted = answer.handles.mint(&FILES, Held::File(file));
        minted.map_err(|_| class(Failure::HandleUnavailable))?;
    }
    answer.body.extend(rest);
    Ok(answer)
}
