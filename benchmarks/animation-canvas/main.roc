app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Color
import pf.Grants
import pf.Input
import pf.Shape
import pf.Tea
import pf.TeaUi as Ui

## A stage of layers that a person drags about.
Model : { layers : List(Layer), held : [Nothing, Held({ id : U64, dx : I32, dy : I32 })] }

Layer : { id : U64, x : I32, y : I32 }

Msg : [Pointed(Input.Press)]

grants : Grants.Config
grants = Grants.none

main : Tea.Program(Model, Msg)
main = Tea.program_boot({ storage_keys: ["shapes"] }, { init, update, view, subscriptions: |_| Tea.no_sub() }).with_id("roc-gui.benchmarks.animation-canvas")

init : App.Boot -> (Model, Tea.Cmd(Msg))
init = |boot| ({ layers: stage(U64.from_str(App.boot_storage(boot, "shapes") ?? "") ?? 1000), held: Nothing }, Tea.none())

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, Pointed({ phase, x, y, target })| {
	next = match (phase, target, model.held) {
		(Down, Shape(key), _) =>
			match U64.from_str(key).map_ok(|id| model.layers.get(id - 1)) {
				Ok(Ok(layer)) => { ..model, held: Held({ id: layer.id, dx: x - layer.x, dy: y - layer.y }) }
				_ => model
			}
		(Move, _, Held({ id, dx, dy })) => { ..model, layers: model.layers.update(id - 1, |layer| { ..layer, x: x - dx, y: y - dy }) ?? model.layers }
		(Up, _, _) | (Cancel, _, _) => { ..model, held: Nothing }
		_ => model
	}
	(next, Tea.none())
}

view : Model -> Tea.View(Msg)
view = |{ layers, held }|
	Ui.window(
		{ title: "Stage", width: 940, height: 640, style: { padding: 12, gap: 8 } },
		[
			Ui.text(
				match held {
					Nothing => "${layers.len().to_str()} layers"
					Held({ id, .. }) => "Layer ${id.to_str()} is held"
				},
				{},
			),
			Ui.canvas(
				layers.map(figure),
				{ label: "Stage", on_pointer: Handled(|press| Pointed(press)), style: { grow: Bool.True, bg: Color.adaptive(0xf4f4f6, 0x111114), radius: 6 } },
			),
		],
	)

figure : Layer -> Shape.Shape
figure = |{ id, x, y }|
	Shape.rect({
		key: id.to_str(),
		label: "Layer ${id.to_str()}",
		x,
		y,
		width: 6,
		height: 4,
		radius: 1,
		fill: if (id % 3 == 0) 0xe07a5f else 0x3d8b6d,
	})

## Layers in rows of 100, in the order of their numbers.
stage : U64 -> List(Layer)
stage = |count| {
	var $layers = List.with_capacity(count)
	var $at = 0.U64
	while $at < count {
		$layers = $layers.append({ id: $at + 1, x: ($at % 100).to_i32_wrap() * 9 + 8, y: ($at // 100).to_i32_wrap() * 5 + 24 })
		$at = $at + 1
	}
	$layers
}

expect stage(101).last() == Ok({ id: 101, x: 8, y: 29 })
