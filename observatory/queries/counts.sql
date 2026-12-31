-- counts.sql: how much work was there?
-- `gui observe compare` sets these counts of two captures side by side.

-- 1. Counts, which repeat exactly for one specification and one build. A kind
--    of view work or a command that is not here did not happen.
WITH counts (at, name, count) AS (
    SELECT 1, 'turns', (SELECT COUNT(*) FROM turns)
    UNION ALL SELECT 2, 'commands', (SELECT SUM(commands) FROM turns)
    UNION ALL SELECT 3, 'command bytes', (SELECT SUM(command_bytes) FROM turns)
    UNION ALL SELECT 4, 'allocations', (SELECT SUM(alloc_calls) FROM turns)
    UNION ALL SELECT 5, 'allocated bytes', (SELECT SUM(alloc_bytes) FROM turns)
    UNION ALL SELECT 6, 'requests', (SELECT COUNT(*) FROM effects WHERE event IN ('requested', 'sent'))
    UNION ALL SELECT 7, 'jobs', (SELECT COUNT(*) FROM jobs)
    UNION ALL SELECT 8, 'view ' || op, SUM(count) FROM sync_work GROUP BY op
    UNION ALL SELECT 9, 'command ' || name, SUM(count) FROM commands GROUP BY name
)
SELECT name, count FROM counts ORDER BY at, name;
