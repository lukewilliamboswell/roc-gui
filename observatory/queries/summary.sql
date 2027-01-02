-- summary.sql: how long does each kind of work take, and how much is there?
-- Percentiles are nearest rank. Times are milliseconds.

-- 1. Durations.
WITH
durations (at, work, ns) AS (
    SELECT 1, 'tick', end_ns - start_ns FROM ticks
    UNION ALL SELECT 2, 'turn', end_ns - start_ns FROM turns
    UNION ALL SELECT 3, '  in the application', roc_ns FROM turns
    UNION ALL SELECT 4, '  applying commands', apply_ns FROM turns WHERE apply_ns IS NOT NULL
    UNION ALL SELECT 5, 'sync', end_ns - start_ns FROM syncs
    UNION ALL SELECT 6, 'frame', end_ns - start_ns FROM frames
    UNION ALL SELECT 7, '  making elements', build_ns FROM frames
    UNION ALL SELECT 8, '  asking for layout', layout_request_ns FROM frames
    UNION ALL SELECT 9, '  placing', prepaint_ns FROM frames
    UNION ALL SELECT 10, '  painting', paint_ns FROM frames
),
ranked AS (
    SELECT at, work, ns,
           ROW_NUMBER() OVER (PARTITION BY at ORDER BY ns) AS rank,
           COUNT(*) OVER (PARTITION BY at) AS n
    FROM durations
)
SELECT work, n AS count,
       ROUND(MAX(CASE WHEN rank = (n * 50 + 99) / 100 THEN ns END) / 1e3) / 1e3 AS p50_ms,
       ROUND(MAX(CASE WHEN rank = (n * 95 + 99) / 100 THEN ns END) / 1e3) / 1e3 AS p95_ms,
       ROUND(MAX(ns) / 1e3) / 1e3 AS max_ms,
       ROUND(SUM(ns) / 1e3) / 1e3 AS total_ms
FROM ranked GROUP BY at, work ORDER BY at;

-- 2. Amounts.
SELECT
    (SELECT SUM(commands) FROM turns) AS commands,
    (SELECT SUM(command_bytes) FROM turns) AS command_bytes,
    (SELECT COALESCE(SUM(count), 0) FROM sync_work WHERE op = 'node-update') AS node_updates,
    (SELECT SUM(alloc_calls) FROM turns) AS allocations,
    (SELECT SUM(alloc_bytes) FROM turns) AS allocated_bytes,
    (SELECT MAX(made) FROM (SELECT SUM(count) AS made FROM frame_elements GROUP BY frame_id)) AS most_frame_elements,
    (SELECT ROUND(MAX(peak_resident_bytes) * 10 / 1048576.0) / 10.0 FROM samples) AS peak_memory_mib;
