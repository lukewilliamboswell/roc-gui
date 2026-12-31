app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.Files
import pf.Grants
import pf.Sqlite
import pf.Tea
import pf.TeaUi as Ui
import pf.Worker
import pf.Workspace

## The services that no browser offers: databases, and files that open in other
## programs. A page of this application stops at the start and says so.
Model : { said : Str, files : List(Files.File) }

Msg : [Said(Str), GotFiles(List(Files.File)), Ask([Choose, Asset, OpenFile, Database, OpenDatabase])]

grants : Grants.Config
grants = Grants.use([Grants.workers, Grants.sqlite, Grants.files, Grants.open_files])

main : Tea.Program(Model, Msg)
main = Tea.program({ init, update, view }).with_id("roc-gui.examples.desktop-check").with_workers([
	database.registration(),
	open_database.registration(),
])

database : Worker.Task({}, Str, Worker.Never)
database = Worker.task({
	name: "roc-gui/desktop-check/database",
	run!: |{}| Ok(
		match birds!() {
			Ok(said) => said
			Err(problem) => "The database failed: ${Str.inspect(problem)}"
		},
	),
})

birds! : () => Try(Str, _)
birds! = || {
	db = Sqlite.open_app_db!({ name: "birds" })?
	_ = db.execute!({ sql: "CREATE TABLE IF NOT EXISTS seen (name TEXT NOT NULL)" })?
	_ = db.execute!({ sql: "DELETE FROM seen" })?
	_ = db.execute_each!({ sql: "INSERT INTO seen VALUES (?1)", rows: [[Text("wren")], [Text("owl")]].iter() })?
	{ rows, .. } = db.query!({ sql: "SELECT name FROM seen" })?
	outside = match db.execute!({ sql: "ATTACH DATABASE '/etc/hostname' AS other" }) {
		Ok(_) => "attached"
		Err(problem) => Str.inspect(problem)
	}
	_ = db.close!()
	Ok("${rows.len().to_str()} birds; another file is ${outside}")
}

open_database : Worker.Task(Files.File, Str, Worker.Never)
open_database = Worker.task({
	name: "roc-gui/desktop-check/open-database",
	run!: |file| Ok(
		match Sqlite.open_readonly_file!(file) {
			Ok(db) => match db.query!({ sql: "SELECT 1" }) {
				Ok(_) => "The file is a database"
				Err(problem) => "The file is no database: ${code(problem)}"
			}
			Err(problem) => "The file is no database: ${Str.inspect(problem)}"
		},
	),
})

code = |problem|
	match problem {
		NotPrepared({ error, .. }) => error.message
		Sql(error) => error.message
		other => Str.inspect(other)
	}

init : () -> (Model, Tea.Cmd(Msg))
init = || ({ said: "Nothing yet", files: [] }, Tea.none())

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg| {
	with_file = |go| match model.files {
		[file, ..] => (model, go(file))
		[] => ({ ..model, said: "Choose a file first" }, Tea.none())
	}
	job = |request| Tea.latest("job", request, |answer| Said(answer ?? "The job broke"))
	match msg {
		Said(said) => ({ ..model, said }, Tea.none())
		GotFiles(files) => ({ said: "Chose ${files.len().to_str()}", files }, Tea.none())
		Ask(Choose) => (
			model,
			Tea.send(
				Files.pick_files({ filters: ["txt", "db"] }),
				|answer| match answer {
					Ok(PickedFiles({ files, .. })) => GotFiles(files)
					Ok(Canceled) => Said("Chose no file")
					Err(problem) => Said("No panel: ${Str.inspect(problem)}")
				},
			),
		)
		Ask(Asset) => (
			model,
			Tea.send(
				Files.asset("words.txt"),
				|answer| match answer {
					Ok(file) => GotFiles([file])
					Err(problem) => Said("Not done: ${Str.inspect(problem)}")
				},
			),
		)
		Ask(OpenFile) => with_file(
			|file| Tea.send(
				Workspace.open_file(file),
				|answer| match answer {
					Ok(_) => Said("Opened the file")
					Err(problem) => Said("Not done: ${Str.inspect(problem)}")
				},
			),
		)
		Ask(Database) => (model, job(database.ask({})))
		Ask(OpenDatabase) => with_file(|file| job(open_database.ask(file)))
	}
}

view : Model -> Tea.View(Msg)
view = |{ said, .. }| {
	group = |label, asks| Ui.row({ label, style: { gap: 12 } }, asks.map(|(name, ask)| Ui.button(name, { on_press: Ask(ask) })))
	Ui.window(
		{ title: "Desktop check", width: 640, height: 260, style: { bg: 0xf2efe6, fg: 0x1f1c17, padding: 32, gap: 20 } },
		[
			Ui.text(said, { style: { font_size: 20 } }),
			group("Files", [("Choose files", Choose), ("Asset", Asset), ("Open the file", OpenFile)]),
			group("Databases", [("Database", Database), ("Open as database", OpenDatabase)]),
		],
	)
}
