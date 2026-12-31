//! Small servers of a specification, which stand in for real ones.
//!
//! Each is a Python program beside the application. It listens on a port of
//! this machine that the system chose, and says which in its first line.

use roc_gui_view::steps::Server;
use roc_gui_workers::requests::StandIn;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, PoisonError};

/// They end with the run, however that ends.
static RUNNING: Mutex<Vec<Child>> = Mutex::new(Vec::new());

/// Start a server and wait until it listens. The error is a sentence for the
/// author of the specification.
pub fn start(server: &Server) -> Result<StandIn, String> {
    let file = &server.file;
    // Its input ends when this process does, so it can end then too.
    let mut child = Command::new("python3")
        .arg(file)
        .args(&server.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| format!("can't start python3 for the server {file:?}: {error}"))?;
    let output = child.stdout.take().expect("it is a pipe");
    RUNNING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(child);
    let mut line = String::new();
    BufReader::new(output)
        .read_line(&mut line)
        .map_err(|error| format!("can't read from the server {file:?}: {error}"))?;
    let at = line.trim_end().parse().map_err(|_| {
        format!("the first line of the server {file:?} is {line:?}, and has to be its port")
    })?;
    Ok(StandIn {
        host: server.host.clone(),
        port: server.port,
        at,
    })
}

pub fn stop_all() {
    // A crash can come while another thread has the list, which is short.
    let mut running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
    for mut child in running.drain(..) {
        // It may have ended already.
        let _ = child.kill();
        let _ = child.wait();
    }
}
