import "../../platform/SignalsUi.roc" as signals_ui : Str
import "../../platform/TeaUi.roc" as tea_ui : Str

## Whether `TeaUi` and `SignalsUi` offer the same user interface: the same
## builders, whose props have the same names and the same defaults. It reads
## the two modules as text.
Parity := [].{

	## What the two modules do not agree on, a sentence for each.
	differences : { tea : Str, signals : Str } -> List(Str)
	differences = |{ tea, signals }| {
		ours = offers(tea, "TeaUi", "key")
		theirs = offers(signals, "SignalsUi", "restyle")
		if ours.is_empty() or theirs.is_empty() {
			["no builders were found, so nothing was compared"]
		} else {
			missing(ours, theirs, "TeaUi", "SignalsUi").concat(missing(theirs, ours, "SignalsUi", "TeaUi"))
		}
	}
}

missing : List(Str), List(Str), Str, Str -> List(Str)
missing = |here, there, name, other| here.drop_if(|offer| there.contains(offer)).map(|offer| "${name} has ${offer}, and ${other} does not")

# Each builder of a module, and each prop with what it is when left out. A
# record of props belongs to one frontend alone in the field `own`: Tea keys
# its nodes, and Signals gives a style that changes a prop of its own.
offers : Str, Str, Str -> List(Str)
offers = |source, ui, own| {
	body = match Str.split_first(source, "\n${ui} := [].{\n") {
		Ok({ after, .. }) => match Str.split_first(after, "\n}") {
			Ok({ before, .. }) => before
			Err(_) => ""
		}
		Err(_) => ""
	}
	var $found = []
	var $props = ""
	for line in body.split_on("\n") {
		if line == "\t}" {
			$props = ""
		} else if line.starts_with("\t\t\t") or line.starts_with("\t\t#") or line.starts_with("\t#") {
			{}
		} else if line.starts_with("\t\t") {
			match Str.split_first(line.trim(), " : ") {
				Ok({ before, after }) if $props != "" and before != own => {
					$found = $found.append("${$props}.${before} (${left_out(after)})")
				}
				_ => {}
			}
		} else if line.ends_with(":= {") {
			$props = up_to(up_to(line.trim(), " "), "(")
		} else {
			match Str.split_first(line.trim(), " : ") {
				Ok({ before, .. }) if is_builder(before) => {
					$found = $found.append("the builder ${before}")
				}
				_ => {}
			}
		}
	}
	$found
}

is_builder : Str -> Bool
is_builder = |name| match name.to_utf8() {
	[first, ..] => first >= 'a' and first <= 'z'
	[] => Bool.False
}

# What a prop is when it is left out. A signal that never changes is its value.
left_out : Str -> Str
left_out = |type| match Str.split_first(type, " ?? ") {
	Ok({ after, .. }) => {
		word = after.drop_suffix(",")
		if (word.starts_with("Signals.const(")) "${word.drop_prefix("Signals.const(").drop_suffix(")")} by default" else "${word} by default"
	}
	Err(_) => "required"
}

up_to : Str, Str -> Str
up_to = |text, end| match Str.split_first(text, end) {
	Ok({ before, .. }) => before
	Err(_) => text
}

# What the platform offers.
expect Parity.differences({ tea: tea_ui, signals: signals_ui }) == []

tea_example : Str
tea_example = "import Style\n\nTeaUi := [].{\n\tButtonProps(msg) := {\n\t\t## Hears a press.\n\t\ton_press : msg,\n\t\tlabel : Str ?? \"\",\n\t\tkey : NodeKey ?? NoKey,\n\t}\n\n\tbutton : Str, ButtonProps(msg) -> View(msg)\n\tbutton = |caption, props| caption\n}\n"

signals_example : Str
signals_example = "import Style\n\nSignalsUi := [].{\n\tButtonProps(ctx) := {\n\t\ton_press : HandlerOf(ctx, Signals.Click),\n\t\tlabel : Signal(ctx, Str) ?? Signals.const(\"\"),\n\t\trestyle : Restyle(ctx) ?? Fixed,\n\t}\n\n\tbutton : Signal(ctx, Str), ButtonProps(ctx) -> Elem(ctx)\n\tbutton = |caption, props| caption\n}\n"

change : Str, Str, Str -> Str
change = |text, from, to| Str.join_with(text.split_on(from), to)

expect offers(tea_example, "TeaUi", "key") == ["ButtonProps.on_press (required)", "ButtonProps.label (\"\" by default)", "the builder button"]

expect Parity.differences({ tea: tea_example, signals: signals_example }) == []

expect Parity.differences({ tea: tea_example, signals: change(signals_example, "button :", "press :") }) == ["TeaUi has the builder button, and SignalsUi does not", "SignalsUi has the builder press, and TeaUi does not"]

expect Parity.differences({ tea: tea_example, signals: change(signals_example, "\t\tlabel : Signal(ctx, Str) ?? Signals.const(\"\"),\n", "") }) == ["TeaUi has ButtonProps.label (\"\" by default), and SignalsUi does not"]

expect Parity.differences({ tea: "", signals: signals_example }) == ["no builders were found, so nothing was compared"]
