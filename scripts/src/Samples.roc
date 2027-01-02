## The Roc samples of the manual, as applications that the compiler can check.
##
## A listing marked `[source,roc]` that starts with `app` is an application. The
## others are definitions. Those of one chapter become the modules of one
## application, with the platform's modules imported and `Ui` as the
## vocabulary of the frontend that they use.
Samples := [].{

	File : { folder : Str, name : Str, text : Str }

	## The files of one chapter's samples. Each `main.roc` is an application to
	## check, in a folder that is three below the repository.
	files : Str, Str -> List(File)
	files = |chapter, text| {
		var $files = []
		var $modules = []
		for { line, code } in listings(text) {
			name = "Line${line.to_str()}"
			if code.starts_with("app ") {
				$files = $files.append({ folder: "${chapter}-${line.to_str()}", name: "main.roc", text: here(code) })
			} else {
				$modules = $modules.append(name)
				$files = $files.append({ folder: chapter, name: "${name}.roc", text: definitions(name, code) })
			}
		}
		if ($modules.is_empty()) $files else $files.append({ folder: chapter, name: "main.roc", text: application($modules) })
	}
}

## Each listing with the line that it starts on.
listings : Str -> List({ line : U64, code : Str })
listings = |text| {
	var $found = []
	var $state = Outside
	var $line = 1
	for line in text.split_on("\n") {
		$state = match $state {
			Outside => if (line == "[source,roc]") Marked else Outside
			Marked => if (line == "----") Inside({ line: $line + 1, code: [] }) else Outside
			Inside({ line: start, code }) =>
				if line == "----" {
					$found = $found.append({ line: start, code: Str.join_with(code.append(""), "\n") })
					Outside
				} else {
					Inside({ line: start, code: code.append(line) })
				}
		}
		$line = $line + 1
	}
	$found
}

## The platform of this repository, where the manual has a release's.
here : Str -> Str
here = |code| Str.replace_each(code, "\"<platform-bundle-url>\"", "\"../../../platform/main.roc\"")

definitions : Str, Str -> Str
definitions = |name, code| {
	ui = if (code.contains("Signals.")) "SignalsUi" else "TeaUi"
	header = exposed.map(|import_name| "import pf.${import_name}\n")
	"${Str.join_with(header, "")}import pf.${ui} as Ui\n\n${name} := []\n\n${code}"
}

exposed : List(Str)
exposed = ["App", "Clipboard", "Clock", "Cmd", "Color", "Effect", "Files", "Format", "Grants", "Http", "Image", "Input", "Layout", "Shape", "Signals", "Sqlite", "Storage", "Style", "System", "Tcp", "Tea", "Wire", "Worker", "Workspace"]

application : List(Str) -> Str
application = |modules|
	\\app [grants, main] { pf: platform "../../../platform/main.roc" }
	\\
	\\import pf.Grants
	\\import pf.Tea
	\\import pf.TeaUi as Ui
	\\${Str.join_with(modules.map(|name| "import ${name}"), "\n")}
	\\
	\\grants = Grants.none
	\\
	\\main = Tea.program({ init: || ({}, Tea.none()), update: |model, {}| (model, Tea.none()), view: |_| Ui.window({ title: "" }, []) })
	\\

expect listings("a\n[source,roc]\n----\nx = 1\ny = 2\n----\n[source,sh]\n----\nls\n----\n") == [{ line: 4, code: "x = 1\ny = 2\n" }]
expect listings("[source,roc]\n----\nunended") == []
expect definitions("Line4", "x = Signals.const(1)").contains("import pf.SignalsUi as Ui\n\nLine4 := []\n\nx = ")
