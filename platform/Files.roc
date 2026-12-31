import Effect
import FileInternal
import FolderInternal
import GivenInternal
import Effects
import Hosted
import WaitHost

## Saving a file where the user chooses, the files an app stores between
## launches, and building a file in a worker task's job (see
## `docs/workers.adoc`). A job
## reads the files it was sent, and writes to a builder, with methods
## (`file.read!(...)`, `out.append!(...)`, `out.finish!()`): those files
## and builders carry the job's effects. Opening a builder has no file to
## carry them, so it is the one effect a task calls through this module.
##
## The app learns the names of files and never where they are.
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
	## worker job built the file, or `Files.stored` or `Files.asset` gave it, so the
	## person has no such file. `FileGone`: it was deleted, replaced or changed. `NotGranted`: the app's
	## grants do not list `Grants.files`. `Unavailable`: the disk refused.
	RememberError : FileInternal.RememberError

	## Why the host could not open a remembered file. It stays remembered, so the app can ask again.
	##
	## `Missing`: nothing is remembered under the key. `FileGone`: nothing
	## is at its place, or another file is. `NotPermitted`: the system doesn't let the app read it. `TooManyHandles`: as in `StoredError`.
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

	## Open the file remembered under a key, as it is now. It must be the same file in the
	## same place. One that was moved, or that another program replaced when it saved, answers
	## `FileGone`: the person chose that file and no other, so ask them again.
	remembered : Str -> Effect.Ask(FileInternal.File, RememberedError)
	remembered = FileInternal.remembered

	## Forget the file remembered under a key. The person's file stays. It answers `Ok` when
	## nothing is remembered there.
	forget : Str -> Effect.Ask({}, ForgetError)
	forget = FileInternal.forget

	## Why the host could not open an asset. `TooManyHandles`: as in `StoredError`.
	## `Unavailable`: the file can't be read, or its assets have gone
	## while it runs.
	AssetError : FileInternal.AssetError

	## Open a file that the app ships in `assets/`, by its path there, such as
	## `"words.txt"` or `"data/birds.db"`. Its media type comes from the name's ending. It
	## needs no grant. When only a job reads the file, use `asset!` there.
	##
	## A name that leads to no file in `assets/` is a mistake in the app, and stops it with a
	## message, as for `Ui.asset_image`. So never use a name that a person gave, and take one
	## out of saved data only if this version of the app still ships that file.
	##
	## The person has no such file, so `Workspace` answers
	## `NotSaved`, as for a stored file. `save_file` gives them a copy.
	asset : Str -> Effect.Ask(FileInternal.File, AssetError)
	asset = FileInternal.asset

	## The ending of a file's name without its dot: 1 to 31 lowercase ASCII
	## letters, digits, `-` and `_`. A quoted one is checked as the app compiles.
	FileExtension : FileInternal.FileExtension

	## A kind of file that a panel lets the user choose. A quoted ending, such
	## as `"csv"`, takes the files with that ending, in capitals too. `Audio`,
	## `Image` and `Video` take the files with a usual ending of one.
	##
	## The panel shows every file, and one that no filter takes is counted in
	## `refused`. A filter looks at the name alone, so read the file and say
	## what is wrong with it.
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
	## Disposal drops the answer: a panel that is still open stays until the user
	## closes it, and what they choose there is not delivered. So ask from a sender of the store
	## (`Engine.on_post`), which stays, and not from a view that can go.
	pick_files : PickFilesProps -> Effect.Ask(PickFilesResult, PickFilesError)
	pick_files = GivenInternal.pick_files

	## A folder that the user chose, or one inside it. Its methods are `name`,
	## and in a worker task's job `entries`, `open_file!` and `open_folder!`.
	Folder : FolderInternal.Folder

	## Whether `folder.entries` lists the hidden entries.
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

	## Why there is no folder. `NotPermitted`: the system gives the app no
	## access to it. `TooManyHandles`: the app has 256 folders open.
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
	## Take the name from the file in the answer.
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
	## Disposal drops the answer. A panel that is still open stays, and what the
	## user chooses there is not written. Once they have chosen a place, the copy
	## is finished, and quitting waits for it.
	save_file : FileInternal.File, SaveFileProps -> Effect.Ask(SaveResult, SaveError)
	save_file = FileInternal.save_file

	## `Changed(file)`: the file as it is now, under a new handle, because the one that the app
	## holds reads the old file or nothing. `Gone`: it was moved, deleted or replaced by another
	## file, and nothing follows.
	Change : FileInternal.Change

	## Why the host can't watch a file or a folder. `NotSaved`: a worker job built the file, or
	## the app stored or shipped it, so no other program changes it. `Unavailable`: the system
	## offers no way to hear of changes there. `NotGranted`: the app's grants do not list
	## `Grants.files`.
	ChangesError : FileInternal.ChangesError

	## Hear each time that a file of the person changes, from now on. Changes that come quickly
	## one after the other are one.
	changes : FileInternal.File -> Effect.Ask(Change, ChangesError)
	changes = FileInternal.changes

	## Hear each time that something directly in a folder is added, removed, renamed or written.
	## List the folder again to see what. After `Gone` nothing follows.
	folder_changes : Folder -> Effect.Ask([Changed, Gone], [NotGranted, Unavailable, Refused])
	folder_changes = FolderInternal.changes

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
	## ends the job with a fault.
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
