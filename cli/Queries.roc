import "../observatory/queries/allocations.sql" as allocations : Str
import "../observatory/queries/commands.sql" as commands : Str
import "../observatory/queries/compare.sql" as compare_sql : Str
import "../observatory/queries/effects.sql" as effects : Str
import "../observatory/queries/frames.sql" as frames : Str
import "../observatory/queries/growth.sql" as growth_sql : Str
import "../observatory/queries/health.sql" as health : Str
import "../observatory/queries/input_latency.sql" as input_latency : Str
import "../observatory/queries/jobs.sql" as jobs : Str
import "../observatory/queries/logs.sql" as logs : Str
import "../observatory/queries/resources.sql" as resources : Str
import "../observatory/queries/spec_steps.sql" as spec_steps : Str
import "../observatory/queries/summary.sql" as summary : Str
import "../observatory/queries/syncs.sql" as syncs : Str
import "../observatory/queries/ticks.sql" as ticks : Str
import "../observatory/queries/turns.sql" as turns : Str

## The query pack, built into the tool.
Queries := [].{

	## `SCHEMA_VERSION` of `crates/observe/src/tables.rs`.
	schema_version : Str
	schema_version = "2"

	compare : Str
	compare = compare_sql

	growth : Str
	growth = growth_sql

	named : Str -> Str
	named = |name|
		match name {
			"health" => health
			"summary" => summary
			"ticks" => ticks
			"turns" => turns
			"commands" => commands
			"syncs" => syncs
			"frames" => frames
			"input_latency" => input_latency
			"effects" => effects
			"jobs" => jobs
			"allocations" => allocations
			"resources" => resources
			"spec_steps" => spec_steps
			"logs" => logs
			_ => crash "Command.queries names a query that Queries.roc lacks"
		}
}
