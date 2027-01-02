import Format

## Boot environment facts and declaration limits for programs. Neither
## an entry route nor the reactive store is needed to encode or decode these values.
Boot := [].{

	## An offset table over an inclusive UTC-millisecond span, as boot
	## carries it: the first offset starts at `from_ms`; later offsets start
	## strictly later, and every one lies within the span (`check_zone`).
	ZoneTable : { name : Str, from_ms : I64, until_ms : I64, offsets : List({ from_ms : I64, minutes : I32 }) }

	## The user's UTC offsets over an inclusive millisecond span. Opaque:
	## only boot, which checks the table it reads (`check_zone`), and `utc`
	## make one, so reading it never meets a malformed table and needs no
	## check per call.
	Zone :: ZoneTable.{

		## The zone's name as the host reported it, or `""` when it did not
		## know one.
		name : Zone -> Str
		name = |Zone.(zone)| zone.name

		## Minutes east of UTC at `at_ms`, or `OutsideZone` beyond the span
		## the table covers, where the platform does not guess an offset. A
		## binary search over at most 128 offsets.
		offset_at : Zone, I64 -> Try(I32, [OutsideZone])
		offset_at = |Zone.(zone), at_ms| {
			if at_ms < zone.from_ms or at_ms > zone.until_ms {
				return Err(OutsideZone)
			}
			var $low = 0.U64
			var $high = zone.offsets.len()
			while $low + 1 < $high {
				middle = $low + ($high - $low) // 2
				offset = zone.offsets.get(middle) ?? crash "internal: Zone.offset_at: the middle of a nonempty range has an offset"
				if offset.from_ms <= at_ms {
					$low = middle
				} else {
					$high = middle
				}
			}
			Ok((zone.offsets.get($low) ?? crash "internal: Zone.offset_at: a checked zone has a first offset").minutes)
		}

		## Two zones are equal when they have the same name and the same
		## offsets over the same span: equal zones answer every
		## `offset_at` alike.
		is_eq : _
	}

	## Validation errors for a [ZoneTable].
	ZoneError : [
		NameTooLong,
		SpanInverted,
		OffsetCountOutOfRange,
		FirstOffsetMismatch,
		OffsetOutsideSpan,
		OffsetsNotAscending,
	]

	## Decoding errors within a single boot section body.
	SectionBodyError : [
		TruncatedLength,
		TruncatedText,
		InvalidUtf8,
		ExpectedFlag,
		TrailingBytes,
		PairsWhileUnavailable,
		ExpectedEnvironmentFlag,
		EnvironmentCountOutOfRange,
		MediaCountMismatch,
		LanguageCountOutOfRange,
		LanguageTooLong,
		ZoneOffsetCountOutOfRange,
		InvalidZone(ZoneError),
	]

	## Reason a specific boot section failed validation or decoding.
	SectionErrorReason : [
		MissingSection,
		MissingTag,
		UnexpectedTag({ expected : U8, got : U8 }),
		TruncatedLength,
		TruncatedBody,
		Body(SectionBodyError),
	]

	## Decoding errors for a boot environment payload.
	EnvironmentError : [
		SectionError({ tag : U8, name : Str, reason : SectionErrorReason }),
		TrailingBytes,
	]

	## Validation errors for declared media queries.
	MediaCatalogueError : [TooManyQueries(Str), InvalidQueryLength(Str), DuplicateQuery(Str)]

	## Validation errors for boot storage and environment keys against the declarations.
	KeyCheckError : [UndeclaredLocalKey(Str), UndeclaredSessionKey(Str), UndeclaredEnvVar(Str)]

	## Format a [ZoneError] for a contract diagnostic.
	format_zone_error : ZoneError -> Str
	format_zone_error = |err| match err {
		NameTooLong => "zone name exceeds 64 UTF-8 bytes"
		SpanInverted => "zone span starts after it ends"
		OffsetCountOutOfRange => "expected 1 to 128 zone offsets"
		FirstOffsetMismatch => "first zone offset must start at from_ms"
		OffsetOutsideSpan => "zone offset starts outside the span"
		OffsetsNotAscending => "zone offsets must start in strictly ascending order"
	}

	## Format an [EnvironmentError] for a contract diagnostic.
	format_environment_error : EnvironmentError -> Str
	format_environment_error = |err| match err {
		TrailingBytes => "contract: boot trailing bytes or unknown section"
		SectionError({ tag, name, reason }) => {
			context = "contract: boot section ${tag.to_str()} (${name})"
			detail = match reason {
				MissingSection => "missing section"
				MissingTag => "missing tag"
				UnexpectedTag({ expected, got }) => "expected tag ${expected.to_str()}, got ${got.to_str()} (unknown, repeated or out-of-order section)"
				TruncatedLength => "truncated length"
				TruncatedBody => "truncated body"
				Body(body_err) => format_section_body_error(body_err)
			}
			"${context} ${detail}"
		}
	}

	## Format a [MediaCatalogueError] for a contract diagnostic.
	format_media_catalogue_error : MediaCatalogueError -> Str
	format_media_catalogue_error = |err| match err {
		TooManyQueries(query) => "contract: more than 32 declared media queries (query \"${query}\" is over the bound)"
		InvalidQueryLength(query) => "contract: media query \"${query}\" must be 1 to 256 UTF-8 bytes"
		DuplicateQuery(query) => "contract: media query \"${query}\" is declared twice"
	}

	## Format a [KeyCheckError] for a contract diagnostic.
	format_key_check_error : KeyCheckError -> Str
	format_key_check_error = |err| match err {
		UndeclaredLocalKey(key) => "contract: boot section 2 (local-storage) pair for undeclared key \"${key}\""
		UndeclaredSessionKey(key) => "contract: boot section 11 (session-storage) pair for undeclared key ${Str.inspect(key)}"
		UndeclaredEnvVar(key) => "contract: boot section 12 (environment) pair for undeclared key ${Str.inspect(key)}"
	}

	## For boot and its harnesses: the zone a checked table describes, or
	## why the table is not one. The only way to make a zone from data.
	zone_from : ZoneTable -> Try(Zone, ZoneError)
	zone_from = |held| check_zone(held).map_ok(|_| Zone.(held))

	## For writers of boot bytes and their harnesses: the table a zone holds.
	zone_table : Zone -> ZoneTable
	zone_table = |Zone.(held)| held

	## For tests of boot's refusals only: a zone from a table that is not
	## checked, so a malformed one can be written and read back.
	zone_unchecked : ZoneTable -> Zone
	zone_unchecked = |held| Zone.(held)

	## UTC has no transitions and is valid for every I64 wall-clock timestamp.
	utc : Zone
	utc = Zone.({ name: "UTC", from_ms: -9223372036854775808, until_ms: 9223372036854775807, offsets: [{ from_ms: -9223372036854775808, minutes: 0 }] })

	## Facts decoded for a boot-based first render or an environment result:
	## the initial route, declared storage keys' values (missing keys are absent),
	## connectivity and visibility flags, declared media query values, wall time,
	## entropy seed, languages, region, time zone, declared session keys and environment
	## variables. All fields have defaults: a URL of
	## `/`, empty available storage, online and visible, with no media queries,
	## wall time and seed zero, English as in the United States, full-range UTC. Each returned record is an immutable sample; another
	## environment request samples again, and timers supply time through timer or interval requests.
	Facts := {
		url : Str ?? "/",
		storage : List((Str, Str)) ?? [],
		online : Bool ?? True,
		visible : Bool ?? True,
		storage_available : Bool ?? True,
		session : List((Str, Str)) ?? [],
		session_available : Bool ?? True,
		env : List((Str, Str)) ?? [],
		media : List((Str, Bool)) ?? [],
		now_ms : I64 ?? 0,
		seed : U128 ?? 0,
		languages : List(Str) ?? ["en-US"],
		region : Format.Region ?? Format.en_us,
		zone : Zone ?? utc,
	}.{

		## Compare all boot facts, including initial storage,
		## when a test needs to assert an exact starting context.
		is_eq : _
	}

	## Values read at boot are declared here; worker tasks are added with
	## `with_workers`. Defaults let a caller name only what differs. `zone_days`
	## declares the zone probe span on each side of mount (default 366, at most
	## 7305); zero requests only the offset at mount. `max_inflight` is how many
	## requests may be open: one more is answered `Refused` and not made. As many
	## subscriptions may be open besides.
	ProgramProps := {
		storage_keys : List(Str) ?? [],
		max_inflight : U64 ?? 32,
		media : List(Str) ?? [],
		zone_days : U16 ?? 366,
		session_keys : List(Str) ?? [],
		env_vars : List(Str) ?? [],
	}

	## Decode app-visible boot sections after the engine framing has been separated.
	read_environment : List(U8), List(Str) -> Try(Facts, EnvironmentError)
	read_environment = |bytes, queries| read_sections(bytes, queries, Mount)

	## A snapshot ends with session storage. Environment variables belong to mount.
	read_snapshot : List(U8), List(Str) -> Try(Facts, EnvironmentError)
	read_snapshot = |bytes, queries| read_sections(bytes, queries, Snapshot)

	read_sections : List(U8), List(Str), [Mount, Snapshot] -> Try(Facts, EnvironmentError)
	read_sections = |bytes, queries, frame| {
		initial : Facts
		initial = { media: queries.map(|query| (query, False)) }
		var $boot = initial
		if frame == Mount and bytes.is_empty() {
			return Ok($boot)
		}
		var $at = 0.U64
		for section in boot_sections(queries) {
			if frame == Snapshot and section.tag == 12 {
				break
			}
			if $at == bytes.len() {
				return Err(SectionError({ tag: section.tag, name: section.name, reason: MissingSection }))
			}
			tag = bytes.get($at) ? |_| SectionError({ tag: section.tag, name: section.name, reason: MissingTag })
			if tag != section.tag {
				return Err(SectionError({ tag: section.tag, name: section.name, reason: UnexpectedTag({ expected: section.tag, got: tag }) }))
			}
			length = boot_u32(bytes, $at + 1) ? |_| SectionError({ tag: section.tag, name: section.name, reason: TruncatedLength })
			start = $at + 5
			if length.to_u64() > bytes.len() - start {
				return Err(SectionError({ tag: section.tag, name: section.name, reason: TruncatedBody }))
			}
			$boot = (section.read)($boot, bytes.sublist({ start, len: length.to_u64() })) ? |reason| SectionError({ tag: section.tag, name: section.name, reason: Body(reason) })
			$at = start + length.to_u64()
		}
		if $at != bytes.len() {
			return Err(TrailingBytes)
		}
		Ok($boot)
	}

	## Encode only the declared app-visible facts, without mount or startup data.
	write_environment : Facts -> List(U8)
	write_environment = |boot| {
		session = write_snapshot(boot)
		env = boot.env.fold(put_u32([1], boot.env.len().to_u32_wrap()), |bytes, (key, value)| put_str(put_str(bytes, key), value))
		put_section(session, 12, env)
	}

	## Encode the facts common to a mount and an environment snapshot.
	write_snapshot : Facts -> List(U8)
	write_snapshot = |boot| {
		location = put_section([], 1, put_str([], boot.url))
		var $storage = put_u32([if (boot.storage_available) 1 else 0], boot.storage.len().to_u32_wrap())
		for (key, value) in boot.storage {
			$storage = put_str(put_str($storage, key), value)
		}
		local = put_section(location, 2, $storage)
		online = put_section(local, 3, [if (boot.online) 1 else 0])
		visible = put_section(online, 4, [if (boot.visible) 1 else 0])
		region = put_section(visible, 5, put_region(Format.conventions(boot.region)))
		media = put_section(region, 6, boot.media.map(|(_, matches)| if (matches) 1 else 0))
		time = put_section(media, 7, put_u64([], boot.now_ms.to_u64_wrap()))
		seed = put_section(time, 8, put_u128([], boot.seed))
		languages = boot.languages.fold(put_u32([], boot.languages.len().to_u32_wrap()), put_str)
		zone = Boot.zone_table(boot.zone)
		var $offsets = put_u32(put_u64(put_u64(put_str([], zone.name), zone.from_ms.to_u64_wrap()), zone.until_ms.to_u64_wrap()), zone.offsets.len().to_u32_wrap())
		for offset in zone.offsets {
			$offsets = put_u32(put_u64($offsets, offset.from_ms.to_u64_wrap()), offset.minutes.to_u32_wrap())
		}
		zone_bytes = put_section(put_section(seed, 9, languages), 10, $offsets)
		body = boot.session.fold(put_u32([if (boot.session_available) 1 else 0], boot.session.len().to_u32_wrap()), |bytes, (key, value)| put_str(put_str(bytes, key), value))
		put_section(zone_bytes, 11, body)
	}

	## The boot value of a declared storage key, or `Missing` if it has none.
	boot_storage : Facts, Str -> Try(Str, [Missing])
	boot_storage = |boot, key| match boot.storage.find_first(|(k, _)| k == key) {
		Ok((_, v)) => Ok(v)
		Err(_) => Err(Missing)
	}

	## The session draft read before mount, or `Missing` when that key was absent.
	boot_session : Facts, Str -> Try(Str, [Missing])
	boot_session = |boot, key| match boot.session.find_first(|(name, _)| name == key) {
		Ok((_, value)) => Ok(value)
		Err(_) => Err(Missing)
	}

	## The value of a declared environment variable at boot. `Missing` means
	## unset or undeclared; a variable set to an empty string returns `Ok("")`.
	boot_env : Facts, Str -> Try(Str, [Missing])
	boot_env = |boot, key| match boot.env.find_first(|(name, _)| name == key) {
		Ok((_, value)) => Ok(value)
		Err(_) => Err(Missing)
	}

	## The match state of a declared media query.
	boot_media : Facts, Str -> Try(Bool, [Undeclared])
	boot_media = |boot, query| match boot.media.find_first(|(name, _)| name == query) {
		Ok((_, matches)) => Ok(matches)
		Err(_) => Err(Undeclared)
	}

	## A location supplied by the host, or `NoUrl` for the default location.
	boot_url : Facts -> Try(Str, [NoUrl])
	boot_url = |boot| if (boot.url == "/" or boot.url.is_empty()) Err(NoUrl) else Ok(boot.url)

	## Validate program text before mounting: at most 32 distinct nonempty
	## media queries, each no longer than 256 UTF-8 bytes.
	media_catalogue : List(Str) -> Try(List(Str), MediaCatalogueError)
	media_catalogue = |queries| {
		var $seen = []
		for query in queries {
			if $seen.len() >= 32 {
				return Err(TooManyQueries(query))
			}
			if query.is_empty() or query.count_utf8_bytes() > 256 {
				return Err(InvalidQueryLength(query))
			}
			if $seen.contains(query) {
				return Err(DuplicateQuery(query))
			}
			$seen = $seen.append(query)
		}
		Ok(queries)
	}

	## Reject storage or environment keys the program did not declare.
	check_keys : Facts, { local_keys : List(Str), session_keys : List(Str), env_vars : List(Str) } -> Try({}, KeyCheckError)
	check_keys = |boot, { local_keys, session_keys, env_vars }| {
		check_boot_keys(boot, local_keys) ? |UndeclaredLocalKey(key)| UndeclaredLocalKey(key)
		for (key, _) in boot.session {
			if !session_keys.contains(key) {
				return Err(UndeclaredSessionKey(key))
			}
		}
		for (key, _) in boot.env {
			if !env_vars.contains(key) {
				return Err(UndeclaredEnvVar(key))
			}
		}
		Ok({})
	}
}

format_section_body_error : Boot.SectionBodyError -> Str
format_section_body_error = |err| match err {
	TruncatedLength => "truncated length"
	TruncatedText => "truncated text"
	InvalidUtf8 => "text is not UTF-8"
	ExpectedFlag => "expected a flag (0 or 1)"
	TrailingBytes => "unexpected trailing bytes in body"
	PairsWhileUnavailable => "pairs while storage is unavailable"
	ExpectedEnvironmentFlag => "expected environment flag 1"
	EnvironmentCountOutOfRange => "expected at most 64 environment variables"
	MediaCountMismatch => "media flag count differs from declared query count"
	LanguageCountOutOfRange => "expected 1 to 16 languages"
	LanguageTooLong => "language exceeds 64 UTF-8 bytes"
	ZoneOffsetCountOutOfRange => "expected 1 to 128 zone offsets"
	InvalidZone(zone_err) => Boot.format_zone_error(zone_err)
}

## The ten digits, the signs and sizes of numbers, and then the patterns and words of a
## date and a time.
put_region : Format.Conventions -> List(U8)
put_region = |c| {
	signs = [c.decimal, c.grouping, c.minus].fold(c.digits.fold([], put_str), put_str)
	sizes = [c.last_group, c.other_groups, c.least_before].fold(signs, |bytes, size| bytes.append(size.to_u8_wrap()))
	[c.morning, c.afternoon].fold(c.months.fold(put_str(put_str(sizes, c.date), c.time), put_str), put_str)
}

take_strs : List(U8), U64, U64 -> Try((List(Str), U64), Boot.SectionBodyError)
take_strs = |body, from, count| {
	var $at = from
	var $strs = List.with_capacity(count)
	while $strs.len() < count {
		(text, after) = boot_str(body, $at) ? lift_str_err
		$strs = $strs.append(text)
		$at = after
	}
	Ok(($strs, $at))
}

put_u32 : List(U8), U32 -> List(U8)
put_u32 = |buf, v| buf.append(v.to_u8_wrap()).append(v.shr_zf_wrap(8).to_u8_wrap()).append(v.shr_zf_wrap(16).to_u8_wrap()).append(v.shr_zf_wrap(24).to_u8_wrap())

put_u64 : List(U8), U64 -> List(U8)
put_u64 = |buf, v| put_u32(put_u32(buf, v.to_u32_wrap()), v.shr_zf_wrap(32).to_u32_wrap())

put_str : List(U8), Str -> List(U8)
put_str = |buf, s| {
	var $b = put_u32(buf, s.count_utf8_bytes().to_u32_wrap())
	for byte in s.iter_utf8() {
		$b = $b.append(byte)
	}
	$b
}

## The boot section decoders consume bounded bodies, so a malformed field
## cannot shift the following section. Every nonempty payload must contain
## each row, in order.
boot_sections : List(Str) -> List({ tag : U8, name : Str, read : Boot.Facts, List(U8) -> Try(Boot.Facts, Boot.SectionBodyError) })
boot_sections = |queries| [
	{
		tag: 1,
		name: "location",
		read: |boot, body| {
			(url, at) = boot_str(body, 0) ? lift_str_err
			boot_end(body, at) ? |_| TrailingBytes
			Ok({ ..boot, url })
		},
	},
	{
		tag: 2,
		name: "local-storage",
		read: |boot, body| {
			{ pairs, available } = read_storage_pairs(body)?
			Ok({ ..boot, storage: pairs, storage_available: available })
		},
	},
	{
		tag: 3,
		name: "connectivity",
		read: |boot, body| {
			online = boot_flag(body, 0) ? |_| ExpectedFlag
			boot_end(body, 1) ? |_| TrailingBytes
			Ok({ ..boot, online })
		},
	},
	{
		tag: 4,
		name: "visibility",
		read: |boot, body| {
			visible = boot_flag(body, 0) ? |_| ExpectedFlag
			boot_end(body, 1) ? |_| TrailingBytes
			Ok({ ..boot, visible })
		},
	},
	{
		tag: 5,
		name: "region",
		read: |boot, body| {
			(digits, after_digits) = take_strs(body, 0, 10)?
			(decimal, after_decimal) = boot_str(body, after_digits) ? lift_str_err
			(grouping, after_grouping) = boot_str(body, after_decimal) ? lift_str_err
			(minus, at) = boot_str(body, after_grouping) ? lift_str_err
			last_group = (body.get(at) ? |_| TruncatedLength).to_u64()
			other_groups = (body.get(at + 1) ? |_| TruncatedLength).to_u64()
			least_before = (body.get(at + 2) ? |_| TruncatedLength).to_u64()
			(date, after_date) = boot_str(body, at + 3) ? lift_str_err
			(time, after_time) = boot_str(body, after_date) ? lift_str_err
			(months, after_months) = take_strs(body, after_time, 12)?
			(morning, after_morning) = boot_str(body, after_months) ? lift_str_err
			(afternoon, end) = boot_str(body, after_morning) ? lift_str_err
			boot_end(body, end) ? |_| TrailingBytes
			Ok({ ..boot, region: Format.region({ digits, decimal, grouping, minus, last_group, other_groups, least_before, date, time, months, morning, afternoon }) })
		},
	},
	{
		tag: 6,
		name: "media",
		read: |boot, body| {
			if body.len() != queries.len() {
				return Err(MediaCountMismatch)
			}
			var $pairs = []
			var $at = 0.U64
			for query in queries {
				matches = boot_flag(body, $at) ? |_| ExpectedFlag
				$pairs = $pairs.append((query, matches))
				$at = $at + 1
			}
			Ok({ ..boot, media: $pairs })
		},
	},
	{
		tag: 7,
		name: "time",
		read: |boot, body| {
			now_ms = (boot_u64(body, 0) ? |_| TruncatedLength).to_i64_wrap()
			boot_end(body, 8) ? |_| TrailingBytes
			Ok({ ..boot, now_ms })
		},
	},
	{
		tag: 8,
		name: "seed",
		read: |boot, body| {
			low = (boot_u64(body, 0) ? |_| TruncatedLength).to_u128()
			high = (boot_u64(body, 8) ? |_| TruncatedLength).to_u128()
			boot_end(body, 16) ? |_| TrailingBytes
			Ok({ ..boot, seed: low + high.shl_wrap(64) })
		},
	},
	{
		tag: 9,
		name: "languages",
		read: |boot, body| {
			count = (boot_u32(body, 0) ? |_| TruncatedLength).to_u64()
			if count == 0 or count > 16 {
				return Err(LanguageCountOutOfRange)
			}
			var $at = 4.U64
			var $languages = []
			while $languages.len() < count {
				(language, after) = boot_str(body, $at) ? lift_str_err
				if language.count_utf8_bytes() > 64 {
					return Err(LanguageTooLong)
				}
				$languages = $languages.append(language)
				$at = after
			}
			boot_end(body, $at) ? |_| TrailingBytes
			Ok({ ..boot, languages: $languages })
		},
	},
	{
		tag: 10,
		name: "time-zone",
		read: |boot, body| {
			(name, after_name) = boot_str(body, 0) ? lift_str_err
			from_ms = (boot_u64(body, after_name) ? |_| TruncatedLength).to_i64_wrap()
			until_ms = (boot_u64(body, after_name + 8) ? |_| TruncatedLength).to_i64_wrap()
			count = (boot_u32(body, after_name + 16) ? |_| TruncatedLength).to_u64()
			if count == 0 or count > 128 {
				return Err(ZoneOffsetCountOutOfRange)
			}
			var $at = after_name + 20
			var $offsets = []
			while $offsets.len() < count {
				start = (boot_u64(body, $at) ? |_| TruncatedLength).to_i64_wrap()
				minutes = (boot_u32(body, $at + 8) ? |_| TruncatedLength).to_i32_wrap()
				$offsets = $offsets.append({ from_ms: start, minutes })
				$at = $at + 12
			}
			boot_end(body, $at) ? |_| TrailingBytes
			zone = Boot.zone_from({ name, from_ms, until_ms, offsets: $offsets }) ? |err| InvalidZone(err)
			Ok({ ..boot, zone })
		},
	},
	{
		tag: 11,
		name: "session-storage",
		read: |boot, body| {
			{ pairs, available } = read_storage_pairs(body)?
			Ok({ ..boot, session: pairs, session_available: available })
		},
	},
	{
		tag: 12,
		name: "environment",
		read: |boot, body| {
			if !(boot_flag(body, 0) ? |_| ExpectedEnvironmentFlag) {
				return Err(ExpectedEnvironmentFlag)
			}
			count = (boot_u32(body, 1) ? |_| TruncatedLength).to_u64()
			if count > 64 {
				return Err(EnvironmentCountOutOfRange)
			}
			var $at = 5.U64
			var $pairs = List.with_capacity(count)
			for _ in (0.U64).until(count) {
				(key, next) = boot_str(body, $at) ? lift_str_err
				(value, end) = boot_str(body, next) ? lift_str_err
				if value.count_utf8_bytes() <= 32_768 {
					$pairs = $pairs.append((key, value))
				}
				$at = end
			}
			boot_end(body, $at) ? |_| TrailingBytes
			Ok({ ..boot, env: $pairs })
		},
	},
]

lift_str_err : [TruncatedLength, TruncatedText, InvalidUtf8] -> Boot.SectionBodyError
lift_str_err = |err| match err {
	TruncatedLength => TruncatedLength
	TruncatedText => TruncatedText
	InvalidUtf8 => InvalidUtf8
}

read_storage_pairs : List(U8) -> Try({ pairs : List((Str, Str)), available : Bool }, Boot.SectionBodyError)
read_storage_pairs = |body| {
	available = boot_flag(body, 0) ? |_| ExpectedFlag
	count = (boot_u32(body, 1) ? |_| TruncatedLength).to_u64()
	var $at = 5.U64
	# Each pair needs at least two u32 string lengths after the header.
	var $pairs = List.with_capacity(count.min((body.len() - $at) // 8))
	var $index = 0.U64
	while $index < count {
		(key, next) = boot_str(body, $at) ? lift_str_err
		(value, end) = boot_str(body, next) ? lift_str_err
		$pairs = $pairs.append((key, value))
		$at = end
		$index = $index + 1
	}
	boot_end(body, $at) ? |_| TrailingBytes
	if !available and !$pairs.is_empty() {
		return Err(PairsWhileUnavailable)
	}
	Ok({ pairs: $pairs, available })
}

check_zone : Boot.ZoneTable -> Try({}, Boot.ZoneError)
check_zone = |zone| {
	if zone.name.count_utf8_bytes() > 64 {
		return Err(NameTooLong)
	}
	if zone.from_ms > zone.until_ms {
		return Err(SpanInverted)
	}
	if zone.offsets.is_empty() or zone.offsets.len() > 128 {
		return Err(OffsetCountOutOfRange)
	}
	first = zone.offsets.first() ?? crash "internal: zone has no first offset"
	if first.from_ms != zone.from_ms {
		return Err(FirstOffsetMismatch)
	}
	var $previous = zone.from_ms
	var $first = True
	for offset in zone.offsets {
		if offset.from_ms < zone.from_ms or offset.from_ms > zone.until_ms {
			return Err(OffsetOutsideSpan)
		}
		if !$first and offset.from_ms <= $previous {
			return Err(OffsetsNotAscending)
		}
		$first = False
		$previous = offset.from_ms
	}
	Ok({})
}

boot_u64 : List(U8), U64 -> Try(U64, [TruncatedLength])
boot_u64 = |bytes, at| {
	low = boot_u32(bytes, at)?.to_u64()
	high = boot_u32(bytes, at + 4)?.to_u64()
	Ok(low + high.shl_wrap(32))
}

put_u128 : List(U8), U128 -> List(U8)
put_u128 = |bytes, seed| {
	var $bytes = bytes
	var $seed = seed
	var $index = 0.U64
	while $index < 16 {
		$bytes = $bytes.append($seed.to_u8_wrap())
		$seed = $seed.shr_zf_wrap(8)
		$index = $index + 1
	}
	$bytes
}

boot_u32 : List(U8), U64 -> Try(U32, [TruncatedLength])
boot_u32 = |bytes, at| match bytes.sublist({ start: at, len: 4 }) {
	[a, b, c, d] => Ok(a.to_u32() + b.to_u32().shl_wrap(8) + c.to_u32().shl_wrap(16) + d.to_u32().shl_wrap(24))
	_ => Err(TruncatedLength)
}

boot_str : List(U8), U64 -> Try((Str, U64), [TruncatedLength, TruncatedText, InvalidUtf8])
boot_str = |bytes, at| {
	count = (boot_u32(bytes, at) ? |_| TruncatedLength).to_u64()
	start = at + 4
	if count > bytes.len() - start {
		return Err(TruncatedText)
	}
	text = Str.from_utf8(bytes.sublist({ start, len: count })) ? |_| InvalidUtf8
	Ok((text, start + count))
}

boot_flag : List(U8), U64 -> Try(Bool, [ExpectedFlag])
boot_flag = |bytes, at| match bytes.get(at) {
	Ok(0) => Ok(False)
	Ok(1) => Ok(True)
	_ => Err(ExpectedFlag)
}

boot_end : List(U8), U64 -> Try({}, [TrailingBytes])
boot_end = |bytes, at| if (at == bytes.len()) Ok({}) else Err(TrailingBytes)

put_section : List(U8), U8, List(U8) -> List(U8)
put_section = |bytes, tag, body| put_u32(bytes.append(tag), body.len().to_u32_wrap()).concat(body)

check_boot_keys : Boot.Facts, List(Str) -> Try({}, [UndeclaredLocalKey(Str)])
check_boot_keys = |boot, keys| {
	for (key, _) in boot.storage {
		if !keys.contains(key) {
			return Err(UndeclaredLocalKey(key))
		}
	}
	Ok({})
}

expect {
	boot = read_default([])?
	partial : Boot.Facts
	partial = { url: "/a" }
	{ boot, partial } == { boot: Boot.Facts.{}, partial: Boot.Facts.{ url: "/a", online: True, visible: True, storage_available: True, storage: [] } }
}

## Every accepted nonempty payload is the exact encoding of its boot value.
expect {
	boot : Boot.Facts
	boot = { url: "/a?q#b", storage: [("theme", "")], online: False, visible: False }
	encoded = Boot.write_environment(boot)
	decoded = read_default(encoded)?
	{ boot: decoded, bytes: Boot.write_environment(decoded) } == { boot, bytes: encoded }
}

## Sections reject unknown, repeated, out-of-order and missing tags.
expect {
	location = put_section([], 1, put_str([], "/"))
	local = put_section([], 2, put_u32([1], 0))
	actual = [Boot.read_environment([9], []), Boot.read_environment(location.concat(location), []), Boot.read_environment(local, []), Boot.read_environment(location, [])].map(|res| res.map_err(Boot.format_environment_error))
	actual == [
		Err("contract: boot section 1 (location) expected tag 1, got 9 (unknown, repeated or out-of-order section)"),
		Err("contract: boot section 2 (local-storage) expected tag 2, got 1 (unknown, repeated or out-of-order section)"),
		Err("contract: boot section 1 (location) expected tag 1, got 2 (unknown, repeated or out-of-order section)"),
		Err("contract: boot section 2 (local-storage) missing section"),
	]
}

## Lengths, UTF-8 and trailing bytes are checked inside their owning section.
expect {
	actual = [Boot.read_environment([1], []), Boot.read_environment([1, 9, 0, 0, 0], []), Boot.read_environment(put_section([], 1, put_str([], "/").append(0)), []), Boot.read_environment(put_section([], 1, [1, 0, 0, 0, 255]), [])].map(|res| res.map_err(Boot.format_environment_error))
	actual == [
		Err("contract: boot section 1 (location) truncated length"),
		Err("contract: boot section 1 (location) truncated body"),
		Err("contract: boot section 1 (location) unexpected trailing bytes in body"),
		Err("contract: boot section 1 (location) text is not UTF-8"),
	]
}

## A storage count cannot reserve more pairs than the section can hold.
expect {
	body = [1, 255, 255, 255, 255]
	location = put_section([], 1, put_str([], "/"))
	local = put_section(location, 2, body)
	defaults : Boot.Facts
	defaults = {}
	# The default session and environment sections each have five-byte bodies.
	session = put_section(Boot.write_environment(defaults).drop_last(20), 11, body)
	(Boot.read_environment(local, []), Boot.read_environment(session, [])) == (
		Err(SectionError({ tag: 2, name: "local-storage", reason: Body(TruncatedLength) })),
		Err(SectionError({ tag: 11, name: "session-storage", reason: Body(TruncatedLength) })),
	)
}

## Unavailable storage cannot carry pairs, and undeclared keys are refused.
expect {
	boot : Boot.Facts
	boot = { storage: [("secret", "value")] }
	unavailable = Boot.write_environment({ ..boot, storage_available: False })
	{
		unavailable: read_default(unavailable).map_err(Boot.format_environment_error),
		undeclared: check_boot_keys(boot, []).map_err(|UndeclaredLocalKey(k)| Boot.format_key_check_error(UndeclaredLocalKey(k))),
		declared: check_boot_keys(boot, ["secret", "secret"]),
	} == {
		unavailable: Err("contract: boot section 2 (local-storage) pairs while storage is unavailable"),
		undeclared: Err("contract: boot section 2 (local-storage) pair for undeclared key \"secret\""),
		declared: Ok({}),
	}
}

## Media boot flags retain the declared order, and empty bytes default to False.
expect {
	queries = ["(prefers-color-scheme: dark)", "(prefers-reduced-motion: reduce)"]
	boot : Boot.Facts
	boot = { media: [(queries.get(0)?, True), (queries.get(1)?, False)] }
	decoded = Boot.read_environment(Boot.write_environment(boot), queries)?
	defaults = Boot.read_environment([], queries)?
	{ values: decoded.media, defaults: defaults.media, undeclared: Boot.boot_media(decoded, "absent") } == {
		values: boot.media,
		defaults: [(queries.get(0)?, False), (queries.get(1)?, False)],
		undeclared: Err(Undeclared),
	}
}

## A media body has one strict flag per declared query, with no ignored tail.
expect {
	bytes = Boot.write_environment({ media: [("a", True)] })
	flag = 37 + 5 + put_region(Format.conventions(Format.en_us)).len()
	[Boot.read_environment(bytes, []).is_err(), Boot.read_environment(bytes, ["a", "b"]).is_err(), Boot.read_environment(bytes.take_first(flag).append(2).concat(bytes.drop_first(flag + 1)), ["a"]).is_err(), Boot.read_environment(bytes.append(0), ["a"]).is_err()] == [True, True, True, True]
}

## The media query catalog rejects duplicates and oversize declarations.
expect {
	var $queries = []
	for index in 0.U64..<32 {
		$queries = $queries.append("q${index.to_str()}")
	}
	queries = $queries
	{ full: Boot.media_catalogue(queries).is_ok(), excess: Boot.media_catalogue(queries.append("last")).is_err(), empty: Boot.media_catalogue([""]).is_err(), long: Boot.media_catalogue([Str.repeat("x", 257)]).is_err(), duplicate: Boot.media_catalogue(["a", "a"]).is_err() } == {
		full: True,
		excess: True,
		empty: True,
		long: True,
		duplicate: True,
	}
}

## Signed wall time, all seed bits and bounded author data survive the wire.
expect {
	boot : Boot.Facts
	boot = { now_ms: -9223372036854775808, seed: 340282366920938463463374607431768211455, languages: ["", "en-AU"], zone: Boot.zone_unchecked({ name: "test", from_ms: -100, until_ms: 100, offsets: [{ from_ms: -100, minutes: -60 }, { from_ms: 0, minutes: 90 }] }) }
	read_default(Boot.write_environment(boot)) == Ok(boot)
}

## A region survives the wire, and a section that ends early is refused.
expect {
	c = Format.conventions(Format.en_us)
	region = Format.region({ ..c, digits: ["٠", "١", "٢", "٣", "٤", "٥", "٦", "٧", "٨", "٩"], decimal: "٫", other_groups: 2, least_before: 2, date: "d. MMM y", time: "HH:mm", months: c.months.map(|name| "${name}é") })
	body = put_region(Format.conventions(region))
	boot : Boot.Facts
	boot = { region, now_ms: 7 }
	read = |bytes| read_default(put_section(Boot.write_snapshot(boot).take_first(32), 5, bytes)).map_err(Boot.format_environment_error)
	read_default(Boot.write_environment(boot)) == Ok(boot)
		and read(body.drop_last(1)) == Err("contract: boot section 5 (region) truncated text")
		and read(body.append(0)) == Err("contract: boot section 5 (region) unexpected trailing bytes in body")
}

## Zone lookup includes both endpoints and rejects malformed tables.
expect {
	zone = Boot.zone_from({ name: "test", from_ms: -100.I64, until_ms: 100.I64, offsets: [{ from_ms: -100.I64, minutes: -60.I32 }, { from_ms: 0.I64, minutes: 90.I32 }] })?
	[-101.I64, -100, -1, 0, 100, 101].map(|at| zone.offset_at(at)) == [Err(OutsideZone), Ok(-60), Ok(-60), Ok(90), Ok(90), Err(OutsideZone)]
		and Boot.utc.offset_at(-9223372036854775808) == Ok(0)
		and Boot.utc.offset_at(9223372036854775807) == Ok(0)
		and Boot.zone_from({ name: "x", from_ms: 0, until_ms: 1, offsets: [{ from_ms: 1, minutes: 0 }] }).is_err()
}

## Boot rejects malformed language and zone facts instead of repairing them.
expect {
	base : Boot.Facts
	base = {}
	utc_table = Boot.zone_table(Boot.utc)
	bad = [
		{ ..base, languages: [] },
		{ ..base, languages: List.repeat("x", 17) },
		{ ..base, languages: [Str.repeat("λ", 33)] },
		{ ..base, zone: Boot.zone_unchecked({ ..utc_table, name: Str.repeat("x", 65) }) },
		{ ..base, zone: Boot.zone_unchecked({ ..utc_table, from_ms: 1, until_ms: 0 }) },
		{ ..base, zone: Boot.zone_unchecked({ ..utc_table, offsets: [] }) },
		{ ..base, zone: Boot.zone_unchecked({ ..utc_table, offsets: [{ from_ms: 0, minutes: 0 }] }) },
		{ ..base, zone: Boot.zone_unchecked({ name: "x", from_ms: 0, until_ms: 1, offsets: [{ from_ms: 0, minutes: 0 }, { from_ms: 0, minutes: 1 }] }) },
		{ ..base, zone: Boot.zone_unchecked({ name: "x", from_ms: 0, until_ms: 1, offsets: [{ from_ms: 0, minutes: 0 }, { from_ms: 2, minutes: 1 }] }) },
	]
	bad.all(|boot| read_default(Boot.write_environment(boot)).is_err()) and read_default(Boot.write_environment({ zone: Boot.zone_unchecked({ name: "", from_ms: 0, until_ms: 0, offsets: [{ from_ms: 0, minutes: -2147483648 }] }) })).is_ok()
}

## Session values retain their own availability, independent of local storage.
expect {
	boot = read_default(Boot.write_environment({ storage: [("saved", "old")], session: [("draft", "new λ")] }))?
	{ session: Boot.boot_session(boot, "draft"), local: Boot.boot_storage(boot, "saved"), missing: Boot.boot_session(boot, "absent"), unavailable: read_default(Boot.write_environment({ session_available: False, session: [("draft", "x")] })).is_err() } == { session: Ok("new λ"), local: Ok("old"), missing: Err(Missing), unavailable: True }
}

read_default : List(U8) -> Try(Boot.Facts, Boot.EnvironmentError)
read_default = |bytes| Boot.read_environment(bytes, [])

## Launch variables preserve exact case and empty values. Oversized values
## are omitted, while the 32 KiB UTF-8 boundary is accepted.
expect {
	edge = Str.join_with(List.repeat("é", 16_384), "")
	boot = read_default(Boot.write_environment({ env: [("APP_FLAG", ""), ("app_flag", "on"), ("LIMIT", edge), ("TOO_LONG", edge.concat("x"))] }))?
	[
		Boot.boot_env(boot, "APP_FLAG"),
		Boot.boot_env(boot, "app_flag"),
		Boot.boot_env(boot, "App_Flag"),
		Boot.boot_env(boot, "LIMIT"),
		Boot.boot_env(boot, "TOO_LONG"),
	] == [Ok(""), Ok("on"), Err(Missing), Ok(edge), Err(Missing)]
		and Boot.check_keys(boot, { local_keys: [], session_keys: [], env_vars: ["APP_FLAG", "app_flag"] }) == Err(UndeclaredEnvVar("LIMIT"))
}

## Malformed environment sections report a typed error at section 12.
expect {
	prefix = Boot.write_environment(Boot.Facts.{}).drop_last(10)
	good = put_str(put_u32([1], 1), "APP_FLAG")
	invalid_utf8 = put_u32(good, 1).append(255)
	[
		invalid_utf8,
		invalid_utf8.drop_last(1),
		put_u32([1], 65),
		put_u32([0], 0),
	].map(|body| Boot.read_environment(put_section(prefix, 12, body), []).map_err(Boot.format_environment_error)) == [
		Err("contract: boot section 12 (environment) text is not UTF-8"),
		Err("contract: boot section 12 (environment) truncated text"),
		Err("contract: boot section 12 (environment) expected at most 64 environment variables"),
		Err("contract: boot section 12 (environment) expected environment flag 1"),
	]
}
