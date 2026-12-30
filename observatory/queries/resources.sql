-- resources.sql: how much memory and processor time did the process use?
-- `processor_pct` is of one processor, since the sample before.
SELECT ROUND(at_ns / 1e6, 0) AS at_ms,
       ROUND(resident_bytes / 1048576.0, 1) AS memory_mib,
       ROUND(peak_resident_bytes / 1048576.0, 1) AS peak_memory_mib,
       ROUND(100.0 * (cpu_ns - LAG(cpu_ns) OVER (ORDER BY at_ns))
             / (at_ns - LAG(at_ns) OVER (ORDER BY at_ns)), 1) AS processor_pct
FROM samples ORDER BY at_ns;
