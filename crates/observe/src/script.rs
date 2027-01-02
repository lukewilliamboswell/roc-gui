//! A capture as the SQL that makes it, for a host with no file system. Give
//! the bytes to `sqlite3 capture.db` and it is the same capture.

use crate::{Family, Row, Sink, Value, schema};
use std::fmt::Write;
use std::sync::{Arc, Mutex, PoisonError};

/// Collects the script. Every clone shares it, so one goes to the recorder
/// and another reads the bytes, also while recording.
#[derive(Clone)]
pub struct Script(Arc<Mutex<String>>);

impl Default for Script {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(format!("BEGIN;\n{}", schema()))))
    }
}

impl Script {
    /// The capture so far.
    pub fn bytes(&self) -> Vec<u8> {
        let script = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        format!("{script}COMMIT;\n").into_bytes()
    }
}

/// `INSERT INTO turns VALUES ` for a family.
pub(crate) fn insert(family: Family) -> String {
    format!("INSERT INTO {} VALUES ", family.table())
}

impl Sink for Script {
    fn record(&mut self, row: Row) -> bool {
        let mut script = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        script.push_str(&insert(row.family));
        for (at, value) in row.values.iter().enumerate() {
            script.push(if at == 0 { '(' } else { ',' });
            let written = match value {
                Value::Null => write!(script, "NULL"),
                Value::Int(number) => write!(script, "{number}"),
                Value::Text(text) => write!(script, "'{}'", text.replace('\'', "''")),
            };
            written.expect("a string grows");
        }
        script.push_str(");\n");
        true
    }

    fn finish(&mut self, last: Vec<Row>) -> Result<(), String> {
        for row in last {
            self.record(row);
        }
        Ok(())
    }
}
