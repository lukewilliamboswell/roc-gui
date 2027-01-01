-- jobs.sql: what did worker jobs do?
-- A job without a start was stopped before it had a thread.

-- 1. Jobs by how they ended.
SELECT service, outcome, COUNT(*) AS count, SUM(waits) AS waits, SUM(slices) AS slices,
       ROUND(AVG(started_ns - asked_ns) / 1e3) / 1e3 AS avg_queued_ms,
       ROUND(MAX(started_ns - asked_ns) / 1e3) / 1e3 AS max_queued_ms,
       ROUND(AVG(ended_ns - started_ns) / 1e3) / 1e3 AS avg_alive_ms
FROM jobs GROUP BY service, outcome ORDER BY count DESC, service, outcome;

-- 2. The longest jobs. `tick` asked for the job, and `delivery_ms` passed
--    between its end and the turn that took its last answer.
WITH longest AS (SELECT * FROM jobs ORDER BY ended_ns - asked_ns DESC, id LIMIT 30)
SELECT j.request, t.tick_id AS tick, j.outcome, j.waits, j.slices,
       ROUND(j.asked_ns / 1e4) / 1e2 AS asked_ms,
       ROUND((j.started_ns - j.asked_ns) / 1e3) / 1e3 AS queued_ms,
       ROUND((j.ended_ns - j.asked_ns) / 1e3) / 1e3 AS took_ms,
       ROUND((d.at_ns - j.ended_ns) / 1e3) / 1e3 AS delivery_ms
FROM longest AS j
LEFT JOIN effects AS a ON a.request = j.request AND a.event IN ('requested', 'sent')
LEFT JOIN turns AS t ON t.id = a.turn_id
LEFT JOIN effects AS d ON d.request = j.request AND d.event = 'delivered'
ORDER BY j.ended_ns - j.asked_ns DESC, j.id;
