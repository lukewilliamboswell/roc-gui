use super::*;
use crate::access::tests::table;
use crate::tests::text;
use std::path::Path;

const SQLITE: u8 = 4;

fn databases() -> Arc<Databases> {
    let access = Access::decode(&table(&[(SQLITE, Vec::new())])).unwrap();
    let place = Place::for_this_run().unwrap();
    Databases::new(Arc::new(access), Some(Arc::new(place)))
}

fn own(databases: &Databases, name: &str, lasts: bool) -> Database {
    let name = name.to_owned();
    let Ok(database) = databases.connect(Asked::Own { name, lasts }) else {
        panic!("the database opens");
    };
    database
}

fn memory() -> Database {
    let Ok(database) = databases().connect(Asked::Memory) else {
        panic!("a database in memory opens");
    };
    database
}

fn given(path: &Path) -> Arc<FileData> {
    Arc::new(crate::given::open(path, Arc::default()).unwrap())
}

fn ask(database: &Database, request: Vec<u8>) -> Vec<u8> {
    database
        .with(|connection| connection.run(&request).unwrap())
        .unwrap()
}

fn integers(values: &[i64]) -> Vec<u8> {
    let mut out = (values.len() as u32).to_le_bytes().to_vec();
    for value in values {
        out.push(1);
        out.extend(value.to_le_bytes());
    }
    out
}

fn change(sql: &str, values: &[i64]) -> Vec<u8> {
    [vec![1], text(sql), integers(values)].concat()
}

fn query(sql: &str) -> Vec<u8> {
    [&[0][..], &1000u32.to_le_bytes(), &text(sql), &[0; 4]].concat()
}

/// The integers of an answer of one column, and whether there are more rows.
fn column(answer: &[u8]) -> (bool, Vec<i64>) {
    assert_eq!(answer[0], 0, "{:?}", String::from_utf8_lossy(answer));
    let mut reader = Reader::new(&answer[1..]);
    let more = reader.u8().unwrap() == 1;
    assert_eq!(reader.u32().unwrap(), 1);
    let height = reader.u32().unwrap();
    reader.string().unwrap();
    let mut cell = |_| {
        assert_eq!(reader.u8().unwrap(), 1);
        reader.i64().unwrap()
    };
    (more, (0..height).map(&mut cell).collect())
}

fn numbers(database: &Database) -> Vec<i64> {
    column(&ask(database, query("SELECT n FROM t ORDER BY n"))).1
}

fn with_table(database: &Database, rows: i64) {
    assert_eq!(ask(database, change("CREATE TABLE t(n)", &[]))[0], 0);
    let mut each = [vec![6], text("INSERT INTO t VALUES (?)")].concat();
    for n in 0..rows {
        each.extend(integers(&[n]));
    }
    let answer = ask(database, each);
    assert_eq!(answer[1..9], rows.to_le_bytes());
}

#[test]
fn a_database_lasts_and_a_temporary_one_is_apart() {
    let databases = databases();
    let one = own(&databases, "a", true);
    with_table(&one, 3);
    drop(one);
    assert_eq!(numbers(&own(&databases, "a", true)), [0, 1, 2]);
    let answer = ask(&own(&databases, "a", false), query("SELECT n FROM t"));
    assert_eq!(answer[0], 220);
    assert!(
        databases
            .place
            .as_ref()
            .unwrap()
            .path("databases/a.db")
            .is_file()
    );
}

#[test]
fn every_kind_of_value_comes_back() {
    let database = memory();
    let mut request = query("SELECT ?, ?, ?, ?, ?");
    request.truncate(request.len() - 4);
    request.extend(5u32.to_le_bytes());
    let mut cells = vec![0, 1];
    cells.extend((-7i64).to_le_bytes());
    cells.push(2);
    cells.extend(1.5f64.to_bits().to_le_bytes());
    cells.push(3);
    cells.extend(text("é"));
    cells.extend([4, 0, 0, 0, 0]);
    request.extend(&cells);
    let answer = ask(&database, request);
    assert!(answer.ends_with(&cells));
}

#[test]
fn statements_can_not_leave_the_database() {
    let databases = databases();
    let database = own(&databases, "a", true);
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.db");
    let out = out.to_str().unwrap();
    with_table(&database, 1);
    let attach = format!("ATTACH '{out}' AS o");
    let vacuum = format!("VACUUM INTO '{out}'");
    for sql in [
        &attach,
        &vacuum,
        "ATTACH '' AS o",
        "DETACH main",
        "BEGIN",
        "COMMIT",
        "SAVEPOINT s",
        "PRAGMA journal_mode=DELETE",
        "PRAGMA writable_schema=ON",
        "PRAGMA temp_store_directory='/tmp'",
        "PRAGMA foreign_keys=OFF",
    ] {
        let as_change = ask(&database, change(sql, &[]));
        let as_query = ask(&database, query(sql));
        assert!(
            as_change == [221, 4] || as_query == [221, 4],
            "{sql}: {as_change:?} {as_query:?}"
        );
        assert_ne!(as_change[0], 0, "{sql}");
        assert_ne!(as_query[0], 0, "{sql}");
    }
    for sql in [
        "SELECT load_extension('x')",
        "SELECT fts3_tokenizer('simple')",
    ] {
        assert_eq!(ask(&database, query(sql)), [221, 4], "{sql}");
    }
    assert!(!Path::new(out).exists());
    // What stays inside is fine.
    assert_eq!(ask(&database, change("VACUUM", &[]))[0], 0);
    assert_eq!(ask(&database, change("PRAGMA user_version=3", &[]))[0], 0);
    assert_eq!(column(&ask(&database, query("PRAGMA user_version"))).1, [3]);
}

#[test]
fn a_request_is_one_statement_of_its_kind() {
    let database = memory();
    with_table(&database, 0);
    let one = |request| ask(&database, request);
    assert_eq!(one(change("DELETE FROM t; DELETE FROM t", &[])), [221, 0]);
    assert_eq!(one(change("  -- nothing", &[])), [221, 0]);
    assert_eq!(one(change("DELETE FROM t\0", &[])), [221, 0]);
    assert_eq!(one(change("DELETE FROM t; -- the end", &[]))[0], 0);
    assert_eq!(one(query("DELETE FROM t RETURNING n")), [221, 1]);
    assert_eq!(one(change("SELECT 1", &[])), [221, 2]);
    let mut wrong = vec![221, 3];
    wrong.extend(1u64.to_le_bytes());
    wrong.extend(2u64.to_le_bytes());
    assert_eq!(one(change("INSERT INTO t VALUES (?)", &[1, 2])), wrong);
    assert_eq!(one(query("SELEC 1"))[0], 220);
    let mut large = vec![221, 6];
    large.extend((16u64 << 20).to_le_bytes());
    assert_eq!(one(query("SELECT zeroblob(17000000)")), large);
    let malformed: [&[u8]; 4] = [&[], &[9], &[1, 200, 0, 0, 0], &[1, 0]];
    for bytes in malformed {
        let result = database.with(|connection| connection.run(bytes));
        assert!(result.unwrap().is_err(), "{bytes:?}");
    }
}

#[test]
fn a_transaction_is_kept_or_undone() {
    let database = memory();
    with_table(&database, 1);
    assert_eq!(ask(&database, vec![2, 0]), [0, 1]);
    assert_eq!(ask(&database, vec![2, 0]), [221, 4]);
    assert_eq!(ask(&database, vec![2, 1]), [0, 0]);
    ask(&database, change("INSERT INTO t VALUES (9)", &[]));
    assert_eq!(ask(&database, vec![4]), [0]);
    assert_eq!(numbers(&database), [0]);
    ask(&database, vec![2, 0]);
    ask(&database, change("INSERT INTO t VALUES (9)", &[]));
    assert_eq!(ask(&database, vec![3]), [0]);
    assert_eq!(numbers(&database), [0, 9]);
    // One that SQLite itself undid lets nothing more run until it is ended.
    ask(
        &database,
        change("CREATE TABLE u(n UNIQUE ON CONFLICT ROLLBACK)", &[]),
    );
    ask(&database, vec![2, 0]);
    ask(&database, change("INSERT INTO u VALUES (1)", &[]));
    let answer = ask(&database, change("INSERT INTO u VALUES (1)", &[]));
    assert_eq!(answer[0], 219);
    assert_eq!(ask(&database, query("SELECT 1")), [221, 7]);
    assert_eq!(ask(&database, vec![4]), [0]);
    assert_eq!(column(&ask(&database, query("SELECT 1"))).1, [1]);
}

#[test]
fn a_second_writer_hears_that_the_database_is_busy() {
    let databases = databases();
    let (one, two) = (own(&databases, "a", true), own(&databases, "a", true));
    with_table(&one, 1);
    ask(&one, vec![2, 0]);
    assert_eq!(ask(&two, vec![2, 0])[0], 222);
    assert_eq!(numbers(&two), [0]);
    ask(&one, vec![4]);
    assert_eq!(ask(&two, vec![2, 0]), [0, 1]);
}

#[test]
fn rows_come_in_pieces_as_they_were() {
    let database = memory();
    with_table(&database, 600);
    let request = [vec![8], text("SELECT n FROM t ORDER BY n"), vec![0; 4]].concat();
    let answer = ask(&database, request);
    let id = u64::from_le_bytes(answer[1..9].try_into().unwrap());
    assert_ne!(id, 0);
    let first = [&[0][..], &answer[9..]].concat();
    assert_eq!(column(&first), (true, (0..256).collect()));
    // A write meanwhile does not show.
    assert_eq!(ask(&database, change("DELETE FROM t", &[]))[0], 0);
    let piece = |number| {
        database
            .with(|connection| connection.piece(id, number))
            .unwrap()
    };
    assert_eq!(column(&piece(1).unwrap()), (true, (256..512).collect()));
    assert_eq!(piece(1), None);
    assert_eq!(column(&piece(2).unwrap()), (false, (512..600).collect()));
    assert_eq!(piece(3), Some(vec![CLOSED]));
    let short = [vec![8], text("SELECT 1"), vec![0; 4]].concat();
    assert_eq!(ask(&database, short)[1..9], [0; 8]);
}

#[test]
fn a_stopped_statement_ends() {
    let database = Arc::new(memory());
    let other = database.clone();
    let sql = "WITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM c) SELECT max(n) FROM c";
    let thread = std::thread::spawn(move || ask(&other, query(sql)));
    std::thread::sleep(std::time::Duration::from_millis(50));
    database.stop.store(true, Ordering::Relaxed);
    let answer = thread.join().unwrap();
    assert_eq!(answer[..2], [219, 9]);
}

/// Make a database as another program would, and give its folder.
fn someone_elses(is_write_ahead: bool) -> (tempfile::TempDir, PathBuf) {
    let databases = databases();
    let database = own(&databases, "a", true);
    with_table(&database, 2);
    drop(database);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("theirs 1%.db");
    let mut bytes =
        std::fs::read(databases.place.as_ref().unwrap().path("databases/a.db")).unwrap();
    if !is_write_ahead {
        bytes[18..20].copy_from_slice(&[1, 1]);
    }
    std::fs::write(&path, bytes).unwrap();
    (dir, path)
}

#[test]
fn a_picked_database_is_only_read() {
    for is_write_ahead in [true, false] {
        let (dir, path) = someone_elses(is_write_ahead);
        let Ok(database) = databases().connect(Asked::Picked(given(&path))) else {
            panic!("the file opens");
        };
        assert_eq!(numbers(&database), [0, 1]);
        let answer = ask(&database, change("DELETE FROM t", &[]));
        assert_eq!(answer[..2], [219, 8]);
        // Nothing appears beside the person's file.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

#[test]
fn a_file_that_changes_under_a_reader_is_said() {
    let (_dir, path) = someone_elses(true);
    let Ok(database) = databases().connect(Asked::Picked(given(&path))) else {
        panic!("the file opens");
    };
    std::fs::write(beside_log(&path), "commits").unwrap();
    assert_eq!(ask(&database, query("SELECT n FROM t")), [223]);
}

fn beside_log(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push("-wal");
    name.into()
}

#[test]
fn what_is_no_database_of_the_person_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.db");
    std::fs::write(&path, "this is not a database at all, but a text").unwrap();
    let Err(answer) = databases().connect(Asked::Picked(given(&path))) else {
        panic!("a text is no database");
    };
    assert_eq!(answer.unwrap()[..2], [219, 26]);
    let made = Arc::new(crate::given::tests::given("a.db", b""));
    let Err(answer) = databases().connect(Asked::Picked(made)) else {
        panic!("the application made this file");
    };
    assert_eq!(answer.unwrap(), [INVALID_FILE]);
}

#[test]
fn a_withdrawn_database_closes() {
    let database = memory();
    database.access.withdraw(crate::access::Feature::Sqlite);
    assert!(database.with(|_| ()).is_none());
    let (_dir, path) = someone_elses(false);
    let withdrawn = Arc::new(AtomicBool::new(false));
    let file = crate::given::open(&path, withdrawn.clone()).unwrap();
    let Ok(database) = databases().connect(Asked::Picked(Arc::new(file))) else {
        panic!("the file opens");
    };
    withdrawn.store(true, Ordering::Relaxed);
    assert!(database.with(|_| ()).is_none());
}

#[cfg(unix)]
#[test]
fn a_link_in_the_place_of_a_database_is_not_followed() {
    let databases = databases();
    let (_dir, path) = someone_elses(false);
    databases
        .place
        .as_ref()
        .unwrap()
        .folder("databases")
        .unwrap();
    let link = databases.place.as_ref().unwrap().path("databases/a.db");
    std::os::unix::fs::symlink(&path, link).unwrap();
    let asked = Asked::Own {
        name: "a".into(),
        lasts: true,
    };
    let Err(answer) = databases.connect(asked) else {
        panic!("a link is not opened");
    };
    assert_eq!(answer.unwrap()[0], 219);
}

#[test]
fn names_are_not_paths() {
    for name in ["", "a/b", "..", "A", "a.db", "a\0", &"a".repeat(65)] {
        let request = [&[0; 8][..], &[1], &text(name)].concat();
        let result = decode(&mut Reader::new(&request), |_, _, _| None);
        assert!(result.is_err(), "{name:?}");
    }
}

#[test]
fn a_full_house_is_waited_for_and_then_said() {
    let answer = no_place(0, 5);
    assert_eq!(answer[0], NO_PLACE_YET);
    let since = u64::from_le_bytes(answer[1..9].try_into().unwrap());
    assert_eq!(since, 5);
    assert_eq!(no_place(since, since + PATIENCE_MS - 1)[0], NO_PLACE_YET);
    assert_eq!(no_place(since, since + PATIENCE_MS), too_many(MOST));
}
