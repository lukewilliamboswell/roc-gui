//! The steps a specification drives the application with. The `gui` tool
//! parses and judges specifications; what reaches the host is one step to a
//! line, its fields separated by tabs.

use gpui::{Keystroke, OperatingSystem};

/// What `secondary-` means in a keystroke.
const OS: OperatingSystem = if cfg!(target_os = "macos") {
    OperatingSystem::Mac
} else if cfg!(target_os = "windows") {
    OperatingSystem::Windows
} else {
    OperatingSystem::Linux
};

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Click the middle of the one element with this role and name.
    Click { role: String, name: String },
    /// Press and release a key, as GPUI writes keystrokes: `ctrl-s`.
    Press(Keystroke),
    /// Exactly this many elements have this role and name.
    Expect {
        role: String,
        name: String,
        count: usize,
    },
    /// The one element with this role and name can or can't be acted on.
    ExpectEnabled {
        role: String,
        name: String,
        enabled: bool,
    },
    /// Print the tree.
    Tree,
    /// Print the deterministic counters.
    Counters,
    /// Print the counters of the worker jobs.
    Work,
    /// Wait until every request of the page has its last answer.
    Answered,
    /// Let this many milliseconds pass.
    Wait(u64),
    /// Write what is drawn to a PNG file.
    Capture(String),
}

pub fn parse(text: &str) -> Result<Vec<Step>, String> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.is_empty())
        .map(|(at, line)| step(line).map_err(|error| format!("step {}: {error}", at + 1)))
        .collect()
}

fn step(line: &str) -> Result<Step, String> {
    let fields: Vec<&str> = line.split('\t').collect();
    match fields[..] {
        ["click", role, name] => Ok(Step::Click {
            role: role.into(),
            name: name.into(),
        }),
        ["press", keys] => Keystroke::parse_with_os(keys, OS)
            .map(Step::Press)
            .map_err(|_| format!("{keys:?} is not a keystroke")),
        ["expect", role, name, count] => Ok(Step::Expect {
            role: role.into(),
            name: name.into(),
            count: count
                .parse()
                .map_err(|_| format!("{count:?} is not a count"))?,
        }),
        ["expect-enabled", role, name, enabled @ ("true" | "false")] => Ok(Step::ExpectEnabled {
            role: role.into(),
            name: name.into(),
            enabled: enabled == "true",
        }),
        ["tree"] => Ok(Step::Tree),
        ["counters"] => Ok(Step::Counters),
        ["work"] => Ok(Step::Work),
        ["answered"] => Ok(Step::Answered),
        ["wait", ms] => ms
            .parse()
            .map(Step::Wait)
            .map_err(|_| format!("{ms:?} is not a number of milliseconds")),
        ["capture", path] => Ok(Step::Capture(path.into())),
        _ => Err(format!("{line:?} is not a step")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_parse_or_name_their_line() {
        let steps =
            parse("click\tbutton\tSave\n\npress\tctrl-s\nexpect\ttext\t1\t1\ntree").unwrap();
        assert_eq!(steps.len(), 4);
        assert_eq!(
            steps[0],
            Step::Click {
                role: "button".into(),
                name: "Save".into()
            }
        );
        assert!(
            parse("tree\nclick\tbutton")
                .unwrap_err()
                .starts_with("step 2:")
        );
        assert!(parse("expect\ttext\t1\tmany").is_err());
        assert_eq!(parse("wait\t20").unwrap(), [Step::Wait(20)]);
        assert!(parse("wait\t-1").is_err());
    }
}
