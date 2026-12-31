import engine.Engine as Upstream

## What `Tea` and `Signals` programs ask of the computer. The other modules make
## these values, such as `Files.pick_files` and `Clipboard.copy_text`.
Effect := [].{

	## Something that has an answer. `Tea` asks with `Tea.send`, `Tea.latest` and
	## `Tea.sub`, and `Signals` with `Signals.watch` and `Signals.on_post`. `map_ok`,
	## `map_err` and `map` change the answer.
	Ask(output, error) : Upstream.Ask(output, error)

	## Something that has no answer. `Tea.exec` runs one, and `Signals.command`
	## puts one among asks. Some are written as they are, with the `ref` of an
	## element: `Focus("name")`, `SelectText("name")`, `ScrollTo("name", { .. })`.
	Command : Upstream.Command

	## Where an element goes when `ScrollIntoView` brings it into view.
	Align : Upstream.Align

	## Where `ScrollTo` scrolls to along one axis.
	Edge : Upstream.Edge

	## Whether scrolling is animated.
	ScrollBehavior : Upstream.ScrollBehavior
}
