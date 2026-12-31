import pf.Files
import pf.Image
import pf.Worker

## The pictures of a folder, read in jobs. Each error is a sentence.
Pictures := [].{

	Entry : { name : Str, bytes : U64 }

	Picture : { image : Image.Image, kind : Str, size : [Unknown, Pixels(U64, U64)] }

	## The largest file that is shown. A picture takes many times its file's
	## size once it is decoded.
	most : U64
	most = 16_000_000

	## The largest file that is shown beside others, where many are held at once.
	most_small : U64
	most_small = 2_000_000

	list : Worker.Task(Files.Folder, { pictures : List(Entry), others : U64 }, Str)
	list = Worker.task({
		name: "roc-gui/image-library/list",
		run!: |folder| {
			var $pictures = []
			var $others = 0.U64
			for! piece in folder.entries({}) {
				{ list: some, unreadable, .. } = piece ? |_| "The folder can't be listed. It may be gone, or the system does not let this application read it."
				found = some.keep_oks(
					|{ name, kind, .. }| match kind {
						File({ size }) if Pictures.is_picture(name) => Ok({ name, bytes: size })
						_ => Err(Other)
					},
				)
				$pictures = $pictures.concat(found)
				$others = $others + unreadable + some.len() - found.len()
			}
			Ok({ pictures: $pictures.sort_with(|a, b| in_order(a.name.with_ascii_lowercased(), b.name.with_ascii_lowercased())), others: $others })
		},
	})

	## A picture for each name, or the reason that there is none. `change` makes
	## a new question of the same names when the folder changed.
	load : Worker.Task({ folder : Files.Folder, names : List(Str), limit : U64, change : U64 }, List(Try(Picture, Str)), Worker.Never)
	load = Worker.task({
		name: "roc-gui/image-library/load",
		run!: |{ folder, names, limit, .. }| {
			var $pictures = []
			for name in names {
				$pictures = $pictures.append(picture!(folder, name, limit))
			}
			Ok($pictures)
		},
	})

	is_picture : Str -> Bool
	is_picture = |name| {
		low = name.with_ascii_lowercased()
		[".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".tif", ".tiff", ".svg"].any(|end| low.ends_with(end))
	}

	## What the first bytes say: the format, and how large the picture is.
	facts : List(U8) -> Try((Str, [Unknown, Pixels(U64, U64)]), [NoPicture])
	facts = |bytes| {
		big = |at| big_16(bytes, at)
		little = |at| (bytes.get(at) ?? 0).to_u64() + (bytes.get(at + 1) ?? 0).to_u64() * 256
		match bytes {
			[0x89, 'P', 'N', 'G', ..] => Ok(("PNG", Pixels(big(16) * 65_536 + big(18), big(20) * 65_536 + big(22))))
			['G', 'I', 'F', '8', ..] => Ok(("GIF", Pixels(little(6), little(8))))
			[0xff, 0xd8, 0xff, ..] => Ok(("JPEG", jpeg_size(bytes)))
			['B', 'M', ..] => Ok(("BMP", Unknown))
			['R', 'I', 'F', 'F', _, _, _, _, 'W', 'E', 'B', 'P', ..] => Ok(("WebP", Unknown))
			['I', 'I', 42, 0, ..] | ['M', 'M', 0, 42, ..] => Ok(("TIFF", Unknown))
			_ => if (Str.from_utf8_lossy(bytes.take_first(1_000)).contains("<svg")) Ok(("SVG", Unknown)) else Err(NoPicture)
		}
	}
}

picture! : Files.Folder, Str, U64 => Try(Pictures.Picture, Str)
picture! = |folder, name, most| {
	file = folder.open_file!(name) ? |_| "It can't be opened"
	if file.size() > most {
		return Err(if (most == Pictures.most) "Too large to be shown" else "Large: open it to see")
	}
	bytes = file.contents!({ max_bytes: most }) ? |_| "It can't be read"
	(kind, size) = Pictures.facts(bytes) ? |_| "This is no picture"
	Ok({ image: Image.from_bytes(bytes), kind, size })
}

big_16 : List(U8), U64 -> U64
big_16 = |bytes, at| (bytes.get(at) ?? 0).to_u64() * 256 + (bytes.get(at + 1) ?? 0).to_u64()

## A JPEG is a row of parts, and the one that starts a frame has its size.
jpeg_size : List(U8) -> [Unknown, Pixels(U64, U64)]
jpeg_size = |bytes| {
	var $at = 2.U64
	while $at + 9 < bytes.len() {
		mark = bytes.get($at + 1) ?? 0
		if bytes.get($at) != Ok(0xff) {
			return Unknown
		}
		if mark >= 0xc0 and mark <= 0xcf and mark != 0xc4 and mark != 0xc8 and mark != 0xcc {
			return Pixels(big_16(bytes, $at + 7), big_16(bytes, $at + 5))
		}
		$at = $at + 2 + big_16(bytes, $at + 2)
	}
	Unknown
}

in_order : Str, Str -> [Before, Same, After]
in_order = |a, b| {
	(x, y) = (a.to_utf8(), b.to_utf8())
	var $at = 0.U64
	while $at < x.len() and x.get($at) == y.get($at) {
		$at = $at + 1
	}
	match (x.get($at), y.get($at)) {
		(Err(_), Err(_)) => Same
		(Err(_), _) => Before
		(_, Err(_)) => After
		(Ok(one), Ok(other)) => if (one < other) Before else After
	}
}

expect Pictures.facts([0x89, 'P', 'N', 'G', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 64, 0, 0, 0, 200]) == Ok(("PNG", Pixels(320, 200)))
expect Pictures.facts([0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 1, 0xff, 0xc0, 0, 17, 8, 0, 200, 1, 64, 3, 1]) == Ok(("JPEG", Pixels(320, 200)))
expect Pictures.facts([0xff, 0xd8, 0xff]) == Ok(("JPEG", Unknown))
expect Pictures.facts("<?xml?><svg>".to_utf8()) == Ok(("SVG", Unknown))
expect Pictures.facts("a note".to_utf8()) == Err(NoPicture)
expect Pictures.is_picture("A.JPG") and !Pictures.is_picture("a.txt")
expect ["b", "a", "ab"].sort_with(in_order) == ["a", "ab", "b"]
