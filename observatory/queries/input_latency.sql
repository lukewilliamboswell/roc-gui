-- input_latency.sql: how long from an event to its painted result?

-- 1. The slowest results. Times start when the application's handler hears of
--    the event. The time before that, and the time until the display shows the
--    frame, are not measured. An event that changed nothing has no frame.
SELECT t.id AS tick, u.element, u.event, ROUND(t.start_ns / 1e4) / 1e2 AS at_ms,
       ROUND((t.end_ns - t.start_ns) / 1e3) / 1e3 AS handled_ms,
       ROUND((MIN(f.start_ns) - t.start_ns) / 1e3) / 1e3 AS frame_began_ms,
       ROUND((MIN(f.end_ns) - t.start_ns) / 1e3) / 1e3 AS painted_ms
FROM ticks AS t
JOIN turns AS u ON u.id = (SELECT MIN(id) FROM turns WHERE tick_id = t.id)
JOIN syncs AS s ON s.tick_id = t.id
LEFT JOIN frame_syncs AS l ON l.sync_id = s.id
LEFT JOIN frames AS f ON f.id = l.frame_id
WHERE t.cause = 'event'
GROUP BY t.id ORDER BY MIN(f.end_ns) - t.start_ns DESC, t.id LIMIT 30;
