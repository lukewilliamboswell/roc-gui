-- compare.sql: how does the capture `other` differ from this one?
--
--   sqlite3 -cmd "ATTACH 'after.db' AS other" before.db < compare.sql

-- 1. What differs between the runs themselves. Counts compare across
--    machines, and times only on the same one.
WITH keys (key) AS (SELECT key FROM main.metadata UNION SELECT key FROM other.metadata)
SELECT k.key AS differs, b.value AS before, a.value AS after
FROM keys AS k
LEFT JOIN main.metadata AS b ON b.key = k.key
LEFT JOIN other.metadata AS a ON a.key = k.key
WHERE b.value IS NOT a.value ORDER BY k.key;

-- 2. Counts, which repeat exactly for one specification and one build.
WITH
counts (at, name, side, count) AS (
    SELECT 1, 'turns', 0, (SELECT COUNT(*) FROM main.turns)
    UNION ALL SELECT 1, 'turns', 1, (SELECT COUNT(*) FROM other.turns)
    UNION ALL SELECT 2, 'commands', 0, (SELECT SUM(commands) FROM main.turns)
    UNION ALL SELECT 2, 'commands', 1, (SELECT SUM(commands) FROM other.turns)
    UNION ALL SELECT 3, 'command bytes', 0, (SELECT SUM(command_bytes) FROM main.turns)
    UNION ALL SELECT 3, 'command bytes', 1, (SELECT SUM(command_bytes) FROM other.turns)
    UNION ALL SELECT 4, 'allocations', 0, (SELECT SUM(alloc_calls) FROM main.turns)
    UNION ALL SELECT 4, 'allocations', 1, (SELECT SUM(alloc_calls) FROM other.turns)
    UNION ALL SELECT 5, 'allocated bytes', 0, (SELECT SUM(alloc_bytes) FROM main.turns)
    UNION ALL SELECT 5, 'allocated bytes', 1, (SELECT SUM(alloc_bytes) FROM other.turns)
    UNION ALL SELECT 6, 'view ' || op, 0, SUM(count) FROM main.sync_work GROUP BY op
    UNION ALL SELECT 6, 'view ' || op, 1, SUM(count) FROM other.sync_work GROUP BY op
    UNION ALL SELECT 7, 'command ' || name, 0, SUM(count) FROM main.commands GROUP BY name
    UNION ALL SELECT 7, 'command ' || name, 1, SUM(count) FROM other.commands GROUP BY name
),
sides (at, name, before, after) AS (
    SELECT at, name, MAX(CASE side WHEN 0 THEN count END), MAX(CASE side WHEN 1 THEN count END)
    FROM counts GROUP BY at, name
)
-- A kind of work or command without rows did not happen. A sum without
-- values was not measured, and stays unknown.
SELECT name AS count,
       CASE WHEN at >= 6 THEN COALESCE(before, 0) ELSE before END AS before,
       CASE WHEN at >= 6 THEN COALESCE(after, 0) ELSE after END AS after,
       CASE WHEN at >= 6 THEN COALESCE(after, 0) - COALESCE(before, 0) ELSE after - before END AS change
FROM sides ORDER BY at, name;

-- 3. Times, which only inform. Percentiles are nearest rank.
WITH
durations (at, work, side, ns) AS (
    SELECT 1, 'tick', 0, end_ns - start_ns FROM main.ticks
    UNION ALL SELECT 1, 'tick', 1, end_ns - start_ns FROM other.ticks
    UNION ALL SELECT 2, 'turn', 0, end_ns - start_ns FROM main.turns
    UNION ALL SELECT 2, 'turn', 1, end_ns - start_ns FROM other.turns
    UNION ALL SELECT 3, 'sync', 0, end_ns - start_ns FROM main.syncs
    UNION ALL SELECT 3, 'sync', 1, end_ns - start_ns FROM other.syncs
    UNION ALL SELECT 4, 'frame', 0, end_ns - start_ns FROM main.frames
    UNION ALL SELECT 4, 'frame', 1, end_ns - start_ns FROM other.frames
),
ranked AS (
    SELECT at, work, side, ns,
           ROW_NUMBER() OVER (PARTITION BY at, side ORDER BY ns) AS rank,
           COUNT(*) OVER (PARTITION BY at, side) AS n
    FROM durations
),
stats (at, work, before_n, after_n, before_p50, after_p50, before_p95, after_p95) AS (
    SELECT at, work,
           MAX(CASE side WHEN 0 THEN n END), MAX(CASE side WHEN 1 THEN n END),
           MAX(CASE WHEN side = 0 AND rank = (n * 50 + 99) / 100 THEN ns END) / 1e6,
           MAX(CASE WHEN side = 1 AND rank = (n * 50 + 99) / 100 THEN ns END) / 1e6,
           MAX(CASE WHEN side = 0 AND rank = (n * 95 + 99) / 100 THEN ns END) / 1e6,
           MAX(CASE WHEN side = 1 AND rank = (n * 95 + 99) / 100 THEN ns END) / 1e6
    FROM ranked GROUP BY at, work
)
SELECT work, before_n, after_n,
       ROUND(before_p50, 3) AS before_p50_ms, ROUND(after_p50, 3) AS after_p50_ms,
       ROUND(100.0 * (after_p50 - before_p50) / before_p50, 1) AS p50_change_pct,
       ROUND(before_p95, 3) AS before_p95_ms, ROUND(after_p95, 3) AS after_p95_ms,
       ROUND(100.0 * (after_p95 - before_p95) / before_p95, 1) AS p95_change_pct
FROM stats ORDER BY at;
