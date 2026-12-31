# Todos

Todos to add, tick off, filter and edit in place. The application is written
with `Tea` and needs no grant. It keeps the todos in local storage. The field for new todos is a `Signals` island
(`Composer.roc`): it keeps what is being typed to itself and sends finished
todos to the application, which sends back how many are open.

```sh
roc build --output=todos examples/todos/main.roc
./todos
```

`Ctrl+N` goes to the field for new todos, and `Alt+1`, `Alt+2` and `Alt+3`
choose which are shown. In a todo that is being edited, `Enter` keeps the text
and `Escape` leaves it as it was.

It keeps one list, in the order in which the todos were added.
