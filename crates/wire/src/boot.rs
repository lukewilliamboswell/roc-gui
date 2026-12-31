//! What a program declares before it mounts, and the facts the host gives
//! it in return. Both are sequences of `tag:u8 len:u32 body`.

use crate::Result;
use crate::reader::{Reader, put_str};
use std::collections::BTreeSet;

/// Most environment variables a program may declare.
pub const MAX_ENV_VARS: usize = 64;
/// Longest environment variable name, in UTF-8 bytes.
pub const MAX_ENV_KEY_BYTES: usize = 256;
const MAX_MEDIA_QUERIES: usize = 32;
const MAX_MEDIA_QUERY_BYTES: usize = 256;
/// Most days that a program may ask the zone's offsets for, each way.
const MAX_ZONE_DAYS: u16 = 7305;
const MAX_ZONE_OFFSETS: usize = 128;
const MAX_ZONE_NAME_BYTES: usize = 64;
/// How many preferred languages a program takes.
pub const MAX_LANGUAGES: usize = 16;
/// The longest language tag it takes.
pub const MAX_LANGUAGE_BYTES: usize = 64;
const MAX_ENTRY_PATHS: u32 = 4096;
const MAX_ENTRY_PATH_BYTES: usize = 2048;
const MAX_ID_BYTES: usize = 128;

/// How a program's first page comes about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Startup {
    /// It is built from the facts of the boot bytes.
    #[default]
    Live,
    /// It is one of a fixed catalogue of pages, chosen by path alone. The
    /// facts of the surroundings reach the program after it is mounted.
    Catalogue {
        /// The name of the element that the page goes into, as declared.
        root: Vec<u8>,
        paths: Vec<String>,
        /// The page for a path outside the catalogue.
        fallback: Option<u32>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Declarations {
    pub local_keys: Vec<String>,
    pub media_queries: Vec<String>,
    pub zone_days: u16,
    pub session_keys: Vec<String>,
    pub env_vars: Vec<String>,
    pub startup: Startup,
    /// Whether the program registered worker tasks.
    pub has_workers: bool,
    /// What the application is called among all applications.
    pub id: Option<String>,
}

fn strings(reader: &mut Reader<'_>) -> Result<Vec<String>> {
    (0..reader.u32()?).map(|_| reader.str()).collect()
}

fn env_vars(reader: &mut Reader<'_>) -> Result<Vec<String>> {
    let names = strings(reader)?;
    if names.len() > MAX_ENV_VARS {
        return Err(format!(
            "{} environment variables are declared and the limit is {MAX_ENV_VARS}",
            names.len()
        ));
    }
    let mut seen = BTreeSet::new();
    for name in &names {
        if name.is_empty()
            || name.len() > MAX_ENV_KEY_BYTES
            || name.contains(['\0', '='])
            || name.starts_with("ROC_")
        {
            return Err(format!(
                "{name:?} can't be declared as an environment variable"
            ));
        }
        if !seen.insert(name) {
            return Err(format!("environment variable {name:?} is declared twice"));
        }
    }
    Ok(names)
}

fn media_queries(reader: &mut Reader<'_>) -> Result<Vec<String>> {
    let queries = strings(reader)?;
    if queries.len() > MAX_MEDIA_QUERIES {
        return Err(format!(
            "{} media queries are declared and the limit is {MAX_MEDIA_QUERIES}",
            queries.len()
        ));
    }
    let mut seen = BTreeSet::new();
    for query in &queries {
        if query.is_empty() || query.len() > MAX_MEDIA_QUERY_BYTES {
            return Err(format!(
                "a media query has {} bytes, not 1 to {MAX_MEDIA_QUERY_BYTES}",
                query.len()
            ));
        }
        if !seen.insert(query) {
            return Err(format!("media query {query:?} is declared twice"));
        }
    }
    Ok(queries)
}

fn startup(reader: &mut Reader<'_>) -> Result<Startup> {
    match reader.u8()? {
        0 => return Ok(Startup::Live),
        1 => {}
        profile => return Err(format!("unknown startup profile {profile}")),
    }
    let start = reader.rest();
    reader.expanded_name()?;
    let root = start[..start.len() - reader.rest().len()].to_vec();
    let count = reader.u32()?;
    if !(1..=MAX_ENTRY_PATHS).contains(&count) {
        return Err(format!(
            "{count} startup paths are declared, not 1 to {MAX_ENTRY_PATHS}"
        ));
    }
    let mut seen = BTreeSet::new();
    let mut paths = Vec::new();
    for _ in 0..count {
        let path = reader.string()?;
        if !is_path(path) || path.len() > MAX_ENTRY_PATH_BYTES {
            return Err(format!("{path:?} can't be a startup path"));
        }
        if !seen.insert(path) {
            return Err(format!("startup path {path:?} is declared twice"));
        }
        paths.push(path.to_owned());
    }
    let fallback = match reader.u32()? {
        u32::MAX => None,
        index if index < count => Some(index),
        index => return Err(format!("the startup fallback {index} names no path")),
    };
    Ok(Startup::Catalogue {
        root,
        paths,
        fallback,
    })
}

/// The name of a folder is made of it, so it can't lead anywhere else.
fn id(bytes: &[u8]) -> Result<String> {
    let is_letter = |byte: &u8| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-');
    let is_part = |part: &[u8]| !part.is_empty() && part.iter().all(is_letter);
    let is_id = bytes.len() <= MAX_ID_BYTES
        && bytes.contains(&b'.')
        && bytes.split(|&byte| byte == b'.').all(is_part);
    let text = String::from_utf8_lossy(bytes).into_owned();
    if is_id {
        Ok(text)
    } else {
        Err(format!("{text:?} can't be an application's identifier"))
    }
}

fn is_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.starts_with("//")
        && !path.contains(|c| matches!(c, '?' | '#' | '\\' | '\0'..=' '))
}

impl Declarations {
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut out = Self::default();
        let mut reader = Reader::new(bytes);
        let mut seen = Vec::new();
        while !reader.done() {
            let tag = reader.u8()?;
            let len = reader.u32()? as usize;
            let section = reader.raw(len)?;
            let mut body = Reader::new(section);
            seen.push(tag);
            match tag {
                2 => out.local_keys = strings(&mut body)?,
                6 => out.media_queries = media_queries(&mut body)?,
                10 => {
                    out.zone_days = body.u16()?;
                    if out.zone_days > MAX_ZONE_DAYS {
                        return Err(format!(
                            "{} days of zone offsets are declared and the limit is {MAX_ZONE_DAYS}",
                            out.zone_days
                        ));
                    }
                }
                11 => out.session_keys = strings(&mut body)?,
                12 => out.env_vars = env_vars(&mut body)?,
                14 => out.startup = startup(&mut body)?,
                15 => out.has_workers = true,
                16 => out.id = Some(id(body.rest())?),
                other => return Err(format!("unknown declaration section {other}")),
            }
            if tag != 16 && !body.done() {
                return Err(format!("declaration section {tag} has trailing bytes"));
            }
        }
        let mut expected = vec![2, 6, 10, 11, 12, 14];
        expected.extend(out.has_workers.then_some(15));
        expected.extend(out.id.is_some().then_some(16));
        if seen != expected {
            return Err(format!(
                "declaration sections are {seen:?}, not {expected:?}"
            ));
        }
        Ok(out)
    }
}

/// The time zone's offsets over the declared span.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zone {
    pub name: String,
    pub from_ms: i64,
    pub until_ms: i64,
    /// Each instant and the minutes east of UTC that hold from it.
    pub offsets: Vec<(i64, i32)>,
}

/// How the person's region writes numbers, dates and times. The patterns are
/// Unicode's, as in `d MMM y`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub digits: [String; 10],
    pub decimal: String,
    pub grouping: String,
    pub minus: String,
    pub last_group: u8,
    pub other_groups: u8,
    /// How many digits stand before the last group at least.
    pub least_before: u8,
    pub date: String,
    pub time: String,
    pub months: [String; 12],
    pub morning: String,
    pub afternoon: String,
}

impl Default for Region {
    /// The United States, as `Format.en_us` has it.
    fn default() -> Self {
        let months = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        Self {
            digits: std::array::from_fn(|digit| digit.to_string()),
            decimal: ".".into(),
            grouping: ",".into(),
            minus: "-".into(),
            last_group: 3,
            other_groups: 3,
            least_before: 1,
            date: "MMM d, y".into(),
            time: "h:mm a".into(),
            months: months.map(Into::into),
            morning: "AM".into(),
            afternoon: "PM".into(),
        }
    }
}

impl Region {
    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for text in self
            .digits
            .iter()
            .chain([&self.decimal, &self.grouping, &self.minus])
        {
            put_str(&mut out, text);
        }
        out.extend_from_slice(&[self.last_group, self.other_groups, self.least_before]);
        for text in [&self.date, &self.time]
            .into_iter()
            .chain(&self.months)
            .chain([&self.morning, &self.afternoon])
        {
            put_str(&mut out, text);
        }
        out
    }
}

/// The facts the host reads for a program. A specification supplies fixed
/// ones so that a run repeats exactly.
#[derive(Clone, Debug)]
pub struct Facts {
    /// The path, query and fragment of the page, or `/` without one.
    pub url: String,
    pub local: Vec<(String, String)>,
    pub session: Vec<(String, String)>,
    pub env: Vec<(String, String)>,
    pub online: bool,
    pub visible: bool,
    pub region: Region,
    /// One answer for each declared media query.
    pub media: Vec<bool>,
    pub now_ms: i64,
    pub seed: [u8; 16],
    pub languages: Vec<String>,
    pub zone: Zone,
}

impl Default for Facts {
    fn default() -> Self {
        Self {
            url: "/".into(),
            local: Vec::new(),
            session: Vec::new(),
            env: Vec::new(),
            online: true,
            visible: true,
            region: Region::default(),
            media: Vec::new(),
            now_ms: 0,
            seed: [0; 16],
            languages: vec!["en-US".into()],
            zone: Zone {
                name: "UTC".into(),
                from_ms: i64::MIN,
                until_ms: i64::MAX,
                offsets: vec![(i64::MIN, 0)],
            },
        }
    }
}

fn section(out: &mut Vec<u8>, tag: u8, body: &[u8]) {
    out.push(tag);
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body);
}

fn pairs(mut out: Vec<u8>, pairs: &[(String, String)]) -> Vec<u8> {
    out.extend_from_slice(&(pairs.len() as u32).to_le_bytes());
    for (key, value) in pairs {
        put_str(&mut out, key);
        put_str(&mut out, value);
    }
    out
}

impl Facts {
    /// Refuse facts that a program would stop on, with the reason.
    fn check(&self, declared: &Declarations) -> Result<()> {
        if self.media.len() != declared.media_queries.len() {
            return Err(format!(
                "{} media answers for {} declared queries",
                self.media.len(),
                declared.media_queries.len()
            ));
        }
        for (what, pairs, keys) in [
            ("storage key", &self.local, &declared.local_keys),
            ("session key", &self.session, &declared.session_keys),
            ("environment variable", &self.env, &declared.env_vars),
        ] {
            if let Some((key, _)) = pairs.iter().find(|(key, _)| !keys.contains(key)) {
                return Err(format!("the {what} {key:?} is not declared"));
            }
        }
        if !(1..=MAX_LANGUAGES).contains(&self.languages.len())
            || self
                .languages
                .iter()
                .any(|language| language.len() > MAX_LANGUAGE_BYTES)
        {
            return Err(format!(
                "a program takes 1 to {MAX_LANGUAGES} languages of at most {MAX_LANGUAGE_BYTES} bytes"
            ));
        }
        self.zone.check()
    }
}

impl Zone {
    fn check(&self) -> Result<()> {
        let ascending = self.offsets.windows(2).all(|pair| pair[0].0 < pair[1].0);
        let first = self.offsets.first().map(|&(at, _)| at);
        let last = self.offsets.last().map(|&(at, _)| at);
        if self.name.len() > MAX_ZONE_NAME_BYTES
            || self.offsets.len() > MAX_ZONE_OFFSETS
            || first != Some(self.from_ms)
            || last > Some(self.until_ms)
            || !ascending
        {
            return Err(format!(
                "the offsets of time zone {:?} are not 1 to {MAX_ZONE_OFFSETS} ascending ones over its span",
                self.name
            ));
        }
        Ok(())
    }
}

/// The boot bytes for `roc_engine_init`: sections in ascending tag order.
pub fn encode(declared: &Declarations, facts: &Facts) -> Result<Vec<u8>> {
    match &declared.startup {
        Startup::Live => {
            facts.check(declared)?;
            let mut out = common(facts);
            section(&mut out, 12, &pairs(vec![1], &facts.env));
            let mut root = vec![0];
            put_str(&mut root, "");
            put_str(&mut root, "div");
            section(&mut out, 13, &root);
            section(&mut out, 14, &[0]);
            Ok(out)
        }
        Startup::Catalogue { root, .. } => {
            // The first page may not depend on the surroundings, so it gets
            // the same ones everywhere and the path beside them.
            let neutral = Facts {
                media: vec![false; declared.media_queries.len()],
                ..Facts::default()
            };
            let end = facts.url.find(['?', '#']).unwrap_or(facts.url.len());
            let path = &facts.url[..end];
            if !path.starts_with('/') {
                return Err(format!("{path:?} is not the path of a page"));
            }
            let mut out = common(&neutral);
            section(&mut out, 12, &pairs(vec![1], &neutral.env));
            section(&mut out, 13, root);
            // A page made here rather than adopted, of no known index.
            let mut fresh = vec![1, 0];
            fresh.extend_from_slice(&u32::MAX.to_le_bytes());
            put_str(&mut fresh, path);
            section(&mut out, 14, &fresh);
            Ok(out)
        }
    }
}

/// The answer to an environment request: the facts as they are now. The
/// environment variables are left out, since they can't change.
pub fn snapshot(declared: &Declarations, facts: &Facts) -> Result<Vec<u8>> {
    facts.check(declared)?;
    Ok(common(facts))
}

/// The sections that boot bytes and a later snapshot share.
fn common(facts: &Facts) -> Vec<u8> {
    let mut out = Vec::new();
    let mut url = Vec::new();
    put_str(&mut url, &facts.url);
    section(&mut out, 1, &url);
    section(&mut out, 2, &pairs(vec![1], &facts.local));
    section(&mut out, 3, &[u8::from(facts.online)]);
    section(&mut out, 4, &[u8::from(facts.visible)]);
    section(&mut out, 5, &facts.region.encode());
    section(
        &mut out,
        6,
        &facts
            .media
            .iter()
            .map(|&on| u8::from(on))
            .collect::<Vec<_>>(),
    );
    section(&mut out, 7, &facts.now_ms.to_le_bytes());
    section(&mut out, 8, &facts.seed);
    let mut languages = (facts.languages.len() as u32).to_le_bytes().to_vec();
    for language in &facts.languages {
        put_str(&mut languages, language);
    }
    section(&mut out, 9, &languages);
    let mut zone = Vec::new();
    put_str(&mut zone, &facts.zone.name);
    zone.extend_from_slice(&facts.zone.from_ms.to_le_bytes());
    zone.extend_from_slice(&facts.zone.until_ms.to_le_bytes());
    zone.extend_from_slice(&(facts.zone.offsets.len() as u32).to_le_bytes());
    for (at, minutes) in &facts.zone.offsets {
        zone.extend_from_slice(&at.to_le_bytes());
        zone.extend_from_slice(&minutes.to_le_bytes());
    }
    section(&mut out, 10, &zone);
    section(&mut out, 11, &pairs(vec![1], &facts.session));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declared(sections: &[(u8, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (tag, body) in sections {
            section(&mut out, *tag, body);
        }
        out
    }

    const NONE: &[u8] = &[0; 4];

    #[test]
    fn declarations_need_every_section_in_order() {
        let all: [(u8, &[u8]); 6] = [
            (2, NONE),
            (6, NONE),
            (10, &[7, 0]),
            (11, NONE),
            (12, NONE),
            (14, &[0]),
        ];
        let decoded = Declarations::decode(&declared(&all)).unwrap();
        assert_eq!((decoded.zone_days, decoded.has_workers), (7, false));
        let mut with_workers = all.to_vec();
        with_workers.push((15, &[]));
        assert!(
            Declarations::decode(&declared(&with_workers))
                .unwrap()
                .has_workers
        );
        with_workers.push((16, b"com.example.a-1"));
        let decoded = Declarations::decode(&declared(&with_workers)).unwrap();
        assert_eq!(decoded.id.as_deref(), Some("com.example.a-1"));
        let long = [b'a'; 129];
        for wrong in [&b""[..], b"a", b"a..b", b"../a", b"a.B", b"a.b/c", &long] {
            with_workers[7].1 = wrong;
            assert!(Declarations::decode(&declared(&with_workers)).is_err());
        }
        assert!(Declarations::decode(&declared(&all[1..])).is_err());
        let mut swapped = all;
        swapped.swap(0, 1);
        assert!(Declarations::decode(&declared(&swapped)).is_err());
    }

    #[test]
    fn boot_sections_ascend_and_frame_their_bodies() {
        let bytes = encode(&Declarations::default(), &Facts::default()).unwrap();
        let mut reader = Reader::new(&bytes);
        let mut tags = Vec::new();
        while !reader.done() {
            let tag = reader.u8().unwrap();
            let len = reader.u32().unwrap() as usize;
            let body = reader.raw(len).unwrap();
            // Storage and the environment say first that they are available.
            if matches!(tag, 2 | 11 | 12) {
                assert_eq!(body, [1, 0, 0, 0, 0], "section {tag}");
            }
            tags.push(tag);
        }
        assert_eq!(tags, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]);
    }

    fn sections(bytes: &[u8]) -> Vec<(u8, Vec<u8>)> {
        let mut reader = Reader::new(bytes);
        let mut out = Vec::new();
        while !reader.done() {
            let tag = reader.u8().unwrap();
            let len = reader.u32().unwrap() as usize;
            out.push((tag, reader.raw(len).unwrap().to_vec()));
        }
        out
    }

    /// A catalogue of `/` and `/tasks` in a plain `div`, by hand.
    const CATALOGUE: &[u8] = &[
        1, 0, 0, 0, 0, 0, 3, 0, 0, 0, b'd', b'i', b'v', 2, 0, 0, 0, 1, 0, 0, 0, b'/', 6, 0, 0, 0,
        b'/', b't', b'a', b's', b'k', b's', 1, 0, 0, 0,
    ];

    fn declare(media: &[u8], days: &[u8], startup: &[u8]) -> Result<Declarations> {
        Declarations::decode(&declared(&[
            (2, NONE),
            (6, media),
            (10, days),
            (11, NONE),
            (12, NONE),
            (14, startup),
        ]))
    }

    /// `Core.read_startup_boot` is tested with these bytes, and refuses them
    /// without a path, with a query and with anything after them.
    #[test]
    fn a_catalogue_gets_the_path_alone() {
        let declared = declare(&[1, 0, 0, 0, 1, 0, 0, 0, b'm'], &[0, 0], CATALOGUE).unwrap();
        let facts = Facts {
            url: "/tasks?q=live#top".into(),
            now_ms: 9,
            online: false,
            media: vec![true],
            ..Facts::default()
        };
        let sent = sections(&encode(&declared, &facts).unwrap());
        let of = |tag| &sent.iter().find(|(at, _)| *at == tag).unwrap().1;
        assert_eq!(
            of(14)[..],
            [
                1, 0, 255, 255, 255, 255, 6, 0, 0, 0, b'/', b't', b'a', b's', b'k', b's'
            ]
        );
        assert_eq!(of(13)[..], CATALOGUE[1..13]);
        assert_eq!(
            (&of(1)[..], &of(7)[..]),
            (&[1, 0, 0, 0, b'/'][..], &[0; 8][..])
        );
        assert_eq!((&of(3)[..], &of(6)[..]), (&[1][..], &[0][..]));
        let outside = Facts {
            url: "https://x/".into(),
            ..Facts::default()
        };
        assert!(encode(&declared, &outside).is_err());
    }

    #[test]
    fn declarations_beyond_their_limits_are_refused() {
        let media = |queries: &[&str]| {
            let mut out = (queries.len() as u32).to_le_bytes().to_vec();
            for query in queries {
                put_str(&mut out, query);
            }
            out
        };
        assert!(declare(NONE, &[137, 28], &[0]).is_ok());
        assert!(declare(NONE, &[138, 28], &[0]).is_err());
        assert!(declare(&media(&["a", "b"]), &[0, 0], &[0]).is_ok());
        let long = "q".repeat(257);
        let many: Vec<_> = (0..33).map(|n| n.to_string()).collect();
        let many: Vec<_> = many.iter().map(String::as_str).collect();
        for bad in [&["a", "a"][..], &[""], &[&long], &many] {
            assert!(declare(&media(bad), &[0, 0], &[0]).is_err());
        }
        // More strings than the bytes can hold.
        assert!(declare(&[255; 4], &[0, 0], &[0]).is_err());

        for (at, value) in [
            (0, 2),     // An unknown profile.
            (1, 5),     // An unknown namespace.
            (13, 0),    // No paths.
            (13, 3),    // One path more than there is.
            (21, b'x'), // Not a path.
            (31, b'?'), // A query.
            (32, 2),    // A fallback past the paths.
        ] {
            let mut bad = CATALOGUE.to_vec();
            bad[at] = value;
            assert!(declare(NONE, &[0, 0], &bad).is_err(), "byte {at}");
        }
        for end in 0..CATALOGUE.len() {
            assert!(declare(NONE, &[0, 0], &CATALOGUE[..end]).is_err());
        }
        assert!(declare(NONE, &[0, 0], &[CATALOGUE, &[0]].concat()).is_err());
        assert!(declare(NONE, &[0, 0], &[0, 0]).is_err());
    }

    /// `Boot.read_snapshot` stops after section 11.
    #[test]
    fn a_snapshot_leaves_out_the_environment_variables() {
        let none = Declarations::default();
        let sent = sections(&snapshot(&none, &Facts::default()).unwrap());
        let tags: Vec<_> = sent.iter().map(|(tag, _)| *tag).collect();
        assert_eq!(tags, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
        assert_eq!(sent[0].1, [1, 0, 0, 0, b'/']);
        assert_eq!(
            sent[8].1,
            [1, 0, 0, 0, 5, 0, 0, 0, b'e', b'n', b'-', b'U', b'S']
        );
        let mut zone = vec![3, 0, 0, 0, b'U', b'T', b'C'];
        zone.extend([0, 0, 0, 0, 0, 0, 0, 128]);
        zone.extend([255, 255, 255, 255, 255, 255, 255, 127]);
        zone.extend([1, 0, 0, 0]);
        zone.extend([0, 0, 0, 0, 0, 0, 0, 128, 0, 0, 0, 0]);
        assert_eq!(sent[9].1, zone);
    }

    #[test]
    fn facts_that_a_program_would_stop_on_are_refused_first() {
        let declared = Declarations {
            local_keys: vec!["theme".into()],
            ..Default::default()
        };
        let good = Facts {
            local: vec![("theme".into(), "dark".into())],
            ..Facts::default()
        };
        assert!(encode(&declared, &good).is_ok());
        let spoil: [fn(&mut Facts); 9] = [
            |facts| facts.local[0].0 = "other".into(),
            |facts| facts.session = vec![("draft".into(), String::new())],
            |facts| facts.env = vec![("HOME".into(), String::new())],
            |facts| facts.media = vec![true],
            |facts| facts.languages.clear(),
            |facts| facts.languages = vec!["en".into(); 17],
            |facts| facts.zone.offsets.clear(),
            |facts| facts.zone.offsets[0].0 += 1,
            |facts| facts.zone.offsets.push((i64::MIN, 60)),
        ];
        for (index, spoil) in spoil.iter().enumerate() {
            let mut facts = good.clone();
            spoil(&mut facts);
            assert!(encode(&declared, &facts).is_err(), "spoiled fact {index}");
            assert!(snapshot(&declared, &facts).is_err(), "spoiled fact {index}");
        }
    }
}
