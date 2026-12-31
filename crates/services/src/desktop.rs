//! The clipboard, and handing links and files to other programs.

use crate::access::Access;
use crate::desk::{Desk, Task};
use crate::given::page_part;
use crate::lock;
use roc_gui_wire::batch::Call;
use roc_gui_wire::reader::Reader;
use roc_gui_workers::blocking;
use roc_gui_workers::files::Part;
use roc_gui_workers::service::{Answer, Outbox, Service};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use url::Url;

pub const KINDS: [u16; 7] = [19, 64, 228, 229, 230, 232, 233];

const COPIED: u16 = 265;
const NOT_COPIED: u16 = 266;
const OPENED: u16 = 260;
const NOT_OPENED: u16 = 261;
pub(crate) const NOT_GRANTED: u16 = 253;

const MOST_TEXT: usize = 1 << 20;
const MOST_PICTURE: u64 = 32 << 20;
const MOST_URL: usize = 4096;

/// How a PNG file starts.
const PNG: [u8; 8] = *b"\x89PNG\r\n\x1a\n";

/// Why something is not on the clipboard, as tag 266 numbers it.
#[derive(Clone, Copy)]
enum NotCopied {
    Unavailable = 1,
    NotAPicture = 2,
    Unreadable = 3,
    Replaced = 6,
}

pub struct Desktop {
    access: Arc<Access>,
    desk: Arc<dyn Desk>,
    outbox: Arc<Outbox>,
    /// Asks the host to end the application. False goes past a leave guard.
    quit: Box<dyn Fn(bool)>,
    /// Counts copies, so that a slow one does not replace a newer one.
    copies: Arc<Mutex<u64>>,
}

impl Desktop {
    pub fn new(
        access: Arc<Access>,
        desk: Arc<dyn Desk>,
        outbox: Arc<Outbox>,
        quit: impl Fn(bool) + 'static,
    ) -> Self {
        Self {
            access,
            desk,
            outbox,
            quit: Box::new(quit),
            copies: Arc::default(),
        }
    }

    fn copy(&self, id: u64, call: &Call) -> Result<(), String> {
        let mut body = Reader::new(&call.body);
        if !self.access.clipboard() {
            self.outbox.send(Answer::last(id, NOT_GRANTED, Vec::new()));
            return Ok(());
        }
        let number = {
            let mut copies = lock(&self.copies);
            *copies += 1;
            *copies
        };
        let outbox = self.outbox.clone();
        let answer = move |copied: Result<(), NotCopied>| {
            outbox.send(match copied {
                Ok(()) => Answer::last(id, COPIED, Vec::new()),
                Err(why) => Answer::last(id, NOT_COPIED, vec![why as u8]),
            });
        };
        if call.kind == 19 {
            let text = body.str()?;
            let form = body.u8()?;
            if form != 0 || !body.done() || text.len() > MOST_TEXT {
                return Err("a copy of a text is malformed".into());
            }
            let done = Box::new(move |is_done| {
                answer(is_done_or_unavailable(is_done));
            });
            self.desk.perform(Task::CopyText { text, done });
            return Ok(());
        }
        let form = body.u8()?;
        let (start, len) = (body.u64()?, body.u64()?);
        if form != 1 || !body.done() || len > MOST_PICTURE {
            return Err("a copy of a picture is malformed".into());
        }
        let part = page_part(&call.handles, start, len)?;
        let (desk, copies) = (self.desk.clone(), self.copies.clone());
        blocking::submit(move || {
            let png = match part.read() {
                Ok(png) if png.starts_with(&PNG) => png,
                Ok(_) => return answer(Err(NotCopied::NotAPicture)),
                Err(_) => return answer(Err(NotCopied::Unreadable)),
            };
            // The lock keeps a newer copy from coming in between.
            let copies = lock(&copies);
            if *copies != number {
                return answer(Err(NotCopied::Replaced));
            }
            let done = Box::new(move |is_done| {
                answer(is_done_or_unavailable(is_done));
            });
            desk.perform(Task::CopyPicture { png, done });
        });
        Ok(())
    }

    fn open_url(&self, id: u64, call: &Call) -> Result<(), String> {
        let mut body = Reader::new(&call.body);
        let text = body.str()?;
        if !body.done() {
            return Err("a URL to open has bytes after its end".into());
        }
        let answer = match web_address(&text) {
            None => Answer::last(id, NOT_OPENED, vec![1]),
            Some(url) if !self.access.scheme(url.scheme()) => {
                Answer::last(id, NOT_GRANTED, Vec::new())
            }
            Some(url) => {
                self.desk.perform(Task::OpenUrl(url.into()));
                Answer::last(id, OPENED, Vec::new())
            }
        };
        self.outbox.send(answer);
        Ok(())
    }

    fn open_file(&self, id: u64, call: &Call) -> Result<(), String> {
        let opens = call.kind == 229;
        let granted = if opens {
            self.access.open_files()
        } else {
            self.access.files()
        };
        if !granted {
            self.outbox.send(Answer::last(id, NOT_GRANTED, Vec::new()));
            return Ok(());
        }
        let part = page_part(&call.handles, 0, 0)?;
        let (desk, outbox) = (self.desk.clone(), self.outbox.clone());
        blocking::submit(move || {
            let answer = match whereabouts(&part) {
                Err(why) => Answer::last(id, NOT_OPENED, vec![why as u8]),
                Ok(path) => {
                    desk.perform(if opens {
                        Task::OpenFile(path)
                    } else {
                        Task::ShowInFolder(path)
                    });
                    Answer::last(id, OPENED, Vec::new())
                }
            };
            outbox.send(answer);
        });
        Ok(())
    }
}

fn is_done_or_unavailable(is_done: bool) -> Result<(), NotCopied> {
    if is_done {
        Ok(())
    } else {
        Err(NotCopied::Unavailable)
    }
}

/// An absolute URL. One that is about a server names it.
fn web_address(text: &str) -> Option<Url> {
    let url = Url::parse(text).ok()?;
    let has_host = url.host_str().is_some_and(|host| !host.is_empty());
    let needs_host = matches!(url.scheme(), "http" | "https" | "ftp" | "ws" | "wss");
    let is_fine = text.len() <= MOST_URL && (has_host || !needs_host) && url.scheme() != "file";
    is_fine.then_some(url)
}

/// Why the person has no such file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Nowhere {
    Gone = 3,
    NotSaved = 4,
}

/// Where a file of the person is, if it is still the one that they gave. This
/// may block.
pub(crate) fn whereabouts(part: &Part) -> Result<PathBuf, Nowhere> {
    if part.data.is_own {
        return Err(Nowhere::NotSaved);
    }
    part.data.path().ok_or(Nowhere::Gone)
}

impl Service for Desktop {
    fn request(&self, id: u64, call: Call) -> Result<(), String> {
        match call.kind {
            19 | 64 => self.copy(id, &call),
            228 => self.open_url(id, &call),
            229 | 230 => self.open_file(id, &call),
            kind => Err(format!("kind {kind} is a command and not a request")),
        }
    }

    /// A copy and an opening go on when nobody waits for them.
    fn cancel(&self, _: u64) {}

    fn command(&self, call: Call) -> Result<(), String> {
        match call.kind {
            232 => (self.quit)(true),
            233 => (self.quit)(false),
            kind => return Err(format!("kind {kind} is a request and not a command")),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::tests::table;
    use crate::desk::Hands;
    use crate::given::tests::{give, given};
    use crate::tests::{Page, call, text, with_handles};
    use std::rc::Rc;

    fn desktop(grants: &[(u8, Vec<u8>)]) -> (Page, Arc<Hands>) {
        let page = Page::new();
        let hands = Hands::new();
        let access = Arc::new(Access::decode(&table(grants)).unwrap());
        let desktop = Desktop::new(access, hands.clone(), page.outbox.clone(), |_| {});
        page.add(&KINDS, Rc::new(desktop));
        (page, hands)
    }

    fn schemes(name: &str) -> Vec<u8> {
        [1u32.to_le_bytes().to_vec(), text(name)].concat()
    }

    #[test]
    fn a_copy_needs_its_grant() {
        let copy = || call(19, [text("a"), vec![0]].concat());
        let (page, hands) = desktop(&[]);
        assert_eq!(page.answer(1, copy()).0, NOT_GRANTED);
        assert_eq!(hands.clipboard(), None);
        let (page, hands) = desktop(&[(8, Vec::new())]);
        assert_eq!(page.answer(1, copy()).0, COPIED);
        assert_eq!(hands.clipboard().as_deref(), Some("a"));
        assert!(page.try_ask(2, call(19, text("a"))).is_err());
        assert!(
            page.try_ask(3, call(19, [text("a"), vec![1]].concat()))
                .is_err()
        );
    }

    #[test]
    fn a_picture_is_a_png() {
        let (page, hands) = desktop(&[(8, Vec::new())]);
        let copy = |bytes: &[u8]| {
            let file = given("a.png", bytes);
            let body = [&[1][..], &[0; 8], &(bytes.len() as u64).to_le_bytes()].concat();
            with_handles(64, body, give(file))
        };
        let (tag, body, _) = page.answer(1, copy(b"GIF89a"));
        assert_eq!((tag, body), (NOT_COPIED, vec![2]));
        assert_eq!(page.answer(2, copy(b"\x89PNG\r\n\x1a\n...")).0, COPIED);
        assert_eq!(hands.clipboard().as_deref(), Some("picture"));
    }

    #[test]
    fn only_granted_schemes_open() {
        let (page, hands) = desktop(&[(10, schemes("https"))]);
        let open = |url: &str| {
            let (tag, body, _) = page.answer(1, call(228, text(url)));
            (tag, body)
        };
        assert_eq!(open("HTTPS://a.test/x"), (OPENED, Vec::new()));
        assert_eq!(open("http://a.test"), (NOT_GRANTED, Vec::new()));
        for bad in ["a.test", "https://", "file:///etc/passwd", "https:"] {
            assert_eq!(open(bad), (NOT_OPENED, vec![1]), "{bad}");
        }
        assert_eq!(hands.opened(), ["https://a.test/x"]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_opens_only_where_the_person_has_it() {
        let (page, hands) = desktop(&[(11, Vec::new())]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "a").unwrap();
        let file = || crate::given::open(&path, Arc::default()).unwrap();
        let open = |kind, file| {
            let (tag, body, _) = page.answer(1, with_handles(kind, Vec::new(), give(file)));
            (tag, body)
        };
        assert_eq!(open(229, file()), (OPENED, Vec::new()));
        assert_eq!(hands.opened(), ["a.txt"]);
        // To show it needs the other grant.
        assert_eq!(open(230, file()), (NOT_GRANTED, Vec::new()));
        assert_eq!(open(229, given("b", b"b")), (NOT_OPENED, vec![4]));
        let gone = file();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(open(229, gone), (NOT_OPENED, vec![3]));
    }
}
