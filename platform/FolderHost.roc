## The hosted functions behind `Files.Folder`. The three that wait are the
## worker runtime's (`host/zig/src/folder.zig`). An answer holds little-endian
## numbers and starts with a status byte, which `FolderInternal.roc` decodes.
FolderHost := [].{

	## Open what a path in the folder names. The request is 1 for a folder or 0
	## for a file, and the path. After 0 come the token and, for a folder, its
	## name, or for a file its size, name and media type.
	open! : U64, List(U8) => List(U8)

	## Start a listing of the folder, with its hidden entries for 1. After 0
	## come the listing's token and the first piece. 190 is an empty folder.
	entries! : U64, U8 => List(U8)

	## The piece with this number, after 0. 190 is the end.
	more! : U64, U64 => List(U8)

	## The box of a file, a folder or a listing that one of these answered.
	boxed! : U64 => Box(U64)
}
