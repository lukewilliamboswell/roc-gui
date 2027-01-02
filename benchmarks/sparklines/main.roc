app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Color
import pf.Grants
import pf.Shape
import pf.Signals exposing [Signal]
import pf.SignalsUi as Ui

## A dashboard of services, each with its last 48 latencies drawn as bars. The
## bars fill the width that the window gives them, which the canvases report.
grants : Grants.Config
grants = Grants.none

main : App.Program(_)
main = Signals.program_store(
	{ storage_keys: ["rows"] },
	|boot| store.with_initial(cells.services, services(U64.from_str(App.boot_storage(boot, "rows") ?? "") ?? 100)),
	|_| view,
).with_id("roc-gui.benchmarks.sparklines")

Dashboard := [Dashboard]

## The latencies of one service in milliseconds, the newest last.
Samples : List(U32)

store = Signals.store(
	Dashboard.Dashboard,
	{
		services: Signals.ordered_table(Signals.OrderedTable.empty({})),
		width: Signals.cell(480.U32),
	}.Signals.Cells,
)

cells : { services : Signals.Cell(_, Signals.OrderedTable(U64, Samples)), width : Signals.Cell(_, U32) }
cells = store.cells()

say = |text| Signals.const(text)

view : Signals.Elem(Signals.StoreRoot(_))
view =
	Ui.window(
		{ title: say("Service latency"), width: 760, height: 560, style: { padding: 16, gap: 12 } },
		[
			Ui.text(cells.services.signal().map(|all| "${all.len().to_str()} services"), {}),
			Ui.list(
				{ label: say("Services"), row_height: 44, style: { grow: Bool.True, gap: 0, border_width: 1, border_color: rim, radius: 6 } },
				[Signals.ordered_view(cells.services, { window: Signals.const(Signals.every_row) }, service)],
			),
		],
	)

## Every canvas reports, and all are as wide. A write wakes each line, so only
## a new width is one.
measured = Signals.handle_by(cells.width.signal(), |width, size| if (size.width == width) [] else [cells.width.set(size.width)])

service = |id, samples| {
	name = id.map(|n| "service-${n.to_str()}")
	Ui.row(
		{ style: { height: Px(44), align: Center, gap: 12, padding_left: Px(12), padding_right: Px(16), border_bottom: Px(1), border_color: rim } },
		[
			Ui.text(name, { style: { width: Px(110) } }),
			Ui.canvas(
				{ samples: samples.signal(), width: cells.width.signal() }.Signal.map(|now| bars(now.samples, now.width)),
				{
					label: name.map(|it| "Latency of ${it}"),
					on_size: Handled(measured),
					style: { grow: Bool.True, height: Px(line_height) },
				},
			),
			Ui.text(samples.signal().map(|all| "${(all.last() ?? 0).to_str()} ms"), { style: { width: Px(52), text_align: End } }),
			Ui.button(
				say("Probe"),
				{
					label: name.map(|it| "Probe ${it}"),
					on_press: samples.update(probe),
					style: { height: Px(24), padding_top: Px(0), padding_bottom: Px(0), font_size: 12 },
				},
			),
		],
	)
}

rim : Color.Color
rim = Color.adaptive(0xe4e4e8, 0x3a3a3c)

per_line : U64
per_line = 48

line_height : U32
line_height = 30

ceiling : U32
ceiling = 90

## Latencies that rise and fall with the service's number, so that each line
## has its own shape and each run draws the same lines.
latency : U64, U64 -> U32
latency = |id, at| {
	phase = (id * 7 + at * 5) % 40
	rise = if (phase < 20) phase else 40 - phase
	(12 + rise * 3 + id % 9).to_u32_wrap()
}

services : U64 -> Signals.OrderedTable(U64, Samples)
services = |count| {
	var $all = List.with_capacity(count)
	var $id = 1.U64
	while $id <= count {
		$all = $all.append({ key: $id, row: List.repeat({}, per_line).map_with_index(|_, at| latency($id, at)) })
		$id = $id + 1
	}
	Signals.OrderedTable.from_list($all) ?? crash "each service has its own number"
}

## The oldest sample makes room for a new one.
probe : Samples -> Samples
probe = |samples| {
	last = samples.last() ?? 0
	samples.drop_first(1).append(if (last > 60) last - 41 else last + 17)
}

## One bar for each sample, the newest at the right.
bars : Samples, U32 -> List(Shape.Shape)
bars = |samples, width| {
	pitch = (width // per_line.to_u32_wrap()).max(2)
	samples.map_with_index(
		|sample, at| {
			height = sample.min(ceiling) * line_height // ceiling
			Shape.rect({
				key: at.to_str(),
				x: (at.to_u32_wrap() * pitch).to_i32_wrap(),
				y: (line_height - height).to_i32_wrap(),
				width: pitch - 1,
				height,
				fill: if (sample >= 60) Color.adaptive(0xc8553d, 0xe07a5f) else Color.adaptive(0x3d8b6d, 0x81b29a),
			})
		},
	)
}

expect probe([1, 2, 3]) == [2, 3, 20]
expect bars([90, 45], 480).map(Shape.key) == ["0", "1"]
