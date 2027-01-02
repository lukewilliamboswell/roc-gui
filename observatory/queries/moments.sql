-- moments.sql: what happened, and when?
-- `?1` and `?2` are the first and last nanosecond to look at, `?3` is
-- `longest` to begin with the longest, `?4` is how many moments to give and
-- `?5` how many to leave out before them. Each may be left out.

-- 1. Moments. A tick is a stretch of work on the page's thread, and a frame
--    draws what ticks changed.
WITH work (what, id, start_ns, end_ns) AS (
    SELECT 'tick', id, start_ns, end_ns FROM ticks UNION ALL SELECT 'frame', id, start_ns, end_ns FROM frames
),
page AS (
    SELECT * FROM work
    WHERE end_ns >= COALESCE(?1, 0) AND (?2 IS NULL OR start_ns <= ?2)
    ORDER BY CASE WHEN ?3 = 'longest' THEN start_ns - end_ns ELSE start_ns END, id
    LIMIT COALESCE(?4, 200) OFFSET COALESCE(?5, 0)
)
SELECT p.what || ' ' || p.id AS moment, ROUND(p.start_ns / 1e4) / 1e2 AS at_ms,
       ROUND((p.end_ns - p.start_ns) / 1e3) / 1e3 AS ms,
       CASE p.what
           WHEN 'tick' THEN (
               SELECT t.kind || COALESCE(' ' || t.event || ' on ' || t.element, '')
               FROM turns AS t WHERE t.tick_id = p.id ORDER BY t.id LIMIT 1
           ) || COALESCE((
               SELECT ', ' || t.outcome FROM turns AS t WHERE t.tick_id = p.id AND t.outcome <> 'complete'
           ), '')
           ELSE COALESCE((
               SELECT 'tick ' || group_concat(s.tick_id, ', ')
               FROM frame_syncs AS f JOIN syncs AS s ON s.id = f.sync_id WHERE f.frame_id = p.id
           ), 'the window')
       END AS caused_by
FROM page AS p ORDER BY CASE WHEN ?3 = 'longest' THEN p.start_ns - p.end_ns ELSE p.start_ns END, p.id;
