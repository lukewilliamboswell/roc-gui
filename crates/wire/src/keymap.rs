//! Keymaps as the frontends encode them: which chords a listener hears.

use crate::Result;
use crate::event::{Chord, Modifiers};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Whether hearing the chord keeps the host from acting on it too.
    pub prevent: bool,
    /// Whether the chord is ignored while a person edits text.
    pub outside_text: bool,
    /// `None` hears every key.
    pub chord: Option<Chord>,
}

/// Decode `(p|k)(a|o)(C|-)(A|-)(S|-)(M|-)(P|-)<len>:<key>` entries. A final
/// `a*` or `o*` hears every key and prevents nothing.
pub fn decode(text: &str) -> Result<Vec<Entry>> {
    let bad = || format!("malformed keymap {text:?}");
    let mut out = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let head = rest.as_bytes();
        if matches!(rest, "a*" | "o*") {
            out.push(Entry {
                prevent: false,
                outside_text: rest == "o*",
                chord: None,
            });
            break;
        }
        let prevent = match head[0] {
            b'p' => true,
            b'k' => false,
            _ => return Err(bad()),
        };
        let outside_text = match head.get(1) {
            Some(b'a') => false,
            Some(b'o') => true,
            _ => return Err(bad()),
        };
        let mut flags = [false; 5];
        for (index, (flag, letter)) in flags.iter_mut().zip(*b"CASMP").enumerate() {
            *flag = match head.get(2 + index) {
                Some(&byte) if byte == letter => true,
                Some(b'-') => false,
                _ => return Err(bad()),
            };
        }
        let (len, after) = rest
            .get(7..)
            .and_then(|tail| tail.split_once(':'))
            .ok_or_else(bad)?;
        if len.len() > 1 && len.starts_with('0') || !len.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(bad());
        }
        let len: usize = len.parse().map_err(|_| bad())?;
        let key = after.get(..len).ok_or_else(bad)?;
        let [ctrl, alt, shift, meta, primary] = flags;
        out.push(Entry {
            prevent,
            outside_text,
            chord: Some(Chord {
                key: key.to_owned(),
                modifiers: Modifiers {
                    ctrl,
                    alt,
                    shift,
                    meta,
                },
                primary,
            }),
        });
        rest = &after[len..];
    }
    Ok(out)
}

/// Whether `chord` is this key press. `primary` stands for Command on macOS
/// and Control elsewhere. A letter matches in either case, and a symbol with
/// or without Shift, since keyboards differ in which symbols need it.
pub fn hears(chord: &Chord, key: &str, pressed: Modifiers, macos: bool) -> bool {
    let mut wanted = chord.modifiers;
    if chord.primary {
        if macos {
            wanted.meta = true;
        } else {
            wanted.ctrl = true;
        }
    }
    let mut held = pressed;
    if is_symbol(key) {
        wanted.shift = false;
        held.shift = false;
    }
    let same = chord.key == key || chord.key.len() == 1 && chord.key.eq_ignore_ascii_case(key);
    !chord.key.is_empty() && wanted == held && same
}

fn is_symbol(key: &str) -> bool {
    let mut chars = key.chars();
    let (Some(only), None) = (chars.next(), chars.next()) else {
        return false;
    };
    !only.is_alphanumeric() && !only.is_whitespace() && !only.is_control()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_decode_and_primary_follows_the_platform() {
        let map = decode("pa----P1:lkoC-S--6:Escapea*").unwrap();
        assert_eq!(map.len(), 3);
        let save = map[0].chord.as_ref().unwrap();
        let ctrl = Modifiers {
            ctrl: true,
            ..Default::default()
        };
        let meta = Modifiers {
            meta: true,
            ..Default::default()
        };
        assert!(
            hears(save, "l", ctrl, false)
                && !hears(save, "l", ctrl, true)
                && hears(save, "l", meta, true)
        );
        assert!(!hears(save, "k", ctrl, false));
        assert!(map[1].outside_text && !map[1].prevent);
        assert_eq!(map[2].chord, None);
        assert!(decode("").unwrap().is_empty());
        for bad in [
            "p",
            "pa",
            "xa-----1:a",
            "pa-----01:a",
            "pa-----9:a",
            "pa*x",
            "pa-----1é",
            "pa-----:",
            "pa-----18446744073709551616:a",
            "a*a*",
            "a*pa-----1:a",
            "pa*",
            "a",
        ] {
            assert!(decode(bad).is_err(), "{bad}");
        }
    }

    /// The strings that the engine's own tests expect of its encoder.
    #[test]
    fn the_engines_encodings_decode() {
        let keys = |text| -> Vec<_> {
            let keep = |entry: Entry| {
                let key = entry.chord.map(|chord| (chord.key, chord.modifiers.ctrl));
                (entry.prevent, entry.outside_text, key)
            };
            decode(text).unwrap().into_iter().map(keep).collect()
        };
        assert_eq!(
            keys("poC----1:kkaC----1:ka*"),
            [
                (true, true, Some(("k".into(), true))),
                (false, false, Some(("k".into(), true))),
                (false, false, None),
            ]
        );
        assert_eq!(
            keys("pa-----0:a*"),
            [
                (true, false, Some((String::new(), false))),
                (false, false, None)
            ]
        );
        assert!(!decode("ka-----0:").unwrap().iter().any(|entry| {
            hears(
                entry.chord.as_ref().unwrap(),
                "",
                Modifiers::default(),
                false,
            )
        }));
        assert_eq!(keys("o*"), [(false, true, None)]);
        let shifted = decode("ka--S-P1:b").unwrap()[0].chord.clone().unwrap();
        assert!(shifted.primary && shifted.modifiers.shift && !shifted.modifiers.ctrl);
    }

    #[test]
    fn letters_fold_case_and_symbols_ignore_shift() {
        let chord = |text| decode(text).unwrap()[0].chord.clone().unwrap();
        let shift = Modifiers {
            shift: true,
            ..Default::default()
        };
        let none = Modifiers::default();
        assert!(hears(&chord("pa--S--1:x"), "X", shift, false));
        assert!(!hears(&chord("pa-----1:x"), "X", shift, false));
        assert!(hears(&chord("pa-----1:?"), "?", shift, false));
        assert!(hears(&chord("pa--S--1:?"), "?", none, false));
        assert!(!hears(&chord("pa-----6:Escape"), "Escape", shift, false));
        assert!(!hears(&chord("pa-----6:Escape"), "escape", none, false));
        assert!(!hears(&chord("pa-----1:1"), "1", shift, false));
    }
}
