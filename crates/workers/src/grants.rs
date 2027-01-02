//! What the program may reach, sealed before it starts.

use roc_gui_wire::reader::Reader;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The grants that jobs need. Anything else in the table belongs to other
/// services.
#[derive(Clone, Debug, Default)]
pub struct Grants {
    pub workers: bool,
    pub tcp: Vec<Endpoint>,
    /// Programs that may be started, by their absolute paths.
    pub programs: Vec<String>,
    /// What the person took back since.
    pub withdrawn: Arc<Withdrawn>,
}

/// Grants that the person took back while the application runs.
#[derive(Debug, Default)]
pub struct Withdrawn {
    pub tcp: AtomicBool,
    pub programs: AtomicBool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Endpoint {
    Exact { host: String, port: u16 },
    AnyHost { port: u16 },
    Any,
}

const WORKERS: u8 = 2;
const TCP: u8 = 5;
const PROGRAMS: u8 = 6;

impl Grants {
    pub fn decode(table: &[u8]) -> Result<Self, String> {
        let mut out = Self::default();
        let mut reader = Reader::new(table);
        for _ in 0..reader.u32()? {
            let feature = reader.u8()?;
            let length = reader.u32()? as usize;
            let mut body = Reader::new(reader.raw(length)?);
            match feature {
                WORKERS => out.workers = true,
                TCP => {
                    for _ in 0..body.u32()? {
                        let form = body.u8()?;
                        let host = body.str()?;
                        let port = body.u16()?;
                        out.tcp.push(match form {
                            0 => Endpoint::Exact { host, port },
                            1 => Endpoint::AnyHost { port },
                            2 => Endpoint::Any,
                            form => return Err(format!("unknown form {form} of a TCP grant")),
                        });
                    }
                }
                PROGRAMS => {
                    for _ in 0..body.u32()? {
                        out.programs.push(body.str()?);
                    }
                }
                _ => {}
            }
        }
        Ok(out)
    }

    pub fn allows(&self, host: &str, port: u16) -> bool {
        !self.withdrawn.tcp.load(Ordering::Relaxed)
            && self.tcp.iter().any(|endpoint| match endpoint {
                Endpoint::Exact {
                    host: granted,
                    port: own,
                } => granted.eq_ignore_ascii_case(host) && *own == port,
                Endpoint::AnyHost { port: own } => *own == port,
                Endpoint::Any => true,
            })
    }

    /// Whether the program at this path may be started. Paths are compared as
    /// they are written.
    pub fn runs(&self, program: &str) -> bool {
        !self.withdrawn.programs.load(Ordering::Relaxed)
            && self.programs.iter().any(|granted| granted == program)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_with_other_grants_decodes() {
        let mut table = vec![3, 0, 0, 0];
        table.extend([2, 0, 0, 0, 0]);
        table.extend([4, 2, 0, 0, 0, 9, 9]);
        table.extend([5, 17, 0, 0, 0, 1, 0, 0, 0]);
        table.extend([0, 6, 0, 0, 0]);
        table.extend(b"a.test");
        table.extend([80, 0]);
        let grants = Grants::decode(&table).unwrap();
        assert!(grants.workers);
        assert!(grants.allows("A.test", 80));
        assert!(!grants.allows("a.test", 81));
        assert!(!grants.allows("b.test", 80));
        grants.withdrawn.tcp.store(true, Ordering::Relaxed);
        assert!(!grants.allows("a.test", 80));
        for length in 0..table.len() {
            assert!(Grants::decode(&table[..length]).is_err());
        }
    }
}
