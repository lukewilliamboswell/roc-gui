-- resources.sql: how much memory and processor time did the process use?

-- 1. Memory and processor. Each row stands for one or more samples, so that a
--    long run has at most 240 rows. `processor_pct` is of one processor.
WITH
used AS (
    SELECT *, LAG(cpu_ns) OVER by_time AS cpu_before, LAG(at_ns) OVER by_time AS at_before,
           ROW_NUMBER() OVER by_time - 1 AS place, COUNT(*) OVER () AS samples
    FROM samples WINDOW by_time AS (ORDER BY at_ns, id)
)
SELECT ROUND(MIN(at_ns) / 1e6, 0) AS at_ms, COUNT(*) AS samples,
       ROUND(MAX(resident_bytes) / 1048576.0, 1) AS memory_mib,
       ROUND(MAX(peak_resident_bytes) / 1048576.0, 1) AS peak_memory_mib,
       ROUND(100.0 * SUM(cpu_ns - cpu_before) / SUM(at_ns - at_before), 1) AS processor_pct
FROM used GROUP BY place / ((samples + 239) / 240) ORDER BY MIN(at_ns);
