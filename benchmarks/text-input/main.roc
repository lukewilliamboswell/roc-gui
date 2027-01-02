app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Color
import pf.Grants
import pf.Input
import pf.Tea
import pf.TeaUi as Ui

## A search over the settings of a program. Each keystroke looks through them
## all, and the list has only the page of matches that it asked for.
Model : { names : List(Str), search : Str, matches : List(Str), page : Input.Window }

Msg : [Search(Str), Page(Input.Window), Forget]

grants : Grants.Config
grants = Grants.none

main : Tea.Program(Model, Msg)
main = Tea.program_boot({ storage_keys: ["rows"] }, { init, update, view, subscriptions: |_| Tea.no_sub() }).with_id("roc-gui.benchmarks.text-input")

init : App.Boot -> (Model, Tea.Cmd(Msg))
init = |boot| {
	names = settings(U64.from_str(App.boot_storage(boot, "rows") ?? "") ?? 100)
	({ names, search: "", matches: names, page: first_page }, Tea.focus("search"))
}

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg| match msg {
	Search(search) => (look_for(model, search), Tea.none())
	Page(page) => ({ ..model, page }, Tea.none())
	Forget => (look_for(model, ""), Tea.focus("search"))
}

first_page : Input.Window
first_page = { start: 0, count: 30 }

look_for : Model, Str -> Model
look_for = |model, search| {
	matches = if (search.is_empty()) model.names else model.names.keep_if(|name| name.contains(search))
	# Other matches begin at the first, wherever the list was.
	{ ..model, search, matches, page: first_page }
}

view : Model -> Tea.View(Msg)
view = |{ search, matches, page, names: _ }| {
	shown = matches.sublist({ start: page.start, len: page.count })
	Ui.window(
		{ title: "Settings", width: 560, height: 520, style: { padding: 16, gap: 12 } },
		[
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.text_field(search, { label: "Search settings", placeholder: "Search", on_input: |text| Search(text), on_submit: Handled(Forget), ref: "search", style: { grow: Bool.True } }),
					Ui.button("Clear", { on_press: Forget, enabled: !search.is_empty() }),
				],
			),
			Ui.text("${matches.len().to_str()} matches", { style: { fg: Color.adaptive(0x6c6c72, 0x98989f) } }),
			Ui.list(
				{ label: "Matching settings", page: Page({ start: page.start, count: matches.len() }), on_window: Handled(|now| Page(now)), row_height: 32, style: { grow: Bool.True, gap: 0, border_width: 1, border_color: line, radius: 6 } },
				shown.map(
					|name|
						Ui.row(
							{ key: Key(name), style: { height: Px(32), align: Center, padding_left: Px(12), padding_right: Px(12), border_bottom: Px(1), border_color: line } },
							[Ui.text(name, {})],
						),
				),
			),
		],
	)
}

line : Color.Color
line = Color.adaptive(0xe4e4e8, 0x3a3a3c)

settings : U64 -> List(Str)
settings = |count| {
	var $names = List.with_capacity(count)
	var $at = 0.U64
	while $at < count {
		about = match $at % 4 {
			0 => "Appearance"
			1 => "Editor"
			2 => "Privacy"
			_ => "Notifications"
		}
		$names = $names.append("${about}: option ${($at + 1).to_str()}")
		$at = $at + 1
	}
	$names
}

expect settings(2) == ["Appearance: option 1", "Editor: option 2"]
expect look_for({ names: settings(8), search: "", matches: [], page: { start: 0, count: 9 } }, "Edit").matches.len() == 2
