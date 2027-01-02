app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Color
import pf.Grants
import pf.Tea
import pf.TeaUi as Ui

## A long note that a person and the program both change.
Model : { body : Str, saved : Bool }

Msg : [Write(Str), Sign, Save]

grants : Grants.Config
grants = Grants.none

main : Tea.Program(Model, Msg)
main = Tea.program_boot({ storage_keys: ["bytes"] }, { init, update, view, subscriptions: |_| Tea.no_sub() }).with_id("roc-gui.benchmarks.textarea")

init : App.Boot -> (Model, Tea.Cmd(Msg))
init = |boot| ({ body: note(U64.from_str(App.boot_storage(boot, "bytes") ?? "") ?? 1000), saved: Bool.True }, Tea.none())

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg| match msg {
	Write(body) => ({ body, saved: Bool.False }, Tea.none())
	Sign => ({ body: model.body.concat("\nRead and agreed."), saved: Bool.False }, Tea.none())
	Save => ({ ..model, saved: Bool.True }, Tea.none())
}

view : Model -> Tea.View(Msg)
view = |{ body, saved }|
	Ui.window(
		{ title: "Note", width: 640, height: 520, style: { padding: 16, gap: 12 } },
		[
			Ui.row(
				{ style: { align: Center } },
				[
					Ui.text("${body.count_utf8_bytes().to_str()} bytes", { style: { grow: Bool.True } }),
					Ui.text(if (saved) "Saved" else "Not saved", { style: { fg: Color.adaptive(0x6c6c72, 0x98989f) } }),
					Ui.button("Sign", { on_press: Sign }),
					Ui.button("Save", { on_press: Save, enabled: !saved }),
				],
			),
			Ui.text_area(body, { label: "Note", on_input: |text| Write(text), style: { grow: Bool.True } }),
		],
	)

## Paragraphs of a few lines each, `bytes` long together.
note : U64 -> Str
note = |bytes| {
	var $text = List.with_capacity(bytes)
	var $day = 1.U64
	while $text.len() < bytes {
		$text = $text.concat("Day ${$day.to_str()}. The pump ran from six until noon and the tank was full by one. Nobody came to read the meter, so it says what it said yesterday.\n".to_utf8())
		$day = $day + 1
	}
	Str.from_utf8($text.take_first(bytes)) ?? crash "the note is ASCII"
}

expect note(300).count_utf8_bytes() == 300
