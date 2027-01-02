-- ticks.sql: which ticks took longest, and where did their time go?

-- 1. The longest ticks. A tick runs from what caused it to the end of its sync. `other_ms` is the
-- rest of the time, such as opening the window after mounting.
WITH
turned (tick_id, turns, roc_ns, apply_ns) AS (
    SELECT tick_id, COUNT(*), SUM(roc_ns), SUM(apply_ns) FROM turns GROUP BY tick_id
),
synced (tick_id, ns) AS (SELECT tick_id, SUM(end_ns - start_ns) FROM syncs GROUP BY tick_id)
SELECT t.id AS tick, t.cause,
       ROUND(t.start_ns / 1e4) / 1e2 AS at_ms,
       ROUND((t.end_ns - t.start_ns) / 1e3) / 1e3 AS total_ms,
       r.turns,
       ROUND(r.roc_ns / 1e3) / 1e3 AS application_ms,
       ROUND(r.apply_ns / 1e3) / 1e3 AS apply_ms,
       ROUND(s.ns / 1e3) / 1e3 AS sync_ms,
       ROUND((t.end_ns - t.start_ns - r.roc_ns - r.apply_ns - s.ns) / 1e3) / 1e3 AS other_ms
FROM ticks AS t
LEFT JOIN turned AS r ON r.tick_id = t.id
LEFT JOIN synced AS s ON s.tick_id = t.id
ORDER BY t.end_ns - t.start_ns DESC, t.id LIMIT 30;
