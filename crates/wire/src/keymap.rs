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
/// `a*` or `o*` hears every key.
pub fn decode(text: &str) -> Result<Vec<Entry>> {
    let bad = || format!("malformed keymap {text:?}");
    let mut out = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let head = rest.as_bytes();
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
        if head.get(2) == Some(&b'*') {
            if head.len() != 3 {
                return Err(bad());
            }
            out.push(Entry {
                prevent,
                outside_text,
                chord: None,
            });
            break;
        }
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
/// and Control elsewhere.
pub fn hears(chord: &Chord, key: &str, pressed: Modifiers, macos: bool) -> bool {
    let mut wanted = chord.modifiers;
    if chord.primary {
        if macos {
            wanted.meta = true;
        } else {
            wanted.ctrl = true;
        }
    }
    !chord.key.is_empty() && wanted == pressed && chord.key == key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_decode_and_primary_follows_the_platform() {
        let map = decode("pa----P1:lkoC-S--6:Escapepa*").unwrap();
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
        ] {
            assert!(decode(bad).is_err(), "{bad}");
        }
    }
}
