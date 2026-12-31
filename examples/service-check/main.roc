app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Clipboard
import pf.Clock
import pf.Cmd
import pf.Effect
import pf.Files
import pf.Grants
import pf.Http
import pf.Sqlite
import pf.Storage
import pf.System
import pf.Tcp
import pf.Tea
import pf.TeaUi as Ui
import pf.Worker
import pf.Workspace

## One button for each thing that an application can ask of the world outside,
## and what came of the last one. A person can try each service on their
## machine, and the specifications try them all.
Model : {
	said : Str,
	named : Str,
	dark : Bool,
	files : List(Files.File),
	folder : [NoFolder, Folder(Files.Folder)],
	ticks : [Still, Ticking(U64)],
	watches : Bool,
	unsaved : Bool,
}

Msg : [
	Said(Str),
	Fetched(Try(Http.Response, Http.HttpFailure)),
	GotFiles(List(Files.File), Str),
	GotFolder(Files.Folder, Str),
	Ticked,
	Dark(Bool),
	Fact(Fact),
	Web(Web),
	Desk(Desk),
	Disk(Disk),
	Job(Job),
	Saved(Str),
]

Fact : [Keep, Recall, Forget, Draft, Refresh, Wait, Tick]

Web : [Fetch, Stop, FetchMore, FetchElsewhere, FetchBadly, Post, Upload]

Desk : [Copy, OpenSite, WriteMail, OpenBadly, OpenFile, ShowFile, Unsaved, Quit, QuitNow]

Disk : [Choose, ChooseFolder, Save, Read, Digest, Watch, Store, Stored, Remove, Remember, Remembered, ForgetFile, Asset]

Job : [Count, Service, System, List, Inside, Escape, Database, OpenDatabase, StoreInJob, ReadAsset, SaveTwice, SaveLong]

## The port of the discard service, which few machines run.
service_port : U16
service_port = 9

site : Str
site = "http://localhost:8123"

uname : Str
uname = "/bin/uname"

grants : Grants.Config
grants = Grants.use([
	Grants.workers,
	Grants.sqlite,
	Grants.files,
	Grants.clipboard,
	Grants.open_files,
	Grants.open_urls({ schemes: ["https"] }),
	Grants.http({ origins: [site] }),
	Grants.tcp({ endpoints: [Exact("localhost", service_port)] }),
	Grants.cmd({ programs: [uname] }),
])

dark : Str
dark = "(prefers-color-scheme: dark)"

main : Tea.Program(Model, Msg)
main = Tea.program_boot(
	{ storage_keys: ["note"], session_keys: ["draft"], env_vars: ["SERVICE_CHECK_NAME"], media: [dark], max_inflight: 128 },
	{ init, update, view, subscriptions },
).with_id("roc-gui.examples.service-check").with_workers([
	check.registration(),
	ask.registration(),
	read.registration(),
	list.registration(),
	inside.registration(),
	escape.registration(),
	database.registration(),
	open_database.registration(),
	store.registration(),
	read_asset.registration(),
	save.registration(),
	count.registration(),
])

# -------------------------------------------------------------------- jobs

check : Worker.Task({}, Str, Worker.Never)
check = Worker.task({
	name: "roc-gui/service-check/check",
	run!: |{}| Ok(
		match Tcp.connect!({ host: "localhost", port: service_port }) {
			Ok(connection) => {
				_ = connection.close!()
				"The service answers"
			}
			Err(Refused) => "Nothing listens on the port"
			Err(problem) => "The check failed: ${Str.inspect(problem)}"
		},
	),
})

ask : Worker.Task({}, Str, Worker.Never)
ask = Worker.task({
	name: "roc-gui/service-check/ask",
	run!: |{}| Ok(
		match Cmd.new(uname).args(["-s"]).output!() {
			Ok({ exit: Exited(0), stdout, .. }) => Str.from_utf8_lossy(stdout).trim()
			Ok(_) => "The program failed"
			Err(problem) => "The program did not run: ${Str.inspect(problem)}"
		},
	),
})

read : Worker.Task({ before : Str, file : Files.File }, Str, Worker.Never)
read = Worker.task({
	name: "roc-gui/service-check/read",
	run!: |{ before, file }| Ok(
		match file.contents_utf8!({}) {
			Ok(text) => "${before}${file.name()}: ${text.trim()}"
			Err(problem) => "${before}${file.name()} can't be read: ${Str.inspect(problem)}"
		},
	),
})

list : Worker.Task(Files.Folder, Str, Worker.Never)
list = Worker.task({
	name: "roc-gui/service-check/list",
	run!: |folder| {
		var $names = []
		for! piece in folder.entries({}) {
			match piece {
				Ok({ list: entries, .. }) => {
					$names = $names.concat(entries.map(|entry| entry.name))
				}
				Err(problem) => return Ok("The folder can't be listed: ${Str.inspect(problem)}")
			}
		}
		Ok("${folder.name()} has ${$names.len().to_str()}: ${Str.join_with($names.sort_with(in_order), ", ")}")
	},
})

## Folders and files go back to the page together.
inside : Worker.Task(Files.Folder, { folder : Files.Folder, file : Files.File }, Str)
inside = Worker.task({
	name: "roc-gui/service-check/inside",
	run!: |folder| {
		words = |problem| Str.inspect(problem)
		inner = folder.open_folder!("inside") ? words
		file = inner.open_file!("deep.txt") ? words
		Ok({ folder: inner, file })
	},
})

## Each path leads out of the folder, so the host opens none.
escape : Worker.Task(Files.Folder, Str, Worker.Never)
escape = Worker.task({
	name: "roc-gui/service-check/escape",
	run!: |folder| {
		var $said = []
		for path in ["../secret.txt", "/etc/hostname", "notes/../../secret.txt"] {
			answer = match folder.open_file!(path) {
				Ok(_) => "opened"
				Err(problem) => Str.inspect(problem)
			}
			$said = $said.append(answer)
		}
		Ok(Str.join_with($said, ", "))
	},
})

database : Worker.Task({}, Str, Worker.Never)
database = Worker.task({
	name: "roc-gui/service-check/database",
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
	name: "roc-gui/service-check/open-database",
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

store : Worker.Task({}, Str, Worker.Never)
store = Worker.task({
	name: "roc-gui/service-check/store",
	run!: |{}| Ok(
		match round_trip!() {
			Ok(said) => said
			Err(problem) => "The job could not store: ${Str.inspect(problem)}"
		},
	),
})

round_trip! : () => Try(Str, _)
round_trip! = || {
	builder = Files.build!({ name: "job.txt", start_from: From(Files.asset!("data/words.txt")?) })
	builder.append!("three".to_utf8())?
	Files.store!("job", builder.finish!())?
	text = Files.stored!("job")?.contents_utf8!({})?
	Files.remove!("job")?
	after = match Files.stored!("job") {
		Ok(_) => "still there"
		Err(problem) => Str.inspect(problem)
	}
	Ok("${text.split_on("\n").len().to_str()} lines, then ${after}")
}

## A job opens the shipped file by itself.
read_asset : Worker.Task({}, Str, Worker.Never)
read_asset = Worker.task({
	name: "roc-gui/service-check/read-asset",
	run!: |{}| Ok(
		match Files.asset!("data/words.txt") {
			Ok(file) => "The job read ${file.name()}, ${file.mime()}: ${Str.inspect(file.contents_utf8!({}))}"
			Err(problem) => "The job has no asset: ${Str.inspect(problem)}"
		},
	),
})

## A job that a quit waits for.
save : Worker.Task(U64, {}, [WrongContext])
save = Worker.task({ name: "roc-gui/service-check/save", run!: |ms| System.sleep!(ms), on_quit: Finish })

## One update each tenth of a second. Between two of them the job waits.
count : Worker.StreamTask(U64, U64, [WrongContext])
count = Worker.stream({
	name: "roc-gui/service-check/count",
	run!: |until| Ok(
		Stream.custom(
			0.U64,
			Ok(until),
			|n| if (n >= until) Err(NoMore) else Ok((System.sleep!(100).map_ok(|_| n + 1), n + 1)),
		),
	),
})

in_order : Str, Str -> [Before, Same, After]
in_order = |a, b| bytes_in_order(a.to_utf8(), b.to_utf8())

bytes_in_order = |a, b|
	match (a, b) {
		([], []) => Same
		([], _) => Before
		(_, []) => After
		([x, .. as xs], [y, .. as ys]) => if (x < y) Before else if (x > y) After else bytes_in_order(xs, ys)
	}

# -------------------------------------------------------------------- page

init : App.Boot -> (Model, Tea.Cmd(Msg))
init = |boot| (
	{
		said: match App.boot_storage(boot, "note") {
			Ok(note) => "The last launch left ${note}"
			Err(Missing) => "Nothing yet"
		},
		named: App.boot_env(boot, "SERVICE_CHECK_NAME") ?? "nobody",
		dark: App.boot_media(boot, dark) ?? Bool.False,
		files: [],
		folder: NoFolder,
		ticks: Still,
		watches: Bool.False,
		unsaved: Bool.False,
	},
	Tea.none(),
)

subscriptions : Model -> Tea.Sub(Msg)
subscriptions = |model| {
	ticking = match model.ticks {
		Still => Tea.no_sub()
		Ticking(_) => Tea.sub("ticks", Clock.interval(500), |_| Ticked)
	}
	watching = match model.files {
		[file, ..] if model.watches => Tea.sub(
			"watch",
			Files.changes(file),
			|change| match change {
				Ok(Changed(now)) => GotFiles([now], "${now.name()} has ${now.size().to_str()} bytes now")
				Ok(Gone) => Said("The file has gone")
				Err(problem) => Said("The file can't be watched: ${Str.inspect(problem)}")
			},
		)
		_ => Tea.no_sub()
	}
	Tea.subs([
		ticking,
		watching,
		Tea.sub("dark", App.media_changes(dark), |now| Dark(now ?? Bool.False)),
		Tea.guard_leave(model.unsaved),
	])
}

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg|
	match msg {
		Said(said) => ({ ..model, said }, Tea.none())
		# The page still asks for the next one while the app quits.
		Saved(said) => ({ ..model, said }, Tea.send(save.ask(100), |_| Said("Saved it all")))
		Fetched(Ok({ status, body, .. })) => (model, job(read.ask({ before: "${status.to_str()} ", file: body })))
		Fetched(Err(problem)) => ({ ..model, said: "No answer: ${Str.inspect(problem)}" }, Tea.none())
		GotFiles(files, said) => ({ ..model, files, said }, Tea.none())
		GotFolder(folder, said) => ({ ..model, folder: Folder(folder), said }, Tea.none())
		Ticked => match model.ticks {
			Ticking(n) => ({ ..model, ticks: Ticking(n + 1), said: "${(n + 1).to_str()} ticks" }, Tea.none())
			Still => (model, Tea.none())
		}
		Dark(now) => ({ ..model, dark: now }, Tea.none())
		Fact(act) => fact(model, act)
		Web(act) => ({ ..model, said: "Asking the server" }, web(model, act))
		Desk(Unsaved) => ({ ..model, unsaved: !model.unsaved }, Tea.none())
		Desk(act) => (model, desk(model, act))
		Disk(Watch) => ({ ..model, watches: !model.watches, said: if (model.watches) "Not watching" else "Watching" }, Tea.none())
		Disk(act) => (model, disk(model, act))
		Job(act) => ({ ..model, said: "Working" }, work(model, act))
	}

## Say what a request answered: `done`, or why not.
tell : Effect.Ask(a, e), (a -> Str) -> Tea.Cmd(Msg)
tell = |request, done| Tea.send(
	request,
	|answer| match answer {
		Ok(value) => Said(done(value))
		Err(problem) => Said("Not done: ${Str.inspect(problem)}")
	},
)

job : Effect.Ask(Str, e) -> Tea.Cmd(Msg)
job = |request| Tea.latest("job", request, |answer| Said(answer ?? "The job broke"))

fact : Model, Fact -> (Model, Tea.Cmd(Msg))
fact = |model, act|
	match act {
		Keep => ({ ..model, said: "Kept" }, Tea.exec(Storage.local_set({ key: "note", value: "a note" })))
		Recall => (model, tell(Storage.local_get("note"), |note| "The note is ${note}"))
		Forget => ({ ..model, said: "Forgotten" }, Tea.exec(Storage.local_remove("note")))
		Draft => (
			model,
			Tea.batch([
				Tea.exec(Storage.session_set({ key: "draft", value: "a draft" })),
				tell(Storage.session_get("draft"), |draft| "The draft is ${draft}"),
			]),
		)
		Refresh => (model, tell(App.environment({}), |now| "It is ${now.now_ms.to_str()}, in ${Str.join_with(now.languages, ", ")}"))
		Wait => ({ ..model, said: "Waiting" }, tell(Clock.timer(1_000), |at| "It rang at ${at.to_str()}"))
		Tick => match model.ticks {
			Still => ({ ..model, ticks: Ticking(0), said: "0 ticks" }, Tea.none())
			Ticking(_) => ({ ..model, ticks: Still }, Tea.none())
		}
	}

web : Model, Web -> Tea.Cmd(Msg)
web = |model, act| {
	fetch = |url| Tea.latest("fetch", Http.http({ url, max_bytes: 64, timeout: Ms(5_000) }), |answer| Fetched(answer))
	match act {
		Fetch => fetch("${site}/note")
		FetchMore => fetch("${site}/more")
		FetchElsewhere => fetch("http://elsewhere.test/note")
		FetchBadly => Tea.latest("fetch", Http.http({ url: "${site}/note", headers: [("X-Note", "a\r\nX-Other: b")] }), |answer| Fetched(answer))
		Post => Tea.latest(
			"fetch",
			Http.http({ method: "POST", url: "${site}/note", headers: [("Content-Type", "application/json"), ("X-Note", "mine")], body: "{}" }),
			|answer| Fetched(answer),
		)
		Stop => Tea.batch([Tea.cancel("fetch"), Tea.send(Clock.timer(1), |_| Said("Stopped"))])
		Upload => with_file(model, |file| Tea.latest("fetch", Http.upload(file, { url: "${site}/files" }), |answer| Fetched(answer)))
	}
}

with_file : Model, (Files.File -> Tea.Cmd(Msg)) -> Tea.Cmd(Msg)
with_file = |{ files, .. }, act|
	match files {
		[file, ..] => act(file)
		[] => Tea.send(Clock.timer(0), |_| Said("Choose a file first"))
	}

desk : Model, Desk -> Tea.Cmd(Msg)
desk = |model, act|
	match act {
		Copy => tell(Clipboard.copy_text("a copied note"), |_| "Copied")
		OpenSite => tell(Workspace.open_url("https://example.com/"), |_| "Opened the site")
		WriteMail => tell(Workspace.open_url("mailto:ada@example.com"), |_| "Opened the mail")
		OpenBadly => tell(Workspace.open_url("https://"), |_| "Opened nothing")
		OpenFile => with_file(model, |file| tell(Workspace.open_file(file), |_| "Opened the file"))
		ShowFile => with_file(model, |file| tell(Workspace.show_in_folder(file), |_| "Showed the file"))
		Quit => Tea.exec(App.quit())
		QuitNow => Tea.exec(App.continue_quit())
		Unsaved => Tea.none()
	}

disk : Model, Disk -> Tea.Cmd(Msg)
disk = |model, act| {
	got = |answer, said| match answer {
		Ok(file) => GotFiles([file], "${said} ${file.name()}")
		Err(problem) => Said("Not done: ${Str.inspect(problem)}")
	}
	match act {
		Choose => Tea.send(
			Files.pick_files({ selection: MultipleFiles, filters: ["txt", "db"] }),
			|answer| match answer {
				Ok(PickedFiles({ files, refused, .. })) => GotFiles(files, "Chose ${files.len().to_str()} and refused ${refused.to_str()}")
				Ok(Canceled) => Said("Chose no file")
				Err(problem) => Said("No panel: ${Str.inspect(problem)}")
			},
		)
		ChooseFolder => Tea.send(
			Files.pick_folder(),
			|answer| match answer {
				Ok(PickedFolder(folder)) => GotFolder(folder, "Chose ${folder.name()}")
				Ok(Canceled) => Said("Chose no folder")
				Err(problem) => Said("No panel: ${Str.inspect(problem)}")
			},
		)
		Save => with_file(
			model,
			|file| tell(
				Files.save_file(file, { suggested_name: "copy.txt" }),
				|answer| match answer {
					Saved(saved) => "Saved ${saved.name()}"
					Canceled => "Saved nothing"
				},
			),
		)
		Read => with_file(model, |file| job(read.ask({ before: "", file })))
		Digest => with_file(
			model,
			|file| tell(
				Files.sha256([file]),
				|answers| match answers {
					[{ digest: Ok(bytes), .. }] => "The digest starts with ${bytes.take_first(2).map(|byte| byte.to_str()) |> Str.join_with(" ")}"
					_ => "There is no digest"
				},
			),
		)
		Store => with_file(model, |file| tell(Files.store("kept.txt", file), |_| "Stored"))
		Stored => Tea.send(Files.stored("kept.txt"), |answer| got(answer, "Have the stored"))
		Remove => tell(Files.remove("kept.txt"), |_| "Removed")
		Remember => with_file(model, |file| tell(Files.remember("last", file), |_| "Remembered"))
		Remembered => Tea.send(Files.remembered("last"), |answer| got(answer, "Have the remembered"))
		ForgetFile => tell(Files.forget("last"), |_| "Forgot")
		Asset => Tea.send(Files.asset("data/words.txt"), |answer| got(answer, "Have the shipped"))
		Watch => Tea.none()
	}
}

work : Model, Job -> Tea.Cmd(Msg)
work = |model, act| {
	with_folder = |go| match model.folder {
		Folder(folder) => go(folder)
		NoFolder => Tea.send(Clock.timer(0), |_| Said("Choose a folder first"))
	}
	match act {
		Count => Tea.latest(
			"job",
			count.ask(5),
			|frame| match frame {
				Ok(Updates(counted)) => Said("Counted to ${(counted.last() ?? 0).to_str()}")
				Ok(Ended) => Said("Counted to the end")
				Err(problem) => Said("The count broke: ${Str.inspect(problem)}")
			},
		)
		Service => job(check.ask({}))
		System => job(ask.ask({}))
		List => with_folder(|folder| job(list.ask(folder)))
		Inside => with_folder(
			|folder| Tea.latest(
				"job",
				inside.ask(folder),
				|answer| match answer {
					Ok({ folder: inner, file }) => GotFolder(inner, "Have ${inner.name()} and ${file.name()}")
					Err(problem) => Said("Nothing inside: ${Str.inspect(problem)}")
				},
			),
		)
		Escape => with_folder(|folder| job(escape.ask(folder)))
		Database => job(database.ask({}))
		OpenDatabase => with_file(model, |file| job(open_database.ask(file)))
		StoreInJob => job(store.ask({}))
		ReadAsset => job(read_asset.ask({}))
		SaveTwice => Tea.send(save.ask(500), |_| Saved("Saved the first"))
		SaveLong => Tea.send(save.ask(600_000), |_| Job(SaveLong))
	}
}

view : Model -> Tea.View(Msg)
view = |model|
	Ui.window(
		{ title: "Service check", width: 940, height: 600, style: { bg: if (model.dark) 0x1f1c17 else 0xf2efe6, fg: if (model.dark) 0xf2efe6 else 0x1f1c17, padding: 24, gap: 14 } },
		[
			Ui.text(model.said, { style: { font_size: 20 } }),
			Ui.text("Started for ${model.named}, ${if (model.dark) "dark" else "light"}${if (model.unsaved) ", not saved" else ""}", {}),
			group("Facts", [("Keep a note", Fact(Keep)), ("Read the note", Fact(Recall)), ("Forget the note", Fact(Forget)), ("Draft", Fact(Draft)), ("Refresh", Fact(Refresh))]),
			group("Time", [("Wait a second", Fact(Wait)), ("Tick", Fact(Tick))]),
			group("Web", [("Fetch", Web(Fetch)), ("Fetch more", Web(FetchMore)), ("Fetch elsewhere", Web(FetchElsewhere)), ("Fetch badly", Web(FetchBadly)), ("Post", Web(Post)), ("Upload", Web(Upload)), ("Stop", Web(Stop))]),
			group("Desktop", [("Copy", Desk(Copy)), ("Open the site", Desk(OpenSite)), ("Write a mail", Desk(WriteMail)), ("Open badly", Desk(OpenBadly)), ("Open the file", Desk(OpenFile)), ("Show the file", Desk(ShowFile))]),
			group("Leaving", [("Unsaved", Desk(Unsaved)), ("Quit", Desk(Quit)), ("Quit now", Desk(QuitNow))]),
			group("Files", [("Choose files", Disk(Choose)), ("Choose a folder", Disk(ChooseFolder)), ("Save a copy", Disk(Save)), ("Read", Disk(Read)), ("Digest", Disk(Digest)), ("Watch", Disk(Watch))]),
			group("Kept files", [("Store", Disk(Store)), ("Stored", Disk(Stored)), ("Remove", Disk(Remove)), ("Remember", Disk(Remember)), ("Remembered", Disk(Remembered)), ("Forget the file", Disk(ForgetFile)), ("Asset", Disk(Asset))]),
			group("Jobs", [("Count", Job(Count)), ("Check the service", Job(Service)), ("Ask the system", Job(System)), ("Database", Job(Database)), ("Store in a job", Job(StoreInJob)), ("Asset in a job", Job(ReadAsset)), ("Save twice", Job(SaveTwice)), ("Save for long", Job(SaveLong))]),
			group("Jobs with files", [("List", Job(List)), ("Step inside", Job(Inside)), ("Escape", Job(Escape)), ("Open as database", Job(OpenDatabase))]),
		],
	)

group : Str, List((Str, Msg)) -> Tea.View(Msg)
group = |label, buttons|
	Ui.row({ label, style: { gap: 10, wrap: Bool.True } }, buttons.map(|(name, msg)| Ui.button(name, { on_press: msg })))
