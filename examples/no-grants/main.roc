app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.Clipboard
import pf.Effect
import pf.Files
import pf.Grants
import pf.Http
import pf.Sqlite
import pf.Tea
import pf.TeaUi as Ui
import pf.Worker
import pf.Workspace

## An application that asks for more than it was granted. The host refuses each
## request, and nothing happens on the person's machine. Jobs run, because one
## of them must be there to be refused a database.
Model : { said : Str, file : [None, Shipped(Files.File)] }

Msg : [Said(Str), Got(Files.File), Ask([Copy, Choose, ChooseFolder, Save, Watch, Open, Show, Remember, Fetch, Upload, Site, Database])]

grants : Grants.Config
grants = Grants.use([Grants.workers])

main : Tea.Program(Model, Msg)
main = Tea.program({ init, update, view }).with_workers([database.registration()])

database : Worker.Task({}, Str, Worker.Never)
database = Worker.task({
	name: "roc-gui/no-grants/database",
	run!: |{}| Ok(
		match Sqlite.open_memory!() {
			Ok(_) => "database opened"
			Err(problem) => "database ${Str.inspect(problem)}"
		},
	),
})

## A file that the application ships needs no grant.
init : () -> (Model, Tea.Cmd(Msg))
init = || (
	{ said: "Nothing yet", file: None },
	Tea.send(
		Files.asset("words.txt"),
		|answer| match answer {
			Ok(file) => Got(file)
			Err(problem) => Said("asset ${Str.inspect(problem)}")
		},
	),
)

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg| {
	with_file = |go| match model.file {
		Shipped(file) => (model, go(file))
		None => (model, Tea.none())
	}
	match msg {
		Said(said) => ({ ..model, said }, Tea.none())
		Got(file) => ({ said: "asset ${file.name()}", file: Shipped(file) }, Tea.none())
		Ask(Copy) => (model, tell("copy", Clipboard.copy_text("a")))
		Ask(Choose) => (model, tell("files", Files.pick_files({})))
		Ask(ChooseFolder) => (model, tell("folder", Files.pick_folder()))
		Ask(Save) => with_file(|file| tell("save", Files.save_file(file, { suggested_name: "a.txt" })))
		Ask(Watch) => with_file(|file| tell("watch", Files.changes(file)))
		Ask(Open) => with_file(|file| tell("open", Workspace.open_file(file)))
		Ask(Show) => with_file(|file| tell("show", Workspace.show_in_folder(file)))
		Ask(Remember) => with_file(|file| tell("remember", Files.remember("a", file)))
		Ask(Fetch) => (model, tell("fetch", Http.http({ url: "http://localhost:8123/" })))
		Ask(Upload) => with_file(|file| tell("upload", Http.upload(file, { url: "http://localhost:8123/" })))
		Ask(Site) => (model, tell("site", Workspace.open_url("https://example.com/")))
		Ask(Database) => (model, Tea.latest("job", database.ask({}), |answer| Said(answer ?? "The job broke")))
	}
}

tell : Str, Effect.Ask(a, e) -> Tea.Cmd(Msg)
tell = |what, request| Tea.send(
	request,
	|answer| match answer {
		Ok(_) => Said("${what} went through")
		Err(problem) => Said("${what} ${Str.inspect(problem)}")
	},
)

view : Model -> Tea.View(Msg)
view = |{ said, .. }| {
	group = |label, asks| Ui.row({ label, style: { gap: 12 } }, asks.map(|(name, ask)| Ui.button(name, { on_press: Ask(ask) })))
	Ui.window(
		{ title: "No grants", width: 640, height: 300, style: { bg: 0xf2efe6, fg: 0x1f1c17, padding: 32, gap: 20 } },
		[
			Ui.text(said, { style: { font_size: 20 } }),
			group("Files", [("Choose", Choose), ("Choose a folder", ChooseFolder), ("Save", Save), ("Watch", Watch), ("Remember", Remember)]),
			group("Desktop", [("Copy", Copy), ("Open", Open), ("Show", Show), ("Open a site", Site)]),
			group("Network and jobs", [("Fetch", Fetch), ("Upload", Upload), ("Database", Database)]),
		],
	)
}
