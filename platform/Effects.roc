import FileInternal
import Hosted
import WaitHost

## The file operations the worker runtime, files and builders use.
## This record wraps the hosted calls so their users can carry the effects
## as values and tests can provide pure implementations.
##
## Not exposed to apps. Each effect is a lambda that calls the hosted
## function, so no bare hosted function is stored as a value.
Effects := [].{

	## The worker effects served by the macOS host.
	job : FileInternal.JobEffects
	job = {
		read!: |token, start, len| Hosted.read!(token, start, len),
		wait_read!: || WaitHost.read!(),
		read_bytes!: || Hosted.read_bytes!(),
		digest!: |token, start, len, before, total, reports| Hosted.digest!(token, start, len, before, total, reports),
		size!: |token| Hosted.size!(token),
		mint!: || Hosted.mint!(),
		open!: |token, name, mime| Hosted.open!(token, name, mime),
		append!: |token, bytes| Hosted.append!(token, bytes),
		append_file!: |token, file, start, len| Hosted.append_file!(token, file, start, len),
		finish!: |token| Hosted.finish!(token),
	}
}
