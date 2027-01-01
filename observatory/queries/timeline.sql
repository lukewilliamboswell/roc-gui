-- timeline.sql: when was there much work?
-- `?1` and `?2` are the first and last nanosecond to look at. Each may be left
-- out.

-- 1. The longest work in each of 120 equal stretches of time.
WITH
work (what, id, start_ns, end_ns) AS (
    SELECT 'tick', id, start_ns, end_ns FROM ticks UNION ALL SELECT 'frame', id, start_ns, end_ns FROM frames
),
span (low, high) AS (SELECT COALESCE(?1, 0), COALESCE(?2, (SELECT MAX(end_ns) FROM work)))
SELECT what, (MAX(start_ns, low) - low) * 120 / (high - low + 1) AS stretch, COUNT(*) AS count, id,
       ROUND(MAX(end_ns - start_ns) / 1e3) / 1e3 AS longest_ms
FROM work JOIN span ON end_ns >= low AND start_ns <= high
GROUP BY what, stretch ORDER BY stretch, what;

-- 2. The stretches together.
WITH
work (what, start_ns, end_ns) AS (
    SELECT 'tick', start_ns, end_ns FROM ticks UNION ALL SELECT 'frame', start_ns, end_ns FROM frames
),
span (low, high) AS (SELECT COALESCE(?1, 0), COALESCE(?2, (SELECT MAX(end_ns) FROM work)))
SELECT low AS from_ns, high AS to_ns, COUNT(*) FILTER (WHERE what = 'frame') AS frames,
       COUNT(*) FILTER (WHERE what = 'tick') AS ticks
FROM span LEFT JOIN work ON end_ns >= low AND start_ns <= high;
