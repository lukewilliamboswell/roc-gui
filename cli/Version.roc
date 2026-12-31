## Which release this tool belongs to. A release writes its number here before
## it builds the tool.
Version := [].{

	release : Str
	release = ""

	said : Str
	said = if (release.is_empty()) "gui, from a checkout of roc-gui" else "gui ${release}, of the roc-gui ${release} release"
}
