-- frames.sql: what do frames cost, and what caused them?

-- 1. The slowest frames. `caused_by` names the ticks whose changes a frame was
--    the first to draw. The window asked for a frame without one, for example
--    because the pointer moved.
WITH
made (frame_id, elements) AS (SELECT frame_id, SUM(count) FROM frame_elements GROUP BY frame_id),
causes (frame_id, ticks) AS (
    SELECT f.frame_id, group_concat(t.cause || ' ' || t.id, ', ')
    FROM frame_syncs AS f JOIN syncs AS s ON s.id = f.sync_id JOIN ticks AS t ON t.id = s.tick_id
    GROUP BY f.frame_id
)
SELECT f.id AS frame, ROUND(f.start_ns / 1e4) / 1e2 AS at_ms,
       ROUND((f.end_ns - f.start_ns) / 1e3) / 1e3 AS total_ms,
       ROUND(f.build_ns / 1e3) / 1e3 AS build_ms,
       ROUND(f.layout_request_ns / 1e3) / 1e3 AS layout_request_ms,
       ROUND(f.prepaint_ns / 1e3) / 1e3 AS prepaint_ms,
       ROUND(f.paint_ns / 1e3) / 1e3 AS paint_ms,
       COALESCE(m.elements, 0) AS elements, f.views, f.parts, COALESCE(c.ticks, 'the window') AS caused_by
FROM frames AS f
LEFT JOIN made AS m ON m.frame_id = f.id
LEFT JOIN causes AS c ON c.frame_id = f.id
ORDER BY f.end_ns - f.start_ns DESC, f.id LIMIT 30;

-- 2. The elements that frames make.
SELECT element, SUM(count) AS total, MAX(count) AS most_in_a_frame, COUNT(*) AS frames
FROM frame_elements GROUP BY element ORDER BY total DESC, element;
