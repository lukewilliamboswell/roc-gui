-- growth.sql: what did each action cost that says how its cost may grow?
-- `gui observe growth` sets the counts of three sizes side by side, and
-- `observatory/Growth.roc` says which grow faster than declared.

-- 1. Counts of the actions with a declared growth.
WITH run (spec, digest, size) AS (
    SELECT MAX(CASE key WHEN 'spec' THEN value END), MAX(CASE key WHEN 'spec_digest' THEN value END),
           MAX(CASE key WHEN 'spec_size' THEN CAST(value AS INTEGER) END) FROM metadata
)
SELECT r.spec, r.digest, r.size, s.line, s."column", s.declared, w.counter, w.count
FROM spec_steps AS s JOIN spec_work AS w ON w.step_id = s.id CROSS JOIN run AS r
WHERE s.declared IS NOT NULL ORDER BY s.line, s."column", w.counter;
