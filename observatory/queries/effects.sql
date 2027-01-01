-- effects.sql: what did the application ask of services, and what came back?
-- Times start when the session read the request from the application.

-- 1. Requests by service. A request that is `updated` has more to come, and
--    `delivered` is its last answer.
WITH named (event, bytes, service) AS (
    SELECT e.event, e.bytes, COALESCE(
        e.service,
        (SELECT service FROM effects WHERE request = e.request AND service IS NOT NULL LIMIT 1),
        (SELECT w.service FROM effects AS s JOIN effects AS w ON w.ticket = s.ticket AND w.event = 'waiting'
         WHERE s.request = e.request AND s.event = 'sent' LIMIT 1),
        (SELECT service FROM effects WHERE ticket = e.ticket AND event = 'waiting' LIMIT 1)
    ) FROM effects AS e
)
SELECT service, event, COUNT(*) AS count, SUM(bytes) AS bytes
FROM named GROUP BY service, event ORDER BY service, MIN(CASE event WHEN 'requested' THEN 1 WHEN 'updated' THEN 2 ELSE 3 END), event;

-- 2. The longest requests. One that is `open` had no last answer when the
--    capture ended.
SELECT asked.request,
       COALESCE(asked.service, (SELECT service FROM effects WHERE ticket = asked.ticket AND event = 'waiting')) AS service,
       t.tick_id AS tick, ROUND(asked.at_ns / 1e4) / 1e2 AS at_ms,
       COALESCE(ended.event, 'open') AS outcome,
       ROUND((ended.at_ns - asked.at_ns) / 1e3) / 1e3 AS took_ms,
       (SELECT COUNT(*) FROM effects WHERE request = asked.request AND event = 'updated') AS updates,
       ended.bytes AS answer_bytes
FROM effects AS asked
JOIN turns AS t ON t.id = asked.turn_id
LEFT JOIN effects AS ended ON ended.id = (
    SELECT MIN(id) FROM effects WHERE request = asked.request AND event IN ('delivered', 'cancelled')
)
WHERE asked.event IN ('requested', 'sent')
ORDER BY ended.id IS NOT NULL, ended.at_ns - asked.at_ns DESC, asked.id LIMIT 30;
