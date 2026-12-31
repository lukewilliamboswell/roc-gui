import pf.Input

## The settings, what their saved words mean, and which of them a search finds.
Settings := [].{

	Section : [Appearance, Reading, Dates, Closing, Profile]

	## One row of the window. `name` is what a person reads and searches.
	Setting : { key : Str, section : Section, name : Str, summary : Str }

	sections : List(Section)
	sections = [Appearance, Reading, Dates, Closing, Profile]

	section_name : Section -> Str
	section_name = |section| match section {
		Appearance => "Appearance"
		Reading => "Reading"
		Dates => "Dates and times"
		Closing => "Closing"
		Profile => "Profile"
	}

	theme : Setting
	theme = { key: "theme", section: Appearance, name: "Theme", summary: "Light, dark, or as the system is" }

	text_size : Setting
	text_size = { key: "text-size", section: Appearance, name: "Text size", summary: "The size of the text in this window" }

	compact : Setting
	compact = { key: "compact", section: Appearance, name: "Compact rows", summary: "Less space between one setting and the next" }

	mono : Setting
	mono = { key: "mono", section: Reading, name: "Monospaced text", summary: "Every letter of a note is equally wide" }

	wrap : Setting
	wrap = { key: "wrap", section: Reading, name: "Wrap long lines", summary: "A line that is wider than the note goes on below" }

	day : Setting
	day = { key: "day", section: Dates, name: "Day format", summary: "The order of day, month and year" }

	clock : Setting
	clock = { key: "clock", section: Dates, name: "24-hour clock", summary: "14:30 and not 2:30 PM" }

	ask : Setting
	ask = { key: "ask", section: Closing, name: "Ask about unsaved changes", summary: "Before the window closes, when the profile is not saved" }

	name : Setting
	name = { key: "name", section: Profile, name: "Name", summary: "Shown at the top of the window" }

	about : Setting
	about = { key: "about", section: Profile, name: "About you", summary: "A few lines, kept on this computer" }

	all : List(Setting)
	all = [theme, text_size, compact, mono, wrap, day, clock, ask, name, about]

	keys : List(Str)
	keys = all.map(|setting| setting.key)

	themes : List(Input.Choice)
	themes = [
		{ value: "system", label: "As the system" },
		{ value: "light", label: "Light" },
		{ value: "dark", label: "Dark" },
	]

	days : List(Input.Choice)
	days = [
		{ value: "day", label: "3 May 2028" },
		{ value: "month", label: "May 3, 2028" },
		{ value: "year", label: "2028-05-03" },
	]

	usual_size : F64
	usual_size = 14

	appearance : Str -> [System, Light, Dark]
	appearance = |word| match word {
		"light" => Light
		"dark" => Dark
		_ => System
	}

	example : Str, Bool -> Str
	example = |order, is_long_day| {
		date = days.keep_if(|one| one.value == order).first().map_ok(|one| one.label) ?? ""
		"${date}, ${if (is_long_day) "14:30" else "2:30 PM"}"
	}

	## Read a saved word. `Wrong` is one that no version of this window wrote.
	flag : Str -> Try(Bool, [Wrong])
	flag = |word| match word {
		"on" => Ok(Bool.True)
		"off" => Ok(Bool.False)
		_ => Err(Wrong)
	}

	flag_word : Bool -> Str
	flag_word = |on| if (on) "on" else "off"

	choice : List(Input.Choice), Str -> Try(Str, [Wrong])
	choice = |choices, word| if (choices.any(|one| one.value == word)) Ok(word) else Err(Wrong)

	size : Str -> Try(F64, [Wrong])
	size = |word| match F64.from_str(word) {
		Ok(value) if value >= 11 and value <= 20 => Ok(value)
		_ => Err(Wrong)
	}

	## Whether a search finds a setting. Capitals make no difference.
	finds : Str, Setting -> Bool
	finds = |query, setting| {
		wanted = query.trim().with_ascii_lowercased()
		[setting.name, setting.summary, section_name(setting.section)].any(|text| text.with_ascii_lowercased().contains(wanted))
	}

	## What the window shows: one section, or whatever the search finds.
	shows : { section : Section, query : Str }, Setting -> Bool
	shows = |{ section, query }, setting| if (query.trim().is_empty()) setting.section == section else finds(query, setting)
}

expect Settings.size("14") == Ok(14)
expect Settings.size("400") == Err(Wrong)
expect Settings.flag("yes") == Err(Wrong)
expect Settings.choice(Settings.days, "month") == Ok("month")
expect Settings.all.keep_if(|one| Settings.finds("TEXT", one)).map(|one| one.key) == ["text-size", "mono"]
expect Settings.all.keep_if(|one| Settings.shows({ section: Dates, query: " " }, one)).len() == 2
expect Settings.example("year", Bool.False) == "2028-05-03, 2:30 PM"
