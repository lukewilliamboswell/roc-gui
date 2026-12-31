app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.Clock
import pf.Grants
import pf.Tea
import Render
import Studio

## A small editor of shapes that move along a timeline. The grants are empty:
## nothing leaves the process.
grants : Grants.Config
grants = Grants.none

main : Tea.Program(Studio.State, Studio.Msg)
main = Tea.program_with({
	init: || (Studio.initial, Tea.none()),
	update: |state, msg| (Studio.update(state, msg), Tea.none()),
	view: Render.view,
	subscriptions: |state| if (state.playing) Tea.sub("frames", Clock.interval(50), |tick| Tick(tick)) else Tea.no_sub(),
})
