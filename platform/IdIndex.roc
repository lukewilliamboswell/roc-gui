## Values by a numeric id: the requests that a program waits for. It stores only
## live entries, so a removed value and what it holds are released at once.
##
## A compressed binary radix tree has Q leaves and Q-1 forks. Fork bits strictly
## decrease, so each traversal visits at most 64 forks. An insert or a remove
## makes new forks on one path and shares the rest. So a second holder of the
## index never makes a write copy all of it, as it does with a `Dict` or a
## `List`. In a build that does not specialize there often is one: the first
## write of a call from the host to a list in the program's state copies it.
## With `n` ids given out in ascending order the path is about log2(n) forks,
## of 72 bytes each when a value is no larger than a pointer: box a larger one.
##
## The tree is in a box, so the index has the same layout for every type of value.
## Without it, a build that does not specialize takes all that passes through a
## function beside an index for shared, and copies the growing command buffer of
## a Tea turn at each row that changes.
# Originated from roc-signals `64a1255bbd9d` (`engine/IdIndex.roc`) and maintained here.
IdIndex(a) :: { tree : Box([Empty, Filled(Node(a))]), count : U64 }.{

	## Empty has no retained nodes or earlier owner data.
	empty : () -> IdIndex(a)
	empty = || { tree: Box.box(Empty), count: 0 }

	## Count live entries without walking the tree.
	len : IdIndex(a) -> U64
	len = |index| index.count

	## Follow at most 64 discriminating bits. A missing key is not repaired.
	get : IdIndex(a), U64 -> Try(a, [Missing])
	get = |index, key| match Box.unbox(index.tree) {
		Empty => Err(Missing)
		Filled(node) => find(node, key)
	}

	## Membership has the same bounded traversal and retains no sampled owner.
	contains : IdIndex(a), U64 -> Bool
	contains = |index, key| index.get(key).is_ok()

	## Insert or overwrite one key. The tree shape is canonical for its key set;
	## at most 64 old forks are reconstructed, independently of entry count.
	insert : IdIndex(a), { key : U64, value : a } -> IdIndex(a)
	insert = |index, entry| match Box.unbox(index.tree) {
		Empty => { tree: Box.box(Filled(Leaf(entry))), count: 1 }
		Filled(node) => {
			other = nearest_key(node, entry.key)
			if other == entry.key {
				{ tree: Box.box(Filled(replace(node, entry))), count: index.count }
			} else {
				{ tree: Box.box(Filled(insert_new(node, { entry, bit: split_bit(entry.key, other) }))), count: index.count + 1 }
			}
		}
	}

	## Overwrite many live keys in one walk, which makes each fork on the way
	## once. A key that is not live is left out. The last value of a key stays.
	replace_all : IdIndex(a), List({ key : U64, value : a }) -> IdIndex(a)
	replace_all = |index, entries| match Box.unbox(index.tree) {
		Empty => index
		Filled(node) => {
			live = in_order(entries.keep_if(|{ key, .. }| find(node, key).is_ok()))
			{ tree: Box.box(Filled(replace_range(node, live, 0, live.len()))), count: index.count }
		}
	}

	## Remove one live key and its now-unary parent. The removed value and
	## obsolete path nodes are released here. Membership and removal each visit
	## at most 64 forks.
	remove : IdIndex(a), U64 -> IdIndex(a)
	remove = |index, key| {
		if !index.contains(key) {
			return index
		}
		match Box.unbox(index.tree) {
			Empty => crash "internal: IdIndex.remove found a key in an empty index"
			Filled(node) => { tree: Box.box(remove_known(node, key)), count: index.count - 1 }
		}
	}

	## The ids in ascending order: O(n).
	keys : IdIndex(a) -> List(U64)
	keys = |index| match Box.unbox(index.tree) {
		Empty => []
		Filled(node) => add_keys(List.with_capacity(index.count), node)
	}

	## Validate branch ordering, key separation and the exact live count. This
	## diagnostic walk costs O(Q); only expects use it.
	is_valid : IdIndex(a) -> Bool
	is_valid = |index| match Box.unbox(index.tree) {
		Empty => index.count == 0
		Filled(node) => match validate(node, 64) {
			Ok(report) => report.count == index.count
			Err(InvalidIndex) => False
		}
	}
}

## Both fork children are nonempty by type; no tombstones or vacant slots can
## keep a removed owner alive. A box breaks the recursive layout, not ownership.
Node(a) := [Leaf({ key : U64, value : a }), Fork(Box({ bit : U8, left : Node(a), right : Node(a) }))]

has_bit : U64, U8 -> Bool
has_bit = |key, bit| key.shr_zf_wrap(bit).bitwise_and(1) == 1

split_bit : U64, U64 -> U8
split_bit = |first, second| {
	difference = first.bitwise_xor(second)
	var $bit = 63.U8
	while True {
		if has_bit(difference, $bit) {
			return $bit
		}
		if $bit == 0 {
			crash "internal: IdIndex.split_bit requires different keys"
		}
		$bit = $bit - 1
	}
}

find : Node(a), U64 -> Try(a, [Missing])
find = |node, key| match node {
	Leaf(entry) => if (entry.key == key) Ok(entry.value) else Err(Missing)
	Fork(boxed) => {
		fork = Box.unbox(boxed)
		find(if (has_bit(key, fork.bit)) fork.right else fork.left, key)
	}
}

add_keys : List(U64), Node(a) -> List(U64)
add_keys = |out, node| match node {
	Leaf(entry) => out.append(entry.key)
	Fork(boxed) => {
		fork = Box.unbox(boxed)
		add_keys(add_keys(out, fork.left), fork.right)
	}
}

nearest_key : Node(a), U64 -> U64
nearest_key = |node, key| match node {
	Leaf(entry) => entry.key
	Fork(boxed) => {
		fork = Box.unbox(boxed)
		nearest_key(if (has_bit(key, fork.bit)) fork.right else fork.left, key)
	}
}

replace : Node(a), { key : U64, value : a } -> Node(a)
replace = |node, entry| match node {
	Leaf(old) => {
		if old.key != entry.key {
			crash "internal: IdIndex.replace followed a different key"
		}
		Leaf(entry)
	}
	Fork(boxed) => {
		{ bit, left, right } = Box.unbox(boxed)
		if has_bit(entry.key, bit) {
			Fork(Box.box({ bit, left, right: replace(right, entry) }))
		} else {
			Fork(Box.box({ bit, left: replace(left, entry), right }))
		}
	}
}

insert_new : Node(a), { entry : { key : U64, value : a }, bit : U8 } -> Node(a)
insert_new = |node, { entry, bit: split }| match node {
	Leaf(_) => fork_at(node, { entry, bit: split })
	Fork(boxed) => {
		{ bit, left, right } = Box.unbox(boxed)
		if bit > split {
			if has_bit(entry.key, bit) {
				Fork(Box.box({ bit, left, right: insert_new(right, { entry, bit: split }) }))
			} else {
				Fork(Box.box({ bit, left: insert_new(left, { entry, bit: split }), right }))
			}
		} else {
			fork_at(Fork(Box.box({ bit, left, right })), { entry, bit: split })
		}
	}
}

fork_at : Node(a), { entry : { key : U64, value : a }, bit : U8 } -> Node(a)
fork_at = |node, { entry, bit }| if has_bit(entry.key, bit) {
	Fork(Box.box({ bit, left: node, right: Leaf(entry) }))
} else {
	Fork(Box.box({ bit, left: Leaf(entry), right: node }))
}

## Overwrite the live keys of `entries` from `from` up to `to`, which are in
## ascending order and all under `node`.
replace_range : Node(a), List({ key : U64, value : a }), U64, U64 -> Node(a)
replace_range = |node, entries, from, to| {
	if from == to {
		return node
	}
	match node {
		Leaf(_) => Leaf(entries.get(to - 1) ?? crash "internal: IdIndex.replace_range past the entries")
		Fork(boxed) => {
			{ bit, left, right } = Box.unbox(boxed)
			middle = first_with_bit(entries, bit, from, to)
			Fork(Box.box({ bit, left: replace_range(left, entries, from, middle), right: replace_range(right, entries, middle, to) }))
		}
	}
}

first_with_bit : List({ key : U64, value : a }), U8, U64, U64 -> U64
first_with_bit = |entries, bit, from, to| {
	var $from = from
	var $to = to
	while $from < $to {
		middle = $from + ($to - $from) // 2
		{ key, .. } = entries.get(middle) ?? crash "internal: IdIndex.first_with_bit past the entries"
		if has_bit(key, bit) {
			$to = middle
		} else {
			$from = middle + 1
		}
	}
	$from
}

## Entries by ascending key. Those of one key keep their order.
in_order : List({ key : U64, value : a }) -> List({ key : U64, value : a })
in_order = |entries| {
	key_at = |at| match entries.get(at) {
		Ok({ key, .. }) => key
		Err(OutOfBounds) => crash "internal: IdIndex.in_order past the entries"
	}
	var $at = 1.U64
	while $at < entries.len() and key_at($at - 1) <= key_at($at) {
		$at = $at + 1
	}
	if $at >= entries.len() {
		return entries
	}
	entries
		.map_with_index(|{ key, .. }, at| { key, at })
		.sort_with(|a, b| if (a.key < b.key or (a.key == b.key and a.at < b.at)) Before else After)
		.map(|{ at, .. }| entries.get(at) ?? crash "internal: IdIndex.in_order past the entries")
}

remove_known : Node(a), U64 -> [Empty, Filled(Node(a))]
remove_known = |node, key| match node {
	Leaf(entry) => {
		if entry.key != key {
			crash "internal: IdIndex.remove_known followed a different key"
		}
		Empty
	}
	Fork(boxed) => {
		{ bit, left, right } = Box.unbox(boxed)
		if has_bit(key, bit) {
			match remove_known(right, key) {
				Empty => Filled(left)
				Filled(next) => Filled(Fork(Box.box({ bit, left, right: next })))
			}
		} else {
			match remove_known(left, key) {
				Empty => Filled(right)
				Filled(next) => Filled(Fork(Box.box({ bit, left: next, right })))
			}
		}
	}
}

validate : Node(a), U8 -> Try({ count : U64, representative : U64 }, [InvalidIndex])
validate = |node, limit| match node {
	Leaf(entry) => Ok({ count: 1, representative: entry.key })
	Fork(boxed) => {
		{ bit, left, right } = Box.unbox(boxed)
		if bit >= limit {
			return Err(InvalidIndex)
		}
		a = validate(left, bit)?
		b = validate(right, bit)?
		if has_bit(a.representative, bit) or !has_bit(b.representative, bit) {
			return Err(InvalidIndex)
		}
		if bit < 63 and a.representative.bitwise_xor(b.representative).shr_zf_wrap(bit + 1) != 0 {
			return Err(InvalidIndex)
		}
		Ok({ count: a.count + b.count, representative: a.representative })
	}
}

## High-bit boundaries, overwrites and every removal preserve exact lookup and
## release all forks when the last live entry is removed.
expect {
	keys = [0.U64, 1, 0x8000000000000000, 0xffffffffffffffff, 0x100000000, 0x100000001]
	var $index = IdIndex.empty()
	for key in keys {
		$index = $index.insert({ key, value: key })
		if !$index.is_valid() {
			crash "internal: IdIndex.expect: index insertion invariant"
		}
	}
	$index = $index.insert({ key: 1, value: 9 })
	if $index.len() != keys.len() or $index.get(1) != Ok(9) {
		crash "internal: IdIndex.expect: index overwrite changed count or failed lookup"
	}
	for key in keys {
		$index = $index.remove(key)
		if !$index.is_valid() or $index.contains(key) {
			crash "internal: IdIndex.expect: index removal invariant"
		}
	}
	$index.len() == 0
}

## An independent finite-map model checks every lookup after each edit, including
## absent keys, overwritten values and mixed high/low bit prefixes.
expect {
	keys = [0.U64, 1, 2, 3, 255, 256, 257, 0x7fffffffffffffff, 0x8000000000000000, 0x8000000000000001, 0xfffffffffffffffe, 0xffffffffffffffff]
	var $index = IdIndex.empty()
	var $model = Dict.empty()
	var $removed = Dict.empty()
	var $live_removals = 0.U64
	var $reinsertions = 0.U64
	for turn in 0.U64..<96 {
		key = keys.get((turn * 7) % keys.len()) ?? crash "internal: IdIndex.expect: fixed key position"
		if (turn // keys.len()) % 3 == 0 {
			if $model.contains(key) {
				$live_removals = $live_removals + 1
				$removed = $removed.insert(key, {})
			}
			$index = $index.remove(key)
			$model = $model.remove(key)
		} else {
			if $removed.contains(key) {
				$reinsertions = $reinsertions + 1
				$removed = $removed.remove(key)
			}
			$index = $index.insert({ key, value: turn })
			$model = $model.insert(key, turn)
		}
		ascending = $model.keys().sort_with(|a, b| if (a < b) Before else After)
		if !$index.is_valid() or $index.len() != $model.len() or $index.keys() != ascending {
			crash "internal: IdIndex.expect: index structure or live count differs from finite map"
		}
		for probe in keys.concat([42, 0x8000000000000042]) {
			if $index.get(probe) != $model.get(probe).map_err(|_| Missing) or $index.contains(probe) != $model.contains(probe) {
				crash "internal: IdIndex.expect: index lookup differs from finite map"
			}
		}
	}
	$live_removals > 0 and $reinsertions > 0
}

## Overwriting many keys at once gives what overwriting each in turn does, for
## keys in any order, twice or not live.
expect {
	keys = [0.U64, 1, 2, 3, 255, 256, 257, 0x7fffffffffffffff, 0x8000000000000000, 0xfffffffffffffffe, 0xffffffffffffffff]
	index = keys.fold(IdIndex.empty(), |before, key| before.insert({ key, value: 0.U64 }))
	written = [[], [3], [0, 1, 2], [257, 1, 0xffffffffffffffff, 1], [42, 256, 0x8000000000000042], keys, keys.concat(keys)]
	written.all(
		|some| {
			entries = some.map_with_index(|key, at| { key, value: at + 1 })
			after = index.replace_all(entries)
			each = entries.fold(index, |before, entry| if (before.contains(entry.key)) before.insert(entry) else before)
			after.is_valid() and after.len() == index.len() and keys.all(|key| after.get(key) == each.get(key))
		},
	)
		and IdIndex.empty().replace_all([{ key: 1, value: 1.U64 }]).len() == 0
}
