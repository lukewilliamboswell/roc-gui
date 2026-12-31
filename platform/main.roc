# TODO(fmt-requires)

## A cross-platform GUI platform. An app is written with `Tea` or `Signals`,
## and either one produces the same command stream. The host applies it to one
## node tree, draws that with GPUI and passes events back to Roc.
platform ""
	requires {
		[State : st] for grants : Grants.Config,
		main : Program.Program(State)
	}
	exposes [App, Clipboard, Clock, Cmd, Color, Effect, Files, Format, Grants, Http, Image, Input, Layout, Shape, Signals, SignalsUi, Sqlite, Storage, Style, System, Tcp, Tea, TeaUi, Wire, Worker, Workspace]
	packages { engine: "https://github.com/lukewilliamboswell/roc-signals/releases/download/0.12.0-rc1/engine-owLCHocYdfCxmR9gPQ1CovP1yASHdcndf9YXpCXxHzC.tar.zst", time: "https://github.com/lukewilliamboswell/roc-time/releases/download/0.6.1/roc-time-BXJSgpnY5WHHL3ww6LnqE4M8K3uYU8p9G5bvvn2pdQAb.tar.zst" }
	provides {
		"roc_engine_ask": ask_for_host!,
		"roc_engine_collect": collect_for_host,
		"roc_engine_drop": drop_for_host,
		"roc_engine_event": event_for_host,
		"roc_engine_forget": forget_for_host,
		"roc_engine_grants": grants_for_host,
		"roc_engine_handles": handles_for_host,
		"roc_engine_init": init_for_host,
		"roc_engine_keys": keys_for_host,
		"roc_engine_prepare": prepare_for_host!,
		"roc_engine_register_grants": register_grants_for_host!,
		"roc_engine_settle": settle_for_host,
		"roc_engine_version": version_for_host,
		"roc_engine_work": work_for_host!,
	}
	hosted {
		"roc_cmd_boxed": CmdHost.boxed!,
		"roc_cmd_close_input": CmdHost.close_input!,
		"roc_cmd_kill": CmdHost.kill!,
		"roc_cmd_spawn": CmdHost.spawn!,
		"roc_folder_boxed": FolderHost.boxed!,
		"roc_grant_register_cmd": Hosted.register_cmd!,
		"roc_grant_register_http": Hosted.register_http!,
		"roc_grant_register_sqlite": Hosted.register_sqlite!,
		"roc_grant_register_tcp": Hosted.register_tcp!,
		"roc_grant_register_workers": Hosted.register_workers!,
		"roc_job_clock_monotonic": JobInputHost.clock_monotonic!,
		"roc_job_clock_now": JobInputHost.clock_now!,
		"roc_job_random_bytes": JobInputHost.random_bytes!,
		"roc_progress_report": ProgressHost.report!,
		"roc_sqlite_boxed": SqliteHost.boxed!,
		"roc_sqlite_open": SqliteHost.open!,
		"roc_sqlite_run": SqliteHost.run!,
		"roc_stream_emit": StreamHost.emit!,
		"roc_task_answer_stored": Hosted.answer_stored!,
		"roc_task_append": Hosted.append!,
		"roc_task_append_file": Hosted.append_file!,
		"roc_task_asset": Hosted.asset!,
		"roc_task_digest": Hosted.digest!,
		"roc_task_finish": Hosted.finish!,
		"roc_task_mime": Hosted.mime!,
		"roc_task_mint": Hosted.mint!,
		"roc_task_open": Hosted.open!,
		"roc_task_read": Hosted.read!,
		"roc_task_read_bytes": Hosted.read_bytes!,
		"roc_task_remove_stored": Hosted.remove_stored!,
		"roc_task_size": Hosted.size!,
		"roc_task_store": Hosted.store!,
		"roc_task_stored": Hosted.stored!,
		"roc_tcp_boxed": TcpHost.boxed!,
		"roc_tcp_close": TcpHost.close!,
		"roc_wait_cmd_line": CmdHost.line!,
		"roc_wait_cmd_output": CmdHost.output!,
		"roc_wait_cmd_read": CmdHost.read!,
		"roc_wait_cmd_wait": CmdHost.wait!,
		"roc_wait_cmd_write": CmdHost.write!,
		"roc_wait_folder_entries": FolderHost.entries!,
		"roc_wait_folder_more": FolderHost.more!,
		"roc_wait_folder_open": FolderHost.open!,
		"roc_wait_look_again": WaitHost.look_again!,
		"roc_wait_read": WaitHost.read!,
		"roc_wait_sleep": WaitHost.sleep!,
		"roc_wait_stored": WaitHost.stored!,
		"roc_wait_tcp_connect": TcpHost.connect!,
		"roc_wait_tcp_line": TcpHost.line!,
		"roc_wait_tcp_read": TcpHost.read!,
		"roc_wait_tcp_write": TcpHost.write!,
	}
	targets: {
		inputs_dir: "targets/",
		x64glibc: { inputs: ["crt1.o", "libhost.a", app, "libxkbcommon.so", "libunwind.a", "libc_nonshared.a", "libm.so", "libc.so"] },
		arm64mac: { inputs: ["libhost.a", app, "macos-sysroot/System/Library/Frameworks/AppKit.framework/AppKit.tbd", "macos-sysroot/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices.tbd", "macos-sysroot/System/Library/Frameworks/AudioToolbox.framework/AudioToolbox.tbd", "macos-sysroot/System/Library/Frameworks/Carbon.framework/Carbon.tbd", "macos-sysroot/System/Library/Frameworks/CoreAudio.framework/CoreAudio.tbd", "macos-sysroot/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation.tbd", "macos-sysroot/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics.tbd", "macos-sysroot/System/Library/Frameworks/CoreMedia.framework/CoreMedia.tbd", "macos-sysroot/System/Library/Frameworks/CoreServices.framework/CoreServices.tbd", "macos-sysroot/System/Library/Frameworks/CoreText.framework/CoreText.tbd", "macos-sysroot/System/Library/Frameworks/CoreVideo.framework/CoreVideo.tbd", "macos-sysroot/System/Library/Frameworks/Foundation.framework/Foundation.tbd", "macos-sysroot/System/Library/Frameworks/IOKit.framework/IOKit.tbd", "macos-sysroot/System/Library/Frameworks/IOSurface.framework/IOSurface.tbd", "macos-sysroot/System/Library/Frameworks/Metal.framework/Metal.tbd", "macos-sysroot/System/Library/Frameworks/QuartzCore.framework/QuartzCore.tbd", "macos-sysroot/System/Library/Frameworks/ScreenCaptureKit.framework/ScreenCaptureKit.tbd", "macos-sysroot/System/Library/Frameworks/Security.framework/Security.tbd", "macos-sysroot/System/Library/Frameworks/SystemConfiguration.framework/SystemConfiguration.tbd", "macos-sysroot/System/Library/Frameworks/UniformTypeIdentifiers.framework/UniformTypeIdentifiers.tbd", "macos-sysroot/System/Library/Frameworks/UserNotifications.framework/UserNotifications.tbd", "macos-sysroot/usr/lib/libSystem.tbd", "macos-sysroot/usr/lib/libobjc.tbd", "macos-sysroot/usr/lib/libc++.tbd"] },
		x64mingw: { inputs: ["crt2.obj", "libhost.a", "roc-gui.res", app, "api-ms-win-crt-conio-l1-1-0.lib", "api-ms-win-crt-convert-l1-1-0.lib", "api-ms-win-crt-environment-l1-1-0.lib", "api-ms-win-crt-filesystem-l1-1-0.lib", "api-ms-win-crt-heap-l1-1-0.lib", "api-ms-win-crt-locale-l1-1-0.lib", "api-ms-win-crt-math-l1-1-0.lib", "api-ms-win-crt-multibyte-l1-1-0.lib", "api-ms-win-crt-private-l1-1-0.lib", "api-ms-win-crt-process-l1-1-0.lib", "api-ms-win-crt-runtime-l1-1-0.lib", "api-ms-win-crt-stdio-l1-1-0.lib", "api-ms-win-crt-string-l1-1-0.lib", "api-ms-win-crt-time-l1-1-0.lib", "api-ms-win-crt-utility-l1-1-0.lib", "compiler_rt.lib", "libmingw32.lib", "ubsan_rt.lib", "unwind.lib", "zigc.lib", "windows-imports.lib"] },
		wasm32: {
			inputs: ["libwebapp.a", app],
			exports: ["app_reserve", "app_output", "app_output_length", "app_take_log", "app_fault", "app_fault_length", "app_version", "app_declarations", "app_grants", "app_mount", "app_event", "app_handles", "app_collect", "app_settle", "app_grant_table", "app_freed", "app_work", "app_failure"],
		},
	}

import App
import Clipboard
import Clock
import Cmd
import CmdHost
import Color
import Effect
import Effects
import Files
import Format
import FolderHost
import GrantHost
import Grants
import Hosted
import Http
import Image
import Input
import JobInputHost
import Layout
import Program
import ProgressHost
import Shape
import Signals
import SignalsUi
import Sqlite
import SqliteHost
import Storage
import StreamHost
import Style
import System
import Tcp
import TcpHost
import Tea
import TeaUi
import WaitHost
import Wire
import Worker
import WorkerRuntime
import Workspace

## One host call's result: the state (owned by the host until the next call),
## this turn's command bytes and the instance's work record (both owned
## by the host and passed back into the next call for reuse).
Step : { cmds : List(U8), state : Handle, work : List(U8) }

## The opaque runtime state the host passes back to Roc without reading it.
Handle : Box(State)

## The wire protocol version the engine speaks (Appendix B of
## https://github.com/lukewilliamboswell/roc-signals/blob/0.12.0-rc1/design.md).
version_for_host : () -> U32
version_for_host = || Program.driver(main).version

## Declarations the host reads before mount: local and session storage keys,
## media queries, time-zone span, environment variable names, the startup profile
## and the application's identifier.
keys_for_host : () -> List(U8)
keys_for_host = || {
	declarations = (Program.driver(main).keys)()
	# A worker catalogue is a property of the program. Its empty marker
	# makes a missing grant observable before the first job is requested.
	with_workers = if (Program.workers(main).is_empty()) declarations else declarations.concat([15, 0, 0, 0, 0])
	id = Program.id(main).to_utf8()
	# An identifier has fewer than 256 bytes.
	if (id.is_empty()) with_workers else with_workers.concat([16, id.len().to_u8_wrap(), 0, 0, 0]).concat(id)
}

## Parse the authority before evaluating the program or registering services.
grants_for_host : () -> List(U8)
grants_for_host = || match GrantHost.seal(grants) {
	Ok(bytes) => [0].concat(bytes)
	Err(problem) => [1].concat(GrantHost.explain(problem).to_utf8())
}

## Register the services named by a configuration the host has sealed.
register_grants_for_host! : () => {}
register_grants_for_host! = || GrantHost.register!(grants)

## Mount with the boot bytes the host read for those declarations.
init_for_host : List(U8) -> Step
init_for_host = |boot| (Program.host(main).init)(boot)

## Route an event (node id, handler number, payload bytes) through one
## turn, reusing the previous call's command and work buffers.
event_for_host : Handle, List(U8), List(U8), U32, U32, List(U8) -> Step
event_for_host = |boxed, buf, wbuf, node, handler, payload| (Program.host(main).event)(boxed, buf, wbuf, node, handler, payload)

## Route an event that brings handles through one turn. The staged handles
## move into the runtime with the call.
handles_for_host : Handle, List(U8), List(U8), U32, U32, List(U8), List(Box(U64)) -> Step
handles_for_host = |boxed, buf, wbuf, node, handler, record, blobs| (Program.host(main).handles)(boxed, buf, wbuf, node, handler, record, blobs)

## Run the handler of the answer to request `id` in a turn that it shares with the
## answers before it and after it. The staged handles move into the runtime with
## the call. The host calls `settle_for_host` before any other entry.
collect_for_host : Handle, U64, List(U8), List(Box(U64)) -> Handle
collect_for_host = |boxed, id, record, handles| (Program.host(main).collect)(boxed, id, record, handles)

## End the shared turn: refresh what its answers wrote, once, and hand over
## their commands as one batch.
settle_for_host : Handle, List(U8), List(U8) -> Step
settle_for_host = |boxed, buf, wbuf| (Program.host(main).settle)(boxed, buf, wbuf)

## A worker instance's job
## (see `docs/architecture-services.adoc#workers`): run the task named in the payload
## (`name:str input:rest`) with the handles the host minted for the job's
## files, which move into Roc with the call, and return its answer,
## `n:u32 (token:u64)* output:rest`. The engine gets the platform's hosted
## effects with the call (`Effects.job`), and the job's files and builders
## carry them. A worker instance never mounts.
work_for_host! : List(U8), List(Box(U64)) => List(U8)
work_for_host! = |payload, handles| WorkerRuntime.work!(Program.workers(main), Effects.job, payload, handles)

## A worker instance's preparation (see `docs/architecture-services.adoc#workers`): run the preparation named in
## `prep:str init:rest` with the handles of its files and return the state
## the instance keeps, which the host owns until a job runs a task on it or
## the instance forgets it, and whether it is only the preparation's error.
prepare_for_host! : List(U8), List(Box(U64)) => { failed : Bool, held : Box(WorkerRuntime.Kept) }
prepare_for_host! = |payload, handles| {
	kept = WorkerRuntime.work_prepare!(Program.workers(main), Effects.job, payload, handles)
	{ failed: kept.failed(), held: Box.box(kept) }
}

## A job of a preparation's task
## on the held state; the state moves in and back out with the job's answer.
ask_for_host! : Box(WorkerRuntime.Kept), List(U8), List(Box(U64)) => { held : Box(WorkerRuntime.Kept), out : List(U8) }
ask_for_host! = |boxed, payload, handles| {
	state = Box.unbox(boxed)
	out = WorkerRuntime.work_ask!(state, payload, handles)
	{ held: Box.box(state), out }
}

## Let go of the held state: the instance evicts it or prepares another.
forget_for_host : Box(WorkerRuntime.Kept) -> {}
forget_for_host = |_boxed| {}

## Teardown: the state and both buffers are released with the call.
drop_for_host : Handle, List(U8), List(U8) -> {}
drop_for_host = |_boxed, _buf, _wbuf| {}
