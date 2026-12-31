app [grants, main] { pf: platform "../../platform/main.roc" }

import pf.App
import pf.Files
import pf.Format
import pf.Grants
import pf.Http
import pf.Input
import pf.Style
import pf.Tea
import pf.TeaUi as Ui
import pf.Worker
import Look
import Replies

## The one server that this workbench reaches. To work on another, write its
## origin here.
origin : Str
origin = "http://localhost:8080"

grants : Grants.Config
grants = Grants.use([Grants.http({ origins: [origin] }), Grants.workers])

Header : { id : U64, name : Str, value : Str }

Draft : { method : Str, path : Str, headers : List(Header), body : Str }

Reply : { status : U16, headers : List((Str, Str)), size : U64, type : Str, body : [Reading, Read(Replies.Body), Unread(Str)] }

Outcome : [Waiting, Stopped, Answered(U16), Failed]

Model : {
	region : Format.Region,
	draft : Draft,
	next_id : U64,
	wait : Str,
	state : [Idle, Sending, NoReply(Str)],
	reply : [NoAnswer, Answer(Reply)],
	page : Str,
	is_raw : Bool,

	## Oldest first. The page shows the newest first.
	history : List({ draft : Draft, outcome : Outcome }),
	window : Input.Window,
	split : Input.Resize,
}

Msg : [
	Method(Str),
	Path(Str),
	AddHeader,
	Name(U64, Str),
	Value(U64, Str),
	DropHeader(U64),
	Body(Str),
	Wait(Str),
	Send,
	Stop,
	Got(Try(Http.Response, Http.HttpFailure)),
	ReadBody(Try(Replies.Body, Worker.Error(Str))),
	Page(Str),
	Raw(Bool),
	Again(U64),
	Clear,
	Window(Input.Window),
	Split(Input.Resize),
	ToPath,
]

main : Tea.Program(Model, Msg)
main = Tea.program_boot({}, { init, update, view, subscriptions: |_| Tea.no_sub() }).with_workers([Replies.read.registration()])

init : App.Boot -> (Model, Tea.Cmd(Msg))
init = |boot| (
	{
		region: boot.region,
		draft: { method: "GET", path: "/", headers: [], body: "" },
		next_id: 0,
		wait: "30",
		state: Idle,
		reply: NoAnswer,
		page: "body",
		is_raw: Bool.False,
		history: [],
		window: first_rows,
		split: { size: 400, collapsed: Bool.False },
	},
	Tea.focus("path"),
)

first_rows : Input.Window
first_rows = { start: 0, count: 30 }

methods : List(Str)
methods = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"]

method_of : Str -> Http.Method
method_of = |word| match word {
	"POST" => "POST"
	"PUT" => "PUT"
	"PATCH" => "PATCH"
	"DELETE" => "DELETE"
	"HEAD" => "HEAD"
	"OPTIONS" => "OPTIONS"
	_ => "GET"
}

has_body : Str -> Bool
has_body = |method| !(["GET", "HEAD"].contains(method))

update : Model, Msg -> (Model, Tea.Cmd(Msg))
update = |model, msg| {
	draft = model.draft
	drafted = |now| ({ ..model, draft: now }, Tea.none())
	changed = |id, change| drafted({ ..draft, headers: draft.headers.map(|header| if (header.id == id) change(header) else header) })
	match msg {
		Method(method) => drafted({ ..draft, method })
		Path(path) => drafted({ ..draft, path })
		AddHeader => (
			{ ..model, next_id: model.next_id + 1, draft: { ..draft, headers: draft.headers.append({ id: model.next_id, name: "", value: "" }) } },
			Tea.focus("name ${model.next_id.to_str()}"),
		)
		Name(id, name) => changed(id, |header| { ..header, name })
		Value(id, value) => changed(id, |header| { ..header, value })
		DropHeader(id) => drafted({ ..draft, headers: draft.headers.drop_if(|header| header.id == id) })
		Body(body) => drafted({ ..draft, body })
		Wait(wait) => ({ ..model, wait }, Tea.none())
		Send => send(model)
		Stop => if (model.state == Sending) (settled({ ..model, state: Idle }, Stopped), Tea.cancel("send")) else (model, Tea.none())
		Got(Ok({ status, headers, body: file })) => {
			type = Replies.header(headers, "content-type")
			next = settled({ ..model, state: Idle, reply: Answer({ status, headers, size: file.size(), type, body: Reading }) }, Answered(status))
			(next, Tea.latest("read", Replies.read.ask({ file, is_json: type.contains("json") }), |answer| ReadBody(answer)))
		}
		Got(Err(problem)) => (settled({ ..model, state: NoReply(Replies.failure(problem, origin)), reply: NoAnswer }, Failed), Tea.cancel("read"))
		ReadBody(answer) => match model.reply {
			Answer(reply) => {
				body = match answer {
					Ok(read) => Read(read)
					Err(Failed(words)) => Unread(words)
					Err(_) => Unread("The body could not be read.")
				}
				({ ..model, reply: Answer({ ..reply, body }) }, Tea.none())
			}
			NoAnswer => (model, Tea.none())
		}
		Page(page) => ({ ..model, page }, Tea.none())
		Raw(is_raw) => ({ ..model, is_raw }, Tea.none())
		Again(at) => match model.history.get(at) {
			Ok(entry) => ({ ..model, draft: entry.draft }, Tea.focus("path"))
			Err(_) => (model, Tea.none())
		}
		Clear => ({ ..model, history: [], window: first_rows, state: if (model.state == Sending) Idle else model.state }, Tea.cancel("send"))
		Window(window) => ({ ..model, window }, Tea.none())
		Split(split) => ({ ..model, split }, Tea.none())
		ToPath => (model, Tea.batch([Tea.focus("path"), Tea.select_text("path")]))
	}
}

## A new request takes the place of one that waits.
send : Model -> (Model, Tea.Cmd(Msg))
send = |before| {
	model = if (before.state == Sending) settled(before, Stopped) else before
	draft = model.draft
	if draft.path.starts_with("/") {
		request = Http.http({
			url: origin.concat(draft.path),
			method: method_of(draft.method),
			headers: draft.headers.keep_if(|header| !header.name.trim().is_empty()).map(|header| (header.name.trim(), header.value)),
			body: if (has_body(draft.method)) draft.body else "",
			timeout: match model.wait {
				"5" => Ms(5_000)
				"30" => Ms(30_000)
				_ => Unlimited
			},
		})
		(
			{ ..model, state: Sending, history: model.history.append({ draft, outcome: Waiting }) },
			Tea.latest("send", request, |answer| Got(answer)),
		)
	} else {
		({ ..model, state: NoReply("A path starts with a slash, such as /health.") }, Tea.focus("path"))
	}
}

## Say in the history what became of the newest request.
settled : Model, Outcome -> Model
settled = |model, outcome| {
	last = if (model.history.is_empty()) 0 else model.history.len() - 1
	match model.history.get(last) {
		Ok(entry) => { ..model, history: model.history.set(last, { ..entry, outcome }) ?? model.history }
		Err(_) => model
	}
}

view : Model -> Tea.View(Msg)
view = |model|
	Ui.window(
		{ title: "HTTP Workbench", width: 1140, height: 720, style: { gap: 0 } },
		[
			address(model),
			Ui.row(
				{ style: { gap: 0, grow: Bool.True, align: Stretch } },
				[
					history_pane(model),
					Ui.split(
						{ label: "Request and answer", size: model.split.size, min: 260, max: 700, collapsed: model.split.collapsed, on_resize: |now| Split(now), style: { grow: Bool.True } },
						request_pane(model),
						reply_pane(model),
					),
				],
			),
			Ui.shortcut([Input.primary("Enter")], Send),
			Ui.shortcut([Input.plain("Escape")], Stop),
			Ui.shortcut([Input.primary("l")], ToPath),
		],
	)

address : Model -> Tea.View(Msg)
address = |model|
	Ui.row(
		{ label: "Address", style: { padding: 10, align: Center, bg: Look.side, border_bottom: Px(1), border_color: Look.line } },
		[
			Ui.select(model.draft.method, { label: "Method", options: methods.map(|word| { value: word, label: word }), on_change: |now| Method(now), style: { width: Px(110) } }),
			Ui.text(origin, { tooltip: "This workbench may reach this server and no other.", style: { fg: Look.quiet } }),
			Ui.text_field(model.draft.path, { label: "Path", placeholder: "/path?and=query", on_input: |now| Path(now), on_submit: Handled(Send), ref: "path", style: { grow: Bool.True, font_face: Monospace } }),
			Ui.select(model.wait, { label: "Wait at most", options: [{ value: "5", label: "5 seconds" }, { value: "30", label: "30 seconds" }, { value: "", label: "No limit" }], on_change: |now| Wait(now), tooltip: "How long to wait for the answer", style: { width: Px(130) } }),
			if (model.state == Sending) Ui.button("Stop", { on_press: Stop, tooltip: "Escape", style: { width: Px(76), justify: Center } }) else Ui.button("Send", { on_press: Send, tooltip: "Ctrl+Enter", style: { width: Px(76), justify: Center } }),
		],
	)

history_pane : Model -> Tea.View(Msg)
history_pane = |model| {
	count = model.history.len()
	Ui.column(
		{ label: "History", style: { width: Px(230), gap: 0, bg: Look.side, border_right: Px(1), border_color: Look.line } },
		[
			Ui.row(
				{ style: { padding: 8, padding_left: Px(14), align: Center } },
				[Ui.text("History", { style: Look.heading }), Ui.spacer(), Ui.button("Clear", { on_press: Clear, enabled: count > 0, label: "Clear the history" })],
			),
			if count == 0 {
				Ui.text("What you send is listed here until you close the window.", { style: { ..Look.note, padding: 14 } })
			} else {
				Ui.list(
					{ label: "Requests", page: Page({ start: model.window.start.min(count), count }), on_window: Handled(|now| Window(now)), row_height: 36, style: { grow: Bool.True, gap: 0, padding: 6 } },
					List.repeat({}, model.window.count.min(count - model.window.start.min(count))).map_with_index(|_, index| past(model, count - 1 - model.window.start - index)),
				)
			},
		],
	)
}

past : Model, U64 -> Tea.View(Msg)
past = |model, at| match model.history.get(at) {
	Err(_) => Tea.fragment([])
	Ok({ draft, outcome }) => {
		(word, color) = match outcome {
			Waiting => ("…", Look.quiet)
			Stopped => ("stopped", Look.quiet)
			Failed => ("failed", Look.bad)
			Answered(status) => (status.to_str(), status_color(status))
		}
		Ui.content_button(
			{ on_press: Again(at), label: "${draft.method} ${draft.path}, ${word}", tooltip: "Use this request again", key: Key(at.to_str()), style: Look.pick(Bool.False) },
			[
				Ui.text(draft.method, { style: { ..Look.note, width: Px(50) } }),
				Ui.text(draft.path, { style: { grow: Bool.True, width: Px(0), text_overflow: Ellipsis } }),
				Ui.text(word, { style: { fg: color, font_size: 13 } }),
			],
		)
	}
}

status_color : U16 -> _
status_color = |status| if (status < 300) Look.good else if (status < 400) Look.quiet else Look.bad

request_pane : Model -> Tea.View(Msg)
request_pane = |model|
	Ui.column(
		{ label: "Request", style: { padding: 14, gap: 10, grow: Bool.True, width: Fill, height: Fill } },
		[
			Ui.row({ style: { align: Center } }, [Ui.text("Headers", { style: Look.heading }), Ui.spacer(), Ui.button("Add a header", { on_press: AddHeader })]),
			if (model.draft.headers.is_empty()) Ui.text("None but those that every request has.", { style: Look.note }) else
				Ui.column(
					{ style: { gap: 6 } },
					model.draft.headers.map_with_index(
						|header, index| {
							number = (index + 1).to_str()
							Ui.row(
								{ key: Key(header.id.to_str()), style: { gap: 6, align: Center } },
								[
									Ui.text_field(header.name, { label: "Name of header ${number}", placeholder: "Name", on_input: |now| Name(header.id, now), ref: "name ${header.id.to_str()}", style: { grow: Bool.True, width: Px(0) } }),
									Ui.text_field(header.value, { label: "Value of header ${number}", placeholder: "Value", on_input: |now| Value(header.id, now), style: { grow: Bool.True, width: Px(0) } }),
									Ui.button("Remove", { on_press: DropHeader(header.id), label: "Remove header ${number}" }),
								],
							)
						},
					),
				),
			Ui.text("Body", { style: Look.heading }),
			if (has_body(model.draft.method)) Ui.text_area(model.draft.body, { label: "Body to send", on_input: |now| Body(now), style: code }) else Ui.text("A ${model.draft.method} request has no body.", { style: Look.note }),
		],
	)

code : Style.Style
code = { grow: Bool.True, font_face: Monospace, font_size: 13 }

reply_pane : Model -> Tea.View(Msg)
reply_pane = |model|
	Ui.column(
		{ label: "Answer", style: { padding: 14, gap: 10, grow: Bool.True, width: Fill, height: Fill } },
		match (model.state, model.reply) {
			(NoReply(words), _) => [Ui.text("No answer", { style: Look.heading }), Ui.text(words, { style: { fg: Look.bad } })]
			(Sending, NoAnswer) => [Ui.text("Waiting for the answer…", { style: { fg: Look.quiet } })]
			(Idle, NoAnswer) => [Ui.text("Send a request to see the answer.", { style: { fg: Look.quiet } })]
			(state, Answer(reply)) => [
				Ui.row(
					{ label: "Status", style: { align: Center, gap: 10 } },
					[
						Ui.text("${reply.status.to_str()} ${Replies.reason(reply.status)}".trim(), { style: { ..Look.title, fg: status_color(reply.status) } }),
						Ui.text(Format.bytes(reply.size, model.region), { style: { fg: Look.quiet } }),
						Ui.text(reply.type, { style: { fg: Look.quiet } }),
						if (state == Sending) Ui.text("Waiting for the next…", { style: { fg: Look.quiet } }) else Tea.fragment([]),
					],
				),
				Ui.tabs(model.page, { label: "Parts of the answer", tabs: [{ value: "body", label: "Body" }, { value: "headers", label: "Headers (${reply.headers.len().to_str()})" }], on_change: |now| Page(now) }),
			].concat(
				if (model.page == "headers") [headers_view(reply.headers)] else body_view(model, reply),
			)
		},
	)

headers_view : List((Str, Str)) -> Tea.View(Msg)
headers_view = |headers|
	Ui.scroll(
		{ label: "Headers", style: { grow: Bool.True, gap: 6 } },
		headers.map(
			|(name, value)| Ui.row(
				{ label: name, style: { gap: 12 } },
				[Ui.text(name, { style: { width: Px(170), fg: Look.quiet } }), Ui.text(value, { style: { grow: Bool.True, width: Px(0) } })],
			),
		),
	)

body_view : Model, Reply -> List(Tea.View(Msg))
body_view = |model, reply| match reply.body {
	Reading => [Ui.text("Reading…", { style: { fg: Look.quiet } })]
	Unread(words) => [Ui.text(words, { style: { fg: Look.bad } })]
	Read(NotText) => [Ui.text("The body is not text.", { style: { fg: Look.quiet } })]
	Read(Text({ raw: "", .. })) => [Ui.text("The body is empty.", { style: { fg: Look.quiet } })]
	Read(Text({ raw, laid_out, is_whole })) => [
		if (raw == laid_out) Tea.fragment([]) else Ui.checkbox("As it came", { checked: model.is_raw, on_change: |now| Raw(now) }),
		Ui.text_area(if (model.is_raw) raw else laid_out, { label: "Body of the answer", on_input: |_| Raw(model.is_raw), read_only: Bool.True, style: code }),
		if (is_whole) Tea.fragment([]) else Ui.text("Only the first ${Format.bytes(Replies.most, model.region)} are shown.", { style: Look.note }),
	]
}
