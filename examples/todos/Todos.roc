## The todos and what can be done with them.
Todos := [].{

	Todo : { id : U64, text : Str, done : Bool }

	Shown : [All, Open, Done]

	Model : {
		todos : List(Todo),
		next : U64,
		shown : Shown,
		editing : [Nothing, Editing({ id : U64, draft : Str })],
		# How often the keyboard was asked to go to the field for new todos.
		asked : U64,
	}

	Msg : [
		Add(List(Str)),
		Show(Str),
		Mark(U64, Bool),
		Remove(U64),
		Edit(U64),
		Draft(Str),
		Keep,
		Cancel,
		RemoveDone,
		Write,
	]

	## A model with a todo for each text.
	from_texts : List(Str) -> Model
	from_texts = |texts| add({ todos: [], next: 1, shown: All, editing: Nothing, asked: 1 }, texts)

	update : Model, Msg -> Model
	update = |model, msg| match msg {
		Add(texts) => add(model, texts)
		Show(word) => { ..model, shown: shown_from(word) }
		Mark(id, done) => change(model, id, |todo| { ..todo, done })
		Remove(id) => { ..model, todos: model.todos.keep_if(|todo| todo.id != id) }
		Edit(id) =>
			match model.todos.find_first(|todo| todo.id == id) {
				Ok(todo) => { ..model, editing: Editing({ id, draft: todo.text }) }
				Err(_) => model
			}
		Draft(draft) =>
			match model.editing {
				Editing({ id, .. }) => { ..model, editing: Editing({ id, draft }) }
				Nothing => model
			}
		Keep =>
			match model.editing {
				Nothing => model
				Editing({ id, draft }) => {
					text = draft.trim()
					still = { ..model, editing: Nothing }
					# A todo without words is not one.
					if (text.is_empty()) update(still, Remove(id)) else change(still, id, |todo| { ..todo, text })
				}
			}
		Cancel => { ..model, editing: Nothing }
		RemoveDone => { ..model, todos: model.todos.keep_if(|todo| !todo.done) }
		Write => { ..model, asked: model.asked + 1 }
	}

	visible : Model -> List(Todo)
	visible = |{ todos, shown, .. }| match shown {
		All => todos
		Open => todos.keep_if(|todo| !todo.done)
		Done => todos.keep_if(|todo| todo.done)
	}

	open_count : Model -> U64
	open_count = |{ todos, .. }| todos.count_if(|todo| !todo.done)

	shown_word : Shown -> Str
	shown_word = |shown| match shown {
		All => "all"
		Open => "open"
		Done => "done"
	}

	## The todos as local storage keeps them: a line for each, with its mark.
	to_saved : List(Todo) -> Str
	to_saved = |todos| Str.join_with(todos.map(|todo| "${if (todo.done) "x" else "-"} ${todo.text}"), "\n")

	## A model with the todos that `to_saved` wrote. What has no mark is no todo.
	from_saved : Str -> Model
	from_saved = |saved| {
		todos = saved.split_on("\n").fold(
			[],
			|before, entry| {
				todo = |text, done| before.append({ id: before.len() + 1, text, done })
				if entry.starts_with("x ") {
					todo(entry.drop_prefix("x "), Bool.True)
				} else if entry.starts_with("- ") {
					todo(entry.drop_prefix("- "), Bool.False)
				} else {
					before
				}
			},
		)
		{ ..from_texts([]), todos, next: todos.len() + 1 }
	}

	## The todos in one line of text, which commas separate.
	texts_in : Str -> List(Str)
	texts_in = |line| line.split_on(",").map(|text| text.trim()).keep_if(|text| !text.is_empty())
}

shown_from : Str -> Todos.Shown
shown_from = |word| match word {
	"open" => Open
	"done" => Done
	_ => All
}

add : Todos.Model, List(Str) -> Todos.Model
add = |model, texts| {
	todos: model.todos.concat(texts.map_with_index(|text, at| { id: model.next + at, text, done: Bool.False })),
	next: model.next + texts.len(),
	shown: model.shown,
	editing: model.editing,
	asked: model.asked,
}

change : Todos.Model, U64, (Todos.Todo -> Todos.Todo) -> Todos.Model
change = |model, id, by| { ..model, todos: model.todos.map(|todo| if (todo.id == id) by(todo) else todo) }

after : List(Todos.Msg) -> Todos.Model
after = |msgs| msgs.fold(Todos.from_texts(["Milk", "Bread"]), Todos.update)

texts : Todos.Model -> List(Str)
texts = |model| Todos.visible(model).map(|todo| todo.text)

expect Todos.texts_in(" Milk, ,Rye bread ") == ["Milk", "Rye bread"]
expect after([Add(["Eggs"])]).todos.map(|todo| todo.id) == [1, 2, 3]
expect texts(after([Mark(1, Bool.True), Show("open")])) == ["Bread"]
expect texts(after([Mark(1, Bool.True), Show("done")])) == ["Milk"]
expect texts(after([Edit(2), Draft(" Rye "), Keep])) == ["Milk", "Rye"]
expect texts(after([Edit(2), Draft("Rye"), Cancel])) == ["Milk", "Bread"]
expect texts(after([Edit(2), Draft(" "), Keep])) == ["Milk"]
expect texts(after([Mark(2, Bool.True), RemoveDone])) == ["Milk"]

# `specs/kept.scm` starts from this text.
expect Todos.to_saved(after([Mark(1, Bool.True), Add(["Eggs"])]).todos) == "x Milk\n- Bread\n- Eggs"
expect Todos.from_saved("x Milk\n- Bread\n- Eggs").todos == after([Mark(1, Bool.True), Add(["Eggs"])]).todos
expect Todos.from_saved("").todos == []
expect Todos.from_saved(Todos.to_saved([])) == Todos.from_texts([])
