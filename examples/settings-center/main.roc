app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Effect
import pf.Grants
import pf.Input
import pf.Signals exposing [Signal]
import pf.SignalsUi as Ui
import pf.Storage
import Look
import Settings

## Settings that take effect at once and stay for the next launch. Each one is
## a cell, so a change wakes what shows that setting and nothing else.
grants : Grants.Config
grants = Grants.none

main : App.Program(_)
main = Signals.program_store({ storage_keys: Settings.keys }, start, |_boot| view).with_id("roc-gui.examples.settings-center")

Window := [Window]

store = Signals.store(
	Window.Window,
	{
		theme: Signals.cell("system"),
		text_size: Signals.cell(Settings.usual_size),
		compact: Signals.cell(Bool.False),
		mono: Signals.cell(Bool.False),
		wrap: Signals.cell(Bool.True),
		day: Signals.cell("day"),
		clock: Signals.cell(Bool.True),
		ask: Signals.cell(Bool.True),
		saved: Signals.cell({ name: "", about: "" }),
		draft: Signals.cell({ name: "", about: "" }),
		section: Signals.cell(Appearance),
		query: Signals.cell(""),
		resetting: Signals.cell(Bool.False),
		notice: Signals.cell(""),
		commands: Signals.outbox_cell({}),
	}.Signals.Cells,
)

Profile : { name : Str, about : Str }

cells : {
	theme : Signals.Cell(_, Str),
	text_size : Signals.Cell(_, F64),
	compact : Signals.Cell(_, Bool),
	mono : Signals.Cell(_, Bool),
	wrap : Signals.Cell(_, Bool),
	day : Signals.Cell(_, Str),
	clock : Signals.Cell(_, Bool),
	ask : Signals.Cell(_, Bool),
	saved : Signals.Cell(_, Profile),
	draft : Signals.Cell(_, Profile),
	section : Signals.Cell(_, Settings.Section),
	query : Signals.Cell(_, Str),
	resetting : Signals.Cell(_, Bool),
	notice : Signals.Cell(_, Str),
	commands : Signals.OutboxCell(_, Effect.Command),
}
cells = store.cells()

## The store as the last launch left it. A word that can't be read gives the
## usual setting, and the window says which.
start = |boot| {
	word = |setting| App.boot_storage(boot, setting.key)
	profile = { name: word(Settings.name) ?? "", about: word(Settings.about) ?? "" }
	lost = Settings.all.keep_if(
		|setting| match word(setting) {
			Ok(text) => !readable(setting.key, text)
			Err(Missing) => Bool.False
		},
	)
	flag = |setting, usual| Settings.flag(word(setting) ?? "") ?? usual
	store
		.with_initial(cells.theme, Settings.choice(Settings.themes, word(Settings.theme) ?? "") ?? "system")
		.with_initial(cells.text_size, Settings.size(word(Settings.text_size) ?? "") ?? Settings.usual_size)
		.with_initial(cells.compact, flag(Settings.compact, Bool.False))
		.with_initial(cells.mono, flag(Settings.mono, Bool.False))
		.with_initial(cells.wrap, flag(Settings.wrap, Bool.True))
		.with_initial(cells.day, Settings.choice(Settings.days, word(Settings.day) ?? "") ?? "day")
		.with_initial(cells.clock, flag(Settings.clock, Bool.True))
		.with_initial(cells.ask, flag(Settings.ask, Bool.True))
		.with_initial(cells.saved, profile)
		.with_initial(cells.draft, profile)
		.with_initial(cells.notice, if (lost.is_empty()) "" else "What was saved can't be read, so this is as it was at first: ${Str.join_with(lost.map(|setting| setting.name), ", ")}.")
		.sending([cells.commands.sent_by(Signals.on_post(|command| [Signals.command(command)], Signals.ignore({})))])
}

readable : Str, Str -> Bool
readable = |key, text| match key {
	"theme" => Settings.choice(Settings.themes, text).is_ok()
	"day" => Settings.choice(Settings.days, text).is_ok()
	"text-size" => Settings.size(text).is_ok()
	"name" | "about" => Bool.True
	_ => Settings.flag(text).is_ok()
}

say = |text| Signals.const(text)

## Take a new value, and keep it for the next launch.
keep = |cell, setting, word| Signals.handle(|now| [cell.set(now), cells.commands.post(Storage.local_set({ key: setting.key, value: word(now) }))])

is_dirty = || { saved: cells.saved.signal(), draft: cells.draft.signal() }.Signal.map(|{ saved, draft }| saved != draft)

can_save = || { saved: cells.saved.signal(), draft: cells.draft.signal() }.Signal.map(|{ saved, draft }| saved != draft and !draft.name.trim().is_empty())

save = || Signals.handle_by(
	{ draft: cells.draft.signal(), can_save: can_save() }.Signal,
	|{ draft, can_save: ready }, _|
		if (ready) [
			cells.saved.set(draft),
			cells.commands.post(Storage.local_set({ key: "name", value: draft.name })),
			cells.commands.post(Storage.local_set({ key: "about", value: draft.about })),
		] else [],
)

reset_all = || Signals.does(
	[
		cells.theme.set("system"),
		cells.text_size.set(Settings.usual_size),
		cells.compact.set(Bool.False),
		cells.mono.set(Bool.False),
		cells.wrap.set(Bool.True),
		cells.day.set("day"),
		cells.clock.set(Bool.True),
		cells.ask.set(Bool.True),
		cells.resetting.set(Bool.False),
		cells.notice.set(""),
	].concat(
		Settings.all
			.keep_if(|setting| setting.section != Profile)
			.map(|setting| cells.commands.post(Storage.local_remove(setting.key))),
	),
)

## Shows `kid` while the signal is true.
only = |shown, kid| Signals.each(shown.map(|yes| Signals.Rows.by_position(if (yes) [{}] else [])), |_| kid)

view : Signals.Elem(Signals.StoreRoot(_))
view =
	Ui.window(
		{
			title: say("Settings"),
			width: 860,
			height: 600,
			appearance: cells.theme.signal().map(Settings.appearance),
			restyle: Follows(cells.text_size.signal().map(|size| { gap: 0, font_size: size.to_u32_wrap() })),
		},
		[
			Ui.row(
				{ style: { gap: 0, grow: Bool.True, align: Stretch } },
				[side(), content()],
			),
			Ui.shortcut([Input.primary("f")], Signals.does([cells.commands.post(Focus("search")), cells.commands.post(SelectText("search"))])),
			Ui.shortcut([Input.primary("s")], save()),
			Signals.guard_leave({ dirty: is_dirty(), ask: cells.ask.signal() }.Signal.map(|{ dirty, ask }| dirty and ask)),
			only(cells.resetting.signal(), question()),
		],
	)

side = ||
	Ui.column(
		{ label: say("Sections"), style: { width: Px(220), padding: 14, gap: 4, bg: Look.side, border_right: Px(1), border_color: Look.line } },
		[
			Ui.text_field(cells.query.signal(), { label: say("Search settings"), placeholder: say("Search"), on_input: Signals.handle(|text| [cells.query.set(text)]), ref: say("search"), style: { width: Fill } }),
			Ui.column({ style: { height: Px(6) } }, []),
			Signals.each(say(Signals.Rows.distinct(Settings.sections, Settings.section_name)), |row| section_button(row.item())),
			Ui.spacer(),
			Ui.button(say("Reset settings…"), { on_press: Signals.does([cells.resetting.set(Bool.True)]) }),
		],
	)

section_button = |section| {
	is_chosen = { section, chosen: cells.section.signal(), query: cells.query.signal() }.Signal.map(|now| now.section == now.chosen and now.query.trim().is_empty())
	Ui.button(
		section.map(Settings.section_name),
		{
			on_press: Signals.handle_by(section, |now, _| [cells.section.set(now), cells.query.set("")]),
			pressed: is_chosen.map(|yes| if (yes) On else Off),
			restyle: Follows(is_chosen.map(Look.pick)),
		},
	)
}

what = || { section: cells.section.signal(), query: cells.query.signal() }.Signal

content = ||
	Ui.scroll(
		{ label: say("Settings"), style: { grow: Bool.True, padding: 24, gap: 14 } },
		[
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.text(
						what().map(|{ section, query }| if (query.trim().is_empty()) Settings.section_name(section) else found_words(query)),
						{ style: Look.title },
					),
					Ui.spacer(),
					Ui.text(cells.saved.signal().map(|profile| if (profile.name.is_empty()) "No profile yet" else profile.name), { style: Look.note }),
				],
			),
			only(cells.notice.signal().map(|text| !text.is_empty()), Ui.text(cells.notice.signal(), { style: { fg: Look.bad } })),
			setting(Settings.theme, Ui.select(cells.theme.signal(), { label: say(Settings.theme.name), options: say(Settings.themes), on_change: keep(cells.theme, Settings.theme, |now| now), style: { width: Px(170) } })),
			setting(
				Settings.text_size,
				Ui.row(
					{ style: { align: Center, gap: 12 } },
					[
						Ui.slider(cells.text_size.signal(), { label: say(Settings.text_size.name), min: 11, max: 20, on_change: keep(cells.text_size, Settings.text_size, |now| now.to_str()), style: { width: Px(150) } }),
						Ui.text(cells.text_size.signal().map(|size| size.to_str()), { style: { font_face: Monospace, width: Px(24) } }),
					],
				),
			),
			switch(Settings.compact, cells.compact),
			switch(Settings.mono, cells.mono),
			switch(Settings.wrap, cells.wrap),
			only(what().map(|now| Settings.shows(now, Settings.mono) or Settings.shows(now, Settings.wrap)), sample()),
			setting(Settings.day, Ui.select(cells.day.signal(), { label: say(Settings.day.name), options: say(Settings.days), on_change: keep(cells.day, Settings.day, |now| now), style: { width: Px(170) } })),
			switch(Settings.clock, cells.clock),
			only(
				what().map(|now| Settings.shows(now, Settings.day) or Settings.shows(now, Settings.clock)),
				Ui.text({ day: cells.day.signal(), clock: cells.clock.signal() }.Signal.map(|{ day, clock }| "For example: ${Settings.example(day, clock)}"), { style: { fg: Look.quiet } }),
			),
			switch(Settings.ask, cells.ask),
			only(what().map(|now| Settings.shows(now, Settings.name) or Settings.shows(now, Settings.about)), profile_form()),
			only(
				what().map(|now| !(now.query.trim().is_empty()) and !(Settings.all.any(|one| Settings.shows(now, one)))),
				Ui.column(
					{ style: { gap: 12, align: Start } },
					[
						Ui.text(say("Try another word, such as “text” or “clock”."), { style: { fg: Look.quiet } }),
						Ui.button(say("Clear the search"), { on_press: Signals.does([cells.query.set("")]) }),
					],
				),
			),
		],
	)

found_words : Str -> Str
found_words = |query| match Settings.all.keep_if(|one| Settings.finds(query, one)).len() {
	0 => "No setting has “${query.trim()}”"
	1 => "1 setting has “${query.trim()}”"
	n => "${n.to_str()} settings have “${query.trim()}”"
}

## One setting: what it is, and its control at the end of the row.
setting = |about, control|
	only(
		what().map(|now| Settings.shows(now, about)),
		Ui.row(
			{
				label: say("Setting ${about.name}"),
				restyle: Follows(
					cells.compact.signal().map(
						|compact| { align: Center, gap: 16, padding_bottom: Px(if (compact) 4 else 14), border_bottom: Px(1), border_color: Look.line },
					),
				),
			},
			[
				Ui.column(
					{ style: { grow: Bool.True, gap: 2 } },
					[Ui.text(say(about.name), { style: { font_weight: 600 } }), Ui.text(say(about.summary), { style: { fg: Look.quiet } })],
				),
				control,
			],
		),
	)

switch = |about, cell| setting(about, Ui.switch(say(""), { label: say(about.name), checked: cell.signal(), on_change: keep(cell, about, Settings.flag_word) }))

## A note that shows what the reading settings do.
sample = ||
	Ui.column(
		{ label: say("Sample note"), style: { padding: 14, radius: 8, bg: Look.side, border_width: 1, border_color: Look.line, overflow_x: Clip } },
		[
			Ui.text(
				say("The kettle takes 1.5 litres. Fill it only to the line, or it spills when it boils, and the shelf under it is made of wood that doesn't like water."),
				{
					restyle: Follows(
						{ mono: cells.mono.signal(), wrap: cells.wrap.signal() }.Signal.map(
							|{ mono, wrap }| { font_face: if (mono) Monospace else Default, text_overflow: if (wrap) Wrap else NoWrap },
						),
					),
				},
			),
		],
	)

profile_form = || {
	draft = cells.draft.signal()
	Ui.column(
		{ label: say("Profile"), style: { gap: 6 } },
		[
			Ui.text(say(Settings.name.name), { style: Look.heading }),
			Ui.text_field(draft.map(|now| now.name), { label: say(Settings.name.name), on_input: Signals.handle(|name| [cells.draft.update(|now| { ..now, name })]), on_submit: Handled(save()), style: { width: Fill } }),
			only(draft.map(|now| now.name.trim().is_empty() and !now.about.is_empty()), Ui.text(say("A profile needs a name."), { style: { fg: Look.bad } })),
			Ui.column({ style: { height: Px(6) } }, []),
			Ui.text(say(Settings.about.name), { style: Look.heading }),
			Ui.text_area(draft.map(|now| now.about), { label: say(Settings.about.name), on_input: Signals.handle(|about| [cells.draft.update(|now| { ..now, about })]), style: { width: Fill, height: Px(140) } }),
			Ui.row(
				{ style: { align: Center, padding_top: Px(8) } },
				[
					Ui.button(say("Save"), { on_press: save(), enabled: can_save() }),
					Ui.button(say("Revert"), { on_press: Signals.handle_by(cells.saved.signal(), |saved, _| [cells.draft.set(saved)]), enabled: is_dirty() }),
					Ui.text(is_dirty().map(|dirty| if (dirty) "Not saved yet" else ""), { style: { fg: Look.quiet } }),
				],
			),
		],
	)
}

question = ||
	Ui.dialog(
		{ label: say("Reset settings?"), on_close: Handled(Signals.handle(|_| [cells.resetting.set(Bool.False)])), style: { gap: 14, width: Px(380) } },
		[
			Ui.text(say("Reset settings?"), { style: { font_size: 17, font_weight: 600 } }),
			Ui.text(say("Every setting becomes what it was at first. Your profile stays."), {}),
			Ui.row(
				{ style: { justify: End } },
				[
					Ui.button(say("Cancel"), { on_press: Signals.does([cells.resetting.set(Bool.False)]) }),
					Ui.button(say("Reset"), { on_press: reset_all(), style: Look.danger }),
				],
			),
		],
	)
