import cli.Path
import App

## Put an application into the files of a page, which a release has as
## `roc-gui-web-VERSION.zip`.
Web := [].{

	## The files of a page that belong to no application.
	page : List(Str)
	page = ["index.html", "page.mjs", "app.mjs", "assets.mjs", "edges.mjs", "jobs.mjs", "job.mjs", "host.js", "host_bg.wasm"]

	## The module that the compiler writes for an application.
	program : Str -> Str
	program = |site| "${site}/app.wasm"

	Shipped : { from : Str, files : List(Str) }

	## What the page is to offer of the application's files. Nothing has changed
	## when this refuses.
	ready! : App.Found, Str => Try({ site : Str, shipped : Shipped }, _)
	ready! = |{ folder, .. }, given| {
		for name in Web.page {
			if !(Path.is_file!(Path.utf8("${given}/${name}")) ?? Bool.False) {
				return Err(App.unusable("${given} has no ${name}; unpack roc-gui-web-VERSION.zip of the application's roc-gui release there, from https://github.com/lukewilliamboswell/roc-gui/releases"))
			}
		}
		site = App.plain(Path.canonicalize!(Path.utf8(given)) ? |_| App.unusable("can't read ${given}"))
		from = "${folder}/assets"
		# The build empties the page's own assets.
		if overlap(real!(from, folder), real!("${site}/assets", site)) {
			return Err(App.unusable("the page's assets would be in the place of the application's; name another folder than ${given}"))
		}
		files = if (Path.is_dir!(Path.canonicalize!(Path.utf8(from)) ?? Path.utf8(from)) ?? Bool.False) listed!(from, "")? else []
		Ok({ site, shipped: { from, files: files.sort_with(by_bytes) } })
	}

	## Put the application's files in the place of the last ones, with the list by
	## which the page knows them.
	ship! : Str, Shipped => Try({}, _)
	ship! = |site, { from, files }| {
		assets = Path.utf8("${site}/assets")
		cleared = match Path.type!(assets) {
			Ok(IsDir) => Path.delete_all!(assets)
			Ok(_) => Path.delete!(assets)
			Err(_) => Ok({})
		}
		cleared ? |_| App.unusable("can't empty ${site}/assets")
		for file in files {
			to = "${site}/assets/${file}"
			Path.create_all!(Path.utf8(parent(to))) ? |_| App.unusable("can't make the directory ${parent(to)}")
			Path.copy!(Path.utf8("${from}/${file}"), Path.utf8(to)) ? |_| App.unusable("can't copy the asset ${file}")
		}
		Path.write_utf8!(Path.utf8("${site}/assets.json"), Json.to_str(files)).map_err(|_| App.unusable("can't write ${site}/assets.json"))
	}
}

## Every file below a folder, by its path with `/`.
listed! : Str, Str => Try(List(Str), _)
listed! = |from, below| {
	var $files = []
	for path in Path.list!(Path.utf8("${from}/${below}")) ? |_| App.unusable("can't read the assets in ${from}/${below}") {
		name = App.plain(path).split_on("/").last() ?? ""
		file = "${below}${name}"
		match Path.type!(path) {
			Ok(IsFile) => {
				$files = $files.append(file)
			}
			Ok(IsDir) => {
				$files = $files.concat(listed!(from, "${file}/")?)
			}
			_ => return Err(App.unusable("the asset ${file} is a link, which can lead elsewhere"))
		}
	}
	Ok($files)
}

## Where a folder is when no link leads to it. One that does not exist yet is
## below its parent.
real! : Str, Str => Str
real! = |path, above|
	match Path.canonicalize!(Path.utf8(path)) {
		Ok(full) => App.plain(full)
		Err(_) => "${App.plain(Path.canonicalize!(Path.utf8(above)) ?? Path.utf8(above))}/assets"
	}

parent : Str -> Str
parent = |path| Str.join_with(path.split_on("/").drop_last(1), "/")

## Whether one of two folders is the other, or is in it.
overlap : Str, Str -> Bool
overlap = |a, b| "${a}/".starts_with("${b}/") or "${b}/".starts_with("${a}/")

by_bytes : Str, Str -> [Before, Same, After]
by_bytes = |a, b| {
	var $left = a.to_utf8()
	var $right = b.to_utf8()
	while Bool.True {
		match ($left, $right) {
			([], []) => return Same
			([], _) => return Before
			(_, []) => return After
			([x, .. as xs], [y, .. as ys]) => {
				if x < y {
					return Before
				}
				if x > y {
					return After
				}
				$left = xs
				$right = ys
			}
		}
	}
}

# ------------------------------------------------------------------- tests

expect [("/a/assets", "/a/assets"), ("/a/assets", "/a/assets/site/assets"), ("/s/assets/a/assets", "/s/assets")].all(|(a, b)| overlap(a, b) and overlap(b, a))

expect !overlap("/a/assets", "/a/site/assets")

expect !overlap("/a/assets", "/a/assets-of-the-site")

expect ["b", "a/c", "a-b", "a"].sort_with(by_bytes) == ["a", "a-b", "a/c", "b"]
