import cli.Path

## The applications of this repository: the directories under `examples`,
## `benchmarks` and `observatory` with a `main.roc`.
Apps := [].{

	## Every application's directory, in a stable order.
	all! : () => Try(List(Str), _)
	all! = || {
		var $found = []
		for group in ["examples", "benchmarks", "observatory"] {
			for entry in Path.list!(Path.utf8(group))? {
				# Windows separates the names in a path of its own with `\`.
				folder = "${group}/${Path.filename(entry).map_ok(Path.display)?}"
				if Path.is_file!(Path.utf8("${folder}/main.roc")) ?? False {
					$found = $found.append(folder)
				}
			}
		}
		Ok($found.sort_with(by_name))
	}

	## Those with specifications of their own.
	with_specs! : () => Try(List(Str), _)
	with_specs! = || {
		var $found = []
		for folder in Apps.all!()? {
			if Path.is_dir!(Path.utf8("${folder}/specs")) ?? False {
				$found = $found.append(folder)
			}
		}
		Ok($found)
	}

	## Byte order, so listings are the same on every file system.
	by_name : Str, Str -> [Before, Same, After]
	by_name = |a, b| by_bytes(a.to_utf8(), b.to_utf8())
}

by_bytes : List(U8), List(U8) -> [Before, Same, After]
by_bytes = |a, b|
	match (a, b) {
		([], []) => Same
		([], _) => Before
		(_, []) => After
		([x, .. as rest_a], [y, .. as rest_b]) => if (x < y) Before else if (x > y) After else by_bytes(rest_a, rest_b)
	}
