import engine.Engine
import engine.EngineHost
import Clock
import Effect
import IdIndex
import ServiceWire

## Protocol 28 command-stream remapper for embedding a `roc-signals` instance
## as a self-contained island inside a parent (e.g. TEA) runtime.
##
## Every Protocol 28 command emitted by the child instance has its root parent
## (`0`) redirected to `parent_node_id` and its local ID namespaces shifted by
## `node_offset`, `template_offset`, `ref_offset`, and `req_offset`.
##
## Template hole tables from `TEMPLATE` (opcode 7) are retained in `State`
## across turns because `INST` (opcode 1) omits hole kinds on the wire.
## `INST` hole-kind-5 reference bindings are tracked in `State` so `REF`
## (opcode 18) accurately distinguishes template ref bindings (`ref_offset`)
## from element node IDs (`node_offset`) even when the two offsets differ.
StreamRemap := [].{

	## Namespace offsets for one embedded `roc-signals` island.
	Offsets := {
		parent_node_id : U32,
		node_offset : U32,
		template_offset : U32,
		ref_offset : U32,
		req_offset : U64,
		emit_cmd_kind : [None, Intercept(U16)] ?? None,
	}

	## Alias for [Offsets].
	Config : Offsets

	## Cross-turn remapper state owned alongside one child `EngineHost.App`.
	State := {
		templates : Dict(U32, List(U8)),
		bound_refs : Dict(U32, {}),
		guard_on : Bool,
		open : Open,
	}

	## What the host still does for the child, by the child's own numbers: its
	## requests, the tickets of requests that wait to be sent, and its deferred
	## task. A turn changes only the entries that it names.
	Open : {
		requests : IdIndex({}),
		tickets : IdIndex({}),
		deferred : [None, Some(U64)],
	}

	## One remapped turn: updated state, host-ready Protocol 28 batch bytes,
	## and any intercepted `SERVICE_CMD` payloads emitted toward the parent.
	##
	## The bytes are for joining with the parent's: a page transition, which ends
	## the child's batch, comes first, straight after the flags.
	RemapResult : {
		state : State,
		bytes : List(U8),
		emitted : List(List(U8)),
	}

	## Wire decoding or invariant failure while remapping a command stream.
	RemapError : [
		BadBatchFlags(U8),
		Truncated(U64),
		UnknownOpcode(U8),
		UnknownTemplate(U32),
		UnknownTemplateNode(U8),
		UnknownHoleKind(U8),
		BadPresenceTag(U8),
		TemplateLengthMismatch,
	]

	## Initial empty remapper state before mounting a child island.
	empty : () -> State
	empty = || State.{ templates: Dict.empty(), bound_refs: Dict.empty(), guard_on: Bool.False, open: { requests: IdIndex.empty(), tickets: IdIndex.empty(), deferred: None } }

	## Alias for [empty].
	init : () -> State
	init = empty

	## Whether the child island wants a leave guard. Its own `GUARD` commands are left out.
	is_guarded : State -> Bool
	is_guarded = |State.({ guard_on, .. })| guard_on

	## Note an answer that the child gets. The last one closes its request.
	answered : State, U64, List(U8) -> State
	answered = |state, id, record|
		if (record.get(1) == Ok(0)) state else { ..state, open: { ..state.open, requests: state.open.requests.remove(id) } }

	## Note that the host ran the child's deferred task.
	ran_deferred : State -> State
	ran_deferred = |state| { ..state, open: { ..state.open, deferred: None } }

	## The commands that end all that the host still does for the child. They
	## continue a batch, so they have no flags of their own.
	closing : State, Offsets -> List(U8)
	closing = |State.({ open: { requests, tickets, deferred }, .. }), Offsets.({ req_offset, .. })| {
		cancelled = requests.keys().fold([], |out, id| ServiceWire.put_u64(out.append(14), id + req_offset))
		dropped = tickets.keys().fold(cancelled, |out, ticket| ServiceWire.put_u64(out.append(36), ticket + req_offset))
		match deferred {
			None => dropped
			Some(generation) => ServiceWire.put_u64(dropped.append(31).append(0), generation + req_offset)
		}
	}

	## Remap one Protocol 28 command batch emitted by a child `roc-signals` instance.
	remap : State, Offsets, List(U8) -> Try(RemapResult, RemapError)
	remap = |State.({ templates, bound_refs, guard_on, open }), Offsets.(offsets), batch| {
		if batch.is_empty() {
			return Ok({ state: State.{ templates, bound_refs, guard_on, open }, bytes: [], emitted: [] })
		}
		flags = read_u8(batch, 0)?
		if flags > 1 {
			return Err(BadBatchFlags(flags))
		}
		var $at = 1.U64
		var $out = List.with_capacity(batch.len()).append(flags)
		var $templates = templates
		var $bound_refs = bound_refs
		var $guard_on = guard_on
		var $requests = open.requests
		var $tickets = open.tickets
		var $deferred = open.deferred
		var $emitted = []
		var $transition = []

		remap_child = |id| id + offsets.node_offset
		remap_parent = |id| if (id == 0) offsets.parent_node_id else id + offsets.node_offset
		remap_before = |id| if (id == 0) 0 else id + offsets.node_offset
		remap_tpl = |tpl| tpl + offsets.template_offset
		remap_req = |id| id + offsets.req_offset

		while $at < batch.len() {
			op = read_u8(batch, $at)?
			$at = $at + 1
			match op {
				1 => {
					# INST node parent before tpl holes...
					raw_node = read_u32(batch, $at)?
					raw_parent = read_u32(batch, $at + 4)?
					raw_before = read_u32(batch, $at + 8)?
					raw_tpl = read_u32(batch, $at + 12)?
					$at = $at + 16
					$bound_refs = drop_ref_key($bound_refs, raw_node)
					holes = $templates.get(raw_tpl) ? |_| UnknownTemplate(raw_tpl)
					$out = ServiceWire.put_u32(
						ServiceWire.put_u32(
							ServiceWire.put_u32(
								ServiceWire.put_u32($out.append(1), remap_child(raw_node)),
								remap_parent(raw_parent),
							),
							remap_before(raw_before),
						),
						remap_tpl(raw_tpl),
					)
					for hole_kind in holes {
						match hole_kind {
							1 | 6 => {
								(next_at, next_out) = copy_str(batch, $at, $out)?
								$at = next_at
								$out = next_out
							}
							2 => {
								(next_at, next_out) = copy_presence(batch, $at, $out)?
								$at = next_at
								$out = next_out
							}
							3 => {}
							4 => {
								pid = read_u32(batch, $at)?
								$at = $at + 4
								$bound_refs = drop_ref_key($bound_refs, pid)
								$out = ServiceWire.put_u32($out, remap_child(pid))
							}
							5 => {
								rid = read_u32(batch, $at)?
								$at = $at + 4
								$bound_refs = $bound_refs.insert(rid, {})
								$out = ServiceWire.put_u32($out, rid + offsets.ref_offset)
							}
							_ => return Err(UnknownHoleKind(hole_kind))
						}
					}
				}
				2 => {
					# TEXT node hole:u8 str
					raw_node = read_u32(batch, $at)?
					hole = read_u8(batch, $at + 4)?
					(next_at, next_out) = copy_str(batch, $at + 5, ServiceWire.put_u32($out.append(2), remap_child(raw_node)).append(hole))?
					$at = next_at
					$out = next_out
				}
				3 => {
					# HATTR node hole:u8 presence
					raw_node = read_u32(batch, $at)?
					hole = read_u8(batch, $at + 4)?
					(next_at, next_out) = copy_presence(batch, $at + 5, ServiceWire.put_u32($out.append(3), remap_child(raw_node)).append(hole))?
					$at = next_at
					$out = next_out
				}
				4 => {
					# MOVE node before
					raw_node = read_u32(batch, $at)?
					raw_before = read_u32(batch, $at + 4)?
					$at = $at + 8
					$out = ServiceWire.put_u32(ServiceWire.put_u32($out.append(4), remap_child(raw_node)), remap_before(raw_before))
				}
				5 => {
					# REMOVE node
					raw_node = read_u32(batch, $at)?
					$at = $at + 4
					$out = ServiceWire.put_u32($out.append(5), remap_child(raw_node))
				}
				6 => {
					# CLEAR parent site
					raw_parent = read_u32(batch, $at)?
					raw_site = read_u32(batch, $at + 4)?
					$at = $at + 8
					$out = ServiceWire.put_u32(ServiceWire.put_u32($out.append(6), remap_parent(raw_parent)), remap_tpl(raw_site))
				}
				7 => {
					# TEMPLATE tpl len bytes
					raw_tpl = read_u32(batch, $at)?
					len = read_u32(batch, $at + 4)?.to_u64()
					payload_start = $at + 8
					if payload_start > batch.len() or len > batch.len() - payload_start {
						return Err(Truncated($at))
					}
					payload = batch.sublist({ start: payload_start, len })
					holes = parse_template_holes(payload)?
					$templates = $templates.insert(raw_tpl, holes)
					$at = payload_start + len
					$out = ServiceWire.put_u32(ServiceWire.put_u32($out.append(7), remap_tpl(raw_tpl)), len.to_u32_wrap()).concat(payload)
				}
				8 => {
					# ELEM node parent before expanded_name container:u8
					raw_node = read_u32(batch, $at)?
					raw_parent = read_u32(batch, $at + 4)?
					raw_before = read_u32(batch, $at + 8)?
					$bound_refs = drop_ref_key($bound_refs, raw_node)
					head = ServiceWire.put_u32(
						ServiceWire.put_u32(
							ServiceWire.put_u32($out.append(8), remap_child(raw_node)),
							remap_parent(raw_parent),
						),
						remap_before(raw_before),
					)
					(after_name, out_name) = copy_expanded_name(batch, $at + 12, head)?
					container = read_u8(batch, after_name)?
					$at = after_name + 1
					$out = out_name.append(container)
				}
				9 => {
					# ATTR node expanded_name presence
					raw_node = read_u32(batch, $at)?
					head = ServiceWire.put_u32($out.append(9), remap_parent(raw_node))
					(after_name, out_name) = copy_expanded_name(batch, $at + 4, head)?
					(after_val, out_val) = copy_presence(batch, after_name, out_name)?
					$at = after_val
					$out = out_val
				}
				10 => {
					# TEXTNODE node parent before text:str
					raw_node = read_u32(batch, $at)?
					raw_parent = read_u32(batch, $at + 4)?
					raw_before = read_u32(batch, $at + 8)?
					$bound_refs = drop_ref_key($bound_refs, raw_node)
					head = ServiceWire.put_u32(
						ServiceWire.put_u32(
							ServiceWire.put_u32($out.append(10), remap_child(raw_node)),
							remap_parent(raw_parent),
						),
						remap_before(raw_before),
					)
					(next_at, next_out) = copy_str(batch, $at + 12, head)?
					$at = next_at
					$out = next_out
				}
				11 => {
					# LISTEN node handler type:str kind:u8 policies:u32
					raw_node = read_u32(batch, $at)?
					handler = read_u32(batch, $at + 4)?
					head = ServiceWire.put_u32(ServiceWire.put_u32($out.append(11), remap_parent(raw_node)), handler)
					(after_type, out_type) = copy_str(batch, $at + 8, head)?
					(after_tail, out_tail) = copy_raw(batch, after_type, 5, out_type)?
					$at = after_tail
					$out = out_tail
				}
				12 => {
					# SETTEXT node text:str
					raw_node = read_u32(batch, $at)?
					(next_at, next_out) = copy_str(batch, $at + 4, ServiceWire.put_u32($out.append(12), remap_parent(raw_node)))?
					$at = next_at
					$out = next_out
				}
				14 => {
					# CANCEL id:u64
					raw_id = read_u64(batch, $at)?
					$at = $at + 8
					$requests = $requests.remove(raw_id)
					$out = ServiceWire.put_u64($out.append(14), remap_req(raw_id))
				}
				18 => {
					# REF op:u8 id:u32 [extra]
					ref_op = read_u8(batch, $at)?
					raw_id = read_u32(batch, $at + 1)?
					remapped_id = if ($bound_refs.contains(raw_id)) raw_id + offsets.ref_offset else remap_parent(raw_id)
					head = ServiceWire.put_u32($out.append(18).append(ref_op), remapped_id)
					$at = $at + 5
					match ref_op {
						6 => {
							(next_at, next_out) = copy_raw(batch, $at, 3, head)?
							$at = next_at
							$out = next_out
						}
						7 => {
							var $cur_at = $at
							var $cur_out = head
							var $edge = 0.U8
							while $edge < 2 {
								tag = read_u8(batch, $cur_at)?
								$cur_at = $cur_at + 1
								$cur_out = $cur_out.append(tag)
								if tag == 3 {
									(a2, o2) = copy_raw(batch, $cur_at, 4, $cur_out)?
									$cur_at = a2
									$cur_out = o2
								}
								$edge = $edge + 1
							}
							(final_at, final_out) = copy_raw(batch, $cur_at, 1, $cur_out)?
							$at = final_at
							$out = final_out
						}
						_ => {
							$out = head
						}
					}
				}
				21 => {
					# PROP node prop:u8 value:str
					raw_node = read_u32(batch, $at)?
					prop = read_u8(batch, $at + 4)?
					(next_at, next_out) = copy_str(batch, $at + 5, ServiceWire.put_u32($out.append(21), remap_parent(raw_node)).append(prop))?
					$at = next_at
					$out = next_out
				}
				22 => {
					# HPROP node hole:u8 value:str
					raw_node = read_u32(batch, $at)?
					hole = read_u8(batch, $at + 4)?
					(next_at, next_out) = copy_str(batch, $at + 5, ServiceWire.put_u32($out.append(22), remap_child(raw_node)).append(hole))?
					$at = next_at
					$out = next_out
				}
				23 => {
					# RELEASE node
					raw_node = read_u32(batch, $at)?
					$at = $at + 4
					$out = ServiceWire.put_u32($out.append(23), remap_parent(raw_node))
				}
				24 => {
					# TRANSITION count:u32 str*
					count = read_u32(batch, $at)?
					var $cur_at = $at + 4
					var $cur_out = ServiceWire.put_u32([24], count)
					var $i = 0.U32
					while $i < count {
						(a2, o2) = copy_str(batch, $cur_at, $cur_out)?
						$cur_at = a2
						$cur_out = o2
						$i = $i + 1
					}
					$at = $cur_at
					$transition = $cur_out
				}
				25 => {
					# GUARD on:u8. The window has one guard for the program and all its
					# islands, so the program says it, from `is_guarded` of each.
					on = read_u8(batch, $at)?
					$at = $at + 1
					$guard_on = on != 0
				}
				26 => {
					# COMMENT node parent before data:str
					raw_node = read_u32(batch, $at)?
					raw_parent = read_u32(batch, $at + 4)?
					raw_before = read_u32(batch, $at + 8)?
					$bound_refs = drop_ref_key($bound_refs, raw_node)
					head = ServiceWire.put_u32(
						ServiceWire.put_u32(
							ServiceWire.put_u32($out.append(26), remap_child(raw_node)),
							remap_parent(raw_parent),
						),
						remap_before(raw_before),
					)
					(next_at, next_out) = copy_str(batch, $at + 12, head)?
					$at = next_at
					$out = next_out
				}
				28 => {
					# STARTUP mode:u8 entry:u32
					(next_at, next_out) = copy_raw(batch, $at, 5, $out.append(28))?
					$at = next_at
					$out = next_out
				}
				29 => {
					# STARTUP_ACK
					$out = $out.append(29)
				}
				30 => {
					# STARTUP_COMPLETE
					$out = $out.append(30)
				}
				31 => {
					# OPPORTUNITY action:u8 generation:u64
					action = read_u8(batch, $at)?
					gen = read_u64(batch, $at + 1)?
					$deferred = if (action == 0) None else Some(gen)
					$at = $at + 9
					$out = ServiceWire.put_u64($out.append(31).append(action), remap_req(gen))
				}
				32 => {
					# SERVICE_FX id:u64 kind:u16 progress_ms:u32 handles body
					raw_id = read_u64(batch, $at)?
					$requests = $requests.insert({ key: raw_id, value: {} })
					head = ServiceWire.put_u64($out.append(32), remap_req(raw_id))
					(after_meta, out_meta) = copy_raw(batch, $at + 8, 6, head)?
					(after_env, out_env) = copy_service_envelope(batch, after_meta, out_meta)?
					$at = after_env
					$out = out_env
				}
				33 => {
					# SERVICE_CMD kind:u16 handles body
					kind = read_u16(batch, $at)?
					should_intercept = match offsets.emit_cmd_kind {
						Intercept(target) => kind == target
						None => Bool.False
					}
					if should_intercept {
						(body, after_env) = read_service_body(batch, $at + 2)?
						$emitted = $emitted.append(body)
						$at = after_env
					} else {
						(after_kind, out_kind) = copy_raw(batch, $at, 2, $out.append(33))?
						(after_env, out_env) = copy_service_envelope(batch, after_kind, out_kind)?
						$at = after_env
						$out = out_env
					}
				}
				34 => {
					# SERVICE_WAIT ticket:u64 kind:u16 progress_ms:u32 handles body
					raw_ticket = read_u64(batch, $at)?
					$tickets = $tickets.insert({ key: raw_ticket, value: {} })
					head = ServiceWire.put_u64($out.append(34), remap_req(raw_ticket))
					(after_meta, out_meta) = copy_raw(batch, $at + 8, 6, head)?
					(after_env, out_env) = copy_service_envelope(batch, after_meta, out_meta)?
					$at = after_env
					$out = out_env
				}
				35 => {
					# SERVICE_SEND ticket:u64 id:u64
					raw_ticket = read_u64(batch, $at)?
					raw_id = read_u64(batch, $at + 8)?
					$tickets = $tickets.remove(raw_ticket)
					$requests = $requests.insert({ key: raw_id, value: {} })
					$at = $at + 16
					$out = ServiceWire.put_u64(ServiceWire.put_u64($out.append(35), remap_req(raw_ticket)), remap_req(raw_id))
				}
				36 => {
					# SERVICE_DROP ticket:u64
					raw_ticket = read_u64(batch, $at)?
					$at = $at + 8
					$tickets = $tickets.remove(raw_ticket)
					$out = ServiceWire.put_u64($out.append(36), remap_req(raw_ticket))
				}
				37 => {
					# NOTICE text:str
					(next_at, next_out) = copy_str(batch, $at, $out.append(37))?
					$at = next_at
					$out = next_out
				}
				38 => {
					# UNLISTEN node type:str
					raw_node = read_u32(batch, $at)?
					head = ServiceWire.put_u32($out.append(38), remap_parent(raw_node))
					(next_at, next_out) = copy_str(batch, $at + 4, head)?
					$at = next_at
					$out = next_out
				}
				_ => return Err(UnknownOpcode(op))
			}
		}

		if $transition.is_empty() != (flags == 0) {
			return Err(BadBatchFlags(flags))
		}
		final_bytes = if !$transition.is_empty() {
			[flags].concat($transition).concat($out.drop_first(1))
		} else if ($out.len() == 1 and flags == 0) [] else $out
		Ok({
			state: State.{ templates: $templates, bound_refs: $bound_refs, guard_on: $guard_on, open: { requests: $requests, tickets: $tickets, deferred: $deferred } },
			bytes: final_bytes,
			emitted: $emitted,
		})
	}

	## Reverse-route a host event's node ID back into the child island's node ID space.
	route_event_node : Offsets, U32 -> Try(U32, [OutsideIsland])
	route_event_node = |Offsets.({ parent_node_id, node_offset, .. }), host_node|
		if host_node == parent_node_id {
			Ok(0)
		} else if host_node > node_offset {
			Ok(host_node - node_offset)
		} else {
			Err(OutsideIsland)
		}

	## Reverse-route a host service answer's request ID back into the child island's request space.
	route_answer_id : Offsets, U64 -> Try(U64, [OutsideIsland])
	route_answer_id = |Offsets.({ req_offset, .. }), host_req_id|
		if host_req_id > req_offset {
			Ok(host_req_id - req_offset)
		} else {
			Err(OutsideIsland)
		}

	## The node id that a host's own records come to, such as a deferred task.
	private_node : U32
	private_node = 0xffffffff

	## Reverse-route an opportunity payload to the private node (`[255, generation:u64]`).
	route_opportunity : Offsets, List(U8) -> Try(List(U8), [NotOpportunity, OutsideIsland])
	route_opportunity = |Offsets.({ req_offset, .. }), payload| {
		if payload.len() != 9 or payload.first() != Ok(255) {
			return Err(NotOpportunity)
		}
		host_gen = ServiceWire.get_u64(payload, 1) ? |_| NotOpportunity
		if host_gen <= req_offset {
			return Err(OutsideIsland)
		}
		Ok(ServiceWire.put_u64([255], host_gen - req_offset))
	}
}

# TODO(dict-remove-retains-values)
drop_ref_key : Dict(U32, {}), U32 -> Dict(U32, {})
drop_ref_key = |refs, key| refs.update(key, |_| Err(Missing))

read_u8 : List(U8), U64 -> Try(U8, StreamRemap.RemapError)
read_u8 = |bytes, at| bytes.get(at).map_err(|_| Truncated(at))

read_u16 : List(U8), U64 -> Try(U16, StreamRemap.RemapError)
read_u16 = |bytes, at| {
	lo = read_u8(bytes, at)?
	hi = read_u8(bytes, at + 1)?
	Ok(lo.to_u16() + hi.to_u16().shl_wrap(8))
}

read_u32 : List(U8), U64 -> Try(U32, StreamRemap.RemapError)
read_u32 = |bytes, at| ServiceWire.get_u32(bytes, at).map_err(|_| Truncated(at))

read_u64 : List(U8), U64 -> Try(U64, StreamRemap.RemapError)
read_u64 = |bytes, at| ServiceWire.get_u64(bytes, at).map_err(|_| Truncated(at))

copy_raw : List(U8), U64, U64, List(U8) -> Try((U64, List(U8)), StreamRemap.RemapError)
copy_raw = |bytes, at, len, out| {
	if at > bytes.len() or len > bytes.len() - at {
		return Err(Truncated(at))
	}
	Ok((at + len, out.concat(bytes.sublist({ start: at, len }))))
}

copy_str : List(U8), U64, List(U8) -> Try((U64, List(U8)), StreamRemap.RemapError)
copy_str = |bytes, at, out| {
	len = read_u32(bytes, at)?.to_u64()
	copy_raw(bytes, at, 4 + len, out)
}

skip_str : List(U8), U64 -> Try(U64, StreamRemap.RemapError)
skip_str = |bytes, at| {
	len = read_u32(bytes, at)?.to_u64()
	start = at + 4
	if start > bytes.len() or len > bytes.len() - start {
		return Err(Truncated(at))
	}
	Ok(start + len)
}

copy_expanded_name : List(U8), U64, List(U8) -> Try((U64, List(U8)), StreamRemap.RemapError)
copy_expanded_name = |bytes, at, out| {
	ns = read_u8(bytes, at)?
	var $cur_at = at + 1
	var $cur_out = out.append(ns)
	if ns == 4 {
		(a1, o1) = copy_str(bytes, $cur_at, $cur_out)?
		$cur_at = a1
		$cur_out = o1
	}
	(a2, o2) = copy_str(bytes, $cur_at, $cur_out)?
	copy_str(bytes, a2, o2)
}

skip_expanded_name : List(U8), U64 -> Try(U64, StreamRemap.RemapError)
skip_expanded_name = |bytes, at| {
	ns = read_u8(bytes, at)?
	var $cur = at + 1
	if ns == 4 {
		$cur = skip_str(bytes, $cur)?
	}
	after_prefix = skip_str(bytes, $cur)?
	skip_str(bytes, after_prefix)
}

copy_presence : List(U8), U64, List(U8) -> Try((U64, List(U8)), StreamRemap.RemapError)
copy_presence = |bytes, at, out| {
	tag = read_u8(bytes, at)?
	match tag {
		0 => Ok((at + 1, out.append(0)))
		1 => copy_str(bytes, at + 1, out.append(1))
		_ => Err(BadPresenceTag(tag))
	}
}

copy_service_envelope : List(U8), U64, List(U8) -> Try((U64, List(U8)), StreamRemap.RemapError)
copy_service_envelope = |bytes, at, out| {
	handle_count = read_u32(bytes, at)?.to_u64()
	if at + 4 > bytes.len() or handle_count > (bytes.len() - (at + 4)) // 8 {
		return Err(Truncated(at))
	}
	handles_bytes = 4 + handle_count * 8
	(after_handles, out_handles) = copy_raw(bytes, at, handles_bytes, out)?
	copy_str(bytes, after_handles, out_handles)
}

read_service_body : List(U8), U64 -> Try((List(U8), U64), StreamRemap.RemapError)
read_service_body = |bytes, at| {
	handle_count = read_u32(bytes, at)?.to_u64()
	if at + 4 > bytes.len() or handle_count > (bytes.len() - (at + 4)) // 8 {
		return Err(Truncated(at))
	}
	body_len_at = at + 4 + handle_count * 8
	body_len = read_u32(bytes, body_len_at)?.to_u64()
	body_start = body_len_at + 4
	if body_start > bytes.len() or body_len > bytes.len() - body_start {
		return Err(Truncated(body_len_at))
	}
	Ok((bytes.sublist({ start: body_start, len: body_len }), body_start + body_len))
}

## Parse a `TEMPLATE` (opcode 7) binary payload and extract its hole kinds,
## matching `host/app/Templates.swift` byte-for-byte.
parse_template_holes : List(U8) -> Try(List(U8), StreamRemap.RemapError)
parse_template_holes = |bytes| {
	after_tree = skip_template_node(bytes, 0)?
	hole_count = read_u8(bytes, after_tree)?
	var $at = after_tree + 1
	var $holes = List.with_capacity(hole_count.to_u64())
	var $i = 0.U8
	while $i < hole_count {
		kind = read_u8(bytes, $at)?
		path_len = read_u8(bytes, $at + 1)?
		$at = $at + 2 + path_len.to_u64() * 2
		if $at > bytes.len() {
			return Err(Truncated($at))
		}
		match kind {
			1 | 4 | 5 => {}
			2 => {
				$at = skip_expanded_name(bytes, $at)?
			}
			3 => {
				# handler:u8 type:str payloadKind:u8 policies:u32
				after_type = skip_str(bytes, $at + 1)?
				if after_type + 5 > bytes.len() {
					return Err(Truncated(after_type))
				}
				$at = after_type + 5
			}
			6 => {
				_ = read_u8(bytes, $at)?
				$at = $at + 1
			}
			_ => return Err(UnknownHoleKind(kind))
		}
		$holes = $holes.append(kind)
		$i = $i + 1
	}
	if $at != bytes.len() {
		return Err(TemplateLengthMismatch)
	}
	Ok($holes)
}

skip_template_node : List(U8), U64 -> Try(U64, StreamRemap.RemapError)
skip_template_node = |bytes, at| {
	tag = read_u8(bytes, at)?
	match tag {
		1 => {
			after_name = skip_expanded_name(bytes, at + 1)?
			# container:u8
			_ = read_u8(bytes, after_name)?
			attr_count = read_u8(bytes, after_name + 1)?
			var $cur = after_name + 2
			var $a = 0.U8
			while $a < attr_count {
				after_aname = skip_expanded_name(bytes, $cur)?
				$cur = skip_str(bytes, after_aname)?
				$a = $a + 1
			}
			child_count = read_u8(bytes, $cur)?
			$cur = $cur + 1
			var $c = 0.U8
			while $c < child_count {
				$cur = skip_template_node(bytes, $cur)?
				$c = $c + 1
			}
			Ok($cur)
		}
		2 | 3 => skip_str(bytes, at + 1)
		_ => Err(UnknownTemplateNode(tag))
	}
}

# --- Test-only Protocol 28 verifier/decoder (mirrors Host.swift + Templates.swift) ---

DecodedCmd : [
	Inst({ node : U32, parent : U32, before : U32, tpl : U32, binds : List(U32), refs : List(U32) }),
	Text({ node : U32, hole : U8, text : Str }),
	HAttr({ node : U32, hole : U8, val : [Absent, Present(Str)] }),
	Move({ node : U32, before : U32 }),
	Remove(U32),
	Clear({ parent : U32, site : U32 }),
	Template({ tpl : U32, holes : List(U8) }),
	Elem({ node : U32, parent : U32, before : U32, name : Str }),
	Attr({ node : U32, name : Str, val : [Absent, Present(Str)] }),
	TextNode({ node : U32, parent : U32, before : U32, text : Str }),
	Listen({ node : U32, handler : U32, event : Str }),
	SetText({ node : U32, text : Str }),
	Cancel(U64),
	Ref({ op : U8, id : U32 }),
	Prop({ node : U32, prop : U8, val : Str }),
	HProp({ node : U32, hole : U8, val : Str }),
	Release(U32),
	Transition(List(Str)),
	Guard(Bool),
	Comment({ node : U32, parent : U32, before : U32 }),
	Startup({ mode : U8, entry : U32 }),
	StartupAck,
	StartupComplete,
	Opportunity({ action : U8, generation : U64 }),
	ServiceFx({ id : U64, kind : U16 }),
	ServiceCmd({ kind : U16, body : List(U8) }),
	ServiceWait({ ticket : U64, kind : U16 }),
	ServiceSend({ ticket : U64, id : U64 }),
	ServiceDrop(U64),
	Notice(Str),
	Unlisten({ node : U32, event : Str }),
]

decode_batch : Dict(U32, List(U8)), List(U8) -> Try((Dict(U32, List(U8)), List(DecodedCmd)), StreamRemap.RemapError)
decode_batch = |templates, batch| {
	if batch.is_empty() {
		return Ok((templates, []))
	}
	flags = read_u8(batch, 0)?
	if flags > 1 {
		return Err(BadBatchFlags(flags))
	}
	var $at = 1.U64
	var $tpls = templates
	var $cmds = []
	while $at < batch.len() {
		op = read_u8(batch, $at)?
		$at = $at + 1
		match op {
			1 => {
				node = read_u32(batch, $at)?
				parent = read_u32(batch, $at + 4)?
				before = read_u32(batch, $at + 8)?
				tpl = read_u32(batch, $at + 12)?
				$at = $at + 16
				holes = $tpls.get(tpl) ? |_| UnknownTemplate(tpl)
				var $binds = []
				var $refs = []
				for hk in holes {
					match hk {
						1 | 6 => {
							$at = skip_str(batch, $at)?
						}
						2 => {
							tag = read_u8(batch, $at)?
							$at = if (tag == 1) skip_str(batch, $at + 1)? else $at + 1
						}
						3 => {}
						4 => {
							$binds = $binds.append(read_u32(batch, $at)?)
							$at = $at + 4
						}
						5 => {
							$refs = $refs.append(read_u32(batch, $at)?)
							$at = $at + 4
						}
						_ => return Err(UnknownHoleKind(hk))
					}
				}
				$cmds = $cmds.append(Inst({ node, parent, before, tpl, binds: $binds, refs: $refs }))
			}
			2 => {
				node = read_u32(batch, $at)?
				hole = read_u8(batch, $at + 4)?
				(text, next) = read_str(batch, $at + 5)?
				$at = next
				$cmds = $cmds.append(Text({ node, hole, text }))
			}
			3 => {
				node = read_u32(batch, $at)?
				hole = read_u8(batch, $at + 4)?
				(val, next) = read_presence(batch, $at + 5)?
				$at = next
				$cmds = $cmds.append(HAttr({ node, hole, val }))
			}
			4 => {
				node = read_u32(batch, $at)?
				before = read_u32(batch, $at + 4)?
				$at = $at + 8
				$cmds = $cmds.append(Move({ node, before }))
			}
			5 => {
				$cmds = $cmds.append(Remove(read_u32(batch, $at)?))
				$at = $at + 4
			}
			6 => {
				parent = read_u32(batch, $at)?
				site = read_u32(batch, $at + 4)?
				$at = $at + 8
				$cmds = $cmds.append(Clear({ parent, site }))
			}
			7 => {
				tpl = read_u32(batch, $at)?
				len = read_u32(batch, $at + 4)?.to_u64()
				payload = batch.sublist({ start: $at + 8, len })
				holes = parse_template_holes(payload)?
				$tpls = $tpls.insert(tpl, holes)
				$at = $at + 8 + len
				$cmds = $cmds.append(Template({ tpl, holes }))
			}
			8 => {
				node = read_u32(batch, $at)?
				parent = read_u32(batch, $at + 4)?
				before = read_u32(batch, $at + 8)?
				(name, after_name) = read_expanded_local(batch, $at + 12)?
				$at = after_name + 1
				$cmds = $cmds.append(Elem({ node, parent, before, name }))
			}
			9 => {
				node = read_u32(batch, $at)?
				(name, after_name) = read_expanded_local(batch, $at + 4)?
				(val, after_val) = read_presence(batch, after_name)?
				$at = after_val
				$cmds = $cmds.append(Attr({ node, name, val }))
			}
			10 => {
				node = read_u32(batch, $at)?
				parent = read_u32(batch, $at + 4)?
				before = read_u32(batch, $at + 8)?
				(text, next) = read_str(batch, $at + 12)?
				$at = next
				$cmds = $cmds.append(TextNode({ node, parent, before, text }))
			}
			11 => {
				node = read_u32(batch, $at)?
				handler = read_u32(batch, $at + 4)?
				(event, after_event) = read_str(batch, $at + 8)?
				$at = after_event + 5
				$cmds = $cmds.append(Listen({ node, handler, event }))
			}
			12 => {
				node = read_u32(batch, $at)?
				(text, next) = read_str(batch, $at + 4)?
				$at = next
				$cmds = $cmds.append(SetText({ node, text }))
			}
			14 => {
				$cmds = $cmds.append(Cancel(read_u64(batch, $at)?))
				$at = $at + 8
			}
			18 => {
				ref_op = read_u8(batch, $at)?
				id = read_u32(batch, $at + 1)?
				$at = $at + 5
				if ref_op == 6 {
					$at = $at + 3
				} else if ref_op == 7 {
					var $e = 0.U8
					while $e < 2 {
						tag = read_u8(batch, $at)?
						$at = $at + 1 + if (tag == 3) 4 else 0
						$e = $e + 1
					}
					$at = $at + 1
				}
				$cmds = $cmds.append(Ref({ op: ref_op, id }))
			}
			21 => {
				node = read_u32(batch, $at)?
				prop = read_u8(batch, $at + 4)?
				(val, next) = read_str(batch, $at + 5)?
				$at = next
				$cmds = $cmds.append(Prop({ node, prop, val }))
			}
			22 => {
				node = read_u32(batch, $at)?
				hole = read_u8(batch, $at + 4)?
				(val, next) = read_str(batch, $at + 5)?
				$at = next
				$cmds = $cmds.append(HProp({ node, hole, val }))
			}
			23 => {
				$cmds = $cmds.append(Release(read_u32(batch, $at)?))
				$at = $at + 4
			}
			24 => {
				count = read_u32(batch, $at)?
				$at = $at + 4
				var $names = []
				var $i = 0.U32
				while $i < count {
					(s, next) = read_str(batch, $at)?
					$names = $names.append(s)
					$at = next
					$i = $i + 1
				}
				$cmds = $cmds.append(Transition($names))
			}
			25 => {
				$cmds = $cmds.append(Guard(read_u8(batch, $at)? != 0))
				$at = $at + 1
			}
			26 => {
				node = read_u32(batch, $at)?
				parent = read_u32(batch, $at + 4)?
				before = read_u32(batch, $at + 8)?
				$at = skip_str(batch, $at + 12)?
				$cmds = $cmds.append(Comment({ node, parent, before }))
			}
			28 => {
				mode = read_u8(batch, $at)?
				entry = read_u32(batch, $at + 1)?
				$at = $at + 5
				$cmds = $cmds.append(Startup({ mode, entry }))
			}
			29 => {
				$cmds = $cmds.append(StartupAck)
			}
			30 => {
				$cmds = $cmds.append(StartupComplete)
			}
			31 => {
				action = read_u8(batch, $at)?
				generation = read_u64(batch, $at + 1)?
				$at = $at + 9
				$cmds = $cmds.append(Opportunity({ action, generation }))
			}
			32 => {
				id = read_u64(batch, $at)?
				kind = read_u16(batch, $at + 8)?
				(_, next) = read_service_body(batch, $at + 14)?
				$at = next
				$cmds = $cmds.append(ServiceFx({ id, kind }))
			}
			33 => {
				kind = read_u16(batch, $at)?
				(body, next) = read_service_body(batch, $at + 2)?
				$at = next
				$cmds = $cmds.append(ServiceCmd({ kind, body }))
			}
			34 => {
				ticket = read_u64(batch, $at)?
				kind = read_u16(batch, $at + 8)?
				(_, next) = read_service_body(batch, $at + 14)?
				$at = next
				$cmds = $cmds.append(ServiceWait({ ticket, kind }))
			}
			35 => {
				ticket = read_u64(batch, $at)?
				id = read_u64(batch, $at + 8)?
				$at = $at + 16
				$cmds = $cmds.append(ServiceSend({ ticket, id }))
			}
			36 => {
				$cmds = $cmds.append(ServiceDrop(read_u64(batch, $at)?))
				$at = $at + 8
			}
			37 => {
				(text, next) = read_str(batch, $at)?
				$at = next
				$cmds = $cmds.append(Notice(text))
			}
			38 => {
				node = read_u32(batch, $at)?
				(event, next) = read_str(batch, $at + 4)?
				$at = next
				$cmds = $cmds.append(Unlisten({ node, event }))
			}
			_ => return Err(UnknownOpcode(op))
		}
	}
	Ok(($tpls, $cmds))
}

read_str : List(U8), U64 -> Try((Str, U64), StreamRemap.RemapError)
read_str = |bytes, at| ServiceWire.get_str(bytes, at).map_err(|_| Truncated(at))

read_expanded_local : List(U8), U64 -> Try((Str, U64), StreamRemap.RemapError)
read_expanded_local = |bytes, at| {
	ns = read_u8(bytes, at)?
	var $cur = at + 1
	if ns == 4 {
		$cur = skip_str(bytes, $cur)?
	}
	after_prefix = skip_str(bytes, $cur)?
	read_str(bytes, after_prefix)
}

read_presence : List(U8), U64 -> Try(([Absent, Present(Str)], U64), StreamRemap.RemapError)
read_presence = |bytes, at| {
	tag = read_u8(bytes, at)?
	match tag {
		0 => Ok((Absent, at + 1))
		1 => {
			(text, next) = read_str(bytes, at + 1)?
			Ok((Present(text), next))
		}
		_ => Err(BadPresenceTag(tag))
	}
}

# --- Real EngineHost integration expects ---

IslandStoreTag := [Island]

island_emit_kind : U16
island_emit_kind = 65000

island_store = Engine.store(
	IslandStoreTag.Island,
	{
		rows: Engine.table(Engine.Table.empty({})),
		filter: Engine.cell(""),
		ticks: Engine.cell(0.U64),
		emit: Engine.outbox_cell({}),
		focus: Engine.outbox_cell({}),
	}.Engine.Cells,
)

island_cells : {
	rows : Engine.Cell(_, Engine.Table(U64, { name : Str, done : Bool })),
	filter : Engine.Cell(_, Str),
	ticks : Engine.Cell(_, U64),
	emit : Engine.OutboxCell(_, Str),
	focus : Engine.OutboxCell(_, Str),
}
island_cells = island_store.cells()

island_plan : Str -> Engine.QueryPlan(U64, { name : Str, done : Bool }, U64)
island_plan = |query| {
	keep: |_, row| query.is_empty() or row.name == query,
	sort: |key, _| key,
}

## Full Signals-inside-TEA round trip with a real EngineHost store program:
## table_view (TEMPLATE + INST + hole-5 REF + TEXT + HATTR + REMOVE + data-count ATTR),
## button click (LISTEN + reverse-routed deliver_event), timer (SERVICE_FX + CANCEL +
## reverse-routed deliver_answer), TEA->Signals props push (with_root_ingress + deliver_ingress),
## and Signals->TEA message emission (outbox_cell + intercepted SERVICE_CMD).
expect {
	start_rows = Engine.Table.empty({}).insert(1, { name: "alpha", done: Bool.False }).insert(2, { name: "beta", done: Bool.False })
	raw_prog = EngineHost.program_raw_store(
		{},
		|_| {
			start: island_store.sending([
				island_cells.emit.sent_by(
					Engine.on_post(
						|msg| [Engine.command(EngineHost.service_command({ kind: island_emit_kind, payload: msg.to_utf8(), handles: [] }))],
						Engine.ignore({}),
					),
				),
				island_cells.focus.sent_by(
					Engine.on_post(|name| [Engine.command(Focus(name))], Engine.ignore({})),
				),
			]),
			view: Engine.element(
				"gui-column",
				[],
				[
					Engine.element(
						"ui-button",
						[
							Engine.on_click(
								Engine.handle_by(
									island_cells.ticks.signal(),
									|t, _| [
										island_cells.rows.update(|tbl| tbl.update(1, |r| { ..r, name: "alpha!", done: Bool.True })),
										island_cells.ticks.set(t + 1),
										island_cells.focus.post("row-1"),
										island_cells.emit.post("clicked:${(t + 1).to_str()}"),
									],
								),
							),
						],
						[Engine.text("Go")],
					),
					Engine.element(
						"ui-list",
						[],
						[
							Engine.table_view(
								island_cells.rows,
								{
									query: island_cells.filter.signal(),
									plan: island_plan,
									window: Engine.const(Engine.every_row),
									count: Counted("view-rows"),
								},
								|key, row| Engine.element(
									"ui-row",
									[
										Engine.ref_s(key.map(|k| "row-${k.to_str()}")),
										Engine.attr_s("selected", row.signal().map(|r| if (r.done) "true" else "false")),
									],
									[Engine.text_s(row.signal().map(|r| r.name))],
								),
							),
						],
					),
					Engine.watch_latest(
						island_cells.ticks.signal(),
						|n| [Clock.timer(if (n == 0) 500 else 250)],
						Engine.react(|_, _| [island_cells.emit.post("timer-fired")]),
					),
					Engine.element("ui-text", [], [Engine.text_s(island_cells.filter.signal())]),
				],
			),
		},
	)
	# Attach TEA -> Signals reactive props ingress (zero roc-signals changes!).
	prog = EngineHost.with_root_ingress(
		raw_prog,
		{
			expect_initial: Bool.False,
			decode: |_phase, bytes, _handles| Ok(Str.from_utf8_lossy(bytes)),
			handler: Engine.handle(
				|msg| if (msg == "__seed__") [island_cells.rows.set(start_rows)] else [island_cells.filter.set(msg)],
			),
		},
	)

	offsets : StreamRemap.Offsets
	offsets = {
		parent_node_id: 42,
		node_offset: 1000,
		template_offset: 500,
		ref_offset: 2000,
		req_offset: 9000,
		emit_cmd_kind: Intercept(island_emit_kind),
	}
	driver = EngineHost.driver(prog)

	# 1. Mount child island & remap mount batch.
	(s0, raw_mount, _) = (driver.init)([])
	r0 = StreamRemap.remap(StreamRemap.empty(), offsets, raw_mount)?
	(d0, cmds0) = decode_batch(Dict.empty(), r0.bytes)?

	# Root element must attach to parent_node_id=42 with node=1001; timer SERVICE_FX must be id=9001.
	root_ok = cmds0.any(|c| c == Elem({ node: 1001, parent: 42, before: 0, name: "gui-column" }))
	tpl_ok = cmds0.any(
		|c| match c {
			Template({ tpl, .. }) => tpl >= 500
			_ => Bool.False
		},
	)
	fx0_ok = cmds0.any(|c| c == ServiceFx({ id: 9001, kind: 3 }))

	# Find the remapped button node ID from the LISTEN command.
	btn_node = cmds0.fold(
		0.U32,
		|found, c| match c {
			Listen({ node, event: "click", .. }) => node
			_ => found
		},
	)

	# 2. Push initial rows via TEA -> Signals root ingress (`phase = 1` = Later).
	(s1, raw_seed, _) = (driver.ingress)(s0, [], [], 1, "__seed__".to_utf8(), [])
	r1 = StreamRemap.remap(r0.state, offsets, raw_seed)?
	(d1, cmds1) = decode_batch(d0, r1.bytes)?
	# Two table_view rows instantiated with template >= 500, node >= 1001, hole-5 refs >= 2001!
	insts = cmds1.keep_if(
		|c| match c {
			Inst(_) => Bool.True
			_ => Bool.False
		},
	)
	insts_ok = insts.len() == 2 and insts.all(
		|c| match c {
			Inst({ node, parent, tpl, refs, .. }) => node > 1000 and parent > 1000 and tpl >= 500 and refs.len() == 1 and (refs.first() ?? 0) > 2000
			_ => Bool.False
		},
	)

	# 3. Reverse-route click on remapped button node back into child EngineHost!
	child_btn = StreamRemap.route_event_node(offsets, btn_node)?
	(s2, raw_click, _) = (driver.event)(s1, [], [], child_btn, 0, [0, 0])
	r2 = StreamRemap.remap(r1.state, offsets, raw_click)?
	(d2, cmds2) = decode_batch(d1, r2.bytes)?

	# Click updated row text/attr (TEXT + HATTR), cancelled timer 9001, started timer 9002,
	# focused hole-5 ref (id > 2000!), and emitted "clicked:1" stripped from host bytes!
	click_text_ok = cmds2.any(
		|c| match c {
			Text({ node, text: "alpha!", .. }) => node > 1000
			_ => Bool.False
		},
	)
	click_hattr_ok = cmds2.any(
		|c| match c {
			HAttr({ node, val: Present("true"), .. }) => node > 1000
			_ => Bool.False
		},
	)
	click_cancel_ok = cmds2.any(|c| c == Cancel(9001))
	click_fx_ok = cmds2.any(|c| c == ServiceFx({ id: 9002, kind: 3 }))
	click_ref_ok = cmds2.any(
		|c| match c {
			Ref({ op: 1, id }) => id > 2000
			_ => Bool.False
		},
	)
	click_emitted_ok = r2.emitted == ["clicked:1".to_utf8()]
	no_leaked_emit = !cmds2.any(
		|c| match c {
			ServiceCmd({ kind, .. }) => kind == island_emit_kind
			_ => Bool.False
		},
	)

	# 4. Reverse-route timer answer for host req 9002 -> child req 2!
	child_req = StreamRemap.route_answer_id(offsets, 9002)?
	timer_answer = ServiceWire.put_i64([32, 1, 5, 0, 0, 0, 0, 0, 8, 0, 0, 0], 1234)
	(s3, raw_ans, _) = (driver.answer)(s2, [], [], child_req, timer_answer, [])
	r3 = StreamRemap.remap(r2.state, offsets, raw_ans)?
	# Reaction ONLY emitted a Signals->TEA message, so host bytes collapse to empty []!
	ans_ok = child_req == 2 and r3.bytes.is_empty() and r3.emitted == ["timer-fired".to_utf8()]

	# 5. Push TEA filter prop ("beta") via deliver_ingress -> removes "alpha!" row reactively!
	(s4, raw_filter, _) = (driver.ingress)(s3, [], [], 1, "beta".to_utf8(), [])
	r4 = StreamRemap.remap(r3.state, offsets, raw_filter)?
	(_, cmds4) = decode_batch(d2, r4.bytes)?
	filter_remove_ok = cmds4.any(
		|c| match c {
			Remove(node) => node > 1000
			_ => Bool.False
		},
	)
	filter_count_ok = cmds4.any(
		|c| match c {
			Attr({ node, name: "view-rows", val: Present("1") }) => node > 1000
			_ => Bool.False
		},
	)
	filter_settext_ok = cmds4.any(
		|c| match c {
			SetText({ node, text: "beta" }) => node > 1000
			_ => Bool.False
		},
	)

	root_ok and tpl_ok and fx0_ok and btn_node > 1000 and insts_ok
		and click_text_ok and click_hattr_ok and click_cancel_ok and click_fx_ok
		and click_ref_ok and click_emitted_ok and no_leaked_emit and ans_ok
		and filter_remove_ok and filter_count_ok and filter_settext_ok
		and (driver.settled)(s4).is_ok()
}

## Real EngineHost test covering `each` with nested `when` (INST hole-kind-4 bind placeholder),
## `PROP`, `HPROP`, `GUARD`, `MOVE`, and `CLEAR` (parent + site remapping).
expect {
	view = |_| Engine.state(
		([{ k: "a", v: "v1" }, { k: "b", v: "v2" }], Bool.True),
		|st| Engine.element(
			"gui-column",
			[
				Engine.on(
					"step",
					st.update(
						|(xs, _)| match xs {
							[{ k: "a", v: "v1" }, { k: "b", v: "v2" }] => ([{ k: "b", v: "v2" }, { k: "a", v: "v1-edited" }], Bool.False)
							_ => ([], Bool.False)
						},
					),
				),
			],
			[
				Engine.element("input", [Engine.prop_s(Engine.Prop.value, st.signal().map(|(xs, _)| xs.len().to_str()))], []),
				Engine.guard_leave(st.signal().map(|(_, g)| g)),
				Engine.element(
					"ui-box",
					[],
					[
						Engine.each(
							st.signal().map(|(xs, _)| Engine.Rows.distinct(xs, |x| x.k)),
							|row| Engine.element(
								"ui-row",
								[],
								[
									Engine.element("input", [Engine.prop_s(Engine.Prop.value, row.field(|x| x.v))], []),
									Engine.when(
										row.key().map(|k| k == "a"),
										|| Engine.text("is-a"),
										|| Engine.text("other"),
									),
								],
							),
						),
					],
				),
			],
		),
	)
	offsets : StreamRemap.Offsets
	offsets = {
		parent_node_id: 77,
		node_offset: 500,
		template_offset: 300,
		ref_offset: 500,
		req_offset: 1000,
	}
	driver = EngineHost.driver(EngineHost.program_raw({}, view))
	(s0, raw0, _) = (driver.init)([])
	r0 = StreamRemap.remap(StreamRemap.empty(), offsets, raw0)?
	(d0, cmds0) = decode_batch(Dict.empty(), r0.bytes)?

	# Check PROP, GUARD(True), and INST with hole-kind-4 bind placeholder > 500!
	mount_ok = cmds0.any(
		|c| match c {
			Prop({ node, val: "2", .. }) => node > 500
			_ => Bool.False
		},
	)
		and !cmds0.any(|c| c == Guard(Bool.True))
		and cmds0.any(
			|c| match c {
				Inst({ node, binds, .. }) => node > 500 and !binds.is_empty() and binds.all(|b| b > 500)
				_ => Bool.False
			},
		)
		and StreamRemap.is_guarded(r0.state)

	# Step 1: reorder ["a", "b"] -> ["b", "a"] (MOVE), edit row "a" prop (HPROP), and disable guard (GUARD False).
	child_root = StreamRemap.route_event_node(offsets, 501)?
	(s1, raw1, _) = (driver.event)(s0, [], [], child_root, 0, [])
	r1 = StreamRemap.remap(r0.state, offsets, raw1)?
	(d1, cmds1) = decode_batch(d0, r1.bytes)?
	step1_ok = cmds1.any(
		|c| match c {
			Move({ node, before }) => node > 500 and before > 500
			_ => Bool.False
		},
	)
		and cmds1.any(
			|c| match c {
				HProp({ node, val: "v1-edited", .. }) => node > 500
				_ => Bool.False
			},
		)
		and !cmds1.any(|c| c == Guard(Bool.False))

	# Step 2: empty list -> CLEAR parent (remapped > 500) and site (remapped >= 300).
	(s2, raw2, _) = (driver.event)(s1, [], [], child_root, 0, [])
	r2 = StreamRemap.remap(r1.state, offsets, raw2)?
	(_, cmds2) = decode_batch(d1, r2.bytes)?
	step2_ok = cmds2.any(
		|c| match c {
			Clear({ parent, site }) => parent > 500 and site >= 300
			_ => Bool.False
		},
	)

	mount_ok and step1_ok and step2_ok and (driver.settled)(s2).is_ok()
}

## Coverage for remaining Protocol 28 opcodes: RELEASE(23), TRANSITION(24),
## STARTUP(28..30), OPPORTUNITY(31) + route_opportunity, SERVICE_WAIT(34),
## SERVICE_SEND(35), SERVICE_DROP(36), NOTICE(37), UNLISTEN(38),
## root-targeted LISTEN/ATTR/UNLISTEN(0 -> parent),
## REF ScrollIntoView(6) & ScrollTo(7), and error rejection on unknown opcodes.
expect {
	offsets : StreamRemap.Offsets
	offsets = {
		parent_node_id: 99,
		node_offset: 200,
		template_offset: 50,
		ref_offset: 400,
		req_offset: 10000,
	}
	# Build a synthetic batch containing flags=1 and all remaining opcodes.
	var $b = [1.U8]
	# ATTR on root (0 -> 99)
	$b = ServiceWire.put_str(ServiceWire.put_str(ServiceWire.put_str(ServiceWire.put_u32($b.append(9), 0).append(0), ""), "data-x").append(1), "ok")
	# LISTEN on root (0 -> 99)
	$b = ServiceWire.put_u32(ServiceWire.put_str(ServiceWire.put_u32(ServiceWire.put_u32($b.append(11), 0), 7), "custom").append(0), 0)
	# REF ScrollIntoView (op=6) on node 3 -> 203
	$b = ServiceWire.put_u32($b.append(18).append(6), 3).concat([1, 1, 0])
	# REF ScrollTo (op=7) on node 0 -> 99 with edge1=3(val 12), edge2=1, behavior=2
	$b = ServiceWire.put_u32(ServiceWire.put_u32($b.append(18).append(7), 0).append(3), 12).concat([1, 2])
	# RELEASE node 4 -> 204
	$b = ServiceWire.put_u32($b.append(23), 4)
	# COMMENT node 5 -> 205, parent 0 -> 99, before 0 -> 0
	$b = ServiceWire.put_str(ServiceWire.put_u32(ServiceWire.put_u32(ServiceWire.put_u32($b.append(26), 5), 0), 0), "note")
	# STARTUP / STARTUP_ACK / STARTUP_COMPLETE
	$b = ServiceWire.put_u32($b.append(28).append(1), 0).append(29).append(30)
	# OPPORTUNITY action=1, gen=5 -> 10005
	$b = ServiceWire.put_u64($b.append(31).append(1), 5)
	# SERVICE_WAIT ticket=2 -> 10002, kind=7, progress=0, 0 handles, 2-byte body
	$b = ServiceWire.put_u32(ServiceWire.put_u32(ServiceWire.put_u32(ServiceWire.put_u64($b.append(34), 2).concat([7, 0]), 0), 0), 2).concat([9, 8])
	# SERVICE_SEND ticket=2 -> 10002, id=3 -> 10003
	$b = ServiceWire.put_u64(ServiceWire.put_u64($b.append(35), 2), 3)
	# SERVICE_DROP ticket=4 -> 10004
	$b = ServiceWire.put_u64($b.append(36), 4)
	# NOTICE
	$b = ServiceWire.put_str($b.append(37), "hello")
	# UNLISTEN on root (0 -> 99)
	$b = ServiceWire.put_str(ServiceWire.put_u32($b.append(38), 0), "click")
	# UNLISTEN on child (6 -> 206)
	$b = ServiceWire.put_str(ServiceWire.put_u32($b.append(38), 6), "keydown")
	# TRANSITION 1 ["fade"], last in the batch and first in what the parent joins
	$b = ServiceWire.put_str(ServiceWire.put_u32($b.append(24), 1), "fade")

	res = StreamRemap.remap(StreamRemap.init(), offsets, $b)?
	(_, cmds) = decode_batch(Dict.empty(), res.bytes)?
	opp_back = StreamRemap.route_opportunity(offsets, ServiceWire.put_u64([255], 10005))?
	root_route = StreamRemap.route_event_node(offsets, 99)
	outside_route = StreamRemap.route_event_node(offsets, 50)
	bad_op_ok = match StreamRemap.remap(StreamRemap.init(), offsets, [0, 99]) {
		Err(UnknownOpcode(99)) => Bool.True
		_ => Bool.False
	}

	cmds == [
		Transition(["fade"]),
		Attr({ node: 99, name: "data-x", val: Present("ok") }),
		Listen({ node: 99, handler: 7, event: "custom" }),
		Ref({ op: 6, id: 203 }),
		Ref({ op: 7, id: 99 }),
		Release(204),
		Comment({ node: 205, parent: 99, before: 0 }),
		Startup({ mode: 1, entry: 0 }),
		StartupAck,
		StartupComplete,
		Opportunity({ action: 1, generation: 10005 }),
		ServiceWait({ ticket: 10002, kind: 7 }),
		ServiceSend({ ticket: 10002, id: 10003 }),
		ServiceDrop(10004),
		Notice("hello"),
		Unlisten({ node: 99, event: "click" }),
		Unlisten({ node: 206, event: "keydown" }),
	]
		and opp_back == ServiceWire.put_u64([255], 5)
		and root_route == Ok(0)
		and outside_route == Err(OutsideIsland)
		and bad_op_ok
		and StreamRemap.remap(StreamRemap.init(), offsets, [1, 30]).map_ok(|_| {}) == Err(BadBatchFlags(1))
}

## The state knows what the host still does for the child, and `closing` ends
## just that, by the host's numbers.
expect {
	offsets : StreamRemap.Offsets
	offsets = { parent_node_id: 1, node_offset: 200, template_offset: 50, ref_offset: 400, req_offset: 1000 }
	request = |bytes, id| ServiceWire.put_u64(bytes.append(32), id).concat([7, 0]).concat(List.repeat(0, 12))
	wait = |bytes, ticket| ServiceWire.put_u64(bytes.append(34), ticket).concat([7, 0]).concat(List.repeat(0, 12))
	step = |state, batch| StreamRemap.remap(state, offsets, batch).map_ok(|done| done.state)
	ends = |cancels, drops| drops.fold(cancels.fold([], |out, id| ServiceWire.put_u64(out.append(14), id)), |out, ticket| ServiceWire.put_u64(out.append(36), ticket))

	asked = step(StreamRemap.init(), [0].concat([1, 2, 3].fold([], request)))?
	cancelled = step(asked, ServiceWire.put_u64([0, 14], 2))?
	last = StreamRemap.answered(cancelled, 3, [32, 1, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0])
	update = StreamRemap.answered(last, 1, [32, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0])
	waiting = step(update, [0].concat([8, 9, 10].fold([], wait)))?
	sent = step(waiting, ServiceWire.put_u64(ServiceWire.put_u64([0, 35], 8), 4))?
	dropped = step(sent, ServiceWire.put_u64([0, 36], 9))?
	deferred = step(dropped, ServiceWire.put_u64([0, 31, 1], 6))?

	StreamRemap.closing(StreamRemap.init(), offsets) == []
		and StreamRemap.closing(asked, offsets) == ends([1001, 1002, 1003], [])
		and StreamRemap.closing(update, offsets) == ends([1001], [])
		and StreamRemap.closing(waiting, offsets) == ends([1001], [1008, 1009, 1010])
		and StreamRemap.closing(dropped, offsets) == ends([1001, 1004], [1010])
		and StreamRemap.closing(deferred, offsets) == ends([1001, 1004], [1010]).concat(ServiceWire.put_u64([31, 0], 1006))
		and StreamRemap.closing(StreamRemap.ran_deferred(deferred), offsets) == ends([1001, 1004], [1010])
}
