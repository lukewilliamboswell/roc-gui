//! What a program declares before it mounts, and the facts the host gives
//! it in return. Both are sequences of `tag:u8 len:u32 body`.

use crate::Result;
use crate::reader::{Reader, put_str};
use std::collections::BTreeSet;

/// Most environment variables a program may declare.
pub const MAX_ENV_VARS: usize = 64;
/// Longest environment variable name, in UTF-8 bytes.
pub const MAX_ENV_KEY_BYTES: usize = 256;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Declarations {
    pub local_keys: Vec<String>,
    pub media_queries: Vec<String>,
    pub zone_days: u16,
    pub session_keys: Vec<String>,
    pub env_vars: Vec<String>,
    /// The body of section 14, which the boot bytes answer.
    pub startup: Vec<u8>,
    /// Whether the program registered worker tasks.
    pub has_workers: bool,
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
                6 => out.media_queries = strings(&mut body)?,
                10 => out.zone_days = body.u16()?,
                11 => out.session_keys = strings(&mut body)?,
                12 => out.env_vars = env_vars(&mut body)?,
                14 => {
                    out.startup = section.to_vec();
                    continue;
                }
                15 => out.has_workers = true,
                other => return Err(format!("unknown declaration section {other}")),
            }
            if !body.done() {
                return Err(format!("declaration section {tag} has trailing bytes"));
            }
        }
        let expected: &[u8] = if out.has_workers {
            &[2, 6, 10, 11, 12, 14, 15]
        } else {
            &[2, 6, 10, 11, 12, 14]
        };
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

/// The boot bytes for `roc_engine_init`: sections in ascending tag order.
pub fn encode(declared: &Declarations, facts: &Facts) -> Result<Vec<u8>> {
    let mut out = environment(facts);
    let mut startup = Reader::new(&declared.startup);
    match startup.u8()? {
        0 => {
            let mut root = vec![0];
            put_str(&mut root, "");
            put_str(&mut root, "div");
            section(&mut out, 13, &root);
            section(&mut out, 14, &[0]);
        }
        1 => {
            let start = startup.rest();
            startup.name()?;
            section(&mut out, 13, &start[..start.len() - startup.rest().len()]);
            section(&mut out, 14, &[1, 0, 0xff, 0xff, 0xff, 0xff]);
        }
        profile => return Err(format!("unknown startup profile {profile}")),
    }
    Ok(out)
}

/// The environment sections, which also answer a later environment request.
pub fn environment(facts: &Facts) -> Vec<u8> {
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
    section(&mut out, 12, &pairs(vec![1], &facts.env));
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
        assert!(Declarations::decode(&declared(&all[1..])).is_err());
        let mut swapped = all;
        swapped.swap(0, 1);
        assert!(Declarations::decode(&declared(&swapped)).is_err());
    }

    #[test]
    fn boot_sections_ascend_and_frame_their_bodies() {
        let declared = Declarations {
            startup: vec![0],
            ..Default::default()
        };
        let bytes = encode(&declared, &Facts::default()).unwrap();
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
}
