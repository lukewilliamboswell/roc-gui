import pf.Files
import pf.Worker
import Entries

## What the page asks for beside itself: a folder's entries, and the start of a
## file. Each error is a sentence for the person.
Jobs := [].{

	Listed : { here : Files.Folder, entries : List(Entries.Entry), unreadable : U64 }

	## The folder at a path below the one that the person chose. An empty path is
	## that folder.
	list : Worker.Task({ root : Files.Folder, path : Str }, Listed, Str)
	list = Worker.task({
		name: "roc-gui/file-explorer/list",
		run!: |{ root, path }| {
			here = if (path.is_empty()) root else root.open_folder!(path) ? open_words
			var $entries = []
			var $unreadable = 0.U64
			for! piece in here.entries({ hidden: List }) {
				{ list: some, unreadable, .. } = piece ? list_words
				$unreadable = $unreadable + unreadable
				$entries = $entries.concat(
					some.map(
						|{ name, kind, is_hidden }| {
							name,
							kind: match kind {
								File({ size }) => File(size)
								Folder => Folder
								Link => Link
								Other => Other
							},
							is_hidden,
						},
					),
				)
			}
			Ok({ here, entries: $entries.sort_with(Entries.in_order), unreadable: $unreadable })
		},
	})

	Start : [Text({ text : Str, is_whole : Bool }), NoText]

	most : U64
	most = 65_536

	## The first 64 KiB of a file, if it is text.
	peek : Worker.Task({ root : Files.Folder, path : Str }, { file : Files.File, start : Start }, Str)
	peek = Worker.task({
		name: "roc-gui/file-explorer/peek",
		run!: |{ root, path }| {
			file = root.open_file!(path) ? open_words
			bytes = file.read!({ start: 0, len: file.size().min(most) }) ? |_| "This file changed while it was being read. Choose it again."
			Ok({ file, start: read_start(bytes, bytes.len() == file.size()) })
		},
	})

	read_start : List(U8), Bool -> Start
	read_start = |bytes, is_whole|
		if bytes.contains(0) {
			NoText
		} else {
			# A cut can go through a letter, which has at most four bytes.
			tries = if (is_whole) [0] else [0, 1, 2, 3]
			match tries.find_first(|cut| Str.from_utf8(bytes.drop_last(cut)).is_ok()) {
				Ok(cut) => Text({ text: Str.from_utf8_lossy(bytes.drop_last(cut)), is_whole })
				Err(_) => NoText
			}
		}

	## What to say of a job that ended without an answer of its own.
	broken : Worker.Error(Str) -> Str
	broken = |problem| match problem {
		Failed(words) => words
		NotSent(why) => Worker.explain_not_sent(why)
		_ => "Reading ended early. Try it again."
	}
}

open_words : _ -> Str
open_words = |problem| match problem {
	NotFound => "It is not there any more."
	IsLink => "This is a link, and links are not followed: they can lead out of the folder that you chose."
	NotAFile | NotAFolder => "It is something else now. Go back and look again."
	NotPermitted => "The system does not let this application read it."
	TooManyHandles => "Too many files are open. Close the folder and choose it again."
	InvalidPath | Unavailable => "The disk could not read it."
}

list_words : _ -> Str
list_words = |problem| match problem {
	NotPermitted => "The system does not let this application list it."
	NotFound => "The folder is not there any more."
	NotListable => "This kind of disk can't be listed."
	TooManyHandles => "Too many folders are open. Close the folder and choose it again."
	AlreadyRead | Unavailable => "The disk could not list it."
}

expect Jobs.read_start([72, 105], Bool.True) == Text({ text: "Hi", is_whole: Bool.True })
expect Jobs.read_start([72, 0xc3], Bool.False) == Text({ text: "H", is_whole: Bool.False })
expect Jobs.read_start([72, 0xc3], Bool.True) == NoText
expect Jobs.read_start([1, 0, 2], Bool.True) == NoText
