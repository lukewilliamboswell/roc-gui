-- jobs.sql: what did worker jobs do?
-- A job without a start was stopped before it had a thread.

-- 1. Jobs by the service's number for them and how they ended.
SELECT kind, outcome, COUNT(*) AS count, SUM(waits) AS waits, SUM(slices) AS slices,
       ROUND(AVG(started_ns - asked_ns) / 1e6, 3) AS avg_queued_ms,
       ROUND(MAX(started_ns - asked_ns) / 1e6, 3) AS max_queued_ms,
       ROUND(AVG(ended_ns - started_ns) / 1e6, 3) AS avg_alive_ms
FROM jobs GROUP BY kind, outcome ORDER BY count DESC, kind, outcome;

-- 2. The jobs that lived longest, and what the page saw of each.
SELECT jobs.request, jobs.kind, jobs.outcome, jobs.waits, jobs.slices,
       ROUND(jobs.asked_ns / 1e6, 2) AS asked_ms,
       ROUND((jobs.ended_ns - jobs.asked_ns) / 1e6, 3) AS took_ms,
       ROUND((MIN(effects.at_ns) - jobs.ended_ns) / 1e6, 3) AS delivery_ms
FROM jobs
LEFT JOIN effects ON effects.request = jobs.request AND effects.event = 'delivered'
                 AND effects.at_ns >= jobs.ended_ns
GROUP BY jobs.id ORDER BY took_ms DESC, jobs.id LIMIT 30;
