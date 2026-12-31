import engine.Engine as Upstream
import ProgramCore

## A user interface that is made once and kept up to date by signals.
##
## A signal is a value that can change. The view is built once, from signals,
## and a change goes straight to the places that read it. Local state lives in
## `state`, and what several parts of an application share is in the cells of a
## [Store]. Build the view with `SignalsUi`. `Tea` is the other way to write a
## program: it makes the view again from a model.
Signals := [].{

	## The context at the top of an application without a store: the context of
	## the [Elem] that `program`'s view returns. Nested contexts ([In], [Row])
	## are built on top of it.
	Root : Upstream.Root

	## The context at the top of an app with a store (`program_store`): the
	## instance moves its store, whose storage type is `st`, into each root
	## call and takes it back from the answer. It is the context of
	## the [Elem] that `program_store`'s view returns, written
	## `Signals.StoreRoot(_)`. Other code rarely names it: a function that
	## uses the store is generic over its context, with
	## `where [ctx.store : () -> Reach(ctx, st)]`.
	StoreRoot(st) : Upstream.StoreRoot(st)

	## How a context `ctx` reaches the app's store, whose type is `st`.
	## Every context of an app built with `program_store` has one, answered by
	## its `store` method ([StoreRoot], [In] and [Row] each have it), and it
	## is the one thing a function that reads or writes cells asks of its
	## context:
	##
	## ```
	## badge : {} -> Elem(ctx)
	##     where [ctx.store : () -> Signals.Reach(ctx, _)]
	## ```
	##
	## The store's type can be left to the compiler with `_`, as here, or
	## named once in the module that builds the store.
	Reach(ctx, st) : Upstream.Reach(ctx, st)

	## The storage type of the store that `tag` names, whose cells'
	## types nest as `st` (see `store`). It is what `st` stands for in a
	## [Cell], a [Write] and a [Reach] of that store.
	Stored(tag, st) : Upstream.Stored(tag, st)

	## One cell of the app's store, whose type is `st`, holding an `a`.
	## Get the cells from the [Store] (`cells`); each
	## cell's place in the store comes from its place in the description.
	##
	## A cell is read in any context, at any depth, with no `lift`: `signal` needs
	## only that the context reaches a store of type `st`, which every context of
	## an app built with `program_store` does. It is written by a decision:
	## `set` and `update` make the writes a `handle` or a `react` returns. A
	## write to a cell refreshes the readers of that cell and no one else's.
	Cell(st, a) : Upstream.Cell(st, a)

	## One write to the store, as a value: which cells, and how. Make one
	## with `Cell.set`, `Cell.update` or a group's reset
	## (`Cells.with_reset`), and return a list of them from the function
	## given to `handle` or `react`. The list is the whole transition: the
	## engine applies it in order and wakes the readers of exactly the cells
	## it names. Each write's value comes from the one reading the decision
	## was given, so the order of writes to different cells never matters.
	##
	## Two writes of one cell are applied in order too. An `update` changes
	## what the write before it left, and a write after the reset of its group
	## refines the reset ("start again, but with this"). A `set` or a reset
	## replaces what an earlier write left, without a word. So use `set` only
	## for a value that doesn't come from the cell, and `update` for
	## everything else.
	Write(st) : Upstream.Write(st)

	## `handle(decide)` is a handler that writes the cells `decide` names,
	## given the event's payload (an input's text, a checkbox's Boolean checked
	## state or a click's modifiers and link facts): one pure function decides
	## a transition that spans cells.
	##
	## ```
	## on_press: Signals.handle(|_| [cells.count.update(|n| n + 1), cells.last.set("bumped")])
	## ```
	##
	## Only the cells in the list are written, so a decision that returns
	## `[]` wakes no one. It works at any depth with no `lift`, as cells do.
	## To write local state in the same event, compose it with that state's
	## handler (`Handler.also`).
	handle = Upstream.handle

	## As `handle`, where `decide` also receives `v`, read once when
	## the event fires and before any of this decision's own writes, so
	## every write is computed from the same reading:
	##
	## ```
	## Signals.handle_by(here, |at, _| if (at.session.is_signed_in()) [cells.loc.set("/home")] else [])
	## ```
	##
	## To read several values, combine them into one with the record
	## builder ([Signal]). Composed after another handler
	## (`first.also(Signals.handle_by(v, ..))`), the reading is taken after
	## `first` has written: `draft.update(|_| "").also(Signals.handle_by(draft.signal(), ..))`
	## reads the emptied draft. Put the decision first to read what the
	## event found.
	handle_by = Upstream.handle_by

	## `does(writes)` is a handler that makes `writes`, whatever the
	## event's payload: the handler of a button whose transition needs
	## nothing from the event.
	##
	## ```
	## SignalsUi.button(Signals.const("Reset"), { on_press: Signals.does([cells.form.reset, cells.note.set("Started again")]) })
	## ```
	##
	## The list is built where the handler is made, once, so it cannot
	## depend on the payload or on a reading: a transition that does is a
	## `handle` or a `handle_by`.
	does = Upstream.does

	## `react(decide)` is an effect site's [Reaction] that writes the cells
	## `decide` names, given the value the request was issued for and its
	## result: an answer's whole transition, as `handle` is an event's.
	react = Upstream.react

	## As `react`, where `decide` also receives `v`, read once when
	## the result arrives and before any of this decision's own writes.
	## Composed after another reaction (`Reaction.also`), the reading is
	## taken after that reaction has written.
	react_by = Upstream.react_by

	## A description of cells: build one with `cell` and Roc's record
	## builder, which calls `map2`, and nest one description in another:
	##
	## ```
	## schema = { session: Signals.cell(Anonymous), page: Article.cells({}) }.Cells
	## ```
	##
	## Each cell's place in the store comes from its position in the
	## description, so a feature module exports the description of its own
	## cells and the app nests it as it is. `whole` is the storage of the
	## store the cells end up in and `st` theirs within it; an annotation
	## can leave `st` to the compiler:
	## `cells : {} -> Signals.Cells(whole, _, Handles(whole))`.
	Cells(whole, st, h) : Upstream.Cells(whole, st, h)

	## The description of one cell that starts at `init`, a field of the
	## record a store's cells are described with:
	##
	## ```
	## { count: Signals.cell(0), name: Signals.cell("") }.Signals.Cells
	## ```
	##
	## The record builder combines two fields or more. A description of
	## one cell is that cell, put in a record by `map`:
	##
	## ```
	## Signals.cell("").map(|source| { source: source })
	## ```
	cell = Upstream.cell

	## Keyed rows held in a table cell. Change them through the cell’s update
	## decision; table views reflect those writes in the same turn. A table
	## has no display order: its table views choose filtering and order.
	Table(k, v) : Upstream.Table(k, v)

	## The description of one cell holding a table, starting at `start`,
	## for rows that are edited by key and drawn as a list:
	##
	## ```
	## { todos: Signals.table(Signals.Table.empty({})), query: Signals.cell(Todo.all) }.Signals.Cells
	## ```
	##
	## A table that starts with rows written in the program starts at a
	## top-level constant built with `Table.from_list`, which the compiler
	## checks for a repeated key; rows that arrive at run time are written
	## in by a decision (`todos.set(table)`).
	##
	## Its cell is an ordinary [Cell]. A decision changes the table with
	## the table's own operations, so every write records the rows it
	## changed, and it stands in the decision's list beside its other
	## writes:
	##
	## ```
	## Signals.handle_by(key, |id, _| [todos.update(|table| table.update(id, Todo.toggle)), edits.update(|n| n + 1)])
	## ```
	##
	## `table_view` draws a filtered, sorted window of the table from that
	## changes, at the cost of the rows written, never of the table. A write
	## that leaves another table in the cell than the one it held (a `set`
	## of a new one from `Table.from_list`, a copy kept from earlier) is a
	## whole rewrite: every view of the cell rebuilds.
	##
	## Read one row or the count with the cell's `signal`
	## (`todos.signal().map(|table| table.len())`). Such a reader is
	## re-evaluated on every write of the table, and pruned if its result
	## is equal; only a row of a `table_view` wakes for its own row alone.
	table = Upstream.table

	## Where a row goes in an [OrderedTable]: first, last, or just before or
	## just after the row of another key.
	Place(k) : Upstream.Place(k)

	## One write of an ordered table, as `OrderedTable.inverse` gives it and
	## `OrderedTable.apply` replays it: `Put` replaces a held key's row where
	## it is or inserts an absent key at its place, `Move` moves a held key,
	## `Remove` removes one.
	OrderedWrite(k, v) : Upstream.OrderedWrite(k, v)

	## Keyed rows in the order the user placed them: a to-do list ordered by
	## hand, the cards of a column, the steps of a plan, an outline. Each row
	## is found by its key, as in a [Table], and also has a place: a write
	## names the row it moves and where it goes (`Before(key)`, `After(key)`,
	## `First`, `Last`), so moving one row writes one row, never every row's
	## rank. Draw it with `ordered_view` or `ordered_view_where`.
	##
	## A write that cannot apply leaves the table as it was and records
	## nothing: a key it already holds for `insert_at`, a key it does not hold
	## for `move`, `replace`, `update` and `remove`, an anchor it does not
	## hold, a row anchored at itself, and a move to where the row already
	## is. An earlier write of the same event may have removed the row or the
	## anchor, which no app can avoid; a decision that must tell the user
	## reads the table first. A table of rows sorted by a field the user does
	## not choose is a [Table] drawn through a `table_view`.
	OrderedTable(k, v) : Upstream.OrderedTable(k, v)

	## The description of one cell holding an [OrderedTable], starting at
	## `start`. Its cell is an ordinary [Cell] whose writes are the table's
	## own operations, recorded as a table's are, so `ordered_view` draws
	## its window from the rows and places a turn wrote:
	##
	## ```
	## Signals.handle_by(key, |id, _| [steps.update(|table| table.move(id, First))])
	## ```
	##
	## A write that leaves another table in the cell (a `set` of a new one,
	## a copy kept from earlier, a reset) is a whole rewrite.
	ordered_table = Upstream.ordered_table

	## Two cells of a store: a table whose rows the user can select, and the
	## selection. Describe them with `selectable_table`, and annotate a store's
	## cells with [SelectableTable] or [SelectableOrderedTable].
	Selectable(st, tb, k, v) : Upstream.Selectable(st, tb, k, v)

	## The cells of `selectable_table`.
	SelectableTable(st, k, v) : Upstream.SelectableTable(st, k, v)

	## The cells of `selectable_ordered_table`.
	SelectableOrderedTable(st, k, v) : Upstream.SelectableOrderedTable(st, k, v)

	## The value that a selection's cell holds. Nothing but the engine reads it.
	RowPicks(k) : Upstream.RowPicks(k)

	## The selected rows of one table of the store. A selection is a set of
	## rows, not of positions: a sort or a search changes nothing in it, and a
	## row that a query hides stays selected. A row that leaves the table, or
	## that can't be selected any more, leaves the selection. What counts is
	## the end of an event's writes, so a decision that takes a row out and
	## puts it back has only edited it.
	RowSelection(st, k) : Upstream.RowSelection(st, k)

	## A table whose rows the user can select, starting with `rows`, and the
	## cell of its selection, which starts empty. `selectable` says which rows
	## can be selected; a heading among the rows can't.
	##
	## ```
	## store = Signals.store(
	##     Tag.App,
	##     {
	##         contacts: Signals.selectable_table({ rows: Table.empty({}), selectable: |_, row| !row.heading }),
	##         search: Signals.cell(""),
	##     }.Signals.Cells,
	## )
	## contacts = store.cells().contacts
	## Signals.does([contacts.rows.update(|t| t.insert(7, ada)), contacts.selection.select([7])])
	## ```
	##
	## A `set` of the table, `Table.replace_all` and a reset keep the selected
	## keys that the new rows have too. An `update` that returns another table
	## is a contract error: the engine could not see which rows it replaced.
	selectable_table = Upstream.selectable_table

	## `selectable_table` for rows in the order the user placed them.
	selectable_ordered_table = Upstream.selectable_ordered_table

	## What a `selected_in` body's context adds to the one around it.
	Tallied(q, k) : Upstream.Tallied(q, k)

	## What `selected_in` tells its body: how many selected rows the view
	## shows, and the key of the row if it is one.
	ShownSelected(ctx, k) : Upstream.ShownSelected(ctx, k)

	## `selected_in(contacts, { query, plan }, body)` tells `body` about the
	## selected rows that a view with this query and plan shows. Give it what
	## the table view gets; the view needn't be shown. `count` is their
	## number, for a label such as "3 selected", or for whether a command has
	## rows to act on. `only` is the key of the row if exactly one is selected,
	## for a pane that shows its details.
	##
	## ```
	## Signals.selected_in(cells.contacts, { query, plan }, |{ count, .. }| SignalsUi.text(count.map(|n| "${n.to_str()} selected")))
	## ```
	##
	## The body is mounted once, as in `derive`, and its readers wake only when
	## what they read changes. A click corrects the number from the rows it
	## changed. A new query, and a table that is rewritten, cost one pass over
	## the table while more than a few rows are selected.
	selected_in = Upstream.selected_in

	## `selected_in` for an ordered table, with the `keep` of its
	## `ordered_view_where`.
	selected_in_ordered = Upstream.selected_in_ordered

	## A handler for a command on the selected rows that a view shows, such as
	## Delete: `decide` gets their keys in the view's order. A selected row that
	## the query hides is not among them. The keys are worked out when the
	## handler runs, in one pass over the table, and nothing is evaluated
	## before.
	##
	## ```
	## Signals.handle_shown(cells.contacts, { query, plan }, |keys, _| [cells.contacts.rows.update(|table| keys.fold(table, |held, key| held.remove(key)))])
	## ```
	handle_shown = Upstream.handle_shown

	## `handle_shown` for an ordered table, with the `keep` of its
	## `ordered_view_where`. The keys are in the table's order.
	handle_shown_ordered = Upstream.handle_shown_ordered

	## A table-view plan: `keep` selects rows, and `sort` gives the ordered
	## value (`s.order_relative_to`) they are placed by. Rows with equal sort
	## values keep the order in which their keys entered the table.
	QueryPlan(k, v, s) : Upstream.QueryPlan(k, v, s)

	## The part of a view that is drawn: `count` rows from position
	## `start` of the view's order. A window that reaches past the last row
	## draws the rows there are.
	Window : Upstream.Window

	## The window that draws every row a view keeps, however many it comes
	## to hold: `window: Signals.const(Signals.every_row)`. It is for a list
	## that is short by nature (the cards of a column, the fields of a
	## form). A row that enters, leaves or moves costs the rows drawn, so a
	## long list wants a window of its own.
	every_row = Upstream.every_row

	## What a `table_view` shows of its table. `query` is plain data
	## the site can compare (the filter and order the user chose) and
	## `plan` turns it into the [QueryPlan] that selects and orders rows;
	## `window` is the part of that order to draw.
	TableViewProps(ctx, q, k, v, s) : Upstream.TableViewProps(ctx, q, k, v, s)

	## `table_view(table, props, template)` renders one row for each
	## row of `table` in the window of a filtered, sorted view of it:
	##
	## ```
	## Signals.table_view(
	##     todos,
	##     { query: query.signal(), plan: Todo.plan, window: window.signal() },
	##     |key, todo| Todo.row(key, todo),
	## )
	## ```
	##
	## The site keeps the view (the ordered keys of every row that passes
	## the filter) up to date from the table's changes: a turn
	## that wrote some rows costs those rows, a search and a move in the
	## ordered keys each, whatever the size of the table. No list of rows
	## is built, kept or compared. A row that left the window is removed,
	## one that entered is created, one that moved is moved with its nodes
	## and any state nested in it, and one whose row was written
	## re-evaluates its own holes.
	##
	## `template` runs once per site and must return a single element. It
	## is given the row's key, fixed for the drawn row's lifetime, and a
	## [State] of the row in its context: `row.signal()` reads
	## the row of that key from the table, and `row.update(f)` and its
	## relatives write that row of that table (`Table.update`), so a row's
	## handlers cannot name another table by mistake and a component drawn
	## over a `State` draws a row unchanged. Other writes are decisions
	## over the table's cell
	## (`Signals.handle_by(key, |id, _| [todos.update(|table| table.remove(id))])`).
	## Values from the enclosing context enter with `lift_row`.
	##
	## The site finds a row by the table's key itself, through the key's
	## `is_eq` and `to_hash`. A row is drawn while it is in the window:
	## state nested in it is kept when the row moves and dropped when it
	## leaves the window. An event changes the rows drawn once, whatever
	## it wrote of the table, the query and the window: a row drawn before
	## the event and after it is the same row throughout, and the rows
	## that enter are created from the first to the last, as at mount.
	##
	## A change of `query` to an unequal value, or a whole rewrite of the
	## table, rebuilds the view in the size of the table; a change of
	## `window` costs the two windows. Reading a drawn row after a keyed
	## removal in the same turn falls back to the earlier row recorded in the
	## turn's changes; a whole rewrite leaves no earlier row and stays a
	## contract error.
	table_view = Upstream.table_view

	## What an `ordered_view` shows of its table: `window` is the part of its
	## order to draw.
	OrderedViewProps(ctx, k, v) : Upstream.OrderedViewProps(ctx, k, v)

	## `ordered_view(table, { window }, template)` renders one row for each
	## row of an ordered table cell in `window` of the table's own order,
	## with the template a `table_view` takes: the row's key and a [State] of
	## its row, so a row component draws a table's row or an ordered table's
	## alike. The view keeps no order of its own, so mounting it, scrolling
	## and a whole rewrite cost the rows drawn, however long the table.
	##
	## A write of rows re-evaluates the drawn rows it wrote. A move, an insert
	## or a removal that reaches the window changes the rows drawn once, from
	## the window before to the window after: a row moved within the window is
	## one move of its nodes, keeping its state, and an inserted row is one
	## new row. One outside the window draws nothing. Selections read in the
	## rows (`Selection.select`) work as in a table view.
	ordered_view = Upstream.ordered_view

	## What an `ordered_view_where` shows of its table. `query` is plain data
	## the site can compare, and `keep` turns it into the test a row must pass;
	## `window` is the part of the rows kept to draw.
	OrderedViewWhereProps(ctx, q, k, v) : Upstream.OrderedViewWhereProps(ctx, q, k, v)

	## `ordered_view_where(table, { query, keep, window }, template)` draws
	## the rows of an ordered table that `keep(query)` lets through, in the
	## table's order: the active items of a hand-ordered list, or the rows of
	## an outline whose parents are expanded. `query` is plain data the site
	## can compare, as a table view's is, and `keep` turns it into the test.
	##
	## The site keeps the keys `keep` lets through. A written row enters or
	## leaves as `keep` now answers, and a row the turn moved or inserted is
	## found its place by a search against the table's order, so a turn
	## costs the keys it wrote. A change of `query` to an unequal value, a
	## whole rewrite and changes large next to the table pass over the table.
	ordered_view_where = Upstream.ordered_view_where

	## An app's store: the cells it holds, their starting values, and the
	## cells it gives to readers. Build it once with `store`, as a top-level value a
	## module that composes the app can import, and hand it to
	## `program_store`.
	Store(st, h) : Upstream.Store(st, h)

	## The store the cells `d` describe, named by `tag`: a value of
	## a type declared for this store, usually the one tag of the module
	## that builds it:
	##
	## ```
	## AppStore := [Conduit].{
	##     store = Signals.store(AppStore.Conduit, { session: Signals.cell(Anonymous), .. }.Signals.Cells)
	## }
	## ```
	##
	## The name is part of the type of every cell the store gives out,
	## so a cell of another store is a type error wherever this one is
	## reached, even when the two stores' cells have the same types.
	store = Upstream.store

	## The context inside a `state`, `derive` or resource body: it can read a
	## value of type `s` beside what `outer` can read. Signals and handlers
	## from `outer` enter with `lift`.
	In(outer, s) : Upstream.In(outer, s)

	## The context inside one row of an `each` template, nested in `outer`:
	## the row's text key and its item. Values and handlers from `outer`
	## enter with `lift_row`.
	Row(outer, item) : Upstream.Row(outer, item)

	## The context inside one drawn row of a `table_view`, nested in
	## `outer`: the table's key of the row, fixed for the drawn row's
	## lifetime. Values and handlers from `outer` enter with `lift_row`,
	## as in an `each` row.
	ViewRow(outer, k) : Upstream.ViewRow(outer, k)

	## How a row context `row`, nested in `outer`, gives its key of type `k`
	## to a reader: the answer of the `row_key` method a [Row] and a
	## [ViewRow] have, and nothing else does. A function that must run
	## directly in a row asks for it, as `Selection.select` and `lift_row` do:
	## `where [row.row_key : () -> Signals.KeyReach(row, outer, k)]`. It is
	## opaque: only the engine builds one.
	KeyReach(row, outer, k) : Upstream.KeyReach(row, outer, k)

	## A read-only signal of type `a`, readable in context `ctx`.
	##
	## A signal declares what it reads when it is built; dependencies are never
	## discovered by running a reader. Only readers of what a turn wrote are
	## re-evaluated. Make a signal with `const`, `State.signal`, `Cell.signal`,
	## a [RowRef] accessor or `derive`, then transform it with `map` and `map2`.
	## A varying signal is a recipe, not a cache: its mapping functions run each
	## time its reader is re-evaluated. A constant maps once at construction.
	## Mapping functions must be pure and should be cheap
	## (`derive` memoises an expensive or shared result).
	##
	## `map2` has the shape Roc's record builder calls, so several signals
	## combine into one signal of a record, which reads what all of them
	## read: `{ filter: cells.filter.signal(), sort: cells.sort.signal() }.Signals.Signal`.
	## It is how a decision takes a reading of several cells (`handle_by`,
	## `react_by`) and how a table view's query is made of two.
	Signal(ctx, a) : Upstream.Signal(ctx, a)

	## An event handler usable in context `ctx`: what an event writes, given
	## a payload of type `p`, such as `Input.Click` or the text of a field. Make one
	## with the [State] methods for local state, or with `handle` for the store's
	## cells, and give it to a prop such as `on_press`. A handler runs once per
	## event, in the turn that delivers it.
	HandlerOf(ctx, p) : Upstream.HandlerOf(ctx, p)

	## A handler of an event that carries a text.
	Handler(ctx) : Upstream.Handler(ctx)

	## An awaited request with typed success and failure. Return asks from an
	## effect plan, and map their answers when the plan mixes different requests.
	## `sent` exposes the original request for pure request/answer tests.
	Ask(output, error) : Upstream.Ask(output, error)

	## Issue a command, which has no result, alongside a plan's typed asks.
	command = Upstream.command

	## Queue a follow-up in this turn, answered with an empty value.
	again = Upstream.again

	## A piece of state as context `ctx` sees it, holding an `s`.
	## `state` makes a local one, `Cell.state` gives a cell as one, and a
	## table view gives each drawn row its row as one.
	##
	## Read it with `signal`; write it only through handlers (`update`, `set_value`,
	## ...) and reactions (`on_result`). A write marks the state changed and its
	## readers refresh; equality pruning happens where the value is read (text,
	## attributes, rows, `derive`), not at the state, so a reducer that returns an
	## equal value still costs a refresh pass but changes nothing that is shown. Reducers
	## receive the value uniquely owned, so list and record updates happen in place.
	State(ctx, s) : Upstream.State(ctx, s)

	## What each drawn row of an `each` or a `table_view` sees as a
	## function of its key, read in the row with `select`. A selection
	## knows which keys a change concerns, so a change re-evaluates only the
	## drawn rows of those keys instead of every row. Make one with `keyed`
	## (one selected key), `keyed_maybe` (one key or none) or `keyed_table`
	## (a table cell: a set of keys, or state that belongs to a key).
	Selection(outer, k, v) : Upstream.Selection(outer, k, v)

	## `keyed(selected, yes, no)`: rows whose key equals `selected` see `yes`, all
	## others `no`. Read through `select`, a change of `selected`
	## re-evaluates exactly the previously and the newly selected rows instead of
	## every row.
	keyed = Upstream.keyed

	## `keyed_maybe(selected, yes, no)`: as `keyed`, for a selection that may
	## name no row (`Unselected`), such as a focused row of a table whose keys
	## are numbers with no spare value. A change re-evaluates at most the row
	## it leaves and the row it selects.
	keyed_maybe = Upstream.keyed_maybe

	## `keyed_table(cell, see)`: each row sees `see` of what the table in
	## `cell` holds at the row's key, or `Err(Missing)`. A table of `{}`
	## rows is a set of keys:
	##
	## ```
	## picked = Signals.keyed_table(cells.picked, |held| if (held.is_ok()) "picked" else "")
	## ```
	##
	## A table of richer rows holds view state that belongs to a key: a
	## draft, whether a row is expanded, a request's progress. A turn that
	## writes some keys of the table re-evaluates the drawn rows of those
	## keys alone, however many rows are drawn and however many keys the
	## table holds; a rewrite of the table, or a turn that writes as many
	## keys as there are drawn rows, re-evaluates the drawn rows, whose
	## holes then prune. A plain reader of the table cell, by contrast, is
	## evaluated on every write of it.
	keyed_table = Upstream.keyed_table

	## The current row of an `each` template. The template runs once per `each`
	## site, not once per row, so it reads the row through these accessors rather
	## than receiving a row value.
	RowRef(outer, item) : Upstream.RowRef(outer, item)

	## A piece of UI in context `ctx`: an element, a text node or a dynamic site
	## (`state`, `derive`, `resource`, `when`, `switch`, `remount_on`, `each`,
	## `table_view` or an effect site).
	## An `Elem` is a description; the engine mounts it once and afterwards updates
	## only what reads a state or cell the turn wrote.
	Elem(ctx) : Upstream.Elem(ctx)

	## `state(init, body)` holds local state, starting at `init`, for the elements
	## `body` builds. There is one instance per mount of the site (so one per row
	## inside an `each` row) and it lives as long as the enclosing scope: it is
	## dropped when its branch or row is disposed, and starts again at
	## `init` if remounted. Values from the enclosing context enter `body` with
	## `lift`. Contexts nest without limit: past 64 nested states or derived
	## signals on one path a
	## write can cost a few extra evaluations, which equality pruning discards.
	state = Upstream.state

	## A list of items whose text keys are unique by construction, for `each`
	## and `SignalsUi.select`. Build one from outside data with `Rows.from_list`
	## (which answers `DuplicateKey(key)` for a key that is there twice), keep the first
	## item of each key with `Rows.distinct`, or key by 0-based position with
	## `Rows.by_position`. Draw a part of a list with `Rows.slice`, which keeps
	## the keys and costs the same for a list of any size, add rows from
	## elsewhere with `Rows.union`, and read the keys with `Rows.keys`.
	Rows(item) : Upstream.Rows(item)

	## `each(rows, template)` renders one row per keyed item of `rows`.
	## Rows are matched by key across updates: a surviving row is kept
	## (and moved if needed) rather than rebuilt, a row whose item is unchanged does
	## no work, and a changed item re-evaluates only that row's holes that read it.
	##
	## `template` runs once per site against a [RowRef] and must return a single
	## element. Keys are unique by construction (`Rows`). A row may name an element
	## with the prop `ref`, usually from its key. Such names must be unique among
	## live elements, and the empty name names nothing.
	each = Upstream.each

	## `when(cond, yes, no)` builds only the branch `cond` selects, and rebuilds it
	## when `cond` changes, disposing the old branch with everything it owns.
	## Because the unselected branch is never built, recursive UI can be expressed
	## directly.
	when = Upstream.when

	## `switch(sel, cases, body)` builds `body(k)` for the current value `k` of
	## `sel`, and rebuilds it when `sel` changes to a different case. `cases` lists
	## every value `sel` can take, so the site listens to everything any branch
	## could read; a value outside `cases` is a contract error.
	switch = Upstream.switch

	## `remount_on(key, body)` builds `body()` and, whenever `key`
	## changes to a value unequal to the one the body was built for,
	## disposes it and builds it again from scratch, as `switch` does when
	## its case changes: its nodes are removed, state inside starts again,
	## timers and subscriptions inside are cancelled, and requests in flight
	## inside are kept and delivered here, where their writes to the
	## disposed state are skipped. Use it for state that belongs to one key,
	## such as a draft for the open message:
	##
	## ```
	## Signals.remount_on(open.signal(), || detail(open.signal()))
	## ```
	##
	## The body takes no argument: it reads the key, if it needs it, like
	## any other value. An equal key costs one evaluation of the key; an
	## unequal one, disposing and mounting the body. The site keeps the key
	## to compare, so a key should be small, such as an id.
	remount_on = Upstream.remount_on

	## `derive(input, body)` evaluates `input` once per change of what it
	## reads and gives `body` the result as a new signal. Readers inside `body` that
	## read only the derived value do no work while it is equal to the previous
	## result, so use `derive` for a value that is expensive or read in many
	## places. Values from the enclosing context enter `body` with `lift`.
	derive = Upstream.derive

	## What an effect site does with a result: what it writes, given the value
	## the request was issued for and its typed result. Make one with `State.on_result`
	## for local state or with `react` for the store's cells, or use `ignore`.
	## `first.also(second)` runs both on one result, in order, as one atomic
	## transition, the second seeing the first's writes, like `Handler.also`.
	## `with_progress(props, handler)` attaches a separate sampled transfer
	## reaction to this site’s requests that support progress. The handler
	## receives the original issued-for item; a report keeps its request live.
	## Composing attached reactions with `also` runs their progress writes in
	## operand order, atomically, at the smaller requested interval. Calling
	## `with_progress` again replaces the resulting attachment.
	Reaction(ctx, a, result) : Upstream.Reaction(ctx, a, result)

	## A sampled count from one transfer, with a truthful known or unknown total.
	Transfer : Upstream.Transfer

	## A progress handler receives the original issued-for item and sampled counts.
	ProgressReaction(ctx, a) : Upstream.ProgressReaction(ctx, a)

	## The requested sampling interval, with a 16 ms minimum.
	ProgressProps : Upstream.ProgressProps

	## Turn a sampled count into a pure decision over store cells.
	react_progress = Upstream.react_progress

	## A reaction that discards every result, for sites that only issue commands.
	ignore = Upstream.ignore

	## `on_cleanup(name, v, plan)` runs `plan` on the last value of `v` when the part
	## of the view around it goes, and issues the commands that it answers. Those are
	## `Effect.Command`s, because nobody would be left to hear an answer. It shows
	## nothing and reads nothing before.
	on_cleanup = Upstream.on_cleanup

	## `watch(v, plan, reaction)` issues `plan(v)` when the site mounts and again
	## whenever `v` changes to an unequal value; results go to `reaction`. Awaited
	## requests belong to the site: when it is disposed, its subscriptions,
	## timers, operations on files and worker jobs are cancelled, and admitted
	## requests of `Http`, `Storage`, `Clipboard` and `Workspace` and the jobs of
	## tasks that say `on_dispose: Keep` are delivered to the nearest surviving
	## ancestor instead. At most `max_inflight` requests are open at once, 32 unless
	## the program says otherwise; one more is answered `Refused`.
	watch = Upstream.watch

	## Keep every request while accepting only the latest issuing step's results.
	## Older results and progress still count as delivered to the site, but run
	## neither their retained reader nor their reaction. After disposal, a kept
	## request must also still match this signal in its surviving ancestor.
	## A changed value with an empty plan invalidates the older step too.
	## Subscriptions and requests that are answered in parts are a contract error
	## here; use watch_latest to stop them.
	keep_current = Upstream.keep_current

	## Like `watch`, but issues only when `v` changes after mount, never for its
	## initial value.
	watch_changes = Upstream.watch_changes

	## `watch_latest(v, plan, reaction)` issues like `watch` (at mount, and whenever `v`
	## changes to an unequal value) but keeps only the requests of the current
	## value: the latest value wins. Before it issues for a new value, every
	## awaited request it still owns from earlier ones is cancelled, whatever its
	## kind (an `Http` request is aborted, a subscription stops, a timer is
	## cleared), and follow-ups or refusals still queued for it are dropped, all
	## counted (`cancelled`, `stale`). A late answer for a superseded value never
	## reaches `reaction`, so a search box or a selected item needs no request
	## serial in its state. A `plan` that returns `[]` makes a change a pure
	## cancel.
	##
	## Supersession is this site's explicit policy; `watch` and `watch_changes` never
	## cancel what they issued. Disposal follows `watch`: subscriptions and timers
	## stop, and requests that `watch` would keep
	## are delivered to the nearest surviving ancestor. A change costs one read of
	## `v` plus work linear in the requests the site owns.
	watch_latest = Upstream.watch_latest

	## `resource(input, cfg, body)` gives `body` a signal whose value follows
	## results of the requests issued for `input`. `Worker.resource`
	## follows one answer; use this form for another value, such as a count of answers or a list built from several.
	##
	## At mount the value starts at `cfg.pending(cfg.init, a)` for the input's
	## value `a`, and `cfg.plan(a)` is issued. When `input` changes to an unequal
	## value, the site supersedes requests as `watch_latest` does, sets its value
	## to `cfg.pending(s, a)` and issues `cfg.plan(a)`, in one pass before `body`
	## reads the signal. The turn that changed the input therefore shows the
	## start of the new request, such as a loading state keeping the old answer.
	## Each result for a request the site owns sets the value to
	## `cfg.resolve(s, a, res)`, with the value `a` it was issued for.
	##
	## Readers of only this signal do no work when `pending` or `resolve`
	## returns a value equal to the previous one. To compare, the site holds
	## that previous value while they run, so they receive it shared: keep it
	## small, or build a fresh value rather than update a large one in place.
	## The value lives as long as the site's scope. Disposal drops it, stops
	## the site's scoped requests, and reparents admitted requests to the
	## nearest surviving ancestor, where writes to the retired state are
	## skipped and counted. Signals from outside enter `body` with `lift`.
	resource = Upstream.resource

	## What a resource that follows one answer holds (`Worker.resource`): whether a
	## request for the current input is in flight, and the latest answer.
	##
	## - `request` is `Pending` from the turn the input changes until its
	##   answer arrives, and `Idle` otherwise.
	## - `answer` is `Unanswered` before the first answer, `Answered(output)`
	##   once there is one, or `Failed(error)` when a request produced none.
	##   A new input keeps the previous answer, so a view can go on showing it
	##   while the next one is wanted.
	##
	## `remote.answered()` reads the latest answer as a `Try`: `?? default`
	## shows a fallback, `.map_ok(f)` picks from it, and a handler matches
	## `Ok(output)`. It keeps the answer while a newer request is pending,
	## and is `Err(NoAnswer)` before the first answer and after a failure.
	Remote(output, error) : Upstream.Remote(output, error)

	## One job of a gathered question: `Working`, `Answered(output)` or
	## `Failed(error)`.
	JobState(output, error) : Upstream.JobState(output, error)

	## What a `gather` resource holds: `jobs`, the current question's jobs in
	## input order, each shown as it settles, and `all`, the whole list as a
	## [Remote]: `Pending` while any job works, `Answered(outputs)` in input
	## order once every job has answered, `Failed(error)` (the first in
	## input order) once none works and one failed, and the previous
	## question's answer meanwhile. `working` counts the jobs that have yet
	## to answer.
	Gathered(output, error) : Upstream.Gathered(output, error)

	## `gather(ask, inputs, body)` asks `ask(input)` for each input, all at
	## once, and gives `body` a signal gathering the answers (see
	## [Gathered]): a worker task's jobs over shards of one question, an HTTP
	## request per URL, or a port call per item (`Worker.gather` adapts tasks
	## directly). An empty list is answered at once with `[]`.
	##
	## A new, unequal list stops every request of the old one and asks
	## again, as `resource` does; an equal list asks nothing. Each request
	## takes a slot of the in-flight bound, and one refused there is its
	## job's `Failed`, so split a question into no more parts than the bound
	## allows (32 by default). Disposal follows `resource`.
	gather = Upstream.gather

	## An outbox as context `ctx` sees it: what a handler posts for its
	## sender to send. `outbox` makes a local one, and `OutboxCell.outbox` gives one of
	## the store.
	##
	## It names its sender and holds no posts, so a copy of it in a state below the
	## sender loses none. A turn may post several times, and to several outboxes,
	## and all its posts are sent when it ends.
	Outbox(ctx, a) : Upstream.Outbox(ctx, a)

	## What the layer of an `outbox` holds, as `In(ctx, Signals.Posts(item))` names it.
	## Nothing in an app reads it.
	Posts(a) : Upstream.Posts(a)

	## What sends the posts of an outbox: `on_post` or `on_post_by`.
	Sender(ctx, a) : Upstream.Sender(ctx, a)

	## The sender of one outbox of the store, for `Store.sending`.
	StoreSender(st) : Upstream.StoreSender(st)

	## `outbox(sender, body)` gives `body` an outbox of its own, as `state` gives it
	## a state, and `sender` sends what is posted to it. Each mount has its own, so a
	## component or a row can keep its requests to itself. `sender` reads and writes
	## what is around the outbox. In `body` those values enter with `lift`.
	##
	## A post is sent even when the part of the view with the outbox has gone. A
	## request that part made may be answered later, and its reaction may post
	## once more: the sender then reads the last value of each state that has gone,
	## and the current value of all others. Only what a late post asks for that is
	## stopped with its part, such as a timer, isn't asked for any more.
	##
	## ```
	## Signals.outbox(
	## 	Signals.on_post_by(draft.signal(), |text, _| [save(text)], draft.on_result(saved)),
	## 	|saving| SignalsUi.button(Signals.const("Save"), { on_press: saving.post({}) }),
	## )
	## ```
	outbox = Upstream.outbox

	## An outbox of the store: post with `cells.saving.post(item)`, a [Write] in the
	## list that a decision returns, next to the writes that change the cells.
	OutboxCell(st, a) : Upstream.OutboxCell(st, a)

	## The description of an outbox of the store, a field of the record that its
	## cells are described with:
	##
	## ```
	## { draft: Signals.cell(""), saving: Signals.outbox_cell({}) }.Signals.Cells
	## ```
	##
	## Its sender goes in the list of `Store.sending`. A group's reset doesn't take a
	## post back.
	outbox_cell = Upstream.outbox_cell

	## `on_post(plan, reaction)` sends the posts of the outbox that it is given to
	## (`outbox`, `Store.sending`): at the end of a turn that posted, it issues
	## `plan(item)` for each post, in the order in which they were made, and each
	## result reaches `reaction` with the item it was posted with. Nothing is ever
	## cancelled for a later post. When a local outbox goes away, a post of that turn
	## is still sent, and a request follows the rule of `watch` (an HTTP request is
	## delivered to the nearest surviving ancestor).
	##
	## When as many requests are in flight as the app may have, the request waits
	## and is sent as soon as another is answered, in the order of the posts. It
	## never fails with `Refused` for that. A subscription doesn't wait.
	##
	## All posts of a turn are sent in the order in which they were made, whichever
	## outbox they went to. The place of an outbox in the view, or of its sender in
	## the list of the store, says nothing. A post made by `reaction` is sent at the end
	## of that turn.
	##
	## Use it for a request the user's action asks for: a save, an add, a
	## write to a store.
	on_post = Upstream.on_post

	## `on_post` whose plan is also given a reading, taken only when a post is sent.
	## The site and its requests keep the small item, not the reading; the reaction
	## receives that same posted item.
	on_post_by = Upstream.on_post_by

	## Ask the person before the window closes, while any live guard reads True.
	## This site renders nothing, takes no in-flight slot and settles once per turn.
	guard_leave = Upstream.guard_leave

	## A signal that never changes. It reads no state or cell, so it triggers no refresh.
	const = Upstream.const

	## A program that has a view and nothing else.
	program = ProgramCore.program

	## A program that declares what it reads at its start. Its view is made from that.
	program_boot = ProgramCore.program_boot

	## A program with a [Store]. The store and the view are made from the same start.
	program_store = ProgramCore.program_store
}
