//! A capture as other programs find it.

use roc_gui_observe::{
    Absent, Family, Full, Log, Recorder, SCHEMA_VERSION, Script, Stages, TreeSync, record_file,
};
use rusqlite::Connection;
use std::path::PathBuf;

fn place(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("roc-gui-observe-{}-{name}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

fn number(connection: &Connection, sql: &str) -> i64 {
    connection.query_row(sql, [], |row| row.get(0)).unwrap()
}

fn work(recorder: &Recorder) {
    let sync = TreeSync {
        id: recorder.id(),
        tick_id: recorder.id(),
        start_ns: 1,
        end_ns: 2,
    };
    recorder.sync(sync, &[("node-update", 2)]);
    let frame = recorder.begin_frame().unwrap();
    frame.end(Stages::default(), (1, 0), [("it's", 3)]);
    recorder.write(|| Log {
        id: recorder.id(),
        at_ns: 3,
        kind: "dbg",
        bytes: 9,
    });
}

#[test]
fn a_file_can_be_read_while_it_is_recorded_and_is_whole_at_the_end() {
    let path = place("live.db");
    let recorder = record_file(
        &path,
        Full::Wait,
        vec![("display", "headless".into())],
        vec![],
    )
    .unwrap();
    assert!(record_file(&path, Full::Wait, vec![], vec![]).is_err());
    work(&recorder);
    let reader = Connection::open(&path).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while number(&reader, "SELECT count(*) FROM logs") == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "nothing was committed"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let ended = "SELECT count(*) FROM metadata WHERE key = 'final_state'";
    assert_eq!(number(&reader, ended), 0);
    let peak = "SELECT count(*) FROM samples WHERE peak_resident_bytes < resident_bytes";
    assert_eq!(number(&reader, peak), 0);
    drop(reader);
    recorder.finish("complete").unwrap();

    let reader = Connection::open(&path).unwrap();
    assert_eq!(number(&reader, ended), 1);
    let version = "SELECT CAST(value AS INTEGER) FROM metadata WHERE key = 'schema_version'";
    assert_eq!(number(&reader, version), i64::from(SCHEMA_VERSION));
    assert!(number(&reader, "SELECT count(*) FROM samples") > 0);
    // Each status says what its table holds.
    for family in Family::ALL {
        let table = family.table();
        let sql = format!(
            "SELECT count(*) = 0 FROM measurement_status WHERE family = '{table}'
             AND (status <> 'complete' OR rows_recorded <> (SELECT count(*) FROM {table}))"
        );
        assert_eq!(number(&reader, &sql), 1, "{table}");
    }
    assert_eq!(number(&reader, "SELECT count(*) FROM recorder_health"), 1);
    // Windows removes no file that is open.
    drop(reader);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn the_script_makes_the_capture_that_the_file_is() {
    let script = Script::default();
    let recorder = Recorder::start(
        Box::new(script.clone()),
        Box::new(|| 5),
        vec![("display", "it's a page".into())],
        vec![Absent {
            family: "samples",
            status: "unavailable",
            reason: "a page can't measure its process",
        }],
    );
    work(&recorder);
    recorder.finish("complete").unwrap();
    let made = Connection::open_in_memory().unwrap();
    made.execute_batch(std::str::from_utf8(&script.bytes()).unwrap())
        .unwrap();
    assert_eq!(number(&made, "SELECT count(*) FROM frame_syncs"), 1);
    assert_eq!(number(&made, "SELECT count FROM frame_elements"), 3);
    let missing = "SELECT count(*) FROM measurement_status WHERE status = 'unavailable'";
    assert_eq!(number(&made, missing), 1);
}

#[test]
fn a_reader_does_not_keep_a_recording_from_its_end() {
    let path = place("reader.db");
    let recorder = record_file(&path, Full::Wait, vec![], vec![]).unwrap();
    work(&recorder);
    let reader = Connection::open(&path).unwrap();
    reader
        .execute_batch("BEGIN; SELECT count(*) FROM logs;")
        .unwrap();
    recorder.finish("complete").unwrap();
    reader.execute_batch("COMMIT").unwrap();
    let ended = "SELECT count(*) FROM metadata WHERE key = 'final_state'";
    assert_eq!(number(&reader, ended), 1);
    drop(reader);
    std::fs::remove_file(path).unwrap();
}
