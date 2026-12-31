//! What the application may reach: the grants that were sealed before it
//! started, and what the person took back since.
//!
//! Every service asks here before it does anything outside of the
//! application. The program's own checks only make better messages.

use roc_gui_wire::reader::Reader;
use roc_gui_workers::grants::{Endpoint, Grants as JobGrants, Withdrawn};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// One feature of the grant table, by its number there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Feature {
    Http = 1,
    Workers = 2,
    Sqlite = 4,
    Tcp = 5,
    Programs = 6,
    Files = 7,
    Clipboard = 8,
    OpenUrls = 10,
    OpenFiles = 11,
}

impl Feature {
    fn read(number: u8) -> Option<Self> {
        [
            Self::Http,
            Self::Workers,
            Self::Sqlite,
            Self::Tcp,
            Self::Programs,
            Self::Files,
            Self::Clipboard,
            Self::OpenUrls,
            Self::OpenFiles,
        ]
        .into_iter()
        .find(|feature| *feature as u8 == number)
    }

    /// The grant, as an application lists it.
    fn grant(self) -> &'static str {
        match self {
            Self::Http => "Grants.http",
            Self::Workers => "Grants.workers",
            Self::Sqlite => "Grants.sqlite",
            Self::Tcp => "Grants.tcp",
            Self::Programs => "Grants.cmd",
            Self::Files => "Grants.files",
            Self::Clipboard => "Grants.clipboard",
            Self::OpenUrls => "Grants.open_urls",
            Self::OpenFiles => "Grants.open_files",
        }
    }
}

/// A scheme, a host and a port. Hosts are lower case.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Origin {
    pub secure: bool,
    pub host: String,
    pub port: u16,
}

impl std::fmt::Display for Origin {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (scheme, usual) = if self.secure {
            ("https", 443)
        } else {
            ("http", 80)
        };
        write!(out, "{scheme}://{}", self.host)?;
        if self.port != usual {
            write!(out, ":{}", self.port)?;
        }
        Ok(())
    }
}

/// The sealed table.
#[derive(Default)]
pub struct Access {
    /// Every grant of the table, in its order there.
    listed: Vec<Feature>,
    origins: Option<Vec<Origin>>,
    /// Schemes that may be opened, in lower case.
    schemes: Option<Vec<String>>,
    sqlite: bool,
    files: bool,
    clipboard: bool,
    open_files: bool,
    /// The part that the workers check.
    jobs: JobGrants,
    taken: Taken,
}

/// What the person took back.
#[derive(Default)]
struct Taken {
    http: AtomicBool,
    sqlite: AtomicBool,
    files: Arc<AtomicBool>,
    clipboard: AtomicBool,
    open_urls: AtomicBool,
    open_files: AtomicBool,
    jobs: Arc<Withdrawn>,
}

/// A grant as the person sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub feature: Feature,
    pub what: &'static str,
    /// The names that the grant lists.
    pub listed: Vec<String>,
    pub withdrawn: bool,
}

impl Access {
    pub fn decode(table: &[u8]) -> Result<Self, String> {
        let mut out = Self {
            jobs: JobGrants::decode(table)?,
            ..Self::default()
        };
        out.taken.jobs = out.jobs.withdrawn.clone();
        let mut reader = Reader::new(table);
        for _ in 0..reader.u32()? {
            let feature = reader.u8()?;
            let listed = Feature::read(feature)
                .ok_or_else(|| format!("this host knows no grant {feature}"))?;
            out.listed.push(listed);
            let length = reader.u32()? as usize;
            let mut body = Reader::new(reader.raw(length)?);
            match listed {
                Feature::Http => {
                    let mut origins = Vec::new();
                    for _ in 0..body.u32()? {
                        origins.push(Origin {
                            secure: body.u8()? == 1,
                            host: body.str()?.to_ascii_lowercase(),
                            port: body.u16()?,
                        });
                    }
                    out.origins = Some(origins);
                }
                // The workers decode these.
                Feature::Workers | Feature::Tcp | Feature::Programs => continue,
                Feature::Sqlite => out.sqlite = true,
                Feature::Files => out.files = true,
                Feature::Clipboard => out.clipboard = true,
                Feature::OpenUrls => {
                    let mut schemes = Vec::new();
                    for _ in 0..body.u32()? {
                        schemes.push(body.str()?.to_ascii_lowercase());
                    }
                    out.schemes = Some(schemes);
                }
                Feature::OpenFiles => out.open_files = true,
            }
            if !body.done() {
                return Err(format!("grant {feature} has bytes after its end"));
            }
        }
        if !reader.done() {
            return Err("the grants have bytes after their end".into());
        }
        Ok(out)
    }

    /// Refuse an application that lists what this host can't offer. It would
    /// otherwise start, and break where it first uses that.
    pub fn check_offered(&self, lacks: &[Feature], here: &str) -> Result<(), String> {
        let mut names = Vec::new();
        for feature in &self.listed {
            if lacks.contains(feature) {
                names.push(feature.grant());
            }
        }
        if names.is_empty() {
            return Ok(());
        }
        Err(format!(
            "the application lists {}, which {here} does not offer",
            names.join(" and ")
        ))
    }

    /// The grants that the workers check.
    pub fn jobs(&self) -> &JobGrants {
        &self.jobs
    }

    pub fn has_workers(&self) -> bool {
        self.jobs.workers
    }

    /// The servers that the grants list.
    pub fn origins(&self) -> &[Origin] {
        self.origins.as_deref().unwrap_or_default()
    }

    pub fn origin(&self, origin: &Origin) -> bool {
        let has = |origins: &Vec<Origin>| origins.contains(origin);
        self.origins.as_ref().is_some_and(has) && !self.taken.http.load(Ordering::Relaxed)
    }

    pub fn sqlite(&self) -> bool {
        self.sqlite && !self.taken.sqlite.load(Ordering::Relaxed)
    }

    pub fn files(&self) -> bool {
        self.files && !self.taken.files.load(Ordering::Relaxed)
    }

    /// Whether the application declares that it takes files, also when the
    /// person took them back.
    pub fn declares_files(&self) -> bool {
        self.files
    }

    /// Set once the person takes back the files that they gave.
    pub fn files_withdrawn(&self) -> Arc<AtomicBool> {
        self.taken.files.clone()
    }

    pub fn clipboard(&self) -> bool {
        self.clipboard && !self.taken.clipboard.load(Ordering::Relaxed)
    }

    /// Whether URLs with this scheme may be opened.
    pub fn scheme(&self, scheme: &str) -> bool {
        let has = |schemes: &Vec<String>| {
            let mut schemes = schemes.iter();
            schemes.any(|granted| granted.eq_ignore_ascii_case(scheme))
        };
        self.schemes.as_ref().is_some_and(has) && !self.taken.open_urls.load(Ordering::Relaxed)
    }

    pub fn open_files(&self) -> bool {
        self.open_files && !self.taken.open_files.load(Ordering::Relaxed)
    }

    fn flag(&self, feature: Feature) -> Option<&AtomicBool> {
        Some(match feature {
            Feature::Http => &self.taken.http,
            Feature::Sqlite => &self.taken.sqlite,
            Feature::Files => &self.taken.files,
            Feature::Clipboard => &self.taken.clipboard,
            Feature::OpenUrls => &self.taken.open_urls,
            Feature::OpenFiles => &self.taken.open_files,
            Feature::Tcp => &self.taken.jobs.tcp,
            Feature::Programs => &self.taken.jobs.programs,
            // Jobs reach nothing by themselves.
            Feature::Workers => return None,
        })
    }

    /// Refuse a feature from now on. What was done stays done.
    pub fn withdraw(&self, feature: Feature) {
        if let Some(flag) = self.flag(feature) {
            flag.store(true, Ordering::Relaxed);
        }
    }

    /// Every grant that reaches out of the application.
    pub fn lines(&self) -> Vec<Line> {
        let mut out = Vec::new();
        let mut line = |feature, what, listed| {
            let flag = self.flag(feature);
            out.push(Line {
                feature,
                what,
                listed,
                withdrawn: flag.is_some_and(|flag| flag.load(Ordering::Relaxed)),
            });
        };
        if let Some(origins) = &self.origins {
            let origins = origins.iter().map(ToString::to_string).collect();
            line(Feature::Http, "Ask these web servers", origins);
        }
        if !self.jobs.tcp.is_empty() {
            let show = |endpoint: &Endpoint| match endpoint {
                Endpoint::Exact { host, port } => format!("{host}, port {port}"),
                Endpoint::AnyHost { port } => format!("any computer, port {port}"),
                Endpoint::Any => "any computer".to_owned(),
            };
            let endpoints = self.jobs.tcp.iter().map(show).collect();
            line(Feature::Tcp, "Connect to these computers", endpoints);
        }
        if !self.jobs.programs.is_empty() {
            let programs = self.jobs.programs.clone();
            line(Feature::Programs, "Run these programs as you", programs);
        }
        let none = Vec::new;
        if self.files {
            line(
                Feature::Files,
                "Use files and folders that you choose",
                none(),
            );
        }
        if self.sqlite {
            line(
                Feature::Sqlite,
                "Keep databases, and read those that you choose",
                none(),
            );
        }
        if self.clipboard {
            line(Feature::Clipboard, "Copy to the clipboard", none());
        }
        if let Some(schemes) = &self.schemes {
            line(
                Feature::OpenUrls,
                "Open links of these kinds",
                schemes.clone(),
            );
        }
        if self.open_files {
            line(Feature::OpenFiles, "Open files in other programs", none());
        }
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use roc_gui_wire::reader::put_str;

    /// The table that `GrantHost.seal` writes.
    pub(crate) fn table(entries: &[(u8, Vec<u8>)]) -> Vec<u8> {
        let mut out = (entries.len() as u32).to_le_bytes().to_vec();
        for (feature, body) in entries {
            out.push(*feature);
            out.extend((body.len() as u32).to_le_bytes());
            out.extend(body);
        }
        out
    }

    pub(crate) fn origins(list: &[(bool, &str, u16)]) -> Vec<u8> {
        let mut out = (list.len() as u32).to_le_bytes().to_vec();
        for (secure, host, port) in list {
            out.push(u8::from(*secure));
            put_str(&mut out, host);
            out.extend(port.to_le_bytes());
        }
        out
    }

    #[test]
    fn only_what_is_listed_is_granted() {
        let mut schemes = 1u32.to_le_bytes().to_vec();
        put_str(&mut schemes, "https");
        let table = table(&[
            (1, origins(&[(true, "a.test", 443)])),
            (7, Vec::new()),
            (10, schemes),
        ]);
        let access = Access::decode(&table).unwrap();
        let origin = |secure, host: &str, port| Origin {
            secure,
            host: host.into(),
            port,
        };
        assert!(access.origin(&origin(true, "a.test", 443)));
        for other in [
            origin(false, "a.test", 443),
            origin(true, "a.test", 444),
            origin(true, "b.a.test", 443),
            origin(true, "a.test.", 443),
        ] {
            assert!(!access.origin(&other), "{other}");
        }
        assert!(access.files() && access.scheme("HTTPS"));
        assert!(!access.scheme("file") && !access.clipboard() && !access.sqlite());
        assert!(!access.open_files() && !access.has_workers());
        assert!((0..table.len()).all(|end| Access::decode(&table[..end]).is_err()));
    }

    #[test]
    fn what_is_withdrawn_is_refused() {
        let table = table(&[(1, origins(&[(false, "a.test", 80)])), (7, Vec::new())]);
        let access = Access::decode(&table).unwrap();
        let withdrawn = access.files_withdrawn();
        access.withdraw(Feature::Files);
        assert!(!access.files() && withdrawn.load(Ordering::Relaxed));
        let lines = access.lines();
        assert_eq!(lines[0].listed, ["http://a.test"]);
        assert_eq!(
            lines.iter().map(|line| line.withdrawn).collect::<Vec<_>>(),
            [false, true]
        );
    }

    #[test]
    fn a_grant_that_the_host_lacks_is_refused_by_its_name() {
        // A TCP grant that admits nothing is a use of the service all the same.
        let none = 0u32.to_le_bytes().to_vec();
        let table = table(&[(4, Vec::new()), (5, none), (7, Vec::new())]);
        let access = Access::decode(&table).unwrap();
        let check = |lacks: &[Feature]| access.check_offered(lacks, "a browser");
        assert_eq!(check(&[]), Ok(()));
        assert_eq!(check(&[Feature::Programs, Feature::OpenFiles]), Ok(()));
        assert_eq!(
            check(&[Feature::Tcp, Feature::Sqlite, Feature::Programs]).unwrap_err(),
            "the application lists Grants.sqlite and Grants.tcp, which a browser does not offer"
        );
    }

    #[test]
    fn unknown_grants_stop_the_start() {
        assert!(Access::decode(&table(&[(3, Vec::new())])).is_err());
        assert!(Access::decode(&table(&[(7, vec![1])])).is_err());
    }
}
