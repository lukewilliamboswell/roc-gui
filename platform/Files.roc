import Effect
import FileInternal
import FolderInternal
import GivenInternal
import Effects
import Hosted
import WaitHost

## Saving a file where the user chooses, the files an app stores between
## launches, and building a file in a worker task's job (see
## docs/architecture-services.adoc, "Workers"). A job
## reads the files it was sent, and writes to a builder, with methods
## (`file.read!(...)`, `out.append!(...)`, `out.finish!()`): those files
## and builders carry the job's effects. Opening a builder has no file to
## carry them, so it is the one effect a task calls through this module.
##
## `Files` is part of the platform alone. An app module that imports it
## builds for macOS and as the native spec runner, which serve the
## effects, but not into a fuzz target, which depends on the engine as a
## package: a target fuzzes such an app's pure parts instead.
Files := [].{

	## An immutable handle to a file given to the app, or a byte range of one.
	File : FileInternal.File

	## A file a task's job is writing (`Files.build!`).
	Builder : FileInternal.Builder

	## File operation errors, taken as values by the app or worker task.
	FileError : FileInternal.FileError

	## Caps the bytes a read accepts, independent of the host ceiling.
	ReadProps : FileInternal.ReadProps

	## What the user gave in one pick, drop or paste.
	Received : GivenInternal.Received

	## One file's digest result. `index` is its place in the list that was asked for.
	Digested : FileInternal.Digested

	## Ask for the 32-byte SHA-256 digest of every file or range, without copying
	## one into the UI heap.
	sha256 : List(FileInternal.File) -> Effect.Ask(List(Digested), [Refused])
	sha256 = FileInternal.sha256

	## A native file URL for the whole file. A byte range has no URL of its own.
	object_url = FileInternal.File.object_url

	## How a builder starts: the new file's `name`, its media `mime` type
	## (`Auto`: the type of the file it starts from, or none), and what it
	## starts with: nothing (`Empty`), or the bytes of a file the job holds
	## (`From(file)`), by reference, without copying them.
	BuildProps : FileInternal.BuildProps

	## In a task's job: a new builder for a file the job writes. Append to
	## it with `append!` and `append_file!`, then `finish!` it into an
	## immutable file the job can return in its answer. The bytes it holds
	## are private to the job until its answer is delivered: a job that is
	## stopped, times out or fails leaves nothing anyone can see. A builder
	## never outlives the call that opened it (a job, or a preparation's
	## `prepare!`): one kept in a prepared state and used later is a
	## contract error. Keep the file it finishes instead.
	##
	## To append to the output of an earlier job, start from it:
	## `Files.build!({ name, start_from: From(previous) })` gives a new file
	## that is the previous one followed by what this job appends, and the
	## previous file is unchanged whatever happens to this job.
	build! : BuildProps => FileInternal.Builder
	build! = |props| FileInternal.open_builder!(Effects.job, props)

	## Why the host could not store a file. `KeyTooLong`: a key is at most
	## 85 bytes of UTF-8. `Unreadable`: the file, or one that it came from,
	## changed since the app received it. `Unavailable`: the disk refused.
	StoreError : FileInternal.StoreError

	## Why the host could not give a stored file. `Missing`: nothing is
	## stored under the key. `TooManyHandles`: the page or the app holds as
	## many files as it can.
	StoredError : FileInternal.StoredError

	## Why the host could not remove a stored file.
	RemoveError : FileInternal.RemoveError

	## Store a copy of a file under a key, for later launches. It replaces
	## the file stored there. When the answer is `Ok`, the copy is on the
	## disk. A crash or a power cut leaves the old file or the new one, whole.
	## After an error it is the old one, unless only the last step failed,
	## which makes the change last through a power cut.
	##
	## The newest operation on a key that succeeds wins. An older store that
	## is still copying then ends and answers `Ok`, as it was stored and
	## replaced. Quitting waits for all of them. Disposal drops the answer
	## and not the copy.
	store : Str, FileInternal.File -> Effect.Ask({}, StoreError)
	store = FileInternal.store

	## The file stored under a key. Its name is the key, and its media type
	## comes from the key's extension. It stays readable while the app holds
	## it, also after another file replaces it. It waits for the stores and
	## removals of the key that were asked before it.
	stored : Str -> Effect.Ask(FileInternal.File, StoredError)
	stored = FileInternal.stored

	## Remove the file stored under a key. It answers `Ok` when nothing is
	## stored there.
	remove : Str -> Effect.Ask({}, RemoveError)
	remove = FileInternal.remove

	## Why the host could not remember a file. `KeyTooLong`: as in `StoreError`. `NotSaved`: a
	## worker job built the file, `Files.stored` or `Files.asset` gave it, or it is a pasted
	## picture or a promised file, so the person has no such file. `FileGone`: nothing is there
	## any more. `NotPermitted`: macOS doesn't let the app use its place. `NotGranted`: the app's
	## grants do not list `Grants.files`. `Unavailable`: the disk refused.
	RememberError : FileInternal.RememberError

	## Why the host could not open a remembered file. It stays remembered, so the app can ask again.
	##
	## `Missing`: nothing is remembered under the key. `FileGone`: macOS can't find
	## the file. It was deleted, is in the Trash or was moved where macOS can't follow it, such as
	## to another disk.
	## `NoDisk(name)`: the disk that it was on is not connected. `NotPermitted`: the person or
	## macOS doesn't let the app read it. `TooManyHandles`: as in `StoredError`.
	## `Unavailable`: the app can't read what it had remembered.
	RememberedError : FileInternal.RememberedError

	## Why the host could not forget a file.
	ForgetError : FileInternal.ForgetError

	## Remember a file of the person under a key, to open it in a later launch without asking
	## them again. The host remembers where the file is and copies nothing. The app never learns
	## the place. It needs `Grants.files`. A key is any text of up to 85 bytes, and has nothing to
	## do with the keys of `store`. A range that `slice` made stands for its whole file.
	##
	## The newest `remember` or `forget` of a key wins. When the answer is `Ok`, it is on the
	## disk. Quitting waits for it, and disposal drops only the answer.
	remember : Str, FileInternal.File -> Effect.Ask({}, RememberError)
	remember = FileInternal.remember

	## Open the file remembered under a key, as it is now. A file that was renamed or moved on its
	## disk is found, and one that another app replaced when it saved is the new file.
	##
	## The host never connects a disk or a server for it. But macOS can ask the person whether the app may use a
	## folder such as Documents. So ask for a file when the person wants it, and not for each one
	## as the app starts.
	remembered : Str -> Effect.Ask(FileInternal.File, RememberedError)
	remembered = FileInternal.remembered

	## Forget the file remembered under a key. The person's file stays. It answers `Ok` when
	## nothing is remembered there.
	forget : Str -> Effect.Ask({}, ForgetError)
	forget = FileInternal.forget

	## Why the host could not open an asset. `TooManyHandles`: as in `StoredError`.
	## `Unavailable`: the file can't be read, or the app was moved, replaced or deleted
	## while it runs, so its assets have gone.
	AssetError : FileInternal.AssetError

	## Open a file that the app ships in `assets/`, by its path there, such as
	## `"words.txt"` or `"data/birds.db"`. Its media type comes from the name's ending. It
	## needs no grant. When only a job reads the file, use `asset!` there.
	##
	## A name that leads to no file in `assets/` is a mistake in the app, and stops it with a
	## message, as for `Ui.asset_image`. So never use a name that a person gave, and take one
	## out of saved data only if this version of the app still ships that file.
	##
	## The person has no such file, so `Workspace` and `Clipboard.copy_files` answer
	## `NotSaved`, as for a stored file. `save_file` gives them a copy.
	asset : Str -> Effect.Ask(FileInternal.File, AssetError)
	asset = FileInternal.asset

	## The ending of a file's name without its dot: 1 to 31 lowercase ASCII
	## letters, digits, `-` and `_`. A quoted one is checked as the app compiles.
	FileExtension : FileInternal.FileExtension

	## A kind of file that a panel lets the user choose. A quoted ending, such
	## as `"csv"`, takes the files of the format that macOS gives this ending:
	## `"jpg"` also takes `photo.jpeg`, and `"txt"` other plain text, such as
	## source files. An ending that macOS doesn't know takes only the files
	## that have it. `Audio`, `Image` and `Video` take every format that macOS
	## counts as one, also a format that `Audio.send` can't play.
	##
	## A filter helps the user to choose. It checks nothing in the file, so
	## read the file and say what is wrong with it.
	FileFilter : FileInternal.FileFilter

	## What a files panel lets the user choose, as for a `Ui.file_button`.
	PickFilesProps : FileInternal.PickFilesProps

	## The files the user chose. A folder, or a file that can't be read, is only
	## counted in `refused`, so tell the user when that is not zero, also when
	## there are no files. `Canceled`: the user pressed Cancel, or the window
	## under the panel closed.
	PickFilesResult : GivenInternal.PickFilesResult

	## Why no panel opened. `Unavailable`: the app has no window for it.
	## `NotGranted`: the app's grants do not list `Grants.files`.
	PickFilesError : GivenInternal.PickFilesError

	## Ask the user for files, for a command in a menu or a key. For a button
	## in a window, use `Ui.file_button`. The panel opens on the window whose
	## input asked, after the panels that were asked for before it.
	##
	## Disposal closes a panel that is still open, and files that the user has
	## chosen are then not delivered. So ask from a sender of the store
	## (`Engine.on_post`), which stays, and not from a view that can go.
	pick_files : PickFilesProps -> Effect.Ask(PickFilesResult, PickFilesError)
	pick_files = GivenInternal.pick_files

	## A folder that the user chose, or one inside it. Its methods are `name`,
	## and in a worker task's job `entries`, `open_file!` and `open_folder!`.
	Folder : FolderInternal.Folder

	## Whether `folder.entries` lists the entries that Finder hides.
	EntriesProps : FolderInternal.EntriesProps

	## One piece of a folder's listing, and one entry in it.
	Entries : FolderInternal.Entries
	Entry : FolderInternal.Entry

	## Why a listing ended early, and why a path in a folder was not opened.
	ListError : FolderInternal.ListError
	OpenError : FolderInternal.OpenError

	## The folder the user chose. `Canceled`: the user pressed Cancel, or the
	## window under the panel closed.
	PickFolderResult : FolderInternal.PickFolderResult

	## Why there is no folder. `NotPermitted`: macOS gives the app no access to
	## it. `TooManyHandles`: the app has 256 folders and listings open.
	## `Unavailable`: the app has no window for the panel, or the folder has gone.
	## `NotGranted`: the app's grants do not list `Grants.files`. `Refused`: the app has too
	## many requests open.
	PickFolderError : FolderInternal.PickFolderError

	## Ask the user for a folder. Everything about `pick_files` holds here too.
	## Listing the folder needs `Grants.workers` beside `Grants.files`, because
	## only a worker task's job can do it.
	pick_folder : () -> Effect.Ask(PickFolderResult, PickFolderError)
	pick_folder = FolderInternal.pick_folder

	## `suggested_name` is what the panel proposes. The user can change it.
	## When they type a name without an ending, macOS adds the usual one of the
	## same format, so after `photo.jpg` it can be `holiday.jpeg`. Take the
	## name from the file in the answer, and don't rely on the exact ending.
	SaveFileProps : FileInternal.SaveFileProps

	## The file as it was saved, or the user closed the panel.
	SaveResult : FileInternal.SaveResult

	## Why nothing was saved. `InvalidName`: the suggested name is empty,
	## `.` or `..`, is over 255 bytes of UTF-8, or has a `/`, a `:` or a
	## zero byte. `Unreadable`: the file, or one that it came from, changed
	## since the app received it. `AccessDenied`: the app may not write
	## there. `TooManyHandles`: the page holds as many files as it can, so
	## it could not hold the saved one. `Unavailable`: the disk refused, or
	## there is no window for the panel. `NotGranted`: the app's grants do not
	## list `Grants.files`.
	SaveError : FileInternal.SaveError

	## Ask the user where to save a copy of a file, in a save panel, and say
	## what happened. The answer comes when the copy is on the disk. A
	## failure or a crash leaves the file that was there whole. If only the
	## last step failed, which makes the change last through a power cut,
	## the new file is in place and the answer is `Unavailable`.
	##
	## Disposal closes a panel that is still open. Once the user has chosen
	## a place, the copy is finished, and quitting waits for it.
	save_file : FileInternal.File, SaveFileProps -> Effect.Ask(SaveResult, SaveError)
	save_file = FileInternal.save_file

	## Where somebody dropped what the user dragged out of the app
	## (`Ui.drag_source`, and `drag_out` of a `paged_list`). They wait for a file
	## there. Give it with `finish_drop`, once. When the app lets go of the place
	## without that, they hear that there is no file.
	DropPlace : FileInternal.DropPlace

	## Why no file was written. `DropOver`: this place has had its file or its
	## `NoFile` already. `Unreadable`: the file, or one that it came from, changed
	## since the app received it. `AccessDenied`: the app may not write there.
	## `Unavailable`: a file with that name is there already, or the disk refused.
	## `NotGranted`: the app's grants do not list `Grants.files`.
	FinishDropError : FileInternal.FinishDropError

	## Write a copy of the file where the user dropped it, or say that there is
	## none. The answer comes when the copy is on the disk. A file that is there
	## already is never replaced. Tell the user when there is no file: the app
	## that they dropped it on may not.
	##
	## Quitting waits from the drop until the copy is written. A job that makes
	## the file for it needs `on_quit: Finish`.
	finish_drop : DropPlace, Try(FileInternal.File, [NoFile]) -> Effect.Ask({}, FinishDropError)
	finish_drop = FileInternal.finish_drop

	## Why Quick Look shows no file. `FileGone`: nothing is at the file's place any more.
	## `Unavailable`: the app has no window for it. `NotGranted`: the app's grants do not
	## list `Grants.files`. `Refused`: the page has too many requests in flight.
	QuickLookError : FileInternal.QuickLookError

	## Show a file in the Quick Look panel of macOS, as Space does in Finder. macOS draws
	## it, and shows the file's name and size for a format that it doesn't know. It is the file that is there
	## now, as for `Workspace.open_file`. Files that a job built or the app stored are
	## shown too, and a range that `slice` made stands for its whole file.
	##
	## The request stays open while the panel shows the file and answers `Closed` when the
	## person closes it, or when the window that asked goes. Cancel the request to close
	## the panel. So keep the file in a cell and ask with `Engine.watch_latest`: another
	## file in the cell takes the place of the first, and the panel stays open.
	##
	## The app has one panel. A request from another place takes it, and the first
	## answers `Closed`.
	quick_look : FileInternal.File -> Effect.Ask([Closed], QuickLookError)
	quick_look = FileInternal.quick_look

	## As `store`, in a worker job, and not in a preparation. The job waits
	## until the copy is on the disk, and other jobs run meanwhile. The copy
	## goes on if the job is stopped.
	store! : Str, FileInternal.File => Try({}, [KeyTooLong, DiskFull, Unreadable, Unavailable])
	store! = |key, file| {
		{ token, start, len } = FileInternal.file_ref(file)
		_ = Hosted.store!(token, start, len, key.to_utf8())
		_ = WaitHost.stored!()
		match Hosted.answer_stored!(0) {
			0 => Ok({})
			1 => Err(Unreadable)
			3 | 7 => Err(Unavailable)
			5 => Err(DiskFull)
			8 => Err(KeyTooLong)
			status => crash "internal: Files.store! received unexpected host status ${status.to_str()}"
		}
	}

	## As `stored`, in a worker job, and not in a preparation.
	stored! : Str => Try(FileInternal.File, [KeyTooLong, Missing, TooManyHandles, Unavailable])
	stored! = |key| {
		_ = Hosted.stored!(key.to_utf8())
		_ = WaitHost.stored!()
		finish_opened!("Files.stored!", key)
	}

	## As `asset`, in a worker job, and not in a preparation. A name that leads to no file
	## stops the app here too.
	asset! : Str => Try(FileInternal.File, [TooManyHandles, Unavailable])
	asset! = |path| {
		_ = Hosted.asset!(path.to_utf8())
		_ = WaitHost.stored!()
		name = path.split_on("/").last() ?? path
		match finish_opened!("Files.asset!", name) {
			Ok(file) => Ok(file)
			Err(Unavailable) => Err(Unavailable)
			Err(TooManyHandles) => Err(TooManyHandles)
			Err(Missing) => crash "internal: Files.asset! received unexpected host status 6"
			Err(KeyTooLong) => crash "internal: Files.asset! received unexpected host status 8"
		}
	}

	## As `remove`, in a worker job, and not in a preparation.
	remove! : Str => Try({}, [KeyTooLong, Unavailable])
	remove! = |key| {
		_ = Hosted.remove_stored!(key.to_utf8())
		_ = WaitHost.stored!()
		match Hosted.answer_stored!(0) {
			0 => Ok({})
			3 | 7 => Err(Unavailable)
			8 => Err(KeyTooLong)
			status => crash "internal: Files.remove! received unexpected host status ${status.to_str()}"
		}
	}
}

finish_opened! : Str, Str => Try(FileInternal.File, [KeyTooLong, Missing, TooManyHandles, Unavailable])
finish_opened! = |what, name| {
	handle = Hosted.mint!()
	token = Box.unbox(handle)
	match Hosted.answer_stored!(token) {
		0 => {
			size = Hosted.size!(token)
			mime = Str.from_utf8(Hosted.mime!(token)) ?? crash "internal: a file's media type is not UTF-8"
			Ok(FileInternal.stored_in_job(Effects.job, handle, { name, mime, size }))
		}
		3 => Err(Unavailable)
		6 => Err(Missing)
		7 => Err(TooManyHandles)
		8 => Err(KeyTooLong)
		status => crash "internal: ${what} received unexpected host status ${status.to_str()}"
	}
}
