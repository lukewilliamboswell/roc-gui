//! The clipboard, and handing links and files to other programs.

use crate::access::Access;
use crate::desk::{Desk, Task};
use crate::elsewhere::{
    COPY_PICTURE, COPY_TEXT, Copy, NotCopied, NotOpened, OPEN_FILE, OPEN_URL, PNG, SHOW_FILE,
    copied, file, opened, url,
};
use crate::lock;
use crate::page_files::NOT_GRANTED;
use roc_gui_wire::batch::Call;
use roc_gui_workers::blocking;
use roc_gui_workers::files::Part;
use roc_gui_workers::service::{Answer, Outbox, Service};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub const KINDS: [u16; 7] = [
    COPY_TEXT,
    COPY_PICTURE,
    OPEN_URL,
    OPEN_FILE,
    SHOW_FILE,
    QUIT,
    QUIT_NOW,
];
const QUIT: u16 = 232;
const QUIT_NOW: u16 = 233;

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
        let answer = move |result| outbox.send(copied(id, result));
        let part = match Copy::decode(call)? {
            Copy::Picture(part) => part,
            Copy::Text(text) => {
                let done = Box::new(move |is_done| {
                    answer(is_done_or_unavailable(is_done));
                });
                self.desk.perform(Task::CopyText { text, done });
                return Ok(());
            }
        };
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
        self.outbox.send(match url(call)? {
            None => opened(id, Err(NotOpened::InvalidUrl)),
            Some(url) if !self.access.scheme(url.scheme()) => {
                Answer::last(id, NOT_GRANTED, Vec::new())
            }
            Some(url) => {
                self.desk.perform(Task::OpenUrl(url.into()));
                opened(id, Ok(()))
            }
        });
        Ok(())
    }

    fn open_file(&self, id: u64, call: &Call) -> Result<(), String> {
        let opens = call.kind == OPEN_FILE;
        let granted = if opens {
            self.access.open_files()
        } else {
            self.access.files()
        };
        if !granted {
            self.outbox.send(Answer::last(id, NOT_GRANTED, Vec::new()));
            return Ok(());
        }
        let part = file(call)?;
        let (desk, outbox) = (self.desk.clone(), self.outbox.clone());
        blocking::submit(move || {
            let result = whereabouts(&part).map(|path| {
                desk.perform(if opens {
                    Task::OpenFile(path)
                } else {
                    Task::ShowInFolder(path)
                });
            });
            outbox.send(opened(id, result));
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

/// Where a file of the person is, if it is still the one that they gave. This
/// may block.
pub(crate) fn whereabouts(part: &Part) -> Result<PathBuf, NotOpened> {
    if part.data.is_own {
        return Err(NotOpened::NotSaved);
    }
    part.data.path().ok_or(NotOpened::Gone)
}

impl Service for Desktop {
    fn request(&self, id: u64, call: Call) -> Result<(), String> {
        match call.kind {
            COPY_TEXT | COPY_PICTURE => self.copy(id, &call),
            OPEN_URL => self.open_url(id, &call),
            OPEN_FILE | SHOW_FILE => self.open_file(id, &call),
            kind => Err(format!("kind {kind} is a command and not a request")),
        }
    }

    /// A copy and an opening go on when nobody waits for them.
    fn cancel(&self, _: u64) {}

    fn command(&self, call: Call) -> Result<(), String> {
        match call.kind {
            QUIT => (self.quit)(true),
            QUIT_NOW => (self.quit)(false),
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
    use crate::elsewhere::{COPIED, NOT_COPIED, NOT_OPENED, OPENED};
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
        for bad in [
            "a.test",
            "https://",
            "file:///etc/passwd",
            "https:",
            "javascript:1",
        ] {
            assert_eq!(open(bad), (NOT_OPENED, vec![1]), "{bad}");
        }
        assert_eq!(hands.opened(), ["https://a.test/x"]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_opens_only_where_the_person_has_it() {
        use roc_gui_workers::files::{FILES, Held};
        use roc_gui_workers::handles::PageHandles;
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
        // A job can answer with a part of a file that it was sent.
        let part = roc_gui_workers::files::Part::whole(Arc::new(file()));
        let part = Held::File(part.part(1, 0).unwrap());
        let mut handles = PageHandles::default();
        handles.mint(&FILES, part).unwrap();
        let (tag, _, _) = page.answer(1, with_handles(229, Vec::new(), handles.give()));
        assert_eq!(tag, OPENED);
        let gone = file();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(open(229, gone), (NOT_OPENED, vec![3]));
    }
}
