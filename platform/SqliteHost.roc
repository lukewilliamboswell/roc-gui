## The hosted SQLite calls. Requests and answers hold little-endian numbers
## and length-prefixed UTF-8. An answer starts with a status byte.
SqliteHost := [].{
	open! : List(U8) => List(U8)
	boxed! : U64 => Box(U64)
	run! : U64, List(U8) => List(U8)
}
