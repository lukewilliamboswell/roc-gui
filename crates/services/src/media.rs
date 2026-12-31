//! The media queries that a program can declare.
//!
//! The grammar follows `host/src/media_query.rs` of roc-native-windows.

/// What queries are about, as it is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub dark: bool,
    /// The size of the window's content, in GPUI's pixels.
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Axis {
    Width,
    Height,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Bound {
    Less,
    Most,
    More,
    Least,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Feature {
    Dark(bool),
    Length(Axis, Bound, f32),
}

/// Features that must all hold.
#[derive(Clone, Debug, PartialEq)]
pub struct Query(Vec<Feature>);

impl Query {
    /// The error is a sentence for the author of the program.
    pub fn parse(text: &str) -> Result<Self, String> {
        features(text).map(Self).ok_or_else(|| {
            format!(
                "the host can't answer the media query {text:?}; it knows \
                 (prefers-color-scheme: dark) and light, (min-width: 640px), max-width, \
                 min-height, max-height, (width >= 640px), and several joined with \"and\""
            )
        })
    }

    pub fn holds(&self, look: &Look) -> bool {
        self.0.iter().all(|feature| match *feature {
            Feature::Dark(dark) => look.dark == dark,
            Feature::Length(axis, bound, length) => {
                let now = match axis {
                    Axis::Width => look.width,
                    Axis::Height => look.height,
                };
                match bound {
                    Bound::Less => now < length,
                    Bound::Most => now <= length,
                    Bound::More => now > length,
                    Bound::Least => now >= length,
                }
            }
        })
    }
}

fn features(text: &str) -> Option<Vec<Feature>> {
    let mut out = Vec::new();
    let mut rest = text.trim();
    loop {
        let (inner, after) = rest.strip_prefix('(')?.split_once(')')?;
        out.push(feature(&inner.trim().to_ascii_lowercase())?);
        rest = after.trim_start();
        if rest.is_empty() {
            return Some(out);
        }
        let joined = rest.get(..3)?.eq_ignore_ascii_case("and");
        rest = rest.get(3..).filter(|_| joined)?.trim_start();
    }
}

fn feature(text: &str) -> Option<Feature> {
    if let Some((name, value)) = text.split_once(':') {
        let (name, value) = (name.trim(), value.trim());
        if name == "prefers-color-scheme" {
            return match value {
                "dark" => Some(Feature::Dark(true)),
                "light" => Some(Feature::Dark(false)),
                _ => None,
            };
        }
        let (bound, name) = name.split_once('-')?;
        let bound = match bound {
            "min" => Bound::Least,
            "max" => Bound::Most,
            _ => return None,
        };
        return Some(Feature::Length(axis(name)?, bound, length(value)?));
    }
    // The longer signs are looked for first.
    let signs = [
        ("<=", Bound::Most, Bound::Least),
        (">=", Bound::Least, Bound::Most),
        ("<", Bound::Less, Bound::More),
        (">", Bound::More, Bound::Less),
    ];
    let (left, right, bound, turned) = signs.into_iter().find_map(|(sign, bound, turned)| {
        let (left, right) = text.split_once(sign)?;
        Some((left.trim(), right.trim(), bound, turned))
    })?;
    match (axis(left), axis(right)) {
        (Some(axis), None) => Some(Feature::Length(axis, bound, length(right)?)),
        (None, Some(axis)) => Some(Feature::Length(axis, turned, length(left)?)),
        _ => None,
    }
}

fn axis(name: &str) -> Option<Axis> {
    match name {
        "width" => Some(Axis::Width),
        "height" => Some(Axis::Height),
        _ => None,
    }
}

fn length(text: &str) -> Option<f32> {
    let number = text.strip_suffix("px")?;
    let is_plain = |byte: u8| byte.is_ascii_digit() || byte == b'.';
    if !number.bytes().all(is_plain) {
        return None;
    }
    number
        .parse()
        .ok()
        .filter(|length: &f32| length.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_answer_for_a_look() {
        let look = Look {
            dark: true,
            width: 640.0,
            height: 480.0,
        };
        let holds = |text: &str| Query::parse(text).unwrap().holds(&look);
        for text in [
            "(prefers-color-scheme: dark)",
            " ( Prefers-Color-Scheme : DARK ) ",
            "(min-width: 640px)",
            "(max-width:640px) and (min-height: 480px)",
            "(width >= 640px)AND (height < 480.5px)",
            "(640px <= width)",
        ] {
            assert!(holds(text), "{text}");
        }
        for text in [
            "(prefers-color-scheme: light)",
            "(min-width: 641px)",
            "(width > 640px)",
            "(500px <= height)",
            "(min-width: 1px) and (max-height: 1px)",
        ] {
            assert!(!holds(text), "{text}");
        }
    }

    #[test]
    fn what_the_host_does_not_know_is_an_error() {
        for text in [
            "",
            "dark",
            "(color)",
            "(prefers-reduced-motion: reduce)",
            "(min-width: 640)",
            "(min-width: -1px)",
            "(min-width: infpx)",
            "(min-width: 1em)",
            "(min-width: 1px) (max-width: 2px)",
            "(min-width: 1px) and",
            "(1px < width < 2px)",
            "(min-width: 1px",
            "(é",
            "(min-width: 1px) é",
        ] {
            let error = Query::parse(text).unwrap_err();
            assert!(error.contains("can't answer"), "{text}");
        }
    }
}
