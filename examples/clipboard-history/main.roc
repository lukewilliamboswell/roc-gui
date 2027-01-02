app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Clipboard
import pf.Effect
import pf.Grants
import pf.Input
import pf.Signals exposing [Signal]
import pf.SignalsUi as Ui
import pf.Storage
import Entries
import Look

## Keeps the texts that a person pastes into it, and copies each one back.
## An application can put a text on the clipboard and never sees what another
## program puts there, so nothing is kept that was not given.
grants : Grants.Config
grants = Grants.use([Grants.clipboard])

main : App.Program(_)
main = Signals.program_store({ storage_keys: ["history"] }, start, |_boot| view).with_id("roc-gui.examples.clipboard-history")

Window := [Window]

store = Signals.store(
	Window.Window,
	{
		kept: Signals.cell([]),

		## What the last removal took away, to put it back.
		before: Signals.cell(Nothing),
		draft: Signals.cell(""),
		query: Signals.cell(""),

		## The entry that was copied last.
		copied: Signals.cell(0),

		## The entry that the arrows are at.
		at: Signals.cell(0),
		reveal: Signals.cell(Nowhere),
		notice: Signals.cell(Quiet),
		window: Signals.cell({ start: 0, count: 40 }),
		copies: Signals.outbox_cell({}),
		commands: Signals.outbox_cell({}),
	}.Signals.Cells,
)

Notice : [Quiet, Good(Str), Bad(Str)]

cells : {
	kept : Signals.Cell(_, Entries.Kept),
	before : Signals.Cell(_, [Nothing, Was(Entries.Kept)]),
	draft : Signals.Cell(_, Str),
	query : Signals.Cell(_, Str),
	copied : Signals.Cell(_, U64),
	at : Signals.Cell(_, U64),
	reveal : Signals.Cell(_, [Nowhere, Row(U64)]),
	notice : Signals.Cell(_, Notice),
	window : Signals.Cell(_, Input.Window),
	copies : Signals.OutboxCell(_, Entries.Entry),
	commands : Signals.OutboxCell(_, Effect.Command),
}
cells = store.cells()

start = |boot| {
	(kept, notice) = match Entries.decode(App.boot_storage(boot, "history") ?? "") {
		Ok(entries) => (entries, Quiet)
		Err(Malformed) => ([], Bad("What was kept can't be read. It stays as it is until you keep something new."))
	}
	store
		.with_initial(cells.kept, kept)
		.with_initial(cells.notice, notice)
		.sending([
			cells.commands.sent_by(Signals.on_post(|command| [Signals.command(command)], Signals.ignore({}))),
			cells.copies.sent_by(
				Signals.on_post(
					|entry| [Clipboard.copy_text(entry.text)],
					Signals.react(
						|entry, answer| match answer {
							Ok(_) => [cells.copied.set(entry.id), cells.notice.set(Good("Copied. Paste it in any program."))]
							Err(TooLarge) => [cells.notice.set(Bad("This text is too large to be copied."))]
							Err(Replaced) => []
							Err(NotGranted) => [cells.notice.set(Bad("This application may not copy."))]
							Err(Unavailable) | Err(Refused) => [cells.notice.set(Bad("The text could not be copied. Try it again."))]
						},
					),
				),
			),
		])
}

say = |text| Signals.const(text)

## Write the entries, here and on the disk.
kept_now = |entries| [cells.kept.set(entries), cells.commands.post(Storage.local_set({ key: "history", value: Entries.encode(entries) }))]

keep = || Signals.handle_by(
	{ kept: cells.kept.signal(), draft: cells.draft.signal() }.Signal,
	|{ kept, draft }, _| match Entries.add(kept, draft) {
		Ok(next) => kept_now(next).concat([cells.draft.set(""), cells.query.set(""), cells.before.set(Nothing), cells.notice.set(Quiet), cells.commands.post(Focus("new"))])
		Err(Empty) => [cells.commands.post(Focus("new"))]
		Err(NoRoom) => [cells.notice.set(Bad("There is no room for this text. Remove or unpin some first."))]
	},
)

## Take entries away, and offer to put them back.
drop_all = |kept, next, words| kept_now(next).concat([cells.before.set(Was(kept)), cells.notice.set(Good(words))])

clear = || Signals.handle_by(
	cells.kept.signal(),
	|kept, _| {
		next = kept.keep_if(|entry| entry.is_pinned)
		drop_all(kept, next, "Removed ${(kept.len() - next.len()).to_str()}.")
	},
)

undo = || Signals.handle_by(
	cells.before.signal(),
	|before, _| match before {
		Was(kept) => kept_now(kept).concat([cells.before.set(Nothing), cells.notice.set(Quiet)])
		Nothing => []
	},
)

shown = || { kept: cells.kept.signal(), query: cells.query.signal() }.Signal.map(|{ kept, query }| Entries.shown(kept, query))

## Move through the list with the arrows.
step = |by| Signals.handle_by(
	{ all: shown(), at: cells.at.signal() }.Signal,
	|{ all, at }, _| {
		wanted = match (all.find_first_index(|entry| entry.id == at), by) {
			(Ok(index), Down) => index + 1
			(Ok(0), Up) => 0
			(Ok(index), Up) => index - 1
			(Err(_), _) => 0
		}
		next = wanted.min(if (all.is_empty()) 0 else all.len() - 1)
		match all.get(next) {
			Ok(entry) => [cells.at.set(entry.id), cells.reveal.set(Row(next)), cells.commands.post(Focus(row_ref(entry.id)))]
			Err(_) => []
		}
	},
)

row_ref : U64 -> Str
row_ref = |id| "entry ${id.to_str()}"

only = |is_shown, kid| Signals.each(is_shown.map(|yes| Signals.Rows.by_position(if (yes) [{}] else [])), |_| kid)

view : Signals.Elem(Signals.StoreRoot(_))
view =
	Ui.window(
		{ title: say("Clipboard History"), width: 560, height: 700, style: { gap: 0 } },
		[
			new_entry(),
			search(),
			only(shown().map(|all| all.is_empty()), nothing()),
			Ui.list(
				{
					label: say("Kept texts"),
					page: { all: shown(), window: cells.window.signal() }.Signal.map(|{ all, window }| Page({ start: window.start.min(all.len()), count: all.len() })),
					on_window: Handled(Signals.handle(|window| [cells.window.set(window)])),
					row_height: 44,
					reveal: cells.reveal.signal(),
					style: { grow: Bool.True, gap: 2, padding: 8, padding_right: Px(14) },
				},
				[Signals.each({ all: shown(), window: cells.window.signal() }.Signal.map(|{ all, window }| Signals.Rows.distinct(all.sublist({ start: window.start, len: window.count }), |entry| entry.id.to_str())), |row| entry_row(row.item()))],
			),
			status(),
			Ui.shortcut([Input.primary("Enter")], keep()),
			Ui.shortcut([Input.primary("f")], Signals.does([cells.commands.post(Focus("search")), cells.commands.post(SelectText("search"))])),
			Ui.shortcut([Input.primary("n")], Signals.does([cells.commands.post(Focus("new"))])),
			Ui.shortcut([Input.plain("ArrowDown")], step(Down)),
			Ui.shortcut([Input.plain("ArrowUp")], step(Up)),
		],
	)

new_entry = ||
	Ui.column(
		{ label: say("New"), style: { padding: 14, bg: Look.side, border_bottom: Px(1), border_color: Look.line } },
		[
			Ui.text_area(cells.draft.signal(), { label: say("Text to keep"), placeholder: say("Paste or type a text to keep"), on_input: Signals.handle(|text| [cells.draft.set(text)]), ref: say("new"), style: { height: Px(84) } }),
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.text(say("Only what you put here is kept. It stays on this computer."), { style: { ..Look.note, grow: Bool.True } }),
					Ui.button(say("Keep"), { on_press: keep(), enabled: cells.draft.signal().map(|draft| !draft.trim().is_empty()), tooltip: say("Ctrl+Enter") }),
				],
			),
		],
	)

search = ||
	Ui.row(
		{ label: say("Tools"), style: { padding: 8, padding_left: Px(14), padding_right: Px(14), align: Center } },
		[
			Ui.text_field(cells.query.signal(), { label: say("Search"), placeholder: say("Search"), on_input: Signals.handle(|text| [cells.query.set(text), cells.window.set({ start: 0, count: 40 })]), ref: say("search"), style: { grow: Bool.True } }),
			Ui.button(say("Remove unpinned"), { on_press: clear(), enabled: cells.kept.signal().map(|kept| kept.any(|entry| !entry.is_pinned)) }),
		],
	)

nothing = ||
	Ui.text(
		cells.query.signal().map(|query| if (query.trim().is_empty()) "Nothing is kept yet." else "Nothing kept holds “${query.trim()}”."),
		{ style: { fg: Look.quiet, padding: 20, text_align: Center } },
	)

entry_row = |entry| {
	was_copied = { entry, copied: cells.copied.signal() }.Signal.map(|now| now.entry.id == now.copied)
	Ui.row(
		{ style: { gap: 4, align: Center } },
		[
			Ui.content_button(
				{
					label: entry.map(|{ text, .. }| "Copy ${Entries.headline(text)}"),
					tooltip: entry.map(|{ text, .. }| if (Entries.size(text).is_empty()) "" else Str.from_utf8_lossy(text.to_utf8().take_first(600))),
					on_press: Signals.handle_by(entry, |now, _| [cells.copies.post(now), cells.at.set(now.id)]),
					ref: entry.map(|{ id, .. }| row_ref(id)),
					restyle: Follows(was_copied.map(|yes| { ..Look.pick(yes), grow: Bool.True, width: Px(0), gap: 10, align: Center, bg: if (yes) Look.chosen else Look.page, border_color: if (yes) Look.chosen else Look.page })),
				},
				[
					Ui.text(entry.map(|{ text, .. }| Entries.headline(text)), { style: { grow: Bool.True, text_overflow: Ellipsis } }),
					Ui.text(entry.map(|{ text, .. }| Entries.size(text)), { style: Look.note }),
					Ui.text(was_copied.map(|yes| if (yes) "copied" else ""), { style: Look.note }),
				],
			),
			Ui.button(
				entry.map(|{ is_pinned, .. }| if (is_pinned) "Pinned" else "Pin"),
				{
					label: entry.map(|{ text, .. }| "Pin ${Entries.headline(text)}"),
					pressed: entry.map(|{ is_pinned, .. }| if (is_pinned) On else Off),
					on_press: Signals.handle_by({ entry, kept: cells.kept.signal() }.Signal, |now, _| kept_now(Entries.set_pinned(now.kept, now.entry.id, !now.entry.is_pinned)).concat([cells.before.set(Nothing)])),
				},
			),
			Ui.button(
				say("Remove"),
				{
					label: entry.map(|{ text, .. }| "Remove ${Entries.headline(text)}"),
					on_press: Signals.handle_by({ entry, kept: cells.kept.signal() }.Signal, |now, _| drop_all(now.kept, now.kept.drop_if(|other| other.id == now.entry.id), "Removed “${Entries.headline(now.entry.text)}”.")),
				},
			),
		],
	)
}

status = ||
	Ui.row(
		{ label: say("Status"), style: { padding: 8, padding_left: Px(14), padding_right: Px(14), align: Center, height: Px(50), border_top: Px(1), border_color: Look.line, bg: Look.side } },
		[
			Ui.text(
				{ notice: cells.notice.signal(), kept: cells.kept.signal() }.Signal.map(
					|{ notice, kept }| match notice {
						Quiet => if (kept.len() == 1) "1 text kept" else "${kept.len().to_str()} texts kept"
						Good(words) | Bad(words) => words
					},
				),
				{
					restyle: Follows(
						cells.notice.signal().map(
							|notice| match notice {
								Bad(_) => { fg: Look.bad, grow: Bool.True, text_overflow: Ellipsis }
								_ => { fg: Look.quiet, grow: Bool.True, text_overflow: Ellipsis }
							},
						),
					),
				},
			),
			only(cells.before.signal().map(|before| before != Nothing), Ui.button(say("Put back"), { on_press: undo() })),
		],
	)
