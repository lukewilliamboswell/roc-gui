-- turns.sql: what does each kind of turn cost?

-- 1. Turns by what called the application, and by the element and the event
--    that it was for. A crash or a defect cut some short.
SELECT kind, element, event, COUNT(*) AS turns, SUM(outcome <> 'complete') AS cut_short,
       ROUND(AVG(roc_ns) / 1e3) / 1e3 AS mean_application_ms,
       ROUND(MAX(roc_ns) / 1e3) / 1e3 AS max_application_ms,
       ROUND(AVG(apply_ns) / 1e3) / 1e3 AS mean_apply_ms,
       ROUND(AVG(payload_bytes) * 10) / 10.0 AS payload_bytes,
       ROUND(AVG(commands) * 10) / 10.0 AS commands,
       ROUND(AVG(command_bytes) * 10) / 10.0 AS command_bytes,
       ROUND(AVG(alloc_calls) * 10) / 10.0 AS allocations
FROM turns GROUP BY kind, element, event ORDER BY SUM(end_ns - start_ns) DESC, kind, element, event;
