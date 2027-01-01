-- logs.sql: when did the application or the host say something?
-- A capture holds no text, because text may be private.

-- 1. What was said, by kind. A `fault` or a `crash` ended the run.
SELECT kind, COUNT(*) AS count, SUM(bytes) AS bytes FROM logs GROUP BY kind ORDER BY count DESC, kind;

-- 2. The last to be said.
SELECT ROUND(at_ns / 1e4) / 1e2 AS at_ms, kind, bytes FROM logs ORDER BY at_ns DESC, id DESC LIMIT 30;
