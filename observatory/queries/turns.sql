-- turns.sql: what does each kind of turn cost?
-- Turns are grouped by what called the application and the element acted on.
SELECT kind, element, COUNT(*) AS turns,
       ROUND(AVG(roc_ns) / 1e6, 3) AS mean_application_ms,
       ROUND(MAX(roc_ns) / 1e6, 3) AS max_application_ms,
       ROUND(AVG(apply_ns) / 1e6, 3) AS mean_apply_ms,
       ROUND(AVG(payload_bytes), 1) AS payload_bytes,
       ROUND(AVG(commands), 1) AS commands,
       ROUND(AVG(command_bytes), 1) AS command_bytes,
       ROUND(AVG(alloc_calls), 1) AS allocations
FROM turns GROUP BY kind, element ORDER BY SUM(end_ns - start_ns) DESC;
