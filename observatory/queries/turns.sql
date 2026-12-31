-- turns.sql: what does each kind of turn cost?

-- 1. Turns by what called the application, and by the element and the event
--    that it was for. A crash or a defect cut some short.
SELECT kind, element, event, COUNT(*) AS turns, SUM(outcome <> 'complete') AS cut_short,
       ROUND(AVG(roc_ns) / 1e6, 3) AS mean_application_ms,
       ROUND(MAX(roc_ns) / 1e6, 3) AS max_application_ms,
       ROUND(AVG(apply_ns) / 1e6, 3) AS mean_apply_ms,
       ROUND(AVG(payload_bytes), 1) AS payload_bytes,
       ROUND(AVG(commands), 1) AS commands,
       ROUND(AVG(command_bytes), 1) AS command_bytes,
       ROUND(AVG(alloc_calls), 1) AS allocations
FROM turns GROUP BY kind, element, event ORDER BY SUM(end_ns - start_ns) DESC, kind, element, event;
