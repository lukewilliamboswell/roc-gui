-- frame.sql: what is one frame made of, and what caused it?
-- `?1` is the frame.

-- 1. The frame. `other_ms` is what its stages do not hold, such as solving the
--    layout.
SELECT ROUND(start_ns / 1e4) / 1e2 AS at_ms, ROUND((end_ns - start_ns) / 1e3) / 1e3 AS total_ms,
       ROUND(build_ns / 1e3) / 1e3 AS build_ms, ROUND(layout_request_ns / 1e3) / 1e3 AS layout_request_ms,
       ROUND(prepaint_ns / 1e3) / 1e3 AS prepaint_ms, ROUND(paint_ns / 1e3) / 1e3 AS paint_ms,
       ROUND((end_ns - start_ns - build_ns - layout_request_ns - prepaint_ns - paint_ns) / 1e3) / 1e3 AS other_ms,
       views, parts
FROM frames WHERE id = ?1;

-- 2. The turns behind it. The frame was the first to draw what they changed.
--    The window asked for a frame without any.
SELECT t.tick_id AS tick, t.kind, t.element, t.event, ROUND(t.start_ns / 1e4) / 1e2 AS at_ms,
       ROUND((t.end_ns - t.start_ns) / 1e3) / 1e3 AS ms, t.commands, t.alloc_calls
FROM frame_syncs AS f JOIN syncs AS s ON s.id = f.sync_id JOIN turns AS t ON t.tick_id = s.tick_id
WHERE f.frame_id = ?1 ORDER BY t.id;

-- 3. The elements it made.
SELECT element, count FROM frame_elements WHERE frame_id = ?1 ORDER BY count DESC, element;
