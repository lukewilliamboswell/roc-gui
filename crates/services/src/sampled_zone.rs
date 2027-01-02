//! The person's time zone, from a host that tells only the offset at an
//! instant, as a browser does.

use roc_gui_wire::boot::Zone;

const DAY: i64 = 24 * 60 * 60 * 1000;
const MINUTE: i64 = 60 * 1000;

/// The offsets for so many days before and after now. `offset` answers the
/// minutes east of UTC. No zone changes twice in a day.
pub fn sampled_zone(name: String, offset: impl Fn(i64) -> i32, now_ms: i64, days: u16) -> Zone {
    let span = i64::from(days) * DAY;
    let (from_ms, until_ms) = (now_ms - span, now_ms + span);
    let mut offsets = vec![(from_ms, offset(from_ms))];
    let mut at = from_ms;
    while at < until_ms {
        let next = (at + DAY).min(until_ms);
        let (before, after) = (offset(at), offset(next));
        if before != after {
            // The change is at a whole minute after `low`, and not after
            // `high`.
            let mut low = at.div_euclid(MINUTE);
            let mut high = next.div_euclid(MINUTE) + i64::from(next % MINUTE != 0);
            while high - low > 1 {
                let middle = low + (high - low) / 2;
                if offset(middle * MINUTE) == before {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            offsets.push((high * MINUTE, after));
        }
        at = next;
    }
    Zone {
        name,
        from_ms,
        until_ms,
        offsets,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::offsets;
    use jiff::Timestamp;
    use jiff::tz::TimeZone;

    #[test]
    fn it_finds_the_changes_that_the_zone_has() {
        for name in [
            "UTC",
            "Europe/Berlin",
            "America/New_York",
            "Australia/Lord_Howe",
            "Africa/Casablanca",
            "Pacific/Apia",
            "Asia/Kathmandu",
        ] {
            let zone = TimeZone::get(name).unwrap();
            let at = |ms| zone.to_offset(Timestamp::from_millisecond(ms).unwrap());
            // The second is within a minute of a change in Berlin.
            for now in [1_800_000_000_123, 1_806_195_599_999, 1_325_239_200_000] {
                let found = sampled_zone(name.into(), |ms| at(ms).seconds() / 60, now, 800);
                let known = offsets(&zone, now, 800).unwrap();
                assert_eq!(found.offsets, known.offsets, "{name} at {now}");
                assert_eq!(
                    (found.from_ms, found.until_ms),
                    (known.from_ms, known.until_ms)
                );
            }
        }
    }
}
