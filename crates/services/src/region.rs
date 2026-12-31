//! How the person's system writes numbers and dates, which languages they
//! prefer and which time zone they are in.

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use roc_gui_wire::boot::{MAX_LANGUAGE_BYTES, MAX_LANGUAGES, Region, Zone};

/// The languages that the person prefers, the first one most. American English
/// stands in when the system names none.
pub fn languages() -> Vec<String> {
    usable(sys_locale::get_locales())
}

fn usable(names: impl Iterator<Item = String>) -> Vec<String> {
    let is_tag = |name: &String| {
        (1..=MAX_LANGUAGE_BYTES).contains(&name.len())
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && name != "C"
            && name != "POSIX"
    };
    let mut languages: Vec<String> = Vec::new();
    for name in names.filter(is_tag) {
        if languages.len() < MAX_LANGUAGES && !languages.contains(&name) {
            languages.push(name);
        }
    }
    if languages.is_empty() {
        languages.push("en-US".into());
    }
    languages
}

/// The offsets of the person's time zone for so many days before and after
/// now. The system may know no zone, and then this is an error.
pub fn zone(now_ms: i64, days: u16) -> Result<Zone, String> {
    let zone = TimeZone::try_system().map_err(|error| error.to_string())?;
    offsets(&zone, now_ms, days)
}

pub(crate) fn offsets(zone: &TimeZone, now_ms: i64, days: u16) -> Result<Zone, String> {
    let instant = |ms| Timestamp::from_millisecond(ms).map_err(|error| error.to_string());
    let span = SignedDuration::from_hours(24 * i64::from(days)).as_millis() as i64;
    let (from_ms, until_ms) = (now_ms - span, now_ms + span);
    let from = instant(from_ms)?;
    instant(until_ms)?;
    let mut offsets = vec![(from_ms, zone.to_offset(from).seconds() / 60)];
    for transition in zone.following(from) {
        let at = transition.timestamp().as_millisecond();
        if at > until_ms {
            break;
        }
        let minutes = transition.offset().seconds() / 60;
        // Some transitions change only the name of the time.
        if at > from_ms && offsets.last().is_none_or(|&(_, last)| last != minutes) {
            offsets.push((at, minutes));
        }
    }
    Ok(Zone {
        name: zone.iana_name().unwrap_or("").to_owned(),
        from_ms,
        until_ms,
        offsets,
    })
}

/// How the system is set to write numbers, dates and times. American forms
/// stand in for what it does not say.
pub fn region() -> Region {
    #[cfg(unix)]
    if let Some(region) = from_the_system() {
        return region;
    }
    Region::default()
}

#[cfg(all(unix, not(target_os = "macos")))]
use libc::nl_langinfo_l;

// The libc crate has no declaration of it for macOS.
#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn nl_langinfo_l(item: libc::nl_item, locale: libc::locale_t) -> *mut std::ffi::c_char;
}

#[cfg(unix)]
fn from_the_system() -> Option<Region> {
    use std::ffi::{CStr, CString};
    // SAFETY: the empty name asks for the locale that the environment names.
    // Nothing is changed for the rest of the process.
    let locale = unsafe {
        let name = CString::default();
        libc::newlocale(libc::LC_ALL_MASK, name.as_ptr(), std::ptr::null_mut())
    };
    if locale.is_null() {
        return None;
    }
    let item = |item| {
        // SAFETY: the locale is open, and the text is copied at once.
        let text = unsafe { CStr::from_ptr(nl_langinfo_l(item, locale)) };
        text.to_str().ok().map(str::to_owned)
    };
    let months = [
        libc::ABMON_1,
        libc::ABMON_2,
        libc::ABMON_3,
        libc::ABMON_4,
        libc::ABMON_5,
        libc::ABMON_6,
        libc::ABMON_7,
        libc::ABMON_8,
        libc::ABMON_9,
        libc::ABMON_10,
        libc::ABMON_11,
        libc::ABMON_12,
    ];
    let facts = (|| {
        Some(Facts {
            codeset: item(libc::CODESET)?,
            decimal: item(libc::RADIXCHAR)?,
            grouping: item(libc::THOUSEP)?,
            date: item(libc::D_FMT)?,
            time: item(libc::T_FMT)?,
            twelve_hours: item(libc::T_FMT_AMPM)?,
            months: months.iter().filter_map(|&month| item(month)).collect(),
            morning: item(libc::AM_STR)?,
            afternoon: item(libc::PM_STR)?,
        })
    })();
    // SAFETY: nothing uses it any more.
    unsafe { libc::freelocale(locale) };
    facts?.region()
}

/// What the system says of a locale. Dates and times are in the notation of
/// `strftime`.
#[cfg(unix)]
struct Facts {
    codeset: String,
    decimal: String,
    grouping: String,
    date: String,
    time: String,
    twelve_hours: String,
    months: Vec<String>,
    morning: String,
    afternoon: String,
}

#[cfg(unix)]
impl Facts {
    fn region(self) -> Option<Region> {
        // This is what a system says that was set to nothing.
        let is_unset = self.grouping.is_empty() && self.date == "%m/%d/%y";
        if is_unset || !self.codeset.eq_ignore_ascii_case("utf-8") {
            return None;
        }
        let time = if self.time.contains("%r") {
            &self.twelve_hours
        } else {
            &self.time
        };
        Some(Region {
            decimal: self.decimal,
            grouping: self.grouping,
            date: pattern(&self.date)?,
            time: pattern(time)?,
            months: self.months.try_into().ok()?,
            morning: self.morning,
            afternoon: self.afternoon,
            ..Region::default()
        })
    }
}

/// A date or a time without its seconds, in Unicode's notation. `None` when it
/// asks for more than that has here.
#[cfg(unix)]
fn pattern(format: &str) -> Option<String> {
    let mut out = String::new();
    let mut text = String::new();
    let mut chars = format.chars().peekable();
    while let Some(char) = chars.next() {
        if char != '%' {
            text.push(char);
            continue;
        }
        let mut form = chars.next()?;
        let is_short = form == '-';
        while matches!(form, '-' | 'E' | 'O' | '0' | '_') {
            form = chars.next()?;
        }
        let field = match (form, is_short) {
            ('d', false) => "dd",
            ('d' | 'e', _) => "d",
            ('m', false) => "MM",
            ('m', true) => "M",
            ('b' | 'B' | 'h', _) => "MMM",
            ('y', _) => "yy",
            ('Y', _) => "y",
            ('H', false) => "HH",
            ('H' | 'k', _) => "H",
            ('I', false) => "hh",
            ('I' | 'l', _) => "h",
            ('M', _) => "mm",
            ('p' | 'P', _) => "a",
            ('T' | 'R', _) => "HH:mm",
            ('F', _) => "y-MM-dd",
            ('D', _) => "MM/dd/yy",
            ('S', _) => {
                // What stands before the seconds goes with them.
                text.clear();
                continue;
            }
            _ => return None,
        };
        put_text(&mut out, &std::mem::take(&mut text));
        out.push_str(field);
    }
    put_text(&mut out, &text);
    (!out.is_empty()).then_some(out)
}

/// Text in a pattern. Letters are quoted, because each means a field.
#[cfg(unix)]
fn put_text(out: &mut String, text: &str) {
    if text.contains(|c: char| c.is_ascii_alphabetic() || c == '\'') {
        out.push('\'');
        out.push_str(&text.replace('\'', "''"));
        out.push('\'');
    } else {
        out.push_str(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_change_with_the_season() {
        let zone = TimeZone::get("Europe/Berlin").unwrap();
        // 1 June 2025
        let now = 1_748_736_000_000;
        let year = offsets(&zone, now, 200).unwrap();
        assert_eq!(year.name, "Europe/Berlin");
        let minutes: Vec<_> = year.offsets.iter().map(|&(_, minutes)| minutes).collect();
        assert_eq!(minutes, [60, 120, 60]);
        assert_eq!(year.offsets[0].0, year.from_ms);
        // 30 March 2025, 01:00 UTC
        assert_eq!(year.offsets[1].0, 1_743_296_400_000);
        let day = offsets(&zone, now, 0).unwrap();
        assert_eq!((day.from_ms, day.until_ms), (now, now));
        assert_eq!(day.offsets, [(now, 120)]);
        // The most that a program can ask for fits the wire's limit.
        assert!(offsets(&zone, now, 7305).unwrap().offsets.len() <= 128);
        assert!(offsets(&zone, i64::MAX / 2, 1).is_err());
    }

    #[test]
    fn languages_are_tags_and_never_none() {
        let list = |names: &[&str]| usable(names.iter().map(|&name| name.to_owned()));
        assert_eq!(list(&["de-DE", "en", "de-DE", "a b", "C"]), ["de-DE", "en"]);
        assert_eq!(list(&[]), ["en-US"]);
        let many: Vec<String> = (0..40).map(|n| format!("x-{n}")).collect();
        assert_eq!(usable(many.into_iter()).len(), MAX_LANGUAGES);
    }

    #[cfg(unix)]
    #[test]
    fn formats_become_patterns() {
        let same = [
            ("%d.%m.%Y", "dd.MM.y"),
            ("%m/%d/%Y", "MM/dd/y"),
            ("%Y年%m月%d日", "y年MM月dd日"),
            ("%-d de %b de %Y", "d' de 'MMM' de 'y"),
            ("%F", "y-MM-dd"),
            ("%H:%M:%S", "HH:mm"),
            ("%T", "HH:mm"),
            ("%I:%M:%S %p", "hh:mm a"),
            ("%H h %M", "HH' h 'mm"),
        ];
        for (format, wanted) in same {
            assert_eq!(pattern(format).as_deref(), Some(wanted), "{format}");
        }
        assert_eq!(pattern("%A"), None);
        assert_eq!(pattern("%"), None);
    }
}
