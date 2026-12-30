import cli.Cmd
import cli.Path
import cli.Sleep

## Run commands side by side, as many as this machine has room for.
Pool := [].{

	## Start a command for each job, at most `limit` at once, and give each
	## result to `ended!` as it comes. Answers what `ended!` did, in that order.
	run! : List(job), U64, (job => Try(Cmd.Command, [Interrupted, ..others])), (job, Try(Cmd.Output, [CmdErr(Cmd.Err), Closed, Interrupted]) => Try(result, [Interrupted, ..others])) => Try(List(result), [Interrupted, ..others])
	run! = |jobs, limit, command!, ended!| {
		var $waiting = jobs
		var $running = []
		var $results = []
		while !($waiting.is_empty() and $running.is_empty()) {
			while $running.len() < limit and !$waiting.is_empty() {
				match $waiting {
					[job, .. as rest] => {
						$waiting = rest
						match command!(job)?.spawn!() {
							Ok(child) => {
								$running = $running.append({ job, child })
							}
							Err(CmdErr(error)) => {
								$results = $results.append(ended!(job, Err(CmdErr(error)))?)
							}
							Err(Interrupted) => {
								$results = $results.append(ended!(job, Err(Interrupted))?)
							}
						}
					}
					[] => {}
				}
			}
			var $still = []
			for { job, child } in $running {
				match child.poll!() {
					Ok(Running) => {
						$still = $still.append({ job, child })
					}
					Ok(Finished(output)) => {
						$results = $results.append(ended!(job, Ok(output))?)
					}
					Err(CmdErr(error)) => {
						$results = $results.append(ended!(job, Err(CmdErr(error)))?)
					}
					Err(Closed) => {
						$results = $results.append(ended!(job, Err(Closed))?)
					}
				}
			}
			$running = $still
			Sleep.millis!(10)?
		}
		Ok($results)
	}

	## How many processes of about `mib` fit in the memory that is free now,
	## with one for each processor at most. Only Linux says how much is free,
	## so elsewhere it is two.
	room! : U64 => U64
	room! = |mib| {
		match (Path.read_utf8!(Path.utf8("/proc/meminfo")), Path.read_utf8!(Path.utf8("/proc/cpuinfo"))) {
			(Ok(memory), Ok(processors)) => {
				free = memory.split_on("\n").find_first(|line| line.starts_with("MemAvailable:")).map_ok(
					|line| U64.from_str(line.drop_prefix("MemAvailable:").drop_suffix("kB").trim()) ?? 0,
				) ?? 0
				count = processors.split_on("\n").count_if(|line| line.starts_with("processor"))
				fits = free // 1024 // mib
				U64.max(1, U64.min(fits, count))
			}
			_ => 2
		}
	}
}
