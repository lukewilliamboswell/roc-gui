-- effects.sql: what did the application ask of services, and what came back?
-- Times start when the session read the request from the application.

-- 1. Events by the service's number for them.
SELECT event, kind, COUNT(*) AS count, SUM(bytes) AS bytes
FROM effects GROUP BY event, kind ORDER BY count DESC, event, kind;

-- 2. The requests that took longest, and any without an answer.
SELECT asked.request, asked.kind, ROUND(asked.at_ns / 1e6, 2) AS at_ms,
       asked.bytes AS sent_bytes, COALESCE(ended.event, 'no answer') AS outcome,
       ROUND((ended.at_ns - asked.at_ns) / 1e6, 3) AS took_ms, ended.bytes AS answer_bytes
FROM effects AS asked
LEFT JOIN effects AS ended ON ended.id = (
    SELECT MIN(id) FROM effects
    WHERE request = asked.request AND event IN ('delivered', 'cancelled') AND id > asked.id
)
WHERE asked.event IN ('requested', 'sent')
ORDER BY ended.id IS NOT NULL, ended.at_ns - asked.at_ns DESC, asked.id LIMIT 30;
