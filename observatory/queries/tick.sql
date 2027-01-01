-- tick.sql: what happened in one tick, and what came of it?
-- `?1` is the tick.

-- 1. The tick. `other_ms` is the rest of the time, such as starting what the
--    application asked for.
SELECT t.cause, ROUND(t.start_ns / 1e4) / 1e2 AS at_ms, ROUND((t.end_ns - t.start_ns) / 1e3) / 1e3 AS total_ms,
       ROUND(r.roc_ns / 1e3) / 1e3 AS application_ms, ROUND(r.apply_ns / 1e3) / 1e3 AS apply_ms,
       ROUND(s.ns / 1e3) / 1e3 AS sync_ms,
       ROUND((t.end_ns - t.start_ns - r.roc_ns - r.apply_ns - s.ns) / 1e3) / 1e3 AS other_ms
FROM ticks AS t
LEFT JOIN (SELECT SUM(roc_ns) AS roc_ns, SUM(apply_ns) AS apply_ns FROM turns WHERE tick_id = ?1) AS r
LEFT JOIN (SELECT SUM(end_ns - start_ns) AS ns FROM syncs WHERE tick_id = ?1) AS s
WHERE t.id = ?1;

-- 2. Its turns, with what each allocated on the page's thread. One that
--    `crashed` has no commands, and its tick no sync.
SELECT id AS turn, kind, element, event, outcome, ROUND(roc_ns / 1e3) / 1e3 AS application_ms, payload_bytes,
       commands, command_bytes, alloc_calls, alloc_bytes, alloc_bytes - free_bytes AS kept_bytes
FROM turns WHERE tick_id = ?1 ORDER BY id;

-- 3. Its commands.
SELECT c.name AS command, SUM(c.count) AS count
FROM commands AS c JOIN turns AS t ON t.id = c.turn_id
WHERE t.tick_id = ?1 GROUP BY c.opcode, c.name ORDER BY count DESC, c.opcode;

-- 4. What the view took in.
SELECT w.op AS work, SUM(w.count) AS count
FROM sync_work AS w JOIN syncs AS s ON s.id = w.sync_id
WHERE s.tick_id = ?1 GROUP BY w.op ORDER BY count DESC, w.op;

-- 5. Requests that it made, sent, answered or ended.
SELECT e.event, COALESCE(
           e.service,
           (SELECT service FROM effects WHERE request = e.request AND service IS NOT NULL LIMIT 1),
           (SELECT service FROM effects WHERE ticket = e.ticket AND event = 'waiting' LIMIT 1)
       ) AS service, e.request, e.ticket, e.bytes
FROM effects AS e JOIN turns AS t ON t.id = e.turn_id
WHERE t.tick_id = ?1 ORDER BY e.id LIMIT 200;

-- 6. Worker jobs that it asked for.
SELECT j.request, j.outcome, j.waits, ROUND((j.started_ns - j.asked_ns) / 1e3) / 1e3 AS queued_ms,
       ROUND((j.ended_ns - j.started_ns) / 1e3) / 1e3 AS alive_ms
FROM turns AS t JOIN effects AS e ON e.turn_id = t.id AND e.event IN ('requested', 'sent')
JOIN jobs AS j ON j.request = e.request
WHERE t.tick_id = ?1 ORDER BY j.id LIMIT 200;

-- 7. The frame that drew it.
SELECT f.id AS frame, ROUND(f.start_ns / 1e4) / 1e2 AS at_ms, ROUND((f.end_ns - f.start_ns) / 1e3) / 1e3 AS total_ms
FROM syncs AS s JOIN frame_syncs AS l ON l.sync_id = s.id JOIN frames AS f ON f.id = l.frame_id
WHERE s.tick_id = ?1 ORDER BY f.id;
