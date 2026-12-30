## The hosted functions for a job's clocks and random bytes. Each answers a
## status byte, 0 when the value follows, little-endian for a number. Only a
## worker task's job may call them.
JobInputHost := [].{
	clock_now! : {} => List(U8)
	clock_monotonic! : {} => List(U8)
	random_bytes! : U64 => List(U8)
}
