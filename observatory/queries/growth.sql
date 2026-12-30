-- growth.sql: the counts of each step with (expect-growth …) at three sizes.
-- `cli/Growth.roc` fits them and says which grow faster than declared.
--
--   sqlite3 -cmd "ATTACH 'medium.db' AS medium" -cmd "ATTACH 'large.db' AS large" small.db < growth.sql
WITH
runs (part, spec, digest, size) AS (
    SELECT 0, MAX(CASE key WHEN 'spec' THEN value END), MAX(CASE key WHEN 'spec_digest' THEN value END),
           MAX(CASE key WHEN 'spec_size' THEN CAST(value AS INTEGER) END) FROM main.metadata
    UNION ALL SELECT 1, MAX(CASE key WHEN 'spec' THEN value END), MAX(CASE key WHEN 'spec_digest' THEN value END),
           MAX(CASE key WHEN 'spec_size' THEN CAST(value AS INTEGER) END) FROM medium.metadata
    UNION ALL SELECT 2, MAX(CASE key WHEN 'spec' THEN value END), MAX(CASE key WHEN 'spec_digest' THEN value END),
           MAX(CASE key WHEN 'spec_size' THEN CAST(value AS INTEGER) END) FROM large.metadata
),
-- Only three runs of one specification can be fitted.
sizes (small, medium, large) AS (
    SELECT MAX(CASE part WHEN 0 THEN size END), MAX(CASE part WHEN 1 THEN size END), MAX(CASE part WHEN 2 THEN size END)
    FROM runs HAVING COUNT(DISTINCT spec || digest) = 1 AND COUNT(DISTINCT size) = 3
),
counts (part, line, "column", declared, counter, count) AS (
    SELECT 0, s.line, s."column", s.declared, w.counter, w.count
    FROM main.spec_steps AS s JOIN main.spec_work AS w ON w.step_id = s.id WHERE s.declared IS NOT NULL
    UNION ALL SELECT 1, s.line, s."column", s.declared, w.counter, w.count
    FROM medium.spec_steps AS s JOIN medium.spec_work AS w ON w.step_id = s.id WHERE s.declared IS NOT NULL
    UNION ALL SELECT 2, s.line, s."column", s.declared, w.counter, w.count
    FROM large.spec_steps AS s JOIN large.spec_work AS w ON w.step_id = s.id WHERE s.declared IS NOT NULL
)
SELECT c.line, c."column", c.declared, c.counter,
       z.small AS small_size, z.medium AS medium_size, z.large AS large_size,
       MAX(CASE c.part WHEN 0 THEN c.count END) AS small,
       MAX(CASE c.part WHEN 1 THEN c.count END) AS medium,
       MAX(CASE c.part WHEN 2 THEN c.count END) AS large
FROM counts AS c CROSS JOIN sizes AS z
GROUP BY c.line, c."column", c.counter HAVING COUNT(*) = 3
ORDER BY c.line, c."column", c.counter;
