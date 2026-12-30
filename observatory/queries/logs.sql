-- logs.sql: when did the application or the host say something?
-- A capture holds no text, because text may be private.
SELECT ROUND(at_ns / 1e6, 2) AS at_ms, kind, bytes FROM logs ORDER BY at_ns, id;
