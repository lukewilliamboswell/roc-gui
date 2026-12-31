import JobInputHost
import WaitHost

## Time and random bytes for the jobs of worker tasks. A job that reads them is
## no longer a function of its input alone.
System := [].{

	## The time on the clock of the waits, in milliseconds since the app
	## started. Time that the computer is asleep does not count. Marks compare only
	## within one run of the app.
	## A job can answer a mark, and the page can hand it to a later job.
	Mark :: U64.{
		is_eq : _
		to_hash : _
		parser_for : _
		encoder_for : _

		is_lt : Mark, Mark -> Bool
		is_lt = |Mark.(a), Mark.(b)| a < b

		is_lte : Mark, Mark -> Bool
		is_lte = |Mark.(a), Mark.(b)| a <= b

		is_gt : Mark, Mark -> Bool
		is_gt = |Mark.(a), Mark.(b)| a > b

		is_gte : Mark, Mark -> Bool
		is_gte = |Mark.(a), Mark.(b)| a >= b

		to_inspect : Mark -> Str
		to_inspect = |Mark.(ms)| "System.Mark(${ms.to_str()} ms)"

		## `later.elapsed_ms_since(earlier)`.
		elapsed_ms_since : Mark, Mark -> Try(U64, [OutOfOrder])
		elapsed_ms_since = |Mark.(later), Mark.(earlier)| if (later < earlier) Err(OutOfOrder) else Ok(later - earlier)
	}

	## In a worker task, the wall clock in milliseconds since 1970. The page
	## and a worker preparation get `WrongContext`.
	read_wall_clock! : () => Try(I64, [WrongContext])
	read_wall_clock! = || wall_answer(JobInputHost.clock_now!({}))

	## In a worker task, a mark on the clock of the waits. The page and a
	## worker preparation get `WrongContext`.
	mark_time! : () => Try(Mark, [WrongContext])
	mark_time! = || mark_answer(JobInputHost.clock_monotonic!({}))

	## In a worker task, `count` fresh random bytes, at most 65,536. The page
	## and a worker preparation get `WrongContext`.
	draw_random_bytes! : U64 => Try(List(U8), [TooLarge, WrongContext])
	draw_random_bytes! = |count| bytes_answer(JobInputHost.random_bytes!(count))

	## The host's answer about the wall clock.
	wall_answer : List(U8) -> Try(I64, [WrongContext])
	wall_answer = |answer| number_answer(answer).map_ok(U64.to_i64_wrap)

	## The host's answer about the clock of the waits.
	mark_answer : List(U8) -> Try(Mark, [WrongContext])
	mark_answer = |answer| number_answer(answer).map_ok(|ms| Mark.(ms))

	## A host answer that holds random bytes. They are a slice of it, so this
	## copies nothing.
	bytes_answer : List(U8) -> Try(List(U8), [TooLarge, WrongContext])
	bytes_answer = |answer| match answer {
		[0, ..] => Ok(answer.drop_first(1))
		[108] => Err(TooLarge)
		[254] => Err(WrongContext)
		_ => crash "contract: System.draw_random_bytes! got an unrelated answer"
	}

	## In a worker task, wait at least `ms` milliseconds, and at most about
	## 49.7 days (4,294,967,295 ms). Time that the computer is asleep does
	## not count.
	## A job that waits holds no worker, so other jobs run meanwhile. `0` is
	## different: the running jobs go first, but the job keeps its worker, so
	## a loop of these holds back the jobs that are queued. The page
	## and a worker preparation get `WrongContext` at once.
	##
	## A cancelled job stops waiting at once. `(advance-time …)` in a spec moves
	## the page's clock only, and a job waits as long as it says.
	sleep! : U64 => Try({}, [WrongContext])
	sleep! = |ms| match WaitHost.sleep!(ms.min(4_294_967_295)) {
		0 => Ok({})
		254 => Err(WrongContext)
		_ => crash "contract: System.sleep! received an unrelated answer"
	}
}

## A host answer that holds `ms`, one byte a place.
answer_of : U8, U8 -> List(U8)
answer_of = |low, high| [0, low, high, 0, 0, 0, 0, 0, 0]

expect System.wall_answer(answer_of(1, 2)) == Ok(513)

expect System.wall_answer([0, 255, 255, 255, 255, 255, 255, 255, 255]) == Ok(-1)

expect System.wall_answer([254]) == Err(WrongContext)

expect System.bytes_answer([0]) == Ok([])

expect System.bytes_answer([0, 7, 9]) == Ok([7, 9])

expect System.bytes_answer([108]) == Err(TooLarge)

expect {
	at = |ms| System.mark_answer(answer_of(ms, 0))
	match (at(4), at(9)) {
		(Ok(early), Ok(late)) => late.elapsed_ms_since(early) == Ok(5) and early.elapsed_ms_since(late) == Err(OutOfOrder) and early.is_lt(late) and Str.inspect(late) == "System.Mark(9 ms)"
		_ => False
	}
}

number_answer : List(U8) -> Try(U64, [WrongContext])
number_answer = |answer| match answer {
	[0, b0, b1, b2, b3, b4, b5, b6, b7] => Ok([b7, b6, b5, b4, b3, b2, b1, b0].fold(0, |sum, byte| sum * 256 + byte.to_u64()))
	[254] => Err(WrongContext)
	_ => crash "contract: System read a clock and got an unrelated answer"
}
