-- input_latency.sql: how long from an event reaching the application's
-- handler until its result is painted?
-- The time before the view hears of an event, and the time until the display
-- shows the frame, are not measured.
SELECT t.id AS tick, u.element, ROUND(t.start_ns / 1e6, 2) AS at_ms,
       ROUND((t.end_ns - t.start_ns) / 1e6, 3) AS handled_ms,
       ROUND((MIN(f.start_ns) - t.start_ns) / 1e6, 3) AS frame_began_ms,
       ROUND((MIN(f.end_ns) - t.start_ns) / 1e6, 3) AS painted_ms
FROM ticks AS t
JOIN turns AS u ON u.id = (SELECT MIN(id) FROM turns WHERE tick_id = t.id)
JOIN syncs AS s ON s.tick_id = t.id
LEFT JOIN frame_syncs AS l ON l.sync_id = s.id
LEFT JOIN frames AS f ON f.id = l.frame_id
WHERE t.cause = 'event'
GROUP BY t.id ORDER BY MIN(f.end_ns) - t.start_ns DESC, t.id LIMIT 30;
