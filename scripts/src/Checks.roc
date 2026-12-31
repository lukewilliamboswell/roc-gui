import cli.Cmd
import cli.OsStr
import cli.Path
import cli.Sleep
import cli.Stdout

## Independent commands, run side by side.
Checks := [].{

	Check : { name : Str, program : Str, args : List(Str) }

	## Run each command, as many at once as fit when one takes `mib` of memory.
	## A line says how each ended, with its output when it failed. Answers the
	## names of those that failed.
	run! : List(Check), U64 => Try(List(Str), _)
	run! = |checks, mib| {
		limit = room!(mib)
		var $waiting = checks
		var $running = []
		var $failed = []
		while !($waiting.is_empty() and $running.is_empty()) {
			while $running.len() < limit and !$waiting.is_empty() {
				match $waiting {
					[check, .. as rest] => {
						$waiting = rest
						match Cmd.new(OsStr.from_str(check.program)).args(check.args.map(OsStr.from_str)).spawn!() {
							Ok(child) => {
								$running = $running.append({ check, child })
							}
							Err(_) => {
								Stdout.line!("FAIL ${check.name}\n${check.program} did not start")?
								$failed = $failed.append(check.name)
							}
						}
					}
					[] => {}
				}
			}
			var $still = []
			for { check, child } in $running {
				match child.poll!() {
					Ok(Running) => {
						$still = $still.append({ check, child })
					}
					Ok(Finished({ status: Exited(0), .. })) => Stdout.line!("PASS ${check.name}")?
					Ok(Finished({ stdout_bytes, stderr_bytes, .. })) => {
						Stdout.line!("FAIL ${check.name}\n${Str.from_utf8_lossy(stdout_bytes)}${Str.from_utf8_lossy(stderr_bytes)}")?
						$failed = $failed.append(check.name)
					}
					Err(_) => {
						Stdout.line!("FAIL ${check.name}\n${check.program} was lost")?
						$failed = $failed.append(check.name)
					}
				}
			}
			$running = $still
			Sleep.millis!(10)?
		}
		Ok($failed)
	}
}

# One for each processor, if the free memory allows. Only Linux says how much
# is free, so elsewhere it is two.
room! : U64 => U64
room! = |mib| {
	match (Path.read_utf8!(Path.utf8("/proc/meminfo")), Path.read_utf8!(Path.utf8("/proc/cpuinfo"))) {
		(Ok(memory), Ok(processors)) => {
			free = memory.split_on("\n").find_first(|line| line.starts_with("MemAvailable:")).map_ok(
				|line| U64.from_str(line.drop_prefix("MemAvailable:").drop_suffix("kB").trim()) ?? 0,
			) ?? 0
			count = processors.split_on("\n").count_if(|line| line.starts_with("processor"))
			U64.max(1, U64.min(free // 1024 // mib, count))
		}
		_ => 2
	}
}
