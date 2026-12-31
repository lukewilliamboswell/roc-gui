app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Grants
import pf.Image
import pf.Tea
import pf.TeaUi as Ui

## A viewer of one large drawing. The picture crosses to the host once. What a
## person then does to how it looks does not send it again.
Model : { picture : Image.Image, bytes : U64, gray : Bool, whole : Bool }

Msg : [Gray(Bool), Whole(Bool)]

grants : Grants.Config
grants = Grants.none

main : Tea.Program(Model, Msg)
main = Tea.program_boot({ storage_keys: ["bytes"] }, { init, update, view, subscriptions: |_| Tea.no_sub() }).with_id("roc-gui.benchmarks.image")

init : App.Boot -> (Model, Tea.Cmd(Msg))
init = |boot| {
	bytes = U64.from_str(App.boot_storage(boot, "bytes") ?? "") ?? 100_000
	({ picture: Image.from_bytes(drawing(bytes)), bytes, gray: Bool.False, whole: Bool.True }, Tea.none())
}

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg| match msg {
	Gray(gray) => ({ ..model, gray }, Tea.none())
	Whole(whole) => ({ ..model, whole }, Tea.none())
}

view : Model -> Tea.View(Msg)
view = |{ picture, bytes, gray, whole }|
	Ui.window(
		{ title: "Drawing", width: 640, height: 560, style: { padding: 16, gap: 12 } },
		[
			Ui.row(
				{ style: { align: Center, gap: 16 } },
				[
					Ui.checkbox("Gray", { checked: gray, on_change: |on| Gray(on) }),
					Ui.checkbox("Whole drawing", { checked: whole, on_change: |on| Whole(on) }),
					Ui.spacer(),
					Ui.text("${bytes.to_str()} bytes", {}),
				],
			),
			Ui.image(picture, { label: "Contour map", fit: if (whole) Contain else Cover, grayscale: gray, style: { grow: Bool.True } }),
		],
	)

## A contour map in SVG that is `bytes` long. More bytes are more contours.
drawing : U64 -> List(U8)
drawing = |bytes| {
	start = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"800\" height=\"400\"><rect width=\"800\" height=\"400\" fill=\"#eef4f8\"/><path fill=\"none\" stroke=\"#1f6f8b\" stroke-width=\"0.5\" d=\"M0 8".to_utf8()
	end = "\"/></svg>".to_utf8()
	var $out = List.with_capacity(bytes).concat(start)
	var $contour = 0.U64
	var $x = 0.U64
	while $out.len() + 16 + end.len() <= bytes {
		$x = $x + 4
		pen = if ($x > 800) "M" else "L"
		if $x > 800 {
			$x = 0
			$contour = $contour + 1
		}
		# Two waves that shift from one contour to the next.
		y = ($contour * 13) % 340 + rise($x + $contour * 7, 160) + rise($x * 2 + $contour, 90) // 3
		$out = $out.concat("${pen}${$x.to_str()} ${y.to_str()}".to_utf8())
	}
	while $out.len() + end.len() < bytes {
		$out = $out.append(' ')
	}
	$out.concat(end)
}

## A slope up and down again, over and over.
rise : U64, U64 -> U64
rise = |at, long| {
	phase = at % long
	(if (phase * 2 < long) phase else long - phase) // 4
}

expect drawing(1000).len() == 1000
