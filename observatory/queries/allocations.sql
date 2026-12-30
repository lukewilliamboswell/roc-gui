-- allocations.sql: which turns allocate most?
-- Counts are of the page's thread. `kept_bytes` is what the turn allocated and
-- did not free, less what it freed of earlier turns.
SELECT id AS turn, kind, element, alloc_calls, alloc_bytes, free_calls, free_bytes,
       alloc_bytes - free_bytes AS kept_bytes
FROM turns ORDER BY alloc_bytes DESC, id LIMIT 30;
