app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Color
import pf.Grants
import pf.Input
import pf.Storage
import pf.Style
import pf.Tea
import pf.TeaUi as Ui
import Composer
import Todos

## Todos that a person adds, ticks off, filters and edits in place, by pointer
## or by keyboard.
grants : Grants.Config
grants = Grants.none

main : Tea.Program(Todos.Model, Todos.Msg)
main = Tea.program_boot({ storage_keys: ["sample", "todos"] }, { init, update, view, subscriptions: |_| Tea.no_sub() })

## A person starts with the todos of the last time, or with three at first. The
## `sample` storage key asks for a number of them instead.
init : App.Boot -> (Todos.Model, Tea.Cmd(Todos.Msg))
init = |boot| {
	model = match (U64.from_str(App.boot_storage(boot, "sample") ?? ""), App.boot_storage(boot, "todos")) {
		(Ok(count), _) => Todos.from_texts(List.repeat({}, count).map_with_index(|_, at| "Errand ${(at + 1).to_str()}"))
		(_, Ok(saved)) => Todos.from_saved(saved)
		_ => Todos.from_texts(["Water the plants", "Return the books", "Call the garage"])
	}
	(model, Tea.none())
}

update : Todos.Model, Todos.Msg -> (Todos.Model, Tea.Cmd(Todos.Msg))
update = |model, msg| {
	next = Todos.update(model, msg)
	cmd = match msg {
		Edit(_) => Tea.batch([Tea.focus("draft"), Tea.select_text("draft")])
		# The field is gone. The keyboard goes on at the button that opened it.
		Keep | Cancel =>
			match model.editing {
				Editing({ id, .. }) => Tea.focus(edit_name(id))
				Nothing => Tea.none()
			}
		_ => Tea.none()
	}
	keep = if (next.todos == model.todos) Tea.none() else Tea.exec(Storage.local_set({ key: "todos", value: Todos.to_saved(next.todos) }))
	(next, Tea.batch([keep, cmd]))
}

edit_name : U64 -> Str
edit_name = |id| "edit-${id.to_str()}"

view : Todos.Model -> Tea.View(Todos.Msg)
view = |model| {
	todos = Todos.visible(model)
	open = Todos.open_count(model)
	Ui.window(
		{ title: "Todos", width: 520, height: 600, style: { padding: 20, gap: 14 } },
		[
			# An island fills what holds it.
			Ui.column({ style: { height: Px(62) } }, [Tea.island({ key: "composer", props: { open, asked: model.asked }, mount: Composer.mount, on_emit: |Add(texts)| Add(texts) })]),
			Ui.tabs(
				Todos.shown_word(model.shown),
				{ label: "Shown", tabs: [{ value: "all", label: "All" }, { value: "open", label: "Open" }, { value: "done", label: "Done" }], on_change: |word| Show(word) },
			),
			if todos.is_empty() {
				Ui.column(
					{ key: Key("empty"), style: { grow: Bool.True, align: Center, justify: Center } },
					[Ui.text(if (model.todos.is_empty()) "Nothing to do" else "Nothing here", { style: { fg: faint } })],
				)
			} else {
				Ui.list(
					{ key: Key("todos"), label: "Todos", row_height: 41, style: { grow: Bool.True, gap: 0, border_width: 1, border_color: line, radius: 8 } },
					todos.map(|todo| row(todo, model.editing)),
				)
			},
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.text("${open.to_str()} of ${model.todos.len().to_str()} open", { style: { fg: faint, grow: Bool.True } }),
					Ui.button("Remove done", { on_press: RemoveDone, enabled: open < model.todos.len() }),
				],
			),
			Ui.shortcut([Input.primary("n")], Write),
			Ui.shortcut([Input.plain("1").with_alt()], Show("all")),
			Ui.shortcut([Input.plain("2").with_alt()], Show("open")),
			Ui.shortcut([Input.plain("3").with_alt()], Show("done")),
		].concat(if (model.editing == Nothing) [] else [Ui.shortcut([Input.plain("Escape")], Cancel)]),
	)
}

## What a row holds is made again only when its own todo changes.
row : Todos.Todo, [Nothing, Editing({ id : U64, draft : Str })] -> Tea.View(Todos.Msg)
row = |todo, editing| {
	inside = match editing {
		Editing({ id, draft }) if id == todo.id => editor(draft)
		_ => Tea.lazy("${if (todo.done) "done" else "open"} ${todo.text}", || entry(todo))
	}
	Ui.row({ key: Key(todo.id.to_str()), style: row_style }, [inside])
}

entry : Todos.Todo -> Tea.View(Todos.Msg)
entry = |{ id, text, done }|
	Ui.row(
		{ style: inside_style },
		[
			Ui.checkbox(text, { checked: done, on_change: |on| Mark(id, on), style: { grow: Bool.True, fg: if (done) faint else Default } }),
			Ui.button("Edit", { label: "Edit ${text}", on_press: Edit(id), ref: edit_name(id), style: small }),
			Ui.button("Remove", { label: "Remove ${text}", on_press: Remove(id), style: small }),
		],
	)

editor : Str -> Tea.View(Todos.Msg)
editor = |draft|
	Ui.row(
		{ style: inside_style },
		[
			Ui.text_field(draft, { label: "Todo", on_input: |text| Draft(text), on_submit: Handled(Keep), ref: "draft", style: { grow: Bool.True, height: Px(28), padding_top: Px(0), padding_bottom: Px(0) } }),
			Ui.button("Keep", { on_press: Keep, style: small }),
			Ui.button("Cancel", { on_press: Cancel, style: small }),
		],
	)

inside_style : Style.Style
inside_style = { grow: Bool.True, align: Center }

row_style : Style.Style
row_style = { height: Px(41), align: Center, padding_left: Px(12), padding_right: Px(12), border_bottom: Px(1), border_color: line }

small : Style.Style
small = { height: Px(26), padding_top: Px(0), padding_bottom: Px(0), font_size: 12 }

faint : Color.Color
faint = Color.adaptive(0x6c6c72, 0x98989f)

line : Color.Color
line = Color.adaptive(0xe4e4e8, 0x3a3a3c)
