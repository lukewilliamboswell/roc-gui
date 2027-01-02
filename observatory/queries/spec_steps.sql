-- spec_steps.sql: what did each step of the specification take and cost?

-- 1. Steps. The counts are those of the action before a step that asks for
--    them.
SELECT s.line, s."column", s.step, s.declared AS growth, s.outcome,
       ROUND((s.end_ns - s.start_ns) / 1e4) / 1e2 AS ms,
       group_concat(w.counter || ' ' || w.count, ', ') AS counts
FROM spec_steps AS s LEFT JOIN spec_work AS w ON w.step_id = s.id
GROUP BY s.id ORDER BY s.id;
