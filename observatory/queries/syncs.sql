-- syncs.sql: what does the view take in after each tick?

-- 1. Work of the view.
SELECT w.op AS work, SUM(w.count) AS total, COUNT(*) AS syncs,
       MAX(w.count) AS most_in_a_sync,
       ROUND(MAX(s.end_ns - s.start_ns) / 1e3) / 1e3 AS slowest_sync_ms
FROM sync_work AS w JOIN syncs AS s ON s.id = w.sync_id
GROUP BY w.op ORDER BY total DESC, w.op;
