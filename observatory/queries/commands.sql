-- commands.sql: which commands does the application send?

-- 1. Commands by name.
SELECT c.name AS command, SUM(c.count) AS total,
       SUM(CASE WHEN t.kind = 'mount' THEN c.count ELSE 0 END) AS while_mounting,
       SUM(CASE WHEN t.kind <> 'mount' THEN c.count ELSE 0 END) AS afterwards,
       COUNT(*) AS turns, MAX(c.count) AS most_in_a_turn
FROM commands AS c JOIN turns AS t ON t.id = c.turn_id
GROUP BY c.opcode, c.name ORDER BY total DESC, c.opcode;
