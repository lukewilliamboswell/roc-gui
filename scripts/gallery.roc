#!/usr/bin/env roc-stable
app [main!] {
	cli: platform "https://github.com/roc-lang/basic-cli/releases/download/0.29.0/9WyaGWRAjfxQYBS6Q1BkXR3F1mauDvLUzQDaQmLVAWWC.tar.zst",
	roc: "0.1.0",
}

import cli.Path
import cli.Stderr
import src/Apps
import src/Checks

## Where the site of the documentation has the films that the README shows.
gallery = ".docs-out/site/gallery"

## Film `specs/film.scm` of every application that has one. The host needs the
## `film` feature: `blueprint run build -- --host-only --film`.
main! = |_| {
	var $films = []
	for folder in Apps.all!()? {
		if Path.is_file!(Path.utf8("${folder}/specs/film.scm")) ?? False {
			$films = $films.append({ name: folder, program: "roc", args: ["cli/main.roc", "film", folder, "film", "${gallery}/${name_of(folder)}.png"] })
		}
	}
	failed = Checks.run!($films, 1200)?
	if failed.is_empty() {
		Ok({})
	} else {
		Stderr.line!("these could not be filmed: ${Str.join_with(failed, ", ")}")?
		Err(Exit(1))
	}
}

## The films carry the names of the applications. That of the recordings' viewer
## is the directory around it.
name_of : Str -> Str
name_of = |folder| match folder.split_on("/") {
	[.., name, "viewer"] | [.., name] => name
	[] => folder
}

expect name_of("examples/todos") == "todos" and name_of("observatory/viewer") == "observatory"
